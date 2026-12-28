//! Reads the load and temperatures of this PC, on a thread of its own. It sleeps while no tile shows
//! them, and reads only what is shown.
use super::app::WM_SAMPLE;
use desktiles_core::layout::Metric;
use desktiles_core::stats::Sample;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{park, park_timeout, JoinHandle};
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const EVERY: Duration = Duration::from_secs(2);

pub struct Sampler {
    /// One bit for each metric that is shown.
    wanted: Arc<AtomicU32>,
    thread: JoinHandle<()>,
}

impl Sampler {
    pub fn new(controller: HWND) -> Self {
        let wanted = Arc::new(AtomicU32::new(0));
        let (shared, controller) = (wanted.clone(), controller.0 as isize);
        Self { wanted, thread: std::thread::spawn(move || run(&shared, controller)) }
    }

    pub fn show(&self, metrics: [bool; Metric::ALL.len()]) {
        let bits = metrics.iter().enumerate().fold(0, |bits, (i, &on)| bits | (on as u32) << i);
        if self.wanted.swap(bits, Ordering::Relaxed) != bits {
            self.thread.thread().unpark();
        }
    }
}

fn has(bits: u32, m: Metric) -> bool {
    bits >> m as u32 & 1 != 0
}

fn run(wanted: &AtomicU32, controller: isize) {
    let mut bits = 0;
    let mut counters = None;
    loop {
        let now = wanted.load(Ordering::Relaxed);
        if now == 0 {
            (bits, counters) = (0, None);
            park();
            continue;
        }
        if now != bits {
            bits = now;
            counters = Some(Counters::open(bits));
            // A load is measured between two moments, so the first number takes a while.
            park_timeout(Duration::from_millis(400));
            continue;
        }
        if let Some(c) = &mut counters {
            let sample = Box::into_raw(Box::new(c.read()));
            unsafe {
                if PostMessageW(Some(HWND(controller as _)), WM_SAMPLE, WPARAM(0), LPARAM(sample as isize)).is_err() {
                    drop(Box::from_raw(sample));
                }
            }
        }
        park_timeout(EVERY);
    }
}

/// The performance counters of Windows that are in use.
struct Counters {
    bits: u32,
    query: PDH_HQUERY,
    all: HashMap<Metric, PDH_HCOUNTER>,
    times: (u64, u64),
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Counters {
    fn open(bits: u32) -> Self {
        let mut out = Self { bits, query: Default::default(), all: HashMap::new(), times: cpu_times() };
        let paths = [
            (Metric::Gpu, w!(r"\GPU Engine(*)\Utilization Percentage")),
            (Metric::Disk, w!(r"\PhysicalDisk(*)\% Idle Time")),
            (Metric::Network, w!(r"\Network Interface(*)\Bytes Total/sec")),
            (Metric::SystemTemp, w!(r"\Thermal Zone Information(*)\High Precision Temperature")),
        ];
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut out.query) != 0 {
                return out;
            }
            for (m, path) in paths.into_iter().filter(|(m, _)| has(bits, *m)) {
                let mut counter = Default::default();
                if PdhAddEnglishCounterW(out.query, path, 0, &mut counter) == 0 {
                    out.all.insert(m, counter);
                }
            }
            if !out.all.is_empty() {
                PdhCollectQueryData(out.query);
            }
        }
        out
    }

    fn read(&mut self) -> Sample {
        if !self.all.is_empty() {
            unsafe { PdhCollectQueryData(self.query) };
        }
        let mut out = Sample::default();
        let bits = self.bits;
        for m in Metric::ALL.into_iter().filter(|m| has(bits, *m)) {
            out[m as usize] = match m {
                Metric::Cpu => self.cpu(),
                Metric::Ram => ram(),
                Metric::Gpu => self.gpu(),
                // Of several disks or connections, the busiest one counts.
                Metric::Disk => highest(self.values(m).into_iter().filter(|v| v.0 != "_Total").map(|v| 100.0 - v.1)).map(|v| v.max(0.0)),
                Metric::Network => highest(self.values(m).into_iter().map(|v| v.1)),
                // In tenths of a Kelvin. Some PCs report nonsense for zones without a sensor.
                Metric::SystemTemp => {
                    highest(self.values(m).into_iter().map(|v| v.1 / 10.0 - 273.15).filter(|v| (5.0..125.0).contains(v)))
                }
                Metric::Storage => storage(),
                Metric::GpuTemp => gpu_temperature(),
                Metric::Battery => battery(),
            };
        }
        out
    }

    fn cpu(&mut self) -> Option<f32> {
        let now = cpu_times();
        let (idle, total) = (now.0.wrapping_sub(self.times.0), now.1.wrapping_sub(self.times.1));
        self.times = now;
        (total > 0).then(|| (100.0 - idle as f32 / total as f32 * 100.0).clamp(0.0, 100.0))
    }

    /// The load of the busiest part of the graphics card, like in Task Manager. Every process has
    /// its own number for every part.
    fn gpu(&self) -> Option<f32> {
        let mut parts: HashMap<String, f64> = HashMap::new();
        for (name, value) in self.values(Metric::Gpu) {
            let part = name.find("luid_").map_or(name.as_str(), |i| &name[i..]);
            *parts.entry(part.to_string()).or_default() += value;
        }
        highest(parts.into_values()).map(|v| v.min(100.0))
    }

    /// The names and values of all instances of a counter.
    fn values(&self, m: Metric) -> Vec<(String, f64)> {
        let Some(&counter) = self.all.get(&m) else { return Vec::new() };
        let (mut size, mut count) = (0, 0);
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None) != PDH_MORE_DATA {
                return Vec::new();
            }
            // The names come after the items in the same buffer. It is made of items to be aligned.
            let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); size as usize / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() + 1];
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items.as_mut_ptr())) != 0 {
                return Vec::new();
            }
            let good = |i: &&PDH_FMT_COUNTERVALUE_ITEM_W| matches!(i.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA);
            let read = |i: &PDH_FMT_COUNTERVALUE_ITEM_W| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue);
            items[..count as usize].iter().filter(good).map(read).collect()
        }
    }
}

