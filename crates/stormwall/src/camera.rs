//! The view: a high, angled perspective camera in the isometric range that
//! pans along the coast, turns in steps and zooms; and the sun, sky and
//! haze that go with it.

use std::f32::consts::{FRAC_PI_4, PI};

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::sim::SimSet;

/// Where the camera looks from.
#[derive(Resource, Clone, Copy, Debug)]
pub struct Rig {
    /// Point looked at, on the ground.
    pub focus: Vec3,
    /// Turn about y, rad; 0 looks from the town out to sea.
    pub yaw: f32,
    /// Angle below the horizon, rad.
    pub pitch: f32,
    /// Distance from the focus, m.
    pub distance: f32,
    /// Where yaw is heading (turns are animated).
    pub yaw_goal: f32,
    /// Where distance is heading.
    pub distance_goal: f32,
}

impl Default for Rig {
    fn default() -> Self {
        let yaw = PI + 0.6;
        Self {
            focus: Vec3::new(0.0, 2.0, 30.0),
            yaw,
            pitch: 0.78,
            distance: 300.0,
            yaw_goal: yaw,
            distance_goal: 300.0,
        }
    }
}

impl Rig {
    /// Camera transform for this rig.
    pub fn transform(&self) -> Transform {
        let rot = Quat::from_euler(EulerRot::YXZ, self.yaw, -self.pitch, 0.0);
        Transform::from_translation(self.focus + rot * Vec3::new(0.0, 0.0, self.distance))
            .looking_at(self.focus, Vec3::Y)
    }
}

/// The main camera.
#[derive(Component)]
pub struct MainCamera;

/// The sun.
#[derive(Component)]
pub struct Sun;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Rig>()
            .insert_resource(ClearColor(Color::srgb(0.62, 0.78, 0.9)))
            .insert_resource(DirectionalLightShadowMap { size: 4096 })
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (steer.in_set(SimSet::Input), place.in_set(SimSet::View)),
            );
    }
}

fn setup(mut commands: Commands, rig: Res<Rig>) {
    commands.spawn((
        Camera3d::default(),
        MainCamera,
        Projection::Perspective(PerspectiveProjection {
            fov: 0.55,
            near: 1.0,
            far: 9000.0,
            ..default()
        }),
        rig.transform(),
        DistanceFog {
            color: Color::srgba(0.66, 0.79, 0.88, 1.0),
            falloff: FogFalloff::Linear {
                start: 900.0,
                end: 4200.0,
            },
            ..default()
        },
    ));
    commands.spawn((
        Sun,
        DirectionalLight {
            illuminance: 9000.0,
            shadow_maps_enabled: true,
            color: Color::srgb(1.0, 0.95, 0.86),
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
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.75, 0.82, 0.95),
        brightness: 700.0,
        ..default()
    });
}

fn steer(
    keys: Res<ButtonInput<KeyCode>>,
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    motion: Res<bevy::input::mouse::AccumulatedMouseMotion>,
    buttons: Res<ButtonInput<MouseButton>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    time: Res<Time<Real>>,
    mut rig: ResMut<Rig>,
) {
    let dt = time.delta_secs().min(0.1);
    // Pan in the ground plane, faster when zoomed out.
    let fwd = Vec3::new(-rig.yaw.sin(), 0.0, -rig.yaw.cos());
    let right = Vec3::new(-fwd.z, 0.0, fwd.x);
    let mut pan = Vec2::ZERO;
    for (k, d) in [
        (KeyCode::KeyW, Vec2::Y),
        (KeyCode::ArrowUp, Vec2::Y),
        (KeyCode::KeyS, -Vec2::Y),
        (KeyCode::ArrowDown, -Vec2::Y),
        (KeyCode::KeyA, -Vec2::X),
        (KeyCode::ArrowLeft, -Vec2::X),
        (KeyCode::KeyD, Vec2::X),
        (KeyCode::ArrowRight, Vec2::X),
    ] {
        if keys.pressed(k) {
            pan += d;
        }
    }
    if let Some(w) = window {
        if let Some(p) = w.cursor_position() {
            let edge = 6.0;
            if p.x < edge {
                pan.x -= 1.0;
            } else if p.x > w.width() - edge {
                pan.x += 1.0;
            }
            if p.y < edge {
                pan.y += 1.0;
            } else if p.y > w.height() - edge {
                pan.y -= 1.0;
            }
        }
    }
    let speed = 0.9 * rig.distance;
    let mut focus = rig.focus + (fwd * pan.y + right * pan.x) * speed * dt;
    // Middle drag pans by the mouse.
    if buttons.pressed(MouseButton::Middle) {
        let d = motion.delta * rig.distance * 0.0016;
        focus += -right * d.x + fwd * d.y;
    }
    focus.x = focus.x.clamp(-260.0, 260.0);
    focus.z = focus.z.clamp(-200.0, 200.0);
    rig.focus = focus;
    if keys.just_pressed(KeyCode::KeyQ) {
        rig.yaw_goal += FRAC_PI_4;
    }
    if keys.just_pressed(KeyCode::KeyE) {
        rig.yaw_goal -= FRAC_PI_4;
    }
    for ev in wheel.read() {
        let step = match ev.unit {
            bevy::input::mouse::MouseScrollUnit::Line => ev.y,
            bevy::input::mouse::MouseScrollUnit::Pixel => ev.y / 40.0,
        };
        rig.distance_goal = (rig.distance_goal * 0.88f32.powf(step)).clamp(60.0, 700.0);
    }
    let k = 1.0 - (-10.0 * dt).exp();
    rig.yaw += (rig.yaw_goal - rig.yaw) * k;
    rig.distance += (rig.distance_goal - rig.distance) * k;
    // Closer in, look a little flatter, as the concepts do.
    rig.pitch = 0.62 + 0.22 * ((rig.distance - 60.0) / 640.0).clamp(0.0, 1.0);
}

fn place(rig: Res<Rig>, mut cam: Single<&mut Transform, With<MainCamera>>) {
    let mut t = rig.transform();
    // Keep the focus height on the ground the camera looks at.
    t.translation.y = t.translation.y.max(8.0);
    **cam = t;
}
