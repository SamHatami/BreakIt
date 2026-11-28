//! Scripted performance run: set `BREAKIT_PERF_RUN=<csv file>` and the
//! game turns vsync off, opens a sheet, builds the capture structure,
//! times the build screen and then the test, appends one CSV row per
//! phase and exits. One run is one (sheet, quality, water backend); a
//! script loops over them (see `docs/perf.md`).
//!
//! - `BREAKIT_SHEET=<id>` the sheet (B-01 by default); the structure is the
//!   capture's: the jetty on F-01, the kit road bridge anywhere else.
//! - `BREAKIT_TRUSS=weak` a bare plank that breaks (a collapse with debris).
//! - `BREAKIT_QUALITY=low|medium|high|ultra` the lab preset.
//! - `BREAKIT_WATER=gpu` the water on the GPU.
//! - `BREAKIT_PERF_SIZE=1920x1080` the window's physical size.
//! - `BREAKIT_PERF_LABEL=<text>` free text for the CSV's first column.
//!
//! GPU time per frame is the sum of Bevy's top-level render pass spans
//! (timestamp queries, `RenderDiagnosticsPlugin`, added only here). The
//! water's compute passes are submitted outside the render graph and are
//! not in it; they show in the frame time when the GPU is the bottleneck.

use std::io::Write as _;
use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::window::PresentMode;
use breakit_lab::{LabQuality, LabSettings};
use breakit_render::RenderStats;

use crate::analysis::Simulation;
use crate::build::BuildTool;
use crate::design::{BeamKind, Design};
use crate::flow::{Screen, UiAction};
use crate::scenario::Sheets;

pub struct PerfRunPlugin;

impl Plugin for PerfRunPlugin {
    fn build(&self, app: &mut App) {
        let Ok(out) = std::env::var("BREAKIT_PERF_RUN") else {
            return;
        };
        app.add_plugins(RenderDiagnosticsPlugin)
            .insert_resource(PerfRun {
                out: PathBuf::from(out),
                ..default()
            })
            .add_systems(Startup, setup)
            .add_systems(Last, script);
    }
}

#[derive(Resource, Default)]
struct PerfRun {
    out: PathBuf,
    frame: u32,
    since: u32,
    step: u32,
    real_since: f32,
    samples: Vec<Sample>,
    /// Sum of each top-level GPU pass over the phase, ms, and frames seen.
    passes: Vec<(String, f64, u32)>,
}

#[derive(Clone, Copy)]
struct Sample {
    frame_ms: f32,
    physics_ms: f32,
    visuals_ms: f32,
    gpu_ms: f32,
    steps: f32,
    water_ms: f32,
}

fn setup(mut window: Single<&mut Window>, mut lab: ResMut<LabSettings>) {
    window.present_mode = PresentMode::AutoNoVsync;
    let (w, h) = std::env::var("BREAKIT_PERF_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1920u32, 1080u32));
    window.resolution.set_physical_resolution(w, h);
    if let Some(q) = std::env::var("BREAKIT_QUALITY")
        .ok()
        .and_then(|q| LabQuality::parse(&q))
    {
        lab.set_quality(q);
    }
    if let Ok(over) = std::env::var("BREAKIT_LOOK") {
        override_look(&mut lab.look, &over);
    }
}

/// `BREAKIT_LOOK=ssao=off,dof=off,...`: single knobs of the preset off or
/// changed, for timing what each costs.
fn override_look(look: &mut breakit_lab::Look, spec: &str) {
    use breakit_lab::AntiAlias;
    for kv in spec.split(',').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, "off"));
        let on = !matches!(v, "off" | "0" | "false");
        let n = v.parse::<usize>().ok();
        match k {
            "ssao" if !on => look.ambient_occlusion = None,
            "ssao" => {
                use bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel as Ao;
                look.ambient_occlusion = Some(match v {
                    "low" => Ao::Low,
                    "medium" => Ao::Medium,
                    "ultra" => Ao::Ultra,
                    _ => Ao::High,
                });
            }
            "contact" => look.contact_shadows = on,
            "bloom" => look.bloom = on,
            "dof" if !on => look.dof = None,
            "vignette" => look.vignette = on,
            "shadow_map" => look.shadow_map = n.unwrap_or(look.shadow_map),
            "cascades" => look.cascades = n.unwrap_or(look.cascades),
            "lamps" => look.lamp_lights = n.unwrap_or(look.lamp_lights),
            "lamp_shadows" => look.lamp_shadows = n.unwrap_or(look.lamp_shadows),
            "reflections" => look.reflections = n.unwrap_or(look.reflections),
            "detail" => look.surface_detail = on,
            "aa" => {
                look.anti_alias = match v {
                    "fxaa" => AntiAlias::Fxaa,
                    "smaa" => AntiAlias::Smaa,
                    "taa" => AntiAlias::Taa,
                    _ => AntiAlias::Off,
                }
            }
            _ => warn!("BREAKIT_LOOK: unknown knob {kv}"),
        }
    }
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

