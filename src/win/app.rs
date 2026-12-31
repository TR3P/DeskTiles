//! The running app: its windows, input handling, menus and saved layout.
//!
//! Each tile has two windows. The panel sits behind the desktop icons, where it can be seen
//! but not clicked. The grip sits in front of them, almost fully transparent, and takes the clicks.
use super::customize::{self, Customize};
use super::menu::{self, Menu};
use super::desktop::{monitors, Desktop, Monitor, MODES};
use super::tray::Tray;
use super::wallpaper::{self, Wallpaper};
use super::feeds::{Answer, Feeds};
use super::sampler::Sampler;
use super::recycle::{self as bin, Bin};
use super::{clock, drop as dropping, log, paint, startup, wide};
use desktiles_core::calendar::Occurrence;
use desktiles_core::date::{Date, DAY};
use desktiles_core::geometry::{self, Guide, Placement, Zone};
use desktiles_core::glass::{self, Backdrop};
use desktiles_core::layout::{first_tiles, Area, Kind, Layout, Options, PanelMode, Store, Style, Tile};
use desktiles_core::raster::{self, Canvas};
use desktiles_core::rect::Rect;
use desktiles_core::recycle::{self, State};
use desktiles_core::stats::{History, Sample};
use desktiles_core::tiles::{self, News, Page, Palette, Part, Pen};
use std::cell::RefCell;
use std::thread::JoinHandle;
use windows::core::{w, Result, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{ShellExecuteW, NIN_SELECT};
use windows::Win32::UI::WindowsAndMessaging::*;

const CONTROLLER: PCWSTR = w!("DeskTilesController");
const PANEL: PCWSTR = w!("DeskTilesPanel");
const GRIP: PCWSTR = w!("DeskTilesGrip");
const PREVIEW: PCWSTR = w!("DeskTilesPreview");
pub const CUSTOMIZE: PCWSTR = w!("DeskTilesCustomize");
pub const MENU: PCWSTR = w!("DeskTilesMenu");

const WM_TRAY: u32 = WM_APP + 1;
pub const WM_TRAY_ADDED: u32 = WM_APP + 2;
/// The weather, a calendar or a town arrived.
pub const WM_NEWS: u32 = WM_APP + 3;
/// The load of this PC was read.
pub const WM_SAMPLE: u32 = WM_APP + 4;
pub const WM_CLOSE_PANEL: u32 = WM_APP + 5;
const WM_STARTUP_READ: u32 = WM_APP + 6;
/// A second copy was opened.
const WM_SHOW_MENU: u32 = WM_APP + 7;
pub const WM_CLOSE_MENU: u32 = WM_APP + 8;
pub const WM_END_TYPING: u32 = WM_APP + 9;
/// The Recycle Bin was read.
pub const WM_BIN: u32 = WM_APP + 10;
/// Something in the Recycle Bin changed.
pub const WM_BIN_CHANGED: u32 = WM_APP + 11;

const HOTKEY_HIDE: i32 = 1;

/// Looks for changes that Windows doesn't announce.
const TIMER_TICK: usize = 1;
const TIMER_REFRESH: usize = 2;
const TIMER_TRAY: usize = 3;
const TIMER_TRIM: usize = 4;
const TICK: u32 = 500;

const CMD_HIDE: usize = 1;
const CMD_CLEAR: usize = 2;
const CMD_STARTUP: usize = 3;
const CMD_FOLDER: usize = 4;
const CMD_EXIT: usize = 5;
/// And one more for each kind of tile.
const CMD_ADD: usize = 10;

struct View {
    /// Identifies the grip's Tile in window messages.
    key: isize,
    id: String,
    glass: HWND,
    /// Takes turns with `glass` during a drag, and is transparent meanwhile.
    spare: Option<HWND>,
    grip: HWND,
    /// The display it is on, and its place there.
    monitor: String,
    bounds: Area,
    rect: Rect,
    scale: f64,
    /// The edge or corner that is lit up.
    lit: (i32, i32),
    /// The menu button, while it shows: whether the pointer is on it.
    button: Option<bool>,
    /// The surface without its contents, which change much more often.
    surface: Option<glass::Panel>,
    /// The part of the tile that the pointer is on.
    hot: Option<Part>,
    /// Where a calendar is turned to.
    page: Page,
    /// Whether it asks to empty the Recycle Bin, and what is dragged over it.
    asking: bool,
    over: Option<String>,
    /// The events of one day, and what they were worked out from.
    events: Vec<Occurrence>,
    events_of: Option<(u64, Date)>,
    /// What the contents depend on, as they were drawn last.
    stamp: (u64, i64),
}

impl View {
    fn bin_state(&self) -> State {
        State { hot: self.hot, asking: self.asking, over: self.over.clone() }
    }

    fn close(self) {
        destroy(self.grip);
        destroy(self.glass);
        self.spare.into_iter().for_each(destroy);
    }
}

struct Drag {
    key: isize,
    zone: Zone,
    from: (i32, i32),
    /// The display and bounds that the drag started with.
    monitor: Monitor,
    start: Area,
    /// The Spaces it can't go over. One that it already covers doesn't hold it back.
    spaces: Vec<Rect>,
    /// Where the Tile goes when the button is released. None if it was not moved.
    to: Option<(Monitor, Placement)>,
}

pub struct App {
    controller: HWND,
    store: Store,
    pub layout: Layout,
    desktop: Option<Desktop>,
    monitors: Vec<Monitor>,
    /// Where DeskSpace shows Spaces, and whether the Tiles have made room for them.
    spaces: Vec<Rect>,
    made_room: bool,
    wallpaper: Option<Wallpaper>,
    backdrops: Vec<Backdrop>,
    /// Only while the Customize panel is open.
    pub small: Vec<wallpaper::Small>,
    pub feeds: Feeds,
    sampler: Option<Sampler>,
    history: History,
    pub bin: Bin,
    views: Vec<View>,
    next_key: isize,
    /// Off after Ctrl + Alt + H.
    tiles_shown: bool,
    /// Whether the glass was seen on the screen, or every way of showing it was tried.
    checked: bool,
    /// Whether the headers of the current desktop windows were seen to receive clicks.
    grips_checked: bool,
    drag: Option<Drag>,
    pub customize: Option<Customize>,
    pub menu: Option<Menu>,
    /// The Tile whose menu was closed last, and when.
    pub menu_closed: Option<(String, std::time::Instant)>,
    /// The Tile whose menu button is being pressed.
    pressed: Option<isize>,
    guides: Vec<HWND>,
    tray: Tray,
    hotkey: bool,
    ticks: u32,
    /// Whether the first tiles still have to be made. That waits for the display.
    first_run: bool,
    started: std::time::Instant,
    startup: Option<bool>,
    startup_worker: Option<JoinHandle<()>>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}

/// Runs `f` on the app. Windows can call back into us while the app is already in use, and those
/// nested calls get `None`. Messages that must not be lost are posted, so they are never nested.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// Posts a message about one of our windows to the controller.
pub fn post(msg: u32, about: HWND) {
    unsafe {
        if let Ok(c) = FindWindowW(CONTROLLER, None) {
            _ = PostMessageW(Some(c), msg, WPARAM(0), LPARAM(about.0 as isize));
        }
    }
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe { _ = GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn point(p: (i32, i32)) -> (f64, f64) {
    (p.0 as f64, p.1 as f64)
}

pub fn destroy(hwnd: HWND) {
    unsafe { _ = DestroyWindow(hwnd) };
}

pub fn colorref(argb: u32) -> COLORREF {
    COLORREF((argb & 0xff) << 16 | (argb & 0xff00) | (argb >> 16 & 0xff))
}

pub fn run(at_startup: bool) -> Result<()> {
    unsafe {
        // Dragging files needs more than plain COM.
        OleInitialize(None)?;
        register_classes();
        dark_menus();
        // A hidden top-level window, because Explorer announces its restarts only to those.
        let controller = CreateWindowExW(
            WS_EX_TOOLWINDOW, CONTROLLER, w!("DeskTiles"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance()), None,
        )?;
        listen_for_second_copy(controller);

        let store = Store::new(log::folder());
        let first_run = !store.file().exists();
        let (layout, warning) = store.load();
        let build = log::windows_build();
        log::add(&format!("DeskTiles {} on Windows build {build}", env!("CARGO_PKG_VERSION")));
        // The check moves windows around for a moment, so it is not repeated on the same build.
        let checked = layout.panel_mode.as_ref().is_some_and(|m| m.windows_build == build);
        let hotkey = RegisterHotKey(Some(controller), HOTKEY_HIDE, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'T' as u32).is_ok();
        let mut app = App {
            controller,
            store,
            layout,
            desktop: None,
            monitors: Vec::new(),
            spaces: Vec::new(),
            made_room: false,
            wallpaper: None,
            backdrops: Vec::new(),
            small: Vec::new(),
            feeds: Feeds::new(controller),
            sampler: None,
            history: History::default(),
            bin: Bin::new(controller),
            views: Vec::new(),
            next_key: 1,
            tiles_shown: true,
            checked,
            grips_checked: false,
            drag: None,
            customize: None,
            menu: None,
            menu_closed: None,
            pressed: None,
            guides: Vec::new(),
            tray: Tray::new(controller, WM_TRAY, TIMER_TRAY),
            hotkey,
            ticks: 0,
            first_run,
            started: std::time::Instant::now(),
            startup: None,
            startup_worker: None,
        };
        // Tiles come first. The icon in the notification area can take a while at sign-in.
        app.refresh();
        app.tray.add();
        if let Some(e) = warning {
            log::add(&format!("Layout: {e}"));
            app.tray.notify("Your saved layout could not be read. A copy was kept, and the last backup is used if there is one.");
        } else if first_run {
            app.tray.notify("Drag the tiles where you like them. Right-click one to choose what it shows, or this icon to add more.");
        }
        if !at_startup {
            app.update_startup(None);
        }
        app.set_tick();
        APP.with(|a| *a.borrow_mut() = Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN && customize::typing_key(&msg) {
                continue;
            }
            _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

/// Lets the menus follow the dark theme of Windows. There is no documented way to ask for this,
/// so nothing depends on it.
unsafe fn dark_menus() {
    let Ok(theme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
    if let Some(set_preferred_app_mode) = GetProcAddress(theme, PCSTR(135 as _)) {
        let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_preferred_app_mode);
        set(1); // Allow dark
    }
}

unsafe fn listen_for_second_copy(controller: HWND) {
    let Ok(event) = CreateEventW(None, false, false, super::SHOW_EVENT) else { return };
    let (event, controller) = (event.0 as isize, controller.0 as isize);
    std::thread::spawn(move || {
        while WaitForSingleObject(HANDLE(event as _), INFINITE) == WAIT_OBJECT_0 {
            _ = PostMessageW(Some(HWND(controller as _)), WM_SHOW_MENU, WPARAM(0), LPARAM(0));
        }
    });
}

fn register_classes() {
    let add = |name: PCWSTR, proc: WNDPROC, cursor, style| unsafe {
        RegisterClassW(&WNDCLASSW {
            style,
            lpfnWndProc: proc,
            hInstance: instance(),
            hCursor: LoadCursorW(None, cursor).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: name,
            ..Default::default()
        });
    };
    add(CONTROLLER, Some(controller_proc), IDC_ARROW, Default::default());
    add(PANEL, Some(panel_proc), IDC_ARROW, Default::default());
    add(GRIP, Some(grip_proc), IDC_ARROW, Default::default());
    add(PREVIEW, Some(preview_proc), IDC_ARROW, Default::default());
    add(CUSTOMIZE, Some(customize::proc), IDC_ARROW, CS_DROPSHADOW);
    add(MENU, Some(menu::proc), IDC_ARROW, CS_DROPSHADOW);
}

impl App {
    pub fn save(&mut self) {
        if let Err(e) = self.store.save(&self.layout) {
            log::add(&format!("Layout save failed: {e}"));
            self.tray.notify(&format!("Your Tiles could not be saved. {e}"));
        }
    }

    fn view(&self, key: isize) -> Option<&View> {
        self.views.iter().find(|v| v.key == key)
    }

    fn monitor(&self, id: &str) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.id == id)
    }

    fn monitor_at(&self, (x, y): (i32, i32)) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.rect.contains(x, y))
    }

    /// Where a Tile is shown, the work area of its display, and the scale.
    pub fn view_place(&self, id: &str) -> Option<(Rect, Rect, f64)> {
        let v = self.views.iter().find(|v| v.id == id)?;
        Some((v.rect, self.monitor(&v.monitor)?.work, v.scale))
    }

    fn busy(&self) -> bool {
        self.drag.is_some() || self.customize.is_some() || self.menu.is_some()
    }

    fn mode(&self) -> usize {
        self.layout.panel_mode.as_ref().map_or(0, |m| m.mode % MODES.len())
    }

    /// Looks for the desktop often right after sign-in, and rarely once it is there.
    fn set_tick(&self) {
        let every = match self.started.elapsed().as_secs() {
            _ if self.desktop.is_some() => TICK,
            0..5 => 50,
            5..15 => 100,
            15..30 => 250,
            _ => TICK,
        };
        unsafe { SetTimer(Some(self.controller), TIMER_TICK, every, None) };
    }

    fn tick(&mut self) {
        if self.drag.is_some() {
            return;
        }
        if !self.desktop.is_some_and(|d| d.is_alive()) {
            self.refresh();
            return self.set_tick();
        }
        if self.desktop.as_mut().is_some_and(Desktop::follow_wallpaper) {
            // The new wallpaper covers the Tiles until they are put back above it.
            self.sync(false);
        }
        self.update_contents();
        self.watch_spaces();
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % 10 == 0 {
            // Finds a new wallpaper from a slideshow, among others.
            return self.refresh();
        }
        if self.ticks % 4 == 0 {
            self.sync(false);
        }
    }

    /// Keeps Tiles off the Spaces of DeskSpace, which can appear and move at any time.
    fn watch_spaces(&mut self) {
        let spaces = self.desktop.map_or(Vec::new(), |d| d.spaces());
        // Still being moved, perhaps. The Tiles wait until the Spaces rest.
        if spaces != self.spaces {
            self.spaces = spaces;
            self.made_room = false;
            return;
        }
        let pressed = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
        if !self.made_room && !pressed && !self.busy() {
            self.make_room();
            self.sync(false);
        }
    }

    fn make_room(&mut self) {
        self.made_room = true;
        let mut moved = false;
        for m in &self.monitors {
            moved |= geometry::make_room(&mut self.layout, &m.screen(), &spaces_on(m, &self.spaces));
        }
        if moved {
            self.save();
        }
    }

    /// Brings windows, wallpaper and displays up to date. Cheap when nothing has changed.
    fn refresh(&mut self) {
        if !self.desktop.is_some_and(|d| d.is_alive()) {
            // Explorer restarted, and took the old windows with it.
            self.drop_views();
            self.desktop = Desktop::find();
            self.grips_checked = false;
            let mode = self.mode();
            // Displays can still be missing before the desktop is there, so nothing is moved yet.
            let Some(d) = &mut self.desktop else { return };
            d.use_mode(MODES[mode]);
        }
        let monitors = monitors();
        if monitors.is_empty() {
            return;
        }
        let mut redraw = false;
        if std::mem::take(&mut self.first_run) {
            let main = &monitors[0];
            self.layout.tiles = first_tiles(main.width(), main.height(), &regional_options());
            self.layout.tiles.iter_mut().for_each(|t| t.monitor_id = main.id.clone());
            self.save();
        }
        if self.monitors != monitors {
            self.monitors = monitors;
            redraw = true;
            let screens: Vec<_> = self.monitors.iter().map(Monitor::screen).collect();
            if geometry::reconcile(&mut self.layout, &screens) {
                self.save();
            }
            self.spaces = self.desktop.map_or(Vec::new(), |d| d.spaces());
            self.make_room();
        }
        let wallpaper = wallpaper::current(&self.monitors);
        if self.wallpaper.as_ref() != Some(&wallpaper) {
            self.wallpaper = Some(wallpaper);
            self.small.clear();
            self.blur_wallpaper();
            redraw = true;
        }
        // Unlike the glass, this is checked each time, since it moves nothing unless clicks are
        // lost. It comes before `sync`, so new windows have had a moment to settle.
        if self.checked && !self.grips_checked && !self.busy() {
            let ids: Vec<_> = self.views.iter().map(|v| v.id.clone()).collect();
            for id in ids {
                if !self.grips_checked {
                    self.check_grip(&id);
                }
            }
        }
        self.sync(redraw);
        if !self.checked && !self.busy() {
            self.check_glass();
        }
    }

    /// Prepares the wallpaper again, after it or the blur strength changed.
    pub fn blur_wallpaper(&mut self) {
        if let Some(w) = &self.wallpaper {
            self.backdrops = w.backdrops(self.layout.look.blur_strength, &mut self.small);
        }
        if self.customize.is_none() {
            self.small = Vec::new();
        }
    }

    /// Makes the windows match the layout.
    fn sync(&mut self, redraw: bool) {
        let Some(desktop) = self.desktop else { return };
        let mut wanted: Vec<(String, String, Area)> = Vec::new();
        if self.tiles_shown {
            for m in &self.monitors {
                let here = geometry::visible(&self.layout, &m.screen());
                wanted.extend(here.into_iter().map(|(id, bounds)| (id, m.id.clone(), bounds)));
            }
        }
        let is_window = |h: HWND| unsafe { IsWindow(Some(h)) }.as_bool();
        let (keep, drop): (Vec<View>, Vec<View>) = std::mem::take(&mut self.views)
            .into_iter()
            .partition(|v| wanted.iter().any(|w| w.0 == v.id) && is_window(v.glass) && is_window(v.grip));
        self.views = keep;
        drop.into_iter().for_each(View::close);
        if self.layout.look.style == Style::Outline && !self.layout.tiles.is_empty() {
            if let Some(w) = &self.wallpaper {
                w.sharpen(&mut self.backdrops);
            }
        } else {
            self.backdrops.iter_mut().for_each(|b| b.sharp = None);
        }
        let mut changed = redraw;
        let first_new = self.next_key;
        for (id, monitor, bounds) in wanted {
            match self.views.iter_mut().find(|v| v.id == id) {
                Some(v) if !redraw && v.monitor == monitor && v.bounds == bounds => desktop.stack(v.glass, v.grip),
                Some(v) => {
                    let key = v.key;
                    self.settle(key, &monitor, bounds);
                    changed = true;
                }
                None => {
                    self.add_view(id, &monitor, bounds);
                    changed = true;
                }
            }
        }
        let new: Vec<_> = self.views.iter().filter(|v| v.key >= first_new).collect();
        reveal(&new.iter().map(|v| v.glass).collect::<Vec<_>>());
        for v in new {
            unsafe { _ = ShowWindow(v.grip, SW_SHOWNA) };
        }
        if changed {
            unsafe { SetTimer(Some(self.controller), TIMER_TRIM, 20_000, None) };
        }
    }

    fn drop_views(&mut self) {
        self.drag = None;
        self.hide_guides();
        self.views.drain(..).for_each(View::close);
    }

    /// Looks at the screen to see whether the glass really appears, since Windows reports success
    /// either way. If it doesn't, tries the other ways of showing it.
    fn check_glass(&mut self) {
        let Some(desktop) = self.desktop else { return };
        let outline = self.layout.look.style == Style::Outline;
        let exposed = |v: &View| -> Vec<(i32, i32)> {
            let grid = (0..96).map(|i| {
                if outline {
                    // Its middle looks just like the wallpaper, so only the line can tell.
                    let (side, along) = (i % 2, i / 2);
                    let x = if side == 0 { v.scale as i32 } else { v.rect.w - 1 - v.scale as i32 };
                    return (x, v.rect.h / 4 + v.rect.h * along / 96);
                }
                let (col, row) = (i % 12, i / 12);
                (v.rect.w * (2 * col + 1) / 24, v.rect.h * (2 * row + 1) / 16)
            });
            let at = |p: &(i32, i32)| (v.rect.x + p.0, v.rect.y + p.1);
            let free = |(x, y)| desktop.is_exposed(x, y) && !self.spaces.iter().any(|s| s.contains(x, y));
            grid.filter(|p| free(at(p))).collect()
        };
        let best = self.views.iter().map(|v| (v.id.clone(), v.rect, exposed(v))).max_by_key(|b| b.2.len());
        // Another app covers the Tiles, so there is nothing to see yet.
        let Some((id, rect, points)) = best.filter(|b| b.2.len() >= 24) else { return };

        self.checked = true;
        let first = self.mode();
        for i in 0..MODES.len() {
            let mode = (first + i) % MODES.len();
            if i > 0 {
                self.use_mode(mode);
            }
            let Some(v) = self.views.iter().find(|v| v.id == id) else { continue };
            let seen = is_visible(v.glass, rect, &points);
            log::add(&format!("{:?}: {seen:?}", MODES[mode]));
            if seen == Ok(true) {
                self.layout.panel_mode = Some(PanelMode { mode, windows_build: log::windows_build() });
                self.save();
                self.check_grip(&id);
                return;
            }
        }
        self.use_mode(first);
        self.check_grip(&id);
        self.tray.notify(&format!("Tiles don't seem to show on this PC. Details are in {}", log::file().display()));
    }

    fn use_mode(&mut self, mode: usize) {
        self.drop_views();
        self.layout.panel_mode = Some(PanelMode { mode, windows_build: String::new() });
        if let Some(d) = &mut self.desktop {
            d.use_mode(MODES[mode]);
        }
        self.sync(false);
    }

    /// Makes sure that the tile receives clicks. Does nothing while other apps cover it.
    fn check_grip(&mut self, id: &str) {
        let hit = |a: &App| {
            let (d, v) = (a.desktop?, a.views.iter().find(|v| v.id == id)?);
            let y = v.rect.y + v.rect.h / 2;
            let mut at = (1..8).map(|i| (v.rect.x + v.rect.w * i / 8, y)).filter(|p| d.is_exposed(p.0, p.1)).peekable();
            at.peek()?;
            Some(at.any(|(x, y)| unsafe { WindowFromPoint(POINT { x, y }) } == v.grip))
        };
        let Some(works) = hit(self) else { return };
        self.grips_checked = true;
        if !works {
            self.drop_views();
            if let Some(d) = &mut self.desktop {
                d.grips_in_icons();
            }
            self.sync(false);
            log::add(&format!("Grips moved into the icon window. They get clicks: {:?}", hit(self)));
        }
        if let Some(d) = self.desktop {
            log::add(&d.describe());
        }
    }

    /// Prepares the windows of a Tile. `sync` shows them once all new Tiles are ready.
    fn add_view(&mut self, id: String, monitor: &str, bounds: Area) {
        let Some(d) = self.desktop else { return };
        let failed = |e| log::add(&format!("A Tile window could not be created: {e}"));
        let Ok(glass) = child(PANEL, d.glass_parent, MODES[self.mode()].layered).map_err(failed) else { return };
        let Ok(grip) = child(GRIP, d.grip_parent, true).map_err(failed) else {
            destroy(glass);
            return;
        };
        let key = self.next_key;
        self.next_key += 1;
        unsafe {
            SetWindowLongPtrW(grip, GWLP_USERDATA, key);
            // Invisible to the eye, but still clickable. Fully transparent windows are not.
            _ = SetLayeredWindowAttributes(grip, COLORREF(0), 1, LWA_ALPHA);
        }
        self.views.push(View {
            key,
            id,
            glass,
            spare: None,
            grip,
            monitor: String::new(),
            bounds,
            rect: Rect::default(),
            scale: 1.0,
            lit: (0, 0),
            button: None,
            surface: None,
            hot: None,
            page: Page::default(),
            asking: false,
            over: None,
            events: Vec::new(),
            events_of: None,
            stamp: (0, 0),
        });
        if self.is_kind(key, Kind::RecycleBin) {
            if let Err(e) = dropping::accept(grip, key) {
                log::add(&format!("Files can't be dragged onto a tile: {e}"));
            }
        }
        self.settle(key, monitor, bounds);
    }

    /// Shows a Tile at a place on a display.
    fn settle(&mut self, key: isize, monitor: &str, bounds: Area) {
        let Some(m) = self.monitor(monitor).cloned() else { return };
        if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
            v.monitor = m.id.clone();
            v.bounds = bounds;
        }
        self.place(key, Rect::rounded(m.to_pixels(bounds)), m.scale);
    }

    /// Moves, resizes and redraws a Tile on screen.
    fn place(&mut self, key: isize, r: Rect, scale: f64) {
        let Some(d) = self.desktop else { return };
        let layered = MODES[self.mode()].layered;
        let dragging = self.drag.is_some();
        let Some(v) = self.views.iter_mut().find(|v| v.key == key) else { return };
        let resized = (v.rect.w, v.rect.h, v.scale) != (r.w, r.h, scale);
        // A window that moves takes its old picture along until it is painted again, which looks like
        // the wallpaper shifting. So the new picture goes into a second window, and they trade places.
        let trade = layered && v.rect != r && unsafe { IsWindowVisible(v.glass) }.as_bool();
        if trade {
            if let Some(next) = v.spare.take().or_else(|| child(PANEL, d.glass_parent, true).ok()) {
                set_alpha(next, 0);
                v.spare = Some(std::mem::replace(&mut v.glass, next));
            }
        }
        (v.rect, v.scale) = (r, scale);
        let (glass, grip, old) = (v.glass, v.grip, v.spare);
        for (hwnd, parent) in [(glass, d.glass_parent), (grip, d.grip_parent)] {
            let (x, y) = Desktop::to_child(parent, r.x, r.y);
            unsafe { _ = SetWindowPos(hwnd, None, x, y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS) };
        }
        if resized {
            paint::set_region(grip, &[RECT { left: 0, top: 0, right: r.w, bottom: r.h }]);
        }
        self.redraw(key);
        for v in &self.views {
            d.stack(v.glass, v.grip);
        }
        if let (true, Some(old)) = (trade, old) {
            reveal(&[glass]);
            set_alpha(old, 0);
        }
        if !dragging {
            if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
                v.spare.take().into_iter().for_each(destroy);
            }
        }
    }

    /// Draws a tile from scratch.
    fn redraw(&mut self, key: isize) {
        let Some(v) = self.view(key) else { return };
        let Some(tile) = self.layout.tile(&v.id) else { return };
        let surface = glass::draw(v.rect, &self.backdrops, &self.layout.look, tile.appearance.rgb(), v.scale);
        let (glass, r) = (v.glass, v.rect);
        paint::set_outline(glass, &surface.rows);
        if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
            v.surface = Some(surface);
        }
        if let Some(px) = self.picture(key) {
            _ = paint::show(glass, r.w, r.h, &px);
        }
    }

    /// Draws what a tile shows again, on the same surface.
    fn redraw_contents(&mut self, key: isize) {
        if let (Some(px), Some(v)) = (self.picture(key), self.view(key)) {
            paint::update(v.glass, &px);
        }
    }

    /// The finished picture of a tile.
    fn picture(&mut self, key: isize) -> Option<Vec<u8>> {
        let utc = clock::utc();
        let now = clock::local(utc);
        self.find_events(key, now);
        let stamp = self.stamp(key, utc, now);
        self.views.iter_mut().find(|v| v.key == key)?.stamp = stamp;
        let v = self.view(key)?;
        let tile = self.layout.tile(&v.id)?;
        let surface = v.surface.as_ref()?;
        let (style, o) = (self.layout.look.style, &tile.options);
        let mut px = surface.px.clone();
        let mut canvas = Canvas { px: &mut px, w: v.rect.w, h: v.rect.h, scale: v.scale };
        let colors = Palette::of(surface.dark_ink, style, tile.appearance.rgb().is_some());
        let pen = &mut Pen { canvas: &mut canvas, ink: &mut paint::Ink, colors };
        match tile.kind {
            Kind::Clock => tiles::clock(pen, now, o),
            Kind::Weather => tiles::weather(pen, utc, self.feeds.weather(o), o),
            Kind::Calendar => {
                let events = self.feeds.calendars(o).map_or_else(|e| e, |_| News::Here(&v.events[..]));
                tiles::calendar(pen, now, v.page, v.hot, events, o);
            }
            Kind::System => tiles::system(pen, &self.history, o),
            Kind::RecycleBin => recycle::draw(pen, now, self.bin.contents(), self.bin.lit(), &v.bin_state(), o),
        }
        if let Some(hot) = v.button {
            desktiles_core::menu::draw_button(&mut canvas, hot, surface.dark_ink, style == Style::Outline);
        }
        let all = Area::new(0.0, 0.0, v.rect.w as f64 / v.scale, v.rect.h as f64 / v.scale);
        canvas.resize_highlight(v.lit.0, v.lit.1, all);
        Some(px)
    }

    /// Works out the events of the day that a calendar tile lists.
    fn find_events(&mut self, key: isize, now: i64) {
        let Some(v) = self.views.iter_mut().find(|v| v.key == key) else { return };
        let Some(tile) = self.layout.tile(&v.id).filter(|t| t.kind == Kind::Calendar) else { return };
        let day = tiles::listed_day(v.page, Date::of(now));
        let of = Some((self.feeds.version, day));
        if v.events_of == of {
            return;
        }
        let from = day.time();
        let calendars = self.feeds.calendars(&tile.options).unwrap_or_default();
        v.events = calendars.iter().flat_map(|c| c.between(from, from + DAY, &clock::local)).collect();
        v.events.sort();
        v.events_of = of;
    }

    /// Changes whenever a tile would look different. The load of this PC has its own message.
    fn stamp(&self, key: isize, utc: i64, now: i64) -> (u64, i64) {
        let Some(tile) = self.view(key).and_then(|v| self.layout.tile(&v.id)) else { return (0, 0) };
        match tile.kind {
            Kind::Clock if tile.options.seconds => (0, now),
            Kind::Clock => (0, now.div_euclid(60)),
            Kind::Weather => (self.feeds.version, utc.div_euclid(600)),
            Kind::Calendar => (self.feeds.version, now.div_euclid(60)),
            Kind::System => (0, 0),
            Kind::RecycleBin => (self.bin.version, now.div_euclid(60)),
        }
    }

    /// Fetches what is due, and redraws the tiles whose contents have changed.
    pub fn update_contents(&mut self) {
        let shown: Vec<_> = self.views.iter().filter_map(|v| self.layout.tile(&v.id)).collect();
        self.feeds.update(shown.iter().map(|t| (t.kind, &t.options)));
        let bin_shown = shown.iter().any(|t| t.kind == Kind::RecycleBin);
        let metrics = tiles::metrics_shown(shown.iter().filter(|t| t.kind == Kind::System).map(|t| &t.options));
        if self.sampler.is_none() && metrics.contains(&true) {
            self.sampler = Some(Sampler::new(self.controller));
        }
        if let Some(s) = &self.sampler {
            s.show(metrics);
        }
        self.bin.show(bin_shown);
        let utc = clock::utc();
        let now = clock::local(utc);
        let old: Vec<_> = self.views.iter().filter(|v| self.stamp(v.key, utc, now) != v.stamp).map(|v| v.key).collect();
        for key in old {
            self.redraw_contents(key);
        }
    }

    fn sampled(&mut self, s: Sample) {
        self.history.push(s);
        let is_system = |v: &&View| self.layout.tile(&v.id).is_some_and(|t| t.kind == Kind::System);
        let all: Vec<_> = self.views.iter().filter(is_system).map(|v| v.key).collect();
        for key in all {
            self.redraw_contents(key);
        }
    }

    fn is_kind(&self, key: isize, kind: Kind) -> bool {
        self.view(key).and_then(|v| self.layout.tile(&v.id)).is_some_and(|t| t.kind == kind)
    }

    fn bin_answered(&mut self, answer: bin::Answer) {
        match answer {
            bin::Answer::Contents(c) => {
                self.bin.arrived(c);
                // Nothing is left to ask about.
                if !matches!(self.bin.contents(), News::Here(b) if b.count > 0) {
                    self.views.iter_mut().for_each(|v| v.asking = false);
                }
                self.update_contents();
            }
            bin::Answer::Problem(text) => self.tray.notify(text),
        }
    }

    /// Something is dragged over a Recycle Bin tile, or no longer.
    pub fn dragged_over(&mut self, key: isize, name: Option<String>) {
        if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
            (v.over, v.asking) = (name, false);
            self.redraw_contents(key);
        }
    }

    fn news(&mut self, answer: Answer) {
        match answer {
            Answer::Feed(url, result) => self.feeds.arrived(&url, result),
            Answer::Place(id, result) => self.place_found(&id, result),
        }
        self.show_status();
        self.update_contents();
    }

    /// Redraws one Tile, or all of them, after a change of what it shows or of the look.
    pub fn redraw_tiles(&mut self, only: Option<&str>) {
        // Loads the sharp wallpaper when the style turned to Outline.
        self.sync(false);
        let keys: Vec<_> = self.views.iter().filter(|v| only.is_none_or(|id| v.id == id)).map(|v| v.key).collect();
        for key in keys {
            if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
                v.events_of = None;
            }
            self.redraw(key);
        }
    }

    /// Lights up what is under the pointer.
    fn hover(&mut self, key: isize) {
        let zone = self.grip_zone(key).map_or(Zone::Body, |z| z.0);
        let lit = if let Zone::Resize(x, y) = zone { (x, y) } else { (0, 0) };
        let hot = if zone == Zone::Body { self.part(key) } else { None };
        let open = self.has_menu(key);
        self.light(key, lit, Some(open || zone == Zone::Menu), hot);
    }

    /// The pointer left a tile. The button stays while its menu is open.
    fn leave(&mut self, key: isize) {
        let open = self.has_menu(key);
        self.light(key, (0, 0), open.then_some(true), None);
    }

    fn has_menu(&self, key: isize) -> bool {
        self.menu.as_ref().is_some_and(|m| self.view(key).is_some_and(|v| v.id == m.id))
    }

    fn light(&mut self, key: isize, lit: (i32, i32), button: Option<bool>, hot: Option<Part>) {
        let Some(v) = self.views.iter_mut().find(|v| v.key == key) else { return };
        if (v.lit, v.button, v.hot) != (lit, button, hot) {
            (v.lit, v.button, v.hot) = (lit, button, hot);
            self.redraw_contents(key);
        }
    }

    /// The part of a calendar or Recycle Bin that is under the pointer.
    fn part(&self, key: isize) -> Option<Part> {
        let v = self.view(key)?;
        let tile = self.layout.tile(&v.id)?;
        let (x, y) = cursor();
        let dip = |px: i32| px as f64 / v.scale;
        let (w, h, x, y) = (dip(v.rect.w), dip(v.rect.h), dip(x - v.rect.x), dip(y - v.rect.y));
        match tile.kind {
            Kind::Calendar => tiles::part_at(w, h, x, y, Date::of(clock::local(clock::utc())), v.page, &tile.options),
            Kind::RecycleBin => match self.bin.contents() {
                News::Here(b) => recycle::part_at(w, h, x, y, b, &v.bin_state(), &tile.options),
                _ => Some(Part::Open),
            },
            _ => None,
        }
    }

    /// Whether a click on a tile opens Customize: to choose the readings of a System tile, or when
    /// there is no weather to show.
    fn opens_customize(&self, key: isize) -> bool {
        let tile = self.view(key).and_then(|v| self.layout.tile(&v.id));
        tile.is_some_and(|t| match t.kind {
            Kind::System => true,
            Kind::Weather => matches!(self.feeds.weather(&t.options), News::Unset | News::Failed),
            _ => false,
        })
    }

    /// A click on a tile, away from its button and edges.
    fn click(&mut self, key: isize) {
        if self.is_kind(key, Kind::RecycleBin) {
            if let Some(part) = self.part(key) {
                self.click_bin(key, part);
            }
        } else if let Some(part) = self.part(key) {
            let today = Date::of(clock::local(clock::utc()));
            if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
                v.page = tiles::turn(v.page, part, today);
            }
            self.redraw_contents(key);
        } else if self.opens_customize(key) {
            if let Some(id) = self.view(key).map(|v| v.id.clone()) {
                self.open_customize(&id);
            }
        }
    }

    fn click_bin(&mut self, key: isize, part: Part) {
        let asking = part == Part::Empty;
        match part {
            // The question says how much there is.
            Part::Empty => self.bin.read(),
            Part::Delete => self.bin.empty(),
            Part::Open => self.bin.open(),
            Part::Restore(i) => {
                let item = if let News::Here(b) = self.bin.contents() { b.items.get(i).cloned() } else { None };
                item.iter().for_each(|i| self.bin.restore(i));
            }
            _ => {}
        }
        if let Some(v) = self.views.iter_mut().find(|v| v.key == key) {
            v.asking = asking;
        }
        self.redraw_contents(key);
    }

    /// Hides the menu buttons that the pointer is not near, after a menu closed.
    pub fn update_buttons(&mut self) {
        let (x, y) = cursor();
        let under = unsafe { WindowFromPoint(POINT { x, y }) };
        let shown: Vec<_> = self.views.iter().filter(|v| v.button.is_some()).map(|v| (v.key, v.grip == under)).collect();
        for (key, over) in shown {
            if over { self.hover(key) } else { self.leave(key) }
        }
    }

    pub fn close_popups(&mut self) {
        self.close_menu();
        self.close_customize();
    }

    /// What a Tile can't cover on a display: the other Tiles, shown or not, and these Spaces.
    fn peers(&self, m: &Monitor, except: Option<&str>, spaces: &[Rect]) -> Vec<Area> {
        let here = self.layout.tiles.iter().filter(|s| s.monitor_id == m.id && Some(s.id.as_str()) != except);
        here.map(|s| s.bounds.clamp(m.width(), m.height())).chain(spaces_on(m, spaces)).collect()
    }

    fn start_drag(&mut self, key: isize) {
        self.close_popups();
        let Some((zone, v)) = self.grip_zone(key) else { return };
        let (start, monitor, r) = (v.bounds, self.monitor(&v.monitor).cloned(), v.rect);
        self.spaces = self.desktop.map_or(Vec::new(), |d| d.spaces());
        let spaces = self.spaces.iter().filter(|s| s.overlap_area(&r) == 0).copied().collect();
        // Dragging the button moves the tile too.
        let zone = if zone == Zone::Menu { Zone::Body } else { zone };
        if let Some(monitor) = monitor {
            self.drag = Some(Drag { key, zone, from: cursor(), monitor, start, spaces, to: None });
        }
    }

    fn drag_to(&mut self, now: (i32, i32)) {
        let Some(d) = &self.drag else { return };
        let (key, zone, start, source) = (d.key, d.zone, d.start, d.monitor.clone());
        let (dx, dy) = ((now.0 - d.from.0) as f64 / source.scale, (now.1 - d.from.1) as f64 / source.scale);
        // A click with a slightly shaky hand is not a move.
        if d.to.is_none() && dx.abs().max(dy.abs()) < 4.0 {
            return;
        }
        let (from, spaces) = (d.from, d.spaces.clone());
        let Some(id) = self.view(key).map(|v| v.id.clone()) else { return };
        let (target, placement) = match zone {
            Zone::Resize(sx, sy) => {
                let peers = self.peers(&source, Some(&id), &spaces);
                let p = geometry::resize(start, sx, sy, dx, dy, source.width(), source.height(), &peers);
                // Where it would cover another Tile, it stays at the last size that fits.
                if peers.iter().any(|o| p.bounds.intersects(o)) {
                    return;
                }
                (source, p)
            }
            _ => {
                let target = self.monitor_at(now).cloned().unwrap_or_else(|| source.clone());
                let work = source.work.area();
                let raw = geometry::drag(start, work, source.scale, target.scale, point(from), point(now));
                let peers = self.peers(&target, Some(&id), &spaces);
                let p = geometry::move_to(target.to_local(raw), target.width(), target.height(), &peers);
                (target, p)
            }
        };
        let r = Rect::rounded(target.to_pixels(placement.bounds));
        if self.view(key).is_some_and(|v| v.rect != r || v.scale != target.scale) {
            self.place(key, r, target.scale);
        }
        self.show_guides(&target, &placement.guides);
        if let Some(d) = &mut self.drag {
            d.to = Some((target, placement));
        }
    }

    fn end_drag(&mut self, keep: bool) {
        let Some(d) = self.drag.take() else { return };
        self.hide_guides();
        let Some((m, p)) = d.to else { return };
        let Some(id) = self.view(d.key).map(|v| v.id.clone()) else { return };
        let overlaps = self.peers(&m, Some(&id), &d.spaces).iter().any(|o| p.bounds.intersects(o));
        if !keep || overlaps {
            return self.settle(d.key, &d.monitor.id, d.start);
        }
        if let Some(s) = self.layout.tile_mut(&id) {
            if d.zone == Zone::Body {
                s.monitor_id = m.id.clone();
                s.return_to = None;
                s.bounds = p.bounds;
            } else {
                s.resize_to(p.bounds);
            }
        }
        self.settle(d.key, &m.id, p.bounds);
        self.save();
    }

    /// Shows lines for what a Tile is aligned with. They let clicks through.
    fn show_guides(&mut self, m: &Monitor, guides: &[Guide]) {
        if self.guides.len() > guides.len() {
            self.guides.drain(guides.len()..).for_each(destroy);
        }
        for (i, g) in guides.iter().enumerate() {
            let hwnd = match self.guides.get(i) {
                Some(h) => *h,
                None => {
                    let Ok(h) = popup(PREVIEW, WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, Rect::new(0, 0, 1, 1)) else {
                        return;
                    };
                    self.guides.push(h);
                    h
                }
            };
            let from = m.to_pixels(Area::new(g.x1, g.y1, g.x2 - g.x1, g.y2 - g.y1));
            let half = m.scale.round().max(1.0);
            let line = Rect::rounded(if g.x1 == g.x2 {
                Area::new(from.x.round() - half, from.y, 2.0 * half + 1.0, from.h)
            } else {
                Area::new(from.x, from.y.round() - half, from.w, 2.0 * half + 1.0)
            });
            let (x, y) = (line.x.max(m.work.x), line.y.max(m.work.y));
            let r = Rect::new(x, y, (line.right().min(m.work.right()) - x).max(1), (line.bottom().min(m.work.bottom()) - y).max(1));
            // A dark outline keeps the line visible on a light wallpaper.
            let upright = g.x1 == g.x2;
            let mut px = Vec::with_capacity((r.w * r.h * 4) as usize);
            for i in 0..r.w * r.h {
                let (x, y) = (i % r.w, i / r.w);
                let side = if upright { x == 0 || x == r.w - 1 } else { y == 0 || y == r.h - 1 };
                px.extend_from_slice(&(if side { raster::BASE } else { raster::ACCENT }).to_le_bytes());
            }
            unsafe {
                _ = SetWindowPos(hwnd, None, r.x, r.y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                _ = paint::show_popup(hwnd, r, &px);
                if let Some(d) = self.desktop {
                    d.put_above(hwnd);
                }
                _ = ShowWindow(hwnd, SW_SHOWNA);
            }
        }
    }

    fn hide_guides(&mut self) {
        self.guides.drain(..).for_each(destroy);
    }

    /// Adds a tile at the free spot nearest to the top right corner of the display that is in use.
    fn add_tile(&mut self, kind: Kind) {
        self.close_popups();
        self.refresh();
        let Some(m) = self.monitor_at(cursor()).or(self.monitors.first()).cloned() else { return };
        let (w, h) = kind.size();
        // A margin keeps new tiles apart.
        const GAP: f64 = 16.0;
        let peers = self.peers(&m, None, &self.spaces);
        let around: Vec<Area> = peers.iter().map(|p| Area::new(p.x - GAP, p.y - GAP, p.w + 2.0 * GAP, p.h + 2.0 * GAP)).collect();
        let corner = Area::new(m.width() - w - GAP, GAP, w, h);
        let spot = |taken: &[Area]| geometry::nearest_free(corner, m.width(), m.height(), taken);
        let Some(bounds) = spot(&around).or_else(|| spot(&peers)) else {
            return self.tray.notify("There is no room for another tile on this display. Make one smaller or remove it first.");
        };
        // A new tile takes over what was already set up on another one.
        let options = match self.layout.tiles.iter().find(|t| t.kind == kind) {
            Some(t) => t.options.clone(),
            None => regional_options(),
        };
        self.layout.tiles.push(Tile { kind, bounds, options, monitor_id: m.id, ..Default::default() });
        self.tiles_shown = true;
        self.save();
        self.sync(false);
        self.update_contents();
        if !self.checked {
            self.check_glass();
        }
    }

    pub fn delete(&mut self, id: &str) {
        self.layout.tiles.retain(|s| s.id != id);
        self.save();
        self.sync(false);
    }

    fn toggle_tiles(&mut self) {
        if self.drag.is_some() {
            return;
        }
        self.close_popups();
        self.tiles_shown = !self.tiles_shown;
        self.sync(false);
    }

    /// Reads the "Start with Windows" setting, after changing it if asked.
    fn update_startup(&mut self, change: Option<bool>) {
        if self.startup_worker.is_some() {
            return;
        }
        let controller = self.controller.0 as isize;
        self.startup_worker = Some(std::thread::spawn(move || {
            let changed = change.map_or(Ok(()), startup::set).map_err(|e| e.message());
            let state = startup::read().map_err(|e| log::add(&format!("Startup setting: {e}"))).ok();
            let result = Box::into_raw(Box::new((changed, state)));
            unsafe {
                if PostMessageW(Some(HWND(controller as _)), WM_STARTUP_READ, WPARAM(0), LPARAM(result as isize)).is_err() {
                    drop(Box::from_raw(result));
                }
            }
        }));
    }

    fn startup_read(&mut self, (changed, state): StartupResult) {
        self.startup_worker = None;
        self.startup = state;
        if let Err(e) = changed {
            log::add(&format!("Startup change: {e}"));
            self.tray.notify(&format!("Start with Windows could not be changed. {e}"));
        }
    }

    fn command(&mut self, cmd: usize) {
        match cmd {
            CMD_HIDE => self.toggle_tiles(),
            CMD_CLEAR => {
                self.layout.tiles.clear();
                self.save();
                self.sync(false);
            }
            CMD_STARTUP => self.update_startup(Some(self.startup != Some(true))),
            CMD_FOLDER => unsafe {
                _ = std::fs::create_dir_all(&self.store.folder);
                let folder = HSTRING::from(self.store.folder.as_path());
                ShellExecuteW(None, w!("open"), &folder, None, None, SW_SHOWNORMAL);
            },
            CMD_EXIT => {
                self.close_popups();
                self.drop_views();
                // A change to the startup setting is finished first.
                if let Some(w) = self.startup_worker.take() {
                    _ = w.join();
                }
                self.tray.remove();
                unsafe { PostQuitMessage(0) };
            }
            _ => {
                if let Some(&kind) = cmd.checked_sub(CMD_ADD).and_then(|i| Kind::ALL.get(i)) {
                    self.add_tile(kind);
                }
            }
        }
    }

    fn grip_zone(&self, key: isize) -> Option<(Zone, &View)> {
        let v = self.view(key)?;
        let (x, y) = cursor();
        let dip = |v: i32, scale: f64| v as f64 / scale;
        let zone = geometry::zone_at(
            dip(v.rect.w, v.scale),
            dip(v.rect.h, v.scale),
            dip(x - v.rect.x, v.scale),
            dip(y - v.rect.y, v.scale),
        );
        Some((zone, v))
    }
}

