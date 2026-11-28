//! What the rigid bodies cost with the full town, through an unwalled
//! storm that floods and breaks it.
//!
//! `cargo run --release -p stormwall-sim --example bodies_bench -- [storm]`

use stormwall_sim::{Game, Phase};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let storm: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let mut g = Game::new(7, 2.5);
    println!(
        "{} buildings, {} vehicles, {} props, {} piers: {} assemblies, {} parts",
        g.town.buildings.len(),
        g.town.vehicles.len(),
        g.town.props.len(),
        g.town.piers.len(),
        g.bodies.assemblies().len(),
        g.bodies
            .assemblies()
            .iter()
            .map(|a| a.parts.len())
            .sum::<usize>()
    );
    for _ in 1..storm {
        g.storm = stormwall_sim::Storm::nth(g.storm.number + 1, 7);
    }
    for _ in 0..30 {
        g.update(0.1);
    }
    println!(
        "build phase: {:.2} ms per body step",
        g.bodies.stats.total_ms
    );
    g.start_storm();
    let (mut steps, mut sum, mut worst) = (0usize, 0.0f64, 0.0f32);
    let mut next = 10.0;
    while let Phase::Storm { t } = g.phase {
        g.update(1.0 / 30.0);
        let b = g.bodies.stats;
        steps += 1;
        sum += b.total_ms as f64;
        worst = worst.max(b.total_ms);
        if b.total_ms > 8.0 && std::env::var("SPIKES").is_ok() {
            println!(
                "spike {:.1} ms: water {:.2} rapier {:.2} bonds {:.2}, {} solves, {} awake",
                b.total_ms, b.water_ms, b.rapier_ms, b.bonds_ms, b.solves, b.awake
            );
        }
        if t >= next {
            next += 10.0;
            println!(
                "t {t:5.1}  {} clusters ({} awake, {} asleep), {} free parts, {} solves: {:.2} ms (water {:.2}, rapier {:.2}, bonds {:.2}); mean {:.2}, worst {:.2}",
                b.clusters,
                b.awake,
                b.asleep,
                b.free_parts,
                b.solves,
                b.total_ms,
                b.water_ms,
                b.rapier_ms,
                b.bonds_ms,
                sum / steps as f64,
                worst
            );
        }
    }
    let collapsed = (0..g.bodies.assemblies().len())
        .filter(|&a| g.bodies.collapsed(a))
        .count();
    println!(
        "storm over: {collapsed} collapsed; bodies {:.2} ms/step mean, {:.2} worst",
        sum / steps.max(1) as f64,
        worst
    );
}
