//! Draws tiles in memory, without touching the desktop, the saved layout or the network.
use super::{paint, sampler, clock};
use desktiles_core::calendar::Occurrence;
use desktiles_core::date::{Date, DAY};
use desktiles_core::geometry::MIN_HEIGHT;
use desktiles_core::glass::{self, Backdrop, Picture};
use desktiles_core::layout::{first_tiles, Area, Kind, Look, Metric, Options, Place, Style, Tile};
use desktiles_core::panel::{self, Panel};
use desktiles_core::raster::Canvas;
use desktiles_core::rect::Rect;
use desktiles_core::recycle::{self, Contents, Item, Sort, State};
use desktiles_core::stats::History;
use desktiles_core::tiles::{self, News, Page, Palette, Pen};
use desktiles_core::weather::{Moment, Sky, Weather};
use std::process::ExitCode;

/// Made-up contents for the tiles, at 10:42 on December 28, 2026.
struct Sample {
    now: i64,
    weather: Weather,
    events: Vec<Occurrence>,
    history: History,
    bin: Contents,
    /// What a Recycle Bin tile is in the middle of.
    state: State,
}

impl Sample {
    fn new() -> Self {
        let day = Date::new(2026, 12, 28).time();
        let now = day + 10 * 3600 + 42 * 60;
        let moment = |time, fahrenheit: f64, sky| Moment { time, celsius: (fahrenheit - 32.0) / 1.8, sky, day: true };
        let skies = [Sky::PartlyCloudy, Sky::PartlyCloudy, Sky::PartlyCloudy, Sky::Cloudy, Sky::Rain, Sky::Snow, Sky::Thunder, Sky::Fog, Sky::Clear];
        let hours = (0..24).map(|i| {
            let mut m = moment(day + (11 + i) * 3600, [37.0, 38.0, 38.0, 37.0, 36.0][i as usize % 5], skies[i as usize % 9]);
            m.day = i < 9;
            m
        });
        let item = |name: &str, sort, back| Item { id: name.into(), name: name.into(), sort, deleted: now - back };
        let event = |from: i64, to: i64, title: &str| Occurrence { timed: true, start: day + from * 1800, end: day + to * 1800, title: title.into() };
        let mut history = History::default();
        for i in 0..60 {
            let wave = |a: f32, b: f32| (i as f32 * a).sin() * b + (i as f32 * a * 2.7).cos() * b * 0.6;
            let mut s = [None; Metric::ALL.len()];
            for (k, v) in [18.0, 42.0, 6.0, 12.0, 61.0, 2_400_000.0, 54.0, 38.0, 83.0].into_iter().enumerate() {
                s[k] = Some(if i == 59 { v } else { v + wave(0.45 + k as f32 * 0.05, v * 0.3) });
            }
            history.push(s);
        }
        Self {
            now,
            weather: Weather::new(moment(now, 36.0, Sky::PartlyCloudy), hours.collect(), 0),
            events: vec![event(22, 23, "Team sync"), event(28, 30, "Project review")],
            history,
            bin: Contents {
                count: 23,
                bytes: 1_503_238_553,
                items: vec![
                    item("Draft v2.docx", Sort::Document, 5 * 60),
                    item("IMG_2041.jpg", Sort::Picture, 3600),
                    item("Old project", Sort::Folder, 15 * 3600),
                    item("Budget.xlsx", Sort::Sheet, 2 * DAY),
                    item("Photos.zip", Sort::Archive, 9 * DAY),
                ],
            },
            state: State::default(),
        }
    }

    fn draw(&self, p: &mut Pen, kind: Kind, o: &Options) {
        match kind {
            Kind::Clock => tiles::clock(p, self.now, o),
            Kind::Weather => tiles::weather(p, self.now, News::Here(&self.weather), o),
            Kind::Calendar => tiles::calendar(p, self.now, Page::default(), None, News::Here(&self.events), o),
            Kind::System => tiles::system(p, &self.history, o),
            Kind::RecycleBin => {
                let lit = self.bin.items.iter().map(|i| i.deleted).max().filter(|t| *t == self.now);
                recycle::draw(p, self.now, News::Here(&self.bin), lit, &self.state, o);
            }
        }
    }
}

fn options() -> Options {
    Options { place: Some(Place { name: "Boulder".into(), region: "Colorado, United States".into(), ..Default::default() }), ..Default::default() }
}

