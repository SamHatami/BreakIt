//! The sea: the simulated water over the play area as a faceted low-poly
//! surface coloured by depth, foam and breaking, and the open sea beyond
//! it out to the horizon, carrying the same waves.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use stormwall_sim::Phase;

use crate::palette::{hex, mix, DEEP, FOAM, MID, SHALLOW};
use crate::sim::{Sim, SimSet};
use crate::terrain::FlatMesh;

/// Depth below which a cell counts as dry for drawing, m.
const WET: f64 = 0.01;

pub struct SeaPlugin;

impl Plugin for SeaPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn)
            .add_systems(Update, (draw_water, draw_ocean).in_set(SimSet::View));
    }
}

#[derive(Component)]
struct WaterSurface;

#[derive(Component)]
struct OceanSurface;

/// The open sea's lattice: x and z of its columns and rows.
#[derive(Resource)]
struct OceanLattice {
    xs: Vec<f32>,
    zs: Vec<f32>,
    buf: FlatMesh,
}

#[derive(Resource, Default)]
struct WaterBuf {
    buf: FlatMesh,
    level: Vec<f32>,
    wet: Vec<bool>,
}

fn spawn(
    mut commands: Commands,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.25,
        reflectance: 0.45,
        ..default()
    });
    let empty = || {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
    };
    commands.spawn((
        WaterSurface,
        Mesh3d(meshes.add(empty())),
        MeshMaterial3d(mat.clone()),
        NoFrustumCulling,
    ));
    commands.spawn((
        OceanSurface,
        Mesh3d(meshes.add(empty())),
        MeshMaterial3d(mat),
        NoFrustumCulling,
    ));
    // Columns: every 5 m across the play area, growing outside it; rows
    // from the offshore edge growing out to the horizon.
    let g = sim.game.shore.grid();
    let mut xs = Vec::new();
    let mut x = g.x0 as f32;
    let mut step = 5.0f32;
    while x > -4000.0 {
        xs.push(x);
        step *= 1.07;
        x -= step;
    }
    xs.reverse();
    let mut x = g.x0 as f32 + 5.0;
    while x < g.x1() as f32 {
        xs.push(x);
        x += 5.0;
    }
    let mut x = g.x1() as f32;
    let mut step = 5.0f32;
    while x < 4000.0 {
        xs.push(x);
        step *= 1.07;
        x += step;
    }
    let mut zs = vec![40.0f32];
    let mut z = g.z0 as f32;
    // Rows between the shore beside the headlands and the offshore edge.
    let mut zz = 40.0f32;
    while zz > z + 10.0 {
        zz -= 10.0;
        zs.push(zz);
    }
    zs.push(z);
    let mut step = 4.0f32;
    while z > -4000.0 {
        step *= 1.06;
        z -= step;
        zs.push(z);
    }
    zs.reverse();
    commands.insert_resource(OceanLattice {
        xs,
        zs,
        buf: FlatMesh::default(),
    });
    commands.init_resource::<WaterBuf>();
}

fn water_colour(depth: f32, foam: f32, breaking: f32, speed: f32) -> [f32; 4] {
    let base = if depth < 2.0 {
        mix(hex(SHALLOW), hex(MID), depth / 2.0)
    } else {
        mix(hex(MID), hex(DEEP), ((depth - 2.0) / 9.0).min(1.0))
    };
    let white = (foam * 0.8 + breaking * 0.9 + (speed - 2.5).max(0.0) * 0.12).min(1.0);
    mix(base, hex(FOAM), white)
}