/// The Spaces on a display, from the corner of its work area.
fn spaces_on(m: &Monitor, spaces: &[Rect]) -> Vec<Area> {
    let here = spaces.iter().filter(|s| s.overlap_area(&m.work) > 0);
    here.map(|s| m.to_local(s.area())).collect()
}

/// The options of a tile that nothing is known about yet.
fn regional_options() -> Options {
    Options {
        hours24: clock::uses_24_hours(),
        celsius: clock::uses_celsius(),
        monday_first: clock::starts_on_monday(),
        ..Default::default()
    }
}

type StartupResult = (std::result::Result<(), String>, Option<bool>);

fn popup(class: PCWSTR, extra: WINDOW_EX_STYLE, r: Rect) -> Result<HWND> {
    let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | extra;
    unsafe { CreateWindowExW(style, class, None, WS_POPUP, r.x, r.y, r.w, r.h, None, None, Some(instance()), None) }
}

/// Shows a menu at a point, and returns the chosen command or 0. The app must not be borrowed,
/// because messages keep arriving while the menu is open.
unsafe fn run_menu(owner: HWND, (x, y): (i32, i32), items: &[(usize, String, MENU_ITEM_FLAGS)]) -> usize {
    let Ok(menu) = CreatePopupMenu() else { return 0 };
    for (cmd, text, flags) in items {
        let kind = if *cmd == 0 { MF_SEPARATOR } else { MF_STRING };
        _ = AppendMenuW(menu, kind | *flags, *cmd, PCWSTR(wide(text).as_ptr()));
    }
    // Without this, the menu would stay open after a click elsewhere.
    _ = SetForegroundWindow(owner);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, owner, None);
    _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
    _ = DestroyMenu(menu);
    cmd.0 as usize
}

