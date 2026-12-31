//! What each kind of tile shows, and where its parts are. The surface below it is drawn by `glass`.
//!
//! Sizes are for a tile of its first size, and grow and shrink with the tile within limits. Beyond
//! those, a tile shows more or less instead.
use crate::calendar::Occurrence;
use crate::date::{add_months, clock_time, days_in, event_time, hour, long_date, Date, DAY};
use crate::icons;
use crate::layout::{Area, Metric, Options, Style};
use crate::raster::{with_alpha, Canvas};
use crate::stats::{self, History};
use crate::text::{Align, DrawText, Text, Weight};
use crate::weather::{degrees, Weather};

/// The colors on a tile.
#[derive(Clone, Copy)]
pub struct Palette {
    pub(crate) text: u32,
    pub(crate) muted: u32,
    pub(crate) line: u32,
    pub(crate) accent: u32,
    pub(crate) on_accent: u32,
    /// Behind text that sits right on the wallpaper.
    pub(crate) halo: Option<u32>,
    pub(crate) on_light: bool,
}

impl Palette {
    /// `colored` is for a tile with a color of its own, where blue could vanish.
    pub fn of(dark_ink: bool, style: Style, colored: bool) -> Self {
        let outline = style == Style::Outline;
        if dark_ink {
            Palette {
                text: 0xF0181A1E,
                muted: if outline { 0xE0181A1E } else { 0xB4181A1E },
                line: 0x2E000000,
                accent: if colored { 0xE0202226 } else { 0xFF1B66C9 },
                on_accent: 0xFFFFFFFF,
                halo: outline.then_some(0x48FFFFFF),
                on_light: true,
            }
        } else {
            Palette {
                text: 0xF4FFFFFF,
                muted: if outline { 0xE6FFFFFF } else { 0xB8FFFFFF },
                line: 0x2EFFFFFF,
                accent: if colored { 0xF0FFFFFF } else { 0xFF5CA3EE },
                on_accent: if colored { 0xFF202226 } else { 0xFFFFFFFF },
                halo: outline.then_some(0x66000000),
                on_light: false,
            }
        }
    }
}

/// Draws on a tile, with text that stays readable on bare wallpaper.
pub struct Pen<'a, 'b> {
    pub canvas: &'a mut Canvas<'b>,
    pub ink: &'a mut dyn DrawText,
    pub colors: Palette,
}

impl Pen<'_, '_> {
    /// A line of text whose middle is at `y`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text(&mut self, text: &str, x: f64, y: f64, w: f64, size: f64, weight: Weight, color: u32, align: Align) {
        let h = (size * 1.5).ceil();
        let area = Area::new(x, y - h / 2.0, w, h);
        let style = Text { size, weight, color, align };
        if let Some(halo) = self.colors.halo {
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-1.0, 1.0), (1.0, 1.0)] {
                self.ink.text(self.canvas, text, Area { x: area.x + dx, y: area.y + dy, ..area }, Text { color: halo, ..style });
            }
        }
        self.ink.text(self.canvas, text, area, style);
    }

    /// Text around a point.
    pub(crate) fn center(&mut self, text: &str, x: f64, y: f64, w: f64, size: f64, color: u32) {
        self.text(text, x - w / 2.0, y, w, size, Weight::Normal, color, Align::Center);
    }

    fn width(&mut self, text: &str, size: f64, weight: Weight) -> f64 {
        self.ink.width(text, size, weight, self.canvas.scale)
    }

    pub(crate) fn size(&self) -> (f64, f64) {
        (self.canvas.w as f64 / self.canvas.scale, self.canvas.h as f64 / self.canvas.scale)
    }

    pub(crate) fn rule(&mut self, x: f64, y: f64, w: f64) {
        self.canvas.fill_round(self.colors.line, Area::new(x, y, w, 1.0), 0.0);
    }

    /// A few words in the middle of a tile that has nothing to show yet.
    pub(crate) fn message(&mut self, title: &str, detail: &str) {
        let (w, h) = self.size();
        self.text(title, 12.0, h / 2.0 - 11.0, w - 24.0, 16.0, Weight::Semibold, self.colors.text, Align::Center);
        self.text(detail, 12.0, h / 2.0 + 13.0, w - 24.0, 13.0, Weight::Normal, self.colors.muted, Align::Center);
    }
}

