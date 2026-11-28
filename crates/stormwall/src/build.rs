//! Building: pick a tool, drag along the ground, let go to order the work.
//!
//! 1-4 pick a wall kind, R repairs and X demolishes along the drag; hold
//! Shift while dragging to draw a curve. Walls go at any angle. While
//! dragging, the tiles the wall would take are outlined (green if the stock
//! covers them, red if not, orange where it cannot go) and the HUD shows
//! what it costs in materials and crew time.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use stormwall_sim::{Plan, WallKind};

use crate::camera::MainCamera;
use crate::sim::{Sim, SimSet};

/// What a drag does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Build this kind.
    Wall(WallKind),
    /// Repair damaged tiles.
    Repair,
    /// Take tiles down.
    Demolish,
}

/// The build state the HUD reads.
#[derive(Resource)]
pub struct Builder {
    /// The tool in hand.
    pub tool: Tool,
    /// Cell under the cursor.
    pub hover: Option<usize>,
    /// Cell the drag started on.
    pub start: Option<usize>,
    /// Ground point under the cursor.
    pub hover_at: Option<Vec3>,
    /// Points of the drag so far (the start, and with Shift every few
    /// metres of a freehand curve).
    pub path: Vec<[f64; 2]>,
    /// What the current drag would build.
    pub plan: Option<Plan>,
    /// True while the cursor is over the HUD (no building then).
    pub over_ui: bool,
    /// Last message for the player (why something did not happen).
    pub note: Option<(String, f64)>,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            tool: Tool::Wall(WallKind::Concrete),
            hover: None,
            start: None,
            hover_at: None,
            path: Vec::new(),
            plan: None,
            over_ui: false,
            note: None,
        }
    }
}

pub struct BuildPlugin;

impl Plugin for BuildPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Builder>()
            .add_systems(Update, (keys, aim, drag).chain().in_set(SimSet::Input))
            .add_systems(Update, preview.in_set(SimSet::View));
    }
}

fn keys(keys: Res<ButtonInput<KeyCode>>, mut b: ResMut<Builder>) {
    for (k, kind) in [
        (KeyCode::Digit1, WallKind::Sandbags),
        (KeyCode::Digit2, WallKind::Palisade),
        (KeyCode::Digit3, WallKind::Rock),
        (KeyCode::Digit4, WallKind::Concrete),
    ] {
        if keys.just_pressed(k) {
            b.tool = Tool::Wall(kind);
        }
    }
    if keys.just_pressed(KeyCode::KeyR) {
        b.tool = Tool::Repair;
    }
    if keys.just_pressed(KeyCode::KeyX) {
        b.tool = Tool::Demolish;
    }
    if keys.just_pressed(KeyCode::Escape) {
        b.start = None;
        b.plan = None;
    }
}

/// Where a ray from the camera meets the ground or the walls.
pub fn pick(sim: &Sim, origin: Vec3, dir: Vec3) -> Option<(Vec3, usize)> {
    let shore = &sim.game.shore;
    let g = shore.grid();
    let mut t = 0.0f32;
    while t < 4000.0 {
        let p = origin + dir * t;
        if let Some((i, j)) = g.cell_at(p.x as f64, p.z as f64) {
            let c = g.c(i, j);
            let top = shore.bed_with_walls(c).max(shore.water.solver.surface()[c]) as f32;
            if p.y <= top {
                return Some((p, c));
            }
        } else if p.y < -20.0 {
            return None;
        }
        t += 0.8;
    }
    None
}

fn aim(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    cam: Single<(&Camera, &GlobalTransform), With<MainCamera>>,
    sim: Res<Sim>,
    mut b: ResMut<Builder>,
) {
    b.hover = None;
    b.hover_at = None;
    let Some(w) = window else { return };
    let Some(cursor) = w.cursor_position() else {
        return;
    };
    let (camera, at) = *cam;
    let Ok(ray) = camera.viewport_to_world(at, cursor) else {
        return;
    };
    let hit = pick(&sim, ray.origin, *ray.direction);
    b.hover = hit.map(|(_, c)| c);
    b.hover_at = hit.map(|(p, _)| p);
}

