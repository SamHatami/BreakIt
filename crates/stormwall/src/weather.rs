//! The weather: sun, sky, haze, clouds, rain, spray and lightning, all
//! following the run.
//!
//! A bright warm day while building; the sky greys as the countdown runs
//! out, goes storm-night blue-green as the storm builds, and clears after.
//! [`Darkness`] says how far into the night it is, for anything that should
//! light up (windows, lamps). [`Lightning`] is written at every strike, for
//! sound.
//!
//! Cost: the rain and the spray are two fixed meshes animated in the vertex
//! shader (`weather.wesl`); the CPU only writes a few numbers a frame. The
//! splashes are one small mesh rebuilt each frame, the clouds some hundred
//! transforms, the sky dome some four hundred vertex colours.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::asset::{embedded_asset, RenderAssetUsages};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, NotShadowCaster};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use stormwall_sim::{Phase, Shore};

use crate::camera::{MainCamera, Rig};
use crate::sim::{Sim, SimSet};
use crate::terrain::FlatMesh;

const SHADER_PATH: &str = "embedded://stormwall/weather.wesl";

/// How far into the storm night it is: 0 by day, 1 at the storm's peak.
/// Read it to light windows and lamps.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Darkness(pub f32);

/// The weather right now, smoothed.
#[derive(Resource, Clone, Copy, Debug)]
pub struct Weather {
    /// Overcast, 0 clear to 1 solid grey.
    pub gloom: f32,
    /// Storm night, 0 to 1 (the same number as [`Darkness`]).
    pub dark: f32,
    /// Rain, 0 to 1.
    pub rain: f32,
    /// Wind speed, m/s.
    pub wind: f32,
    /// Unit direction the wind blows to, level.
    pub wind_dir: Vec3,
    /// Lightning lighting the scene, 0 to 1.
    pub flash: f32,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            gloom: 0.0,
            dark: 0.0,
            rain: 0.0,
            wind: 5.0,
            // Onshore, a little along the coast.
            wind_dir: Vec3::new(0.35, 0.0, 0.94).normalize(),
            flash: 0.0,
        }
    }
}

/// A lightning strike, written when it starts.
#[derive(Message, Clone, Copy, Debug)]
#[expect(
    dead_code,
    reason = "for the sound and whatever else reacts to a strike; nothing reads it yet"
)]
pub struct Lightning {
    /// Where it lands, m.
    pub at: Vec3,
    /// Where it leaves the cloud, m.
    pub top: Vec3,
    /// From the camera to where it lands, m.
    pub distance: f32,
}

/// Asks for a strike now (the capture script, tests).
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct CallLightning;

/// The sun (and, in the storm, what light is left of the sky).
#[derive(Component)]
pub struct Sun;

pub struct WeatherPlugin;

impl Plugin for WeatherPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "weather.wesl");
        app.add_plugins(MaterialPlugin::<StreakMaterial>::default())
            .init_resource::<Darkness>()
            .init_resource::<Weather>()
            .init_resource::<Storming>()
            .add_message::<Lightning>()
            .add_message::<CallLightning>()
            .insert_resource(ClearColor(lin(DAY.horizon)))
            .insert_resource(DirectionalLightShadowMap { size: 4096 })
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (mood, lightning, light, (sky, clouds, streaks, splashes))
                    .chain()
                    .in_set(SimSet::View),
            );
    }
}

// ------------------------------------------------------------------ looks

/// The light and colours of one kind of weather. Colours are linear RGB.
#[derive(Clone, Copy)]
struct Look {
    /// Sky overhead.
    zenith: Vec3,
    /// Sky at the horizon.
    horizon: Vec3,
    /// The haze: the horizon's colour, but lightning lights it less.
    haze: Vec3,
    /// Colour of the sun.
    sun: Vec3,
    /// Illuminance of the sun, lux.
    sun_lux: f32,
    /// Colour of the ambient light.
    ambient: Vec3,
    /// Its brightness, cd/m².
    ambient_nits: f32,
    /// Where the haze starts and where it is solid, m.
    fog: Vec2,
    /// Tint of the clouds.
    cloud: Vec3,
    /// Colour of the rain.
    rain: Vec3,
}

fn lin(v: Vec3) -> Color {
    Color::linear_rgb(v.x, v.y, v.z)
}

/// A clear warm day.
const DAY: Look = Look {
    zenith: Vec3::new(0.085, 0.27, 0.69),
    horizon: Vec3::new(0.39, 0.585, 0.75),
    haze: Vec3::new(0.39, 0.585, 0.75),
    sun: Vec3::new(1.0, 0.89, 0.71),
    sun_lux: 9000.0,
    ambient: Vec3::new(0.52, 0.64, 0.89),
    ambient_nits: 700.0,
    fog: Vec2::new(900.0, 4200.0),
    cloud: Vec3::new(1.0, 1.0, 1.0),
    rain: Vec3::new(0.62, 0.68, 0.74),
};

/// Solid grey before the storm.
const GREY: Look = Look {
    zenith: Vec3::new(0.16, 0.2, 0.25),
    horizon: Vec3::new(0.3, 0.35, 0.39),
    haze: Vec3::new(0.3, 0.35, 0.39),
    sun: Vec3::new(0.78, 0.83, 0.9),
    sun_lux: 3400.0,
    ambient: Vec3::new(0.56, 0.62, 0.7),
    ambient_nits: 760.0,
    fog: Vec2::new(420.0, 2800.0),
    cloud: Vec3::new(0.42, 0.45, 0.5),
    rain: Vec3::new(0.62, 0.68, 0.74),
};

