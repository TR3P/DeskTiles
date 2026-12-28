//! Dates and times without time zones. A time is a number of seconds, counted from the start of
//! 1970 on the clock of whichever place it belongs to.

pub const DAY: i64 = 86_400;

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// A day, counted from January 1, 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(pub i64);

impl Date {
    /// A day of a month that must exist.
    pub fn new(year: i64, month: i64, day: i64) -> Self {
        // Counts years from March, so the leap day comes last.
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        Date(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
    }

    /// Like `new`, or None for a day like February 30.
    pub fn checked(year: i64, month: i64, day: i64) -> Option<Self> {
        ((1..=12).contains(&month) && (1..=days_in(year, month)).contains(&day)).then(|| Self::new(year, month, day))
    }

    pub fn of(time: i64) -> Self {
        Date(time.div_euclid(DAY))
    }

    /// Midnight at the start of the day.
    pub fn time(self) -> i64 {
        self.0 * DAY
    }

    /// Year, month and day.
    pub fn parts(self) -> (i64, i64, i64) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + (month <= 2) as i64, month, doy - (153 * mp + 2) / 5 + 1)
    }

    /// 0 is Sunday.
    pub fn weekday(self) -> i64 {
        (self.0 + 4).rem_euclid(7)
    }

    /// The first day of the week that this day is in. `first` is the weekday that weeks start with.
    pub fn week_start(self, first: i64) -> Self {
        Date(self.0 - (self.weekday() - first).rem_euclid(7))
    }

    pub fn weekday_name(self) -> &'static str {
        DAYS[self.weekday() as usize]
    }

    pub fn month_name(self) -> &'static str {
        MONTHS[self.parts().1 as usize - 1]
    }
}

pub fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The year and month that are some months later. Months count from 1.
pub fn add_months(year: i64, month: i64, by: i64) -> (i64, i64) {
    let m = year * 12 + month - 1 + by;
    (m.div_euclid(12), m.rem_euclid(12) + 1)
}

/// `Monday, December 28`
pub fn long_date(d: Date) -> String {
    format!("{}, {} {}", d.weekday_name(), d.month_name(), d.parts().2)
}

fn hour12(hour: i64) -> i64 {
    (hour + 11) % 12 + 1
}

/// The time of a clock tile: `10:42`. A 12-hour clock leaves out AM and PM.
pub fn clock_time(time: i64, hours24: bool, seconds: bool) -> String {
    let s = time.rem_euclid(DAY);
    let (h, m) = (s / 3600, s / 60 % 60);
    let h = if hours24 { format!("{h:02}") } else { hour12(h).to_string() };
    if seconds { format!("{h}:{m:02}:{:02}", s % 60) } else { format!("{h}:{m:02}") }
}

/// The time of an event: `11:00 AM`, or `11:00`.
pub fn event_time(time: i64, hours24: bool) -> String {
    let am = if time.rem_euclid(DAY) < DAY / 2 { "AM" } else { "PM" };
    let t = clock_time(time, hours24, false);
    if hours24 { t } else { format!("{t} {am}") }
}

/// A full hour: `12 PM`, or `12:00`.
pub fn hour(time: i64, hours24: bool) -> String {
    let h = time.rem_euclid(DAY) / 3600;
    if hours24 { format!("{h:02}:00") } else { format!("{} {}", hour12(h), if h < 12 { "AM" } else { "PM" }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_survive_the_round_trip() {
        assert_eq!(Date::new(1970, 1, 1), Date(0));
        assert_eq!(Date::new(2000, 3, 1), Date(11_017));
        for n in (-200_000..200_000).step_by(17) {
            let (y, m, d) = Date(n).parts();
            assert_eq!(Date::checked(y, m, d), Some(Date(n)));
        }
        assert_eq!((Date::checked(2026, 2, 29), Date::checked(2026, 13, 1)), (None, None));
        assert!(Date::checked(2028, 2, 29).is_some());
    }

    #[test]
    fn names_and_weeks() {
        let d = Date::new(2026, 12, 28);
        assert_eq!(long_date(d), "Monday, December 28");
        assert_eq!(d.week_start(0), Date::new(2026, 12, 27));
        assert_eq!(d.week_start(1), d);
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -13), (2024, 12));
    }

    #[test]
    fn times() {
        let at = |h: i64, m: i64| Date::new(2026, 12, 28).time() + h * 3600 + m * 60 + 5;
        assert_eq!(clock_time(at(22, 42), false, false), "10:42");
        assert_eq!(clock_time(at(0, 7), false, true), "12:07:05");
        assert_eq!(clock_time(at(0, 7), true, false), "00:07");
        assert_eq!((event_time(at(12, 0), false), event_time(at(9, 30), true)), ("12:00 PM".into(), "09:30".into()));
        assert_eq!((hour(at(0, 0), false), hour(at(13, 0), false), hour(at(9, 0), true)), ("12 AM".into(), "1 PM".into(), "09:00".into()));
    }
}