/// Draws a tile onto a picture of the screen.
fn draw(c: &mut Canvas, sample: &Sample, backdrops: &[Backdrop], look: &Look, t: &Tile) {
    let scale = c.scale;
    let b = t.bounds;
    let r = Rect::rounded(Area::new(b.x * scale, b.y * scale, b.w * scale, b.h * scale));
    let color = t.appearance.rgb();
    let mut p = glass::draw(r, backdrops, look, color, scale);
    let colors = Palette::of(p.dark_ink, look.style, color.is_some());
    let mut canvas = Canvas { px: &mut p.px, w: r.w, h: r.h, scale };
    sample.draw(&mut Pen { canvas: &mut canvas, ink: &mut paint::Ink, colors }, t.kind, &t.options);
    for (y, &(first, last)) in p.rows.iter().enumerate() {
        let from = ((y as i32 * r.w + first) * 4) as usize;
        let to = (((r.y + y as i32) * c.w + r.x + first) * 4) as usize;
        let len = ((last - first) * 4) as usize;
        c.px[to..to + len].copy_from_slice(&p.px[from..from + len]);
    }
}

/// An evening sky over dark water, or a bright morning.
fn wallpaper(w: i32, h: i32, bright: bool) -> Vec<[f32; 3]> {
    let stops: [[f32; 3]; 4] = if bright {
        [[0.62, 0.78, 0.93], [0.86, 0.91, 0.96], [0.98, 0.93, 0.85], [0.80, 0.86, 0.84]]
    } else {
        [[0.17, 0.23, 0.34], [0.33, 0.42, 0.55], [0.60, 0.50, 0.53], [0.07, 0.12, 0.20]]
    };
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
            let ridge = 0.62 - 0.10 * (x * 7.0).sin().abs() - 0.05 * (x * 17.0 + 1.0).sin().abs();
            if y > ridge {
                let dark = if bright { 0.75 } else { 0.55 };
                return stops[3].map(|v| v * (dark + (y - ridge) * 0.9));
            }
            let t = y / 0.62 * 2.0;
            let i = (t as usize).min(1);
            std::array::from_fn(|c| stops[i][c] + (stops[i + 1][c] - stops[i][c]) * (t - i as f32))
        })
        .collect()
}

/// A display with a wallpaper, as a picture and as the backdrop of tiles.
fn screen(w: i32, h: i32, look: &Look, bright: bool, scale: f64) -> (Vec<u8>, [Backdrop; 1]) {
    let (sigma, shrink) = glass::blur(look.blur_strength, scale);
    let sharp = wallpaper(w, h, bright);
    let px = sharp.iter().flat_map(|c| [c[2], c[1], c[0], 1.0].map(|v| (v * 255.0 + 0.5) as u8)).collect();
    let (sw, sh) = (w / shrink, h / shrink);
    let mut picture = Picture { w: sw as usize, h: sh as usize, px: wallpaper(sw, sh, bright) };
    picture.blur(sigma / shrink as f32);
    let sharp = sharp.into_iter().map(|c| c.map(|v| (v * 255.0 + 0.5) as u8)).collect();
    (px, [Backdrop { monitor: Rect::new(0, 0, w, h), picture, shrink, sharp: Some(sharp) }])
}