/// Asks for WM_MOUSELEAVE when the pointer leaves a window.
pub fn track_leave(hwnd: HWND) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe { _ = TrackMouseEvent(&mut t) };
}

fn show_tray_menu(at: (i32, i32)) {
    let state = with(|a| {
        if a.drag.is_some() {
            return None;
        }
        if a.startup.is_none() {
            a.update_startup(None);
        }
        let on = |b: bool| if b { MF_CHECKED } else { MF_UNCHECKED };
        let key = if a.hotkey { "\tCtrl+Alt+T" } else { "\t(shortcut in use)" };
        let ready = a.startup.filter(|_| a.startup_worker.is_none());
        let mut items: Vec<_> =
            Kind::ALL.iter().enumerate().map(|(i, k)| (CMD_ADD + i, format!("Add {} tile", k.name()), MF_ENABLED)).collect();
        items.extend([
            (0, String::new(), MF_ENABLED),
            (CMD_HIDE, format!("{} tiles{key}", if a.tiles_shown { "Hide" } else { "Show" }), MF_ENABLED),
            (CMD_CLEAR, "Remove all tiles...".into(), if a.layout.tiles.is_empty() { MF_GRAYED } else { MF_ENABLED }),
            (0, String::new(), MF_ENABLED),
            match ready {
                Some(enabled) => (CMD_STARTUP, "Start with Windows".into(), on(enabled)),
                None if a.startup_worker.is_some() => (CMD_STARTUP, "Start with Windows (checking...)".into(), MF_GRAYED),
                None => (CMD_STARTUP, "Start with Windows".into(), MF_GRAYED),
            },
            (CMD_FOLDER, "Open Layout folder".into(), MF_ENABLED),
            (0, String::new(), MF_ENABLED),
            (CMD_EXIT, "Exit DeskTiles".into(), MF_ENABLED),
        ]);
        Some((a.controller, items))
    });
    let Some(Some((owner, items))) = state else { return };
    let cmd = unsafe { run_menu(owner, at, &items) };
    if cmd == CMD_CLEAR {
        let text = w!("Remove all tiles? Their settings are lost, such as calendar links.");
        let style = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND;
        if unsafe { MessageBoxW(None, text, w!("DeskTiles"), style) } != IDYES {
            return;
        }
    }
    with(|a| a.command(cmd));
}

