//! How the parts of an assembly hold together, and what each joint
//! carries.
//!
//! Two parts that touch (faces within a few centimetres, overlapping in
//! the other two directions) are joined by a bond over the shared face,
//! with the weaker part's [`Stuff::bond`](crate::parts::Stuff::bond) as
//! its strength per square metre. A part standing on the ground is bonded
//! to it over its footprint.
//!
//! To find what each bond carries, a cluster is solved as a rigid-block
//! spring network: every part is a rigid block with six degrees of
//! freedom, every bond a layer of springs over its face (axial and shear
//! stiffness in proportion to its area, bending and twist to its second
//! moments of area). `K q = f` gives the force and moment in every bond
//! under the loads on the parts. `K` depends only on the cluster's own
//! geometry in its body frame, so its Cholesky factor is kept until a
//! bond breaks; a solve is then two triangular sweeps.
//!
//! A bond fails when the tensile stress at its edge (axial pull plus
//! bending) passes its strength, or its shear (raised by friction where the
//! face is pressed together) does, or its compression passes [`CRUSH`]
//! times it. Bending is what breaks a wall pushed flat-on by the water at
//! its foot.

use rapier3d::math::{Pose, Vector};

use crate::parts::{Part, Shape};

/// Faces closer than this count as touching, m.
pub const TOUCH: f32 = 0.06;
/// Compressive strength over tensile.
pub const CRUSH: f32 = 25.0;
/// Friction that compression across a bond adds to its shear strength.
pub const FRICTION: f32 = 0.6;
/// Spring stiffness per m² of bond and m of travel, N/m³ (only the ratios
/// matter).
const STIFF: f64 = 1.0e8;

/// A joint between two parts (global part indices), or between a part and
/// the ground.
#[derive(Clone, Copy, Debug)]
pub struct Bond {
    /// First part (for the ground bond: the part).
    pub a: u32,
    /// Second part, or `None` for the ground.
    pub b: Option<u32>,
    /// Axis of the face normal in the assembly frame (0 x, 1 y, 2 z).
    pub axis: usize,
    /// Sign of the normal from `a` towards `b` along `axis` (up for the
    /// ground).
    pub sign: f32,
    /// Centre of the shared face, assembly frame, m.
    pub point: Vector,
    /// Extent of the face along the next two axes (`axis + 1`, `axis +
    /// 2`, mod 3), m.
    pub ext: [f32; 2],
    /// Shared area, m².
    pub area: f32,
    /// Strength, N/m² of face.
    pub strength: f32,
    /// Still holding.
    pub alive: bool,
}

/// Axis-aligned box of a part in the assembly frame (parts turn only
/// about y).
pub fn part_aabb(p: &Part) -> (Vector, Vector) {
    let (hx, hy, hz) = match p.shape {
        Shape::Box { half } => (half[0], half[1], half[2]),
        Shape::Wedge { w, h, l, .. } => (0.5 * w, 0.5 * h, 0.5 * l),
        Shape::Hex { r, h } => (r, 0.5 * h, r),
    };
    let (s, c) = p.yaw.sin_cos();
    let ex = (c * hx).abs() + (s * hz).abs();
    let ez = (s * hx).abs() + (c * hz).abs();
    let centre = Vector::new(p.pos[0], p.pos[1], p.pos[2]);
    let half = Vector::new(ex, hy, ez);
    (centre - half, centre + half)
}

/// The face two parts share if they touch: `(axis, sign a→b, centre,
/// extents, area)`.
pub fn contact(a: &Part, b: &Part) -> Option<(usize, f32, Vector, [f32; 2], f32)> {
    let (amin, amax) = part_aabb(a);
    let (bmin, bmax) = part_aabb(b);
    let mut overlap = [0.0f32; 3];
    let mut mid = [0.0f32; 3];
    for k in 0..3 {
        let lo = amin[k].max(bmin[k]);
        let hi = amax[k].min(bmax[k]);
        overlap[k] = hi - lo;
        mid[k] = 0.5 * (lo + hi);
    }
    if overlap.iter().any(|&o| o < -TOUCH) {
        return None;
    }
    // The touching direction: the one with the least overlap.
    let k = (0..3)
        .min_by(|&i, &j| overlap[i].total_cmp(&overlap[j]))
        .expect("three axes");
    let e = [overlap[(k + 1) % 3].max(0.0), overlap[(k + 2) % 3].max(0.0)];
    let area = e[0] * e[1];
    if area < 1e-4 {
        return None;
    }
    let ca = 0.5 * (amin[k] + amax[k]);
    let cb = 0.5 * (bmin[k] + bmax[k]);
    let sign = if cb >= ca { 1.0 } else { -1.0 };
    Some((k, sign, Vector::new(mid[0], mid[1], mid[2]), e, area))
}