/// Storm night: dark blue-green.
const NIGHT: Look = Look {
    zenith: Vec3::new(0.004, 0.012, 0.022),
    horizon: Vec3::new(0.012, 0.04, 0.055),
    haze: Vec3::new(0.012, 0.04, 0.055),
    sun: Vec3::new(0.3, 0.52, 0.82),
    sun_lux: 1900.0,
    ambient: Vec3::new(0.17, 0.42, 0.55),
    ambient_nits: 400.0,
    fog: Vec2::new(140.0, 1900.0),
    cloud: Vec3::new(0.2, 0.25, 0.31),
    rain: Vec3::new(0.45, 0.62, 0.72),
};

impl Look {
    fn lerp(self, o: Look, t: f32) -> Look {
        Look {
            zenith: self.zenith.lerp(o.zenith, t),
            horizon: self.horizon.lerp(o.horizon, t),
            haze: self.haze.lerp(o.haze, t),
            sun: self.sun.lerp(o.sun, t),
            sun_lux: self.sun_lux + (o.sun_lux - self.sun_lux) * t,
            ambient: self.ambient.lerp(o.ambient, t),
            ambient_nits: self.ambient_nits + (o.ambient_nits - self.ambient_nits) * t,
            fog: self.fog.lerp(o.fog, t),
            cloud: self.cloud.lerp(o.cloud, t),
            rain: self.rain.lerp(o.rain, t),
        }
    }

    /// The look of this weather, lightning included.
    fn of(w: &Weather) -> Look {
        let mut l = DAY.lerp(GREY, w.gloom).lerp(NIGHT, w.dark);
        let glare = Vec3::new(0.2, 0.25, 0.33) * w.flash;
        l.zenith += glare * 0.6;
        l.horizon += glare;
        l.haze += glare * 0.2;
        l.rain += Vec3::splat(0.5) * w.flash;
        l
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

// ------------------------------------------------------------------ setup

/// Sky dome radius, m (inside the camera's far plane).
const DOME: f32 = 7000.0;
/// Half the size of the cloud field alongshore and cross-shore, m.
const FIELD: Vec2 = Vec2::new(3400.0, 3000.0);
/// Centre of the cloud field cross-shore, m (out over the sea).
const FIELD_Z: f32 = -1200.0;
/// Streaks in the rain mesh.
const STREAKS: usize = 9000;
/// Splash flecks at full rain.
const FLECKS: usize = 320;

#[derive(Component)]
struct FlashLight;

#[derive(Component)]
struct SkyDome {
    /// Per vertex: 0 horizon colour to 1 zenith colour.
    blend: Vec<f32>,
}

#[derive(Component)]
struct Cloud {
    /// Place in the field before drifting, m.
    home: Vec2,
    /// Size by day, m per mesh unit.
    size: f32,
    /// 0 to 1: where in the deck's thickness it floats.
    lift: f32,
}

/// A cloud low on the horizon, a long way off whichever way one looks.
#[derive(Component)]
struct FarCloud {
    /// Compass bearing from the camera, rad.
    bearing: f32,
    /// How far off, m.
    range: f32,
    /// Height of its base by day, m.
    height: f32,
    /// Size by day, m per mesh unit.
    size: f32,
}

#[derive(Component)]
struct Splashes;

#[derive(Component)]
struct Bolt;

/// One set of streaks: the rain, or the spray off the sea.
struct Layer {
    material: Handle<StreakMaterial>,
    travel: Vec3,
    slip: Vec3,
    last_centre: Option<Vec3>,
}

impl Layer {
    fn new(material: Handle<StreakMaterial>) -> Self {
        Self {
            material,
            travel: Vec3::ZERO,
            slip: Vec3::ZERO,
            last_centre: None,
        }
    }

    /// Moves the streaks by `velocity` (m/s) for `dt` and keeps them where
    /// they were in the world as the box moves to `centre`.
    fn advance(&mut self, centre: Vec3, size: Vec3, velocity: Vec3, dt: f32, shown: bool) {
        if shown {
            self.travel += velocity * dt / size;
        } else {
            // Nothing on screen: start over, so the numbers stay small.
            self.travel = Vec3::ZERO;
        }
        if let Some(last) = self.last_centre {
            self.slip = (self.slip - (centre - last) / size).rem_euclid(Vec3::ONE);
        }
        self.last_centre = Some(centre);
    }
}

/// What the weather systems keep between frames.
#[derive(Resource)]
struct Kit {
    rain: Layer,
    spray: Layer,
    cloud: Handle<StandardMaterial>,
    far_cloud: Handle<StandardMaterial>,
    /// Where the clouds have drifted to, m.
    drift: Vec2,
    fleck_buf: FlatMesh,
    /// Seconds of rain, for the splashes.
    fleck_clock: f32,
}

/// The rain and spray material: see `weather.wesl`.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct StreakMaterial {
    /// xyz centre of the box, m; w share of the streaks drawn.
    #[uniform(0)]
    centre: Vec4,
    /// xyz size of the box, m; w streak length, m.
    #[uniform(0)]
    size: Vec4,
    /// xyz travel in box sizes; w half width, m.
    #[uniform(0)]
    travel: Vec4,
    /// xyz box movement in box sizes; w world z where the streaks fade.
    #[uniform(0)]
    slip: Vec4,
    /// xyz unit direction of travel; w distance at which a streak has its
    /// nominal width, m.
    #[uniform(0)]
    dir: Vec4,
    /// Linear colour and opacity.
    #[uniform(0)]
    colour: Vec4,
}

impl Material for StreakMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER_PATH.into()
    }
    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

