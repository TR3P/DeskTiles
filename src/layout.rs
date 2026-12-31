//! The saved layout: which tiles there are, where they are, what they show and how they look.
use crate::color::to_hex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

/// A rectangle in device-independent pixels, relative to a display's work area.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn intersects(&self, o: &Area) -> bool {
        self.x < o.right() && self.right() > o.x && self.y < o.bottom() && self.bottom() > o.y
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    /// Fits the rectangle into a display of this size, shrinking it only when it has to.
    pub fn clamp(&self, width: f64, height: f64) -> Area {
        let (width, height) = (width.max(1.0), height.max(1.0));
        let (w, h) = (self.w.clamp(1.0, width), self.h.clamp(1.0, height));
        Area::new(self.x.clamp(0.0, width - w), self.y.clamp(0.0, height - h), w, h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize)]
pub enum Style {
    /// Frosted glass over a blurred copy of the wallpaper.
    #[default]
    Glass,
    /// Almost solid color, without shine or an edge.
    Matte,
    /// Only a line.
    Outline,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Glass, Style::Matte, Style::Outline];

    pub fn name(self) -> &'static str {
        match self {
            Style::Glass => "Glass",
            Style::Matte => "Matte",
            Style::Outline => "Outline",
        }
    }
}

impl<'de> Deserialize<'de> for Style {
    /// A style from another release falls back to Glass instead of losing the layout.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Ok(Style::ALL.into_iter().find(|s| v.as_str() == Some(s.name())).unwrap_or_default())
    }
}

/// How all tiles look. Only the color differs between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Look {
    pub style: Style,
    /// How much the wallpaper is blurred, from 0 to 1.
    pub blur_strength: f64,
    /// How much the color of a Tile shows, from 0 to 1.
    pub tint_strength: f64,
    /// Brightness of the lit edge of the glass, from 0 to 1.
    pub border_brightness: f64,
}

impl Default for Look {
    fn default() -> Self {
        Self { style: Style::Glass, blur_strength: 0.50, tint_strength: 0.45, border_brightness: 0.10 }
    }
}

/// Means "no color".
pub const DEFAULT_COLOR: &str = "none";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Appearance {
    /// `#RRGGBB`, or `none`.
    #[serde(deserialize_with = "or_default")]
    pub color: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { color: DEFAULT_COLOR.into() }
    }
}

impl Appearance {
    pub fn normalize(&mut self) {
        let c = self.color.as_bytes();
        if c.len() == 7 && c[0] == b'#' && c[1..].iter().all(u8::is_ascii_hexdigit) {
            self.color.make_ascii_uppercase();
        } else {
            self.color = DEFAULT_COLOR.into();
        }
    }
    /// Red, green and blue, or None for a Tile without a color.
    pub fn rgb(&self) -> Option<[u8; 3]> {
        let v = u32::from_str_radix(self.color.strip_prefix('#')?, 16).ok()?;
        Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    }
    pub fn set_rgb(&mut self, rgb: Option<[u8; 3]>) {
        self.color = rgb.map_or(DEFAULT_COLOR.into(), to_hex);
    }
}

/// Where a Tile goes back to when its own display is connected again.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MonitorReturn {
    #[serde(deserialize_with = "or_default")]
    pub monitor_id: String,
    pub bounds: Area,
}

/// What a tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Clock,
    Weather,
    Calendar,
    System,
    RecycleBin,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Clock, Kind::Weather, Kind::Calendar, Kind::System, Kind::RecycleBin];
    /// Those of a new layout. The others are added by hand.
    const FIRST: [Kind; 4] = [Kind::Clock, Kind::Weather, Kind::Calendar, Kind::System];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Clock => "Clock",
            Kind::Weather => "Weather",
            Kind::Calendar => "Calendar",
            Kind::System => "System",
            Kind::RecycleBin => "Recycle Bin",
        }
    }

    /// The size of a new tile. Four of them make a block of two by two.
    pub fn size(self) -> (f64, f64) {
        match self {
            Kind::Clock | Kind::Weather | Kind::RecycleBin => (332.0, 256.0),
            Kind::Calendar | Kind::System => (332.0, 278.0),
        }
    }
}

