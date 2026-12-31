//! Reads the Recycle Bin, puts items back and empties it. All of that happens on a thread of its own,
//! because it can take a while and Windows may ask something. It sleeps while no tile shows the bin.
use super::app::{WM_BIN, WM_BIN_CHANGED};
use super::{clock, log};
use desktiles_core::recycle::{Contents, Item, Sort, MOST};
use desktiles_core::tiles::News;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::{s, w, Interface, Result};
use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, PostMessageW, SW_SHOWNORMAL};

/// Windows tells about most changes. This is for the others.
const EVERY: Duration = Duration::from_secs(30);
/// Deleting many files makes many messages, so the reading waits a little for the rest.
const PAUSE: Duration = Duration::from_millis(150);

/// System.Recycle.DateDeleted
const DATE_DELETED: PROPERTYKEY =
    PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871), pid: 3 };

enum Job {
    /// Whether a tile shows the bin.
    Show(bool),
    Read,
    Restore(String),
    Empty,
    Open,
}

/// What the thread sends back.
pub enum Answer {
    Contents(std::result::Result<Contents, String>),
    /// Something that was asked for did not work.
    Problem(&'static str),
}

pub struct Bin {
    controller: HWND,
    jobs: Option<Sender<Job>>,
    shown: bool,
    watch: u32,
    contents: Option<std::result::Result<Contents, String>>,
    read_at: i64,
    /// Items deleted since then are lit up, until a moment.
    lit: Option<(i64, Instant)>,
    /// Goes up with every change, so tiles know that they are out of date.
    pub version: u64,
}

impl Bin {
    pub fn new(controller: HWND) -> Self {
        Self { controller, jobs: None, shown: false, watch: 0, contents: None, read_at: 0, lit: None, version: 0 }
    }

    fn send(&mut self, job: Job) {
        let controller = self.controller.0 as isize;
        let jobs = self.jobs.get_or_insert_with(|| {
            let (send, receive) = channel();
            std::thread::spawn(move || run(receive, controller));
            send
        });
        _ = jobs.send(job);
    }

    /// Starts and stops reading.
    pub fn show(&mut self, shown: bool) {
        if self.lit.is_some_and(|l| l.1 <= Instant::now()) {
            self.lit = None;
            self.version += 1;
        }
        if self.shown == shown {
            return;
        }
        self.shown = shown;
        self.send(Job::Show(shown));
        if shown {
            self.watch = watch(self.controller).unwrap_or_else(|e| {
                log::add(&format!("Recycle Bin changes are not announced: {e}"));
                0
            });
        } else {
            unsafe { _ = SHChangeNotifyDeregister(std::mem::take(&mut self.watch)) };
            // What comes in meanwhile is not new when a tile shows it again.
            (self.contents, self.lit) = (None, None);
        }
    }

    pub fn read(&mut self) {
        if self.shown {
            self.send(Job::Read);
        }
    }

    pub fn restore(&mut self, item: &Item) {
        self.send(Job::Restore(item.id.clone()));
    }

    pub fn empty(&mut self) {
        self.send(Job::Empty);
    }

    /// Opens the Recycle Bin in Explorer.
    pub fn open(&mut self) {
        self.send(Job::Open);
    }

    pub fn arrived(&mut self, contents: std::result::Result<Contents, String>) {
        let now = clock::local(clock::utc());
        if let (Some(Ok(old)), Ok(new)) = (&self.contents, &contents) {
            if new.items.iter().any(|n| n.deleted >= self.read_at - 1 && !old.items.iter().any(|o| o.id == n.id)) {
                let since = self.lit.map_or(self.read_at - 1, |l| l.0);
                self.lit = Some((since, Instant::now() + Duration::from_secs(3)));
            }
        }
        if let (Err(e), false) = (&contents, matches!(self.contents, Some(Err(_)))) {
            log::add(&format!("Recycle Bin: {e}"));
        }
        self.read_at = now;
        self.contents = Some(contents);
        self.version += 1;
    }

    pub fn contents(&self) -> News<'_, Contents> {
        match &self.contents {
            None => News::Loading,
            Some(Err(_)) => News::Failed,
            Some(Ok(c)) => News::Here(c),
        }
    }

    pub fn lit(&self) -> Option<i64> {
        self.lit.map(|l| l.0)
    }
}

/// The Recycle Bin of all drives.
pub fn folder() -> Result<IShellItem> {
    unsafe { SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) }
}

/// Asks for a message to our window whenever something in the bin changes.
fn watch(window: HWND) -> Result<u32> {
    unsafe {
        let pidl = SHGetIDListFromObject(&folder()?)?;
        let entry = SHChangeNotifyEntry { pidl, fRecursive: true.into() };
        // A recycled file is only announced as an extended event.
        let events = SHCNE_EXTENDED_EVENT | SHCNE_CREATE | SHCNE_DELETE | SHCNE_MKDIR | SHCNE_RMDIR | SHCNE_UPDATEDIR | SHCNE_UPDATEITEM;
        let id = SHChangeNotifyRegister(
            window, SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_NewDelivery, events.0 as i32, WM_BIN_CHANGED, 1, &entry,
        );
        CoTaskMemFree(Some(pidl as _));
        if id == 0 { Err(windows::core::Error::from_win32()) } else { Ok(id) }
    }
}