/// How much larger or smaller than usual to draw.
pub(crate) fn factor(w: f64, h: f64, (usual_w, usual_h): (f64, f64)) -> f64 {
    (w / usual_w).min(h / usual_h).clamp(0.7, 1.6)
}

pub fn clock(p: &mut Pen, now: i64, o: &Options) {
    let (w, h) = p.size();
    let time = clock_time(now, o.hours24, o.seconds);
    // Measured with the widest digits, so the size stays the same all day.
    let widest = if o.seconds { "00:00:00" } else { "00:00" };
    let unit = p.width(widest, 100.0, Weight::Light) / 100.0;
    let size = (w * 0.76 / unit).min(h * if o.date { 0.42 } else { 0.6 });
    let text = p.colors.text;
    if !o.date {
        return p.text(&time, 0.0, h / 2.0 - size * 0.04, w, size, Weight::Light, text, Align::Center);
    }
    let date = long_date(Date::of(now));
    let natural = p.width(&date, 100.0, Weight::Normal) / 100.0;
    let small = (size * 0.235).max(12.0).min((w - 24.0) / natural);
    let middle = h / 2.0;
    p.text(&time, 0.0, middle - size * 0.18, w, size, Weight::Light, text, Align::Center);
    p.text(&date, 8.0, middle + size * 0.53, w - 16.0, small, Weight::Normal, p.colors.text, Align::Center);
}

/// The state of something that comes from the internet.
#[derive(Clone, Copy)]
pub enum News<'a, T: ?Sized> {
    /// Nobody said yet where to get it.
    Unset,
    Loading,
    Failed,
    Here(&'a T),
}

/// `utc` is the time now, in seconds since 1970.
pub fn weather(p: &mut Pen, utc: i64, news: News<Weather>, o: &Options) {
    let (w, h) = p.size();
    let failed = ("No connection to the weather", "Click to see why");
    let (title, detail) = match news {
        News::Unset => ("Where are you?", "Click to choose a town"),
        News::Loading => ("Loading the weather…", ""),
        News::Failed => failed,
        News::Here(_) => failed,
    };
    let here = if let News::Here(data) = news { data.at(utc).map(|now| (data, now)) } else { None };
    let Some((data, now)) = here else { return p.message(title, detail) };

    let k = factor(w, h, (332.0, 256.0));
    let hours = o.hourly && h >= 205.0 * k;
    // Without the hours, the rest is in the middle.
    let top = if hours { (h - 256.0 * k) / 2.0 } else { h / 2.0 - 81.0 * k };
    let Palette { text, muted, on_light, .. } = p.colors;
    let left = 30.0 * k;

    icons::sky(p.canvas, now.sky, now.day, left, top + 30.0 * k, 74.0 * k, on_light);
    let x = left + 95.0 * k;
    p.text(&degrees(now.celsius, o.celsius), x, top + 57.0 * k, w - x, 58.0 * k, Weight::Light, text, Align::Left);
    icons::pin(p.canvas, left + 2.0 * k, top + 110.0 * k, 15.0 * k, text);
    let name = o.place.as_ref().map_or("", |p| p.name.as_str());
    let x = left + 24.0 * k;
    p.text(name, x, top + 110.0 * k, w - x - 12.0, 17.0 * k, Weight::Normal, text, Align::Left);
    if !hours {
        return;
    }
    let inner = w - 2.0 * 16.0 * k;
    let count = ((inner / (60.0 * k)).floor() as usize).clamp(1, 12);
    let step = inner / count as f64;
    for (i, m) in data.next(utc).take(count).enumerate() {
        let x = 16.0 * k + step * (i as f64 + 0.5);
        p.center(&hour(m.time + data.offset, o.hours24), x, top + 153.0 * k, step, 13.0 * k, muted);
        icons::sky(p.canvas, m.sky, m.day, x - 15.0 * k, top + 173.0 * k, 30.0 * k, on_light);
        p.center(&degrees(m.celsius, o.celsius), x + 2.0 * k, top + 214.0 * k, step, 16.0 * k, text);
    }
}