/// Load on one bond from a solve.
#[derive(Clone, Copy, Debug, Default)]
pub struct BondLoad {
    /// Axial force, N: positive pulls the faces apart.
    pub axial: f32,
    /// Shear, N.
    pub shear: f32,
    /// Bending moments about the face's two in-plane axes, N·m.
    pub bending: [f32; 2],
    /// Twist about the normal, N·m.
    pub twist: f32,
}

impl BondLoad {
    /// Load over strength on a face of `area` and extents `ext` that
    /// holds `strength` N/m² (over 1 breaks it).
    pub fn utilisation(&self, strength: f32, area: f32, ext: [f32; 2]) -> f32 {
        let s = strength.max(1.0);
        let a = area.max(1e-4);
        // Bending about the first in-plane axis stresses the face along
        // the second.
        let s1 = (ext[0] * ext[1] * ext[1] / 6.0).max(1e-6);
        let s2 = (ext[1] * ext[0] * ext[0] / 6.0).max(1e-6);
        let bend = self.bending[0].abs() / s1 + self.bending[1].abs() / s2;
        let pull = self.axial / a + bend;
        let crush = -self.axial / a + bend;
        let pressed = (-self.axial / a).max(0.0);
        // Twist of a rectangle: τ = T / (α a b²) with a ≥ b.
        let (long, short) = (ext[0].max(ext[1]), ext[0].min(ext[1]).max(1e-3));
        let alpha = 1.0 / (3.0 + 1.8 * short / long);
        let tau = self.shear / a + self.twist.abs() / (alpha * long * short * short);
        let u = pull.max(0.0) / s + tau / (s + FRICTION * pressed);
        u.max(crush / (CRUSH * s))
    }
}

/// Torsion constant of an a × b rectangle, m⁴.
fn torsion(a: f64, b: f64) -> f64 {
    let (long, short) = (a.max(b), a.min(b));
    long * short.powi(3)
        * (1.0 / 3.0
            - 0.21 * short / long.max(1e-6)
                * (1.0 - short.powi(4) / (12.0 * long.powi(4).max(1e-12))))
}

/// One bond as the network sees it.
#[derive(Clone, Copy, Debug)]
struct Link {
    a: Option<usize>,
    b: usize,
    r_a: [f64; 3],
    r_b: [f64; 3],
    axes: [[f64; 3]; 3],
    k: [f64; 6],
}