fn draw_water(
    sim: Res<Sim>,
    mut buf: ResMut<WaterBuf>,
    mut meshes: ResMut<Assets<Mesh>>,
    q: Single<&Mesh3d, With<WaterSurface>>,
) {
    let shore = &sim.game.shore;
    let s = &shore.water.solver;
    let g = s.grid;
    let (surface, depth, bed) = (s.surface(), s.depth(), s.bed());
    let foam = shore.water.foam();
    let brk = s.break_strength();
    let n = g.cells();
    let WaterBuf { buf, level, wet } = &mut *buf;
    level.clear();
    wet.clear();
    // Dry cells take the level of the water next to them, so the surface
    // runs flat into the shore and ends where it meets the ground.
    for c in 0..n {
        let w = depth[c] > WET;
        wet.push(w);
        level.push(if w {
            surface[c] as f32
        } else {
            bed[c] as f32 - 0.4
        });
    }
    for _ in 0..2 {
        let snapshot = level.clone();
        let was = wet.clone();
        for j in 0..g.nz {
            for i in 0..g.nx {
                let c = g.c(i, j);
                if was[c] {
                    continue;
                }
                let (mut sum, mut k) = (0.0, 0.0);
                for (di, dj) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (a, b) = (i as i32 + di, j as i32 + dj);
                    if a < 0 || b < 0 || a >= g.nx as i32 || b >= g.nz as i32 {
                        continue;
                    }
                    let m = g.c(a as usize, b as usize);
                    if was[m] {
                        sum += snapshot[m];
                        k += 1.0;
                    }
                }
                if k > 0.0 {
                    // Where the ground is higher the surface dips under it
                    // and the shoreline is where the two meet.
                    level[c] = sum / k;
                    wet[c] = true;
                }
            }
        }
    }
    // One vertex per cell centre; a quad between four centres.
    buf.clear();
    let p = |i: usize, j: usize| {
        let (x, z) = g.centre(i, j);
        Vec3::new(x as f32, level[g.c(i, j)], z as f32)
    };
    for j in 0..g.nz - 1 {
        for i in 0..g.nx - 1 {
            let cs = [g.c(i, j), g.c(i + 1, j), g.c(i, j + 1), g.c(i + 1, j + 1)];
            if cs.iter().all(|&c| depth[c] <= WET) {
                continue;
            }
            let mean = |f: &dyn Fn(usize) -> f32| cs.iter().map(|&c| f(c)).sum::<f32>() * 0.25;
            let d = mean(&|c| depth[c].max(0.0) as f32);
            let fo = mean(&|c| foam[c] as f32);
            let br = mean(&|c| brk[c].min(1.0) as f32);
            let sp = mean(&|c| {
                let (u, v) = s.cell_velocity(c % g.nx, c / g.nx);
                u.hypot(v) as f32
            });
            let col = water_colour(d, fo, br, sp);
            let (a, b, c, e) = (p(i, j), p(i + 1, j), p(i, j + 1), p(i + 1, j + 1));
            if (i + j) % 2 == 0 {
                buf.tri(a, c, e, col);
                buf.tri(a, e, b, col);
            } else {
                buf.tri(a, c, b, col);
                buf.tri(b, c, e, col);
            }
        }
    }
    if let Some(mut mesh) = meshes.get_mut(&q.0) {
        buf.write(&mut mesh);
    }
}

fn draw_ocean(
    sim: Res<Sim>,
    mut lat: ResMut<OceanLattice>,
    mut meshes: ResMut<Assets<Mesh>>,
    q: Single<&Mesh3d, With<OceanSurface>>,
) {
    let shore = &sim.game.shore;
    let g = shore.grid();
    let storm = match sim.game.phase {
        Phase::Storm { t } => Some((&sim.game.storm, t)),
        _ => None,
    };
    let z0 = g.z0 as f32;
    let OceanLattice { xs, zs, buf } = &mut *lat;
    // Level per row (the waves are crested along x).
    let rows: Vec<f32> = zs
        .iter()
        .map(|&z| {
            let ahead = (z0 - z).max(0.0) as f64;
            let fade = (1.0 - (ahead / 2500.0)).max(0.0) as f32;
            let y = shore.ocean_level(ahead, storm) as f32;
            shore.still_level as f32 + (y - shore.still_level as f32) * fade
        })
        .collect();
    let inside = |x: f32, z: f32| x > g.x0 as f32 + 0.1 && x < g.x1() as f32 - 0.1 && z > z0 + 0.1;
    buf.clear();
    for j in 0..zs.len() - 1 {
        for i in 0..xs.len() - 1 {
            let (xa, xb, za, zb) = (xs[i], xs[i + 1], zs[j], zs[j + 1]);
            if inside(xa, zb) && inside(xb, zb) && inside(0.5 * (xa + xb), 0.5 * (za + zb)) {
                continue;
            }
            // A little cross-wave wobble so the facets catch the light.
            let wob = |x: f32, z: f32| {
                0.12 * ((x * 0.07 + z * 0.05).sin() + (x * 0.031 - z * 0.06).cos())
            };
            let a = Vec3::new(xa, rows[j] + wob(xa, za), za);
            let b = Vec3::new(xb, rows[j] + wob(xb, za), za);
            let c = Vec3::new(xa, rows[j + 1] + wob(xa, zb), zb);
            let d = Vec3::new(xb, rows[j + 1] + wob(xb, zb), zb);
            let crest = ((rows[j + 1] - shore.still_level as f32) / 2.5).clamp(0.0, 1.0);
            let col = mix(hex(DEEP), hex(MID), 0.25 + 0.5 * crest);
            buf.tri(a, c, d, col);
            buf.tri(a, d, b, col);
        }
    }
    if let Some(mut mesh) = meshes.get_mut(&q.0) {
        buf.write(&mut mesh);
    }
}
