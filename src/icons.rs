//! The small pictures on tiles, drawn from shapes so they are sharp at any size.
use crate::layout::{Area, Metric};
use crate::raster::{with_alpha, Canvas};
use crate::recycle::Sort;
use crate::weather::Sky;

/// How tall a weather icon is, compared to its width.
pub const SKY_HEIGHT: f64 = 0.74;

fn circle(x: f64, y: f64, r: f64) -> impl Fn(f64, f64) -> f64 {
    move |px, py| r - (px - x).hypot(py - y)
}

/// Draws a weather icon with its top left corner at a point. `on_light` is for light tiles, where
/// a white cloud would vanish.
pub fn sky(c: &mut Canvas, sky: Sky, day: bool, x: f64, y: f64, w: f64, on_light: bool) {
    let at = |a: f64, b: f64| (x + a * w, y + b * w);
    let bounds = Area::new(x - 0.1 * w, y - 0.1 * w, 1.2 * w, (SKY_HEIGHT + 0.2) * w);
    let cloud = if on_light { [0xFFA9C0D6, 0xFF7393B4] } else { [0xFFF1F7FD, 0xFFA8CCEE] };
    let drop = if on_light { 0xFF2F78C8 } else { 0xFF79B8F5 };
    let sun = [0xFFFFD84F, 0xFFF9AE2B];
    let moon = if on_light { [0xFF8791B8, 0xFF6A76A6] } else { [0xFFF3EFD6, 0xFFD9CFA2] };

    // The sun or moon, alone or behind a cloud.
    let mut light = |cx: f64, cy: f64, r: f64, rays: bool| {
        let (cx, cy) = at(cx, cy);
        let r = r * w;
        let area = Area::new(cx - r, cy - r, 2.0 * r, 2.0 * r);
        if !day {
            let (whole, bite) = (circle(cx, cy, r), circle(cx + 0.45 * r, cy - 0.35 * r, 0.85 * r));
            return c.shape(area, moon, |x, y| whole(x, y).min(-bite(x, y)));
        }
        for (grow, alpha) in [(1.35, 18), (1.18, 28)] {
            if !rays {
                c.fill_round(with_alpha(sun[0], alpha), Area::new(cx - r * grow, cy - r * grow, 2.0 * r * grow, 2.0 * r * grow), r * grow);
            }
        }
        c.shape(area, sun, circle(cx, cy, r));
        for i in (0..8).filter(|_| rays) {
            let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
            c.line(sun[1], 0.055 * w, (cx + 1.36 * r * cos, cy + 1.36 * r * sin), (cx + 1.62 * r * cos, cy + 1.62 * r * sin));
        }
    };
    match sky {
        Sky::Clear if day => return light(0.5, 0.37, 0.21, true),
        Sky::Clear => return light(0.5, 0.37, 0.31, false),
        Sky::PartlyCloudy => light(0.73, 0.25, 0.23, false),
        _ => {}
    }

    // Clouds with something below them sit higher, and are a little smaller.
    let (size, left, top) = match sky {
        Sky::PartlyCloudy | Sky::Cloudy => (1.0, 0.0, 0.0),
        _ => (0.84, 0.08, -0.06),
    };
    let part = |a: f64, b: f64, r: f64| {
        let (px, py) = at(left + a * size, top + b * size);
        circle(px, py, r * size * w)
    };
    let puffs = [part(0.18, 0.54, 0.18), part(0.41, 0.40, 0.24), part(0.66, 0.46, 0.18), part(0.83, 0.56, 0.16)];
    let ((x1, y1), (x2, y2)) = (at(left + 0.18 * size, top + 0.45 * size), at(left + 0.83 * size, top + 0.72 * size));
    let body = move |x: f64, y: f64| (x - x1).min(x2 - x).min(y - y1).min(y2 - y);
    let (_, high) = at(0.0, top + 0.16 * size);
    let area = Area::new(bounds.x, high, bounds.w, y2 - high);
    c.shape(area, cloud, |x, y| puffs.iter().map(|p| p(x, y)).fold(body(x, y), f64::max));

    let mut below = |argb: u32, width: f64, from: (f64, f64), to: (f64, f64)| c.line(argb, width * w, at(from.0, from.1), at(to.0, to.1));
    match sky {
        Sky::Rain => {
            for a in [0.32, 0.52, 0.72] {
                below(drop, 0.055, (a, 0.62), (a - 0.05, 0.74));
            }
        }
        Sky::Snow => {
            let flake = if on_light { 0xFF5E86AD } else { 0xFFFFFFFF };
            for (a, b) in [(0.29, 0.64), (0.49, 0.72), (0.69, 0.64)] {
                below(flake, 0.085, (a, b), (a, b));
            }
        }
        Sky::Fog => {
            for (a, b, to) in [(0.18, 0.63, 0.80), (0.30, 0.73, 0.68)] {
                below(cloud[1], 0.05, (a, b), (to, b));
            }
        }
        Sky::Thunder => {
            for (from, to) in [((0.54, 0.50), (0.44, 0.64)), ((0.44, 0.64), (0.56, 0.64)), ((0.56, 0.64), (0.46, 0.78))] {
                below(0xFFFFC93C, 0.055, from, to);
            }
        }
        _ => {}
    }
}

