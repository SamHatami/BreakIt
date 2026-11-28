//! What the water does to a part: buoyancy from the volume under the
//! surface, the push of the surface slope (Froude–Krylov), quadratic drag
//! against the water's velocity, and a little linear damping so floating
//! things settle.
//!
//! Every part carries a few sample points over its volume (a small grid
//! over its box, each with its share of the volume and the size of its
//! cell). At each sample the water's surface, slope and velocity are read
//! from the solver, interpolated between the wet cells around it.

use breakit_water::Grid;
use rapier3d::math::{Pose, Vector};

use crate::parts::Shape;
use crate::shore::Shore;
use crate::walls::{G, RHO_SEA};

/// Drag coefficient of a part against the water.
pub const CD: f32 = 1.2;
/// Linear damping per unit of displaced mass, 1/s (settles floats).
pub const LINEAR_DAMPING: f32 = 0.8;
/// Steepest surface slope used for the Froude–Krylov push (a bore front
/// is a step the solver smears over a cell).
const MAX_SLOPE: f64 = 0.6;
/// Depth below which a cell counts as dry, m.
const WET: f64 = 0.01;

/// One sample of a part's volume, in the part's frame.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// Centre, m.
    pub at: Vector,
    /// Volume it stands for, m³.
    pub volume: f32,
    /// Size of its cell along the part's x, y, z, m.
    pub size: Vector,
}

/// Samples over a shape's volume, their volumes summing to the shape's.
pub fn samples(shape: &Shape) -> Vec<Sample> {
    let (ext, inside): (Vector, Box<dyn Fn(f32, f32, f32) -> bool>) = match *shape {
        Shape::Box { half } => (
            Vector::new(2.0 * half[0], 2.0 * half[1], 2.0 * half[2]),
            Box::new(|_, _, _| true),
        ),
        Shape::Wedge { w, h, l, apex } => (
            Vector::new(w, h, l),
            Box::new(move |x, y, _| {
                // Inside the triangle (−w/2, −h/2), (w/2, −h/2), (apex, h/2).
                let t = (y + 0.5 * h) / h;
                let left = -0.5 * w + t * (apex + 0.5 * w);
                let right = 0.5 * w + t * (apex - 0.5 * w);
                x >= left && x <= right
            }),
        ),
        Shape::Hex { r, h } => (
            Vector::new(2.0 * r, h, 2.0 * r),
            Box::new(move |x, _, z| x * x + z * z <= r * r),
        ),
    };
    let count = |s: f32, horizontal: bool| {
        let n = (s / 1.5).ceil().clamp(1.0, 4.0) as usize;
        if horizontal && s > 0.8 {
            n.max(2)
        } else {
            n
        }
    };
    let mut n = [count(ext.x, true), count(ext.y, false), count(ext.z, true)];
    if !matches!(shape, Shape::Box { .. }) {
        n[0] = n[0].max(3);
        n[1] = n[1].max(2);
    }
    let cell = Vector::new(
        ext.x / n[0] as f32,
        ext.y / n[1] as f32,
        ext.z / n[2] as f32,
    );
    let mut out = Vec::new();
    for a in 0..n[0] {
        for b in 0..n[1] {
            for c in 0..n[2] {
                let p = Vector::new(
                    -0.5 * ext.x + (a as f32 + 0.5) * cell.x,
                    -0.5 * ext.y + (b as f32 + 0.5) * cell.y,
                    -0.5 * ext.z + (c as f32 + 0.5) * cell.z,
                );
                if inside(p.x, p.y, p.z) {
                    out.push(Sample {
                        at: p,
                        volume: 1.0,
                        size: cell,
                    });
                }
            }
        }
    }
    if out.is_empty() {
        out.push(Sample {
            at: Vector::ZERO,
            volume: 1.0,
            size: cell,
        });
    }
    let each = shape.volume() / out.len() as f32;
    for s in &mut out {
        s.volume = each;
    }
    out
}

/// The water at a point.
#[derive(Clone, Copy, Debug, Default)]
pub struct Local {
    /// Surface, absolute y, m.
    pub surface: f32,
    /// Velocity (x, z), m/s.
    pub velocity: [f32; 2],
    /// Surface slope (∂η/∂x, ∂η/∂z).
    pub slope: [f32; 2],
}

/// Reads the water of a shore at any point.
pub struct WaterView<'a> {
    grid: Grid,
    surface: &'a [f64],
    depth: &'a [f64],
    shore: &'a Shore,
}

impl<'a> WaterView<'a> {
    /// A view of the water now.
    pub fn new(shore: &'a Shore) -> Self {
        let s = &shore.water.solver;
        Self {
            grid: s.grid,
            surface: s.surface(),
            depth: s.depth(),
            shore,
        }
    }

