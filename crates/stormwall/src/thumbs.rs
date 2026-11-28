//! Thumbnails for the HUD: each wall kind, the tools and the materials are
//! rendered once from small scenes of the same low-poly pieces the game
//! uses, into images the build bar shows.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::RenderTarget;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use stormwall_sim::WallKind;

use crate::palette::hex;
use crate::shapes::{boulder, cuboid};
use crate::terrain::{matte, FlatMesh};
use crate::wallview::piece;

/// Render layer of the thumbnail scenes.
const LAYER: usize = 7;

/// What a thumbnail shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Thumb {
    /// A short run of this wall.
    Wall(WallKind),
    /// The repair tool.
    Repair,
    /// The demolish tool.
    Demolish,
    /// Sand bags.
    Sand,
    /// Timber.
    Timber,
    /// Stone.
    Stone,
    /// Concrete.
    Concrete,
}

impl Thumb {
    /// Every thumbnail.
    pub const ALL: [Thumb; 10] = [
        Thumb::Wall(WallKind::Sandbags),
        Thumb::Wall(WallKind::Palisade),
        Thumb::Wall(WallKind::Rock),
        Thumb::Wall(WallKind::Concrete),
        Thumb::Repair,
        Thumb::Demolish,
        Thumb::Sand,
        Thumb::Timber,
        Thumb::Stone,
        Thumb::Concrete,
    ];

    fn big(self) -> bool {
        matches!(self, Thumb::Wall(_) | Thumb::Repair | Thumb::Demolish)
    }
}

/// The rendered images.
#[derive(Resource, Default)]
pub struct Thumbs {
    images: Vec<(Thumb, Handle<Image>)>,
}

impl Thumbs {
    /// The image of `t`.
    pub fn get(&self, t: Thumb) -> Handle<Image> {
        self.images
            .iter()
            .find(|(k, _)| *k == t)
            .map(|(_, h)| h.clone())
            .unwrap_or_default()
    }
}

#[derive(Component)]
struct ThumbCamera(u32);

pub struct ThumbsPlugin;

impl Plugin for ThumbsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Thumbs>()
            .add_systems(PreStartup, setup)
            .add_systems(Update, retire);
    }
}