unsafe extern "system" fn controller_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => _ = with(App::toggle_tiles),
        WM_TIMER => match wp.0 {
            TIMER_TICK => _ = with(App::tick),
            TIMER_REFRESH => {
                _ = KillTimer(Some(hwnd), TIMER_REFRESH);
                with(App::refresh);
            }
            TIMER_TRAY => {
                _ = KillTimer(Some(hwnd), TIMER_TRAY);
                with(|a| a.tray.add());
            }
            _ => {
                // Hands memory back that was only needed for drawing.
                _ = KillTimer(Some(hwnd), TIMER_TRIM);
                _ = K32EmptyWorkingSet(GetCurrentProcess());
            }
        },
        // Several of these arrive for one change, so the update waits until they stop.
        WM_DISPLAYCHANGE => {
            with(|a| {
                a.end_drag(false);
                a.close_popups();
            });
            SetTimer(Some(hwnd), TIMER_REFRESH, 300, None);
        }
        WM_SETTINGCHANGE => _ = SetTimer(Some(hwnd), TIMER_REFRESH, 300, None),
        WM_TRAY => match lp.0 as u32 & 0xffff {
            // Sent for a right-click, and for Enter or Tile on the icon.
            WM_CONTEXTMENU | WM_LBUTTONDBLCLK | NIN_KEYSELECT => show_tray_menu((wp.0 as i16 as i32, (wp.0 >> 16) as i16 as i32)),
            _ => {}
        },
        WM_TRAY_ADDED => _ = with(|a| a.tray.finished(wp.0 != 0)),
        WM_SHOW_MENU => show_tray_menu(cursor()),
        WM_STARTUP_READ => {
            let result = *Box::from_raw(lp.0 as *mut StartupResult);
            with(|a| a.startup_read(result));
        }
        WM_NEWS => {
            let answer = *Box::from_raw(lp.0 as *mut Answer);
            with(|a| a.news(answer));
        }
        WM_BIN => {
            let answer = *Box::from_raw(lp.0 as *mut bin::Answer);
            with(|a| a.bin_answered(answer));
        }
        WM_BIN_CHANGED => {
            bin::changed(wp, lp);
            with(|a| a.bin.read());
        }
        WM_SAMPLE => {
            let sample = *Box::from_raw(lp.0 as *mut Sample);
            with(|a| a.sampled(sample));
        }
        WM_END_TYPING => _ = with(|a| a.typing_lost_focus(lp.0)),
        WM_CLOSE_MENU => _ = with(|a| a.menu_lost_focus(lp.0)),
        WM_CLOSE_PANEL => _ = with(|a| a.panel_lost_focus(lp.0)),
        m if m == TASKBAR_CREATED.with(|t| *t) => {
            with(|a| a.tray.add());
            SetTimer(Some(hwnd), TIMER_REFRESH, 300, None);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint::paint_window(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCDESTROY => {
            paint::forget(hwnd);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Creates a hidden window on the desktop.
fn child(class: PCWSTR, parent: HWND, layered: bool) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_NOPARENTNOTIFY | if layered { WS_EX_LAYERED } else { WINDOW_EX_STYLE(0) },
            class,
            None,
            WS_CHILD | WS_CLIPSIBLINGS,
            0, 0, 1, 1,
            Some(parent),
            None,
            Some(instance()),
            None,
        )
    }
}