    /// The water at `(x, z)`, or `None` where dry or off the grid.
    pub fn at(&self, x: f32, z: f32) -> Option<Local> {
        let g = &self.grid;
        let fx = (x as f64 - g.x0) / g.dx - 0.5;
        let fz = (z as f64 - g.z0) / g.dx - 0.5;
        if fx < -0.5 || fz < -0.5 || fx > g.nx as f64 - 0.5 || fz > g.nz as f64 - 0.5 {
            return None;
        }
        let i0 = fx.floor().clamp(0.0, (g.nx - 1) as f64) as usize;
        let j0 = fz.floor().clamp(0.0, (g.nz - 1) as f64) as usize;
        let i1 = (i0 + 1).min(g.nx - 1);
        let j1 = (j0 + 1).min(g.nz - 1);
        let tx = (fx - i0 as f64).clamp(0.0, 1.0);
        let tz = (fz - j0 as f64).clamp(0.0, 1.0);
        let corners = [
            (i0, j0, (1.0 - tx) * (1.0 - tz)),
            (i1, j0, tx * (1.0 - tz)),
            (i0, j1, (1.0 - tx) * tz),
            (i1, j1, tx * tz),
        ];
        let (mut wsum, mut eta, mut u, mut v) = (0.0, 0.0, 0.0, 0.0);
        let mut wet = [false; 4];
        let mut level = [0.0f64; 4];
        for (k, &(i, j, w)) in corners.iter().enumerate() {
            let c = g.c(i, j);
            level[k] = self.surface[c];
            if self.depth[c] > WET {
                wet[k] = true;
                wsum += w;
                eta += w * self.surface[c];
                let (cu, cv) = self.shore.water.solver.cell_velocity(i, j);
                u += w * cu;
                v += w * cv;
            }
        }
        if wsum < 0.05 {
            return None;
        }
        eta /= wsum;
        // Slope from the pairs of wet cells only.
        let pair =
            |a: usize, b: usize| -> Option<f64> { (wet[a] && wet[b]).then(|| level[b] - level[a]) };
        let sx = [(pair(0, 1), 1.0 - tz), (pair(2, 3), tz)];
        let sz = [(pair(0, 2), 1.0 - tx), (pair(1, 3), tx)];
        let mean = |s: [(Option<f64>, f64); 2]| {
            let (mut n, mut w) = (0.0, 0.0);
            for (d, k) in s.into_iter() {
                if let Some(d) = d {
                    n += d * k;
                    w += k;
                }
            }
            if w > 1e-6 && i0 != i1 {
                (n / w / g.dx).clamp(-MAX_SLOPE, MAX_SLOPE)
            } else {
                0.0
            }
        };
        Some(Local {
            surface: eta as f32,
            velocity: [(u / wsum) as f32, (v / wsum) as f32],
            slope: [mean(sx) as f32, mean(sz) as f32],
        })
    }
}

/// The water's force on one part at pose `pose` (the part's own frame in
/// the world), moving with `velocity_at` (world point → its velocity).
/// Calls `apply(force, point)` per wet sample. Returns the submerged
/// volume, m³.
pub fn part_forces(
    water: &WaterView,
    pose: &Pose,
    samples: &[Sample],
    velocity_at: impl Fn(Vector) -> Vector,
    damping: bool,
    mut apply: impl FnMut(Vector, Vector),
) -> f32 {
    let rho = RHO_SEA as f32;
    let g = G as f32;
    let axes = [
        pose.rotation * Vector::X,
        pose.rotation * Vector::Y,
        pose.rotation * Vector::Z,
    ];
    let mut submerged = 0.0;
    for s in samples {
        let p = pose.transform_point(s.at);
        let Some(w) = water.at(p.x, p.z) else {
            continue;
        };
        // Vertical span of the sample's cell as turned.
        let span =
            axes[0].y.abs() * s.size.x + axes[1].y.abs() * s.size.y + axes[2].y.abs() * s.size.z;
        let bottom = p.y - 0.5 * span;
        let f = ((w.surface - bottom) / span.max(1e-3)).clamp(0.0, 1.0);
        if f <= 0.0 {
            continue;
        }
        let vol = s.volume * f;
        submerged += vol;
        let mut force = Vector::new(0.0, rho * g * vol, 0.0);
        // The surface slope pushes from high water to low.
        force.x -= rho * g * vol * w.slope[0];
        force.z -= rho * g * vol * w.slope[1];
        let rel = Vector::new(w.velocity[0], 0.0, w.velocity[1]) - velocity_at(p);
        let speed = rel.length();
        if speed > 1e-4 {
            let d = rel / speed;
            let area = d.dot(axes[0]).abs() * s.size.y * s.size.z
                + d.dot(axes[1]).abs() * s.size.x * s.size.z
                + d.dot(axes[2]).abs() * s.size.x * s.size.y;
            force += 0.5 * rho * CD * area * f * speed * rel;
        }
        if damping {
            force += rho * vol * LINEAR_DAMPING * rel;
        }
        apply(force, p);
    }
    submerged
}
