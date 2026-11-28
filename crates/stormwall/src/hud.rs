//! The HUD: the storm card (top left), materials and crews (top right),
//! the build bar (bottom), town status (bottom right), the report after a
//! storm and short notes.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use stormwall_sim::{Materials, Phase, WallKind, CATALOGUE};

use crate::build::{Builder, Tool};
use crate::sim::{Sim, SimSet};

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(
            Update,
            (buttons.in_set(SimSet::Input), refresh.in_set(SimSet::View)),
        );
    }
}

const PANEL: Color = Color::srgba(0.07, 0.1, 0.14, 0.82);
const INK: Color = Color::srgb(0.92, 0.95, 0.97);
const DIM: Color = Color::srgb(0.62, 0.7, 0.78);
const ACCENT: Color = Color::srgb(0.98, 0.72, 0.25);
const ALERT: Color = Color::srgb(1.0, 0.38, 0.3);

#[derive(Component)]
enum Field {
    StormTitle,
    StormBody,
    Countdown,
    Stock,
    Queue,
    Town,
    Note,
    Report,
    Cost,
}

#[derive(Component)]
struct ToolButton(Tool);

#[derive(Component)]
struct ReportPanel;

fn text(s: &str, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(s),
        TextFont::from_font_size(size),
        TextColor(color),
    )
}

fn panel(node: Node) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(px(14), px(10)),
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
            border_radius: BorderRadius::all(px(8)),
            ..node
        },
        BackgroundColor(PANEL),
        BlocksPointer,
    )
}

fn spawn(mut commands: Commands) {
    // Storm card.
    commands
        .spawn(panel(Node {
            position_type: PositionType::Absolute,
            left: px(16),
            top: px(16),
            min_width: px(270),
            ..default()
        }))
        .with_children(|p| {
            p.spawn((text("", 13.0, DIM), Field::StormTitle));
            p.spawn((text("", 15.0, INK), Field::StormBody));
            p.spawn((text("", 22.0, ACCENT), Field::Countdown));
        });
    // Materials and crews.
    commands
        .spawn(panel(Node {
            position_type: PositionType::Absolute,
            right: px(16),
            top: px(16),
            min_width: px(230),
            ..default()
        }))
        .with_children(|p| {
            p.spawn((text("", 15.0, INK), Field::Stock));
            p.spawn((text("", 13.0, DIM), Field::Queue));
        });
    // Town status.
    commands
        .spawn(panel(Node {
            position_type: PositionType::Absolute,
            right: px(16),
            bottom: px(16),
            min_width: px(210),
            ..default()
        }))
        .with_children(|p| {
            p.spawn((text("", 14.0, INK), Field::Town));
        });
    // Build bar.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: px(16),
            bottom: px(16),
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            ..default()
        })
        .with_children(|p| {
            p.spawn((text("", 14.0, INK), Field::Cost, BackgroundColor(PANEL)));
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: px(6),
                ..default()
            })
            .with_children(|row| {
                let mut tools: Vec<(Tool, String, String)> = CATALOGUE
                    .iter()
                    .enumerate()
                    .map(|(k, s)| {
                        (
                            Tool::Wall(s.kind),
                            format!("{} {}", k + 1, s.name),
                            format!(
                                "{}\n{:.0} s  {:.1} m high",
                                cost_line(&s.cost),
                                s.build_time,
                                s.height
                            ),
                        )
                    })
                    .collect();
                tools.push((Tool::Repair, "R Repair".into(), "drag over damage".into()));
                tools.push((Tool::Demolish, "X Demolish".into(), "drag to remove".into()));
                for (tool, name, sub) in tools {
                    row.spawn((
                        ToolButton(tool),
                        Node {
                            padding: UiRect::axes(px(10), px(8)),
                            flex_direction: FlexDirection::Column,
                            min_width: px(128),
                            border: UiRect::all(px(2)),
                            border_radius: BorderRadius::all(px(8)),
                            ..default()
                        },
                        BackgroundColor(PANEL),
                        BorderColor::all(Color::NONE),
                    ))
                    .with_children(|b| {
                        b.spawn(text(&name, 15.0, INK));
                        b.spawn(text(&sub, 12.0, DIM));
                    });
                }
            });
        });
    // A note in the middle top.
    commands.spawn((
        text("", 16.0, ACCENT),
        Field::Note,
        Node {
            position_type: PositionType::Absolute,
            top: px(20),
            left: percent(35),
            ..default()
        },
    ));
    // The report.
    commands
        .spawn((
            ReportPanel,
            panel(Node {
                position_type: PositionType::Absolute,
                left: percent(32),
                top: percent(24),
                min_width: px(420),
                ..default()
            }),
            Visibility::Hidden,
        ))
        .with_children(|p| {
            p.spawn((text("", 16.0, INK), Field::Report));
        });
}