/// Draws the icon of a metric in a square. Its lines are on a grid of 24.
pub fn metric(c: &mut Canvas, m: Metric, area: Area, color: u32) {
    let s = area.w / 24.0;
    let at = |p: (f64, f64)| (area.x + p.0 * s, area.y + p.1 * s);
    let width = 1.5 * s.max(0.8);
    let mut path = |points: &[(f64, f64)]| {
        for p in points.windows(2) {
            c.line(color, width, at(p[0]), at(p[1]));
        }
    };
    let mut boxes: Vec<(f64, f64, f64, f64, f64)> = Vec::new();
    match m {
        Metric::Cpu => {
            boxes = vec![(5.0, 5.0, 14.0, 14.0, 2.0), (9.0, 9.0, 6.0, 6.0, 1.0)];
            for v in [8.5, 12.0, 15.5] {
                path(&[(v, 1.8), (v, 4.2)]);
                path(&[(v, 19.8), (v, 22.2)]);
                path(&[(1.8, v), (4.2, v)]);
                path(&[(19.8, v), (22.2, v)]);
            }
        }
        Metric::Ram => {
            path(&[(1.5, 6.5), (22.5, 6.5), (22.5, 16.5), (1.5, 16.5), (1.5, 6.5)]);
            for x in [6.0, 10.0, 14.0, 18.0] {
                path(&[(x, 9.8), (x, 13.0)]);
            }
            for x in [4.5, 9.5, 14.5, 19.5] {
                path(&[(x, 17.0), (x, 19.0)]);
            }
        }
        Metric::Gpu => {
            boxes = vec![(1.5, 3.5, 21.0, 14.0, 2.0)];
            path(&[(12.0, 17.5), (12.0, 21.0)]);
            path(&[(7.5, 21.2), (16.5, 21.2)]);
        }
        Metric::Disk => {
            boxes = vec![(3.0, 3.0, 18.0, 18.0, 3.0), (7.5, 6.5, 9.0, 9.0, 4.5)];
            path(&[(12.0, 11.0), (12.0, 11.0)]);
            path(&[(7.0, 18.2), (10.0, 18.2)]);
        }
        Metric::Storage => {
            boxes = vec![(2.0, 4.0, 20.0, 7.0, 2.0), (2.0, 13.0, 20.0, 7.0, 2.0)];
            for y in [7.5, 16.5] {
                path(&[(6.0, y), (6.0, y)]);
                path(&[(10.0, y), (18.0, y)]);
            }
        }
        Metric::Network => {
            path(&[(8.0, 20.0), (8.0, 4.5)]);
            path(&[(4.0, 8.5), (8.0, 4.5), (12.0, 8.5)]);
            path(&[(16.0, 4.0), (16.0, 19.5)]);
            path(&[(12.0, 15.5), (16.0, 19.5), (20.0, 15.5)]);
        }
        Metric::GpuTemp | Metric::SystemTemp => {
            boxes = vec![(8.0, 13.0, 8.0, 8.0, 4.0)];
            path(&[(9.5, 13.6), (9.5, 4.5), (10.6, 2.8), (13.4, 2.8), (14.5, 4.5), (14.5, 13.6)]);
            path(&[(12.0, 8.0), (12.0, 17.0)]);
        }
        Metric::Battery => {
            boxes = vec![(1.5, 6.5, 18.5, 11.0, 2.5)];
            path(&[(22.3, 10.5), (22.3, 13.5)]);
            for x in [5.5, 8.5, 11.5] {
                path(&[(x, 10.0), (x, 14.0)]);
            }
        }
    }
    for (x, y, w, h, r) in boxes {
        let (left, top) = at((x, y));
        c.border(color, Area::new(left, top, w * s, h * s), r * s, width, None);
    }
}

