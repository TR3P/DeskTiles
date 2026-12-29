//! Draws text, and puts finished pictures on windows.
use super::fill;
use desktiles_core::layout::Area;
use desktiles_core::text::{Align, DrawText, Text, Weight};
use desktiles_core::raster::{blend, Canvas};
use desktiles_core::rect::Rect;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::Result;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A 32-bit bitmap that GDI can draw on and we can write to.
struct Bitmap {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    len: usize,
}

impl Bitmap {
    fn new(w: i32, h: i32) -> Result<Self> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, old, bits: bits as *mut u8, len: (w * h * 4) as usize })
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        unsafe {
            _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            _ = DeleteObject(self.bitmap.into());
            _ = DeleteDC(self.dc);
        }
    }
}

pub fn font(weight: Weight, size: f64, scale: f64) -> HFONT {
    let mut f = LOGFONTW {
        lfHeight: -(size * scale).round() as i32,
        lfWeight: FW_NORMAL.0 as i32,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    let family = match weight {
        Weight::Light => "Segoe UI Light",
        Weight::Normal => "Segoe UI",
        Weight::Semibold => "Segoe UI Semibold",
    };
    fill(&mut f.lfFaceName, family);
    unsafe { CreateFontIndirectW(&f) }
}

/// Draws one line of text, centered vertically and cut off with an ellipsis. GDI leaves the alpha
/// channel undefined, so it draws white on black, and the brightness becomes the coverage.
fn draw_line(c: &mut Canvas, text: &str, area: Area, t: Text) -> Result<()> {
    let px = |v: f64| (v * c.scale).round() as i32;
    let (x, y, w, h) = (px(area.x), px(area.y), px(area.w), px(area.h));
    if text.is_empty() || w <= 0 || h <= 0 {
        return Ok(());
    }
    let mut bitmap = Bitmap::new(w, h)?;
    unsafe {
        let font = font(t.weight, t.size, c.scale);
        let old = SelectObject(bitmap.dc, font.into());
        SetTextColor(bitmap.dc, COLORREF(0xffffff));
        SetBkMode(bitmap.dc, TRANSPARENT);
        let side = match t.align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        let mut text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(bitmap.dc, &mut text, &mut r, side | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
        SelectObject(bitmap.dc, old);
        _ = DeleteObject(font.into());
    }
    for (row, line) in bitmap.pixels().chunks_exact(w as usize * 4).enumerate() {
        for (col, p) in line.chunks_exact(4).enumerate() {
            let cover = p[0].max(p[1]).max(p[2]);
            let (cx, cy) = (x + col as i32, y + row as i32);
            if cover > 0 && cx >= 0 && cy >= 0 && cx < c.w && cy < c.h {
                blend(&mut c.px[((cy * c.w + cx) * 4) as usize..][..4], t.color, cover as f32 / 255.0);
            }
        }
    }
    Ok(())
}

/// Draws text with GDI.
pub struct Ink;

impl DrawText for Ink {
    fn text(&mut self, canvas: &mut Canvas, text: &str, area: Area, style: Text) {
        _ = draw_line(canvas, text, area, style);
    }

    fn width(&mut self, text: &str, size: f64, weight: Weight, scale: f64) -> f64 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut extent = SIZE::default();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = font(weight, size, scale);
            let old = SelectObject(dc, font.into());
            _ = GetTextExtentPoint32W(dc, &text, &mut extent);
            SelectObject(dc, old);
            _ = DeleteObject(font.into());
            _ = DeleteDC(dc);
        }
        extent.cx as f64 / scale
    }
}