fn cost_line(c: &Materials) -> String {
    let mut parts = Vec::new();
    for (v, n) in [
        (c.sand, "sand"),
        (c.timber, "timber"),
        (c.stone, "stone"),
        (c.concrete, "concrete"),
    ] {
        if v > 0 {
            parts.push(format!("{v} {n}"));
        }
    }
    parts.join(" + ")
}

fn clock(s: f64) -> String {
    let s = s.max(0.0).ceil() as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A panel that keeps clicks away from the scene.
#[derive(Component)]
struct BlocksPointer;

/// Hit-tests the HUD (Bevy 0.20 deprecates `Interaction`): picks the tool
/// under a click, and tells the builder when the cursor is over a panel.
fn buttons(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mouse: Res<ButtonInput<MouseButton>>,
    nodes: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
        Option<&ToolButton>,
        Has<BlocksPointer>,
    )>,
    mut q: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &ToolButton,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
    mut b: ResMut<Builder>,
) {
    let cursor = window.and_then(|w| w.physical_cursor_position());
    let mut over = false;
    let mut clicked = None;
    if let Some(p) = cursor {
        for (node, tf, vis, tool, blocks) in &nodes {
            if !vis.get() || !(tool.is_some() || blocks) || !node.contains_point(*tf, p) {
                continue;
            }
            over = true;
            if let Some(t) = tool {
                clicked = Some(t.0);
            }
        }
    }
    b.over_ui = over;
    if mouse.just_pressed(MouseButton::Left) {
        if let Some(t) = clicked {
            b.tool = t;
        }
    }
    for (node, tf, tb, mut bg, mut border) in &mut q {
        let hovered = cursor.is_some_and(|p| node.contains_point(*tf, p));
        let chosen = b.tool == tb.0;
        bg.0 = if chosen {
            Color::srgba(0.16, 0.34, 0.52, 0.92)
        } else if hovered {
            Color::srgba(0.12, 0.18, 0.25, 0.9)
        } else {
            PANEL
        };
        *border = BorderColor::all(if chosen { ACCENT } else { Color::NONE });
    }
}

