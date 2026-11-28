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
use stormwall_sim::parts::Part;

use crate::kitmesh::add_part;
use crate::sim::{Sim, SimSet};
use crate::terrain::{matte, FlatMesh};
use crate::townview::TownLights;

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
    lights: Res<TownLights>,
    mut buf: Local<FlatMesh>,
    mut lit: Local<FlatMesh>,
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
                lit.clear();
                for &p in c.parts {
                    let part = bodies.part(p);
                    let m = if part.glow { &mut *lit } else { &mut *buf };
                    part_mesh(m, part, Vec3::ZERO, Quat::IDENTITY);
                }
                let e = match old {
                    Some((e, _)) => {
                        let mesh = meshes.add(buf.mesh());
                        commands
                            .entity(e)
                            .despawn_related::<Children>()
                            .insert((Mesh3d(mesh), transform));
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
                if !lit.positions.is_empty() {
                    let glow = lights.material.clone();
                    let mesh = meshes.add(lit.mesh());
                    commands
                        .entity(e)
                        .with_child((Mesh3d(mesh), MeshMaterial3d(glow)));
                }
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

/// Adds a part at its pose in the assembly frame, then moved by `(t, r)`.
fn part_mesh(m: &mut FlatMesh, p: &Part, t: Vec3, r: Quat) {
    add_part(
        m,
        p,
        t + r * Vec3::from_array(p.pos),
        r * Quat::from_rotation_y(p.yaw),
    );
}