fn scene(t: Thumb) -> FlatMesh {
    let mut m = FlatMesh::default();
    let slab = |m: &mut FlatMesh, col: u32| {
        cuboid(
            m,
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(4.2, 0.25, 3.2),
            Quat::IDENTITY,
            hex(col),
            hex(col),
        );
    };
    match t {
        Thumb::Wall(kind) => {
            slab(&mut m, 0xE0C58C);
            let h = kind.spec().height as f32;
            for k in -1..=1 {
                piece(
                    &mut m,
                    kind,
                    Vec3::new(k as f32 * 2.5, 0.0, 0.0),
                    Vec3::X,
                    -Vec3::Z,
                    1.3,
                    h,
                    1.0,
                    1.0,
                    7 + k as u32,
                );
            }
        }
        Thumb::Repair => {
            slab(&mut m, 0xE0C58C);
            piece(
                &mut m,
                WallKind::Concrete,
                Vec3::ZERO,
                Vec3::X,
                -Vec3::Z,
                2.0,
                3.0,
                0.35,
                1.0,
                3,
            );
            let g = hex(0x4CC36A);
            cuboid(
                &mut m,
                Vec3::new(0.0, 4.6, 0.0),
                Vec3::new(1.4, 0.4, 0.4),
                Quat::IDENTITY,
                g,
                g,
            );
            cuboid(
                &mut m,
                Vec3::new(0.0, 4.6, 0.0),
                Vec3::new(0.4, 1.4, 0.4),
                Quat::IDENTITY,
                g,
                g,
            );
        }
        Thumb::Demolish => {
            slab(&mut m, 0xE0C58C);
            for k in 0..5 {
                boulder(
                    &mut m,
                    Vec3::new(-2.0 + k as f32, 0.4, (k % 2) as f32 - 0.5),
                    0.7,
                    40 + k,
                    hex(0xB9B4AA),
                );
            }
            let r = hex(0xE5533D);
            for a in [0.785f32, -0.785] {
                cuboid(
                    &mut m,
                    Vec3::new(0.0, 3.2, 0.0),
                    Vec3::new(1.8, 0.35, 0.35),
                    Quat::from_rotation_z(a),
                    r,
                    r,
                );
            }
        }
        Thumb::Sand => {
            let c = hex(0xC9A66B);
            for (x, y) in [(-1.0, 0.4), (1.0, 0.4), (0.0, 1.2)] {
                cuboid(
                    &mut m,
                    Vec3::new(x, y, 0.0),
                    Vec3::new(0.95, 0.4, 0.6),
                    Quat::from_rotation_y(0.1 * x),
                    c,
                    c,
                );
            }
        }
        Thumb::Timber => {
            let c = hex(0x9A6B3C);
            for (x, y) in [(-0.6, 0.35), (0.6, 0.35), (0.0, 1.0)] {
                cuboid(
                    &mut m,
                    Vec3::new(x, y, 0.0),
                    Vec3::new(0.32, 0.32, 1.6),
                    Quat::IDENTITY,
                    c,
                    hex(0xC89A62),
                );
            }
        }
        Thumb::Stone => {
            for (k, (x, y)) in [(-0.8, 0.5), (0.8, 0.5), (0.0, 1.3)]
                .into_iter()
                .enumerate()
            {
                boulder(
                    &mut m,
                    Vec3::new(x, y, 0.0),
                    0.8,
                    90 + k as u32,
                    hex(0x8E8A84),
                );
            }
        }
        Thumb::Concrete => {
            cuboid(
                &mut m,
                Vec3::new(0.0, 0.7, 0.0),
                Vec3::new(1.3, 0.7, 0.9),
                Quat::IDENTITY,
                hex(0xBDB9AF),
                hex(0xD9D5CB),
            );
        }
    }
    m
}

fn setup(
    mut commands: Commands,
    mut thumbs: ResMut<Thumbs>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = matte(&mut mats);
    let layer = RenderLayers::layer(LAYER);
    commands.spawn((
        DirectionalLight {
            illuminance: 9000.0,
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::YXZ, -0.6, -0.9, 0.0)),
        layer.clone(),
    ));
    for (k, t) in Thumb::ALL.into_iter().enumerate() {
        let size = if t.big() { 192 } else { 64 };
        let image = images.add(Image::new_target_texture(
            size,
            size * 3 / 4,
            TextureFormat::Rgba8Unorm,
            Some(TextureFormat::Rgba8UnormSrgb),
        ));
        // Each scene far from the others and from the world.
        let at = Vec3::new(k as f32 * 100.0, -3000.0, 0.0);
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        scene(t).write(&mut mesh);
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(at),
            layer.clone(),
        ));
        let (focus, dist) = if t.big() {
            (Vec3::new(0.0, 1.6, 0.0), 13.0)
        } else {
            (Vec3::new(0.0, 0.8, 0.0), 5.6)
        };
        let eye = at
            + focus
            + Quat::from_euler(EulerRot::YXZ, 0.6, 0.55, 0.0) * Vec3::new(0.0, 0.0, -dist);
        commands.spawn((
            Camera3d::default(),
            Camera {
                order: -10 - k as isize,
                clear_color: Color::NONE.into(),
                ..default()
            },
            RenderTarget::Image(image.clone().into()),
            Transform::from_translation(eye).looking_at(at + focus, Vec3::Y),
            layer.clone(),
            ThumbCamera(0),
        ));
        thumbs.images.push((t, image));
    }
}

/// The scenes do not change: stop rendering them after a few frames.
fn retire(mut cams: Query<(&mut Camera, &mut ThumbCamera)>) {
    for (mut cam, mut t) in &mut cams {
        t.0 += 1;
        if t.0 > 30 && cam.is_active {
            cam.is_active = false;
        }
    }
}