fn highest(values: impl Iterator<Item = f64>) -> Option<f32> {
    values.filter(|v| v.is_finite()).reduce(f64::max).map(|v| v as f32)
}

/// The time that all cores were idle, and the time that passed.
fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return (0, 0);
    }
    let n = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // The kernel time includes the idle time.
    (n(idle), n(kernel) + n(user))
}

fn ram() -> Option<f32> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some(m.dwMemoryLoad as f32)
}

/// How full the drive with Windows is.
fn storage() -> Option<f32> {
    let drive = super::wide(&format!("{}\\", std::env::var("SystemDrive").unwrap_or("C:".into())));
    let (mut total, mut free) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(PCWSTR(drive.as_ptr()), None, Some(&mut total), Some(&mut free)) }.ok()?;
    (total > 0).then(|| (100.0 - free as f64 / total as f64 * 100.0) as f32)
}

fn battery() -> Option<f32> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128 is "no battery", and 255 is "unknown".
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent as f32)
}

/// The temperature of the warmest graphics card, from its driver, like in Task Manager.
fn gpu_temperature() -> Option<f32> {
    let mut adapters = [D3DKMT_ADAPTERINFO::default(); 16];
    let mut list = D3DKMT_ENUMADAPTERS2 { NumAdapters: adapters.len() as u32, pAdapters: adapters.as_mut_ptr() };
    if unsafe { D3DKMTEnumAdapters2(&mut list) }.is_err() {
        return None;
    }
    let read = |a: &D3DKMT_ADAPTERINFO| {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut ask = D3DKMT_QUERYADAPTERINFO {
            hAdapter: a.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: &mut data as *mut _ as _,
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let ok = unsafe { D3DKMTQueryAdapterInfo(&mut ask) }.is_ok();
        unsafe { _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter }) };
        // In tenths of a degree. Drivers that don't know say 0.
        (ok && data.Temperature > 0).then_some(data.Temperature as f64 / 10.0)
    };
    // All are visited, so all are closed.
    let all: Vec<f64> = adapters[..(list.NumAdapters as usize).min(16)].iter().filter_map(read).collect();
    highest(all.into_iter())
}

/// Reads everything once, for the smoke test.
pub fn sample() -> Sample {
    let mut c = Counters::open(u32::MAX);
    std::thread::sleep(Duration::from_millis(400));
    c.read()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_pc() {
        let s = sample();
        println!("{s:?}");
        for m in [Metric::Cpu, Metric::Ram, Metric::Storage] {
            assert!((0.0..=100.0).contains(&s[m as usize].unwrap()), "{m:?}");
        }
    }
}
