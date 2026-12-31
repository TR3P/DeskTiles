//! The Customize panel: what it holds, where each control is, and how it looks. The window
//! around it, and the text drawing, are in `win`.
//!
//! It has three columns: what this tile shows, the color of this tile, and the look of all tiles.
use crate::color::{to_hex, Hsv};
use crate::glass::{self, Backdrop, Picture, COLORS};
use crate::layout::{Area, Kind, Look, Metric, Options, Style};
use crate::raster::{from_rgb, with_alpha, Canvas};
use crate::rect::Rect;
use crate::text::{Align, DrawText, Text, Weight};

pub const WIDTH: f64 = 924.0;
pub const HEIGHT: f64 = 377.0;
const FIRST: f64 = 18.0;
const LEFT: f64 = 324.0;
const RIGHT: f64 = 630.0;
const INNER: f64 = WIDTH - RIGHT - FIRST;

/// Something that a tile can show or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Hours24,
    Seconds,
    Date,
    Celsius,
    Hourly,
    Events,
    Month,
    MondayFirst,
    Metric(Metric),
    EmptyButton,
}

impl Switch {
    pub fn all(kind: Kind) -> Vec<Switch> {
        match kind {
            Kind::Clock => vec![Switch::Hours24, Switch::Seconds, Switch::Date],
            Kind::Weather => vec![Switch::Celsius, Switch::Hourly, Switch::Hours24],
            Kind::Calendar => vec![Switch::Events, Switch::Month, Switch::MondayFirst, Switch::Hours24],
            Kind::System => Metric::ALL.map(Switch::Metric).to_vec(),
            Kind::RecycleBin => vec![Switch::EmptyButton],
        }
    }

    fn name(self) -> &'static str {
        match self {
            Switch::Hours24 => "24-hour clock",
            Switch::Seconds => "Seconds",
            Switch::Date => "Date",
            Switch::Celsius => "Use Celsius",
            Switch::Hourly => "Hourly forecast",
            Switch::Events => "Events",
            Switch::Month => "Whole month",
            Switch::MondayFirst => "Week starts on Monday",
            Switch::Metric(m) => m.name(),
            Switch::EmptyButton => "Empty button",
        }
    }

    pub fn is_on(self, o: &Options) -> bool {
        match self {
            Switch::Hours24 => o.hours24,
            Switch::Seconds => o.seconds,
            Switch::Date => o.date,
            Switch::Celsius => o.celsius,
            Switch::Hourly => o.hourly,
            Switch::Events => o.events,
            Switch::Month => o.month,
            Switch::MondayFirst => o.monday_first,
            Switch::Metric(m) => o.metrics.contains(&m),
            Switch::EmptyButton => o.empty_button,
        }
    }

    pub fn flip(self, o: &mut Options) {
        let value = match self {
            Switch::Hours24 => &mut o.hours24,
            Switch::Seconds => &mut o.seconds,
            Switch::Date => &mut o.date,
            Switch::Celsius => &mut o.celsius,
            Switch::Hourly => &mut o.hourly,
            Switch::Events => &mut o.events,
            Switch::Month => &mut o.month,
            Switch::MondayFirst => &mut o.monday_first,
            Switch::EmptyButton => &mut o.empty_button,
            Switch::Metric(m) => {
                let before = o.metrics.len();
                o.metrics.retain(|x| *x != m);
                if o.metrics.len() == before {
                    o.metrics.push(m);
                    o.metrics.sort();
                }
                return;
            }
        };
        *value = !*value;
    }
}

pub const SLIDERS: [(Control, &str); 3] =
    [(Control::Blur, "Blur strength"), (Control::Tint, "Tint strength"), (Control::Border, "Border brightness")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Close,
    /// The text box for a town or for calendar links.
    Source,
    Switch(Switch),
    Style(Style),
    /// A color by its place in the grid. 0 is no color.
    Color(usize),
    /// The color that was last picked or typed, if it isn't in the grid.
    CustomColor,
    /// The square with every saturation and brightness of a hue.
    Shade,
    Hue,
    Hex,
    Blur,
    Tint,
    Border,
    Reset,
}

impl Control {
    pub fn is_slider(self) -> bool {
        SLIDERS.iter().any(|s| s.0 == self)
    }

    /// Whether it follows the pointer while the button is down, and the arrow keys.
    pub fn is_dragged(self) -> bool {
        self.is_slider() || matches!(self, Control::Shade | Control::Hue)
    }
}

