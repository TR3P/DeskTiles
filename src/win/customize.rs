//! The window of the Customize panel. Every change shows on the real Tiles at once.
use super::app::{post, with, App, CUSTOMIZE, WM_CLOSE_PANEL, WM_END_TYPING};
use super::{app, paint};
use desktiles_core::color::{from_hex, to_hex};
use desktiles_core::panel::{self, Control, Panel, Theme};
use desktiles_core::layout::{Kind, Place};
use desktiles_core::raster::Canvas;
use desktiles_core::text::Weight;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{EM_LIMITTEXT, EM_SETMARGINS, EM_SETSEL, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Customize {
    pub hwnd: HWND,
    id: String,
    panel: Panel,
    size: (i32, i32),
    scale: f64,
    /// The control that is being dragged.
    dragging: Option<Control>,
    typing: Option<Typing>,
}

/// The text box over the hex code or the source, while it is used.
struct Typing {
    control: Control,
    edit: HWND,
    font: HFONT,
    /// What Esc goes back to.
    before: Option<[u8; 3]>,
}

pub fn dark_mode() -> bool {
    let (mut light, mut size) = (1u32, 4u32);
    unsafe {
        _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut _ as _),
            Some(&mut size),
        )
    };
    light == 0
}

impl Customize {
    fn redraw(&self) {
        let (w, h) = self.size;
        let mut px = vec![0; (w * h * 4) as usize];
        self.panel.draw(&mut Canvas { px: &mut px, w, h, scale: self.scale }, &mut paint::Ink);
        _ = paint::show(self.hwnd, w, h, &px);
    }

    fn point(&self, lp: LPARAM) -> (f64, f64) {
        let (x, y) = (lp.0 as i16, (lp.0 >> 16) as i16);
        (x as f64 / self.scale, y as f64 / self.scale)
    }
}

const SEARCHING: &str = "Searching…";
const NOT_FOUND: &str = "No such town was found";