/// A small repeatable random number generator for looks.
struct Dice(u32);

impl Dice {
    /// Uniform in 0..1.
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.roll()
    }
}

/// Hash of two integers to 0..1.
fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut streak_mats: ResMut<Assets<StreakMaterial>>,
) {
    commands.spawn((
        Sun,
        DirectionalLight {
            illuminance: DAY.sun_lux,
            shadow_maps_enabled: true,
            color: lin(DAY.sun),
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::YXZ, -0.9, -0.85, 0.0)),
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: 220.0,
            maximum_distance: 1400.0,
            ..default()
        }
        .build(),
    ));
    commands.spawn((
        FlashLight,
        DirectionalLight {
            illuminance: 0.0,
            shadow_maps_enabled: false,
            color: Color::srgb(0.78, 0.86, 1.0),
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::YXZ, 2.6, -0.7, 0.0)),
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: lin(DAY.ambient),
        brightness: DAY.ambient_nits,
        ..default()
    });

    // Sky dome: rings from a little under the horizon to the zenith.
    let (dome, blend) = dome_mesh();
    commands.spawn((
        SkyDome { blend },
        Mesh3d(meshes.add(dome)),
        MeshMaterial3d(mats.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            fog_enabled: false,
            cull_mode: None,
            ..default()
        })),
        NotShadowCaster,
        NoFrustumCulling,
    ));

    // Clouds: a few shapes, many places.
    let mut dice = Dice(0x5EED_C10D);
    let shapes: Vec<Handle<Mesh>> = (0..6).map(|_| meshes.add(cloud_mesh(&mut dice))).collect();
    let cloud = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        ..default()
    });
    for k in 0..80 {
        commands.spawn((
            Cloud {
                home: Vec2::new(dice.range(-FIELD.x, FIELD.x), dice.range(-FIELD.y, FIELD.y)),
                size: dice.range(95.0, 210.0),
                lift: dice.roll(),
            },
            Mesh3d(shapes[k % shapes.len()].clone()),
            MeshMaterial3d(cloud.clone()),
            Transform::from_rotation(Quat::from_rotation_y(dice.range(0.0, TAU))),
            NotShadowCaster,
        ));
    }
    // The far ones stand clear of the haze (which would swallow them
    // whole) and take some of the horizon's colour instead.
    let far_cloud = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        fog_enabled: false,
        ..default()
    });
    for k in 0..44 {
        let bearing = TAU * (k as f32 + dice.range(-0.4, 0.4)) / 44.0;
        commands.spawn((
            FarCloud {
                bearing,
                range: dice.range(4600.0, 6300.0),
                height: dice.range(380.0, 1250.0),
                size: dice.range(260.0, 520.0),
            },
            Mesh3d(shapes[k % shapes.len()].clone()),
            MeshMaterial3d(far_cloud.clone()),
            Transform::from_rotation(Quat::from_rotation_y(-bearing + FRAC_PI_2)),
            NotShadowCaster,
        ));
    }

    // Rain and spray: the same mesh, two materials.
    let streak_mesh = meshes.add(streak_mesh(&mut dice));
    let rain = streak_mats.add(StreakMaterial::default());
    let spray = streak_mats.add(StreakMaterial::default());
    for m in [&rain, &spray] {
        commands.spawn((
            Mesh3d(streak_mesh.clone()),
            MeshMaterial3d(m.clone()),
            NotShadowCaster,
            NoFrustumCulling,
        ));
    }
    let glow = |mats: &mut Assets<StandardMaterial>, c: LinearRgba| {
        mats.add(StandardMaterial {
            base_color: c.into(),
            unlit: true,
            fog_enabled: false,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        })
    };
    // A mesh always has something in it: one triangle of no size.
    let empty = || {
        let mut nothing = FlatMesh::default();
        nothing.tri(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, [0.0; 4]);
        nothing.mesh()
    };
    commands.spawn((
        Splashes,
        Mesh3d(meshes.add(empty())),
        MeshMaterial3d(glow(&mut mats, LinearRgba::WHITE)),
        NotShadowCaster,
        NoFrustumCulling,
    ));
    commands.spawn((
        Bolt,
        Mesh3d(meshes.add(empty())),
        MeshMaterial3d(glow(&mut mats, LinearRgba::new(3.2, 3.6, 4.6, 1.0))),
        NotShadowCaster,
        NoFrustumCulling,
        Visibility::Hidden,
    ));
    commands.insert_resource(Kit {
        rain: Layer::new(rain),
        spray: Layer::new(spray),
        cloud,
        far_cloud,
        drift: Vec2::ZERO,
        fleck_buf: FlatMesh::default(),
        fleck_clock: 0.0,
    });
}