/// The bond network of one cluster, factored.
#[derive(Clone, Debug)]
pub struct Network {
    n: usize,
    l: Vec<f64>,
    /// First column of each row's envelope.
    first: Vec<usize>,
    /// Slot of each part in the factor (a reverse Cuthill-McKee order,
    /// which keeps the envelope narrow).
    slot: Vec<usize>,
    links: Vec<Link>,
    /// Bond ids, one per link.
    pub ids: Vec<u32>,
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn v64(v: Vector) -> [f64; 3] {
    [v.x as f64, v.y as f64, v.z as f64]
}

impl Link {
    /// The six rows (δ along n, t1, t2; φ about n, t1, t2) as `(a part,
    /// b part)` coefficient vectors.
    fn rows(&self) -> [([f64; 6], [f64; 6]); 6] {
        let mut out = [([0.0; 6], [0.0; 6]); 6];
        for (r, d) in self.axes.iter().enumerate() {
            let cb = cross(self.r_b, *d);
            let ca = cross(self.r_a, *d);
            out[r] = (
                [-d[0], -d[1], -d[2], -ca[0], -ca[1], -ca[2]],
                [d[0], d[1], d[2], cb[0], cb[1], cb[2]],
            );
            out[r + 3] = (
                [0.0, 0.0, 0.0, -d[0], -d[1], -d[2]],
                [0.0, 0.0, 0.0, d[0], d[1], d[2]],
            );
        }
        out
    }
}

impl Network {
    /// The network of parts with centres `centres` (body frame) joined by
    /// `bonds` as `(id, local a or None for the ground, local b, bond)`.
    /// `free` clusters are tied weakly to rest so they are not singular.
    pub fn new(
        centres: &[Vector],
        bonds: &[(u32, Option<usize>, usize, Bond)],
        free: bool,
    ) -> Option<Self> {
        let n = centres.len();
        let dof = 6 * n;
        let slot = rcm(
            n,
            bonds.iter().filter_map(|&(_, a, b, _)| a.map(|a| (a, b))),
        );
        let mut k = vec![0.0f64; dof * dof];
        let mut links = Vec::with_capacity(bonds.len());
        let mut ids = Vec::with_capacity(bonds.len());
        for &(id, a, b, bond) in bonds {
            let ax = bond.axis;
            let mut axes = [[0.0f64; 3]; 3];
            axes[0][ax] = bond.sign as f64;
            axes[1][(ax + 1) % 3] = 1.0;
            axes[2][(ax + 2) % 3] = 1.0;
            let (e1, e2) = (bond.ext[0] as f64, bond.ext[1] as f64);
            let area = (e1 * e2).max(1e-4);
            let i1 = e1 * e2.powi(3) / 12.0;
            let i2 = e2 * e1.powi(3) / 12.0;
            let link = Link {
                a: a.map(|a| slot[a]),
                b: slot[b],
                r_a: a.map_or([0.0; 3], |a| v64(bond.point - centres[a])),
                r_b: v64(bond.point - centres[b]),
                axes,
                k: [
                    STIFF * area,
                    STIFF * area,
                    STIFF * area,
                    STIFF * torsion(e1, e2),
                    STIFF * i1,
                    STIFF * i2,
                ],
            };
            for (r, (ga, gb)) in link.rows().iter().enumerate() {
                let s = link.k[r];
                let blocks: [(Option<usize>, &[f64; 6]); 2] = [(link.a, ga), (Some(link.b), gb)];
                for &(p, gp) in &blocks {
                    let Some(p) = p else { continue };
                    for &(q, gq) in &blocks {
                        let Some(q) = q else { continue };
                        for i in 0..6 {
                            if gp[i] == 0.0 {
                                continue;
                            }
                            for j in 0..6 {
                                k[(6 * p + i) * dof + 6 * q + j] += s * gp[i] * gq[j];
                            }
                        }
                    }
                }
            }
            links.push(link);
            ids.push(id);
        }
        let mean = (0..dof).map(|i| k[i * dof + i]).sum::<f64>() / dof.max(1) as f64;
        let eps = mean.max(1.0) * if free { 1e-6 } else { 1e-10 };
        for i in 0..dof {
            k[i * dof + i] += eps;
        }
        let first: Vec<usize> = (0..dof)
            .map(|i| (0..=i).find(|&j| k[i * dof + j] != 0.0).unwrap_or(i))
            .collect();
        cholesky(&mut k, dof, &first)?;
        Some(Self {
            n,
            l: k,
            first,
            slot,
            links,
            ids,
        })
    }