impl App {
    pub fn open_customize(&mut self, id: &str) {
        self.close_popups();
        let Some((rect, work, scale)) = self.view_place(id) else { return };
        let Some(tile) = self.layout.tile(id) else { return };
        let panel = Panel::new(tile.kind, tile.options.clone(), tile.appearance.rgb(), self.layout.look.clone(), dark_mode());
        let (dark, scale) = (panel.dark, panel::fit(work, scale));
        let r = panel::place(rect, work, scale);
        let title = super::wide(&format!("Customize {}", tile.kind.name()));
        let hwnd = unsafe {
            let created = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW, CUSTOMIZE, PCWSTR(title.as_ptr()), WS_POPUP | WS_CLIPCHILDREN,
                r.x, r.y, r.w, r.h, None, None, Some(app::instance()), None,
            );
            let Ok(hwnd) = created else { return };
            _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
            hwnd
        };
        let c = Customize { hwnd, id: id.into(), panel, size: (r.w, r.h), scale, dragging: None, typing: None };
        self.customize = Some(c);
        self.show_status();
        self.redraw_customize();
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, dark as isize);
            _ = ShowWindow(hwnd, SW_SHOW);
            _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn close_customize(&mut self) {
        self.end_typing(true);
        if let Some(c) = self.customize.take() {
            app::destroy(c.hwnd);
            self.small = Vec::new();
            self.save();
        }
    }

    /// Shows the panel's color and options on its tile, and its look on all of them.
    fn apply_look(&mut self) {
        let Some(c) = &self.customize else { return };
        let (id, options) = (c.id.clone(), c.panel.options.clone());
        let (color, look) = (c.panel.color(), c.panel.look.clone());
        if let Some(s) = self.layout.tile_mut(&id) {
            s.appearance.set_rgb(color);
            s.options = options;
        }
        let before = std::mem::replace(&mut self.layout.look, look);
        if before.blur_strength != self.layout.look.blur_strength {
            self.blur_wallpaper();
        }
        self.redraw_tiles(if before == self.layout.look { Some(&id) } else { None });
    }

    fn use_control(&mut self, control: Control) {
        let Some(c) = &mut self.customize else { return };
        match control {
            Control::Close => return self.close_customize(),
            Control::Hex | Control::Source => return self.start_typing(control),
            Control::Switch(s) => {
                s.flip(&mut c.panel.options);
                self.apply_look();
                self.update_contents();
            }
            Control::CustomColor => {
                c.panel.pick_custom();
                self.apply_look();
            }
            Control::Style(s) => {
                c.panel.look.style = s;
                self.apply_look();
            }
            Control::Color(i) => {
                c.panel.pick_color(i);
                self.apply_look();
            }
            Control::Reset => {
                c.panel.reset();
                self.apply_look();
            }
            Control::Shade | Control::Hue | Control::Blur | Control::Tint | Control::Border => return,
        }
        self.save();
        self.redraw_customize();
    }

    fn redraw_customize(&self) {
        if let Some(c) = &self.customize {
            c.redraw();
        }
    }

    /// Changes the panel, and shows it if `change` says that something changed.
    fn adjust(&mut self, change: impl FnOnce(&mut Panel) -> bool) {
        let Some(c) = &mut self.customize else { return };
        if change(&mut c.panel) {
            c.redraw();
            self.apply_look();
        }
    }

    /// Puts a text box over a control.
    fn start_typing(&mut self, control: Control) {
        self.end_typing(true);
        let Some(c) = &mut self.customize else { return };
        let before = c.panel.color();
        let hex = control == Control::Hex;
        let text = super::wide(&if hex { before.map_or(String::new(), to_hex) } else { c.panel.source() });
        let (a, px) = (c.panel.text_box(control), |v: f64| (v * c.scale).round() as i32);
        unsafe {
            let case = if hex { ES_UPPERCASE } else { 0 };
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((ES_AUTOHSCROLL | case) as u32);
            let Ok(edit) = CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR(text.as_ptr()), style,
                px(a.x), px(a.y), px(a.w), px(a.h), Some(c.hwnd), None, Some(app::instance()), None,
            ) else { return };
            let font = paint::font(Weight::Normal, 14.0, c.scale);
            SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            // The font brings margins of its own, which would shift the text.
            SendMessageW(edit, EM_SETMARGINS, Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)), Some(LPARAM(0)));
            SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(if hex { 16 } else { 8000 })), None);
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            c.typing = Some(Typing { control, edit, font, before });
            c.panel.typing = Some(control);
            c.panel.focus = None;
            c.redraw();
            _ = SetFocus(Some(edit));
        }
    }

    /// Closes the text box. Keeps what was typed, or goes back to what was there before.
    fn end_typing(&mut self, keep: bool) {
        let Some(c) = &mut self.customize else { return };
        let Some(t) = c.typing.take() else { return };
        let text = text_of(t.edit);
        app::destroy(t.edit);
        unsafe { _ = DeleteObject(t.font.into()) };
        c.panel.typing = None;
        if t.control == Control::Source {
            if keep && text.trim() != c.panel.source() {
                self.set_source(text.trim());
            }
        } else {
            let color = if keep { from_hex(&text).or(c.panel.color()) } else { t.before };
            if c.panel.color() != color {
                c.panel.set_color(color);
                self.apply_look();
            }
        }
        self.save();
        self.redraw_customize();
    }

    /// Uses the town or the calendar links that were typed.
    fn set_source(&mut self, text: &str) {
        let Some(c) = &mut self.customize else { return };
        if c.panel.kind == Kind::Weather {
            if text.is_empty() {
                c.panel.options.place = None;
                c.panel.status.clear();
                self.apply_look();
            } else {
                c.panel.status = SEARCHING.into();
                self.feeds.search(&c.id, text);
            }
            return;
        }
        let mut links: Vec<String> = Vec::new();
        for link in text.split_whitespace() {
            // Calendar apps use this name for the same address.
            let link = link.strip_prefix("webcal://").map_or(link.to_string(), |rest| format!("https://{rest}"));
            if !link.starts_with("https://") {
                c.panel.status = "Links must start with https://".into();
                return;
            }
            if !links.contains(&link) {
                links.push(link);
            }
        }
        c.panel.options.calendars = links;
        self.apply_look();
        self.update_contents();
        self.show_status();
    }

    /// Uses the town that was found for a tile, even if the panel was closed in the meantime.
    pub fn place_found(&mut self, id: &str, result: Result<Option<Place>, String>) {
        let status = match result {
            Ok(Some(place)) => {
                if let Some(t) = self.layout.tile_mut(id) {
                    t.options.place = Some(place.clone());
                }
                if let Some(c) = self.customize.as_mut().filter(|c| c.id == id) {
                    c.panel.options.place = Some(place);
                }
                self.save();
                self.redraw_tiles(Some(id));
                String::new()
            }
            Ok(None) => NOT_FOUND.into(),
            Err(e) => e,
        };
        if let Some(c) = self.customize.as_mut().filter(|c| c.id == id) {
            c.panel.status = status;
            c.redraw();
        }
    }

    /// Says on the panel how the calendars or the weather are doing.
    pub fn show_status(&mut self) {
        let Some(c) = self.customize.as_mut() else { return };
        let status = match c.panel.kind {
            Kind::Calendar => self.feeds.calendar_status(&c.panel.options),
            // A search says how it went by itself.
            Kind::Weather if c.panel.options.place.is_some() && c.panel.status != SEARCHING && c.panel.status != NOT_FOUND => {
                self.feeds.weather_failure(&c.panel.options).unwrap_or_default().into()
            }
            _ => return,
        };
        if c.panel.status != status {
            c.panel.status = status;
            c.redraw();
        }
    }

    /// Shows a color as soon as all of its code is there.
    fn typed(&mut self) {
        let Some(t) = self.customize.as_ref().and_then(|c| c.typing.as_ref()).filter(|t| t.control == Control::Hex) else {
            return;
        };
        let text = text_of(t.edit);
        // Three digits are a code too, but probably the start of a longer one.
        let color = from_hex(&text).filter(|_| text.trim().trim_start_matches('#').len() == 6);
        self.adjust(|p| {
            let changed = color.is_some() && p.color() != color;
            if changed {
                p.set_color(color);
            }
            changed
        });
    }

    pub fn typing_lost_focus(&mut self, edit: isize) {
        if self.customize.as_ref().and_then(|c| c.typing.as_ref()).is_some_and(|t| t.edit.0 as isize == edit) {
            self.end_typing(true);
        }
    }

    /// Moves the keyboard to another control. A text box is ready to type in once it gets there.
    fn step_focus(&mut self, by: isize) {
        let Some(c) = &mut self.customize else { return };
        c.panel.step_focus(by);
        if let Some(control @ (Control::Hex | Control::Source)) = c.panel.focus {
            return self.start_typing(control);
        }
        c.redraw();
    }

    fn panel_mouse_move(&mut self, lp: LPARAM) {
        let Some(c) = &mut self.customize else { return };
        let (x, y) = c.point(lp);
        if let Some(control) = c.dragging {
            return self.adjust(|p| p.drag(control, x, y));
        }
        let hot = c.panel.hit(x, y);
        if c.panel.hot != hot {
            c.panel.hot = hot;
            c.redraw();
        }
    }

    fn panel_mouse_down(&mut self, lp: LPARAM) {
        self.end_typing(true);
        let Some(c) = &mut self.customize else { return };
        // A click on the panel doesn't take the keyboard out of the text box by itself.
        unsafe { _ = SetFocus(Some(c.hwnd)) };
        let (x, y) = c.point(lp);
        let hit = c.panel.hit(x, y);
        c.panel.focus = None;
        if let Some(control) = hit.filter(|c| c.is_dragged()) {
            c.dragging = Some(control);
            self.adjust(|p| p.drag(control, x, y));
        }
    }

    fn panel_mouse_up(&mut self, lp: LPARAM) {
        let Some(c) = &mut self.customize else { return };
        let (x, y) = c.point(lp);
        if let Some(control) = c.dragging.take() {
            // The last move may have been skipped while the Tiles were drawn.
            self.adjust(|p| p.drag(control, x, y));
            return self.save();
        }
        if let Some(control) = c.panel.hit(x, y) {
            self.use_control(control);
        }
    }

    fn panel_key(&mut self, key: VIRTUAL_KEY) {
        let Some(c) = &self.customize else { return };
        let focus = c.panel.focus;
        match key {
            VK_ESCAPE => self.close_customize(),
            VK_TAB => self.step_focus(tab_step()),
            VK_LEFT | VK_DOWN | VK_RIGHT | VK_UP => {
                if let Some(control) = focus.filter(|f| f.is_dragged()) {
                    let (right, up) = match key {
                        VK_LEFT => (-1.0, 0.0),
                        VK_RIGHT => (1.0, 0.0),
                        VK_DOWN => (0.0, -1.0),
                        _ => (0.0, 1.0),
                    };
                    self.adjust(|p| p.nudge(control, right, up));
                } else {
                    self.step_focus(if matches!(key, VK_LEFT | VK_UP) { -1 } else { 1 });
                }
            }
            VK_SPACE | VK_RETURN => {
                if let Some(f) = focus {
                    self.use_control(f);
                }
            }
            _ => {}
        }
    }
}