/// The sky dome and, per vertex, how far it is from horizon to zenith.
fn dome_mesh() -> (Mesh, Vec<f32>) {
    const RINGS: [f32; 9] = [-0.14, 0.0, 0.03, 0.07, 0.13, 0.22, 0.4, 0.8, FRAC_PI_2];
    const SEGMENTS: u32 = 40;
    let mut positions = Vec::new();
    let mut blend = Vec::new();
    for elevation in RINGS {
        for s in 0..SEGMENTS {
            let a = TAU * s as f32 / SEGMENTS as f32;
            let (sin, cos) = elevation.sin_cos();
            positions.push([DOME * cos * a.cos(), DOME * sin, DOME * cos * a.sin()]);
            // Most of the change is low in the sky.
            blend.push(smooth((elevation.max(0.0) / 0.9).sqrt()));
        }
    }
    let mut indices = Vec::new();
    for r in 0..RINGS.len() as u32 - 1 {
        for s in 0..SEGMENTS {
            let (a, b) = (r * SEGMENTS + s, r * SEGMENTS + (s + 1) % SEGMENTS);
            let (c, d) = (a + SEGMENTS, b + SEGMENTS);
            indices.extend([a, c, b, b, c, d]);
        }
    }
    let n = positions.len();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, -1.0, 0.0]; n]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32, 1.0, 1.0, 1.0]; n]);
    mesh.insert_indices(Indices::U32(indices));
    (mesh, blend)
}

/// A low-poly cloud about 3 units long with a flat base at y = 0: a few
/// lumpy, squashed icospheres run together.
fn cloud_mesh(dice: &mut Dice) -> Mesh {
    let ball = Sphere::new(1.0)
        .mesh()
        .ico(1)
        .expect("one subdivision is within the icosphere's limit");
    let Some(VertexAttributeValues::Float32x3(points)) = ball.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("an icosphere has positions");
    };
    let corners: Vec<usize> = ball
        .indices()
        .expect("an icosphere is indexed")
        .iter()
        .collect();
    let mut out = FlatMesh::default();
    let lumps = 4 + (dice.roll() * 3.0) as usize;
    for k in 0..lumps {
        // The big lumps in the middle, smaller ones along the length.
        let along = (k as f32 / (lumps - 1) as f32) * 2.0 - 1.0;
        let radius = dice.range(0.55, 0.8) * (1.0 - 0.45 * along * along);
        let centre = Vec3::new(along * 1.15, 0.0, dice.range(-0.35, 0.35));
        let bumps: Vec<f32> = points.iter().map(|_| dice.range(0.82, 1.2)).collect();
        let at = |i: usize| {
            let p = Vec3::from(points[i]) * bumps[i] * radius;
            // Squashed, and cut flat a little under the middle.
            centre + Vec3::new(p.x, (p.y * 0.72).max(-0.16 * radius) + 0.16 * radius, p.z)
        };
        for t in corners.as_chunks::<3>().0 {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            let up = (b - a).cross(c - a).normalize_or(Vec3::Y).y;
            // White on top, shaded underneath.
            let v = 0.72 + 0.28 * smooth(up * 0.5 + 0.6);
            out.tri(a, b, c, [v, v, (v + 0.04).min(1.0), 1.0]);
        }
    }
    out.mesh()
}

/// The streak mesh: one quad per streak. Position is a random point in the
/// unit cube, the colour four random numbers, the UV the quad's corner.
fn streak_mesh(dice: &mut Dice) -> Mesh {
    let mut positions = Vec::with_capacity(STREAKS * 4);
    let mut randoms = Vec::with_capacity(STREAKS * 4);
    let mut uvs = Vec::with_capacity(STREAKS * 4);
    let mut indices = Vec::with_capacity(STREAKS * 6);
    for k in 0..STREAKS as u32 {
        let p = [dice.roll(), dice.roll(), dice.roll()];
        // The first number picks which streaks show at a given density;
        // spread it evenly.
        let r = [
            (k as f32 + 0.5) / STREAKS as f32,
            dice.roll(),
            dice.roll(),
            dice.roll(),
        ];
        for uv in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
            positions.push(p);
            randoms.push(r);
            uvs.push(uv);
        }
        let i = k * 4;
        indices.extend([i, i + 1, i + 2, i + 2, i + 1, i + 3]);
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, randoms);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

// ------------------------------------------------------------------- mood

/// Follows the run: what the weather should be now, approached smoothly.
fn mood(
    sim: Res<Sim>,
    time: Res<Time<Real>>,
    mut weather: ResMut<Weather>,
    mut darkness: ResMut<Darkness>,
) {
    let dt = time.delta_secs().min(0.1);
    let game = &sim.game;
    let calm_wind = 5.0;
    let (gloom, dark, rain, wind) = match game.phase {
        Phase::Build { left } => {
            // The sky closes in over the last minute.
            let near = smooth(1.0 - left as f32 / 60.0);
            (
                0.8 * near,
                0.0,
                0.12 * smooth(1.0 - left as f32 / 12.0),
                calm_wind + 4.0 * near,
            )
        }
        Phase::Storm { t } => {
            let e = game.storm.envelope(t) as f32;
            (
                0.8 + 0.2 * smooth(e * 2.5),
                smooth(e.powf(0.6)),
                game.storm.rain(t) as f32,
                calm_wind + 4.0 + (game.storm.wind as f32 - calm_wind - 4.0).max(0.0) * e,
            )
        }
        Phase::Report => (0.3, 0.0, 0.0, calm_wind + 2.0),
        Phase::Lost => (0.7, 0.3, 0.15, calm_wind + 3.0),
    };
    // Quick to darken with the storm, a little slower to clear.
    let k = 1.0 - (-dt / 1.2).exp();
    weather.gloom += (gloom - weather.gloom) * k;
    weather.dark += (dark - weather.dark) * k;
    weather.rain += (rain - weather.rain) * k;
    weather.wind += (wind - weather.wind) * k;
    darkness.0 = weather.dark;
}

