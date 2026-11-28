//! Draws everything breakable: every part of every assembly at its rigid
//! body's pose (`stormwall_sim::bodies`), flat-shaded in its own colour.
//!
//! A cluster of parts (a standing house, a car, a boat, a roof that came
//! off whole) is one entity with one mesh in the assembly frame, moved by
//! its transform; the mesh is rebuilt only when the cluster loses parts.
//! Small loose pieces (one or two parts) are many and short-lived, so they
//! all go into one debris mesh rebuilt every frame in world space.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use stormwall_sim::parts::{Part, Shape};

use crate::palette::{hex, shade};
use crate::sim::{Sim, SimSet};
use crate::terrain::{matte, FlatMesh};

pub struct BodiesPlugin;

impl Plugin for BodiesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn)
            .add_systems(Update, draw.in_set(SimSet::View));
    }
}

/// Clusters this small are drawn in the shared debris mesh.
const LOOSE: usize = 2;

#[derive(Resource)]
struct View {
    material: Handle<StandardMaterial>,
    debris: Handle<Mesh>,
    debris_entity: Entity,
    /// The debris mesh had triangles last frame.
    debris_drawn: bool,
    /// Cluster id → (entity, mesh version drawn).
    drawn: HashMap<usize, (Entity, u32)>,
}

fn empty() -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let material = matte(&mut mats);
    let debris = meshes.add(empty());
    let debris_entity = commands
        .spawn((
            Mesh3d(debris.clone()),
            MeshMaterial3d(material.clone()),
            NoFrustumCulling,
            Visibility::Hidden,
        ))
        .id();
    commands.insert_resource(View {
        material,
        debris,
        debris_entity,
        debris_drawn: false,
        drawn: HashMap::new(),
    });
}

fn draw(
    mut commands: Commands,
    sim: Res<Sim>,
    mut view: ResMut<View>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut transforms: Query<&mut Transform>,
    mut visibility: Query<&mut Visibility>,
    mut buf: Local<FlatMesh>,
    mut loose: Local<FlatMesh>,
) {
    let bodies = &sim.game.bodies;
    loose.clear();
    let mut seen = Vec::new();
    for c in bodies.clusters() {
        let t = Vec3::from_array(c.translation);
        let r = Quat::from_array(c.rotation);
        if !c.standing && c.parts.len() <= LOOSE {
            for &p in c.parts {
                part_mesh(&mut loose, bodies.part(p), t, r);
            }
            continue;
        }
        seen.push(c.id);
        let transform = Transform::from_translation(t).with_rotation(r);
        match view.drawn.get(&c.id).copied() {
            Some((e, version)) if version == c.version => {
                if c.awake {
                    if let Ok(mut tr) = transforms.get_mut(e) {
                        *tr = transform;
                    }
                }
            }
            old => {
                buf.clear();
                for &p in c.parts {
                    part_mesh(&mut buf, bodies.part(p), Vec3::ZERO, Quat::IDENTITY);
                }
                let e = match old {
                    Some((e, _)) => {
                        let mesh = meshes.add(buf.mesh());
                        commands.entity(e).insert((Mesh3d(mesh), transform));
                        e
                    }
                    None => commands
                        .spawn((
                            Mesh3d(meshes.add(buf.mesh())),
                            MeshMaterial3d(view.material.clone()),
                            transform,
                        ))
                        .id(),
                };
                view.drawn.insert(c.id, (e, c.version));
            }
        }
    }
    // Clusters gone, or small enough now to be drawn as debris.
    let gone: Vec<usize> = view
        .drawn
        .keys()
        .copied()
        .filter(|id| !seen.contains(id))
        .collect();
    for id in gone {
        if let Some((e, _)) = view.drawn.remove(&id) {
            commands.entity(e).despawn();
        }
    }
    // An empty mesh is hidden rather than drawn.
    if let Ok(mut vis) = visibility.get_mut(view.debris_entity) {
        let want = if loose.positions.is_empty() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        if *vis != want {
            *vis = want;
        }
    }
    if !loose.positions.is_empty() || view.debris_drawn {
        if let Some(mut mesh) = meshes.get_mut(&view.debris) {
            loose.write(&mut mesh);
        }
    }
    view.debris_drawn = !loose.positions.is_empty();
}

