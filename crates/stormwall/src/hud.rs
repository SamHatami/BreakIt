//! The HUD, after the concept art: little text, pictures instead.
//!
//! - Top left: the storm card (name, a severity bar, four read-outs, the
//!   countdown).
//! - Top centre: the materials as icons with counts, and the crews' work
//!   as a bar against the time left.
//! - Top right: play speed.
//! - Bottom centre: the build bar, one rendered thumbnail per wall kind and
//!   tool; hovering one shows its cost and build time above the bar.
//! - Bottom right: town status as bars.
//! - The report after a storm, in the middle.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use stormwall_sim::{Materials, Phase, WallKind, CATALOGUE};

use crate::build::{Builder, Tool};
use crate::sim::{Sim, SimSet};
use crate::thumbs::{Thumb, Thumbs};

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(
            Update,
            (pointer.in_set(SimSet::Input), refresh.in_set(SimSet::View)),
        );
    }
}

const PANEL: Color = Color::srgba(0.06, 0.09, 0.13, 0.84);
const RAISED: Color = Color::srgba(0.11, 0.16, 0.22, 0.92);
const CHOSEN: Color = Color::srgba(0.17, 0.36, 0.56, 0.95);
const INK: Color = Color::srgb(0.93, 0.95, 0.97);
const DIM: Color = Color::srgb(0.6, 0.68, 0.76);
const ACCENT: Color = Color::srgb(0.98, 0.72, 0.25);
const ALERT: Color = Color::srgb(1.0, 0.36, 0.3);
const GOOD: Color = Color::srgb(0.35, 0.85, 0.45);
const WATER: Color = Color::srgb(0.3, 0.62, 1.0);

/// Text that the refresh system rewrites.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Field {
    StormKicker,
    StormName,
    Waves,
    Surge,
    Wind,
    Rain,
    Countdown,
    Stock(usize),
    Tip,
    Note,
    Report,
}

/// A bar whose width the refresh system sets.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Bar {
    Severity,
    Work,
    Time,
    Kept,
    Damage,
    Flooding,
}

#[derive(Component)]
struct ToolButton(Tool);

#[derive(Component)]
struct SpeedButton(u32);

#[derive(Component)]
struct BlocksPointer;

#[derive(Component)]
struct ReportPanel;

#[derive(Component)]
struct TipPanel;

/// Which tool button the cursor is over.
#[derive(Resource, Default)]
struct Hover(Option<Tool>);

fn text(s: &str, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(s),
        TextFont::from_font_size(size),
        TextColor(color),
    )
}

/// The look every panel starts from; a caller's fields win.
fn card() -> Node {
    Node {
        padding: UiRect::axes(px(14), px(10)),
        flex_direction: FlexDirection::Column,
        row_gap: px(4),
        border_radius: BorderRadius::all(px(10)),
        ..default()
    }
}

fn panel(node: Node) -> impl Bundle {
    (node, BackgroundColor(PANEL), BlocksPointer)
}

fn row(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        column_gap: px(gap),
        ..default()
    }
}

/// A labelled meter: a track with a fill whose width the refresh sets.
fn meter(p: &mut ChildSpawnerCommands, label: &str, bar: Bar, color: Color, width: f32) {
    p.spawn(row(8.0)).with_children(|r| {
        if !label.is_empty() {
            r.spawn((
                text(label, 13.0, DIM),
                Node {
                    width: px(78),
                    ..default()
                },
            ));
        }
        r.spawn((
            Node {
                width: px(width),
                height: px(8),
                border_radius: BorderRadius::all(px(4)),
                ..default()
            },
            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.12)),
        ))
        .with_children(|t| {
            t.spawn((
                bar,
                Node {
                    width: percent(0),
                    height: percent(100),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(color),
            ));
        });
    });
}

/// A read-out: dim label, bright value.
fn readout(p: &mut ChildSpawnerCommands, label: &str, field: Field) {
    p.spawn(Node {
        flex_direction: FlexDirection::Row,
        justify_content: JustifyContent::SpaceBetween,
        column_gap: px(18),
        ..default()
    })
    .with_children(|r| {
        r.spawn(text(label, 14.0, DIM));
        r.spawn((text("", 14.0, INK), field));
    });
}