/// What a calendar tile is turned to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Page {
    /// How many weeks or months from now.
    pub by: i64,
    /// The day whose events are listed. None is today.
    pub day: Option<Date>,
}

/// A part of a calendar or Recycle Bin tile that can be clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Back,
    Forward,
    /// The month, which goes back to today.
    Today,
    Day(Date),
    /// Asks whether to empty the Recycle Bin.
    Empty,
    /// The answers to that.
    Delete,
    Cancel,
    /// Puts back the item in this row.
    Restore(usize),
    /// Opens the Recycle Bin.
    Open,
}

struct Grid {
    k: f64,
    /// The first day shown, how many weeks follow, and the month they are for.
    first: Date,
    weeks: i64,
    year: i64,
    month: i64,
    left: f64,
    column: f64,
    row: f64,
    /// The middle of the first row of days.
    top: f64,
}

const BIG_ROW: f64 = 36.0;

impl Grid {
    fn new(w: f64, h: f64, today: Date, page: Page, o: &Options) -> Self {
        let k = factor(w, h, (332.0, 278.0));
        let first_weekday = o.monday_first as i64;
        let (first, weeks, year, month) = if o.month {
            let (y, m, _) = today.parts();
            let (y, m) = add_months(y, m, page.by);
            let start = Date::new(y, m, 1);
            let first = start.week_start(first_weekday);
            (first, (start.0 - first.0 + days_in(y, m) + 6) / 7, y, m)
        } else {
            let first = Date(today.week_start(first_weekday).0 + 7 * page.by);
            // The week of today has the month of today. Others have that of most of their days.
            let (y, m, _) = if page.by == 0 { today.parts() } else { Date(first.0 + 3).parts() };
            (first, 1, y, m)
        };
        let left = 20.0 * k;
        let row = if o.month { 29.0 * k } else { BIG_ROW * k };
        Grid { k, first, weeks, year, month, left, column: (w - 2.0 * left) / 7.0, row, top: if o.month { 101.0 * k } else { 110.0 * k } }
    }

    fn center(&self, i: i64) -> (f64, f64) {
        (self.left + self.column * ((i % 7) as f64 + 0.5), self.top + self.row * (i / 7) as f64)
    }

    fn arrow(&self, w: f64, part: Part) -> (f64, f64) {
        (w - if part == Part::Back { 70.0 } else { 31.0 } * self.k, 37.0 * self.k)
    }
}

/// Finds what is at a point of a calendar tile.
pub fn part_at(w: f64, h: f64, x: f64, y: f64, today: Date, page: Page, o: &Options) -> Option<Part> {
    let g = Grid::new(w, h, today, page, o);
    let near = |(cx, cy): (f64, f64), rx: f64, ry: f64| (x - cx).abs() <= rx && (y - cy).abs() <= ry;
    for part in [Part::Back, Part::Forward] {
        if near(g.arrow(w, part), 18.0 * g.k, 12.0 * g.k) {
            return Some(part);
        }
    }
    if y < 52.0 * g.k && y > 20.0 * g.k && x > g.left && x < g.arrow(w, Part::Back).0 - 20.0 * g.k {
        return Some(Part::Today);
    }
    (0..g.weeks * 7).find(|&i| near(g.center(i), g.column / 2.0, g.row / 2.0)).map(|i| Part::Day(Date(g.first.0 + i)))
}

/// Turns the page or picks a day after a click.
pub fn turn(page: Page, part: Part, today: Date) -> Page {
    match part {
        Part::Back => Page { by: page.by - 1, day: None },
        Part::Forward => Page { by: page.by + 1, day: None },
        Part::Today => Page::default(),
        Part::Day(d) => Page { day: (d != today).then_some(d), ..page },
        _ => page,
    }
}