/// Something a System tile can show, in the order in which it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Metric {
    Cpu,
    Ram,
    Gpu,
    Disk,
    Storage,
    Network,
    GpuTemp,
    SystemTemp,
    Battery,
}

impl Metric {
    pub const ALL: [Metric; 9] = [
        Metric::Cpu,
        Metric::Ram,
        Metric::Gpu,
        Metric::Disk,
        Metric::Storage,
        Metric::Network,
        Metric::GpuTemp,
        Metric::SystemTemp,
        Metric::Battery,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Ram => "RAM",
            Metric::Gpu => "GPU",
            Metric::Disk => "Disk activity",
            Metric::Storage => "Storage used",
            Metric::Network => "Network",
            Metric::GpuTemp => "GPU temp",
            Metric::SystemTemp => "System temp",
            Metric::Battery => "Battery",
        }
    }
}

/// A town for the weather.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Place {
    pub name: String,
    /// The state and country, to tell towns with the same name apart.
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// What a tile shows in detail. Each kind of tile uses only some of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Options {
    pub hours24: bool,
    pub seconds: bool,
    pub date: bool,

    pub place: Option<Place>,
    pub celsius: bool,
    pub hourly: bool,

    /// Private addresses of calendars in the iCalendar format. They work like passwords, so they
    /// must not be logged.
    pub calendars: Vec<String>,
    pub monday_first: bool,
    pub month: bool,
    pub events: bool,

    #[serde(deserialize_with = "known")]
    pub metrics: Vec<Metric>,

    pub empty_button: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hours24: false,
            seconds: false,
            date: true,
            place: None,
            celsius: false,
            hourly: true,
            calendars: Vec::new(),
            monday_first: false,
            month: false,
            events: true,
            metrics: vec![Metric::Cpu, Metric::Ram, Metric::Gpu],
            empty_button: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Tile {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub kind: Kind,
    pub bounds: Area,
    #[serde(deserialize_with = "or_default")]
    pub monitor_id: String,
    #[serde(deserialize_with = "or_default")]
    pub appearance: Appearance,
    #[serde(deserialize_with = "or_default")]
    pub options: Options,
    pub return_to: Option<MonitorReturn>,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            id: new_id(),
            kind: Kind::Clock,
            bounds: Area::new(100.0, 100.0, 332.0, 256.0),
            monitor_id: String::new(),
            appearance: Appearance::default(),
            options: Options::default(),
            return_to: None,
        }
    }
}

impl Tile {
    /// Resizes the Tile. On a stand-in display, its size at home changes only where it was resized.
    pub fn resize_to(&mut self, bounds: Area) {
        let previous = std::mem::replace(&mut self.bounds, bounds);
        if let Some(home) = &mut self.return_to {
            if (bounds.w - previous.w).abs() > 0.1 {
                home.bounds.w = bounds.w;
            }
            if (bounds.h - previous.h).abs() > 0.1 {
                home.bounds.h = bounds.h;
            }
        }
    }
}

/// The way of showing panels behind the icons that worked on a Windows build.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PanelMode {
    pub mode: usize,
    pub windows_build: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Layout {
    pub version: i64,
    #[serde(deserialize_with = "known")]
    pub tiles: Vec<Tile>,
    #[serde(deserialize_with = "or_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_mode: Option<PanelMode>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { version: 1, tiles: Vec::new(), look: Look::default(), panel_mode: None }
    }
}

impl Layout {
    pub fn normalize(&mut self) {
        let mut ids = HashSet::new();
        for s in &mut self.tiles {
            if s.id.trim().is_empty() || !ids.insert(s.id.clone()) {
                s.id = new_id();
                ids.insert(s.id.clone());
            }
            s.options.metrics.sort();
            s.options.metrics.dedup();
            s.appearance.normalize();
            if s.return_to.as_ref().is_some_and(|r| r.monitor_id.is_empty()) {
                s.return_to = None;
            }
        }
        for v in [&mut self.look.blur_strength, &mut self.look.tint_strength, &mut self.look.border_brightness] {
            *v = v.clamp(0.0, 1.0);
        }
    }
    pub fn tile(&self, id: &str) -> Option<&Tile> {
        self.tiles.iter().find(|s| s.id == id)
    }
    pub fn tile_mut(&mut self, id: &str) -> Option<&mut Tile> {
        self.tiles.iter_mut().find(|s| s.id == id)
    }
}

fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// Leaves out what this version doesn't know, instead of losing the whole layout.
fn known<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let list: Option<Vec<Value>> = Option::deserialize(d)?;
    Ok(list.unwrap_or_default().into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// The tiles of a new layout: a block of two by two at the right side of a display.
pub fn first_tiles(width: f64, height: f64, options: &Options) -> Vec<Tile> {
    const GAP: f64 = 16.0;
    let mut tiles = Vec::new();
    let left = (width - 2.0 * 332.0 - 2.0 * GAP).max(0.0);
    let block = Kind::Clock.size().1 + GAP + Kind::Calendar.size().1;
    let mut y = 148f64.min((height - block) / 2.0).max(0.0);
    for row in Kind::FIRST.chunks(2) {
        for (i, &kind) in row.iter().enumerate() {
            let (w, h) = kind.size();
            let bounds = Area::new(left + i as f64 * (w + GAP), y, w, h);
            tiles.push(Tile { kind, bounds, options: options.clone(), ..Default::default() });
        }
        y += row[0].size().1 + GAP;
    }
    tiles
}

/// A random ID. The hasher keys come from the system.
fn new_id() -> String {
    let part = || std::hash::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

/// Reads and writes `layout.json`, with one backup.
pub struct Store {
    pub folder: PathBuf,
}

impl Store {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self { folder: folder.into() }
    }
    pub fn file(&self) -> PathBuf {
        self.folder.join("layout.json")
    }
    pub fn backup(&self) -> PathBuf {
        self.folder.join("layout.backup.json")
    }

    fn parse(bytes: &[u8]) -> Result<Layout, String> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let layout: Layout = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        match layout.version {
            1 => Ok(layout),
            v => Err(format!("Layout version {v} is not supported.")),
        }
    }

    /// Loads the layout, or else its backup. The second value says what went wrong. A file that
    /// can't be read is copied aside, so nothing is lost when a new layout is saved.
    pub fn load(&self) -> (Layout, Option<String>) {
        let mut warning = None;
        for path in [self.file(), self.backup()] {
            let result = match fs::read(&path) {
                Ok(bytes) => Self::parse(&bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => Err(e.to_string()),
            };
            match result {
                Ok(mut layout) => {
                    layout.normalize();
                    return (layout, warning);
                }
                Err(e) => {
                    let stamp = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_millis());
                    let mut kept = path.clone().into_os_string();
                    kept.push(format!(".unreadable-{stamp}"));
                    _ = fs::copy(&path, kept);
                    warning.get_or_insert(e);
                }
            }
        }
        (Layout::default(), warning)
    }

    pub fn save(&self, layout: &Layout) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let file = self.file();
        let bytes = serde_json::to_vec_pretty(layout)?;
        let existing = match fs::read(&file) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if existing.as_ref() == Some(&bytes) {
            return Ok(());
        }
        // Only a layout that can be read may replace the backup.
        if let Some(old) = existing.filter(|b| Self::parse(b).is_ok()) {
            replace(&self.backup(), &old)?;
        }
        replace(&file, &bytes)
    }
}