fn set_alpha(hwnd: HWND, alpha: u8) {
    unsafe {
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 != 0 {
            _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
    }
}

/// Shows panels together, with their picture already in them. A layered window starts out black and
/// Windows shows it like that until it is painted, so it stays transparent up to then.
fn reveal(panels: &[HWND]) {
    if panels.is_empty() {
        return;
    }
    for &hwnd in panels {
        set_alpha(hwnd, 0);
        unsafe {
            _ = ShowWindow(hwnd, SW_SHOWNA);
            _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
        }
    }
    unsafe {
        _ = GdiFlush();
        _ = DwmFlush();
    }
    panels.iter().for_each(|&hwnd| set_alpha(hwnd, 255));
}

/// Compares the screen with the glass hidden and shown.
fn is_visible(glass: HWND, r: Rect, points: &[(i32, i32)]) -> Result<bool> {
    let settle = || unsafe {
        _ = DwmFlush();
        std::thread::sleep(std::time::Duration::from_millis(80));
        _ = DwmFlush();
    };
    unsafe { _ = ShowWindow(glass, SW_HIDE) };
    settle();
    let without = paint::screen_colors(r, points)?;
    reveal(&[glass]);
    settle();
    let with = paint::screen_colors(r, points)?;
    let wanted = paint::window_colors(glass, points);
    let gap = |a: &[[u8; 3]], b: &[[u8; 3]]| -> u32 {
        a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| a.abs_diff(*b) as u32).sum()
    };
    let (to_glass, to_bare, expected) = (gap(&with, &wanted), gap(&with, &without), gap(&without, &wanted));
    log::add(&format!("points {}: to glass {to_glass}, to bare desktop {to_bare}, expected change {expected}", points.len()));
    // On a wallpaper that looks just like the glass there is nothing to tell apart.
    Ok(to_glass < to_bare || expected < points.len() as u32 * 6)
}