fn refresh(
    sim: Res<Sim>,
    b: Res<Builder>,
    mut fields: Query<(&Field, &mut Text, &mut TextColor)>,
    mut report: Single<&mut Visibility, With<ReportPanel>>,
) {
    let g = &sim.game;
    let s = &g.storm;
    let wind_kmh = s.wind * 3.6;
    let (total, ok) = g.town.standing_value();
    let houses = g.town.buildings.len();
    let standing = g.town.buildings.iter().filter(|b| !b.collapsed()).count();
    let flooded = g
        .town
        .buildings
        .iter()
        .filter(|b| b.flooded() && !b.collapsed())
        .count();
    **report = if matches!(g.phase, Phase::Report | Phase::Lost) {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for (f, mut t, mut color) in &mut fields {
        let s2 = match f {
            Field::StormTitle => match g.phase {
                Phase::Build { .. } => format!("INCOMING STORM {}", s.number),
                Phase::Storm { .. } => format!("STORM {} IS HERE", s.number),
                _ => format!("STORM {} IS OVER", s.number),
            },
            Field::StormBody => format!(
                "{}\nWave height  {:.1} m\nStorm surge  +{:.1} m\nWind  {:.0} km/h\nSea level now  {:+.1} m",
                s.name, s.wave_height, s.surge, wind_kmh, g.shore.still_level
            ),
            Field::Countdown => match g.phase {
                Phase::Build { left } => {
                    color.0 = if left < 20.0 { ALERT } else { ACCENT };
                    format!("Impact in {}   (Space: now)", clock(left))
                }
                Phase::Storm { t } => {
                    color.0 = ALERT;
                    let e = s.envelope(t);
                    let stage = if t < 0.3 * s.duration {
                        "building"
                    } else if e >= 1.0 {
                        "at its peak"
                    } else {
                        "easing"
                    };
                    format!("Storm {stage}, {} left", clock(s.duration - t))
                }
                Phase::Report => {
                    color.0 = ACCENT;
                    "Enter: build for the next storm".into()
                }
                Phase::Lost => {
                    color.0 = ALERT;
                    "The town is lost".into()
                }
            },
            Field::Stock => format!(
                "Sand {}   Timber {}\nStone {}   Concrete {}",
                g.stock.sand, g.stock.timber, g.stock.stone, g.stock.concrete
            ),
            Field::Queue => {
                let work = g.queued_work();
                let per = work / g.crews.max(1) as f64;
                format!(
                    "{} crews, {} jobs queued\nAbout {} of work left{}",
                    g.crews,
                    g.orders.len(),
                    clock(per),
                    match g.phase {
                        Phase::Build { left } if per > left => "\nNot all of it before the storm!",
                        _ => "",
                    }
                )
            }
            Field::Town => format!(
                "TOWN\nHouses standing  {standing}/{houses}\nFlooded now  {flooded}\nTown kept  {}%",
                (100 * ok).checked_div(total).unwrap_or(100)
            ),
            Field::Note => match &b.note {
                Some((n, at)) if sim.clock - at < 3.0 => n.clone(),
                _ => String::new(),
            },
            Field::Cost => match (&b.plan, b.tool) {
                (Some(p), Tool::Wall(k)) => {
                    color.0 = if p.affordable { INK } else { ALERT };
                    format!(
                        "{} tiles of {}: {}, {:.0} crew-seconds{}",
                        p.cells.len(),
                        k.spec().name,
                        cost_line(&p.cost),
                        p.time,
                        if p.affordable { "" } else { "  (not enough materials)" }
                    )
                }
                (_, Tool::Wall(k)) => {
                    color.0 = DIM;
                    format!("{}: {}", k.spec().name, k.spec().blurb)
                }
                _ => String::new(),
            },
            Field::Report => match &g.report {
                Some(r) if matches!(g.phase, Phase::Report | Phase::Lost) => {
                    let mut by: Vec<(WallKind, &str, usize)> = Vec::new();
                    for (k, m) in &r.breaches {
                        match by.iter_mut().find(|e| e.0 == *k && e.1 == m.label()) {
                            Some(e) => e.2 += 1,
                            None => by.push((*k, m.label(), 1)),
                        }
                    }
                    let lines: Vec<String> = by
                        .iter()
                        .map(|(k, m, n)| format!("  {n} tiles of {} {m}", k.spec().name.to_lowercase()))
                        .collect();
                    format!(
                        "STORM {} REPORT\n\nHighest water at the wall  {:+.1} m\nHouses flooded  {}\nHouses destroyed  {}\nHouses standing  {}\n\nWall breaches{}\n{}\nDamaged tiles  {}\n\nThe town sends  {}\n\n{}",
                        r.storm,
                        r.peak_level,
                        r.flooded,
                        r.collapsed,
                        r.standing,
                        if lines.is_empty() { "  none" } else { "" },
                        lines.join("\n"),
                        r.damaged,
                        cost_line(&r.income),
                        if g.phase == Phase::Lost { "Too much of the town is gone." } else { "Press Enter to prepare for the next storm." }
                    )
                }
                _ => String::new(),
            },
        };
        if t.0 != s2 {
            t.0 = s2;
        }
    }
}