/// The day whose events a calendar lists.
pub fn listed_day(page: Page, today: Date) -> Date {
    page.day.unwrap_or(today)
}

/// `events` are those of the listed day, or say why there are none.
pub fn calendar(p: &mut Pen, now: i64, page: Page, hot: Option<Part>, events: News<[Occurrence]>, o: &Options) {
    let (w, h) = p.size();
    let today = Date::of(now);
    let g = Grid::new(w, h, today, page, o);
    let k = g.k;
    let Palette { text, muted, line, accent, on_accent, .. } = p.colors;

    let title = format!("{} {}", Date::new(g.year, g.month, 1).month_name(), g.year);
    let right = g.arrow(w, Part::Back).0 - 16.0 * k;
    p.text(&title, 23.0 * k, 36.0 * k, right - 23.0 * k, 18.0 * k, Weight::Semibold, text, Align::Left);
    for (part, side) in [(Part::Back, -1.0), (Part::Forward, 1.0)] {
        let (x, y) = g.arrow(w, part);
        if hot == Some(part) {
            p.canvas.fill_round(line, Area::new(x - 13.0 * k, y - 12.0 * k, 26.0 * k, 24.0 * k), 6.0 * k);
        }
        icons::chevron(p.canvas, x, y, 12.0 * k, side, text);
    }

    let names = if o.month { 73.0 * k } else { 77.0 * k };
    let size = if o.month { 14.0 } else { 16.0 } * k;
    for i in 0..7 {
        let day = Date(g.first.0 + i);
        p.center(&day.weekday_name()[..3], g.center(i).0, names, g.column, if o.month { 12.0 } else { 14.0 } * k, muted);
    }
    for i in 0..g.weeks * 7 {
        let day = Date(g.first.0 + i);
        let (x, y) = g.center(i);
        let (rx, ry) = (18.0f64.min(g.column / 2.0 / k) * k, g.row / 2.0 - 1.0);
        let chip = Area::new(x - rx, y - ry, 2.0 * rx, 2.0 * ry);
        let mut color = if o.month && day.parts().1 != g.month { with_alpha(muted, 0x60) } else { text };
        if day == today {
            p.canvas.fill_round(accent, chip, 6.0 * k);
            color = on_accent;
        } else if hot == Some(Part::Day(day)) {
            p.canvas.fill_round(line, chip, 6.0 * k);
        }
        if page.day == Some(day) {
            p.canvas.border(accent, chip, 6.0 * k, 1.5 * k, None);
        }
        // The number of today is on a color, so it needs no halo.
        let halo = p.colors.halo;
        if day == today {
            p.colors.halo = None;
        }
        p.center(&day.parts().2.to_string(), x, y, g.column, size, color);
        p.colors.halo = halo;
    }

    let mut y = g.top + g.row * (g.weeks - 1) as f64 + g.row / 2.0 + 18.0 * k;
    if !o.events || h - y < 30.0 * k {
        return;
    }
    p.rule(23.0 * k, y, w - 46.0 * k);
    y += 16.0 * k;
    let day = listed_day(page, today);
    let note = match events {
        News::Unset => "Add a calendar in Customize".to_string(),
        News::Loading => "Loading events…".into(),
        News::Failed => "The calendar can't be reached".into(),
        // Today, what is over makes room for what comes.
        News::Here(all) => {
            let left: Vec<_> = all.iter().filter(|e| day != today || !e.timed || e.end > now).collect();
            let step = 54.0 * k;
            let fits = (((h - y - 8.0 * k + 14.0 * k) / step).floor() as usize).max(1);
            for (i, e) in left.iter().take(fits).enumerate() {
                let y = y + step * i as f64;
                p.canvas.fill_round(accent, Area::new(23.0 * k, y - 1.0 * k, 5.0 * k, 38.0 * k), 2.5 * k);
                let (x, wide) = (46.0 * k, w - 66.0 * k);
                p.text(&e.title, x, y + 7.0 * k, wide, 15.0 * k, Weight::Semibold, text, Align::Left);
                p.text(&span(e, day, o.hours24), x, y + 28.0 * k, wide, 13.5 * k, Weight::Normal, muted, Align::Left);
                if i + 1 == fits && left.len() > fits {
                    let more = format!("+{} more", left.len() - fits);
                    p.text(&more, x, y + 28.0 * k, wide, 13.5 * k, Weight::Normal, muted, Align::Right);
                }
            }
            match (left.is_empty(), all.is_empty()) {
                (false, _) => return,
                (true, true) => "No events".into(),
                (true, false) => "No more events today".into(),
            }
        }
    };
    p.text(&note, 23.0 * k, y + 8.0 * k, w - 46.0 * k, 14.0 * k, Weight::Normal, muted, Align::Left);
}