pub struct Theme {
    pub back: u32,
    pub text: u32,
    muted: u32,
    line: u32,
    pub control: u32,
    track: u32,
    pub accent: u32,
    pub danger: u32,
}

impl Theme {
    pub fn of(dark: bool) -> &'static Theme {
        if dark { &DARK } else { &LIGHT }
    }
}

const LIGHT: Theme = Theme {
    back: 0xFFF9F9FA,
    text: 0xFF1B1B1D,
    muted: 0xFF62646B,
    line: 0x1A000000,
    control: 0xFFFFFFFF,
    track: 0xFFC4C6CB,
    accent: 0xFF0F63C7,
    danger: 0xFFC42B31,
};
const DARK: Theme = Theme {
    back: 0xFF26262A,
    text: 0xFFF4F4F6,
    muted: 0xFFB0B2BA,
    line: 0x21FFFFFF,
    control: 0xFF48494F,
    track: 0xFF696B73,
    accent: 0xFF6CB2FF,
    danger: 0xFFFF8087,
};

pub struct Panel {
    pub kind: Kind,
    /// What the tile shows.
    pub options: Options,
    /// How the search for a town or the last visit to a calendar went.
    pub status: String,
    /// The color of the tile.
    color: Option<[u8; 3]>,
    /// Where the color picker is. Kept apart from the color, because gray has no hue.
    hsv: Hsv,
    /// The last color that isn't in the grid.
    custom: Option<[u8; 3]>,
    /// The look of all Tiles.
    pub look: Look,
    pub dark: bool,
    pub hot: Option<Control>,
    /// The control that the keyboard acts on. Shown once the keyboard is used.
    pub focus: Option<Control>,
    /// The control that a text box covers.
    pub typing: Option<Control>,
}

impl Panel {
    pub fn new(kind: Kind, options: Options, color: Option<[u8; 3]>, look: Look, dark: bool) -> Self {
        let mut hsv = Hsv { h: 0.0, s: 0.0, v: 0.0 };
        // Where the picker starts when the Tile has no color.
        hsv.set_rgb(COLORS[5]);
        let status = String::new();
        let mut p = Panel { kind, options, status, color: None, hsv, custom: None, look, dark, hot: None, focus: None, typing: None };
        p.set_color(color);
        p
    }

    /// All controls that can be used now, in keyboard order.
    pub fn controls(&self) -> Vec<Control> {
        let mut out: Vec<_> = self.has_source().then_some(Control::Source).into_iter().collect();
        out.extend(Switch::all(self.kind).into_iter().map(Control::Switch));
        out.extend((0..=COLORS.len()).map(Control::Color));
        out.extend([Control::CustomColor, Control::Shade, Control::Hue, Control::Hex]);
        out.extend(Style::ALL.map(Control::Style));
        out.extend(SLIDERS.map(|s| s.0).into_iter().filter(|c| self.enabled(*c)));
        out.extend([Control::Reset, Control::Close]);
        out
    }

    /// An outline has no surface to blur or tint, and only glass has a lit edge.
    fn enabled(&self, c: Control) -> bool {
        match c {
            Control::Blur | Control::Tint => self.look.style != Style::Outline,
            Control::Border => self.look.style == Style::Glass,
            _ => true,
        }
    }

    /// Whether the tile needs to be told where to get what it shows.
    pub fn has_source(&self) -> bool {
        matches!(self.kind, Kind::Weather | Kind::Calendar)
    }

    /// What the text box for the source starts with.
    pub fn source(&self) -> String {
        match self.kind {
            Kind::Weather => self.options.place.as_ref().map_or(String::new(), |p| p.name.clone()),
            _ => self.options.calendars.join(" "),
        }
    }

    fn swatch(i: usize) -> Area {
        let step = INNER / 5.0;
        Area::new(LEFT + step * (i % 5) as f64 + (step - 30.0) / 2.0, 83.0 + 40.0 * (i / 5) as f64, 30.0, 30.0)
    }

