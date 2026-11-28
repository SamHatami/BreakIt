//! The building kit: the things a player places. Each is a real piece of
//! a structure (a girder, a truss, a road deck, a pier, a cable, a brace),
//! placed by its two ends. The analysis model (nodes and members) is
//! generated here from the piece and its ends; the player never places a
//! node.
//!
//! Plain maths, no Bevy systems, so it is unit tested headless.
//!
//! - **Girder**: a straight beam, cut into members no longer than
//!   [`PANEL`] so it can carry a road and other parts can connect along it.
//! - **Truss**: a Warren truss between its two bottom ends, standing up in
//!   the vertical plane through them. A longer truss is deeper (about an
//!   eighth of its length, [`truss_depth`]) and has longer panels, about
//!   as long as it is deep ([`truss_panel`]), as real trusses do.
//! - **Truss below**: the same truss hanging down from its two top ends,
//!   for a deck bridge with the truss under the road.
//! - **Deck**: a road deck between two parts the player picks (two trusses
//!   or two girders either side of the road, or two trusses below it): a
//!   cross girder at every pair of matching panel points along the chord
//!   through the parts' ends, and plan bracing.
//! - **Main cable**: a suspension cable between two tower tops, sagging
//!   about a tenth of its span, with a hanger down to every connection
//!   under it ([`suspension`]).
//! - **Pier**, **Brace**, **Cable**: one member between the two ends. A
//!   cable is a tie rod.
//!
//! Ends snap to foundations and to the connections of parts already
//! placed, so parts join where they meet.

use bevy::math::Vec3;

/// Longest member a girder or a truss chord is cut into, metres: the road
/// needs a connection under it at least this often.
pub const PANEL: f32 = 1.5;
/// Depth of the shortest trusses, metres.
pub const TRUSS_DEPTH: f32 = 2.0;
/// Depth of the longest trusses, metres.
pub const MAX_TRUSS_DEPTH: f32 = 4.0;
/// Longest panel of a truss, metres: the deck's cross girders go at its
/// panel points.
pub const MAX_TRUSS_PANEL: f32 = 3.0;

/// Depth of a truss `length` long: about an eighth of its length, between
/// [`TRUSS_DEPTH`] and [`MAX_TRUSS_DEPTH`].
pub fn truss_depth(length: f32) -> f32 {
    (length / 8.0).clamp(TRUSS_DEPTH, MAX_TRUSS_DEPTH)
}

/// Longest panel of a truss `length` long: about 0.8 of its depth, between
/// [`PANEL`] and [`MAX_TRUSS_PANEL`].
pub fn truss_panel(length: f32) -> f32 {
    (truss_depth(length) * 0.8).clamp(PANEL, MAX_TRUSS_PANEL)
}
/// Two connections of a deck's sides match when they are this close along
/// the sides' direction, metres.
const DECK_MATCH: f32 = 0.45;

/// What the player places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Shape {
    #[default]
    Girder,
    Truss,
    TrussBelow,
    Deck,
    Pier,
    MainCable,
    Brace,
    Cable,
}

impl Shape {
    pub const ALL: [Shape; 8] = [
        Shape::Girder,
        Shape::Truss,
        Shape::TrussBelow,
        Shape::Deck,
        Shape::Pier,
        Shape::MainCable,
        Shape::Brace,
        Shape::Cable,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Shape::Girder => "Girder",
            Shape::Truss => "Truss",
            Shape::TrussBelow => "Truss below",
            Shape::Deck => "Road deck",
            Shape::Pier => "Pier",
            Shape::MainCable => "Main cable",
            Shape::Brace => "Brace",
            Shape::Cable => "Cable",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Shape::Girder => "B",
            Shape::Truss => "T",
            Shape::TrussBelow => "U",
            Shape::Deck => "R",
            Shape::Pier => "P",
            Shape::MainCable => "M",
            Shape::Brace => "V",
            Shape::Cable => "K",
        }
    }

    /// What it is, in a line.
    pub fn hint(self) -> &'static str {
        match self {
            Shape::Girder => "A straight beam. Click where it starts, then where it ends.",
            Shape::Truss => "A truss standing up between two points: click its two bottom ends.",
            Shape::TrussBelow => {
                "A truss hanging under the road: click its two top ends, the road goes on it."
            }
            Shape::Deck => {
                "The road between two trusses or girders: click one side, then the other."
            }
            Shape::Pier => "A column or a tower: click its foot, then its top.",
            Shape::MainCable => {
                "A suspension cable: click two tower tops. It sags between them and hangs the girders below on hangers."
            }
            Shape::Brace => "One bar between two connections, to stiffen what you built.",
            Shape::Cable => "A steel tie that only pulls: click its two ends.",
        }
    }

    /// Placed by two parts rather than two points.
    pub fn joins_parts(self) -> bool {
        self == Shape::Deck
    }
}