fn spawn(mut commands: Commands, thumbs: Res<Thumbs>) {
    commands.init_resource::<Hover>();

    // Storm card.
    commands
        .spawn(panel(Node {
            position_type: PositionType::Absolute,
            left: px(16),
            top: px(16),
            width: px(250),
            ..card()
        }))
        .with_children(|p| {
            p.spawn((text("", 12.0, DIM), Field::StormKicker));
            p.spawn((text("", 21.0, INK), Field::StormName));
            meter(p, "", Bar::Severity, ALERT, 222.0);
            p.spawn(Node {
                height: px(4),
                ..default()
            });
            readout(p, "Waves", Field::Waves);
            readout(p, "Surge", Field::Surge);
            readout(p, "Wind", Field::Wind);
            readout(p, "Rain", Field::Rain);
            p.spawn(Node {
                height: px(4),
                ..default()
            });
            p.spawn((text("", 20.0, ACCENT), Field::Countdown));
        });

    // Materials and work.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(16),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|centre| {
            centre
                .spawn(panel(Node {
                    padding: UiRect::axes(px(16), px(8)),
                    ..card()
                }))
                .with_children(|p| {
                    p.spawn(row(18.0)).with_children(|r| {
                        for (k, t) in [Thumb::Sand, Thumb::Timber, Thumb::Stone, Thumb::Concrete]
                            .into_iter()
                            .enumerate()
                        {
                            r.spawn(row(4.0)).with_children(|m| {
                                m.spawn((
                                    ImageNode::new(thumbs.get(t)),
                                    Node {
                                        width: px(40),
                                        height: px(30),
                                        ..default()
                                    },
                                ));
                                m.spawn((text("", 18.0, INK), Field::Stock(k)));
                            });
                        }
                    });
                    meter(p, "Crew work", Bar::Work, ACCENT, 250.0);
                    meter(p, "Time left", Bar::Time, WATER, 250.0);
                });
        });

    // Play speed.
    commands
        .spawn(panel(Node {
            position_type: PositionType::Absolute,
            right: px(16),
            top: px(16),
            flex_direction: FlexDirection::Row,
            column_gap: px(6),
            padding: UiRect::all(px(6)),
            ..card()
        }))
        .with_children(|p| {
            for (s, label) in [(0u32, "II"), (1, ">"), (2, ">>"), (3, ">>>")] {
                p.spawn((
                    SpeedButton(s),
                    Node {
                        width: px(44),
                        height: px(32),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(RAISED),
                ))
                .with_children(|b| {
                    b.spawn(text(label, 16.0, INK));
                });
            }
        });

    // Town status.
    commands
        .spawn(panel(Node {
            position_type: PositionType::Absolute,
            right: px(16),
            bottom: px(16),
            ..card()
        }))
        .with_children(|p| {
            p.spawn(text("Town", 15.0, INK));
            meter(p, "Kept", Bar::Kept, GOOD, 120.0);
            meter(p, "Damage", Bar::Damage, ACCENT, 120.0);
            meter(p, "Flooding", Bar::Flooding, WATER, 120.0);
        });

    // Build bar with its tip above it.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: px(16),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(8),
            ..default()
        })
        .with_children(|col| {
            col.spawn((
                TipPanel,
                panel(Node {
                    padding: UiRect::axes(px(12), px(6)),
                    ..card()
                }),
                Visibility::Hidden,
            ))
            .with_children(|p| {
                p.spawn((text("", 14.0, INK), Field::Tip));
            });
            col.spawn(panel(Node {
                flex_direction: FlexDirection::Row,
                column_gap: px(8),
                padding: UiRect::all(px(8)),
                ..card()
            }))
            .with_children(|bar| {
                let mut tools: Vec<(Tool, Thumb, String)> = CATALOGUE
                    .iter()
                    .enumerate()
                    .map(|(k, s)| {
                        (
                            Tool::Wall(s.kind),
                            Thumb::Wall(s.kind),
                            format!("{} {}", k + 1, short(s.kind)),
                        )
                    })
                    .collect();
                tools.push((Tool::Repair, Thumb::Repair, "R Repair".into()));
                tools.push((Tool::Demolish, Thumb::Demolish, "X Remove".into()));
                for (tool, thumb, label) in tools {
                    bar.spawn((
                        ToolButton(tool),
                        Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            padding: UiRect::all(px(4)),
                            border: UiRect::all(px(2)),
                            border_radius: BorderRadius::all(px(8)),
                            ..default()
                        },
                        BackgroundColor(RAISED),
                        BorderColor::all(Color::NONE),
                    ))
                    .with_children(|b| {
                        b.spawn((
                            ImageNode::new(thumbs.get(thumb)),
                            Node {
                                width: px(96),
                                height: px(72),
                                ..default()
                            },
                        ));
                        b.spawn(text(&label, 13.0, INK));
                    });
                }
            });
        });

    // A note in the middle.
    commands.spawn((
        text("", 16.0, ACCENT),
        Field::Note,
        Node {
            position_type: PositionType::Absolute,
            top: px(120),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
    ));

    // The report.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: percent(22),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|c| {
            c.spawn((
                ReportPanel,
                panel(Node {
                    min_width: px(380),
                    padding: UiRect::all(px(20)),
                    ..card()
                }),
                Visibility::Hidden,
            ))
            .with_children(|p| {
                p.spawn((text("", 16.0, INK), Field::Report));
            });
        });
}