fn text_of(edit: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(edit) as usize + 1];
        GetWindowTextW(edit, &mut buf);
        super::from_wide(&buf)
    }
}

/// Which way Tab goes.
fn tab_step() -> isize {
    if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 { -1 } else { 1 }
}

/// Handles the keys that leave a text box.
pub fn typing_key(msg: &MSG) -> bool {
    let key = VIRTUAL_KEY(msg.wParam.0 as u16);
    if !matches!(key, VK_RETURN | VK_ESCAPE | VK_TAB) {
        return false;
    }
    with(|a| {
        let Some(c) = a.customize.as_mut().filter(|c| c.typing.as_ref().is_some_and(|t| t.edit == msg.hwnd)) else {
            return false;
        };
        // The panel gets the keyboard back, with the focus where it was.
        c.panel.focus = c.typing.as_ref().map(|t| t.control);
        unsafe { _ = SetFocus(Some(c.hwnd)) };
        a.end_typing(key != VK_ESCAPE);
        if key == VK_TAB {
            a.step_focus(tab_step());
        }
        true
    })
    .unwrap_or(false)
}

pub unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint::paint_window(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            app::track_leave(hwnd);
            with(|a| a.panel_mouse_move(lp));
        }
        WM_MOUSELEAVE => _ = with(|a| {
            if let Some(c) = a.customize.as_mut().filter(|c| c.panel.hot.is_some() && c.dragging.is_none()) {
                c.panel.hot = None;
                c.redraw();
            }
        }),
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            with(|a| a.panel_mouse_down(lp));
        }
        WM_LBUTTONUP => {
            _ = ReleaseCapture();
            with(|a| a.panel_mouse_up(lp));
        }
        WM_KEYDOWN => _ = with(|a| a.panel_key(VIRTUAL_KEY(wp.0 as u16))),
        WM_COMMAND if lp.0 != 0 => match (wp.0 >> 16) as u32 {
            EN_CHANGE => _ = with(|a| a.typed()),
            EN_KILLFOCUS => post(WM_END_TYPING, HWND(lp.0 as _)),
            _ => {}
        },
        WM_CTLCOLOREDIT => {
            // Asked while the text box paints, which can be while the app is in use.
            let t = Theme::of(GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0);
            let dc = HDC(wp.0 as _);
            SetTextColor(dc, app::colorref(t.text));
            SetBkColor(dc, app::colorref(t.control));
            SetDCBrushColor(dc, app::colorref(t.control));
            return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
        }
        // Posted, because this one can arrive while the app is in use.
        WM_ACTIVATE if wp.0 & 0xffff == 0 => post(WM_CLOSE_PANEL, hwnd),
        WM_CLOSE => post(WM_CLOSE_PANEL, hwnd),
        WM_NCDESTROY => {
            paint::forget(hwnd);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

impl App {
    /// Closes the panel after a click elsewhere.
    pub fn panel_lost_focus(&mut self, hwnd: isize) {
        if self.customize.as_ref().is_some_and(|c| c.hwnd.0 as isize == hwnd) {
            self.close_customize();
        }
    }
}