// -------------------------------------------------------------- lightning

/// Height of the storm cloud base, m.
const CLOUD_BASE: f32 = 560.0;
/// How long a strike lights the scene, s.
const STRIKE: f32 = 0.75;

/// Lightning between frames.
#[derive(Resource)]
struct Storming {
    /// Storm seconds to the next strike.
    wait: f64,
    /// Storm time last frame, s.
    last_t: Option<f64>,
    /// Seconds since the strike in the sky began, if there is one.
    age: Option<f32>,
    /// Where its light comes from.
    from: Vec3,
    dice: Dice,
}

impl Default for Storming {
    fn default() -> Self {
        Self {
            wait: 4.0,
            last_t: None,
            age: None,
            from: Vec3::Y,
            dice: Dice(0xB017_0001),
        }
    }
}

/// Brightness of a strike `age` seconds in: a first stroke, two
/// re-strikes along the same channel, then the glow dies away.
fn flash_at(age: f32) -> f32 {
    match age {
        a if a < 0.0 => 0.0,
        a if a < 0.07 => 1.0,
        a if a < 0.13 => 0.12,
        a if a < 0.19 => 0.85,
        a if a < 0.26 => 0.08,
        a if a < 0.31 => 0.65,
        a => 0.5 * (-(a - 0.31) / 0.11).exp(),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one system owns the strike: its timing, its bolt and its message"
)]
fn lightning(
    sim: Res<Sim>,
    time: Res<Time<Real>>,
    rig: Res<Rig>,
    cam: Single<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut state: ResMut<Storming>,
    mut weather: ResMut<Weather>,
    mut calls: MessageReader<CallLightning>,
    mut strikes: MessageWriter<Lightning>,
    bolt: Single<(&Mesh3d, &mut Visibility), With<Bolt>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let dt = time.delta_secs().min(0.05);
    let game = &sim.game;
    // A strike asked for always comes; the storm's own wait for the last
    // one to finish flickering.
    let called = calls.read().count() > 0;
    let mut strike = false;
    // The storm's own strikes: every few seconds around the peak.
    if let Phase::Storm { t } = game.phase {
        let step = (t - state.last_t.unwrap_or(t)).max(0.0);
        state.last_t = Some(t);
        let e = game.storm.envelope(t);
        if e > 0.55 {
            state.wait -= step * e;
            if state.wait <= 0.0 {
                state.wait = state.dice.range(2.5, 9.0) as f64;
                strike = true;
            }
        }
    } else {
        state.last_t = None;
    }
    let (mesh, mut shown) = bolt.into_inner();
    if called || (strike && state.age.is_none_or(|a| a > 0.35)) {
        let eye = rig.transform().translation;
        let (camera, view) = *cam;
        let at = strike_point(camera, view, eye, &game.shore, &mut state.dice);
        let lean = Vec3::new(
            state.dice.range(-0.3, 0.3),
            0.0,
            state.dice.range(-0.3, 0.1),
        );
        let top = Vec3::new(at.x, CLOUD_BASE, at.z) + lean * CLOUD_BASE;
        let distance = eye.distance(at);
        if let Some(mut m) = meshes.get_mut(&mesh.0) {
            let seen = distance.max(60.0);
            bolt_mesh(at, top, 0.0036 * seen, 0.045 * seen, &mut state.dice).write(&mut m);
        }
        state.age = Some(0.0);
        // Its light falls from the bolt's side but steeply, so the sea does
        // not mirror it into the camera.
        let mut from = (at + Vec3::Y * 0.5 * CLOUD_BASE - rig.focus).normalize_or(Vec3::Y);
        from.y = from.y.max(1.1);
        state.from = from.normalize();
        strikes.write(Lightning { at, top, distance });
    }
    weather.flash = match state.age {
        Some(age) if age < STRIKE => flash_at(age),
        _ => 0.0,
    };
    *shown = if weather.flash > 0.4 {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    state.age = state.age.map(|a| a + dt).filter(|&a| a < STRIKE);
}

/// Where a strike lands: on the sea or a headland, in the upper part of
/// the view if any of that is in sight, else somewhere out at sea.
fn strike_point(
    camera: &Camera,
    view: &GlobalTransform,
    eye: Vec3,
    shore: &Shore,
    dice: &mut Dice,
) -> Vec3 {
    let coast = &shore.coast;
    let level = shore.still_level as f32;
    for _ in 0..40 {
        let ndc = Vec3::new(dice.range(-0.75, 0.75), dice.range(-0.25, 0.7), 0.5);
        let Some(through) = camera.ndc_to_world(view, ndc) else {
            break;
        };
        let ray = (through - eye).normalize_or_zero();
        if ray.y > -0.05 {
            continue;
        }
        let p = eye + ray * ((level - eye.y) / ray.y);
        let (x, z) = (p.x as f64, p.z as f64);
        let rock = coast.headland(x, z) > 0.6 && z < 30.0;
        let sea = z < coast.shoreline(x) - 12.0 && coast.bed(x, z) < -1.0;
        if rock || sea {
            return Vec3::new(p.x, shore.surface_at(x, z) as f32, p.z);
        }
    }
    let x = dice.range(-330.0, 330.0);
    let z = coast.shoreline(x as f64) as f32 - dice.range(25.0, 420.0);
    Vec3::new(x, shore.surface_at(x as f64, z as f64) as f32, z)
}

/// A jagged bolt from `top` down to `at`, `width` m across, with a few
/// branches: three-sided sticks between the kinks. The kinks are `step` m
/// apart at the ground and further apart higher up, so the bolt is jagged
/// at the scale it is seen at.
fn bolt_mesh(at: Vec3, top: Vec3, width: f32, step: f32, dice: &mut Dice) -> FlatMesh {
    let mut out = FlatMesh::default();
    let jolt = |dice: &mut Dice, level: f32| {
        Vec3::new(
            dice.range(-1.0, 1.0),
            level * dice.range(-1.0, 1.0),
            dice.range(-1.0, 1.0),
        )
    };
    // From the ground up, each piece aimed at the cloud end and knocked
    // aside.
    let mut path = vec![at];
    let mut p = at;
    let mut piece = step;
    while p.y + piece < top.y && path.len() < 60 {
        let aim = (top - p).normalize_or(Vec3::Y);
        p += (aim + jolt(dice, 0.2) * 0.62).normalize_or(Vec3::Y) * piece;
        path.push(p);
        piece *= 1.16;
    }
    path.push(top);
    for (k, w) in path.windows(2).enumerate() {
        // A little thicker up in the cloud.
        stick(&mut out, w[0], w[1], width * (1.0 + 0.03 * k as f32));
    }
    // Branches fork off downwards and thin out.
    let forks = (path.len() - 2).min(24);
    for _ in 0..5 {
        let k = 1 + (dice.roll() * forks as f32) as usize;
        let mut p = path[k.min(path.len() - 2)];
        let mut piece = 0.7 * step * 1.16f32.powi(k as i32);
        let mut heading = (jolt(dice, 0.0).normalize_or(Vec3::X) * dice.range(0.6, 1.3) - Vec3::Y)
            .normalize_or(-Vec3::Y);
        let pieces = 3 + (dice.roll() * 4.0) as usize;
        for j in 0..pieces {
            heading = (heading + jolt(dice, 0.5) * 0.55).normalize_or(-Vec3::Y);
            let q = p + heading * piece;
            if q.y < at.y + 0.5 * step {
                break;
            }
            let taper = 1.0 - 0.6 * j as f32 / pieces as f32;
            stick(&mut out, p, q, width * 0.55 * taper);
            p = q;
            piece *= 0.85;
        }
    }
    out
}

/// A three-sided stick from `a` to `b`.
fn stick(out: &mut FlatMesh, a: Vec3, b: Vec3, width: f32) {
    let along = (b - a).normalize_or(Vec3::Y);
    let u = along.any_orthonormal_vector();
    let v = along.cross(u);
    let r = 0.58 * width;
    let white = [1.0, 1.0, 1.0, 1.0];
    let rim = |k: usize| {
        let ang = TAU * k as f32 / 3.0;
        (u * ang.cos() + v * ang.sin()) * r
    };
    for k in 0..3 {
        let (p, q) = (rim(k), rim((k + 1) % 3));
        out.quad(a + p, a + q, b + q, b + p, white);
    }
}

// ------------------------------------------------------------------ light

/// Sun, ambient light, haze and clear colour from the weather.
#[expect(
    clippy::type_complexity,
    reason = "two disjoint light queries and the camera's haze"
)]
fn light(
    mut commands: Commands,
    weather: Res<Weather>,
    storming: Res<Storming>,
    mut sun: Single<&mut DirectionalLight, (With<Sun>, Without<FlashLight>)>,
    flash: Single<(&mut DirectionalLight, &mut Transform), (With<FlashLight>, Without<Sun>)>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    cam: Single<(Entity, Option<&mut DistanceFog>), With<MainCamera>>,
) {
    let look = Look::of(&weather);
    sun.illuminance = look.sun_lux;
    sun.color = lin(look.sun);
    let (mut flash_light, mut flash_from) = flash.into_inner();
    flash_light.illuminance = 3000.0 * weather.flash;
    if weather.flash > 0.0 {
        *flash_from = Transform::IDENTITY.looking_to(-storming.from, Vec3::Y);
    }
    ambient.color = lin(look.ambient + Vec3::new(0.2, 0.3, 0.45) * weather.flash);
    ambient.brightness = look.ambient_nits + 120.0 * weather.flash;
    clear.0 = lin(look.horizon);
    let haze = DistanceFog {
        color: lin(look.haze),
        falloff: FogFalloff::Linear {
            start: look.fog.x,
            end: look.fog.y,
        },
        ..default()
    };
    let (entity, fog) = cam.into_inner();
    match fog {
        Some(mut fog) => *fog = haze,
        None => {
            commands.entity(entity).insert(haze);
        }
    }
}

