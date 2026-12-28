//! Reads calendars in the iCalendar format (RFC 5545), and works out when events repeat.
use crate::date::{add_months, days_in, Date, DAY};
use std::collections::{HashMap, HashSet};

/// A moment as a calendar states it: seconds on the clock of some time zone.
#[derive(Clone, Debug, PartialEq)]
struct When {
    wall: i64,
    zone: Zone,
}

#[derive(Clone, Debug, PartialEq)]
enum Zone {
    Utc,
    /// The time zone of whoever looks. Also used for whole days.
    Local,
    Named(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Every {
    Day,
    Week,
    Month,
    Year,
}

/// How an event repeats.
#[derive(Clone, Debug, PartialEq)]
struct Rule {
    every: Every,
    interval: i64,
    count: Option<usize>,
    until: Option<When>,
    /// The weekday, and which one of the month or year. 0 is all of them, and -1 is the last.
    days: Vec<(i64, i64)>,
    month_days: Vec<i64>,
    months: Vec<i64>,
    positions: Vec<i64>,
    week_start: i64,
}

#[derive(Clone, Debug)]
struct Event {
    uid: String,
    title: String,
    start: When,
    seconds: i64,
    all_day: bool,
    rule: Option<Rule>,
    extra: Vec<When>,
    except: Vec<When>,
    /// This event takes the place of the one that was planned for then.
    replaces: Option<When>,
    cancelled: bool,
}

/// Since when a time zone has been this far ahead of UTC.
#[derive(Clone, Debug)]
struct Shift {
    start: i64,
    offset: i64,
    rule: Option<Rule>,
    extra: Vec<i64>,
}

/// One event on the clock of whoever looks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Occurrence {
    /// Whole days come first.
    pub timed: bool,
    pub start: i64,
    pub end: i64,
    pub title: String,
}

#[derive(Clone, Debug, Default)]
pub struct Calendar {
    events: Vec<Event>,
    zones: HashMap<String, Vec<Shift>>,
}

/// One line: a name, its parameters, and a value.
struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

/// Joins the lines that were folded because they were long.
fn lines(text: &str) -> Vec<Line> {
    let mut whole: Vec<String> = Vec::new();
    for l in text.lines() {
        match (l.strip_prefix([' ', '\t']), whole.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => whole.push(l.to_string()),
        }
    }
    whole.iter().filter_map(|l| split(l)).collect()
}

fn split(line: &str) -> Option<Line> {
    // A quoted parameter may hold a colon or a semicolon.
    let mut quoted = false;
    let mut cuts = Vec::new();
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => cuts.push(i),
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    cuts.push(colon);
    let params = cuts.windows(2).filter_map(|c| {
        let (key, value) = line[c[0] + 1..c[1]].split_once('=')?;
        Some((key.to_ascii_uppercase(), value.trim_matches('"').to_string()))
    });
    Some(Line { name: line[..cuts[0]].to_ascii_uppercase(), params: params.collect(), value: line[colon + 1..].to_string() })
}

impl Line {
    /// The moments in the value, and whether they are whole days.
    fn moments(&self) -> Vec<(When, bool)> {
        let zone = self.params.iter().find(|p| p.0 == "TZID").map(|p| p.1.as_str());
        // A period is a start and an end. Only the start matters here.
        self.value.split(',').filter_map(|v| moment(v.split('/').next()?, zone)).collect()
    }
}

/// Reads `20261228`, `20261228T110000` or `20261228T110000Z`.
fn moment(text: &str, zone: Option<&str>) -> Option<(When, bool)> {
    let text = text.trim();
    let number = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
    };
    let day = Date::checked(number(0, 4)?, number(4, 6)?, number(6, 8)?)?.time();
    if text.len() == 8 {
        return Some((When { wall: day, zone: Zone::Local }, true));
    }
    let time = number(9, 11)? * 3600 + number(11, 13)? * 60 + number(13, 15).unwrap_or(0);
    let zone = match zone {
        _ if text.ends_with('Z') => Zone::Utc,
        Some(z) => Zone::Named(z.to_string()),
        None => Zone::Local,
    };
    Some((When { wall: day + time, zone }, false))
}

