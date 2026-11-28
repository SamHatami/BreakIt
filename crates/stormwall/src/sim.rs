//! Holds the run ([`stormwall_sim::Game`]) and steps it each frame.

use bevy::prelude::*;
use stormwall_sim::{Game, Phase};

/// The run.
#[derive(Resource)]
pub struct Sim {
    /// The game state.
    pub game: Game,
    /// Play speed: 0 paused, 1 normal, 2 and 3 fast.
    pub speed: u32,
    /// Seconds of play since the start, for effects.
    pub clock: f64,
    /// Set when the tiles changed and the walls must be redrawn.
    pub walls_changed: bool,
}

/// Order of the game's systems in `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum SimSet {
    /// Player input that changes the run.
    Input,
    /// The run advances.
    Step,
    /// Everything drawn from it.
    View,
}

/// Water cell size, m.
pub const DX: f64 = 2.5;

pub struct SimPlugin;

impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        let seed = std::env::var("STORMWALL_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(7);
        app.insert_resource(Sim {
            game: Game::new(seed, DX),
            speed: 1,
            clock: 0.0,
            walls_changed: true,
        })
        .configure_sets(Update, (SimSet::Input, SimSet::Step, SimSet::View).chain())
        .add_systems(
            Update,
            (keys.in_set(SimSet::Input), step.in_set(SimSet::Step)),
        );
    }
}

fn keys(keys: Res<ButtonInput<KeyCode>>, mut sim: ResMut<Sim>) {
    if keys.just_pressed(KeyCode::Space) {
        sim.game.start_storm();
    }
    if keys.just_pressed(KeyCode::Enter) {
        sim.game.next_storm();
    }
    if keys.just_pressed(KeyCode::KeyP) {
        sim.speed = if sim.speed == 0 { 1 } else { 0 };
    }
    if keys.just_pressed(KeyCode::Tab) {
        sim.speed = sim.speed % 3 + 1;
    }
}

fn step(time: Res<Time>, mut sim: ResMut<Sim>) {
    let dt = time.delta_secs_f64().min(0.1) * sim.speed as f64;
    // Fast play only skips the countdown and the storm; the water still
    // takes its fixed steps.
    let before: Vec<f64> = Vec::new();
    drop(before);
    let n = (dt / 0.05).ceil().max(1.0) as usize;
    let tiles_before = tile_signature(&sim.game);
    for _ in 0..n {
        sim.game.update(dt / n as f64);
    }
    sim.clock += dt;
    if tile_signature(&sim.game) != tiles_before || !sim.game.orders.is_empty() {
        sim.walls_changed = true;
    }
    if let Phase::Lost = sim.game.phase {
        sim.speed = sim.speed.min(1);
    }
}

/// A cheap fingerprint of the walls: tiles, breaches and health steps.
fn tile_signature(g: &Game) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for (c, t) in g.shore.tiles.iter().enumerate() {
        if let Some(t) = t {
            let v = c as u64 * 31
                + (t.built * 20.0) as u64 * 7
                + (t.state.health * 10.0) as u64 * 13
                + t.state.breached() as u64;
            h = (h ^ v).wrapping_mul(1099511628211);
        }
    }
    h
}