/// Draws a map pin, `h` tall, around the middle of its left side.
pub fn pin(c: &mut Canvas, x: f64, y: f64, h: f64, color: u32) {
    let r = h * 0.36;
    let (cx, cy) = (x + r, y - h / 2.0 + r);
    let (head, hole) = (circle(cx, cy, r), circle(cx, cy, r * 0.42));
    let tip = y + h / 2.0;
    // Below the head, straight sides run to the tip.
    let point = move |px: f64, py: f64| ((tip - py) * 0.52 - (px - cx).abs()).min(py - cy - 0.3 * r).min(tip - py);
    c.shape(Area::new(x, y - h / 2.0, 2.0 * r, h), [color; 2], |px, py| head(px, py).max(point(px, py)).min(-hole(px, py)));
}

/// Draws an arrow head around a point. `side` is -1 for left and 1 for right.
pub fn chevron(c: &mut Canvas, x: f64, y: f64, size: f64, side: f64, color: u32) {
    let tip = (x + side * size * 0.25, y);
    for up in [-1.0, 1.0] {
        c.line(color, size * 0.14, (x - side * size * 0.25, y + up * size * 0.5), tip);
    }
}

/// Draws a bin around a point, `size` tall. Its lid is lifted while something is held over it.
pub fn bin(c: &mut Canvas, x: f64, y: f64, size: f64, color: u32, open: bool) {
    let s = size / 24.0;
    let width = (1.3 * s).max(1.2);
    let mut path = |points: &[(f64, f64)], tilt: bool| {
        let at = |(a, b): (f64, f64)| {
            // The lid turns around its left end.
            let (sin, cos) = if tilt { (-0.24f64).sin_cos() } else { (0.0, 1.0) };
            let (a, b) = (a - 3.0, b - 5.5);
            (x + (a * cos - b * sin - 9.0) * s, y + (a * sin + b * cos - 6.5) * s)
        };
        for p in points.windows(2) {
            c.line(color, width, at(p[0]), at(p[1]));
        }
    };
    path(&[(3.0, 5.5), (21.0, 5.5)], open);
    path(&[(9.0, 5.5), (9.0, 2.5), (15.0, 2.5), (15.0, 5.5)], open);
    let down = if open { 1.8 } else { 0.0 };
    path(&[(5.0, 5.5 + down), (6.2, 21.5), (17.8, 21.5), (19.0, 5.5 + down)], false);
    path(&[(10.0, 10.0), (10.0, 17.0)], false);
    path(&[(14.0, 10.0), (14.0, 17.0)], false);
}