/// Reads a length such as `PT1H30M` or `P1D`.
fn duration(text: &str) -> Option<i64> {
    let (sign, text) = match text.trim().strip_prefix('-') {
        Some(t) => (-1, t),
        None => (1, text.trim().trim_start_matches('+')),
    };
    let (mut total, mut n) = (0i64, 0i64);
    for c in text.strip_prefix('P')?.chars() {
        let unit = match c {
            '0'..='9' => {
                n = n.checked_mul(10)?.checked_add(c as i64 - '0' as i64)?;
                continue;
            }
            'T' => 0,
            'W' => 7 * DAY,
            'D' => DAY,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(unit)?)?;
        n = 0;
    }
    Some(sign * total)
}

/// Reads `-0500` as seconds.
fn offset(text: &str) -> Option<i64> {
    let sign = if text.starts_with('-') { -1 } else { 1 };
    let digits = text.trim().trim_start_matches(['+', '-']);
    let part = |i: usize| digits.get(i..i + 2)?.parse::<i64>().ok();
    Some(sign * (part(0)? * 3600 + part(2)? * 60 + part(4).unwrap_or(0)))
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            (_, Some('n' | 'N')) => out.push(' '),
            (_, Some(c)) => out.push(c),
            ('\\', None) => {}
            (c, None) => out.push(c),
        }
    }
    out.trim().to_string()
}

fn weekday(text: &str) -> Option<i64> {
    ["SU", "MO", "TU", "WE", "TH", "FR", "SA"].iter().position(|d| *d == text).map(|i| i as i64)
}

impl Rule {
    /// None for rules that this doesn't know, such as every hour. The event then shows once.
    fn parse(text: &str) -> Option<Self> {
        let mut rule = Rule {
            every: Every::Day,
            interval: 1,
            count: None,
            until: None,
            days: Vec::new(),
            month_days: Vec::new(),
            months: Vec::new(),
            positions: Vec::new(),
            week_start: 1,
        };
        let mut known = false;
        for part in text.trim().to_ascii_uppercase().split(';') {
            let Some((key, value)) = part.split_once('=') else { continue };
            let numbers = || value.split(',').filter_map(|v| v.trim().parse::<i64>().ok()).collect::<Vec<_>>();
            match key {
                "FREQ" => {
                    rule.every = match value {
                        "DAILY" => Every::Day,
                        "WEEKLY" => Every::Week,
                        "MONTHLY" => Every::Month,
                        "YEARLY" => Every::Year,
                        _ => return None,
                    };
                    known = true;
                }
                "INTERVAL" => rule.interval = value.parse::<i64>().ok()?.clamp(1, 10_000),
                "COUNT" => rule.count = Some(value.parse().ok()?),
                "UNTIL" => {
                    let (mut when, whole_day) = moment(value, None)?;
                    // The last day counts in full.
                    when.wall += if whole_day { DAY - 1 } else { 0 };
                    rule.until = Some(when);
                }
                "BYDAY" => {
                    for d in value.split(',') {
                        let d = d.trim();
                        let day = weekday(d.get(d.len().checked_sub(2)?..)?)?;
                        let nth = &d[..d.len() - 2];
                        rule.days.push((day, if nth.is_empty() { 0 } else { nth.parse().ok()? }));
                    }
                }
                "BYMONTHDAY" => rule.month_days = numbers(),
                "BYMONTH" => rule.months = numbers(),
                "BYSETPOS" => rule.positions = numbers(),
                "WKST" => rule.week_start = weekday(value)?,
                "BYWEEKNO" | "BYYEARDAY" | "BYHOUR" | "BYMINUTE" | "BYSECOND" => return None,
                _ => {}
            }
        }
        known.then_some(rule)
    }

