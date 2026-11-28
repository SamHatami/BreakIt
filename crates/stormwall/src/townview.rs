//! Draws the town: the streets laid on the land (asphalt, parking bays,
//! sidewalks, markings, the square and the quay) and every assembly of
//! [`stormwall_sim::Town::assemblies`] as a flat-shaded mesh made from
//! its parts. Vehicles follow [`stormwall_sim::Town::drive`], boats ride
//! the water.
//!
//! Each assembly is an entity with an [`AssemblyView`], so whoever takes
//! over a broken one (the rigid bodies) can find and hide it. Windows and
//! lamps share one material whose glow follows [`TownLights::level`].

use bevy::prelude::*;
use stormwall_sim::town::{PavedKind, Road, RoadClass, Source, VehicleKind, BAY};
use stormwall_sim::Shore;

use crate::kitmesh::add_assembly;
use crate::palette::hex;
use crate::sim::{Sim, SimSet};
use crate::terrain::{matte, FlatMesh};

pub struct TownViewPlugin;

impl Plugin for TownViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_town).add_systems(
            Update,
            (
                drive.in_set(SimSet::Step),
                (place, lights).in_set(SimSet::View),
            ),
        );
    }
}

/// Marks the entity that draws one assembly of the town.
#[derive(Component, Clone, Copy, Debug)]
pub struct AssemblyView {
    /// Index in `Town::assemblies()` (for whoever takes the assembly over).
    #[allow(dead_code)]
    pub index: usize,
    /// What it is.
    pub source: Source,
}

/// The light in the town's windows and lamps.
#[derive(Resource)]
pub struct TownLights {
    /// The material of every glowing part.
    pub material: Handle<StandardMaterial>,
    /// 0 by day, 1 at night.
    pub level: f32,
}

const ASPHALT: u32 = 0x565A61;
const BAY_ASPHALT: u32 = 0x666A70;
const SIDEWALK: u32 = 0xC2BCAE;
const PAINT: u32 = 0xEDEBE2;
const SQUARE: u32 = 0xD9CDB2;
const SQUARE_DARK: u32 = 0xC9BB9E;
const QUAY: u32 = 0xA7A49B;
const QUAY_DARK: u32 = 0x9A978E;

/// The drawn height of the land: the corners of the water cells, as
/// `terrain.rs` draws them.
struct Heights {
    x0: f32,
    z0: f32,
    dx: f32,
    vx: usize,
    vz: usize,
    h: Vec<f32>,
}

impl Heights {
    fn new(shore: &Shore) -> Self {
        let g = shore.grid();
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
        Self {
            x0: g.x0 as f32,
            z0: g.z0 as f32,
            dx: g.dx as f32,
            vx,
            vz,
            h,
        }
    }

    /// Height at `(x, z)`.
    fn at(&self, x: f32, z: f32) -> f32 {
        let fx = ((x - self.x0) / self.dx).clamp(0.0, self.vx as f32 - 1.001);
        let fz = ((z - self.z0) / self.dx).clamp(0.0, self.vz as f32 - 1.001);
        let (a, b) = (fx as usize, fz as usize);
        let (tx, tz) = (fx - a as f32, fz - b as f32);
        let v = |a: usize, b: usize| self.h[b * self.vx + a];
        let lo = v(a, b) + (v(a + 1, b) - v(a, b)) * tx;
        let hi = v(a, b + 1) + (v(a + 1, b + 1) - v(a, b + 1)) * tx;
        lo + (hi - lo) * tz
    }

    /// A point on the land, lifted.
    fn on(&self, p: Vec2, lift: f32) -> Vec3 {
        Vec3::new(p.x, self.at(p.x, p.y) + lift, p.y)
    }

    /// A flat quad laid on the land, facing up.
    fn quad(&self, m: &mut FlatMesh, q: [Vec2; 4], lift: f32, col: [f32; 4]) {
        let v = q.map(|p| self.on(p, lift));
        if (v[1] - v[0]).cross(v[2] - v[0]).y >= 0.0 {
            m.quad(v[0], v[1], v[2], v[3], col);
        } else {
            m.quad(v[0], v[3], v[2], v[1], col);
        }
    }
}

