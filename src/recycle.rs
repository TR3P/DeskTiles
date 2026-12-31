//! What a Recycle Bin tile shows, and where its parts are.
use crate::date::Date;
use crate::icons;
use crate::layout::{Area, Options};
use crate::raster::with_alpha;
use crate::text::{Align, Weight};
use crate::tiles::{factor, News, Palette, Part, Pen};

/// What an icon stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Folder,
    Picture,
    Sheet,
    Archive,
    Document,
}

impl Sort {
    /// Works it out from the end of a file name.
    pub fn of(file: &str) -> Sort {
        let end = file.rsplit_once('.').map_or(String::new(), |e| e.1.to_ascii_lowercase());
        match end.as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "svg" | "ico" | "raw" => Sort::Picture,
            "xls" | "xlsx" | "xlsm" | "csv" | "ods" => Sort::Sheet,
            "zip" | "7z" | "rar" | "gz" | "tar" | "cab" => Sort::Archive,
            _ => Sort::Document,
        }
    }
}

/// A deleted file or folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Where it is in the Recycle Bin, which tells items with the same name apart.
    pub id: String,
    pub name: String,
    pub sort: Sort,
    /// When it was deleted, in local time.
    pub deleted: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub count: u64,
    pub bytes: u64,
    /// The newest ones, newest first.
    pub items: Vec<Item>,
}

/// What a tile is in the middle of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub hot: Option<Part>,
    /// Asks whether to empty the Recycle Bin.
    pub asking: bool,
    /// The name of what is being dragged over the tile.
    pub over: Option<String>,
}

/// How many items are read. No tile has room for more.
pub const MOST: usize = 40;

const USUAL: (f64, f64) = (332.0, 256.0);
const TOP: f64 = 74.0;
const ROW: f64 = 54.0;

fn rows(h: f64, k: f64) -> usize {
    ((h - (TOP + 6.0) * k) / (ROW * k)).floor().max(0.0) as usize
}

fn empty_button(w: f64, k: f64) -> Area {
    // Below the button that opens the menu, on small tiles too.
    Area::new(w - 88.0 * k, (28.0 * k).max(27.0), 68.0 * k, 30.0 * k)
}

fn row(i: usize, w: f64, k: f64) -> Area {
    Area::new(14.0 * k, (TOP + ROW * i as f64) * k, w - 28.0 * k, ROW * k)
}

fn restore_button(row: Area, k: f64) -> Area {
    Area::new(row.right() - 40.0 * k, row.y + (row.h - 36.0 * k) / 2.0, 36.0 * k, 36.0 * k)
}

/// The two answers, at the bottom of the question.
fn answers(w: f64, h: f64, k: f64) -> [(Part, Area); 2] {
    let y = h - 58.0 * k;
    let room = w - 36.0 * k;
    let (first, gap) = ((room * 0.58).min(150.0 * k), 8.0 * k);
    let second = (room - first - gap).min(92.0 * k);
    [
        (Part::Delete, Area::new(18.0 * k, y, first, 36.0 * k)),
        (Part::Cancel, Area::new(18.0 * k + first + gap, y, second, 36.0 * k)),
    ]
}

/// Finds what is at a point of a tile.
pub fn part_at(w: f64, h: f64, x: f64, y: f64, bin: &Contents, state: &State, o: &Options) -> Option<Part> {
    let k = factor(w, h, USUAL);
    if state.asking {
        return answers(w, h, k).into_iter().find(|a| a.1.contains(x, y)).map(|a| a.0);
    }
    if bin.count > 0 && o.empty_button && rows(h, k) > 0 && empty_button(w, k).contains(x, y) {
        return Some(Part::Empty);
    }
    let restore = (0..rows(h, k).min(bin.items.len())).find(|&i| restore_button(row(i, w, k), k).contains(x, y));
    // The rest of the tile opens the Recycle Bin.
    Some(restore.map_or(Part::Open, Part::Restore))
}

/// "1 item" or "23 items".
pub fn count(n: u64) -> String {
    format!("{n} item{}", if n == 1 { "" } else { "s" })
}

/// A size as Explorer writes it, with 1024 bytes to the KB.
pub fn size(bytes: u64) -> String {
    let mut v = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        // Rounds up to the next unit instead of writing 1000 or more.
        if v < 999.5 {
            return if unit == "GB" && v < 9.95 { format!("{v:.1} GB") } else { format!("{v:.0} {unit}") };
        }
        v /= 1024.0;
        if unit == "MB" && v < 9.95 {
            return format!("{v:.1} GB");
        }
    }
    format!("{v:.1} TB")
}

/// How long ago something was, in a few words. Both times are local.
pub fn ago(then: i64, now: i64) -> String {
    let passed = now - then;
    let (day, today) = (Date::of(then), Date::of(now));
    let (year, _, dom) = day.parts();
    let some = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match today.0 - day.0 {
        _ if passed < 60 => "Just now".into(),
        _ if passed < 3600 => some(passed / 60, "minute"),
        0 => some(passed / 3600, "hour"),
        1 => "Yesterday".into(),
        2..=6 => day.weekday_name().into(),
        _ if year == today.parts().0 => format!("{} {dom}", day.month_name()),
        _ => format!("{} {dom}, {year}", day.month_name()),
    }
}