unsafe extern "system" fn grip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let key = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    match msg {
        WM_SETCURSOR => {
            let shape = with(|a| match a.grip_zone(key).map(|z| z.0) {
                Some(Zone::Resize(0, _)) => IDC_SIZENS,
                Some(Zone::Resize(_, 0)) => IDC_SIZEWE,
                Some(Zone::Resize(x, y)) if x == y => IDC_SIZENWSE,
                Some(Zone::Resize(..)) => IDC_SIZENESW,
                Some(Zone::Body) if a.part(key).is_some() || a.opens_customize(key) => IDC_HAND,
                _ => IDC_ARROW,
            });
            SetCursor(LoadCursorW(None, shape.unwrap_or(IDC_ARROW)).ok());
            return LRESULT(1);
        }
        // Also when Explorer ends and takes the window along.
        WM_DESTROY => dropping::stop(hwnd),
        WM_LBUTTONDOWN => {
            with(|a| {
                let on_button = a.grip_zone(key).filter(|z| z.0 == Zone::Menu).map(|z| z.1.id.clone());
                // A second click on the button closes its menu.
                a.pressed = on_button.filter(|id| !a.menu_was_open(id)).map(|_| key);
                a.start_drag(key);
            });
            SetCapture(hwnd);
        }
        WM_MOUSEMOVE => {
            if wp.0 & 1 != 0 {
                with(|a| a.drag_to(cursor()));
                return LRESULT(0);
            }
            track_leave(hwnd);
            with(|a| {
                // The button came up somewhere we could not see it.
                a.end_drag(true);
                a.hover(key);
            });
        }
        WM_MOUSELEAVE => _ = with(|a| {
            // A Tile stays lit while it is dragged, wherever the pointer is.
            if a.drag.as_ref().is_none_or(|d| d.key != key) {
                a.leave(key);
            }
        }),
        WM_LBUTTONUP => {
            with(|a| {
                // A press that moved nothing is a click.
                let clicked = a.drag.as_ref().is_some_and(|d| d.to.is_none() && d.zone == Zone::Body);
                a.end_drag(true);
                let pressed = a.pressed.take() == Some(key);
                let at = a.grip_zone(key).map(|z| (z.0, z.1.id.clone()));
                match at {
                    Some((Zone::Menu, id)) if clicked && pressed => a.open_menu(&id),
                    Some((Zone::Body, _)) if clicked => a.click(key),
                    _ => {}
                }
                a.hover(key);
            });
            _ = ReleaseCapture();
        }
        // Something else took the mouse, so the drag is called off.
        WM_CAPTURECHANGED if lp.0 != hwnd.0 as isize => _ = with(|a| {
            a.end_drag(false);
            a.leave(key);
        }),
        // Ends here. By default it would go on to the desktop and open the menu of Windows.
        WM_RBUTTONUP => _ = with(|a| {
            if let Some(id) = a.view(key).map(|v| v.id.clone()).filter(|_| a.drag.is_none()) {
                a.open_menu(&id);
                a.hover(key);
            }
        }),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}
