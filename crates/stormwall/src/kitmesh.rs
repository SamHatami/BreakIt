//! Turns the parts of [`stormwall_sim::parts`] into flat-shaded
//! triangles. The static town is drawn with this, and so is a part that
//! has broken loose: [`add_part`] takes the part's pose, so a caller with
//! a rigid body passes the body's transform.
//!
//! Most shapes are drawn as they are. Three are dressed up, as
//! `stormwall_sim::kit` describes: a hexagonal prism of roof or foliage is
//! a cone on the same base, and a box of foliage is a faceted blob inside
//! the box.

use bevy::prelude::*;
use stormwall_sim::parts::{Assembly, Part, Shape, Stuff};

use crate::palette::{hex, shade};
use crate::terrain::FlatMesh;

/// Adds one convex face, wound to face away from `inside`.
fn face(m: &mut FlatMesh, pts: &[Vec3], inside: Vec3, col: [f32; 4]) {
    let n = (pts[1] - pts[0]).cross(pts[2] - pts[0]);
    let out = n.dot(pts[0] - inside) >= 0.0;
    for k in 1..pts.len() - 1 {
        if out {
            m.tri(pts[0], pts[k], pts[k + 1], col);
        } else {
            m.tri(pts[0], pts[k + 1], pts[k], col);
        }
    }
}

/// A small steady variation in brightness from a part's place, so that
/// neighbouring panels do not melt into one.
fn tone(part: &Part) -> f32 {
    let h = (part.pos[0] * 7.3 + part.pos[1] * 3.1 + part.pos[2] * 5.7).sin() * 43_758.547;
    0.97 + 0.06 * (h - h.floor())
}

/// Adds `part` with its centre at `at` and turned by `rot` (for a part in
/// its assembly: its `pos` and a turn of `yaw` about y).
pub fn add_part(m: &mut FlatMesh, part: &Part, at: Vec3, rot: Quat) {
    let col = shade(hex(part.colour), tone(part));
    let p = |x: f32, y: f32, z: f32| at + rot * Vec3::new(x, y, z);
    match part.shape {
        Shape::Box { half: [a, b, c] } if part.stuff == Stuff::Foliage && b > 0.2 => {
            // A blob: an eight-sided ring at full size a little below the
            // middle, smaller rings at the top and bottom.
            let cut = 0.55 * a.min(c);
            let ring = |y: f32, inset: f32| -> [Vec3; 8] {
                let (a, c, cut) = (a - inset, c - inset, cut * (1.0 - inset / a.min(c)));
                [
                    p(a, y, c - cut),
                    p(a - cut, y, c),
                    p(-a + cut, y, c),
                    p(-a, y, c - cut),
                    p(-a, y, -c + cut),
                    p(-a + cut, y, -c),
                    p(a - cut, y, -c),
                    p(a, y, -c + cut),
                ]
            };
            let small = a.min(c);
            let (low, mid, top) = (
                ring(-b, 0.4 * small),
                ring(-0.2 * b, 0.0),
                ring(b, 0.5 * small),
            );
            for k in 0..8 {
                let k2 = (k + 1) % 8;
                let f = if k % 2 == 0 { 1.0 } else { 0.92 };
                face(
                    m,
                    &[low[k], low[k2], mid[k2], mid[k]],
                    at,
                    shade(col, 0.82 * f),
                );
                face(
                    m,
                    &[mid[k], mid[k2], top[k2], top[k]],
                    at,
                    shade(col, 1.04 * f),
                );
            }
            face(m, &top, at, shade(col, 1.12));
            face(m, &low, at, shade(col, 0.75));
        }
        Shape::Box { half: [a, b, c] } => {
            let v = [
                p(-a, -b, -c),
                p(a, -b, -c),
                p(a, -b, c),
                p(-a, -b, c),
                p(-a, b, -c),
                p(a, b, -c),
                p(a, b, c),
                p(-a, b, c),
            ];
            face(m, &[v[0], v[1], v[2], v[3]], at, shade(col, 0.8));
            face(m, &[v[4], v[5], v[6], v[7]], at, shade(col, 1.05));
            for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
                face(m, &[v[i], v[j], v[j + 4], v[i + 4]], at, col);
            }
        }
        Shape::Wedge { w, h, l, apex } => {
            let tri = |z: f32| {
                [
                    p(-0.5 * w, -0.5 * h, z),
                    p(0.5 * w, -0.5 * h, z),
                    p(apex, 0.5 * h, z),
                ]
            };
            let (f, b) = (tri(0.5 * l), tri(-0.5 * l));
            // A point surely inside.
            let inside = (f[0] + f[1] + f[2] + b[0] + b[1] + b[2]) / 6.0;
            face(m, &f, inside, shade(col, 0.96));
            face(m, &b, inside, shade(col, 0.96));
            face(m, &[f[0], f[1], b[1], b[0]], inside, shade(col, 0.8));
            face(m, &[f[1], f[2], b[2], b[1]], inside, col);
            face(m, &[f[2], f[0], b[0], b[2]], inside, shade(col, 1.04));
        }
        Shape::Hex { r, h } => {
            let ring = |y: f32, r: f32| -> [Vec3; 6] {
                std::array::from_fn(|k| {
                    let a = k as f32 * std::f32::consts::TAU / 6.0;
                    p(a.cos() * r, y, a.sin() * r)
                })
            };
            let low = ring(-0.5 * h, r);
            if matches!(part.stuff, Stuff::Roof | Stuff::Foliage) {
                let tip = p(0.0, 0.5 * h, 0.0);
                for k in 0..6 {
                    let f = if k % 2 == 0 { 1.04 } else { 0.94 };
                    face(m, &[low[k], low[(k + 1) % 6], tip], at, shade(col, f));
                }
            } else {
                let top = ring(0.5 * h, r);
                for k in 0..6 {
                    let k2 = (k + 1) % 6;
                    let f = if k % 2 == 0 { 1.0 } else { 0.95 };
                    face(m, &[low[k], low[k2], top[k2], top[k]], at, shade(col, f));
                }
                face(m, &top, at, shade(col, 1.05));
            }
            face(m, &low, at, shade(col, 0.8));
        }
    }
}

/// Adds all of an assembly's parts in the assembly's own frame: the
/// glowing ones (windows, lamps) to `glow`, the rest to `solid`.
pub fn add_assembly(solid: &mut FlatMesh, glow: &mut FlatMesh, a: &Assembly) {
    for part in &a.parts {
        let m = if part.glow { &mut *glow } else { &mut *solid };
        add_part(
            m,
            part,
            Vec3::from(part.pos),
            Quat::from_rotation_y(part.yaw),
        );
    }
}