/// `lit` is the moment since which deleted items are lit up, or None while nothing is new.
pub fn draw(p: &mut Pen, now: i64, bin: News<Contents>, lit: Option<i64>, state: &State, o: &Options) {
    let (w, h) = p.size();
    let k = factor(w, h, USUAL);
    match bin {
        News::Here(bin) if state.asking => ask(p, w, h, k, bin, state.hot),
        News::Here(bin) => list(p, now, bin, lit, state, o),
        News::Failed => p.message("Can't read the Recycle Bin", ""),
        _ => p.message("Loading…", ""),
    }
    if let Some(name) = &state.over {
        drop_here(p, w, h, k, name);
    }
}

fn list(p: &mut Pen, now: i64, bin: &Contents, lit: Option<i64>, state: &State, o: &Options) {
    let (w, h) = p.size();
    let k = factor(w, h, USUAL);
    let Palette { text, muted, line, accent, on_light, .. } = p.colors;
    let summary = if bin.count == 0 { "Empty".into() } else { format!("{}, {}", count(bin.count), size(bin.bytes)) };
    let fits = rows(h, k);
    if fits == 0 {
        return p.message("Recycle Bin", &summary);
    }
    let button = bin.count > 0 && o.empty_button;
    let left = 22.0 * k;
    let right = if button { empty_button(w, k).x - 8.0 * k } else { w - 32.0 };
    p.text("Recently deleted", left, 32.0 * k, right - left, 18.0 * k, Weight::Semibold, text, Align::Left);
    p.text(&summary, left, 53.0 * k, right - left, 14.0 * k, Weight::Normal, muted, Align::Left);
    if button {
        let a = empty_button(w, k);
        let strength = if state.hot == Some(Part::Empty) { 0x48 } else { 0x2C };
        p.canvas.fill_round(with_alpha(text, strength), a, a.h / 2.0);
        p.text("Empty", a.x, a.y + a.h / 2.0, a.w, 14.0 * k, Weight::Semibold, text, Align::Center);
    }
    if bin.count == 0 {
        let (x, y, s) = (w / 2.0, (TOP * k + h) / 2.0 - 16.0 * k, 54.0 * k);
        icons::bin(p.canvas, x, y - 4.0 * k, s, muted, false);
        return p.center("Drag files here to recycle them", x, y + 42.0 * k, w - 16.0 * k, 15.0 * k, muted);
    }
    for (i, item) in bin.items.iter().take(fits).enumerate() {
        let a = row(i, w, k);
        if lit.is_some_and(|t| item.deleted >= t) {
            p.canvas.fill_round(with_alpha(accent, 0x58), Area { y: a.y + 1.0, h: a.h - 1.0, ..a }, 8.0 * k);
        }
        p.rule(left, a.y, w - 2.0 * left);
        let middle = a.y + a.h / 2.0;
        icons::file(p.canvas, item.sort, left, middle - 15.0 * k, 30.0 * k, on_light);
        let b = restore_button(a, k);
        let x = left + 40.0 * k;
        p.text(&item.name, x, middle - 10.0 * k, b.x - x - 4.0 * k, 15.0 * k, Weight::Semibold, text, Align::Left);
        p.text(&ago(item.deleted, now), x, middle + 10.0 * k, b.x - x - 4.0 * k, 13.0 * k, Weight::Normal, muted, Align::Left);
        if state.hot == Some(Part::Restore(i)) {
            p.canvas.fill_round(line, b, b.h / 2.0);
        }
        icons::undo(p.canvas, b.x + b.w / 2.0, b.y + b.h / 2.0, 20.0 * k, accent);
    }
}

/// Covers the tile, whatever its color, with something that has light text.
fn cover(p: &mut Pen, w: f64, h: f64, color: u32) {
    p.canvas.fill_round(color, Area::new(-1.0, -1.0, w + 2.0, h + 2.0), 0.0);
    p.colors.halo = None;
}

fn ask(p: &mut Pen, w: f64, h: f64, k: f64, bin: &Contents, hot: Option<Part>) {
    cover(p, w, h, 0xFF1D2737);
    let (x, wide) = (22.0 * k, w - 44.0 * k);
    let (white, soft) = (0xF4FFFFFF, 0xD6FFFFFF);
    p.text("Empty the Recycle Bin?", x, 36.0 * k, wide - 12.0 * k, 20.0 * k, Weight::Semibold, white, Align::Left);
    if h > 130.0 * k {
        p.text(&format!("{}, {}", count(bin.count), size(bin.bytes)), x, 66.0 * k, wide, 15.0 * k, Weight::Normal, soft, Align::Left);
    }
    if h > 150.0 * k {
        p.text("You can't get them back afterwards.", x, 88.0 * k, wide, 15.0 * k, Weight::Normal, soft, Align::Left);
    }
    for (part, a) in answers(w, h, k) {
        let (name, color) = match part {
            Part::Delete => ("Delete for good", if hot == Some(part) { 0xFFD4444C } else { 0xFFC2373F }),
            _ => ("Cancel", if hot == Some(part) { 0x4DFFFFFF } else { 0x2EFFFFFF }),
        };
        p.canvas.fill_round(color, a, a.h / 2.0);
        p.text(name, a.x, a.y + a.h / 2.0, a.w, 15.0 * k, Weight::Semibold, white, Align::Center);
    }
}