    /// The days of one month that fit. `day` is used when the rule names none.
    fn in_month(&self, year: i64, month: i64, day: i64) -> Vec<Date> {
        let last = days_in(year, month);
        let mut out: Vec<Date> = (1..=last)
            .filter(|&d| {
                let by_number = self.month_days.iter().any(|&m| m == d || m == d - last - 1);
                let date = Date::new(year, month, d);
                let by_name = self.days.iter().any(|&(w, nth)| {
                    w == date.weekday() && (nth == 0 || nth == (d - 1) / 7 + 1 || nth == -((last - d) / 7 + 1))
                });
                match (self.month_days.is_empty(), self.days.is_empty()) {
                    (true, true) => d == day,
                    (false, true) => by_number,
                    (true, false) => by_name,
                    (false, false) => by_number && by_name,
                }
            })
            .map(|d| Date::new(year, month, d))
            .collect();
        out.dedup();
        out
    }

    /// The days of the period that is `n` steps after the one that `start` is in.
    fn period(&self, start: Date, n: i64) -> Vec<Date> {
        let (year, month, day) = start.parts();
        let step = n * self.interval;
        let mut days = match self.every {
            Every::Day => vec![Date(start.0 + step)],
            Every::Week => {
                let first = Date(start.week_start(self.week_start).0 + 7 * step);
                let on = |d: &Date| match self.days.is_empty() {
                    true => d.weekday() == start.weekday(),
                    false => self.days.iter().any(|w| w.0 == d.weekday()),
                };
                (0..7).map(|i| Date(first.0 + i)).filter(on).collect()
            }
            Every::Month => {
                let (y, m) = add_months(year, month, step);
                self.in_month(y, m, day)
            }
            Every::Year => {
                let y = year + step;
                if self.months.is_empty() && !self.days.is_empty() && self.month_days.is_empty() {
                    self.in_year(y)
                } else {
                    let own = [month];
                    let all: Vec<i64> = (1..=12).collect();
                    let months = match (self.months.is_empty(), self.month_days.is_empty()) {
                        (false, _) => &self.months[..],
                        (true, false) => &all[..],
                        (true, true) => &own[..],
                    };
                    months.iter().filter(|m| (1..=12).contains(*m)).flat_map(|&m| self.in_month(y, m, day)).collect()
                }
            }
        };
        days.retain(|d| {
            let (y, m, dom) = d.parts();
            let by_day = self.every != Every::Day
                || (self.days.is_empty() || self.days.iter().any(|w| w.0 == d.weekday()))
                    && (self.month_days.is_empty() || self.month_days.iter().any(|&n| n == dom || n == dom - days_in(y, m) - 1));
            by_day && (self.months.is_empty() || self.months.contains(&m))
        });
        days.sort();
        days.dedup();
        if !self.positions.is_empty() {
            let len = days.len() as i64;
            let picked = self.positions.iter().filter_map(|&p| {
                let i = if p > 0 { p - 1 } else { len + p };
                days.get(usize::try_from(i).ok()?).copied()
            });
            days = picked.collect();
            days.sort();
            days.dedup();
        }
        days
    }

    /// Every given weekday of a year, or the nth one.
    fn in_year(&self, year: i64) -> Vec<Date> {
        let (first, last) = (Date::new(year, 1, 1), Date::new(year, 12, 31));
        let fits = |d: &Date| {
            self.days.iter().any(|&(w, nth)| {
                w == d.weekday() && (nth == 0 || nth == (d.0 - first.0) / 7 + 1 || nth == -((last.0 - d.0) / 7 + 1))
            })
        };
        (first.0..=last.0).map(Date).filter(fits).collect()
    }

    /// The period that a time is in, and a little before it.
    fn period_near(&self, start: Date, to: Date) -> i64 {
        let days = to.0 - start.0;
        let length = match self.every {
            Every::Day => 1,
            Every::Week => 7,
            Every::Month => 31,
            Every::Year => 366,
        };
        (days / (length * self.interval) - 1).max(0)
    }

