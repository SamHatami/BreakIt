//! Runs storms headless and prints what they do: the cost of the water per
//! step, the flooding, and how a wall along the beach holds.
//!
//! `cargo run --release -p stormwall-sim --example storm_run -- [storm] [kind|none] [dx]`

use std::time::Instant;

use stormwall_sim::{Game, Phase, WallKind};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let storm: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let kind = match args.get(2).map(String::as_str) {
        Some("sandbags") => Some(WallKind::Sandbags),
        Some("palisade") => Some(WallKind::Palisade),
        Some("rock") => Some(WallKind::Rock),
        Some("concrete") => Some(WallKind::Concrete),
        _ => None,
    };
    let dx: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2.5);
    let mut g = Game::new(7, dx);
    g.stock = stormwall_sim::Materials::new(99_999, 99_999, 99_999, 99_999);
    g.crews = 1000;
    let grid = g.shore.grid();
    println!(
        "grid {} x {} = {} cells at {dx} m",
        grid.nx,
        grid.nz,
        grid.cells()
    );
    if let Some(kind) = kind {
        // A wall along the top of the beach, end to end.
        let coast = g.shore.coast.clone();
        let mut last = None;
        let mut x = coast.x.0 + 4.0;
        while x < coast.x.1 - 4.0 {
            let z = coast.shoreline(x) + coast.beach_width + 3.0;
            let c = g.cell_at(x, z).unwrap();
            if let Some(a) = last {
                let plan = g.plan(a, c, kind);
                g.order(&plan, kind);
            }
            last = Some(c);
            x += 10.0;
        }
        println!("{} tiles of {:?}", g.orders.len(), kind);
    }
    for _ in 0..storm - 1 {
        g.storm = stormwall_sim::Storm::nth(g.storm.number + 1, 7);
    }
    let s = &g.storm;
    println!(
        "storm {} {}: surge {:.1} m, Hs {:.1} m, Tp {:.1} s",
        s.number, s.name, s.surge, s.wave_height, s.period
    );
    for _ in 0..50 {
        g.update(0.1);
    }
    g.start_storm();
    let t0 = Instant::now();
    let mut steps = 0;
    let mut body_ms = 0.0f64;
    let mut next = 10.0;
    while let Phase::Storm { t } = g.phase {
        g.update(1.0 / 30.0);
        steps += 1;
        body_ms += g.bodies.stats.total_ms as f64;
        if std::env::var("DEBUG").is_ok() {
            if let Some(e) = g.events.first().copied() {
                let stormwall_sim::ShoreEvent::Breach { cell, kind, mode } = e;
                let gr = g.shore.grid();
                let (i, j) = (cell % gr.nx, cell / gr.nx);
                let t = g.shore.tiles[cell].unwrap();
                let (x, z) = gr.centre(i, j);
                println!(
                    "breach t {t:.1} at ({x:.0},{z:.0}) {kind:?} {mode:?} ground {:.2} load {:?}",
                    g.shore.ground[cell],
                    t.load,
                    t = match g.phase {
                        Phase::Storm { t } => t,
                        _ => 0.0,
                    }
                );
                let s = g.shore.water.solver.surface();
                let d = g.shore.water.solver.depth();
                for jj in j.saturating_sub(3)..(j + 3).min(gr.nz) {
                    let row: Vec<String> = (i.saturating_sub(2)..(i + 3).min(gr.nx))
                        .map(|ii| {
                            let c = gr.c(ii, jj);
                            let (u, v) = g.shore.water.solver.cell_velocity(ii, jj);
                            format!(
                                "{:5.2}/{:4.2}/{:+4.1},{:+4.1}{}",
                                s[c],
                                d[c],
                                u,
                                v,
                                if g.shore.tiles[c].is_some() { "W" } else { " " }
                            )
                        })
                        .collect();
                    println!("   {}", row.join(" "));
                }
            }
            g.events.clear();
        }
        if t >= next {
            next += 10.0;
            let flooded = g.town.buildings.iter().filter(|b| b.flooded()).count();
            let breached = g
                .shore
                .tiles
                .iter()
                .flatten()
                .filter(|t| t.state.breached())
                .count();
            let worst = g
                .shore
                .tiles
                .iter()
                .flatten()
                .map(|t| t.state.utilisation)
                .fold(0.0, f64::max);
            let st = g.shore.water.solver.stats();
            if std::env::var("PROFILE").is_ok() {
                let gr = g.shore.grid();
                let su = g.shore.water.solver.surface();
                let mut line = String::new();
                for j in (0..gr.nz).step_by(6) {
                    let (mut sm, mut n) = (0.0, 0);
                    for i in gr.nx / 3..2 * gr.nx / 3 {
                        let c = gr.c(i, j);
                        if g.shore.water.solver.depth()[c] > 0.05 {
                            sm += su[c];
                            n += 1;
                        }
                    }
                    if n > 0 {
                        line += &format!("{:.1} ", sm / n as f64);
                    }
                }
                println!("   profile {line}");
            }
            println!(
                "t {t:5.1}  level {:5.2}  flooded {flooded:3}  breached {breached:3}  worst util {worst:4.2}  substeps {} cg {}  {:.2} ms/step",
                g.shore.still_level,
                st.substeps,
                st.pressure_iterations,
                t0.elapsed().as_secs_f64() * 1e3 / steps as f64
            );
            let b = &g.bodies.stats;
            println!(
                "         bodies: {} clusters ({} awake, {} asleep), {} parts ({} free), {} solves, worst bond {:.2}; {:.2} ms (water forces {:.2}, rapier {:.2}, bonds {:.2}), mean {:.2} ms/step",
                b.clusters, b.awake, b.asleep, b.parts, b.free_parts, b.solves, b.worst,
                b.total_ms, b.water_ms, b.rapier_ms, b.bonds_ms,
                body_ms / steps as f64
            );
        }
    }
    let r = g.report.as_ref().unwrap();
    println!(
        "{:?}: flooded {} collapsed {} standing {} breaches {} damaged {} peak {:.2} m",
        g.phase,
        r.flooded,
        r.collapsed,
        r.standing,
        r.breaches.len(),
        r.damaged,
        r.peak_level
    );
    println!("buildings {}", g.town.buildings.len());
    let kinds = |k: stormwall_sim::parts::AssemblyKind| {
        g.bodies.assemblies().iter().filter(|a| a.kind == k).count()
    };
    use stormwall_sim::parts::AssemblyKind as K;
    println!(
        "assemblies: {} buildings, {} vehicles, {} boats, {} props/piers; {} parts; bodies {:.2} ms/step mean over the storm",
        kinds(K::Building),
        kinds(K::Vehicle),
        kinds(K::Boat),
        kinds(K::Prop) + kinds(K::Pier),
        g.bodies.stats.parts,
        body_ms / steps.max(1) as f64
    );
}