/// A road's centre line sampled every `step` metres from `from` to `to`
/// metres along (beyond its ends it runs straight on): points and the
/// unit vector to their right.
fn samples(road: &Road, from: f64, to: f64, step: f64) -> Vec<(Vec2, Vec2)> {
    let len = road.length();
    let n = ((to - from) / step).ceil().max(1.0) as usize;
    (0..=n)
        .map(|k| {
            let s = from + (to - from) * k as f64 / n as f64;
            let (p, t) = road.at(s);
            let over = s - s.clamp(0.0, len);
            let c = Vec2::new((p[0] + t.0 * over) as f32, (p[2] + t.1 * over) as f32);
            (c, Vec2::new(-t.1 as f32, t.0 as f32))
        })
        .collect()
}

/// A ribbon along `line` between the offsets `a` and `b` to its right,
/// leaving out the pieces for which `skip` is true.
fn ribbon(
    m: &mut FlatMesh,
    h: &Heights,
    line: &[(Vec2, Vec2)],
    (a, b): (f32, f32),
    lift: f32,
    col: [f32; 4],
    skip: impl Fn(Vec2) -> bool,
) {
    let across = ((b - a).abs() / 2.0).ceil().max(1.0) as usize;
    for w in line.windows(2) {
        for k in 0..across {
            let (u0, u1) = (
                a + (b - a) * k as f32 / across as f32,
                a + (b - a) * (k + 1) as f32 / across as f32,
            );
            let q = [
                w[0].0 + w[0].1 * u0,
                w[1].0 + w[1].1 * u0,
                w[1].0 + w[1].1 * u1,
                w[0].0 + w[0].1 * u1,
            ];
            if skip(0.25 * (q[0] + q[1] + q[2] + q[3])) {
                continue;
            }
            h.quad(m, q, lift, col);
        }
    }
}