    /// Every start from `from` until before `to`, on the clock of the event. `ended` says whether a
    /// start is past the end of the rule.
    fn starts(&self, start: i64, from: i64, to: i64, ended: impl Fn(i64) -> bool) -> Vec<i64> {
        let (day, time) = (Date::of(start), start.rem_euclid(DAY));
        let mut out = Vec::new();
        // With a limited number of times, all of them have to be counted.
        let first = if self.count.is_some() { 0 } else { self.period_near(day, Date::of(from)) };
        let mut seen = 0;
        // Rules such as "February 30" never come true.
        for n in first..first + 40_000 {
            let last_of_period = match self.every {
                Every::Day => day.0 + n * self.interval,
                Every::Week => day.week_start(self.week_start).0 + 7 * n * self.interval,
                Every::Month => day.0 + 28 * n * self.interval - 31,
                Every::Year => day.0 + 365 * n * self.interval - 366,
            };
            if last_of_period * DAY >= to {
                break;
            }
            for d in self.period(day, n) {
                let at = d.time() + time;
                if at < start {
                    continue;
                }
                seen += 1;
                if self.count.is_some_and(|c| seen > c) || ended(at) || at >= to {
                    return out;
                }
                if at >= from {
                    out.push(at);
                }
            }
        }
        out
    }
}

impl Calendar {
    /// Reads all it can. Fails only when the text is no calendar at all.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}').trim_start();
        if !text.get(..15).is_some_and(|t| t.eq_ignore_ascii_case("BEGIN:VCALENDAR")) {
            return Err("The link does not lead to a calendar.".into());
        }
        let mut out = Calendar::default();
        let mut open: Vec<(String, Vec<Line>)> = Vec::new();
        let mut shifts = Vec::new();
        for line in lines(text) {
            match line.name.as_str() {
                "BEGIN" => open.push((line.value.trim().to_ascii_uppercase(), Vec::new())),
                "END" => {
                    let Some((name, lines)) = open.pop() else { continue };
                    match name.as_str() {
                        "VEVENT" => out.events.extend(event(&lines)),
                        "STANDARD" | "DAYLIGHT" => shifts.extend(shift(&lines)),
                        "VTIMEZONE" => {
                            if let Some(id) = lines.iter().find(|l| l.name == "TZID") {
                                out.zones.insert(id.value.trim().to_string(), std::mem::take(&mut shifts));
                            }
                        }
                        _ => {}
                    }
                }
                _ => {
                    if let Some(o) = open.last_mut() {
                        o.1.push(line);
                    }
                }
            }
        }
        Ok(out)
    }

    /// How far a time zone is ahead of UTC at a time on its own clock. None if the file doesn't say.
    fn offset(&self, zone: &str, wall: i64) -> Option<i64> {
        let shifts = self.zones.get(zone)?;
        let latest = |s: &Shift| {
            let mut last = (s.start <= wall).then_some(s.start);
            last = last.max(s.extra.iter().copied().filter(|&t| t <= wall).max());
            if let Some(r) = &s.rule {
                let ended = |t: i64| r.until.as_ref().is_some_and(|u| t > u.wall + DAY);
                last = last.max(r.starts(s.start, wall - 800 * DAY, wall + 1, ended).pop());
            }
            last.map(|l| (l, s.offset))
        };
        // Before the first change, the first one is the best guess.
        shifts.iter().filter_map(latest).max().or_else(|| shifts.iter().map(|s| (s.start, s.offset)).min()).map(|s| s.1)
    }

    /// Turns a time into one on the clock of whoever looks. `local` does that for UTC.
    fn to_local(&self, wall: i64, zone: &Zone, local: &dyn Fn(i64) -> i64) -> i64 {
        match zone {
            Zone::Local => wall,
            Zone::Utc => local(wall),
            Zone::Named(z) => self.offset(z, wall).map_or(wall, |o| local(wall - o)),
        }
    }

    /// The events that overlap a span of local time, in order.
    pub fn between(&self, from: i64, to: i64, local: &dyn Fn(i64) -> i64) -> Vec<Occurrence> {
        let at = |w: &When| self.to_local(w.wall, &w.zone, local);
        let moved: HashSet<(&str, i64)> =
            self.events.iter().filter_map(|e| Some((e.uid.as_str(), at(e.replaces.as_ref()?)))).collect();
        let mut out = Vec::new();
        for e in self.events.iter().filter(|e| !e.cancelled) {
            let mut starts = vec![e.start.wall];
            if let Some(r) = &e.rule {
                // Wide enough for any difference between time zones.
                let window = (from - e.seconds - 2 * DAY, to + 2 * DAY);
                let until = r.until.as_ref().map(at);
                let ended = |t: i64| {
                    until.is_some_and(|u| if e.all_day { t > u } else { self.to_local(t, &e.start.zone, local) > u })
                };
                starts.extend(r.starts(e.start.wall, window.0, window.1, ended));
            }
            let mut starts: Vec<i64> = starts.into_iter().map(|w| self.to_local(w, &e.start.zone, local)).collect();
            starts.extend(e.extra.iter().map(at));
            starts.sort();
            starts.dedup();
            let except: HashSet<i64> = e.except.iter().map(at).collect();
            for start in starts {
                let end = start + e.seconds;
                let gone = except.contains(&start) || e.replaces.is_none() && moved.contains(&(e.uid.as_str(), start));
                if !gone && start < to && (end > from || start >= from) {
                    out.push(Occurrence { timed: !e.all_day, start, end, title: e.title.clone() });
                }
            }
        }
        out.sort();
        out
    }
}