/// Draws an arrow that turns back, around a point.
pub fn undo(c: &mut Canvas, x: f64, y: f64, size: f64, color: u32) {
    let s = size / 22.0;
    let at = |a: f64, b: f64| (x + (a - 11.0) * s, y + (b - 11.0) * s);
    let width = 1.9 * s;
    let arc = |i: f64| {
        let (sin, cos) = (i * std::f64::consts::PI / 12.0).sin_cos();
        at(13.0 + 5.0 * sin, 13.0 - 5.0 * cos)
    };
    c.line(color, width, at(8.0, 4.0), at(4.0, 8.0));
    c.line(color, width, at(4.0, 8.0), at(8.0, 12.0));
    c.line(color, width, at(4.0, 8.0), arc(0.0));
    (0..12).for_each(|i| c.line(color, width, arc(i as f64), arc(i as f64 + 1.0)));
    c.line(color, width, arc(12.0), at(8.0, 18.0));
}

/// Draws the icon of a file with its top left corner at a point.
pub fn file(c: &mut Canvas, sort: Sort, x: f64, y: f64, size: f64, on_light: bool) {
    let s = size / 32.0;
    let area = |a: f64, b: f64, w: f64, h: f64| Area::new(x + a * s, y + b * s, w * s, h * s);
    let at = |a: f64, b: f64| (x + a * s, y + b * s);
    let (paper, fold) = if on_light { (0xFFC3D3E4, 0xFF8FA6BE) } else { (0xFFEAF2FA, 0xFFA9BDD2) };
    match sort {
        Sort::Folder => {
            c.fill_round(0xFFE3B84B, area(3.0, 5.5, 13.0, 10.0), 2.5 * s);
            c.fill_round(0xFFE3B84B, area(3.0, 8.5, 26.0, 12.0), 2.5 * s);
            return c.fill_round(0xFFF7D775, area(3.0, 12.0, 26.0, 15.5), 2.5 * s);
        }
        Sort::Picture => {
            c.fill_round(paper, area(3.0, 6.0, 26.0, 21.0), 3.0 * s);
            c.fill_round(0xFFF5B53D, area(19.5, 9.5, 5.0, 5.0), 2.5 * s);
            // Two hills, cut off at the ground.
            let (ground, (left, _), (right, _)) = (y + 24.0 * s, at(13.0, 0.0), at(21.5, 0.0));
            let hill = move |px: f64, py: f64, peak: f64, top: f64| ((py - top) - (px - peak).abs() * 1.15) * 0.65;
            let (high, low) = (y + 13.5 * s, y + 18.0 * s);
            return c.shape(area(5.0, 13.0, 22.0, 11.0), [0xFF3987E5; 2], move |px, py| hill(px, py, left, high).max(hill(px, py, right, low)).min(ground - py));
        }
        _ => {}
    }
    // A sheet of paper with its corner folded.
    let (right, top) = (x + 26.0 * s, y + 3.0 * s);
    let sheet = area(6.0, 3.0, 20.0, 26.0);
    c.shape(sheet, [paper; 2], |px, py| ((px - sheet.x).min(right - px)).min((py - top).min(sheet.bottom() - py)).min(((px - right) * -1.0 + (py - top) - 7.0 * s) * 0.7));
    c.shape(area(19.0, 3.0, 7.0, 7.0), [fold; 2], |px, py| (px - (right - 7.0 * s)).min(top + 7.0 * s - py).min(((right - px) + (py - top) - 7.0 * s) * 0.7));
    match sort {
        Sort::Sheet => {
            c.fill_round(0xFF199E70, area(10.0, 14.5, 12.0, 10.0), 1.0 * s);
            c.line(paper, 1.2 * s, at(10.5, 19.5), at(21.5, 19.5));
            c.line(paper, 1.2 * s, at(16.0, 15.0), at(16.0, 24.0));
        }
        Sort::Archive => {
            for i in 0..5 {
                c.fill_round(0xFFC98500, area(if i % 2 == 0 { 12.0 } else { 14.0 }, 4.0 + 2.8 * i as f64, 2.4, 2.2), 0.0);
            }
            c.fill_round(0xFFC98500, area(11.5, 18.5, 5.4, 6.0), 1.2 * s);
        }
        _ => {
            for (y, end) in [(15.0, 21.5), (19.0, 21.5), (23.0, 17.5)] {
                c.line(0xFF5E88B8, 1.6 * s, at(10.5, y), at(end, y));
            }
        }
    }
}