/// Writes to a temporary file first, so a crash can't leave half a file.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut f = fs::File::create(&temporary)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("desktiles-{name}-{}", new_id()));
        Store::new(dir)
    }

    #[test]
    fn repairs_bad_values() {
        let json = r#"{"Tiles":[null,{"Id":"a","Kind":"Weather","Appearance":null},{"Id":"a","Kind":"Toaster"},
            {"Id":"a","Kind":"System","Appearance":{"Color":"red"},"ReturnTo":{"MonitorId":null},
             "Options":{"Metrics":["Ram","Fan","Cpu","Ram"]}}],
            "Look":{"Style":"Neon","TintStrength":7}}"#;
        let mut l = Store::parse(json.as_bytes()).unwrap();
        l.normalize();
        assert_eq!(l.tiles.len(), 2);
        assert_eq!((l.tiles[0].kind, l.tiles[1].kind), (Kind::Weather, Kind::System));
        assert_ne!(l.tiles[0].id, l.tiles[1].id);
        assert_eq!(l.tiles[1].appearance, Appearance::default());
        assert_eq!(l.tiles[1].options.metrics, [Metric::Cpu, Metric::Ram]);
        assert_eq!(l.look, Look { tint_strength: 1.0, ..Default::default() });
        assert_eq!(l.tiles[1].return_to, None);
        assert_eq!(Store::parse(br#"{"Tiles":null}"#).unwrap().tiles, []);
    }

    #[test]
    fn colors() {
        let mut a = Appearance::default();
        assert_eq!(a.rgb(), None);
        a.set_rgb(Some([1, 2, 255]));
        assert_eq!((a.color.as_str(), a.rgb()), ("#0102FF", Some([1, 2, 255])));
        a.set_rgb(None);
        a.normalize();
        assert_eq!(a, Appearance::default());
    }

    #[test]
    fn the_first_tiles_fit_and_do_not_overlap() {
        for (width, height) in [(1280.0, 672.0), (1920.0, 1032.0)] {
            let tiles = first_tiles(width, height, &Options::default());
            assert_eq!(tiles.len(), 4);
            for (i, t) in tiles.iter().enumerate() {
                assert!(t.bounds.x >= 0.0 && t.bounds.right() <= width - 16.0 && t.bounds.bottom() <= height);
                assert!(!tiles[..i].iter().any(|o| o.bounds.intersects(&t.bounds)));
            }
        }
    }

    #[test]
    fn keeps_a_backup_and_recovers_from_it() {
        let store = temp("backup");
        let mut l = Layout { tiles: vec![Tile { id: "one".into(), ..Default::default() }], ..Default::default() };
        store.save(&l).unwrap();
        l.tiles[0].id = "two".into();
        store.save(&l).unwrap();
        assert_eq!(store.load().0.tiles[0].id, "two");
        // Saving the same layout again leaves the backup alone.
        store.save(&l).unwrap();
        fs::write(store.file(), "broken!").unwrap();
        let (recovered, warning) = store.load();
        assert_eq!(recovered.tiles[0].id, "one");
        assert!(warning.is_some());
        // The broken file must not replace the good backup.
        store.save(&recovered).unwrap();
        assert!(Store::parse(&fs::read(store.backup()).unwrap()).is_ok());
        let kept = |e: &fs::DirEntry| e.file_name().to_string_lossy().contains("unreadable");
        assert_eq!(fs::read_dir(&store.folder).unwrap().filter(|e| kept(e.as_ref().unwrap())).count(), 1);
        fs::write(store.file(), r#"{"Version":2}"#).unwrap();
        assert!(store.load().1.is_some());
        fs::remove_dir_all(store.folder).unwrap();
    }

    #[test]
    fn resizing_away_from_home_keeps_the_other_dimension() {
        let mut s = Tile {
            bounds: Area::new(10.0, 10.0, 100.0, 100.0),
            return_to: Some(MonitorReturn { monitor_id: "home".into(), bounds: Area::new(20.0, 20.0, 300.0, 200.0) }),
            ..Default::default()
        };
        s.resize_to(Area::new(10.0, 10.0, 100.0, 120.0));
        assert_eq!(s.return_to.unwrap().bounds, Area::new(20.0, 20.0, 300.0, 120.0));
    }

    #[test]
    fn clamps_to_a_display() {
        assert_eq!(Area::new(-30.0, 999.0, 1200.0, 400.0).clamp(800.0, 600.0), Area::new(0.0, 200.0, 800.0, 400.0));
        assert!(!Area::new(0.0, 0.0, 100.0, 100.0).intersects(&Area::new(100.0, 0.0, 10.0, 10.0)));
    }
}
