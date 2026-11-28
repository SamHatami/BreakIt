//! What the rigid bodies cost with a full town: the stand-in town plus
//! extra houses up to about 150 buildings, then an unwalled storm that
//! floods and breaks it.
//!
//! `cargo run --release -p stormwall-sim --example bodies_bench -- [storm] [houses]`

use std::time::Instant;

use stormwall_sim::bodies::standin;
use stormwall_sim::town::{Building, BuildingKind};
use stormwall_sim::{Game, Phase};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let storm: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let want: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(150);
    let mut g = Game::new(7, 2.5);
    let coast = g.shore.coast.clone();
    // Extra houses on a grid over the free land.
    let mut extra = Vec::new();
    let mut z = coast.z.1 - 12.0;
    'rows: while z > coast.z.0 {
        let mut x = coast.x.0 + 40.0;
        while x < coast.x.1 - 40.0 {
            if g.town.buildings.len() + extra.len() >= want {
                break 'rows;
            }
            let clear = coast.buildable_land(x, z)
                && g.town
                    .buildings
                    .iter()
                    .chain(&extra)
                    .all(|b| (b.x - x).abs() > 12.0 || (b.z - z).abs() > 11.0)
                && g.town.roads.iter().all(|r| {
                    let (dx, dz) = (r.b.0 - r.a.0, r.b.1 - r.a.1);
                    let l2 = dx * dx + dz * dz;
                    let t = (((x - r.a.0) * dx + (z - r.a.1) * dz) / l2).clamp(0.0, 1.0);
                    (x - r.a.0 - t * dx).hypot(z - r.a.1 - t * dz) > 9.0
                });
            if clear {
                let ground = g.shore.ground_at(x, z);
                extra.push(Building {
                    kind: BuildingKind::House,
                    x,
                    z,
                    yaw: 0.0,
                    size: (8.0, 7.5),
                    floor: ground + 0.3,
                    storeys: 1 + (extra.len() % 2) as u32,
                    colour: extra.len() as u32,
                    roof: extra.len() as u32 % 4,
                    value: 4,
                    damage: 0.0,
                    flood: 0.0,
                });
            }
            x += 13.0;
        }
        z -= 12.0;
    }
    let t0 = Instant::now();
    for b in &extra {
        let ground = g.shore.ground_at(b.x, b.z) as f32;
        g.bodies.add(standin::house(b, ground), &g.shore);
    }
    println!(
        "{} buildings ({} added in {:.0} ms), {} parts",
        g.town.buildings.len() + extra.len(),
        extra.len(),
        t0.elapsed().as_secs_f64() * 1e3,
        g.bodies
            .stats
            .parts
            .max(g.bodies.assemblies().iter().map(|a| a.parts.len()).sum())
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