fn drop_here(p: &mut Pen, w: f64, h: f64, k: f64, name: &str) {
    cover(p, w, h, 0xF01E3E68);
    p.canvas.border(0xFF7DB9F7, Area::new(0.0, 0.0, w, h), 14.0, 3.0, None);
    let middle = h / 2.0;
    icons::bin(p.canvas, w / 2.0, middle - 30.0 * k, 70.0 * k, 0xF4FFFFFF, true);
    p.center("Drop to recycle", w / 2.0, middle + 36.0 * k, w - 16.0, 20.0 * k, 0xF4FFFFFF);
    p.center(name, w / 2.0, middle + 62.0 * k, w - 32.0, 15.0 * k, 0xD6FFFFFF);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::DAY;

    fn bin(n: u64) -> Contents {
        let item = |i: u64| Item { id: i.to_string(), name: format!("{i}.txt"), sort: Sort::Document, deleted: 0 };
        Contents { count: n, bytes: n * 1000, items: (0..n).map(item).collect() }
    }

    #[test]
    fn finds_what_is_clicked() {
        let o = Options::default();
        let at = |x, y, bin: &Contents, s: &State| part_at(332.0, 256.0, x, y, bin, s, &o);
        let (full, rest) = (bin(23), State::default());
        assert_eq!(at(280.0, 40.0, &full, &rest), Some(Part::Empty));
        assert_eq!([100.0, 155.0, 210.0].map(|y| at(296.0, y, &full, &rest)), [0, 1, 2].map(|i| Some(Part::Restore(i))));
        assert_eq!(at(60.0, 100.0, &full, &rest), Some(Part::Open));
        // Nothing to restore or empty.
        assert_eq!(at(296.0, 155.0, &bin(1), &rest), Some(Part::Open));
        assert_eq!(at(280.0, 40.0, &bin(0), &rest), Some(Part::Open));
        let hidden = Options { empty_button: false, ..Default::default() };
        assert_eq!(part_at(332.0, 256.0, 280.0, 40.0, &full, &rest, &hidden), Some(Part::Open));
        // The question has two answers, and nothing below it can be clicked.
        let asking = State { asking: true, ..Default::default() };
        assert_eq!(at(80.0, 215.0, &full, &asking), Some(Part::Delete));
        assert_eq!(at(220.0, 215.0, &full, &asking), Some(Part::Cancel));
        assert_eq!(at(296.0, 100.0, &full, &asking), None);
    }

    #[test]
    fn a_double_click_on_empty_deletes_nothing() {
        for (w, h) in [(332.0, 256.0), (240.0, 170.0), (180.0, 140.0), (700.0, 600.0), (332.0, 140.0)] {
            let k = factor(w, h, USUAL);
            if rows(h, k) > 0 {
                assert!(!answers(w, h, k)[0].1.intersects(&empty_button(w, k)), "{w} x {h}");
            }
        }
    }

    #[test]
    fn the_menu_button_stays_clear() {
        for (w, h) in [(332.0, 256.0), (300.0, 200.0), (900.0, 700.0)] {
            assert!(!empty_button(w, factor(w, h, USUAL)).intersects(&crate::geometry::button_area(w)), "{w}");
        }
    }

    #[test]
    fn a_taller_tile_lists_more() {
        assert_eq!([88.0, 256.0, 400.0].map(|h| rows(h, factor(332.0, h, USUAL))), [0, 3, 5]);
    }

    #[test]
    fn writes_sizes_and_times() {
        assert_eq!([0, 512, 2048, 5 << 20].map(size), ["0 bytes", "512 bytes", "2 KB", "5 MB"]);
        assert_eq!([1000 << 20, 1_503_238_553, 25 << 30, 1200 << 30].map(size), ["1.0 GB", "1.4 GB", "25 GB", "1.2 TB"]);
        assert_eq!((count(1), count(23)), ("1 item".into(), "23 items".into()));
        let now = Date::new(2026, 12, 28).time() + 10 * 3600;
        let s = |back: i64| ago(now - back, now);
        assert_eq!([s(-5), s(30), s(60), s(5 * 60), s(3600), s(9 * 3600)], ["Just now", "Just now", "1 minute ago", "5 minutes ago", "1 hour ago", "9 hours ago"]);
        assert_eq!([s(11 * 3600), s(2 * DAY), s(9 * DAY), s(400 * DAY)], ["Yesterday", "Saturday", "December 19", "November 23, 2025"]);
    }

    #[test]
    fn sorts_files_by_name() {
        assert_eq!(["a.JPG", "b.xlsx", "c.tar.gz", "d", "e.pdf"].map(Sort::of), [Sort::Picture, Sort::Sheet, Sort::Archive, Sort::Document, Sort::Document]);
    }
}
