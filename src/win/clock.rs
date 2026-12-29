//! The time now, and how this PC turns UTC into local time.
use desktiles_core::date::Date;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::*;
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

/// UTC, in seconds since 1970.
pub fn utc() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_secs() as i64)
}

/// The local time at a moment of UTC, with the rules for summer time of that day.
pub fn local(utc: i64) -> i64 {
    let (day, second) = (Date::of(utc), utc.rem_euclid(86_400));
    let (year, month, dom) = day.parts();
    let from = SYSTEMTIME {
        wYear: year.clamp(1601, 30_000) as u16,
        wMonth: month as u16,
        wDay: dom as u16,
        wHour: (second / 3600) as u16,
        wMinute: (second / 60 % 60) as u16,
        wSecond: (second % 60) as u16,
        ..Default::default()
    };
    let mut to = SYSTEMTIME::default();
    if unsafe { SystemTimeToTzSpecificLocalTime(None, &from, &mut to) }.is_err() {
        return utc;
    }
    let day = Date::new(to.wYear.into(), to.wMonth.into(), to.wDay.into());
    day.time() + to.wHour as i64 * 3600 + to.wMinute as i64 * 60 + to.wSecond as i64
}

/// A number from the user's regional settings.
fn setting(which: u32) -> u32 {
    let mut value = [0u16; 2];
    unsafe {
        let text = std::slice::from_raw_parts_mut(value.as_mut_ptr(), 2);
        if GetLocaleInfoEx(None, which | LOCALE_RETURN_NUMBER, Some(text)) == 0 {
            return 0;
        }
    }
    value[0] as u32 | (value[1] as u32) << 16
}

pub fn uses_24_hours() -> bool {
    setting(LOCALE_ITIME) == 1
}

/// Windows counts weekdays from Monday.
pub fn starts_on_monday() -> bool {
    setting(LOCALE_IFIRSTDAYOFWEEK) == 0
}

/// Only a few places use Fahrenheit, and the main one is the one with its own measures.
pub fn uses_celsius() -> bool {
    setting(LOCALE_IMEASURE) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_is_near_utc_on_any_day() {
        for t in (0..2_000_000_000).step_by(12_345_677) {
            let shift = local(t) - t;
            assert!(shift.abs() <= 14 * 3600 && shift % 900 == 0, "{t} {shift}");
        }
    }
}