fn event(lines: &[Line]) -> Option<Event> {
    let line = |name: &str| lines.iter().find(|l| l.name == name);
    let first = |name: &str| line(name)?.moments().into_iter().next();
    let all = |name: &str| lines.iter().filter(|l| l.name == name).flat_map(Line::moments).map(|m| m.0).collect();
    let (start, all_day) = first("DTSTART")?;
    let length = match (first("DTEND"), line("DURATION").and_then(|l| duration(&l.value))) {
        // Both are almost always in the same time zone.
        (Some((end, _)), _) if end.zone == start.zone => end.wall - start.wall,
        (_, Some(d)) => d,
        _ if all_day => DAY,
        _ => 0,
    };
    let title = line("SUMMARY").map_or(String::new(), |l| unescape(&l.value));
    Some(Event {
        uid: line("UID").map_or(String::new(), |l| l.value.clone()),
        title: if title.is_empty() { "Busy".into() } else { title },
        start,
        seconds: length.max(0),
        all_day,
        rule: line("RRULE").and_then(|l| Rule::parse(&l.value)),
        extra: all("RDATE"),
        except: all("EXDATE"),
        replaces: first("RECURRENCE-ID").map(|m| m.0),
        cancelled: line("STATUS").is_some_and(|l| l.value.trim().eq_ignore_ascii_case("CANCELLED")),
    })
}

