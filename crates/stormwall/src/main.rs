//! Storm Wall: keep the town behind the wall dry.
//!
//! Each feature is a plugin in its own module; this file only adds them.
//! Controls: left-drag draws a wall of the chosen kind (1-4), R repairs
//! and X demolishes along a drag, Space brings the storm now, Enter goes on
//! after the report. WASD or the screen edge pans, Q/E turns, the wheel
//! zooms. F12 saves a screenshot.
//!
//! `STORMWALL_CAPTURE=<dir>` plays a scripted round headless and saves
//! stills (see `capture.rs`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bodies;
mod build;
mod camera;
mod capture;
mod hud;
mod kitmesh;
mod palette;
mod sea;
mod shapes;
mod sim;
mod spray;
mod terrain;
mod thumbs;
mod townview;
mod wallview;
mod weather;

use bevy::prelude::*;
use bevy::window::PresentMode;

fn main() {
    let (width, height) = std::env::var("STORMWALL_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1600u32, 900u32));
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Storm Wall".into(),
                resolution: (width, height).into(),
                present_mode: PresentMode::AutoVsync,
                ..default()
            }),
            ..default()
        }))
        .add_plugins((
            bodies::BodiesPlugin,
            build::BuildPlugin,
            camera::CameraPlugin,
            capture::CapturePlugin,
            hud::HudPlugin,
            sea::SeaPlugin,
            sim::SimPlugin,
            spray::SprayPlugin,
            terrain::TerrainPlugin,
            thumbs::ThumbsPlugin,
            townview::TownViewPlugin,
            wallview::WallViewPlugin,
            weather::WeatherPlugin,
        ))
        .run();
}