/// When an event is, as seen from one day.
fn span(e: &Occurrence, day: Date, hours24: bool) -> String {
    let (from, to) = (day.time(), day.time() + DAY);
    let time = |t| event_time(t, hours24);
    match (e.start < from, e.end > to) {
        _ if !e.timed => "All day".into(),
        (true, true) => "All day".into(),
        (true, false) => format!("Until {}", time(e.end)),
        (false, true) => format!("From {}", time(e.start)),
        _ if e.start == e.end => time(e.start),
        _ => format!("{} – {}", time(e.start), time(e.end)),
    }
}

pub fn system(p: &mut Pen, history: &History, o: &Options) {
    let (w, h) = p.size();
    if o.metrics.is_empty() {
        return p.message("Nothing to show", "Click to choose what to show");
    }
    let pad = 12.0;
    let row = (h - 2.0 * pad) / o.metrics.len() as f64;
    let Palette { text, accent, .. } = p.colors;
    // Low rows have the line between the name and the value.
    let tall = row >= 58.0;
    let k = if tall { (row / 84.6).min(w / 332.0).clamp(0.72, 1.6) } else { (row / 32.0).min(w / 332.0).clamp(0.6, 1.2) };
    for (i, &m) in o.metrics.iter().enumerate() {
        let y = pad + row * i as f64;
        let value = match history.latest(m) {
            None => "–".into(),
            Some(None) => "n/a".into(),
            Some(Some(v)) => stats::format(m, v),
        };
        let points = history.line(m);
        let right = w - 23.0 * k;
        if tall {
            let (left, middle, icon) = (23.0 * k, y + 25.0 * k, 19.0 * k);
            icons::metric(p.canvas, m, Area::new(left, middle - icon / 2.0, icon, icon), text);
            let x = left + icon + 8.0 * k;
            let room = p.width(&value, 17.0 * k, Weight::Semibold) + 8.0;
            p.text(m.name(), x, middle, right - x - room, 17.0 * k, Weight::Semibold, text, Align::Left);
            p.text(&value, x, middle, right - x, 17.0 * k, Weight::Semibold, text, Align::Right);
            let top = y + 42.0 * k;
            graph(p.canvas, &points, Area::new(left, top, right - left, y + row - 13.0 * k - top), accent);
            if i > 0 {
                p.rule(left, y, right - left);
            }
        } else {
            let (left, middle, icon) = (20.0 * k, y + row / 2.0, 15.0 * k);
            let x = left + icon + 7.0 * k;
            icons::metric(p.canvas, m, Area::new(left, middle - icon / 2.0, icon, icon), text);
            let names = 98.0 * k;
            let values = 74.0 * k;
            p.text(m.name(), x, middle, names, 14.0 * k, Weight::Semibold, text, Align::Left);
            p.text(&value, right - values, middle, values, 14.0 * k, Weight::Semibold, text, Align::Right);
            let from = x + names + 4.0 * k;
            let room = right - values - from;
            if room > 20.0 {
                graph(p.canvas, &points, Area::new(from, middle - row * 0.3, room, row * 0.6), accent);
            }
        }
    }
}

