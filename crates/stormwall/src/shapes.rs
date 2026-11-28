//! Low-poly shape helpers that add flat-shaded triangles to a
//! [`FlatMesh`].

use bevy::prelude::*;
use stormwall_sim::noise;

use crate::terrain::FlatMesh;

/// Extrudes a convex profile (in the `across`-up plane, counter-clockwise
/// seen from +along) from `at - along * half` to `at + along * half`.
/// `across` must be `Vec3::Y.cross(along)`.
pub fn prism(
    m: &mut FlatMesh,
    at: Vec3,
    along: Vec3,
    across: Vec3,
    half: f32,
    profile: &[(f32, f32)],
    side: [f32; 4],
    cap: [f32; 4],
) {
    let p = |k: usize, s: f32| at + across * profile[k].0 + Vec3::Y * profile[k].1 + along * s;
    let n = profile.len();
    for k in 0..n {
        let k2 = (k + 1) % n;
        let (a, b, c, d) = (p(k, -half), p(k2, -half), p(k2, half), p(k, half));
        // The top faces (nearly flat) take the cap colour.
        let normal = (b - a).cross(d - a);
        let col = if normal.normalize_or(Vec3::Y).y > 0.7 {
            cap
        } else {
            side
        };
        m.quad(a, b, c, d, col);
    }
    // End caps.
    for k in 1..n - 1 {
        m.tri(p(0, half), p(k, half), p(k + 1, half), side);
        m.tri(p(0, -half), p(k + 1, -half), p(k, -half), side);
    }
}

/// A box with centre `c`, half sizes `h` along the rotated axes.
pub fn cuboid(m: &mut FlatMesh, c: Vec3, h: Vec3, rot: Quat, col: [f32; 4], top: [f32; 4]) {
    let v = |x: f32, y: f32, z: f32| c + rot * Vec3::new(x * h.x, y * h.y, z * h.z);
    let faces = [
        (
            [
                v(-1., -1., 1.),
                v(1., -1., 1.),
                v(1., 1., 1.),
                v(-1., 1., 1.),
            ],
            col,
        ),
        (
            [
                v(1., -1., -1.),
                v(-1., -1., -1.),
                v(-1., 1., -1.),
                v(1., 1., -1.),
            ],
            col,
        ),
        (
            [
                v(1., -1., 1.),
                v(1., -1., -1.),
                v(1., 1., -1.),
                v(1., 1., 1.),
            ],
            col,
        ),
        (
            [
                v(-1., -1., -1.),
                v(-1., -1., 1.),
                v(-1., 1., 1.),
                v(-1., 1., -1.),
            ],
            col,
        ),
        (
            [
                v(-1., 1., 1.),
                v(1., 1., 1.),
                v(1., 1., -1.),
                v(-1., 1., -1.),
            ],
            top,
        ),
        (
            [
                v(-1., -1., -1.),
                v(1., -1., -1.),
                v(1., -1., 1.),
                v(-1., -1., 1.),
            ],
            col,
        ),
    ];
    for (q, c) in faces {
        m.quad(q[0], q[1], q[2], q[3], c);
    }
}

/// A rough boulder: an octahedron-like hull with jittered corners.
pub fn boulder(m: &mut FlatMesh, c: Vec3, r: f32, seed: u32, col: [f32; 4]) {
    let j = |k: i32| 0.75 + 0.5 * noise::unit(k, 0, seed) as f32;
    let up = c + Vec3::Y * r * 0.85 * j(0);
    let down = c - Vec3::Y * r * 0.6;
    let ring: Vec<Vec3> = (0..6)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 6.0 + noise::unit(k, 1, seed) as f32 * 0.5;
            c + Vec3::new(a.cos(), 0.1 * (j(k + 10) - 1.0), a.sin()) * r * j(k + 3)
        })
        .collect();
    for k in 0..6 {
        let (a, b) = (ring[k], ring[(k + 1) % 6]);
        let tone = 0.88 + 0.2 * noise::unit(k as i32, 7, seed) as f32;
        let c2 = [col[0] * tone, col[1] * tone, col[2] * tone, 1.0];
        m.tri(up, b, a, c2);
        m.tri(down, a, b, c2);
    }
}

/// An upright hexagonal post from `base` up `h` with radius `r` and a
/// pointed top.
pub fn post(m: &mut FlatMesh, base: Vec3, h: f32, r: f32, col: [f32; 4], tip: [f32; 4]) {
    let ring = |y: f32| -> Vec<Vec3> {
        (0..6)
            .map(|k| {
                let a = k as f32 * std::f32::consts::TAU / 6.0;
                base + Vec3::new(a.cos() * r, y, a.sin() * r)
            })
            .collect()
    };
    let (lo, hi) = (ring(0.0), ring(h));
    let top = base + Vec3::Y * (h + 1.5 * r);
    for k in 0..6 {
        let k2 = (k + 1) % 6;
        m.quad(lo[k], hi[k], hi[k2], lo[k2], col);
        m.tri(hi[k], top, hi[k2], tip);
    }
}
