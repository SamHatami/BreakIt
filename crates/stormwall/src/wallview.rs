//! Draws the walls as a modular kit that fits itself together: every tile
//! is a hub with an arm towards each neighbouring tile, so straight runs,
//! corners, T-joins and ends come out of the same pieces. Asymmetric walls
//! (the concrete wall's vertical sea face) turn their face to the sea on
//! every arm. Where two kinds meet, each runs its arm to the shared edge.
//!
//! A tile is drawn as far as it is built, darker and lower as it is
//! damaged, and as rubble once breached.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use stormwall_sim::noise;
use stormwall_sim::{Tile, WallKind};

use crate::palette::{hex, mix, shade};
use crate::shapes::{boulder, cuboid, post, prism};
use crate::sim::{Sim, SimSet};
use crate::terrain::{matte, FlatMesh};

pub struct WallViewPlugin;

impl Plugin for WallViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn)
            .add_systems(Update, redraw.in_set(SimSet::View));
    }
}

#[derive(Component)]
struct WallMesh;

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    commands.spawn((
        WallMesh,
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(matte(&mut mats)),
    ));
}

const CONCRETE: u32 = 0xC4C0B6;
const CONCRETE_TOP: u32 = 0xD9D5CB;
const BAG: u32 = 0xC9A66B;
const TIMBER: u32 = 0x8B5E34;
const PLANK: u32 = 0xA87943;
const STONE: u32 = 0x8E8A84;
const HAZARD: u32 = 0xE8B43A;

fn redraw(
    mut sim: ResMut<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    q: Single<&Mesh3d, With<WallMesh>>,
    mut buf: Local<FlatMesh>,
) {
    if !sim.walls_changed {
        return;
    }
    sim.walls_changed = false;
    let shore = &sim.game.shore;
    let g = shore.grid();
    buf.clear();
    let dx = g.dx as f32;
    for (c, tile) in shore.tiles.iter().enumerate() {
        let Some(tile) = tile else { continue };
        let (i, j) = (c % g.nx, c / g.nx);
        let (x, z) = g.centre(i, j);
        let centre = Vec3::new(x as f32, shore.ground[c] as f32, z as f32);
        // Arms towards the four neighbours that hold a standing tile.
        let mut arms = Vec::with_capacity(4);
        for (di, dj) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
            let (a, b) = (i as i32 + di, j as i32 + dj);
            if a < 0 || b < 0 || a >= g.nx as i32 || b >= g.nz as i32 {
                continue;
            }
            let n = g.c(a as usize, b as usize);
            if shore.tiles[n].is_some() {
                arms.push(Vec3::new(di as f32, 0.0, dj as f32));
            }
        }
        // Which way is the sea: down the ground.
        let ground = |di: i32, dj: i32| {
            let (a, b) = (
                (i as i32 + di).clamp(0, g.nx as i32 - 1),
                (j as i32 + dj).clamp(0, g.nz as i32 - 1),
            );
            shore.ground[g.c(a as usize, b as usize)]
        };
        let grad = Vec3::new(
            (ground(1, 0) - ground(-1, 0)) as f32,
            0.0,
            (ground(0, 1) - ground(0, -1)) as f32,
        );
        let sea = if grad.length() > 0.05 {
            -grad.normalize()
        } else {
            -Vec3::Z
        };
        match tile.guide {
            // Drawn along a line: one piece laid along it, as long as the
            // line runs through this cell, so slants and curves are smooth.
            Some((at, dir)) if !tile.state.breached() && tile.built > 0.0 => {
                let d = Vec3::new(dir[0] as f32, 0.0, dir[1] as f32);
                let span = dx / (d.x.abs() + d.z.abs()).max(1.0);
                let ground = shore.ground[c] as f32;
                let at = Vec3::new(at[0] as f32, ground, at[1] as f32);
                let h = tile.kind.spec().height as f32 * tile.built as f32;
                piece(
                    &mut buf,
                    tile.kind,
                    at,
                    d,
                    sea,
                    0.5 * span + 0.12,
                    h,
                    tile.state.health,
                    tile.built as f32,
                    c as u32,
                );
            }
            _ => draw_tile(&mut buf, tile, centre, &arms, sea, dx, c as u32),
        }
    }
    if let Some(mut mesh) = meshes.get_mut(&q.0) {
        buf.write(&mut mesh);
    }
}

/// Damage tint: a tile goes darker and dirtier as it loses health.
fn worn(c: [f32; 4], health: f64) -> [f32; 4] {
    let h = health.clamp(0.0, 1.0) as f32;
    mix(shade(c, 0.55), c, 0.25 + 0.75 * h)
}