fn short(k: WallKind) -> &'static str {
    match k {
        WallKind::Sandbags => "Sandbags",
        WallKind::Palisade => "Palisade",
        WallKind::Rock => "Rock",
        WallKind::Concrete => "Seawall",
    }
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

/// Hit-tests the HUD (Bevy 0.20 deprecates `Interaction`): picks the tool
/// or speed under a click, and tells the builder when the cursor is over a
/// panel so the click does not build.
fn pointer(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mouse: Res<ButtonInput<MouseButton>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksPointer>>,
    mut tools: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            &ToolButton,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        Without<SpeedButton>,
    >,
    mut speeds: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            &SpeedButton,
            &mut BackgroundColor,
        ),
        Without<ToolButton>,
    >,
    mut b: ResMut<Builder>,
    mut sim: ResMut<Sim>,
    mut hover: ResMut<Hover>,
) {
    let cursor = window.and_then(|w| w.physical_cursor_position());
    let inside = |node: &ComputedNode, tf: &UiGlobalTransform| {
        cursor.is_some_and(|p| node.contains_point(*tf, p))
    };
    b.over_ui = nodes.iter().any(|(n, tf, vis)| vis.get() && inside(n, tf));
    let click = mouse.just_pressed(MouseButton::Left);
    hover.0 = None;
    for (node, tf, tb, mut bg, mut border) in &mut tools {
        let over = inside(node, tf);
        if over {
            hover.0 = Some(tb.0);
            if click {
                b.tool = tb.0;
            }
        }
        let chosen = b.tool == tb.0;
        bg.0 = if chosen {
            CHOSEN
        } else if over {
            Color::srgba(0.15, 0.22, 0.3, 0.95)
        } else {
            RAISED
        };
        *border = BorderColor::all(if chosen { ACCENT } else { Color::NONE });
    }
    for (node, tf, sb, mut bg) in &mut speeds {
        if inside(node, tf) && click {
            sim.speed = sb.0;
        }
        bg.0 = if sim.speed == sb.0 { CHOSEN } else { RAISED };
    }
}