    fn area(&self, c: Control) -> Area {
        match c {
            Control::Close => Area::new(WIDTH - 42.0, 12.0, 30.0, 30.0),
            Control::Source => Area::new(FIRST, 106.0, INNER, 31.0),
            Control::Switch(s) => {
                let i = Switch::all(self.kind).iter().position(|x| *x == s).unwrap_or(0) as f64;
                let top = if self.has_source() { 204.0 } else { 80.0 };
                Area::new(FIRST, top + 31.0 * i, INNER, 30.0)
            }
            Control::Style(s) => Area::new(RIGHT + 96.0 * s as usize as f64, 81.0, 84.0, 82.0),
            Control::Color(i) => Self::swatch(i),
            Control::CustomColor => Self::swatch(COLORS.len() + 1),
            Control::Shade => Area::new(LEFT, 171.0, INNER, 110.0),
            Control::Hue => Area::new(LEFT, 293.0, INNER, 14.0),
            Control::Hex => Area::new(LEFT + 38.0, 319.0, INNER - 79.0, 31.0),
            Control::Blur => Area::new(RIGHT, 197.0, INNER, 20.0),
            Control::Tint => Area::new(RIGHT, 247.0, INNER, 20.0),
            Control::Border => Area::new(RIGHT, 297.0, INNER, 20.0),
            Control::Reset => Area::new(WIDTH - FIRST - 67.0, 328.0, 67.0, 31.0),
        }
    }