fn streets(m: &mut FlatMesh, h: &Heights, sim: &Sim) {
    let town = &sim.game.town;
    let (asphalt, bay, walk, paint) = (hex(ASPHALT), hex(BAY_ASPHALT), hex(SIDEWALK), hex(PAINT));
    // The paved places lie lowest.
    for p in &town.paved {
        let (cols, inset) = match p.kind {
            PavedKind::Square => ([hex(SQUARE), hex(SQUARE_DARK)], 0.0),
            // The drawn quay wall leans in over the outer cell.
            PavedKind::Quay => ([hex(QUAY), hex(QUAY_DARK)], 1.6),
        };
        let half = (p.area.half.0 - inset, p.area.half.1 - inset);
        let (nx, nz) = (
            (2.0 * half.0 / 2.5).round().max(1.0) as usize,
            (2.0 * half.1 / 2.5).round().max(1.0) as usize,
        );
        let at = |i: usize, j: usize| {
            let (x, z) = p.area.world(
                -half.0 + 2.0 * half.0 * i as f64 / nx as f64,
                -half.1 + 2.0 * half.1 * j as f64 / nz as f64,
            );
            Vec2::new(x as f32, z as f32)
        };
        for j in 0..nz {
            for i in 0..nx {
                let col = cols[(i / 2 + j / 2) % 2];
                let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                h.quad(m, q, 0.09, col);
            }
        }
    }
    // Is `p` on the asphalt of a road other than `me`?
    let on_road = |me: usize, p: Vec2| {
        town.roads.iter().enumerate().any(|(i, r)| {
            if i == me {
                return false;
            }
            let (d, _, side) = r.nearest(p.x as f64, p.y as f64);
            d < r.half(side) - 0.05
        })
    };
    for (i, road) in town.roads.iter().enumerate() {
        let len = road.length();
        // Run on through the junctions at both ends, as far as the
        // widest road met there.
        let ext = |end: usize, walk: bool| -> f64 {
            town.junctions[road.ends[end]]
                .roads
                .iter()
                .filter(|r| **r != i)
                .map(|r| {
                    let o = &town.roads[*r];
                    let side = (o.half(0) < o.half(1)) as usize;
                    if walk {
                        o.reach(side)
                    } else {
                        o.half(side)
                    }
                })
                .fold(if walk { 0.0 } else { 3.0 }, f64::max)
        };
        let line = samples(road, -ext(0, false), len + ext(1, false), 1.25);
        let half = 0.5 * road.width as f32;
        // Cross streets lie a touch lower, so the through street wins
        // where they meet.
        let lift = if matches!(road.class, RoadClass::Cross | RoadClass::Quay) {
            0.13
        } else {
            0.15
        };
        ribbon(m, h, &line, (-half, half), lift, asphalt, |_| false);
        let wide = samples(road, -ext(0, true), len + ext(1, true), 1.25);
        let inner = samples(road, 0.0, len, 1.25);
        for (side, sign) in [(0usize, -1.0f32), (1, 1.0)] {
            let mut edge = half;
            if road.bays[side] {
                edge += BAY as f32;
                ribbon(
                    m,
                    h,
                    &inner,
                    (sign * half, sign * edge),
                    lift - 0.01,
                    bay,
                    |p| on_road(i, p),
                );
                // Bay lines.
                let mut s = 4.4;
                while s < len - 4.0 {
                    let (p, t) = road.at(s);
                    let c = Vec2::new(p[0] as f32, p[2] as f32);
                    let (t, n) = (
                        Vec2::new(t.0 as f32, t.1 as f32),
                        Vec2::new(-t.1 as f32, t.0 as f32) * sign,
                    );
                    let q = [
                        c + n * (half + 0.1) - t * 0.07,
                        c + n * (edge - 0.1) - t * 0.07,
                        c + n * (edge - 0.1) + t * 0.07,
                        c + n * (half + 0.1) + t * 0.07,
                    ];
                    if !on_road(i, 0.5 * (q[0] + q[2])) {
                        h.quad(m, q, lift + 0.02, paint);
                    }
                    s += 5.6;
                }
            }
            if road.walk > 0.0 {
                let outer = edge + road.walk as f32;
                ribbon(m, h, &wide, (sign * edge, sign * outer), 0.24, walk, |p| {
                    on_road(i, p)
                });
            }
        }
        // The dashed centre line and the crossings at both ends.
        let quad_at = |m: &mut FlatMesh, s: f64, off: f32, along: f32, across: f32| {
            let (p, t) = road.at(s);
            let c = Vec2::new(p[0] as f32, p[2] as f32);
            let t = Vec2::new(t.0 as f32, t.1 as f32);
            let n = Vec2::new(-t.y, t.x);
            let c = c + n * off;
            let q = [
                c - t * along - n * across,
                c + t * along - n * across,
                c + t * along + n * across,
                c - t * along + n * across,
            ];
            h.quad(m, q, lift + 0.025, paint);
        };
        let clear = [ext(0, true) + 0.5, ext(1, true) + 0.5];
        let zebra = road.class != RoadClass::Quay && len > 24.0;
        let mut s = clear[0] + if zebra { 5.0 } else { 1.5 };
        while s < len - clear[1] - if zebra { 5.0 } else { 1.5 } {
            quad_at(m, s, 0.0, 1.1, 0.07);
            s += 5.0;
        }
        if zebra {
            for (end, at) in [(0, clear[0] + 1.3), (1, len - clear[1] - 1.3)] {
                if town.junctions[road.ends[end]].roads.len() < 3 {
                    continue;
                }
                for k in 0..5 {
                    quad_at(m, at, -2.4 + 1.2 * k as f32, 1.0, 0.28);
                }
            }
        }
    }
}