fn draw_tile(
    m: &mut FlatMesh,
    tile: &Tile,
    centre: Vec3,
    arms: &[Vec3],
    sea: Vec3,
    dx: f32,
    seed: u32,
) {
    let spec = tile.kind.spec();
    let health = tile.state.health;
    if tile.state.breached() {
        rubble(
            m,
            tile.kind,
            centre,
            spec.height as f32 * spec.rubble as f32,
            dx,
            seed,
        );
        return;
    }
    let built = tile.built as f32;
    if built <= 0.0 {
        // Staked out: a marker line on the ground.
        cuboid(
            m,
            centre + Vec3::Y * 0.06,
            Vec3::new(0.25, 0.06, 0.25),
            Quat::IDENTITY,
            hex(HAZARD),
            hex(HAZARD),
        );
        return;
    }
    let h = spec.height as f32 * built;
    // The hub, then an arm to each neighbour (a lone tile is a short run
    // across the sea direction).
    let lone;
    let arms: &[Vec3] = if arms.is_empty() {
        lone = [sea.cross(Vec3::Y), -sea.cross(Vec3::Y)];
        &lone
    } else {
        arms
    };
    // Corner hubs need to fill the joint; a straight run needs none.
    let straight = arms.len() == 2 && arms[0].dot(arms[1]) < -0.9;
    for &arm in arms {
        piece(
            m,
            tile.kind,
            centre + arm * dx * 0.25,
            arm,
            sea,
            0.5 * dx * 0.5 + 0.02,
            h,
            health,
            built,
            seed ^ (arm.x as i32 + 2 * arm.z as i32 + 5) as u32,
        );
    }
    if !straight {
        hub(m, tile.kind, centre, sea, dx, h, health, seed);
    }
}

/// A run of wall centred on `at` along `dir` (unit, in the ground
/// plane), `half` long each way.
pub fn piece(
    m: &mut FlatMesh,
    kind: WallKind,
    at: Vec3,
    dir: Vec3,
    sea: Vec3,
    half: f32,
    h: f32,
    health: f64,
    built: f32,
    seed: u32,
) {
    let spec = kind.spec();
    // Orient so `across` points to the sea where that matters.
    let mut along = dir;
    let mut across = Vec3::Y.cross(along);
    if across.dot(sea) < 0.0 {
        along = -along;
        across = -across;
    }
    match kind {
        WallKind::Concrete => {
            let (b, cr) = (spec.base as f32 * 0.5, spec.crest as f32);
            // Vertical face to the sea, a batter to the land, a lip on top.
            let profile = [
                (-b, 0.0),
                (b * 0.6, 0.0),
                (b * 0.6, h),
                (b * 0.6 - cr, h),
                (-b + 0.3, h * 0.35),
            ];
            prism(
                m,
                at,
                along,
                across,
                half,
                &profile,
                worn(hex(CONCRETE), health),
                worn(hex(CONCRETE_TOP), health),
            );
            if built >= 1.0 {
                // Rail posts along the crest.
                let top = at + across * (b * 0.6 - 0.5 * cr) + Vec3::Y * h;
                cuboid(
                    m,
                    top + Vec3::Y * 0.5,
                    Vec3::new(0.06, 0.5, 0.06),
                    Quat::IDENTITY,
                    hex(HAZARD),
                    hex(HAZARD),
                );
                cuboid(
                    m,
                    top + Vec3::Y * 0.95,
                    Vec3::new(0.05, 0.05, 0.05) + along.abs() * half,
                    Quat::IDENTITY,
                    hex(HAZARD),
                    hex(HAZARD),
                );
            }
        }
        WallKind::Sandbags => {
            let rows = (3.0 * built).ceil() as i32;
            for r in 0..rows {
                let w = spec.base as f32 * 0.5 * (1.0 - 0.28 * r as f32);
                let y = spec.height as f32 / 3.0 * (r as f32 + 0.5);
                for k in 0..2 {
                    let s = (k as f32 - 0.5) * half + if r % 2 == 1 { 0.3 } else { 0.0 };
                    let jit = noise::unit(seed as i32 + r * 7, k, 3) as f32;
                    let col = worn(shade(hex(BAG), 0.9 + 0.2 * jit), health);
                    let rot = Quat::from_rotation_arc(Vec3::X, along)
                        * Quat::from_rotation_y(0.08 * (jit - 0.5));
                    cuboid(
                        m,
                        at + along * s + Vec3::Y * y,
                        Vec3::new(half * 0.52, spec.height as f32 / 6.5, w),
                        rot,
                        col,
                        shade(col, 1.08),
                    );
                }
            }
        }
        WallKind::Palisade => {
            let n = 2;
            for k in 0..n {
                let s = (k as f32 + 0.5) / n as f32 * 2.0 * half - half;
                let jit = noise::unit(seed as i32, k, 9) as f32;
                post(
                    m,
                    at + along * s,
                    h * (0.94 + 0.06 * jit),
                    0.2,
                    worn(hex(TIMBER), health),
                    worn(shade(hex(TIMBER), 0.8), health),
                );
            }
            // Planks on the sea face.
            for y in [0.35, 0.65, 0.9] {
                if y <= built {
                    cuboid(
                        m,
                        at + across * 0.22 + Vec3::Y * h * y.min(1.0) * 0.95,
                        Vec3::new(half, 0.14, 0.05),
                        Quat::from_rotation_arc(Vec3::X, along),
                        worn(hex(PLANK), health),
                        worn(hex(PLANK), health),
                    );
                }
            }
        }
        WallKind::Rock => {
            let count = (4.0 * built).ceil() as i32;
            for k in 0..count {
                let u = noise::unit(seed as i32, k, 11) as f32;
                let v = noise::unit(seed as i32, k, 12) as f32;
                let layer = k as f32 / 4.0;
                let r = (1.6 - 0.6 * layer) * (0.85 + 0.3 * u);
                let off = along * (v - 0.5) * half * 1.4
                    + across * ((u - 0.5) * spec.base as f32 * 0.5 * (1.0 - layer));
                let col = worn(shade(hex(STONE), 0.85 + 0.3 * v), health);
                boulder(
                    m,
                    at + off + Vec3::Y * (r * 0.5 + layer * spec.height as f32 * 0.7),
                    r,
                    seed.wrapping_add(k as u32 * 101),
                    col,
                );
            }
        }
    }
}