/// Lets go of the details of a change. Only that there was one matters.
pub fn changed(wp: WPARAM, lp: LPARAM) {
    unsafe {
        let lock = SHChangeNotification_Lock(HANDLE(wp.0 as _), lp.0 as u32, None, None);
        if !lock.is_invalid() {
            _ = SHChangeNotification_Unlock(HANDLE(lock.0));
        }
    }
}

fn run(jobs: Receiver<Job>, controller: isize) {
    let answer = |a: Answer| unsafe {
        let a = Box::into_raw(Box::new(a));
        if PostMessageW(Some(HWND(controller as _)), WM_BIN, WPARAM(0), LPARAM(a as isize)).is_err() {
            drop(Box::from_raw(a));
        }
    };
    let (mut shown, mut last) = (false, None);
    loop {
        let first = match if shown { jobs.recv_timeout(EVERY) } else { jobs.recv().map_err(Into::into) } {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) if totals().ok() == last => continue,
            Err(RecvTimeoutError::Timeout) => Job::Read,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if matches!(first, Job::Read) {
            std::thread::sleep(PAUSE);
        }
        unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for job in std::iter::once(first).chain(jobs.try_iter().collect::<Vec<_>>()) {
            match job {
                Job::Show(on) => shown = on,
                Job::Read => {}
                Job::Open => _ = unsafe { ShellExecuteW(None, w!("open"), w!("shell:RecycleBinFolder"), None, None, SW_SHOWNORMAL) },
                Job::Restore(id) => {
                    if let Err(e) = restore(&id) {
                        log::add(&format!("Restore: {e}"));
                        answer(Answer::Problem("That item could not be restored. Open the Recycle Bin to try it there."));
                    }
                }
                Job::Empty => {
                    // The tile has asked already.
                    if let Err(e) = unsafe { SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION) } {
                        log::add(&format!("Empty: {e}"));
                        answer(Answer::Problem("The Recycle Bin could not be emptied completely."));
                    }
                }
            }
        }
        if shown {
            last = totals().ok();
            answer(Answer::Contents(read().map_err(|e| e.to_string())));
        }
        unsafe { CoUninitialize() };
    }
}

/// How many items there are, and their size in bytes.
fn totals() -> Result<(u64, u64)> {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(None, &mut info)? };
    Ok((info.i64NumItems.max(0) as u64, info.i64Size.max(0) as u64))
}

fn items() -> Result<impl Iterator<Item = IShellItem2>> {
    let all: IEnumShellItems = unsafe { folder()?.BindToHandler(None, &BHID_EnumItems)? };
    Ok(std::iter::from_fn(move || {
        let mut next = [None];
        unsafe { all.Next(&mut next, None).ok()? };
        next[0].take()?.cast().ok()
    }))
}

fn name(item: &IShellItem2, kind: SIGDN) -> Result<String> {
    unsafe {
        let text = item.GetDisplayName(kind)?;
        let out = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0 as _));
        Ok(out)
    }
}

/// UTC, in seconds since 1970.
fn seconds(t: FILETIME) -> i64 {
    let ticks = (t.dwHighDateTime as i64) << 32 | t.dwLowDateTime as i64;
    ticks / 10_000_000 - 11_644_473_600
}

pub fn read() -> Result<Contents> {
    let (count, bytes) = totals()?;
    // Dates first, since a full bin has thousands of items and only a few are shown.
    let mut all: Vec<_> = items()?.map(|i| (unsafe { i.GetFileTime(&DATE_DELETED) }.map_or(0, seconds), i)).collect();
    all.sort_by_key(|i| std::cmp::Reverse(i.0));
    all.truncate(MOST);
    let describe = |(deleted, item): (i64, IShellItem2)| {
        let id = name(&item, SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        // Zip files are both.
        let kind = unsafe { item.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM) }.unwrap_or_default();
        let sort = if kind == SFGAO_FOLDER { Sort::Folder } else { Sort::of(&id) };
        // This is the whole path where it was, with or without the extension as set in Explorer.
        let shown = name(&item, SIGDN_NORMALDISPLAY).ok()?;
        let shown = shown.rsplit('\\').next().unwrap_or(&shown).to_string();
        Some(Item { name: shown, id, sort, deleted: clock::local(deleted) })
    };
    Ok(Contents { count, bytes, items: all.into_iter().filter_map(describe).collect() })
}

/// Does what Restore does in the menu of the item, so Windows asks before it replaces anything.
pub fn restore(id: &str) -> Result<()> {
    let found = items()?.find(|i| name(i, SIGDN_DESKTOPABSOLUTEPARSING).is_ok_and(|n| n == id));
    let Some(item) = found else { return Ok(()) };
    unsafe {
        let menu: IContextMenu = item.BindToHandler(None, &BHID_SFUIObject)?;
        let popup = CreatePopupMenu()?;
        let done = menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL).ok().and_then(|_| {
            menu.InvokeCommand(&CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                // Without this, it would go on after this thread let go of the item.
                fMask: SEE_MASK_NOASYNC,
                lpVerb: s!("undelete"),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            })
        });
        _ = DestroyMenu(popup);
        done
    }
}