fn spawn_town(
    mut commands: Commands,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let town = &sim.game.town;
    let material = matte(&mut mats);
    let glow = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.35,
        reflectance: 0.5,
        ..default()
    });
    commands.insert_resource(TownLights {
        material: glow.clone(),
        level: 0.0,
    });
    let heights = Heights::new(&sim.game.shore);
    let mut ground = FlatMesh::default();
    streets(&mut ground, &heights, &sim);
    commands.spawn((
        Mesh3d(meshes.add(ground.mesh())),
        MeshMaterial3d(material.clone()),
    ));
    let (mut solid, mut lit) = (FlatMesh::default(), FlatMesh::default());
    let sources = town.sources();
    for (index, a) in town.assemblies().iter().enumerate() {
        solid.clear();
        lit.clear();
        add_assembly(&mut solid, &mut lit, a);
        let mut e = commands.spawn((
            AssemblyView {
                index,
                source: sources[index],
            },
            Transform::from_translation(Vec3::from(a.origin))
                .with_rotation(Quat::from_rotation_y(a.yaw)),
            Visibility::default(),
            Mesh3d(meshes.add(solid.mesh())),
            MeshMaterial3d(material.clone()),
        ));
        if !lit.positions.is_empty() {
            e.with_child((Mesh3d(meshes.add(lit.mesh())), MeshMaterial3d(glow.clone())));
        }
    }
    info!(
        "town: {} buildings, {} vehicles, {} props, {} piers, {} roads",
        town.buildings.len(),
        town.vehicles.len(),
        town.props.len(),
        town.piers.len(),
        town.roads.len()
    );
}

/// The traffic drives on with the play clock.
fn drive(time: Res<Time>, mut sim: ResMut<Sim>) {
    let dt = time.delta_secs_f64().min(0.1) * sim.speed.min(1) as f64;
    sim.game.town.drive(dt);
}

/// Puts every assembly where the town has it: vehicles at their pose,
/// boats on the water, collapsed buildings flattened (until the rigid
/// bodies take them over).
fn place(sim: Res<Sim>, mut q: Query<(&AssemblyView, &mut Transform)>) {
    let town = &sim.game.town;
    let shore = &sim.game.shore;
    for (view, mut tf) in &mut q {
        match view.source {
            Source::Vehicle(i) => {
                let v = &town.vehicles[i];
                let mut y = v.pos[1];
                let mut rot = Quat::from_rotation_y(v.yaw as f32);
                if v.kind == VehicleKind::Boat {
                    let (x, z) = (v.pos[0], v.pos[2]);
                    if shore.depth_at(x, z) > 0.4 {
                        y = shore.surface_at(x, z);
                        // Rock a little with the slope of the water.
                        let roll = shore.surface_at(x + 1.5, z) - shore.surface_at(x - 1.5, z);
                        let pitch = shore.surface_at(x, z + 2.5) - shore.surface_at(x, z - 2.5);
                        rot = Quat::from_rotation_z((roll / 3.0).clamp(-0.5, 0.5) as f32)
                            * Quat::from_rotation_x((-pitch / 5.0).clamp(-0.5, 0.5) as f32)
                            * rot;
                    }
                }
                let at = Vec3::new(v.pos[0] as f32, y as f32, v.pos[2] as f32);
                if tf.translation != at || tf.rotation != rot {
                    tf.translation = at;
                    tf.rotation = rot;
                }
            }
            Source::Building(i) => {
                let flat = if town.buildings[i].collapsed() {
                    0.12
                } else {
                    1.0
                };
                if tf.scale.y != flat {
                    tf.scale.y = flat;
                }
            }
            Source::Prop(i) => {
                let down = town.props[i].down;
                let want = if down { 0.2 } else { 1.0 };
                if tf.scale.y != want {
                    tf.scale.y = want;
                }
            }
            Source::Pier(_) => {}
        }
    }
}

/// Follows [`TownLights::level`] with the glow of the windows.
fn lights(lights: Res<TownLights>, mut mats: ResMut<Assets<StandardMaterial>>) {
    if !lights.is_changed() {
        return;
    }
    if let Some(mut m) = mats.get_mut(&lights.material) {
        let k = 900.0 * lights.level.clamp(0.0, 1.0);
        m.emissive = LinearRgba::rgb(1.0 * k, 0.78 * k, 0.42 * k);
    }
}