/// The dome follows the camera and takes the sky's colours.
fn sky(
    weather: Res<Weather>,
    rig: Res<Rig>,
    dome: Single<(&SkyDome, &Mesh3d, &mut Transform)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut last: Local<Option<(Vec3, Vec3)>>,
) {
    let look = Look::of(&weather);
    let (dome, mesh, mut place) = dome.into_inner();
    let eye = rig.transform().translation;
    place.translation = Vec3::new(eye.x, 0.0, eye.z);
    let now = (look.horizon, look.zenith);
    if last.is_some_and(|l| l.0.distance(now.0) + l.1.distance(now.1) < 1e-4) {
        return;
    }
    *last = Some(now);
    let colours: Vec<[f32; 4]> = dome
        .blend
        .iter()
        .map(|&t| look.horizon.lerp(look.zenith, t).extend(1.0).to_array())
        .collect();
    if let Some(mut m) = meshes.get_mut(&mesh.0) {
        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
    }
}

/// Clouds drift with the wind; in a storm they swell into a low dark deck.
fn clouds(
    time: Res<Time>,
    sim: Res<Sim>,
    weather: Res<Weather>,
    mut kit: ResMut<Kit>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    rig: Res<Rig>,
    mut q: Query<(&Cloud, &mut Transform), Without<FarCloud>>,
    mut far: Query<(&mut FarCloud, &mut Transform), Without<Cloud>>,
) {
    let dt = if sim.speed == 0 {
        0.0
    } else {
        time.delta_secs().min(0.1)
    };
    // Clouds ride faster air than the wind at the ground.
    let wind = weather.wind_dir * (2.0 + 1.6 * weather.wind);
    kit.drift += Vec2::new(wind.x, wind.z) * dt;
    let look = Look::of(&weather);
    if let Some(mut m) = mats.get_mut(&kit.cloud) {
        let tint = lin(look.cloud);
        if m.base_color != tint {
            m.base_color = tint;
        }
    }
    let cover = weather.gloom.max(weather.dark);
    let spread = 0.8 + 1.5 * cover;
    for (cloud, mut t) in &mut q {
        let p = (cloud.home + kit.drift + FIELD).rem_euclid(2.0 * FIELD) - FIELD;
        // Shrink near the edge of the field so they come and go softly.
        let edge = ((FIELD - p.abs()) / 500.0).min_element().clamp(0.0, 1.0);
        let y = (760.0 + 170.0 * cloud.lift) * (1.0 - cover)
            + (CLOUD_BASE + 15.0 + 60.0 * cloud.lift) * cover;
        t.translation = Vec3::new(p.x, y, p.y + FIELD_Z);
        let s = cloud.size * edge.max(0.02);
        t.scale = Vec3::new(s * spread, s * (0.75 + 0.35 * cover), s * spread);
    }
    // The far ring: half the horizon's colour, slowly wheeling downwind,
    // closing into a dark bank in a storm.
    if let Some(mut m) = mats.get_mut(&kit.far_cloud) {
        let tint = lin(look.cloud.lerp(look.horizon, 0.45));
        if m.base_color != tint {
            m.base_color = tint;
        }
    }
    let eye = rig.transform().translation;
    for (mut cloud, mut t) in &mut far {
        cloud.bearing += 0.6 * weather.wind * dt / cloud.range;
        let (sin, cos) = cloud.bearing.sin_cos();
        let y = cloud.height * (1.0 - 0.45 * cover);
        t.translation = Vec3::new(eye.x + cloud.range * cos, y, eye.z + cloud.range * sin);
        t.rotation = Quat::from_rotation_y(-cloud.bearing + FRAC_PI_2);
        let s = cloud.size * (1.0 + 0.9 * cover);
        t.scale = Vec3::new(s, s * (0.8 + 0.5 * cover), s);
    }
}