/// Shows a premultiplied picture on a top-level layered window.
pub fn show_popup(hwnd: HWND, r: Rect, px: &[u8]) -> Result<()> {
    let mut bitmap = Bitmap::new(r.w, r.h)?;
    bitmap.pixels().copy_from_slice(px);
    let size = SIZE { cx: r.w, cy: r.h };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    unsafe {
        let from = POINT::default();
        UpdateLayeredWindow(hwnd, None, None, Some(&size), Some(bitmap.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA)
    }
}

struct Surface {
    bitmap: Bitmap,
    w: i32,
    h: i32,
}

thread_local! {
    /// What each window shows. Kept apart from the app, so painting never has to wait for it.
    static SURFACES: RefCell<HashMap<isize, Surface>> = RefCell::new(HashMap::new());
}

/// Sets the opaque picture of a window.
///
/// Windows behind the icons are painted the ordinary way, because per-pixel transparency
/// (`UpdateLayeredWindow`) succeeds there without anything appearing on the screen.
pub fn show(hwnd: HWND, w: i32, h: i32, px: &[u8]) -> Result<()> {
    let mut bitmap = Bitmap::new(w, h)?;
    bitmap.pixels().copy_from_slice(px);
    SURFACES.with(|s| s.borrow_mut().insert(hwnd.0 as isize, Surface { bitmap, w, h }));
    unsafe { _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW) };
    Ok(())
}

/// Replaces the picture that `show` put on a window with one of the same size.
pub fn update(hwnd: HWND, px: &[u8]) {
    let same = SURFACES.with(|s| match s.borrow_mut().get_mut(&(hwnd.0 as isize)) {
        Some(f) if f.bitmap.len == px.len() => {
            f.bitmap.pixels().copy_from_slice(px);
            true
        }
        _ => false,
    });
    if same {
        unsafe { _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW) };
    }
}

/// Cuts a window to the first and last column of each row.
pub fn set_outline(hwnd: HWND, rows: &[(i32, i32)]) {
    let mut rects: Vec<RECT> = Vec::new();
    for (y, &(left, right)) in rows.iter().enumerate().filter(|(_, r)| r.1 > r.0) {
        let y = y as i32;
        match rects.last_mut() {
            Some(last) if last.left == left && last.right == right && last.bottom == y => last.bottom += 1,
            _ => rects.push(RECT { left, top: y, right, bottom: y + 1 }),
        }
    }
    set_region(hwnd, &rects);
}

/// Cuts a window to these rectangles.
pub fn set_region(hwnd: HWND, rects: &[RECT]) {
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        for r in rects {
            let part = CreateRectRgnIndirect(r);
            CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
            _ = DeleteObject(part.into());
        }
        // The window owns the region from here on.
        SetWindowRgn(hwnd, Some(region), false);
    }
}

pub fn paint_window(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        SURFACES.with(|s| {
            if let Some(f) = s.borrow().get(&(hwnd.0 as isize)) {
                _ = BitBlt(dc, 0, 0, f.w, f.h, Some(f.bitmap.dc), 0, 0, SRCCOPY);
            }
        });
        _ = EndPaint(hwnd, &ps);
    }
}

pub fn forget(hwnd: HWND) {
    SURFACES.with(|s| s.borrow_mut().remove(&(hwnd.0 as isize)));
}

/// The colors a window should show at these points, relative to its corner.
pub fn window_colors(hwnd: HWND, points: &[(i32, i32)]) -> Vec<[u8; 3]> {
    SURFACES.with(|s| match s.borrow_mut().get_mut(&(hwnd.0 as isize)) {
        Some(f) => pick(f.bitmap.pixels(), f.w, points),
        None => Vec::new(),
    })
}

/// The colors that are on the screen at these points, relative to the corner of `r`.
pub fn screen_colors(r: Rect, points: &[(i32, i32)]) -> Result<Vec<[u8; 3]>> {
    let mut bitmap = Bitmap::new(r.w, r.h)?;
    unsafe {
        let screen = GetDC(None);
        let copied = BitBlt(bitmap.dc, 0, 0, r.w, r.h, Some(screen), r.x, r.y, SRCCOPY | CAPTUREBLT);
        ReleaseDC(None, screen);
        copied?;
    }
    Ok(pick(bitmap.pixels(), r.w, points))
}

fn pick(px: &[u8], w: i32, points: &[(i32, i32)]) -> Vec<[u8; 3]> {
    points
        .iter()
        .map(|&(x, y)| {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        })
        .collect()
}

pub fn app_icon() -> HICON {
    unsafe {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        LoadIconW(Some(module.into()), windows::core::PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}