    /// Bond loads under a force and a moment (about its centre) on every
    /// part, body frame.
    pub fn solve(&self, force: &[Vector], moment: &[Vector]) -> Vec<BondLoad> {
        let dof = 6 * self.n;
        let mut q = vec![0.0f64; dof];
        for i in 0..self.n {
            let s = self.slot[i];
            for c in 0..3 {
                q[6 * s + c] = force[i][c] as f64;
                q[6 * s + 3 + c] = moment[i][c] as f64;
            }
        }
        cholesky_solve(&self.l, dof, &self.first, &mut q);
        self.links
            .iter()
            .map(|link| {
                let mut s = [0.0f64; 6];
                for (r, (ga, gb)) in link.rows().iter().enumerate() {
                    let mut v = 0.0;
                    for j in 0..6 {
                        if let Some(a) = link.a {
                            v += ga[j] * q[6 * a + j];
                        }
                        v += gb[j] * q[6 * link.b + j];
                    }
                    s[r] = link.k[r] * v;
                }
                BondLoad {
                    axial: s[0] as f32,
                    shear: s[1].hypot(s[2]) as f32,
                    twist: s[3] as f32,
                    bending: [s[4] as f32, s[5] as f32],
                }
            })
            .collect()
    }
}

/// In-place lower Cholesky factor of the `n`×`n` matrix `a` (row-major)
/// whose row `i` is zero left of `first[i]` (the factor keeps that
/// envelope).
fn cholesky(a: &mut [f64], n: usize, first: &[usize]) -> Option<()> {
    for i in 0..n {
        let fi = first[i];
        for j in fi..=i {
            let k0 = fi.max(first[j]);
            let mut s = a[i * n + j];
            for k in k0..j {
                s -= a[i * n + k] * a[j * n + k];
            }
            if j == i {
                if s <= 0.0 {
                    return None;
                }
                a[i * n + i] = s.sqrt();
            } else {
                a[i * n + j] = s / a[j * n + j];
            }
        }
    }
    Some(())
}

fn cholesky_solve(l: &[f64], n: usize, first: &[usize], b: &mut [f64]) {
    for i in 0..n {
        let mut s = b[i];
        for k in first[i]..i {
            s -= l[i * n + k] * b[k];
        }
        b[i] = s / l[i * n + i];
    }
    for i in (0..n).rev() {
        b[i] /= l[i * n + i];
        let bi = b[i];
        for k in first[i]..i {
            b[k] -= l[i * n + k] * bi;
        }
    }
}

/// Reverse Cuthill-McKee order of `n` nodes joined by `edges`: the slot of
/// each node.
fn rcm(n: usize, edges: impl Iterator<Item = (usize, usize)>) -> Vec<usize> {
    let mut adj = vec![Vec::new(); n];
    for (a, b) in edges {
        if a != b && a < n && b < n {
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    while order.len() < n {
        // Start each component from its node of least degree.
        let start = (0..n)
            .filter(|&i| !seen[i])
            .min_by_key(|&i| adj[i].len())
            .expect("nodes left");
        seen[start] = true;
        let mut head = order.len();
        order.push(start);
        while head < order.len() {
            let v = order[head];
            head += 1;
            let mut next: Vec<usize> = adj[v].iter().copied().filter(|&w| !seen[w]).collect();
            next.sort_by_key(|&w| adj[w].len());
            for w in next {
                if !seen[w] {
                    seen[w] = true;
                    order.push(w);
                }
            }
        }
    }
    let mut slot = vec![0; n];
    for (k, &v) in order.iter().rev().enumerate() {
        slot[v] = k;
    }
    slot
}

/// A part's pose in its assembly frame.
pub fn local_pose(p: &Part) -> Pose {
    Pose::from_parts(
        Vector::new(p.pos[0], p.pos[1], p.pos[2]),
        rapier3d::math::Rotation::from_rotation_y(p.yaw),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bond(axis: usize, point: Vector, ext: [f32; 2]) -> Bond {
        Bond {
            a: 0,
            b: None,
            axis,
            sign: 1.0,
            point,
            ext,
            area: ext[0] * ext[1],
            strength: 1.0,
            alive: true,
        }
    }

    #[test]
    fn a_column_under_its_weight_is_in_compression() {
        // Two 1 m cubes stacked on the ground, 1000 N each.
        let c = [Vector::new(0.0, 0.5, 0.0), Vector::new(0.0, 1.5, 0.0)];
        let bonds = [
            (0, None, 0, bond(1, Vector::ZERO, [1.0, 1.0])),
            (
                1,
                Some(0),
                1,
                bond(1, Vector::new(0.0, 1.0, 0.0), [1.0, 1.0]),
            ),
        ];
        let net = Network::new(&c, &bonds, false).unwrap();
        let out = net.solve(&[Vector::new(0.0, -1000.0, 0.0); 2], &[Vector::ZERO; 2]);
        assert!((out[0].axial + 2000.0).abs() < 1.0, "{:?}", out[0]);
        assert!((out[1].axial + 1000.0).abs() < 1.0, "{:?}", out[1]);
        assert!(out[0].shear < 1.0 && out[0].bending[0].abs() < 1.0);
    }

    #[test]
    fn a_wall_pushed_at_its_middle_bends_at_its_foot() {
        // A wall 1 m tall standing on the ground, 100 N sideways (x) at
        // its centre: 100 N of shear and 50 N·m about z at the foot.
        let c = [Vector::new(0.0, 0.5, 0.0)];
        let bonds = [(0, None, 0, bond(1, Vector::ZERO, [2.0, 0.2]))];
        let net = Network::new(&c, &bonds, false).unwrap();
        let out = net.solve(&[Vector::new(100.0, 0.0, 0.0)], &[Vector::ZERO]);
        assert!((out[0].shear - 100.0).abs() < 1.0, "{:?}", out[0]);
        // For the y-normal face the in-plane axes are z then x: the
        // moment about z is the first.
        assert!((out[0].bending[0].abs() - 50.0).abs() < 1.0, "{:?}", out[0]);
    }

    #[test]
    fn a_free_pair_pulled_apart_is_in_tension() {
        let c = [Vector::new(-0.5, 0.0, 0.0), Vector::new(0.5, 0.0, 0.0)];
        let mut b = bond(0, Vector::ZERO, [1.0, 1.0]);
        b.b = Some(1);
        let bonds = [(0, Some(0), 1, b)];
        let net = Network::new(&c, &bonds, true).unwrap();
        let out = net.solve(
            &[Vector::new(-500.0, 0.0, 0.0), Vector::new(500.0, 0.0, 0.0)],
            &[Vector::ZERO; 2],
        );
        assert!((out[0].axial - 500.0).abs() < 1.0, "{:?}", out[0]);
    }
}