/// Fills a corner or a joint.
fn hub(
    m: &mut FlatMesh,
    kind: WallKind,
    centre: Vec3,
    sea: Vec3,
    dx: f32,
    h: f32,
    health: f64,
    seed: u32,
) {
    let spec = kind.spec();
    match kind {
        WallKind::Concrete => {
            let s = 0.5 * spec.base as f32 * 0.8;
            cuboid(
                m,
                centre + Vec3::Y * h * 0.5,
                Vec3::new(s, h * 0.5, s),
                Quat::IDENTITY,
                worn(hex(CONCRETE), health),
                worn(hex(CONCRETE_TOP), health),
            );
        }
        WallKind::Sandbags => {
            cuboid(
                m,
                centre + Vec3::Y * h * 0.4,
                Vec3::new(dx * 0.35, h * 0.4, dx * 0.35),
                Quat::IDENTITY,
                worn(hex(BAG), health),
                worn(hex(BAG), health),
            );
        }
        WallKind::Palisade => {
            post(
                m,
                centre,
                h,
                0.24,
                worn(hex(TIMBER), health),
                worn(shade(hex(TIMBER), 0.8), health),
            );
        }
        WallKind::Rock => {
            boulder(
                m,
                centre + Vec3::Y * h * 0.4 - sea * 0.3,
                1.7,
                seed ^ 0xBEEF,
                worn(hex(STONE), health),
            );
        }
    }
}

fn rubble(m: &mut FlatMesh, kind: WallKind, centre: Vec3, h: f32, dx: f32, seed: u32) {
    let col = match kind {
        WallKind::Concrete => hex(CONCRETE),
        WallKind::Sandbags => hex(BAG),
        WallKind::Palisade => hex(TIMBER),
        WallKind::Rock => hex(STONE),
    };
    for k in 0..4 {
        let u = noise::unit(seed as i32, k, 21) as f32 - 0.5;
        let v = noise::unit(seed as i32, k, 22) as f32 - 0.5;
        let p = centre + Vec3::new(u * dx, 0.0, v * dx);
        match kind {
            WallKind::Palisade => cuboid(
                m,
                p + Vec3::Y * 0.2,
                Vec3::new(1.4, 0.15, 0.15),
                Quat::from_rotation_y(u * 3.0),
                shade(col, 0.7),
                col,
            ),
            _ => boulder(
                m,
                p + Vec3::Y * (h * 0.4),
                0.5 + h * 0.5,
                seed.wrapping_add(k as u32),
                shade(col, 0.75),
            ),
        }
    }
}