/// What a member does inside its part, which picks its section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The part's main member: girder, chord, pier, cross girder.
    Main,
    /// Lighter members: truss diagonals, deck bracing.
    Light,
    /// A cable: hangers, stays, tie rods.
    Tie,
    /// A suspension bridge's main cable.
    MainCable,
}

/// A member of a part, between two points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub a: Vec3,
    pub b: Vec3,
    pub role: Role,
}

impl Bar {
    fn new(a: Vec3, b: Vec3, role: Role) -> Self {
        Self { a, b, role }
    }
}

/// The bars of a part placed by two points. Empty if the points coincide
/// (or a deck, which joins parts: see [`deck`]).
pub fn bars(shape: Shape, a: Vec3, b: Vec3) -> Vec<Bar> {
    if a.distance(b) < 1e-3 {
        return Vec::new();
    }
    match shape {
        Shape::Girder => cut(a, b, PANEL)
            .windows(2)
            .map(|w| Bar::new(w[0], w[1], Role::Main))
            .collect(),
        Shape::Truss => truss(a, b, false),
        Shape::TrussBelow => truss(a, b, true),
        Shape::MainCable => suspension(a, b, &[]),
        Shape::Pier | Shape::Brace => vec![Bar::new(
            a,
            b,
            if shape == Shape::Pier {
                Role::Main
            } else {
                Role::Light
            },
        )],
        Shape::Cable => vec![Bar::new(a, b, Role::Tie)],
        Shape::Deck => Vec::new(),
    }
}

/// The bars of a part placed by two points on a design whose connections
/// are `points`: a main cable hangs the ones under it, every other part is
/// [`bars`].
pub fn bars_on(shape: Shape, a: Vec3, b: Vec3, points: &[Vec3]) -> Vec<Bar> {
    match shape {
        Shape::MainCable if a.distance(b) > 1e-3 => suspension(a, b, points),
        _ => bars(shape, a, b),
    }
}

/// Points from `a` to `b` no more than `panel` apart, both ends included.
fn cut(a: Vec3, b: Vec3, panel: f32) -> Vec<Vec3> {
    let n = ((a.distance(b) / panel) - 1e-4).ceil().max(1.0) as usize;
    (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).collect()
}

/// Up in the truss's plane: world up made square to the span. For a span
/// that is (nearly) vertical the truss leans out sideways instead.
fn truss_up(a: Vec3, b: Vec3) -> Vec3 {
    let along = (b - a).normalize();
    let up = Vec3::Y - along * along.dot(Vec3::Y);
    if up.length() > 0.2 {
        up.normalize()
    } else {
        along.cross(Vec3::Z).normalize_or(Vec3::X)
    }
}

/// A Warren truss: a chord from `a` to `b`, the other chord
/// [`truss_depth`] above it (or below it, `down`) between the first
/// chord's panel points, diagonals to each.
fn truss(a: Vec3, b: Vec3, down: bool) -> Vec<Bar> {
    let length = a.distance(b);
    let depth = truss_depth(length);
    let bottom = cut(a, b, truss_panel(length));
    let up = truss_up(a, b) * if down { -depth } else { depth };
    let top: Vec<Vec3> = bottom
        .windows(2)
        .map(|w| (w[0] + w[1]) * 0.5 + up)
        .collect();
    let mut out = Vec::new();
    for w in bottom.windows(2) {
        out.push(Bar::new(w[0], w[1], Role::Main));
    }
    for w in top.windows(2) {
        out.push(Bar::new(w[0], w[1], Role::Main));
    }
    for (i, &t) in top.iter().enumerate() {
        out.push(Bar::new(bottom[i], t, Role::Light));
        out.push(Bar::new(t, bottom[i + 1], Role::Light));
    }
    out
}