/// Draws a smooth line through values from 0 to 1. The newest is at the right.
fn graph(c: &mut Canvas, values: &[f32], a: Area, color: u32) {
    if a.h < 3.0 || values.is_empty() {
        return;
    }
    let step = a.w / (stats::LENGTH - 1) as f64;
    let first = a.right() - step * (values.len() - 1) as f64;
    let at = |i: usize| values[i.min(values.len() - 1)] as f64;
    // Each value is mixed with its neighbors, which takes the jitter out.
    let soft: Vec<f64> = (0..values.len()).map(|i| (at(i.saturating_sub(1)) + 2.0 * at(i) + at(i + 1)) / 4.0).collect();
    let height = |x: f64| {
        let t = ((x - first) / step).clamp(0.0, (soft.len() - 1) as f64);
        let i = t as usize;
        let f = t - i as f64;
        let f = f * f * (3.0 - 2.0 * f);
        soft[i] + (soft[(i + 1).min(soft.len() - 1)] - soft[i]) * f
    };
    let y = |x: f64| a.bottom() - 1.0 - (a.h - 2.0) * height(x);
    let steps = ((a.right() - first) * c.scale / 2.0).ceil().max(1.0) as usize;
    let points: Vec<(f64, f64)> = (0..=steps)
        .map(|i| first + (a.right() - first) * i as f64 / steps as f64)
        .map(|x| (x, y(x)))
        .collect();
    let below = Area::new(first, a.y, a.right() - first, a.h);
    c.shape(below, [with_alpha(color, 0x48), with_alpha(color, 0x08)], |px, py| py - y(px));
    for p in points.windows(2) {
        c.line(color, 1.5, p[0], p[1]);
    }
}

