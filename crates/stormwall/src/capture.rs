//! Scripted capture for screenshots without a player.
//!
//! `STORMWALL_CAPTURE=<dir>` builds a wall along the beach with the low
//! spot left in sandbags, starts the storm and saves stills at set times
//! from a few views, then exits. `STORMWALL_STORM=<n>` picks the storm;
//! `STORMWALL_SHOTS=build` stops before the storm (the town in the sun).
//! F12 saves a screenshot at any time.

use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use stormwall_sim::{Phase, Storm, WallKind};

use crate::camera::Rig;
use crate::sim::{Sim, SimSet};
use crate::weather::CallLightning;

pub struct CapturePlugin;

#[derive(Resource)]
struct Script {
    dir: PathBuf,
    frame: u32,
    /// (storm time s, view name, rig)
    shots: Vec<(f64, &'static str, Rig)>,
    next: usize,
    built: bool,
}

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, f12.in_set(SimSet::View));
        let Ok(dir) = std::env::var("STORMWALL_CAPTURE") else {
            return;
        };
        let wide = Rig::default();
        let close = Rig {
            focus: Vec3::new(-20.0, 2.0, 30.0),
            distance: 140.0,
            distance_goal: 140.0,
            ..Rig::default()
        };
        let low = Rig {
            focus: Vec3::new(10.0, 2.0, 15.0),
            distance: 95.0,
            distance_goal: 95.0,
            yaw: std::f32::consts::PI + 0.25,
            yaw_goal: std::f32::consts::PI + 0.25,
            ..Rig::default()
        };
        // The town shots are aimed once the town is known (see `aim`).
        let mut shots = vec![
            (-1.0, "1-build-wide", wide),
            (-1.0, "2-build-close", close),
            (-1.0, "2a-town-square", close),
            (-1.0, "2b-harbour", close),
            (-1.0, "2c-seafront", close),
            (-1.0, "2d-uphill", close),
            (-1.0, "2e-lighthouse", close),
            (35.0, "3-storm-wide", wide),
            (50.0, "4-storm-close", close),
            (60.0, "5-storm-low", low),
            (66.0, "5b-lightning-close", close),
            (75.0, "6-storm-wide", wide),
            (93.0, "7-storm-passing", wide),
        ];
        if std::env::var("STORMWALL_SHOTS").is_ok_and(|s| s == "build") {
            shots.retain(|s| s.0 < 0.0);
        }
        std::fs::create_dir_all(&dir).ok();
        app.insert_resource(Script {
            dir: PathBuf::from(dir),
            frame: 0,
            shots,
            next: 0,
            built: false,
        })
        .add_systems(Update, script.in_set(SimSet::Input));
    }
}

fn f12(keys: Res<ButtonInput<KeyCode>>, mut commands: Commands, mut n: Local<u32>) {
    if keys.just_pressed(KeyCode::F12) {
        *n += 1;
        let name = format!("stormwall-{:03}.png", *n);
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(name));
    }
}

fn script(
    mut commands: Commands,
    mut s: ResMut<Script>,
    mut sim: ResMut<Sim>,
    mut rig: ResMut<Rig>,
    mut exit: MessageWriter<AppExit>,
    mut strike: MessageWriter<CallLightning>,
) {
    s.frame += 1;
    // Headless frames are slow; run the play on a fixed step instead.
    sim.speed = 0;
    if !s.built {
        s.built = true;
        if let Some(n) = std::env::var("STORMWALL_STORM")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        {
            let seed = sim.game.shore.coast.seed;
            sim.game.storm = Storm::nth(n, seed);
        }
        build_demo(&mut sim);
        aim(&mut s.shots, &sim);
    }
    if s.next >= s.shots.len() {
        if s.frame.is_multiple_of(10) {
            exit.write(AppExit::Success);
        }
        return;
    }
    let (at, name, view) = s.shots[s.next];
    // Let the crews finish and the view settle before the build shots.
    let ready = match sim.game.phase {
        Phase::Build { .. } => at < 0.0 && sim.game.orders.is_empty(),
        Phase::Storm { t } => t >= at,
        _ => true,
    };
    if !ready {
        let dt = if matches!(sim.game.phase, Phase::Build { .. }) && at >= 0.0 {
            sim.game.start_storm();
            0.0
        } else {
            0.1
        };
        sim.game.update(dt);
        sim.walls_changed = true;
        return;
    }
    *rig = view;
    // Give the view and the meshes a few frames, then shoot.
    if s.frame % 8 == 7 {
        let path = s.dir.join(format!("{name}.png"));
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
        if name.contains("lightning") {
            strike.write(CallLightning);
        }
        s.next += 1;
    }
}