    /// Where a text box goes, inside its frame.
    pub fn text_box(&self, c: Control) -> Area {
        let a = self.area(c);
        Area::new(a.x + 10.0, a.y + 6.0, a.w - 20.0, 19.0)
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Control> {
        self.controls().into_iter().find(|&c| {
            let a = self.area(c);
            // Room around the small controls, so they are easy to hit.
            let slack = if c.is_dragged() || matches!(c, Control::Color(_) | Control::CustomColor) { 5.0 } else { 0.0 };
            Area::new(a.x - slack, a.y - slack, a.w + 2.0 * slack, a.h + 2.0 * slack).contains(x, y)
        })
    }

    fn value(&self, c: Control) -> f64 {
        match c {
            Control::Blur => self.look.blur_strength,
            Control::Tint => self.look.tint_strength,
            _ => self.look.border_brightness,
        }
    }

    /// Sets a slider, in whole percents. Returns whether it changed.
    fn set_value(&mut self, c: Control, v: f64) -> bool {
        let v = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let slot = match c {
            Control::Blur => &mut self.look.blur_strength,
            Control::Tint => &mut self.look.tint_strength,
            _ => &mut self.look.border_brightness,
        };
        std::mem::replace(slot, v) != v
    }

    pub fn color(&self) -> Option<[u8; 3]> {
        self.color
    }

    pub fn set_color(&mut self, color: Option<[u8; 3]>) {
        self.color = color;
        if let Some(rgb) = color {
            self.hsv.set_rgb(rgb);
            self.keep_custom();
        }
    }

    fn keep_custom(&mut self) {
        if self.selected_color() == Control::CustomColor {
            self.custom = self.color;
        }
    }

    /// Moves the color picker. Returns whether anything changed.
    fn set_hsv(&mut self, hsv: Hsv) -> bool {
        let hsv = Hsv { h: hsv.h.clamp(0.0, 1.0), s: hsv.s.clamp(0.0, 1.0), v: hsv.v.clamp(0.0, 1.0) };
        let color = Some(hsv.to_rgb());
        let changed = (hsv, color) != (self.hsv, self.color);
        (self.hsv, self.color) = (hsv, color);
        self.keep_custom();
        changed
    }

    /// Moves a control to the pointer. Returns whether anything changed.
    pub fn drag(&mut self, c: Control, x: f64, y: f64) -> bool {
        let a = self.area(c);
        let (x, y) = ((x - a.x) / a.w, (y - a.y) / a.h);
        match c {
            Control::Shade => self.set_hsv(Hsv { s: x, v: 1.0 - y, ..self.hsv }),
            Control::Hue => self.set_hsv(Hsv { h: x, ..self.hsv }),
            _ => self.set_value(c, x),
        }
    }

    /// Moves a control by one step of the arrow keys, right and up. Returns whether anything changed.
    pub fn nudge(&mut self, c: Control, right: f64, up: f64) -> bool {
        let Hsv { h, s, v } = self.hsv;
        match c {
            Control::Shade => self.set_hsv(Hsv { h, s: s + right * 0.05, v: v + up * 0.05 }),
            Control::Hue => self.set_hsv(Hsv { h: h + (right + up) / 72.0, s, v }),
            _ => self.set_value(c, self.value(c) + (right + up) * 0.05),
        }
    }

    pub fn pick_color(&mut self, i: usize) {
        self.set_color(i.checked_sub(1).and_then(|i| COLORS.get(i)).copied());
    }

    /// Goes back to the last color that isn't in the grid, or starts one from the current hue.
    pub fn pick_custom(&mut self) {
        let start = Hsv { s: 1.0, v: 1.0, ..self.hsv }.to_rgb();
        self.set_color(Some(self.custom.unwrap_or(start)));
    }

    /// Puts the sliders back, and takes the color off this Tile. Keeps the style.
    pub fn reset(&mut self) {
        self.color = None;
        self.look = Look { style: self.look.style, ..Default::default() };
    }

    fn selected_color(&self) -> Control {
        let Some(color) = self.color else { return Control::Color(0) };
        COLORS.iter().position(|c| *c == color).map_or(Control::CustomColor, |i| Control::Color(i + 1))
    }

    /// Moves the keyboard to the next or previous control.
    pub fn step_focus(&mut self, by: isize) {
        let all = self.controls();
        let at = self.focus.and_then(|f| all.iter().position(|c| *c == f));
        let next = match at {
            Some(i) => (i as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by < 0 => all.len() - 1,
            None => 0,
        };
        self.focus = Some(all[next]);
    }

    pub fn draw(&self, c: &mut Canvas, ink: &mut dyn DrawText) {
        let t = Theme::of(self.dark);
        let label = Text { size: 14.0, weight: Weight::Normal, color: t.text, align: Align::Left };
        c.fill_round(t.back, Area::new(-2.0, -2.0, WIDTH + 4.0, HEIGHT + 4.0), 0.0);

        let close = self.area(Control::Close);
        ink.text(c, &format!("Customize {}", self.kind.name()), Area::new(FIRST, 14.0, close.x - FIRST - 6.0, 26.0), Text { size: 15.0, weight: Weight::Semibold, ..label });
        if self.hot == Some(Control::Close) {
            c.fill_round(t.line, close, 6.0);
        }
        let (x, y) = (close.x + 15.0, close.y + 15.0);
        c.line(t.muted, 1.4, (x - 4.0, y - 4.0), (x + 4.0, y + 4.0));
        c.line(t.muted, 1.4, (x - 4.0, y + 4.0), (x + 4.0, y - 4.0));

        let heading = |x: f64| Area::new(x, 50.0, INNER, 22.0);
        ink.text(c, "Show on this tile", heading(FIRST), label);
        self.draw_options(c, ink, t, label);
        for x in [LEFT, RIGHT] {
            c.fill_round(t.line, Area::new(x - (LEFT - FIRST - INNER) / 2.0, 58.0, 1.0, 301.0), 0.0);
        }
        ink.text(c, "Color of this tile", heading(LEFT), label);
        let selected = self.selected_color();
        for i in 0..=COLORS.len() + 1 {
            let a = Self::swatch(i);
            let control = if i > COLORS.len() { Control::CustomColor } else { Control::Color(i) };
            match control {
                Control::CustomColor => {
                    c.paint(a, 15.0, hue);
                    if let Some(color) = self.color.filter(|_| selected == control) {
                        let inner = Area::new(a.x + 7.0, a.y + 7.0, 16.0, 16.0);
                        c.fill_round(from_rgb(color), inner, 8.0);
                    }
                }
                Control::Color(0) => no_color(c, t, a),
                _ => c.fill_round(from_rgb(COLORS[i - 1]), a, 15.0),
            }
            c.border(t.line, a, 15.0, 1.0, None);
            let ring = |by: f64| Area::new(a.x - by, a.y - by, 30.0 + 2.0 * by, 30.0 + 2.0 * by);
            if selected == control {
                c.border(t.accent, ring(5.0), 20.0, 2.0, None);
            } else if self.hot == Some(control) {
                c.border(t.track, ring(4.0), 19.0, 1.5, None);
            }
        }

        self.draw_picker(c, ink, t, label);

        ink.text(c, "Style of all tiles", heading(RIGHT), label);
        for style in Style::ALL {
            self.draw_style(c, ink, t, style, label);
        }
        for (control, name) in SLIDERS {
            self.draw_slider(c, ink, t, control, name, label);
        }
        let reset = self.area(Control::Reset);
        c.fill_round(t.control, reset, 6.0);
        if self.hot == Some(Control::Reset) {
            c.fill_round(t.line, reset, 6.0);
        }
        c.border(t.line, reset, 6.0, 1.0, None);
        ink.text(c, "Reset", reset, Text { align: Align::Center, ..label });

        if let Some(f) = self.focus {
            let a = self.area(f);
            let (by, radius) = match f {
                Control::Color(_) | Control::CustomColor => (8.0, 23.0),
                Control::Style(_) => (3.0, 12.0),
                _ => (3.0, 8.0),
            };
            c.border(t.text, Area::new(a.x - by, a.y - by, a.w + 2.0 * by, a.h + 2.0 * by), radius, 1.5, None);
        }
    }

    fn draw_options(&self, c: &mut Canvas, ink: &mut dyn DrawText, t: &Theme, label: Text) {
        let small = Text { size: 12.0, color: t.muted, ..label };
        if self.has_source() {
            let weather = self.kind == Kind::Weather;
            let a = self.area(Control::Source);
            ink.text(c, if weather { "Town" } else { "Calendar links (iCal)" }, Area::new(a.x, 80.0, a.w, 22.0), label);
            c.fill_round(t.control, a, 6.0);
            let typing = self.typing == Some(Control::Source);
            let (line, width) = if typing { (t.accent, 2.0) } else { (t.track, 1.0) };
            c.border(line, a, 6.0, width, None);
            if !typing {
                let links = self.options.calendars.len();
                let (text, color) = match &self.options.place {
                    Some(p) if weather => (p.name.clone(), t.text),
                    _ if weather => ("Such as Boulder, Colorado".into(), t.muted),
                    // The links work like passwords, so they stay hidden.
                    _ if links > 0 => (format!("{links} calendar{} added", if links == 1 { "" } else { "s" }), t.text),
                    _ => ("Paste an https:// link".into(), t.muted),
                };
                ink.text(c, &text, self.text_box(Control::Source), Text { color, ..label });
            }
            let region = self.options.place.as_ref().filter(|_| weather).map_or("", |p| p.region.as_str());
            let status = if self.status.is_empty() { region } else { &self.status };
            ink.text(c, status, Area::new(a.x, 141.0, a.w, 18.0), small);
            let hint = if weather { "Weather data by Open-Meteo.com" } else { "Several links go one after another, with spaces" };
            ink.text(c, hint, Area::new(a.x, 161.0, a.w, 18.0), small);
        }
        for s in Switch::all(self.kind) {
            let control = Control::Switch(s);
            let a = self.area(control);
            if self.hot == Some(control) {
                c.fill_round(t.line, Area::new(a.x - 6.0, a.y, a.w + 12.0, a.h), 6.0);
            }
            ink.text(c, s.name(), Area::new(a.x, a.y, a.w - 50.0, a.h), label);
            let on = s.is_on(&self.options);
            let b = Area::new(a.right() - 38.0, a.y + 5.5, 38.0, 19.0);
            if on {
                c.fill_round(t.accent, b, 9.5);
            } else {
                c.border(t.track, b, 9.5, 1.5, None);
            }
            let (x, color) = if on { (b.right() - 15.5, t.back) } else { (b.x + 4.0, t.track) };
            c.fill_round(color, Area::new(x, b.y + 4.0, 11.0, 11.0), 5.5);
        }
    }

    /// The square, the hue bar and the hex code. They always show the color of the Tile.
    fn draw_picker(&self, c: &mut Canvas, ink: &mut dyn DrawText, t: &Theme, label: Text) {
        let (shade, bar, hex) = (self.area(Control::Shade), self.area(Control::Hue), self.area(Control::Hex));
        let Hsv { h, s, v } = self.hsv;
        let pure = |h: f64| Hsv { h, s: 1.0, v: 1.0 }.to_rgb();
        let full = pure(h).map(|c| c as f64);
        c.paint(shade, 8.0, |x, y| from_rgb(full.map(|c| ((255.0 + (c - 255.0) * x) * (1.0 - y)).round() as u8)));
        c.border(t.line, shade, 8.0, 1.0, None);
        c.paint(bar, 7.0, |x, _| from_rgb(pure(x)));
        c.border(t.line, bar, 7.0, 1.0, None);

        if let Some(color) = self.color {
            marker(c, bar.x + bar.w * h, bar.y + bar.h / 2.0, pure(h));
            marker(c, shade.x + shade.w * s, shade.y + shade.h * (1.0 - v), color);
        }

        ink.text(c, "Hex", Area::new(LEFT, hex.y, 36.0, hex.h), label);
        c.fill_round(t.control, hex, 6.0);
        let typing = self.typing == Some(Control::Hex);
        let (line, width) = if typing { (t.accent, 2.0) } else { (t.track, 1.0) };
        c.border(line, hex, 6.0, width, None);
        let dot = Area::new(LEFT + INNER - 31.0, hex.y, 31.0, 31.0);
        match self.color {
            Some(color) => c.fill_round(from_rgb(color), dot, 15.5),
            None => no_color(c, t, dot),
        }
        c.border(t.line, dot, 15.5, 1.0, None);
        if !typing {
            let color = if self.color.is_some() { t.text } else { t.muted };
            let text = self.color.map_or("No color".into(), to_hex);
            ink.text(c, &text, self.text_box(Control::Hex), Text { color, ..label });
        }
    }

    fn draw_style(&self, c: &mut Canvas, ink: &mut dyn DrawText, t: &Theme, style: Style, label: Text) {
        let a = self.area(Control::Style(style));
        let on = self.look.style == style;
        if on {
            c.fill_round(with_alpha(t.accent, if self.dark { 41 } else { 26 }), a, 9.0);
            c.border(t.accent, a, 9.0, 2.0, None);
        } else {
            let hot = self.hot == Some(Control::Style(style));
            c.border(if hot { t.track } else { t.line }, a, 9.0, 1.0, None);
        }
        self.draw_sample(c, Area::new(a.x + 7.0, a.y + 7.0, a.w - 14.0, 46.0), style);
        ink.text(c, style.name(), Area::new(a.x, a.y + 56.0, a.w, 22.0), Text { weight: if on { Weight::Semibold } else { Weight::Normal }, align: Align::Center, ..label });
    }

    /// A small Tile in this style, drawn by the same code as the real ones.
    fn draw_sample(&self, c: &mut Canvas, area: Area, style: Style) {
        let wall = Rect::new(0, 0, (area.w * c.scale).ceil() as i32, (area.h * c.scale).ceil() as i32);
        let dark = self.dark;
        // A bright stripe across a dark wallpaper, or soft light on a pale one.
        let color = |x: f64, y: f64| -> [f32; 3] {
            let at = x * 0.8 + (1.0 - y) * 0.2;
            let stripe = (1.0 - (at - 0.5).abs() / 0.16).clamp(0.0, 1.0) as f32;
            let (from, to) = if dark { ([0.04; 3], [0.85, 0.64, 0.25]) } else { ([0.74; 3], [0.88, 0.89, 0.91]) };
            std::array::from_fn(|i| from[i] + (to[i] - from[i]) * stripe)
        };
        let sample = |w: i32, h: i32| -> Vec<[f32; 3]> {
            (0..w * h).map(|i| color((i % w) as f64 / w as f64, (i / w) as f64 / h as f64)).collect()
        };
        let shrink = 2;
        let (w, h) = (wall.w / shrink + 1, wall.h / shrink + 1);
        let mut picture = Picture { w: w as usize, h: h as usize, px: sample(w, h) };
        picture.blur((6.0 * self.look.blur_strength * c.scale) as f32);
        let sharp = sample(wall.w, wall.h).into_iter().map(|p| p.map(|v| (v * 255.0) as u8)).collect();
        let backdrops = [Backdrop { monitor: wall, picture, shrink, sharp: Some(sharp) }];
        c.paint(area, 6.0, |x, y| from_rgb(color(x, y).map(|v| (v * 255.0) as u8)));

        let px = |v: f64| (v * c.scale).round() as i32;
        let r = Rect::new(px(10.0), px(8.0), wall.w - 2 * px(10.0), wall.h - 2 * px(8.0));
        let look = Look { style, ..self.look.clone() };
        // Smaller than life, but not so small that the line disappears.
        let small = if style == Style::Outline { 0.5 } else { 0.36 };
        let p = glass::draw(r, &backdrops, &look, self.color, c.scale * small);
        let (left, top) = (px(area.x) + r.x, px(area.y) + r.y);
        for (y, &(first, last)) in p.rows.iter().enumerate() {
            let from = (y as i32 * r.w + first) as usize * 4;
            let to = ((top + y as i32) * c.w + left + first) as usize * 4;
            let len = (last - first) as usize * 4;
            c.px[to..to + len].copy_from_slice(&p.px[from..from + len]);
        }
    }

    fn draw_slider(&self, c: &mut Canvas, ink: &mut dyn DrawText, t: &Theme, control: Control, name: &str, label: Text) {
        let a = self.area(control);
        let on = self.enabled(control);
        let dim = |argb: u32| if on { argb } else { with_alpha(argb, 90) };
        let v = self.value(control);
        let row = Area::new(a.x, a.y - 24.0, INNER, 22.0);
        ink.text(c, name, row, Text { color: dim(t.text), ..label });
        let percent = format!("{:.0}%", v * 100.0);
        ink.text(c, &percent, row, Text { color: dim(t.muted), align: Align::Right, ..label });
        let (y, x) = (a.y + 10.0, a.x + INNER * v);
        c.fill_round(dim(t.track), Area::new(a.x, y - 2.0, INNER, 4.0), 2.0);
        if !on {
            return;
        }
        c.fill_round(t.accent, Area::new(a.x, y - 2.0, INNER * v, 4.0), 2.0);
        let dot = |r: f64| Area::new(x - r, y - r, 2.0 * r, 2.0 * r);
        c.fill_round(t.track, dot(10.0), 10.0);
        c.fill_round(t.control, dot(9.0), 9.0);
        let r = if self.hot == Some(control) { 6.0 } else { 5.0 };
        c.fill_round(t.accent, dot(r), r);
    }
}

/// A white circle with a line through it.
fn no_color(c: &mut Canvas, t: &Theme, a: Area) {
    c.fill_round(t.control, a, a.w / 2.0);
    c.line(0xFFDD3333, 2.0, (a.x + 5.5, a.bottom() - 5.5), (a.right() - 5.5, a.y + 5.5));
}

/// Shows where the color is, in a white ring that stands out on any color.
fn marker(c: &mut Canvas, x: f64, y: f64, color: [u8; 3]) {
    for (r, argb) in [(11.0, 0x59000000), (10.0, 0xFFFFFFFF), (7.0, from_rgb(color))] {
        c.fill_round(argb, Area::new(x - r, y - r, 2.0 * r, 2.0 * r), r);
    }
}

/// The color wheel of the custom swatch.
fn hue(x: f64, y: f64) -> u32 {
    let h = ((x - 0.5).atan2(0.5 - y) / std::f64::consts::TAU).rem_euclid(1.0) * 6.0;
    from_rgb([0.0, 4.0, 2.0].map(|shift| {
        let d = ((h + shift).rem_euclid(6.0) - 3.0).abs() - 1.0;
        (d.clamp(0.0, 1.0) * 215.0) as u8 + 30
    }))
}

/// The scale to draw the panel at. It is smaller than that of the display where the whole panel would
/// not fit.
pub fn fit(work: Rect, scale: f64) -> f64 {
    scale.min(work.h as f64 / HEIGHT).min(work.w as f64 / WIDTH)
}

/// Where to open the panel: right of the Tile, or else left of it, below it or above it. If it
/// fits nowhere, it covers the Tile from the side with the most room. All in screen pixels, inside
/// the work area of the display.
pub fn place(tile: Rect, work: Rect, scale: f64) -> Rect {
    let px = |v: f64| (v * scale).round() as i32;
    let (w, h, gap) = (px(WIDTH), px(HEIGHT), px(12.0));
    let inside_x = |x: i32| x.min(work.right() - w - gap).max(work.x);
    let inside_y = |y: i32| y.min(work.bottom() - h - gap).max(work.y);
    let (left, right) = (tile.x - gap - w, tile.right() + gap);
    let (above, below) = (tile.y - gap - h, tile.bottom() + gap);
    let (x, y) = if right + w <= work.right() {
        (right, inside_y(tile.y))
    } else if left >= work.x {
        (left, inside_y(tile.y))
    } else if below + h <= work.bottom() {
        (inside_x(tile.x), below)
    } else if above >= work.y {
        (inside_x(tile.x), above)
    } else if work.right() - tile.right() >= tile.x - work.x {
        (inside_x(right), inside_y(tile.y))
    } else {
        (inside_x(left), inside_y(tile.y))
    };
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::NoText;

    fn panel(style: Style) -> Panel {
        let look = Look { style, ..Default::default() };
        Panel::new(Kind::Clock, Options::default(), None, look, false)
    }

    #[test]
    fn every_control_can_be_clicked_and_drawn() {
        for (style, kind) in Style::ALL.into_iter().cycle().zip(Kind::ALL) {
            let mut p = Panel { kind, ..panel(style) };
            p.pick_color(2);
            for c in p.controls() {
                let a = p.area(c);
                assert_eq!(p.hit(a.x + a.w / 2.0, a.y + a.h / 2.0), Some(c));
                assert!(a.x >= 0.0 && a.right() <= WIDTH && a.bottom() <= HEIGHT);
            }
            for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
                let (w, h) = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
                let mut px = vec![0; (w * h * 4) as usize];
                p.dark = scale > 1.3;
                p.step_focus(1);
                p.draw(&mut Canvas { px: &mut px, w, h, scale }, &mut NoText);
                assert!(px.chunks(4).all(|p| p[3] >= 254));
            }
        }
    }

    #[test]
    fn switches_flip_what_they_name() {
        for kind in Kind::ALL {
            for s in Switch::all(kind) {
                let mut o = Options::default();
                let before = s.is_on(&o);
                s.flip(&mut o);
                assert!(s.is_on(&o) != before && o != Options::default());
                s.flip(&mut o);
                assert_eq!(o, Options::default());
            }
        }
    }

    #[test]
    fn picks_colors() {
        let mut p = panel(Style::Matte);
        assert_eq!(p.selected_color(), Control::Color(0));
        p.pick_color(6);
        assert_eq!((p.color, p.selected_color()), (Some([0x2f, 0x7b, 0xf0]), Control::Color(6)));
        p.set_color(Some([1, 2, 3]));
        assert_eq!(p.selected_color(), Control::CustomColor);
        p.pick_color(0);
        assert_eq!(p.color, None);
        // The rainbow brings back the last color of one's own.
        p.pick_custom();
        assert_eq!(p.color, Some([1, 2, 3]));
    }

    #[test]
    fn the_picker_follows_the_presets_and_the_pointer() {
        let mut p = panel(Style::Glass);
        let (shade, bar) = (p.area(Control::Shade), p.area(Control::Hue));
        // With no color, the first touch gives one.
        assert!(p.drag(Control::Hue, bar.x + bar.w / 3.0, bar.y));
        assert_eq!(p.selected_color(), Control::CustomColor);
        assert!(p.drag(Control::Shade, shade.right() + 50.0, shade.y - 50.0));
        assert_eq!(p.color, Some([0, 255, 0]));
        assert!(!p.drag(Control::Shade, shade.right(), shade.y));
        // The hue stays while the color is black or gray.
        p.drag(Control::Shade, shade.x, shade.bottom());
        assert_eq!(p.color, Some([0, 0, 0]));
        assert!(p.drag(Control::Hue, bar.right(), bar.y));
        p.drag(Control::Shade, shade.right(), shade.y);
        assert_eq!(p.color, Some([255, 0, 0]));

        for (i, color) in COLORS.into_iter().enumerate() {
            p.pick_color(i + 1);
            assert_eq!((p.hsv.to_rgb(), p.selected_color()), (color, Control::Color(i + 1)));
        }
        let before = p.hsv;
        assert!(p.nudge(Control::Shade, 0.0, -1.0) && p.hsv.v < before.v && p.hsv.s == before.s);
        assert!(p.nudge(Control::Hue, 1.0, 0.0) && p.hsv.h > before.h);
    }

    #[test]
    fn sliders_only_work_where_they_do_something() {
        let sliders = |p: &Panel| p.controls().into_iter().filter(|c| c.is_slider()).count();
        assert_eq!(Style::ALL.map(|s| sliders(&panel(s))), [3, 2, 0]);
        let mut p = panel(Style::Matte);
        assert!(p.drag(Control::Blur, RIGHT + INNER * 0.704, 0.0));
        assert_eq!(p.look, Look { style: Style::Matte, blur_strength: 0.70, ..Default::default() });
        assert!(!p.set_value(Control::Blur, 0.7));
        p.pick_color(1);
        p.reset();
        assert_eq!((p.look, p.color), (Look { style: Style::Matte, ..Default::default() }, None));
    }

    #[test]
    fn opens_beside_the_tile_on_its_display() {
        let work = Rect::new(0, 0, 1920, 1040);
        let at = |x, y, w, h| {
            let r = place(Rect::new(x, y, w, h), work, 1.0);
            assert_eq!((r.w, r.h), (924, 377));
            (r.x, r.y)
        };
        assert_eq!(at(100, 60, 400, 300), (512, 60));
        assert_eq!(at(1500, 900, 400, 100), (564, 651));
        // Too wide for either side, so below or above it.
        assert_eq!(at(500, 60, 900, 300), (500, 372));
        assert_eq!(at(600, 700, 800, 300), (600, 311));
        // Too big for that too.
        assert_eq!(at(100, 60, 1700, 900), (984, 60));
        assert_eq!(at(400, 60, 1500, 900), (0, 60));
        assert_eq!(fit(work, 1.5), 1.5);
        // 1366 x 768 at 175%, less the taskbar.
        let short = Rect::new(0, 0, 1366, 720);
        let r = place(Rect::new(60, 60, 400, 300), short, fit(short, 1.75));
        assert!(r.y >= 0 && r.bottom() <= 720 && r.right() <= 1366, "{r:?}");
    }
}