/// Which metrics any of these tiles shows.
pub fn metrics_shown<'a>(all: impl Iterator<Item = &'a Options>) -> [bool; Metric::ALL.len()] {
    let mut out = [false; Metric::ALL.len()];
    all.flat_map(|o| &o.metrics).for_each(|&m| out[m as usize] = true);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recycle;
    use crate::text::NoText;
    use crate::weather::{Moment, Sky};

    /// Draws at many sizes and scales, which must neither panic nor spoil the pixels.
    fn everywhere(draw: impl Fn(&mut Pen)) {
        for (w, h) in [(120.0, 88.0), (332.0, 256.0), (332.0, 278.0), (900.0, 100.0), (130.0, 700.0), (1000.0, 800.0)] {
            for scale in [1.0, 1.5] {
                let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
                let mut px = [40, 40, 40, 255].repeat((pw * ph) as usize);
                let before = px.clone();
                let mut canvas = Canvas { px: &mut px, w: pw, h: ph, scale };
                let colors = Palette::of(scale > 1.0, Style::Outline, w > 500.0);
                draw(&mut Pen { canvas: &mut canvas, ink: &mut NoText, colors });
                assert!(px.chunks(4).all(|p| p[3] >= 254));
                _ = before;
            }
        }
    }
    const TODAY: Date = Date(20_815);

    #[test]
    fn tiles_of_any_size_can_be_drawn() {
        assert_eq!(TODAY, Date::new(2026, 12, 28));
        let now = TODAY.time() + 10 * 3600;
        let mut history = History::default();
        for i in 0..5 {
            history.push([Some(i as f32 * 20.0); 9]);
        }
        let skies = [Sky::Clear, Sky::PartlyCloudy, Sky::Cloudy, Sky::Fog, Sky::Rain, Sky::Snow, Sky::Thunder];
        let moment = |i: i64| Moment { time: now + i * 3600, celsius: 2.0, sky: skies[i as usize % 7], day: i % 2 == 0 };
        let news = Weather::new(moment(0), (0..30).map(moment).collect(), 0);
        let events = [Occurrence { timed: true, start: now, end: now + 1800, title: "A".into() }];
        for on in [false, true] {
            let o = Options { date: on, seconds: on, hourly: on, month: on, metrics: Metric::ALL[..if on { 9 } else { 0 }].to_vec(), ..Default::default() };
            everywhere(|p| clock(p, now, &o));
            everywhere(|p| weather(p, now, if on { News::Here(&news) } else { News::Unset }, &o));
            everywhere(|p| calendar(p, now, Page { by: 2, day: Some(TODAY) }, Some(Part::Back), News::Here(&events), &o));
            everywhere(|p| system(p, &history, &o));
        }
        let item = |i: i64| recycle::Item { id: String::new(), name: "A".into(), sort: recycle::Sort::Picture, deleted: now - i * i * 900 };
        let bin = recycle::Contents { count: 50, bytes: 1 << 40, items: (0..recycle::MOST as i64).map(item).collect() };
        for bin in [bin, Default::default()] {
            for (asking, over) in [(false, None), (true, None), (false, Some("A".to_string()))] {
                let state = recycle::State { hot: Some(Part::Restore(1)), asking, over };
                everywhere(|p| recycle::draw(p, now, News::Here(&bin), Some(now), &state, &Options::default()));
            }
        }
        everywhere(|p| system(p, &History::default(), &Options::default()));
    }

    #[test]
    fn a_calendar_can_be_clicked() {
        let (w, h) = (332.0, 278.0);
        let at = |x, y, page, o: &Options| part_at(w, h, x, y, TODAY, page, o);
        let week = Options::default();
        let start = Page::default();
        // The places are those of the reference picture.
        assert_eq!(at(85.0, 110.0, start, &week), Some(Part::Day(TODAY)));
        assert_eq!(at(262.0, 34.0, start, &week), Some(Part::Back));
        assert_eq!(at(301.0, 34.0, start, &week), Some(Part::Forward));
        assert_eq!(at(60.0, 34.0, start, &week), Some(Part::Today));
        assert_eq!(at(60.0, 200.0, start, &week), None);
        let next = turn(start, Part::Forward, TODAY);
        assert_eq!(at(85.0, 110.0, next, &week), Some(Part::Day(Date::new(2027, 1, 4))));
        let picked = turn(next, Part::Day(Date::new(2027, 1, 4)), TODAY);
        assert_eq!(listed_day(picked, TODAY), Date::new(2027, 1, 4));
        assert_eq!(turn(picked, Part::Today, TODAY), start);
        assert_eq!(turn(start, Part::Day(TODAY), TODAY), start);
        // December 2026 starts on a Tuesday, and has five weeks.
        let month = Options { month: true, monday_first: true, ..Default::default() };
        assert_eq!(at(85.0, 101.0, start, &month), Some(Part::Day(Date::new(2026, 12, 1))));
        assert_eq!(at(40.0, 101.0 + 4.0 * 29.0, start, &month), Some(Part::Day(TODAY)));
    }

    #[test]
    fn the_menu_button_stays_clear_of_the_arrows() {
        for (w, h) in [(332.0, 278.0), (300.0, 200.0), (700.0, 600.0)] {
            let b = crate::geometry::button_area(w);
            for (x, y) in [(b.x, b.y), (b.right() - 0.1, b.bottom() - 0.1)] {
                assert_eq!(part_at(w, h, x, y, TODAY, Page::default(), &Options::default()), None, "{w}");
            }
        }
    }

    #[test]
    fn spans_of_events() {
        let from = TODAY.time();
        let e = |start: i64, end: i64, timed| Occurrence { timed, start: from + start * 3600, end: from + end * 3600, title: String::new() };
        let s = |e| span(&e, TODAY, false);
        assert_eq!(s(e(14, 15, true)), "2:00 PM – 3:00 PM");
        assert_eq!(s(e(-5, 9, true)), "Until 9:00 AM");
        assert_eq!(s(e(22, 26, true)), "From 10:00 PM");
        assert_eq!(s(e(0, 24, false)), "All day");
        assert_eq!(s(e(9, 9, true)), "9:00 AM");
    }
}