/// Rain around the view and spray blown off the sea.
fn streaks(
    time: Res<Time>,
    sim: Res<Sim>,
    rig: Res<Rig>,
    weather: Res<Weather>,
    mut kit: ResMut<Kit>,
    mut mats: ResMut<Assets<StreakMaterial>>,
) {
    let dt = if sim.speed == 0 {
        0.0
    } else {
        time.delta_secs().min(0.1)
    };
    let look = Look::of(&weather);
    // Everything is sized by the view so rain reads as rain at any zoom.
    let d = rig.distance;
    let eye = rig.transform().translation;
    let back = (eye - rig.focus).with_y(0.0).normalize_or_zero();

    // Rain: falls at 9 m/s or faster when seen from far, leaning downwind.
    let size = Vec3::new(1.7 * d, d, 1.7 * d);
    let centre = rig.focus + Vec3::Y * 0.4 * d + back * 0.2 * d;
    let fall = (0.12 * d).max(9.0);
    let lean = (weather.wind / 26.0).clamp(0.08, 0.85);
    let velocity = (weather.wind_dir * lean - Vec3::Y) * fall;
    let shown = weather.rain > 0.004;
    kit.rain.advance(centre, size, velocity, dt, shown);
    if let Some(mut m) = mats.get_mut(&kit.rain.material) {
        m.centre = centre.extend(if shown { weather.rain.sqrt() } else { 0.0 });
        m.size = size.extend((0.032 * d).max(1.0));
        m.travel = kit.rain.travel.extend(0.00075 * d);
        m.slip = kit.rain.slip.extend(1e9);
        m.dir = velocity.normalize().extend(eye.distance(rig.focus));
        m.colour = look.rain.extend(0.34 + 0.2 * weather.flash);
    }

    // Spray and scud: flat streaks torn off the sea in a strong wind.
    let level = sim.game.shore.still_level as f32;
    let blow = ((weather.wind - 9.0) / 9.0).clamp(0.0, 1.0);
    let size = Vec3::new(1.7 * d, 5.0 + 0.03 * d, 1.7 * d);
    let centre = Vec3::new(centre.x, level + 0.4 + 0.5 * size.y, centre.z);
    let velocity = (weather.wind_dir - Vec3::Y * 0.04) * (1.5 * weather.wind).max(0.1 * d);
    let shown = blow > 0.004;
    kit.spray.advance(centre, size, velocity, dt, shown);
    if let Some(mut m) = mats.get_mut(&kit.spray.material) {
        m.centre = centre.extend(if shown { 0.12 * blow } else { 0.0 });
        m.size = size.extend(0.04 * d);
        m.travel = kit.spray.travel.extend(0.0015 * d);
        // Thins out over the beach.
        m.slip = kit.spray.slip.extend(20.0);
        m.dir = velocity.normalize().extend(eye.distance(rig.focus));
        let white = (look.rain + Vec3::splat(0.25)).min(Vec3::ONE);
        m.colour = white.extend(0.3 * blow);
    }
}