/// The connections a deck can rest on along one side: the chord through
/// the part's ends, which has the most connections at one level (the
/// bottom chord of a truss, the top chord of a truss below, all of a
/// girder). On a tie the lower level wins.
fn deck_side(points: &[Vec3]) -> Vec<Vec3> {
    let mut levels: Vec<f32> = points.iter().map(|p| p.y).collect();
    levels.sort_by(f32::total_cmp);
    levels.dedup_by(|a, b| (*a - *b).abs() < 0.3);
    let at = |y: f32| points.iter().filter(|p| (p.y - y).abs() < 0.3).count();
    let Some(best) = levels
        .iter()
        .copied()
        .max_by(|a, b| at(*a).cmp(&at(*b)).then(b.total_cmp(a)))
    else {
        return Vec::new();
    };
    points
        .iter()
        .copied()
        .filter(|p| (p.y - best).abs() < 0.3)
        .collect()
}

/// Sag of a main cable over its span, as a fraction of the span.
pub const CABLE_SAG: f32 = 0.1;
/// The lowest a main cable comes above the connections it carries, m.
const CABLE_CLEAR: f32 = 0.6;

/// A suspension cable between two tower tops `a` and `b`: a parabola
/// sagging [`CABLE_SAG`] of its span (less where the connections it
/// carries are close below), with a hanger straight down to every
/// connection in `below` that lies under it in plan. Without any, the
/// cable is cut every [`MAX_TRUSS_PANEL`].
pub fn suspension(a: Vec3, b: Vec3, below: &[Vec3]) -> Vec<Bar> {
    let flat = Vec3::new(b.x - a.x, 0.0, b.z - a.z);
    let span = flat.length();
    if span < 1.0 {
        return Vec::new();
    }
    let dir = flat / span;
    let along = |p: Vec3| (p - a).dot(dir);
    let off = |p: Vec3| {
        let d = p - a;
        Vec3::new(d.x, 0.0, d.z) - dir * along(p)
    };
    let chord_y = |t: f32| a.y + (b.y - a.y) * t / span;
    // Connections under the cable, away from the towers.
    let mut under: Vec<(f32, Vec3)> = below
        .iter()
        .copied()
        .filter(|&p| {
            let t = along(p);
            off(p).length() < 0.6 && t > 0.5 && t < span - 0.5 && p.y < chord_y(t) - 1.0
        })
        .map(|p| (along(p), p))
        .collect();
    under.sort_by(|u, v| u.0.total_cmp(&v.0));
    under.dedup_by(|u, v| (u.0 - v.0).abs() < 0.3);
    // Sag: a tenth of the span, but clear of everything it carries.
    let mut sag = CABLE_SAG * span;
    for &(t, p) in &under {
        let shape = 4.0 * t * (span - t) / (span * span);
        if shape > 1e-3 {
            sag = sag.min((chord_y(t) - p.y - CABLE_CLEAR) / shape);
        }
    }
    let sag = sag.max(0.0);
    let on_cable = |t: f32| {
        let y = chord_y(t) - sag * 4.0 * t * (span - t) / (span * span);
        let p = a + dir * t;
        Vec3::new(p.x, y, p.z)
    };
    let stations: Vec<f32> = if under.is_empty() {
        let n = (span / MAX_TRUSS_PANEL).ceil().max(2.0) as usize;
        (1..n).map(|i| span * i as f32 / n as f32).collect()
    } else {
        under.iter().map(|u| u.0).collect()
    };
    let mut pts = vec![a];
    pts.extend(stations.iter().map(|&t| on_cable(t)));
    pts.push(b);
    let mut out: Vec<Bar> = pts
        .windows(2)
        .map(|w| Bar::new(w[0], w[1], Role::MainCable))
        .collect();
    for (k, &(_, p)) in under.iter().enumerate() {
        out.push(Bar::new(pts[k + 1], p, Role::Tie));
    }
    out
}

