//! The land: low-poly, flat-shaded ground over the play area at the water
//! grid's resolution, and coarser land around it out to the hills.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use stormwall_sim::noise;
use stormwall_sim::Ground;

use crate::palette::{hex, mix, shade, GRASS, GRASS_DARK, ROCK, ROCK_DARK, SAND, SEABED, WET_SAND};
use crate::sim::Sim;

pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_terrain);
    }
}

/// Collects flat-shaded triangles with one colour each.
#[derive(Default)]
pub struct FlatMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 4]>,
}

impl FlatMesh {
    /// Adds a triangle (counter-clockwise seen from its front).
    pub fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, color: [f32; 4]) {
        let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
        for p in [a, b, c] {
            self.positions.push(p.to_array());
            self.normals.push(n.to_array());
            self.colors.push(color);
        }
    }

    /// Adds a quad `a b c d` (counter-clockwise) as two triangles.
    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: [f32; 4]) {
        self.tri(a, b, c, color);
        self.tri(a, c, d, color);
    }

    /// Clears it for reuse.
    pub fn clear(&mut self) {
        self.positions.clear();
        self.normals.clear();
        self.colors.clear();
    }

    /// Writes it into `mesh`, replacing what was there.
    pub fn write(&self, mesh: &mut Mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colors.clone());
        mesh.insert_indices(Indices::U32((0..self.positions.len() as u32).collect()));
    }

    /// A new mesh from it.
    pub fn mesh(&self) -> Mesh {
        let mut m = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        self.write(&mut m);
        m
    }
}

/// A material that shows vertex colours, matte.
pub fn matte(mats: &mut Assets<StandardMaterial>) -> Handle<StandardMaterial> {
    mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.92,
        reflectance: 0.2,
        ..default()
    })
}

fn ground_colour(kind: Ground, y: f32, slope: f32, jitter: f32) -> [f32; 4] {
    let c = if y < -0.2 {
        mix(hex(WET_SAND), hex(SEABED), (-y / 4.0).min(1.0))
    } else {
        match kind {
            Ground::Sand => {
                if y < 0.6 {
                    mix(hex(WET_SAND), hex(SAND), y / 0.6)
                } else {
                    hex(SAND)
                }
            }
            Ground::Grass => {
                if slope > 0.9 {
                    hex(ROCK)
                } else {
                    mix(hex(GRASS), hex(GRASS_DARK), 0.5 + 0.5 * jitter)
                }
            }
            Ground::Rock => {
                if slope < 0.35 && y > 6.0 {
                    mix(hex(GRASS_DARK), hex(GRASS), 0.5 + 0.5 * jitter)
                } else {
                    mix(hex(ROCK), hex(ROCK_DARK), 0.5 + 0.5 * jitter)
                }
            }
        }
    };
    shade(c, 1.0 + 0.06 * jitter)
}

fn spawn_terrain(
    mut commands: Commands,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let shore = &sim.game.shore;
    let coast = &shore.coast;
    let g = shore.grid();
    let material = matte(&mut mats);
    let seed = coast.seed;

    // The play area: one vertex per cell corner, the mean of the cells
    // around it, so the land meets the water exactly.
    let (vx, vz) = (g.nx + 1, g.nz + 1);
    let mut h = vec![0.0f32; vx * vz];
    for b in 0..vz {
        for a in 0..vx {
            let (mut s, mut n) = (0.0, 0.0);
            for (i, j) in [
                (a.wrapping_sub(1), b.wrapping_sub(1)),
                (a, b.wrapping_sub(1)),
                (a.wrapping_sub(1), b),
                (a, b),
            ] {
                if i < g.nx && j < g.nz {
                    s += shore.ground[g.c(i, j)];
                    n += 1.0;
                }
            }
            h[b * vx + a] = (s / n) as f32;
        }
    }
    let at = |a: usize, b: usize| {
        Vec3::new(
            (g.x0 + a as f64 * g.dx) as f32,
            h[b * vx + a],
            (g.z0 + b as f64 * g.dx) as f32,
        )
    };
    let mut near = FlatMesh::default();
    for b in 0..vz - 1 {
        for a in 0..vx - 1 {
            let (p00, p10, p01, p11) = (at(a, b), at(a + 1, b), at(a, b + 1), at(a + 1, b + 1));
            let c = g.c(a, b);
            let kind = shore.ground_kind[c];
            // Alternate the split for a less regular look.
            let flip = noise::hash(a as i32, b as i32, seed) & 1 == 0;
            let tris = if flip {
                [(p00, p01, p11), (p00, p11, p10)]
            } else {
                [(p00, p01, p10), (p10, p01, p11)]
            };
            for (k, (p, q, r)) in tris.into_iter().enumerate() {
                let n = (q - p).cross(r - p).normalize_or(Vec3::Y);
                let slope = (1.0 - n.y * n.y).sqrt() / n.y.max(0.05);
                let j = noise::unit(a as i32 * 2 + k as i32, b as i32, seed) as f32 * 2.0 - 1.0;
                let y = (p.y + q.y + r.y) / 3.0;
                near.tri(p, q, r, ground_colour(kind, y, slope, j));
            }
        }
    }
    commands.spawn((
        Mesh3d(meshes.add(near.mesh())),
        MeshMaterial3d(material.clone()),
    ));

    // Around it: 16 m triangles out to the hills; under-sea parts are left
    // to the ocean.
    let step = 16.0f64;
    let (x0, x1, z0, z1) = (-2400.0, 2400.0, -600.0, 2600.0);
    let nx = ((x1 - x0) / step) as usize;
    let nz = ((z1 - z0) / step) as usize;
    let inner = |x: f64, z: f64| x > g.x0 && x < g.x1() && z > g.z0 && z < g.z1();
    let height = |x: f64, z: f64| {
        let y = coast.world_bed(x, z);
        // Tuck the seam under the play area's own land.
        if inner(x, z) {
            y - 1.5
        } else {
            y
        }
    };
    let mut far = FlatMesh::default();
    for j in 0..nz {
        for i in 0..nx {
            let xa = x0 + i as f64 * step;
            let za = z0 + j as f64 * step;
            let corners = [
                (xa, za),
                (xa + step, za),
                (xa + step, za + step),
                (xa, za + step),
            ];
            if corners.iter().all(|&(x, z)| inner(x, z)) {
                continue;
            }
            let ys: Vec<f64> = corners.iter().map(|&(x, z)| height(x, z)).collect();
            if ys.iter().all(|y| *y < -3.0) {
                continue;
            }
            let p: Vec<Vec3> = corners
                .iter()
                .zip(&ys)
                .map(|(&(x, z), &y)| Vec3::new(x as f32, y as f32, z as f32))
                .collect();
            for (k, (a, b, c)) in [(p[0], p[3], p[2]), (p[0], p[2], p[1])]
                .into_iter()
                .enumerate()
            {
                let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
                let slope = (1.0 - n.y * n.y).sqrt() / n.y.max(0.05);
                let jit =
                    noise::unit(i as i32 * 2 + k as i32, j as i32, seed ^ 77) as f32 * 2.0 - 1.0;
                let y = (a.y + b.y + c.y) / 3.0;
                let kind = if y < 2.0 {
                    Ground::Sand
                } else if y > 7.0 && slope > 0.5 {
                    Ground::Rock
                } else {
                    Ground::Grass
                };
                far.tri(a, b, c, ground_colour(kind, y, slope, jit));
            }
        }
    }
    commands.spawn((Mesh3d(meshes.add(far.mesh())), MeshMaterial3d(material)));
}