/// Adds a part's shape, placed at its pose in the assembly frame and then
/// moved by `(t, r)`.
fn part_mesh(m: &mut FlatMesh, p: &Part, t: Vec3, r: Quat) {
    let local = Quat::from_rotation_y(p.yaw);
    let at = Vec3::from_array(p.pos);
    let place = |v: Vec3| t + r * (at + local * v);
    let col = hex(p.colour);
    let top = shade(col, 1.06);
    match p.shape {
        Shape::Box { half } => {
            let h = Vec3::from_array(half);
            let v = |x: f32, y: f32, z: f32| place(Vec3::new(x * h.x, y * h.y, z * h.z));
            let faces = [
                [(-1., -1., 1.), (1., -1., 1.), (1., 1., 1.), (-1., 1., 1.)],
                [
                    (1., -1., -1.),
                    (-1., -1., -1.),
                    (-1., 1., -1.),
                    (1., 1., -1.),
                ],
                [(1., -1., 1.), (1., -1., -1.), (1., 1., -1.), (1., 1., 1.)],
                [
                    (-1., -1., -1.),
                    (-1., -1., 1.),
                    (-1., 1., 1.),
                    (-1., 1., -1.),
                ],
                [(-1., 1., 1.), (1., 1., 1.), (1., 1., -1.), (-1., 1., -1.)],
                [
                    (-1., -1., -1.),
                    (1., -1., -1.),
                    (1., -1., 1.),
                    (-1., -1., 1.),
                ],
            ];
            for (k, f) in faces.iter().enumerate() {
                let q: Vec<Vec3> = f.iter().map(|&(x, y, z)| v(x, y, z)).collect();
                m.quad(q[0], q[1], q[2], q[3], if k == 4 { top } else { col });
            }
        }
        Shape::Wedge { w, h, l, apex } => {
            let tri = [(-0.5 * w, -0.5 * h), (0.5 * w, -0.5 * h), (apex, 0.5 * h)];
            prism(m, &tri, 0.5 * l, &place, col, top);
        }
        Shape::Hex { r: radius, h } => {
            let ring: Vec<(f32, f32)> = (0..6)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::TAU / 6.0;
                    (radius * a.cos(), radius * a.sin())
                })
                .collect();
            let lo: Vec<Vec3> = ring
                .iter()
                .map(|&(x, z)| place(Vec3::new(x, -0.5 * h, z)))
                .collect();
            let hi: Vec<Vec3> = ring
                .iter()
                .map(|&(x, z)| place(Vec3::new(x, 0.5 * h, z)))
                .collect();
            for k in 0..6 {
                let k2 = (k + 1) % 6;
                m.quad(lo[k], hi[k], hi[k2], lo[k2], col);
            }
            for k in 1..5 {
                m.tri(hi[0], hi[k + 1], hi[k], top);
                m.tri(lo[0], lo[k], lo[k + 1], col);
            }
        }
    }
}

/// A prism of a counter-clockwise profile in x-y (seen from +z) from
/// z = −half to z = half, through `place`.
fn prism(
    m: &mut FlatMesh,
    profile: &[(f32, f32)],
    half: f32,
    place: &dyn Fn(Vec3) -> Vec3,
    col: [f32; 4],
    top: [f32; 4],
) {
    let p = |k: usize, z: f32| place(Vec3::new(profile[k].0, profile[k].1, z));
    let n = profile.len();
    for k in 0..n {
        let k2 = (k + 1) % n;
        // Outward faces: the profile turns counter-clockwise seen from +z.
        let (a, b, c, d) = (p(k, half), p(k, -half), p(k2, -half), p(k2, half));
        let up = profile[k2].0 < profile[k].0;
        m.quad(a, b, c, d, if up { top } else { col });
    }
    for k in 1..n - 1 {
        m.tri(p(0, half), p(k, half), p(k + 1, half), col);
        m.tri(p(0, -half), p(k + 1, -half), p(k, -half), col);
    }
}