/// A road deck between two parts, given each part's connection points:
/// a cross girder between every pair of bottom points that face each other
/// across the road, and zig-zag plan bracing between the pairs. Empty when
/// the parts don't face each other (fewer than two pairs).
pub fn deck(side_a: &[Vec3], side_b: &[Vec3]) -> Vec<Bar> {
    let (a, b) = (deck_side(side_a), deck_side(side_b));
    if a.len() < 2 || b.is_empty() {
        return Vec::new();
    }
    // Direction of side a, from its two furthest points.
    let (mut p, mut q) = (a[0], a[0]);
    for &x in &a {
        if x.distance(a[0]) > q.distance(a[0]) {
            q = x;
        }
    }
    for &x in &a {
        if x.distance(q) > p.distance(q) {
            p = x;
        }
    }
    let dir = (q - p).normalize_or(Vec3::X);
    let s = |x: Vec3| (x - p).dot(dir);
    let mut pairs: Vec<(f32, Vec3, Vec3)> = a
        .iter()
        .filter_map(|&x| {
            let m = b
                .iter()
                .copied()
                .min_by(|u, v| (s(*u) - s(x)).abs().total_cmp(&(s(*v) - s(x)).abs()))?;
            let apart = m - x;
            let across = apart - dir * apart.dot(dir);
            ((s(m) - s(x)).abs() <= DECK_MATCH && across.length() > 0.5).then_some((s(x), x, m))
        })
        .collect();
    pairs.sort_by(|u, v| u.0.total_cmp(&v.0));
    pairs.dedup_by(|u, v| (u.0 - v.0).abs() < 1e-3);
    if pairs.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<Bar> = pairs
        .iter()
        .map(|&(_, x, m)| Bar::new(x, m, Role::Main))
        .collect();
    for (k, w) in pairs.windows(2).enumerate() {
        let (from, to) = if k % 2 == 0 {
            (w[0].1, w[1].2)
        } else {
            (w[0].2, w[1].1)
        };
        out.push(Bar::new(from, to, Role::Light));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-4
    }

    #[test]
    fn a_girder_is_cut_into_panels_that_carry_a_road() {
        let g = bars(
            Shape::Girder,
            Vec3::new(-7.5, 0.0, 0.0),
            Vec3::new(7.5, 0.0, 0.0),
        );
        assert_eq!(g.len(), 10);
        assert!(g.iter().all(|b| b.a.distance(b.b) <= PANEL + 1e-4));
        assert!(close(g[0].a, Vec3::new(-7.5, 0.0, 0.0)));
        assert!(close(g[9].b, Vec3::new(7.5, 0.0, 0.0)));
        // A short one stays whole.
        assert_eq!(bars(Shape::Girder, Vec3::ZERO, Vec3::X).len(), 1);
    }

    #[test]
    fn a_truss_stands_up_between_its_bottom_ends() {
        let (a, b) = (Vec3::new(-7.5, 0.0, -2.25), Vec3::new(7.5, 0.0, -2.25));
        let t = bars(Shape::Truss, a, b);
        // 10 bottom, 9 top, 20 diagonals.
        assert_eq!(t.len(), 39);
        let top = t
            .iter()
            .flat_map(|b| [b.a, b.b])
            .map(|p| p.y)
            .fold(f32::MIN, f32::max);
        assert!((top - TRUSS_DEPTH).abs() < 1e-4);
        assert!(t.iter().all(|b| (b.a.z + 2.25).abs() < 1e-4));
        assert_eq!(t.iter().filter(|b| b.role == Role::Light).count(), 20);
        // A truss twice as long is deeper, with longer panels.
        let long = bars(
            Shape::Truss,
            Vec3::new(-15.0, 0.0, 0.0),
            Vec3::new(15.0, 0.0, 0.0),
        );
        assert_eq!(long.len(), 39);
        let top = long.iter().map(|b| b.a.y.max(b.b.y)).fold(0.0, f32::max);
        assert!((top - 3.75).abs() < 1e-4);
        assert!(long
            .iter()
            .filter(|b| b.a.y == 0.0 && b.b.y == 0.0)
            .all(|b| (b.a.distance(b.b) - 3.0).abs() < 1e-4));
    }

    #[test]
    fn a_deck_ties_two_trusses_across_the_road() {
        let side = |z: f32| -> Vec<Vec3> {
            bars(
                Shape::Truss,
                Vec3::new(-7.5, 0.0, z),
                Vec3::new(7.5, 0.0, z),
            )
            .iter()
            .flat_map(|b| [b.a, b.b])
            .collect()
        };
        let d = deck(&side(-2.25), &side(2.25));
        let cross = d.iter().filter(|b| b.role == Role::Main).count();
        assert_eq!(cross, 11);
        assert_eq!(d.iter().filter(|b| b.role == Role::Light).count(), 10);
        // Every cross girder is square across the road, at deck level.
        for b in d.iter().filter(|b| b.role == Role::Main) {
            assert!((b.a.x - b.b.x).abs() < 1e-4 && b.a.y.abs() < 1e-4);
        }
        // Two parts that don't face each other give nothing.
        let far: Vec<Vec3> = vec![Vec3::new(20.0, 0.0, 0.0), Vec3::new(25.0, 0.0, 0.0)];
        assert!(deck(&side(-2.25), &far).is_empty());
    }

    #[test]
    fn a_truss_below_hangs_from_its_top_ends_and_carries_a_deck() {
        let side = |z: f32| -> Vec<Vec3> {
            bars(
                Shape::TrussBelow,
                Vec3::new(-15.0, 0.0, z),
                Vec3::new(15.0, 0.0, z),
            )
            .iter()
            .flat_map(|b| [b.a, b.b])
            .collect()
        };
        let low = side(-2.25).iter().map(|p| p.y).fold(0.0, f32::min);
        assert!((low + 3.75).abs() < 1e-4);
        // The deck sits on the top chords, at road level.
        let d = deck(&side(-2.25), &side(2.25));
        assert_eq!(d.iter().filter(|b| b.role == Role::Main).count(), 11);
        assert!(d.iter().all(|b| b.a.y.abs() < 1e-4 && b.b.y.abs() < 1e-4));
    }

    #[test]
    fn a_main_cable_sags_between_towers_and_hangs_the_girder() {
        let (a, b) = (Vec3::new(-15.0, 8.0, -2.25), Vec3::new(15.0, 8.0, -2.25));
        let girder: Vec<Vec3> = bars(
            Shape::Girder,
            Vec3::new(-15.0, 0.0, -2.25),
            Vec3::new(15.0, 0.0, -2.25),
        )
        .iter()
        .flat_map(|b| [b.a, b.b])
        .collect();
        let c = suspension(a, b, &girder);
        let hangers: Vec<&Bar> = c.iter().filter(|b| b.role == Role::Tie).collect();
        // A hanger to every girder connection but the two at the towers.
        assert_eq!(hangers.len(), 19);
        assert!(hangers
            .iter()
            .all(|h| (h.a.x - h.b.x).abs() < 1e-4 && h.b.y.abs() < 1e-4));
        let lowest = c
            .iter()
            .filter(|b| b.role == Role::MainCable)
            .map(|b| b.a.y.min(b.b.y))
            .fold(f32::MAX, f32::min);
        assert!((lowest - 5.0).abs() < 0.05, "{lowest}");
        assert_eq!(c.iter().filter(|b| b.role == Role::MainCable).count(), 20);
        // On its own the cable still sags, cut into short pieces.
        let alone = bars(Shape::MainCable, a, b);
        assert!(alone.iter().all(|b| b.role == Role::MainCable));
        assert!(alone.iter().any(|b| b.a.y < 6.0));
    }

    #[test]
    fn single_bar_parts_and_empty_spans() {
        assert_eq!(bars(Shape::Pier, Vec3::ZERO, Vec3::Y * 4.0).len(), 1);
        assert_eq!(bars(Shape::Cable, Vec3::ZERO, Vec3::Y)[0].role, Role::Tie);
        assert!(bars(Shape::Truss, Vec3::ONE, Vec3::ONE).is_empty());
        // A vertical truss leans sideways rather than collapsing to a line.
        let t = bars(Shape::Truss, Vec3::ZERO, Vec3::Y * 3.0);
        assert!(t.iter().any(|b| b.a.x.abs() > 1.0 || b.b.x.abs() > 1.0));
    }
}