#[allow(clippy::too_many_arguments)]
fn script(
    mut run: ResMut<PerfRun>,
    time: Res<Time<Real>>,
    screen: Res<State<Screen>>,
    sheets: Res<Sheets>,
    mut design: ResMut<Design>,
    mut tool: ResMut<BuildTool>,
    sim: Option<Res<Simulation>>,
    perf: Res<crate::perf::Perf>,
    render: Option<Res<RenderStats>>,
    diagnostics: Res<DiagnosticsStore>,
    lab: Res<LabSettings>,
    water: Res<crate::water::WaterBackend>,
    adapter: Option<Res<RenderAdapterInfo>>,
    mut actions: MessageWriter<UiAction>,
    mut exit: MessageWriter<AppExit>,
) {
    run.frame += 1;
    let waited = run.frame - run.since;
    let advance = |r: &mut PerfRun| {
        r.step += 1;
        r.since = r.frame;
        r.real_since = 0.0;
    };
    let sheet = std::env::var("BREAKIT_SHEET").unwrap_or_else(|_| "B-01".into());
    let sample = |r: &mut PerfRun| {
        let mut gpu = 0.0;
        for d in diagnostics.iter() {
            let path = d.path().as_str();
            let parts: Vec<&str> = path.split('/').collect();
            if parts.len() != 3 || parts[0] != "render" || parts[2] != "elapsed_gpu" {
                continue;
            }
            let Some(v) = d.value() else { continue };
            gpu += v;
            match r.passes.iter_mut().find(|p| p.0 == parts[1]) {
                Some(p) => {
                    p.1 += v;
                    p.2 += 1;
                }
                None => r.passes.push((parts[1].to_string(), v, 1)),
            }
        }
        let (steps, water_ms) = perf.steps();
        r.samples.push(Sample {
            steps: steps as f32,
            water_ms,
            frame_ms: time.delta_secs() * 1000.0,
            physics_ms: perf.physics_ms(),
            visuals_ms: render.as_ref().map(|r| r.scene_update_ms).unwrap_or(0.0),
            gpu_ms: gpu as f32,
        });
    };
    let write = |r: &mut PerfRun, phase: &str| {
        let s = std::mem::take(&mut r.samples);
        let passes = std::mem::take(&mut r.passes);
        if s.is_empty() {
            return;
        }
        let n = s.len() as f32;
        let mut ft: Vec<f32> = s.iter().map(|x| x.frame_ms).collect();
        ft.sort_by(f32::total_cmp);
        let mut ph: Vec<f32> = s.iter().map(|x| x.physics_ms).collect();
        ph.sort_by(f32::total_cmp);
        let mut gp: Vec<f32> = s.iter().map(|x| x.gpu_ms).collect();
        gp.sort_by(f32::total_cmp);
        let avg = |f: fn(&Sample) -> f32| s.iter().map(f).sum::<f32>() / n;
        let mut top = passes
            .iter()
            .map(|(name, sum, k)| (name.clone(), sum / *k as f64))
            .collect::<Vec<_>>();
        top.sort_by(|a, b| b.1.total_cmp(&a.1));
        let top: Vec<String> = top
            .iter()
            .take(6)
            .map(|(name, ms)| format!("{name}={ms:.2}"))
            .collect();
        let label = std::env::var("BREAKIT_PERF_LABEL").unwrap_or_default();
        let new = !r.out.exists();
        let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&r.out)
        else {
            error!("perf run: cannot open {}", r.out.display());
            return;
        };
        if new {
            let _ = writeln!(
                f,
                "label,adapter,sheet,quality,water,phase,frames,avg_ms,p50_ms,p95_ms,p99_ms,max_ms,physics_avg_ms,physics_p95_ms,visuals_avg_ms,steps_avg,water_avg_ms,gpu_avg_ms,gpu_p95_ms,top_gpu_passes"
            );
        }
        let adapter = adapter.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        let _ = writeln!(
            f,
            "{label},{adapter},{sheet},{},{:?},{phase},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{}",
            lab.quality.name(),
            *water,
            s.len(),
            avg(|x| x.frame_ms),
            percentile(&ft, 0.5),
            percentile(&ft, 0.95),
            percentile(&ft, 0.99),
            ft.last().copied().unwrap_or(0.0),
            avg(|x| x.physics_ms),
            percentile(&ph, 0.95),
            avg(|x| x.visuals_ms),
            avg(|x| x.steps),
            avg(|x| x.water_ms),
            avg(|x| x.gpu_ms),
            percentile(&gp, 0.95),
            top.join(" "),
        );
        // Every render diagnostic (all spans, nested ones too, and the
        // pipeline statistics where the adapter has them) to a side file.
        let mut side = r.out.clone().into_os_string();
        side.push(".diag.txt");
        if let Ok(mut d) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&side)
        {
            for diag in diagnostics.iter() {
                let path = diag.path().as_str();
                if let (true, Some(v)) = (path.starts_with("render/"), diag.average()) {
                    let _ = writeln!(d, "{label}\t{phase}\t{path}\t{v:.3}");
                }
            }
        }
        info!("perf run: wrote {phase} ({} frames)", s.len());
    };
    match run.step {
        // Shaders compile on the first frames.
        0 if waited >= 120 => {
            let i = sheets.all.iter().position(|s| s.id == sheet).unwrap_or(0);
            actions.write(UiAction::SelectSheet(i));
            advance(&mut run);
        }
        1 if waited >= 10 => {
            actions.write(UiAction::OpenBrief);
            advance(&mut run);
        }
        2 if waited >= 20 && *screen.get() == Screen::Brief => {
            actions.write(UiAction::StartBuild);
            advance(&mut run);
        }
        3 if waited >= 20 && *screen.get() == Screen::Build => {
            let chord = BeamKind::part("steel-tube-l");
            if sheet == "F-01" {
                crate::capture::build_jetty(&mut design, chord);
            } else if std::env::var("BREAKIT_TRUSS").as_deref() == Ok("weak") {
                crate::capture::build_plank(&mut design);
            } else {
                design.place_road_bridge(chord);
            }
            tool.selected_beam = None;
            advance(&mut run);
        }
        // Let new pipelines compile, then time the build screen.
        4 if waited >= 120 => advance(&mut run),
        5 => {
            run.real_since += time.delta_secs();
            sample(&mut run);
            if run.real_since >= 4.0 {
                write(&mut run, "build");
                actions.write(UiAction::RunTest);
                advance(&mut run);
            }
        }
        6 => {
            run.real_since += time.delta_secs();
            let t = sim.as_ref().map(|s| s.time()).unwrap_or(0.0);
            let testing = *screen.get() == Screen::Test;
            if testing && t >= 1.0 {
                sample(&mut run);
            }
            if !testing && waited > 30 || t >= 9.0 || run.real_since >= 30.0 {
                write(&mut run, "test");
                advance(&mut run);
            }
        }
        7 => {
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}
