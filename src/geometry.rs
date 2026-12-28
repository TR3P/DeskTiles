//! Moving, resizing, snapping and placing Tiles, in device-independent pixels.
use crate::layout::{Area, Layout, MonitorReturn};

pub const EDGE: f64 = 7.0;
pub const CORNER: f64 = 13.0;
pub const MIN_WIDTH: f64 = 120.0;
pub const MIN_HEIGHT: f64 = 88.0;
/// How close an edge must come before it snaps.
pub const SNAP_DISTANCE: f64 = 8.0;
/// Only Tiles this close supply something to snap to. Overlap checks use all of them.
pub const SNAP_REACH: f64 = 128.0;

/// Which part of a tile a point is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The whole tile can be dragged, apart from the zones below.
    Body,
    /// The button that opens the menu.
    Menu,
    /// An edge or corner. -1 is left or top, 1 is right or bottom.
    Resize(i32, i32),
}

/// The button that opens the menu. It is small, so it fits above what a tile shows.
pub fn button_area(width: f64) -> Area {
    Area::new(width - 29.0, 7.0, 22.0, 18.0)
}

pub fn zone_at(width: f64, height: f64, x: f64, y: f64) -> Zone {
    if button_area(width).contains(x, y) {
        return Zone::Menu;
    }
    let side = |at: f64, size: f64, reach: f64| if at < reach { -1 } else { (at >= size - reach) as i32 };
    let (cx, cy) = (side(x, width, CORNER), side(y, height, CORNER));
    if cx != 0 && cy != 0 {
        return Zone::Resize(cx, cy);
    }
    match (side(x, width, EDGE), side(y, height, EDGE)) {
        (0, 0) => Zone::Body,
        (sx, sy) => Zone::Resize(sx, sy),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub bounds: Area,
    pub guides: Vec<Guide>,
}

pub fn move_to(desired: Area, width: f64, height: f64, peers: &[Area]) -> Placement {
    align(desired.clamp(width, height), width, height, peers, 0, 0, true)
}

#[allow(clippy::too_many_arguments)]
pub fn resize(original: Area, sx: i32, sy: i32, dx: f64, dy: f64, width: f64, height: f64, peers: &[Area]) -> Placement {
    let b = original.clamp(width, height);
    if (sx == 0 || dx == 0.0) && (sy == 0 || dy == 0.0) {
        return Placement { bounds: b, guides: Vec::new() };
    }
    let size = |length: f64, delta: f64, side: i32, available: f64, minimum: f64| match side {
        0 => length,
        _ => (length + side as f64 * delta).clamp(length.min(minimum), length.max(available)),
    };
    let w = size(b.w, dx, sx, if sx < 0 { b.right() } else { width - b.x }, MIN_WIDTH);
    let h = size(b.h, dy, sy, if sy < 0 { b.bottom() } else { height - b.y }, MIN_HEIGHT);
    let x = if sx < 0 { b.right() - w } else { b.x };
    let y = if sy < 0 { b.bottom() - h } else { b.y };
    align(Area::new(x, y, w, h), width, height, peers, sx, sy, false)
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Kind {
    Edge,
    Center,
    Size,
    Gap,
}

#[derive(Clone, Copy)]
struct Snap {
    delta: f64,
    kind: Kind,
    target: f64,
    /// The Tiles that it aligns with. None is the edge of the display.
    peer: Option<Area>,
    other: Option<Area>,
}

/// One direction of the plane, so that each rule is written once for both.
#[derive(Clone, Copy)]
struct Axis {
    horizontal: bool,
}

impl Axis {
    fn start(self, b: &Area) -> f64 {
        if self.horizontal { b.x } else { b.y }
    }
    fn length(self, b: &Area) -> f64 {
        if self.horizontal { b.w } else { b.h }
    }
    fn end(self, b: &Area) -> f64 {
        self.start(b) + self.length(b)
    }
    fn center(self, b: &Area) -> f64 {
        (self.start(b) + self.end(b)) / 2.0
    }
    fn other(self) -> Axis {
        Axis { horizontal: !self.horizontal }
    }

    /// Everything within reach on this axis, nearest first, and then "don't snap".
    fn candidates(self, raw: &Area, nearby: &[Area], side: i32, limit: f64, moving: bool) -> Vec<Option<Snap>> {
        if !moving && side == 0 {
            return vec![None];
        }
        let mut found: Vec<Snap> = Vec::new();
        let mut add = |delta: f64, kind, target, peer, other| {
            if delta.abs() <= SNAP_DISTANCE {
                found.push(Snap { delta, kind, target, peer, other });
            }
        };
        let (start, end, length) = (self.start(raw), self.end(raw), self.length(raw));
        if moving || side < 0 {
            add(-start, Kind::Edge, 0.0, None, None);
        }
        if moving || side > 0 {
            add(limit - end, Kind::Edge, limit, None, None);
        }
        for peer in nearby {
            for edge in [self.start(peer), self.end(peer)] {
                if moving || side < 0 {
                    add(edge - start, Kind::Edge, edge, Some(*peer), None);
                }
                if moving || side > 0 {
                    add(edge - end, Kind::Edge, edge, Some(*peer), None);
                }
            }
            if moving {
                add(self.center(peer) - self.center(raw), Kind::Center, self.center(peer), Some(*peer), None);
            } else {
                add(side as f64 * (self.length(peer) - length), Kind::Size, 0.0, Some(*peer), None);
            }
        }
        if moving {
            // Equal gaps between the nearest neighbors on the same row or column.
            let o = self.other();
            let beside = |p: &&Area| o.start(raw) < o.end(p) && o.end(raw) > o.start(p);
            let before = nearby.iter().filter(beside).filter(|p| self.end(p) <= start + SNAP_DISTANCE);
            let after = nearby.iter().filter(beside).filter(|p| self.start(p) >= end - SNAP_DISTANCE);
            let before = before.max_by(|a, b| self.end(a).total_cmp(&self.end(b)));
            let after = after.min_by(|a, b| self.start(a).total_cmp(&self.start(b)));
            if let (Some(a), Some(b)) = (before, after) {
                if self.start(b) - self.end(a) >= length {
                    let target = (self.end(a) + self.start(b) - length) / 2.0;
                    add(target - start, Kind::Gap, target, Some(*a), Some(*b));
                }
            }
        }
        // Ties prefer edges, then centers, sizes and gaps.
        found.sort_by(|a, b| {
            let kinds = a.kind.partial_cmp(&b.kind).unwrap_or(std::cmp::Ordering::Equal);
            a.delta.abs().total_cmp(&b.delta.abs()).then(kinds)
        });
        let mut out: Vec<Option<Snap>> = Vec::new();
        for s in found {
            if !out.iter().flatten().any(|o| o.delta == s.delta) {
                out.push(Some(s));
            }
        }
        out.push(None);
        out
    }

    fn guides(self, snap: Option<Snap>, b: &Area, out: &mut Vec<Guide>) {
        let Some(snap) = snap else { return };
        let o = self.other();
        let mut add = |g: Guide| {
            if !out.contains(&g) {
                out.push(g);
            }
        };
        let line = |a: f64, z: f64, at: f64, along: bool| {
            if self.horizontal == along {
                Guide { x1: a, y1: at, x2: z, y2: at }
            } else {
                Guide { x1: at, y1: a, x2: at, y2: z }
            }
        };
        match (snap.kind, snap.peer, snap.other) {
            (Kind::Size, Some(peer), _) => {
                add(line(self.start(b), self.end(b), o.center(b), true));
                add(line(self.start(&peer), self.end(&peer), o.center(&peer), true));
            }
            (Kind::Gap, Some(before), Some(after)) => {
                let middle = |n: &Area| (o.start(b).max(o.start(n)) + o.end(b).min(o.end(n))) / 2.0;
                add(line(self.end(&before), self.start(b), middle(&before), true));
                add(line(self.end(b), self.start(&after), middle(&after), true));
            }
            (_, peer, _) => {
                let (mut from, mut to) = (o.start(b), o.end(b));
                if let Some(p) = peer {
                    from = from.min(o.start(&p));
                    to = to.max(o.end(&p));
                }
                add(line(from, to, snap.target, false));
            }
        }
    }
}

fn align(raw: Area, width: f64, height: f64, peers: &[Area], sx: i32, sy: i32, moving: bool) -> Placement {
    let near = |p: &&Area| {
        let dx = (raw.x - p.right()).max(p.x - raw.right()).max(0.0);
        let dy = (raw.y - p.bottom()).max(p.y - raw.bottom()).max(0.0);
        dx * dx + dy * dy <= SNAP_REACH * SNAP_REACH
    };
    let nearby: Vec<Area> = peers.iter().filter(near).copied().collect();
    let (h, v) = (Axis { horizontal: true }, Axis { horizontal: false });
    let xs = h.candidates(&raw, &nearby, sx, width, moving);
    let ys = v.candidates(&raw, &nearby, sy, height, moving);
    let apply = |x: Option<Snap>, y: Option<Snap>| {
        let (dx, dy) = (x.map_or(0.0, |s| s.delta), y.map_or(0.0, |s| s.delta));
        if moving {
            return Area { x: raw.x + dx, y: raw.y + dy, ..raw };
        }
        Area::new(
            raw.x + if sx < 0 { dx } else { 0.0 },
            raw.y + if sy < 0 { dy } else { 0.0 },
            raw.w + sx as f64 * dx,
            raw.h + sy as f64 * dy,
        )
    };
    let fits = |b: &Area| {
        b.x >= 0.0
            && b.y >= 0.0
            && b.right() <= width
            && b.bottom() <= height
            && b.w >= raw.w.min(MIN_WIDTH)
            && b.h >= raw.h.min(MIN_HEIGHT)
            && !peers.iter().any(|p| b.intersects(p))
    };
    // Snapping on both axes is best, then on one, then none. A snap may never cause an overlap.
    let mut pairs: Vec<_> = xs.iter().flat_map(|&x| ys.iter().map(move |&y| (x, y))).collect();
    let rank = |(x, y): &(Option<Snap>, Option<Snap>)| {
        let free = x.is_none() as u8 + y.is_none() as u8;
        (free, x.map_or(0.0, |s| s.delta.abs()) + y.map_or(0.0, |s| s.delta.abs()))
    };
    pairs.sort_by(|a, b| {
        let (a, b) = (rank(a), rank(b));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    for (x, y) in pairs {
        let bounds = apply(x, y);
        if fits(&bounds) {
            let mut guides = Vec::new();
            h.guides(x, &bounds, &mut guides);
            v.guides(y, &bounds, &mut guides);
            return Placement { bounds, guides };
        }
    }
    // The caller refuses this one if it overlaps another Tile.
    Placement { bounds: raw, guides: Vec::new() }
}

/// A dragged Tile in screen pixels. The pointer keeps its place on the Tile, even when the
/// Tile crosses to a display with another scale.
pub fn drag(original: Area, work: Area, from_scale: f64, to_scale: f64, start: (f64, f64), now: (f64, f64)) -> Area {
    let grab = ((start.0 - work.x) / from_scale - original.x, (start.1 - work.y) / from_scale - original.y);
    Area::new(now.0 - grab.0 * to_scale, now.1 - grab.1 * to_scale, original.w * to_scale, original.h * to_scale)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: String,
    pub width: f64,
    pub height: f64,
    pub primary: bool,
}

/// The free spot closest to `desired`.
pub fn nearest_free(desired: Area, width: f64, height: f64, occupied: &[Area]) -> Option<Area> {
    if desired.w > width || desired.h > height {
        return None;
    }
    let t = desired.clamp(width, height);
    let mut xs = vec![t.x, 0.0, width - t.w];
    let mut ys = vec![t.y, 0.0, height - t.h];
    for o in occupied {
        xs.extend([o.x - t.w, o.right()]);
        ys.extend([o.y - t.h, o.bottom()]);
    }
    xs.retain(|&x| x >= 0.0 && x + t.w <= width);
    ys.retain(|&y| y >= 0.0 && y + t.h <= height);
    let distance = |b: &Area| (b.x - t.x).powi(2) + (b.y - t.y).powi(2);
    xs.iter()
        .flat_map(|&x| ys.iter().map(move |&y| Area { x, y, ..t }))
        .filter(|b| !occupied.iter().any(|o| b.intersects(o)))
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// Moves Tiles off displays that are gone, and back when they return. A Tile that fits nowhere
/// keeps its saved place. Returns whether anything changed.
pub fn reconcile(layout: &mut Layout, screens: &[Screen]) -> bool {
    let Some(first) = screens.iter().find(|s| s.primary).or(screens.first()) else { return false };
    let mut changed = false;
    for s in layout.tiles.iter_mut().filter(|s| s.monitor_id.trim().is_empty()) {
        s.monitor_id = first.id.clone();
        changed = true;
    }
    let find = |id: &str| screens.iter().find(|s| s.id == id);
    let obstacles = |layout: &Layout, target: &Screen, except: usize| -> Vec<Area> {
        let others = layout.tiles.iter().enumerate().filter(|(i, s)| *i != except && s.monitor_id == target.id);
        others.map(|(_, s)| s.bounds.clamp(target.width, target.height)).collect()
    };
    let mut by_preference: Vec<&Screen> = screens.iter().collect();
    by_preference.sort_by_key(|s| !s.primary);

    for i in 0..layout.tiles.len() {
        let tile = &layout.tiles[i];
        let home = tile.return_to.as_ref().and_then(|r| find(&r.monitor_id));
        if find(&tile.monitor_id).is_some() && home.is_none() {
            continue;
        }
        let origin = tile
            .return_to
            .clone()
            .unwrap_or_else(|| MonitorReturn { monitor_id: tile.monitor_id.clone(), bounds: tile.bounds });
        let mut targets = home.map_or_else(|| by_preference.clone(), |h| vec![h]);
        targets.sort_by_key(|t| origin.bounds.w > t.width || origin.bounds.h > t.height);
        for t in targets {
            let desired = origin.bounds.clamp(t.width, t.height);
            if let Some(b) = nearest_free(desired, t.width, t.height, &obstacles(layout, t, i)) {
                let tile = &mut layout.tiles[i];
                tile.monitor_id = t.id.clone();
                tile.bounds = b;
                tile.return_to = home.is_none().then_some(origin);
                changed = true;
                break;
            }
        }
    }
    // A work area may have shrunk, for example for a larger taskbar.
    for i in 0..layout.tiles.len() {
        let tile = &layout.tiles[i];
        let Some(t) = find(&tile.monitor_id) else { continue };
        let desired = tile.bounds.clamp(t.width, t.height);
        if desired == tile.bounds {
            continue;
        }
        if let Some(b) = nearest_free(desired, t.width, t.height, &obstacles(layout, t, i)) {
            layout.tiles[i].bounds = b;
            changed = true;
        }
    }
    changed
}

/// Moves Tiles on a display off the Spaces of DeskSpace, to the nearest free spot. One that fits
/// nowhere is made smaller, and stays where it is if that doesn't help. Returns whether anything
/// changed.
pub fn make_room(layout: &mut Layout, screen: &Screen, spaces: &[Area]) -> bool {
    const GAP: f64 = 16.0;
    let grow = |a: &Area, by: f64| Area::new(a.x - by, a.y - by, a.w + 2.0 * by, a.h + 2.0 * by);
    let mut changed = false;
    for i in 0..layout.tiles.len() {
        let tile = &layout.tiles[i];
        if tile.monitor_id != screen.id {
            continue;
        }
        let b = tile.bounds.clamp(screen.width, screen.height);
        // Edges are rounded to pixels, so touching is not covering.
        if !spaces.iter().any(|s| b.intersects(&grow(s, -1.0))) {
            continue;
        }
        let others = layout.tiles.iter().enumerate().filter(|(j, t)| *j != i && t.monitor_id == screen.id);
        let tight: Vec<Area> = others.map(|(_, t)| t.bounds.clamp(screen.width, screen.height)).chain(spaces.iter().copied()).collect();
        let roomy: Vec<Area> = tight.iter().map(|a| grow(a, GAP)).collect();
        let spot = [1.0, 0.8, 0.65, 0.5].into_iter().find_map(|k| {
            let size = Area { w: (b.w * k).max(b.w.min(MIN_WIDTH)), h: (b.h * k).max(b.h.min(MIN_HEIGHT)), ..b };
            [&roomy, &tight].into_iter().find_map(|taken| nearest_free(size, screen.width, screen.height, taken))
        });
        if let Some(b) = spot {
            layout.tiles[i].bounds = b;
            changed = true;
        }
    }
    changed
}

/// The Tiles to show on a display, as IDs and bounds. One that would cover another stays hidden,
/// and its saved place is kept.
pub fn visible(layout: &Layout, screen: &Screen) -> Vec<(String, Area)> {
    let mut out: Vec<(String, Area)> = Vec::new();
    for s in layout.tiles.iter().filter(|s| s.monitor_id == screen.id) {
        let b = s.bounds.clamp(screen.width, screen.height);
        if !out.iter().any(|(_, o)| b.intersects(o)) {
            out.push((s.id.clone(), b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Tile;

    const W: f64 = 1200.0;
    const H: f64 = 800.0;

    fn a(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area::new(x.into(), y.into(), w.into(), h.into())
    }
    fn vertical(p: &Placement, x: f64) -> bool {
        p.guides.iter().any(|g| g.x1 == x && g.x2 == x)
    }
    fn horizontal(p: &Placement, y: f64) -> bool {
        p.guides.iter().any(|g| g.y1 == y && g.y2 == y)
    }

    #[test]
    fn zones_of_a_tile() {
        let at = |x, y| zone_at(280.0, 140.0, x, y);
        assert_eq!((at(140.0, 20.0), at(140.0, 100.0)), (Zone::Body, Zone::Body));
        assert_eq!(at(262.0, 16.0), Zone::Menu);
        assert_eq!((at(277.0, 3.0), at(277.0, 40.0)), (Zone::Resize(1, -1), Zone::Resize(1, 0)));
        assert_eq!(at(140.0, 3.0), Zone::Resize(0, -1));
        assert_eq!((at(3.0, 3.0), at(3.0, 137.0)), (Zone::Resize(-1, -1), Zone::Resize(-1, 1)));
    }

    #[test]
    fn moving() {
        let free = move_to(a(112, 80, 215, 148), W, H, &[]);
        assert_eq!((free.bounds, free.guides.len()), (a(112, 80, 215, 148), 0));
        assert_eq!(move_to(a(1120, 750, 215, 148), W, H, &[]).bounds, a(985, 652, 215, 148));
        let edge = move_to(a(4, 702, 100, 95), W, H, &[]);
        assert_eq!((edge.bounds, edge.guides.len()), (a(0, 705, 100, 95), 2));

        let peer = [a(400, 100, 100, 90)];
        let p = move_to(a(295, 104, 100, 90), W, H, &peer);
        assert!(p.bounds == a(300, 100, 100, 90) && vertical(&p, 400.0));
        let p = move_to(a(280, 120, 100, 90), W, H, &peer);
        assert_eq!((p.bounds, p.guides.len()), (a(280, 120, 100, 90), 0));
        let p = move_to(a(200, 111, 100, 60), W, H, &[a(400, 100, 120, 80)]);
        assert!(p.bounds.y == 110.0 && horizontal(&p, 140.0));
        let p = move_to(a(100, 104, 100, 90), W, H, &[a(600, 100, 100, 90)]);
        assert_eq!((p.bounds, p.guides.len()), (a(100, 104, 100, 90), 0));
    }

    #[test]
    fn equal_gaps() {
        let p = move_to(a(248, 100, 100, 100), W, H, &[a(100, 100, 100, 100), a(400, 100, 100, 100)]);
        assert_eq!(p.bounds.x, 250.0);
        assert!(p.guides.iter().any(|g| g.x1 == 200.0 && g.x2 == 250.0));
        assert!(p.guides.iter().any(|g| g.x1 == 350.0 && g.x2 == 400.0));
        let p = move_to(a(448, 100, 100, 100), W, H, &[a(100, 100, 100, 100), a(800, 100, 100, 100)]);
        assert_eq!((p.bounds.x, p.guides.len()), (448.0, 0));
    }

    #[test]
    fn snapping_never_overlaps() {
        let peers = [a(184, 100, 100, 100), a(182, 160, 2, 10)];
        let p = move_to(a(100, 100, 80, 80), W, H, &peers);
        assert!(!peers.iter().any(|o| p.bounds.intersects(o)));
        let p = resize(a(100, 200, 120, 80), 1, 0, 75.0, 0.0, W, H, &[a(300, 230, 150, 90)]);
        assert_eq!(p.bounds.right(), 300.0);
    }

    #[test]
    fn resizing() {
        let old = a(90, 80, 215, 149);
        assert_eq!(resize(old, -1, 0, -31.0, 0.0, W, H, &[]).bounds, a(59, 80, 246, 149));
        assert_eq!(resize(old, 1, 0, 0.0, 0.0, W, H, &[a(400, 100, 100, 90)]).bounds, old);
        assert_eq!(resize(old, 1, 1, -500.0, -500.0, W, H, &[]).bounds.w, MIN_WIDTH);
        let same = resize(a(100, 200, 120, 80), 1, 0, 12.0, 0.0, W, H, &[a(320, 200, 135, 85)]);
        assert_eq!((same.bounds, same.guides.len()), (a(100, 200, 135, 80), 2));
        let edge = resize(a(100, 200, 120, 80), 1, 0, 75.0, 0.0, W, H, &[a(300, 100, 150, 90)]);
        assert_eq!((edge.bounds.x, edge.bounds.right()), (100.0, 300.0));
        let far = resize(a(100, 200, 120, 80), 1, 0, 12.0, 0.0, W, H, &[a(600, 200, 135, 85)]);
        assert_eq!((far.bounds, far.guides.len()), (a(100, 200, 132, 80), 0));
    }

    #[test]
    fn mixed_scales_and_negative_coordinates() {
        let d = drag(a(1500, 100, 300, 220), a(0, 0, 1920, 1040), 1.0, 1.5, (1520.0, 112.0), (2200.0, 250.0));
        assert_eq!(d, a(2170, 232, 450, 330));
    }

    #[test]
    fn finds_a_free_spot() {
        let avoid = [a(100, 100, 200, 200)];
        let b = nearest_free(a(120, 120, 226, 156), 1000.0, 700.0, &avoid).unwrap();
        assert!(!b.intersects(&avoid[0]) && b.right() <= 1000.0 && b.bottom() <= 700.0);
        assert_eq!(nearest_free(a(0, 0, 226, 156), 226.0, 156.0, &[a(0, 0, 226, 156)]), None);
    }

    #[test]
    fn tiles_make_room_for_spaces() {
        let screen = Screen { id: "s".into(), width: W, height: H, primary: true };
        let tile = |b| Tile { monitor_id: "s".into(), bounds: b, ..Default::default() };
        let start = Layout { tiles: vec![tile(a(800, 100, 300, 250)), tile(a(400, 100, 300, 250))], ..Default::default() };
        // Touching is fine, and so is a Space elsewhere.
        let mut l = start.clone();
        assert!(!make_room(&mut l, &screen, &[a(1100, 100, 100, 250), a(0, 500, 300, 200)]));
        assert_eq!(l, start);
        // Only the covered one moves, and keeps its size and a gap.
        let space = a(900, 0, 300, 400);
        assert!(make_room(&mut l, &screen, &[space]));
        assert_eq!(l.tiles[1], start.tiles[1]);
        let b = l.tiles[0].bounds;
        assert!(!b.intersects(&space) && !b.intersects(&l.tiles[1].bounds) && (b.w, b.h) == (300.0, 250.0));
        assert!(!make_room(&mut l, &screen, &[space]));
        // With little room it shrinks, and with none it stays.
        let mut l = Layout { tiles: vec![tile(a(800, 100, 300, 250))], ..Default::default() };
        assert!(make_room(&mut l, &screen, &[a(0, 0, 1000, 800)]));
        assert!(l.tiles[0].bounds.x >= 1000.0 && l.tiles[0].bounds.w <= 200.0);
        let mut l = start.clone();
        assert!(!make_room(&mut l, &screen, &[a(0, 0, 1200, 800)]));
        assert_eq!(l, start);
    }

    #[test]
    fn displays_come_and_go() {
        let screen = |id: &str, width, primary| Screen { id: id.into(), width, height: 800.0, primary };
        let (first, second) = (screen("first", 1000.0, true), screen("second", 1100.0, false));
        let tile = |id: &str, b| Tile { monitor_id: id.into(), bounds: b, ..Default::default() };
        let mut l = Layout { tiles: vec![tile("second", a(13, 27, 215, 149))], ..Default::default() };
        let original = l.clone();
        let both = [first.clone(), second.clone()];
        assert!(!reconcile(&mut l, &both));
        assert_eq!(l, original);
        assert!(reconcile(&mut l, &both[..1]));
        assert_eq!(l.tiles[0].monitor_id, "first");
        assert_eq!(l.tiles[0].return_to.as_ref().unwrap().monitor_id, "second");
        assert!(reconcile(&mut l, &both));
        assert_eq!(l, original);

        // With no room left, the Tile keeps its place on the missing display and is not drawn.
        let crowded = vec![tile("first", a(0, 0, 1000, 800)), tile("second", a(5, 5, 200, 200))];
        let mut l = Layout { tiles: crowded, ..Default::default() };
        assert!(!reconcile(&mut l, &both[..1]));
        assert_eq!(l.tiles[1].monitor_id, "second");
        assert_eq!(visible(&l, &first).len(), 1);
    }
}