/// Splash flecks where the rain lands: small marks that spread and fade on
/// the ground and the water around what the camera looks at.
fn splashes(
    time: Res<Time>,
    sim: Res<Sim>,
    rig: Res<Rig>,
    weather: Res<Weather>,
    mut kit: ResMut<Kit>,
    q: Single<&Mesh3d, With<Splashes>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    /// How long a fleck lasts, s.
    const LIFE: f32 = 0.3;
    let count = (FLECKS as f32 * weather.rain.sqrt()) as u32;
    if count == 0 && kit.fleck_buf.positions.len() <= 3 {
        return;
    }
    if sim.speed != 0 {
        kit.fleck_clock += time.delta_secs().min(0.1);
    }
    let clock = kit.fleck_clock;
    let look = Look::of(&weather);
    let d = rig.distance;
    let half = 0.75 * d;
    let shore = &sim.game.shore;
    let buf = &mut kit.fleck_buf;
    buf.clear();
    for k in 0..count {
        let life = clock / LIFE + hash(k, 1);
        let (turn, age) = (life.floor() as u32, life.fract());
        let x = rig.focus.x + half * (2.0 * hash(k, turn.wrapping_mul(2).wrapping_add(7)) - 1.0);
        let z = rig.focus.z + half * (2.0 * hash(k, turn.wrapping_mul(2).wrapping_add(8)) - 1.0);
        let y = shore.surface_at(x as f64, z as f64) as f32 + 0.06;
        // A fleck that spreads and fades.
        let r = 0.0032 * d * (0.4 + 0.6 * age);
        let fade = (1.0 - age) * 0.8;
        let c = (look.rain + Vec3::splat(0.3)).extend(fade).to_array();
        let p = Vec3::new(x, y, z);
        let (ax, az) = (Vec3::X * r, Vec3::Z * r);
        buf.quad(p - ax, p + az, p + ax, p - az, c);
    }
    if buf.positions.is_empty() {
        // A mesh always has something in it.
        buf.tri(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, [0.0; 4]);
    }
    if let Some(mut mesh) = meshes.get_mut(&q.0) {
        buf.write(&mut mesh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strike_flashes_flickers_and_dies() {
        assert_eq!(flash_at(0.0), 1.0);
        assert!(flash_at(0.1) < 0.2 && flash_at(0.15) > 0.8);
        assert!(flash_at(STRIKE) < 0.02);
    }

    #[test]
    fn the_looks_get_darker() {
        let day = Look::of(&Weather::default());
        let night = Look::of(&Weather {
            gloom: 1.0,
            dark: 1.0,
            ..default()
        });
        assert!(night.sun_lux < 0.25 * day.sun_lux);
        assert!(night.horizon.length() < 0.1 * day.horizon.length());
        // Blue-green: more blue than green, more green than red.
        assert!(night.horizon.z > night.horizon.y && night.horizon.y > night.horizon.x);
    }

    #[test]
    fn a_bolt_runs_from_the_cloud_to_the_ground() {
        let (at, top) = (
            Vec3::new(10.0, 0.0, -80.0),
            Vec3::new(40.0, CLOUD_BASE, -60.0),
        );
        let bolt = bolt_mesh(at, top, 1.0, 8.0, &mut Dice(7));
        let ys: Vec<f32> = bolt.positions.iter().map(|p| p[1]).collect();
        let lowest = ys.iter().cloned().fold(f32::MAX, f32::min);
        let highest = ys.iter().cloned().fold(f32::MIN, f32::max);
        assert!(lowest < 1.0 && highest > CLOUD_BASE - 1.0);
        // At least a dozen kinks of three faces, two triangles each.
        assert!(bolt.positions.len() >= 12 * 18);
    }
}