fn shift(lines: &[Line]) -> Option<Shift> {
    let line = |name: &str| lines.iter().find(|l| l.name == name);
    Some(Shift {
        start: line("DTSTART")?.moments().first()?.0.wall,
        offset: offset(&line("TZOFFSETTO")?.value)?,
        rule: line("RRULE").and_then(|l| Rule::parse(&l.value)),
        extra: lines.iter().filter(|l| l.name == "RDATE").flat_map(Line::moments).map(|m| m.0.wall).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW_YORK: &str = "BEGIN:VTIMEZONE\r\nTZID:America/New_York\r\n\
        BEGIN:DAYLIGHT\r\nDTSTART:20070311T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\r\nEND:DAYLIGHT\r\n\
        BEGIN:STANDARD\r\nDTSTART:20071104T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\nEND:STANDARD\r\n\
        END:VTIMEZONE\r\n";

    fn calendar(events: &[&str]) -> Calendar {
        let events: String = events.iter().map(|e| format!("BEGIN:VEVENT\r\n{}\r\nEND:VEVENT\r\n", e.replace('\n', "\r\n"))).collect();
        Calendar::parse(&format!("BEGIN:VCALENDAR\r\n{NEW_YORK}{events}END:VCALENDAR\r\n")).unwrap()
    }
    /// The viewer is five hours behind UTC.
    fn local(utc: i64) -> i64 {
        utc - 5 * 3600
    }
    fn days(c: &Calendar, from: (i64, i64, i64), to: (i64, i64, i64)) -> Vec<String> {
        let t = |d: (i64, i64, i64)| Date::new(d.0, d.1, d.2).time();
        c.between(t(from), t(to), &local)
            .iter()
            .map(|o| {
                let (_, m, d) = Date::of(o.start).parts();
                let s = o.start.rem_euclid(DAY);
                format!("{m}/{d} {}:{:02}", s / 3600, s / 60 % 60)
            })
            .collect()
    }
    fn repeats(start: &str, rule: &str, from: (i64, i64, i64), to: (i64, i64, i64)) -> Vec<String> {
        days(&calendar(&[&format!("UID:a\nDTSTART:{start}\nDURATION:PT1H\nRRULE:{rule}")]), from, to)
    }

    #[test]
    fn single_events_in_every_kind_of_time() {
        let c = calendar(&[
            "SUMMARY:Team\\, sync\\nweekly me\n eting\nDTSTART;TZID=America/New_York:20261228T110000\nDTEND;TZID=America/New_York:20261228T113000",
            "SUMMARY:UTC\nDTSTART:20261228T190000Z\nDTEND:20261228T200000Z",
            "SUMMARY:Holiday\nDTSTART;VALUE=DATE:20261227\nDTEND;VALUE=DATE:20261229",
            "SUMMARY:Off\nSTATUS:CANCELLED\nDTSTART:20261228T190000Z",
            "SUMMARY:Broken\nDTSTART:2026XX28",
        ]);
        let from = Date::new(2026, 12, 28).time();
        let all = c.between(from, from + DAY, &local);
        let at = |h: i64| from + h * 1800;
        assert_eq!(all.len(), 3);
        assert_eq!((all[0].title.as_str(), all[0].timed, all[0].start), ("Holiday", false, from - DAY));
        assert_eq!((all[1].title.as_str(), all[1].start, all[1].end), ("Team, sync weekly meeting", at(22), at(23)));
        assert_eq!((all[2].title.as_str(), all[2].start), ("UTC", at(28)));
        // The holiday ended at midnight.
        assert!(c.between(from + DAY, from + 2 * DAY, &local).is_empty());
        assert!(Calendar::parse("<html>Sign in</html>").is_err());
    }

    #[test]
    fn repeats_by_day_and_week() {
        let r = repeats("20261201T090000", "FREQ=DAILY;INTERVAL=3;COUNT=4", (2026, 12, 1), (2027, 1, 1));
        assert_eq!(r, ["12/1 9:00", "12/4 9:00", "12/7 9:00", "12/10 9:00"]);
        // Far from its start, and only on some days of every other week.
        let r = repeats("20200106T090000", "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE", (2026, 12, 21), (2027, 1, 11));
        assert_eq!(r, ["12/28 9:00", "12/30 9:00"]);
        let r = repeats("20261221T090000", "FREQ=WEEKLY;UNTIL=20270104", (2026, 12, 1), (2027, 3, 1));
        assert_eq!(r, ["12/21 9:00", "12/28 9:00", "1/4 9:00"]);
        let r = repeats("20261221T090000", "FREQ=DAILY;BYDAY=SA,SU", (2026, 12, 21), (2027, 1, 1));
        assert_eq!(r, ["12/21 9:00", "12/26 9:00", "12/27 9:00"]);
    }

    #[test]
    fn repeats_by_month_and_year() {
        let r = repeats("20260131T090000", "FREQ=MONTHLY", (2026, 1, 1), (2026, 6, 1));
        assert_eq!(r, ["1/31 9:00", "3/31 9:00", "5/31 9:00"]);
        let r = repeats("20260127T090000", "FREQ=MONTHLY;BYDAY=-1TU", (2026, 11, 1), (2027, 1, 1));
        assert_eq!(r, ["11/24 9:00", "12/29 9:00"]);
        // The last working day of the month.
        let r = repeats("20260130T090000", "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", (2026, 10, 1), (2027, 1, 1));
        assert_eq!(r, ["10/30 9:00", "11/30 9:00", "12/31 9:00"]);
        let r = repeats("20201126T090000", "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", (2026, 1, 1), (2028, 1, 1));
        assert_eq!(r, ["11/26 9:00", "11/25 9:00"]);
        assert_eq!(repeats("20240229T090000", "FREQ=YEARLY", (2025, 1, 1), (2029, 1, 1)), ["2/29 9:00"]);
        // Ends even though it never happens again.
        assert_eq!(repeats("20260130T090000", "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", (2027, 1, 1), (2028, 1, 1)).len(), 0);
    }

    #[test]
    fn keeps_its_time_when_the_clocks_change() {
        // 9:00 in New York is 8:00 for this viewer in summer, who doesn't change clocks.
        let c = calendar(&["UID:a\nDTSTART;TZID=America/New_York:20260301T090000\nDURATION:PT1H\nRRULE:FREQ=WEEKLY"]);
        assert_eq!(days(&c, (2026, 3, 1), (2026, 3, 16)), ["3/1 9:00", "3/8 8:00", "3/15 8:00"]);
        assert_eq!(days(&c, (2026, 10, 25), (2026, 11, 9)), ["10/25 8:00", "11/1 9:00", "11/8 9:00"]);
    }

    #[test]
    fn single_changes_to_a_series() {
        let c = calendar(&[
            "UID:a\nDTSTART;TZID=America/New_York:20261207T090000\nDURATION:PT1H\nRRULE:FREQ=WEEKLY\nEXDATE;TZID=America/New_York:20261214T090000",
            "UID:a\nRECURRENCE-ID;TZID=America/New_York:20261221T090000\nDTSTART;TZID=America/New_York:20261222T150000\nDURATION:PT1H",
            "UID:a\nSTATUS:CANCELLED\nRECURRENCE-ID:20261228T140000Z\nDTSTART:20261228T140000Z",
        ]);
        assert_eq!(days(&c, (2026, 12, 1), (2027, 1, 5)), ["12/7 9:00", "12/22 15:00", "1/4 9:00"]);
    }

    #[test]
    fn strange_input_does_no_harm() {
        for rule in ["", "FREQ=HOURLY", "FREQ=DAILY;INTERVAL=0", "FREQ=WEEKLY;BYDAY=É", "FREQ=MONTHLY;BYMONTHDAY=99", "FREQ=YEARLY;BYMONTH=77"] {
            let c = calendar(&[&format!("DTSTART:20261228T090000\nRRULE:{rule}\nDURATION:P99999999999999999999D")]);
            assert_eq!(days(&c, (2026, 12, 28), (2026, 12, 29)).len(), 1, "{rule}");
        }
        assert_eq!((duration("PT1H30M"), duration("P1W"), duration("1H")), (Some(5400), Some(7 * DAY), None));
        for text in ["BEGIN:VCALENDAR", "BEGIN:VCALENDAR\nEND:VEVENT\nEND:X\n:\n;\nBEGIN:VEVENT\nDTSTART;X=\"a:b"] {
            assert!(Calendar::parse(text).is_ok());
        }
    }
}
