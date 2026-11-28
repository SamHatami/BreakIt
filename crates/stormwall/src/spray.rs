//! Spray: the droplets the water simulation throws from breaking crests,
//! and the plumes that go up where a wave slams into a wall. Drawn as
//! small white low-poly bits, all in one mesh.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use stormwall_sim::noise::Rng;

use crate::palette::{hex, mix, FOAM};
use crate::sim::{Sim, SimSet};
use crate::terrain::FlatMesh;

pub struct SprayPlugin;

impl Plugin for SprayPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Plumes {
            bits: Vec::new(),
            last_push: Vec::new(),
            rng: Rng::new(99),
        })
        .add_systems(Startup, spawn)
        .add_systems(Update, (emit, draw).chain().in_set(SimSet::View));
    }
}

/// Most plume bits alive at once.
const MAX_BITS: usize = 5000;

struct Bit {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    size: f32,
}

#[derive(Resource)]
struct Plumes {
    bits: Vec<Bit>,
    last_push: Vec<f32>,
    rng: Rng,
}

#[derive(Component)]
struct SprayMesh;

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        emissive: LinearRgba::rgb(0.25, 0.28, 0.3),
        perceptual_roughness: 0.6,
        ..default()
    });
    commands.spawn((
        SprayMesh,
        Mesh3d(meshes.add(Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        ))),
        MeshMaterial3d(mat),
        NoFrustumCulling,
    ));
}

fn emit(time: Res<Time>, sim: Res<Sim>, mut p: ResMut<Plumes>) {
    let dt = time.delta_secs().min(0.1) * sim.speed.max(1) as f32;
    let shore = &sim.game.shore;
    let g = shore.grid();
    let Plumes {
        bits,
        last_push,
        rng,
    } = &mut *p;
    last_push.resize(g.cells(), 0.0);
    // A wave slamming into a wall: the push jumps; the bigger the jump,
    // the higher the plume.
    for (c, t) in shore.tiles.iter().enumerate() {
        let Some(t) = t else {
            last_push[c] = 0.0;
            continue;
        };
        let push = t.load.push() as f32;
        let jump = push - last_push[c];
        last_push[c] = push;
        if t.state.breached() || jump < 3.0e3 || bits.len() >= MAX_BITS {
            continue;
        }
        let (x, z) = g.centre(c % g.nx, c / g.nx);
        let top = shore.bed_with_walls(c) as f32;
        let dir =
            Vec3::new(t.load.force[0] as f32, 0.0, t.load.force[1] as f32).normalize_or(Vec3::Z);
        let up = (5.0 + jump / 6.0e3).min(19.0);
        let n = ((jump / 3.0e3) as usize).min(40);
        for _ in 0..n {
            let spread = Vec3::new(
                rng.range(-1.0, 1.0) as f32,
                0.0,
                rng.range(-1.0, 1.0) as f32,
            );
            bits.push(Bit {
                pos: Vec3::new(x as f32, top, z as f32) - dir * 0.8 + spread * 1.2,
                vel: Vec3::Y * up * rng.range(0.55, 1.0) as f32
                    + dir * rng.range(0.5, 3.0) as f32
                    + spread * 2.5,
                age: 0.0,
                life: rng.range(1.2, 2.6) as f32,
                size: rng.range(0.25, 0.7) as f32,
            });
        }
    }
    // Fly, fall, fade; wind pushes them inland in a storm.
    let wind = match sim.game.phase {
        stormwall_sim::Phase::Storm { t } => {
            (sim.game.storm.wind * sim.game.storm.envelope(t)) as f32
        }
        _ => 0.0,
    };
    let wind_v = Vec3::new(0.25, 0.0, 1.0).normalize() * wind * 0.35;
    for b in bits.iter_mut() {
        b.age += dt;
        b.vel.y -= 9.81 * dt;
        b.vel += (wind_v - b.vel) * (0.6 * dt);
        b.pos += b.vel * dt;
    }
    bits.retain(|b| b.age < b.life && b.pos.y > -5.0);
}

fn tetra(m: &mut FlatMesh, c: Vec3, r: f32, col: [f32; 4]) {
    let a = c + Vec3::new(0.0, r, 0.0);
    let b = c + Vec3::new(r * 0.94, -r * 0.33, 0.0);
    let d = c + Vec3::new(-r * 0.47, -r * 0.33, r * 0.82);
    let e = c + Vec3::new(-r * 0.47, -r * 0.33, -r * 0.82);
    m.tri(a, d, b, col);
    m.tri(a, e, d, col);
    m.tri(a, b, e, col);
    m.tri(b, d, e, col);
}

fn draw(
    sim: Res<Sim>,
    p: Res<Plumes>,
    mut meshes: ResMut<Assets<Mesh>>,
    q: Single<&Mesh3d, With<SprayMesh>>,
    mut buf: Local<FlatMesh>,
) {
    buf.clear();
    let white = hex(FOAM);
    let grey = mix(white, hex(0x9FB8C0), 0.5);
    for b in &p.bits {
        let k = 1.0 - (b.age / b.life);
        tetra(
            &mut buf,
            b.pos,
            b.size * (0.4 + 0.6 * k),
            mix(grey, white, k),
        );
    }
    for d in sim.game.shore.water.droplets() {
        let k = 1.0 - d.age / d.life.max(1e-3);
        tetra(
            &mut buf,
            Vec3::from_array(d.position),
            (d.size * 3.0).clamp(0.12, 0.5) * (0.4 + 0.6 * k),
            mix(grey, white, k),
        );
    }
    if let Some(mut mesh) = meshes.get_mut(&q.0) {
        buf.write(&mut mesh);
    }
}