fn refresh(
    sim: Res<Sim>,
    b: Res<Builder>,
    hover: Res<Hover>,
    mut fields: Query<(&Field, &mut Text, &mut TextColor)>,
    mut bars: Query<(&Bar, &mut Node)>,
    mut report: Single<&mut Visibility, (With<ReportPanel>, Without<TipPanel>)>,
    mut tip: Single<&mut Visibility, (With<TipPanel>, Without<ReportPanel>)>,
) {
    let g = &sim.game;
    let s = &g.storm;
    let houses = g.town.buildings.len().max(1) as f32;
    let (total, ok) = g.town.standing_value();
    let collapsed = g.town.buildings.iter().filter(|b| b.collapsed()).count() as f32;
    let damaged = g
        .town
        .buildings
        .iter()
        .map(|b| b.damage as f32)
        .sum::<f32>();
    let flooded = g
        .town
        .buildings
        .iter()
        .filter(|b| b.flooded() && !b.collapsed())
        .count() as f32;
    let show_report = matches!(g.phase, Phase::Report | Phase::Lost);
    **report = if show_report {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };

    // The tip: what the hovered (or chosen, while dragging) tool costs.
    let tip_tool = hover.0.or(b.plan.as_ref().map(|_| b.tool));
    **tip = if tip_tool.is_some() {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };

    let work = g.queued_work() / g.crews.max(1) as f64;
    let total_time = if s.number == 1 {
        stormwall_sim::game::FIRST_COUNTDOWN
    } else {
        stormwall_sim::game::COUNTDOWN
    };
    let left = match g.phase {
        Phase::Build { left } => left,
        _ => 0.0,
    };
    for (bar, mut node) in &mut bars {
        let f = match bar {
            Bar::Severity => (s.wave_height / 4.5).min(1.0) as f32,
            Bar::Work => (work / total_time).min(1.0) as f32,
            Bar::Time => (left / total_time).clamp(0.0, 1.0) as f32,
            Bar::Kept => (ok as f32 / total.max(1) as f32).min(1.0),
            Bar::Damage => ((damaged + collapsed) / houses).min(1.0),
            Bar::Flooding => (flooded / houses).min(1.0),
        };
        let w = percent(100.0 * f);
        if node.width != w {
            node.width = w;
        }
    }

    for (f, mut t, mut color) in &mut fields {
        let new = match *f {
            Field::StormKicker => match g.phase {
                Phase::Build { .. } => format!("INCOMING STORM {}", s.number),
                Phase::Storm { .. } => format!("STORM {}", s.number),
                _ => format!("STORM {} PASSED", s.number),
            },
            Field::StormName => s.name.clone(),
            Field::Waves => format!("{:.1} m", s.wave_height),
            Field::Surge => format!("+{:.1} m", s.surge),
            Field::Wind => format!("{:.0} km/h", s.wind * 3.6),
            Field::Rain => match s.number {
                1 => "Moderate".into(),
                2 | 3 => "Heavy".into(),
                _ => "Torrential".into(),
            },
            Field::Countdown => match g.phase {
                Phase::Build { left } => {
                    color.0 = if left < 20.0 { ALERT } else { ACCENT };
                    format!("Impact in {}", clock(left))
                }
                Phase::Storm { t } => {
                    color.0 = ALERT;
                    format!("Passes in {}", clock(s.duration - t))
                }
                Phase::Report => {
                    color.0 = ACCENT;
                    "Enter: next storm".into()
                }
                Phase::Lost => {
                    color.0 = ALERT;
                    "Town lost".into()
                }
            },
            Field::Stock(k) => {
                let v = [
                    g.stock.sand,
                    g.stock.timber,
                    g.stock.stone,
                    g.stock.concrete,
                ][k];
                v.to_string()
            }
            Field::Tip => match (&b.plan, tip_tool) {
                (Some(p), Some(Tool::Wall(_))) => {
                    color.0 = if p.affordable { INK } else { ALERT };
                    format!(
                        "{} tiles   {}   {:.0} crew-s",
                        p.cells.len(),
                        cost_line(&p.cost),
                        p.time
                    )
                }
                (_, Some(Tool::Wall(k))) => {
                    color.0 = INK;
                    let sp = k.spec();
                    format!(
                        "{}   {} per 2.5 m   {:.0} s   {:.1} m high",
                        sp.name,
                        cost_line(&sp.cost),
                        sp.build_time,
                        sp.height
                    )
                }
                (_, Some(Tool::Repair)) => {
                    color.0 = INK;
                    "Repair: drag over damaged wall".into()
                }
                (_, Some(Tool::Demolish)) => {
                    color.0 = INK;
                    "Remove: drag over wall, unstarted work is refunded".into()
                }
                _ => String::new(),
            },
            Field::Note => match &b.note {
                Some((n, at)) if sim.clock - at < 3.0 => n.clone(),
                _ => String::new(),
            },
            Field::Report => match &g.report {
                Some(r) if show_report => {
                    let mut by: Vec<(WallKind, &str, usize)> = Vec::new();
                    for (k, m) in &r.breaches {
                        match by.iter_mut().find(|e| e.0 == *k && e.1 == m.label()) {
                            Some(e) => e.2 += 1,
                            None => by.push((*k, m.label(), 1)),
                        }
                    }
                    let lines: Vec<String> = by
                        .iter()
                        .map(|(k, m, n)| format!("  {n} x {} {m}", short(*k).to_lowercase()))
                        .collect();
                    format!(
                        "STORM {} REPORT\n\nPeak water at the wall   {:+.1} m\nHouses flooded   {}\nHouses destroyed   {}\nHouses standing   {}\n\nBreaches{}\n{}\n\nThe town sends   {}\n\n{}",
                        r.storm,
                        r.peak_level,
                        r.flooded,
                        r.collapsed,
                        r.standing,
                        if lines.is_empty() { "   none" } else { "" },
                        lines.join("\n"),
                        cost_line(&r.income),
                        if g.phase == Phase::Lost { "Too much of the town is gone." } else { "Enter: prepare for the next storm" }
                    )
                }
                _ => String::new(),
            },
        };
        if t.0 != new {
            t.0 = new;
        }
    }
}