fn write_bitmap(file: &str, w: i32, h: i32, px: &[u8]) -> std::io::Result<()> {
    let mut out = b"BM".to_vec();
    for v in [54 + px.len() as u32, 0, 54, 40, w as u32, (-h) as u32, 1 | 32 << 16, 0, px.len() as u32, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(px);
    std::fs::write(file, out)
}

/// Draws pictures for each part of the app: `name-tiles.bmp` and so on.
pub fn save(name: &str) -> ExitCode {
    let sample = Sample::new();
    let mut ok = true;
    let mut picture = |part: &str, w: f64, h: f64, scale: f64, look: Look, bright: bool, tiles: &[Tile]| {
        let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
        let (mut px, backdrops) = screen(pw, ph, &look, bright, scale);
        let mut c = Canvas { px: &mut px, w: pw, h: ph, scale };
        tiles.iter().for_each(|t| draw(&mut c, &sample, &backdrops, &look, t));
        ok &= write_bitmap(&format!("{name}-{part}.bmp"), pw, ph, &px).is_ok();
    };
    picture("tiles", 1280.0, 720.0, 1.5, Look::default(), false, &first_tiles(1280.0, 720.0, &options()));

    // One of each kind and style, with more to show.
    let full = Options { month: true, seconds: true, hours24: true, monday_first: true, metrics: Metric::ALL.to_vec(), ..options() };
    let mut many = first_tiles(700.0, 600.0, &options());
    for t in first_tiles(700.0, 600.0, &full) {
        many.push(Tile { bounds: Area { x: t.bounds.x + 700.0, h: t.bounds.h + if t.kind == Kind::Calendar { 60.0 } else { 0.0 }, ..t.bounds }, ..t });
    }
    let sizes = [(Kind::Clock, 120.0, MIN_HEIGHT), (Kind::Weather, 160.0, 110.0), (Kind::Calendar, 200.0, 160.0), (Kind::System, 180.0, 200.0), (Kind::Weather, 330.0, 220.0), (Kind::RecycleBin, 220.0, 160.0)];
    let mut x = 16.0;
    for (kind, w, h) in sizes {
        many.push(Tile { kind, bounds: Area::new(x, 680.0, w, h), options: options(), ..Default::default() });
        x += w + 12.0;
    }
    for t in many.iter_mut().skip(8).step_by(2) {
        t.appearance.set_rgb(Some(glass::COLORS[5]));
    }
    for style in Style::ALL {
        for bright in [false, true] {
            let part = format!("{}-{}", style.name(), if bright { "light" } else { "dark" }).to_lowercase();
            picture(&part, 1400.0, 920.0, 1.0, Look { style, ..Default::default() }, bright, &many);
        }
    }
    for kind in Kind::ALL {
        let dark = matches!(kind, Kind::Clock | Kind::Weather);
        let (w, h) = (panel::WIDTH as i32, panel::HEIGHT as i32);
        let mut px = vec![0; (w * h * 4) as usize];
        let view = Panel::new(kind, options(), None, Look::default(), dark);
        view.draw(&mut Canvas { px: &mut px, w, h, scale: 1.0 }, &mut paint::Ink);
        ok &= write_bitmap(&format!("{name}-panel-{}.bmp", kind.name().to_lowercase().replace(' ', "-")), w, h, &px).is_ok();
    }
    // A Recycle Bin tile, while files are dragged onto it and when it asks.
    let mut sample = Sample::new();
    let states = [
        State { hot: Some(tiles::Part::Restore(1)), ..Default::default() },
        State { over: Some("Budget.xlsx".into()), ..Default::default() },
        State { asking: true, ..Default::default() },
    ];
    let (tw, th) = Kind::RecycleBin.size();
    let (w, h, scale) = (tw * 3.0 + 96.0, th + 48.0, 1.5);
    let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
    let (mut px, backdrops) = screen(pw, ph, &Look::default(), false, scale);
    for (i, state) in states.into_iter().enumerate() {
        sample.state = state;
        let bounds = Area::new(24.0 + i as f64 * (tw + 24.0), 24.0, tw, th);
        let tile = Tile { kind: Kind::RecycleBin, bounds, options: options(), ..Default::default() };
        draw(&mut Canvas { px: &mut px, w: pw, h: ph, scale }, &sample, &backdrops, &Look::default(), &tile);
    }
    ok &= write_bitmap(&format!("{name}-recycle.bmp"), pw, ph, &px).is_ok();
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Checks a build: draws each kind of tile in each style, and reads this PC once.
pub fn smoke_test() -> ExitCode {
    let sample = Sample::new();
    let mut ok = true;
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for (style, kind) in Style::ALL.into_iter().flat_map(|s| Kind::ALL.map(|k| (s, k))) {
            let look = Look { style, ..Default::default() };
            let (w, h) = kind.size();
            let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
            let (px, backdrops) = screen(pw, ph, &look, false, scale);
            let bare = glass::draw(Rect::new(0, 0, pw, ph), &backdrops, &look, None, scale);
            let mut full = px.clone();
            let tile = Tile { kind, bounds: Area::new(0.0, 0.0, w, h), options: options(), ..Default::default() };
            draw(&mut Canvas { px: &mut full, w: pw, h: ph, scale }, &sample, &backdrops, &look, &tile);
            // Text and lines cover some of the tile, but only a small part of it.
            let changed = full.chunks(4).zip(bare.px.chunks(4)).filter(|(a, b)| a != b).count() as f64 / (pw * ph) as f64;
            ok &= (0.005..0.35).contains(&changed) && full.chunks(4).all(|p| p[3] == 255);
        }
    }
    let s = sampler::sample();
    ok &= s[Metric::Cpu as usize].is_some() && s[Metric::Ram as usize].is_some_and(|v| v > 0.0);
    ok &= (clock::local(clock::utc()) - clock::utc()).abs() <= 14 * 3600 + 1 && clock::utc() > Date::new(2026, 1, 1).0 * DAY;
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