/// Points the town shots at the square, the harbour, the seafront by the
/// low spot and the church up the slope.
fn aim(shots: &mut [(f64, &'static str, Rig)], sim: &Sim) {
    use std::f32::consts::PI;
    use stormwall_sim::town::{BuildingKind, PavedKind};
    let town = &sim.game.town;
    let coast = &sim.game.shore.coast;
    let paved = |kind: PavedKind| {
        let c = town
            .paved
            .iter()
            .find(|p| p.kind == kind)
            .map_or((0.0, 60.0), |p| p.area.c);
        Vec3::new(c.0 as f32, 3.0, c.1 as f32)
    };
    let view = |focus: Vec3, distance: f32, yaw: f32, pitch: f32| Rig {
        focus,
        distance,
        distance_goal: distance,
        yaw,
        yaw_goal: yaw,
        pitch,
    };
    let harbour = coast.harbour();
    let church = town
        .buildings
        .iter()
        .find(|b| b.kind == BuildingKind::Church)
        .map_or(Vec3::new(0.0, 6.0, 120.0), |b| {
            Vec3::new(b.x as f32, b.floor as f32, b.z as f32 - 14.0)
        });
    let low = coast.low_spot_x as f32;
    for (_, name, rig) in shots.iter_mut() {
        match *name {
            "2a-town-square" => *rig = view(paved(PavedKind::Square), 85.0, PI + 0.5, 0.7),
            "2b-harbour" => {
                let focus = Vec3::new(harbour.x as f32, 1.0, harbour.face as f32 + 4.0);
                // Look in from the open side of the bay.
                *rig = view(focus, 115.0, PI + 0.75 * harbour.bay as f32, 0.62);
            }
            "2c-seafront" => {
                let z = coast.shoreline(low as f64) as f32 + 42.0;
                *rig = view(Vec3::new(low, 2.0, z), 75.0, PI - 0.45, 0.55);
            }
            "2d-uphill" => *rig = view(church, 95.0, PI + 0.35, 0.72),
            "2e-lighthouse" => {
                if let Some(b) = town
                    .buildings
                    .iter()
                    .find(|b| b.kind == BuildingKind::Lighthouse)
                {
                    let focus = Vec3::new(b.x as f32, b.floor as f32 + 6.0, b.z as f32);
                    *rig = view(focus, 120.0, PI + 0.9 * harbour.bay as f32, 0.45);
                }
            }
            _ => {}
        }
    }
}

/// A wall along the top of the beach: concrete, rock on the flanks, and
/// sandbags across the low spot.
fn build_demo(sim: &mut Sim) {
    let g = &mut sim.game;
    g.crews = 400;
    let coast = g.shore.coast.clone();
    let mut last = None;
    let mut x = coast.x.0 + 30.0;
    while x < coast.x.1 - 30.0 {
        let z = coast.shoreline(x) + coast.beach_width - 1.0;
        let c = [x, z];
        if let Some(a) = last {
            let kind = if (x - coast.low_spot_x).abs() < 25.0 {
                WallKind::Sandbags
            } else if x.abs() > 120.0 {
                WallKind::Rock
            } else if x < 0.0 {
                WallKind::Palisade
            } else {
                WallKind::Concrete
            };
            let plan = g.plan_path(&[a, c], kind);
            g.order(&plan, kind);
        }
        last = Some(c);
        x += 7.5;
    }
}