fn drag(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut sim: ResMut<Sim>,
    mut b: ResMut<Builder>,
) {
    if b.over_ui && b.start.is_none() {
        return;
    }
    if buttons.just_pressed(MouseButton::Right) {
        b.start = None;
        b.plan = None;
        b.path.clear();
        return;
    }
    if buttons.just_pressed(MouseButton::Left) {
        b.start = b.hover;
        b.path.clear();
        if let Some(p) = b.hover_at {
            b.path.push([p.x as f64, p.z as f64]);
        }
    }
    let (Some(a), Some(h), Some(at)) = (b.start, b.hover, b.hover_at) else {
        if buttons.just_released(MouseButton::Left) {
            b.start = None;
            b.plan = None;
            b.path.clear();
        }
        return;
    };
    let here = [at.x as f64, at.z as f64];
    // Shift draws a freehand curve: a point every 6 m along the drag.
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if shift {
        if let Some(last) = b.path.last() {
            if (here[0] - last[0]).hypot(here[1] - last[1]) > 6.0 {
                b.path.push(here);
            }
        }
    }
    let mut points = if shift {
        b.path.clone()
    } else {
        b.path.first().copied().into_iter().collect()
    };
    points.push(here);
    b.plan = match b.tool {
        Tool::Wall(kind) => Some(sim.game.plan_path(&points, kind)),
        _ => None,
    };
    if buttons.just_released(MouseButton::Left) {
        let clock = sim.clock;
        let note = match b.tool {
            Tool::Wall(kind) => {
                let plan = b.plan.take().expect("planned above");
                let n = sim.game.order(&plan, kind);
                if plan.cells.is_empty() {
                    plan.blocked
                        .first()
                        .map(|(_, why)| format!("Can't build here: {why}"))
                } else if n < plan.cells.len() {
                    Some(format!(
                        "Only {n} of {} tiles: not enough materials",
                        plan.cells.len()
                    ))
                } else {
                    None
                }
            }
            Tool::Repair => {
                let n = sim.game.repair(a, h);
                (n == 0).then(|| "Nothing to repair there (or not enough materials)".to_string())
            }
            Tool::Demolish => {
                sim.game.demolish(a, h);
                None
            }
        };
        if let Some(n) = note {
            b.note = Some((n, clock));
        }
        sim.walls_changed = true;
        b.start = None;
        b.plan = None;
        b.path.clear();
    }
}

fn preview(sim: Res<Sim>, b: Res<Builder>, mut gizmos: Gizmos) {
    let shore = &sim.game.shore;
    let g = shore.grid();
    let dx = g.dx as f32;
    let outline = |gizmos: &mut Gizmos, c: usize, h: f32, color: Color| {
        let (x, z) = g.centre(c % g.nx, c / g.nx);
        let y = shore.ground[c] as f32;
        gizmos.cube(
            Transform::from_translation(Vec3::new(x as f32, y + h * 0.5, z as f32))
                .with_scale(Vec3::new(dx * 0.96, h.max(0.2), dx * 0.96)),
            color,
        );
    };
    if let Some(plan) = &b.plan {
        let h = match b.tool {
            Tool::Wall(k) => k.spec().height as f32,
            _ => 1.0,
        };
        let ok = if plan.affordable {
            Color::srgb(0.35, 0.95, 0.45)
        } else {
            Color::srgb(0.95, 0.3, 0.25)
        };
        for &c in &plan.cells {
            outline(&mut gizmos, c, h, ok);
        }
        for &(c, _) in &plan.blocked {
            outline(&mut gizmos, c, 0.4, Color::srgb(1.0, 0.6, 0.1));
        }
    } else if let Some(c) = b.hover {
        if b.over_ui {
            return;
        }
        let color = match b.tool {
            Tool::Wall(_) => Color::srgb(0.95, 0.95, 0.95),
            Tool::Repair => Color::srgb(0.3, 0.7, 1.0),
            Tool::Demolish => Color::srgb(1.0, 0.35, 0.3),
        };
        let h = match b.tool {
            Tool::Wall(k) => k.spec().height as f32,
            _ => 1.5,
        };
        outline(&mut gizmos, c, h, color);
    }
    // Tiles in trouble glow red while the storm leans on them.
    for (c, t) in shore.tiles.iter().enumerate() {
        if let Some(t) = t {
            if !t.state.breached() && t.state.utilisation > 0.8 {
                let k = ((t.state.utilisation - 0.8) / 0.6).min(1.0) as f32;
                outline(
                    &mut gizmos,
                    c,
                    t.height() as f32 + 0.3,
                    Color::srgb(1.0, 0.5 * (1.0 - k), 0.1),
                );
            }
        }
    }
}
