use super::standin::house;
use super::*;
use crate::coast::Coast;
use crate::parts::Stuff;
use crate::town::{Building, BuildingKind};

const DT: f64 = 1.0 / 30.0;

fn shore() -> Shore {
    Shore::new(Coast::new(1), 2.5)
}

fn block(kind: AssemblyKind, at: [f32; 3], half: [f32; 3], stuff: Stuff) -> Assembly {
    Assembly {
        kind,
        origin: at,
        yaw: 0.0,
        parts: vec![Part {
            shape: Shape::Box { half },
            pos: [0.0; 3],
            yaw: 0.0,
            stuff,
            colour: 0xFFFFFF,
            glow: false,
        }],
    }
}

/// A point offshore in deep still water.
fn offshore(s: &Shore) -> (f32, f32) {
    (0.0, (s.coast.z.0 + 40.0) as f32)
}

/// A point on dry flat land behind the beach.
fn inland(s: &Shore) -> (f32, f32) {
    let c = &s.coast;
    let x = (c.low_spot_x + 90.0).clamp(c.x.0 + 70.0, c.x.1 - 70.0);
    (x as f32, (c.shoreline(x) + c.beach_width + 45.0) as f32)
}

#[test]
fn a_timber_box_floats_at_its_archimedes_draft() {
    let mut s = shore();
    let (x, z) = offshore(&s);
    let half = [1.0, 0.5, 1.5];
    let a = block(AssemblyKind::Boat, [x, 1.0, z], half, Stuff::Timber);
    let mut b = Bodies::new(&s, vec![a]);
    for _ in 0..(25.0 / DT) as usize {
        s.step(DT, None);
        b.step(&mut s, DT);
    }
    let (p, _) = b.pose(0).unwrap();
    let draft = Stuff::Timber.density() / RHO * 2.0 * half[1];
    let level = s.surface_at(x as f64, z as f64) as f32;
    let got = level - (p[1] - half[1]);
    assert!(
        (got - draft).abs() < 0.03,
        "draft {got} m, Archimedes {draft} m"
    );
}

const RHO: f32 = crate::walls::RHO_SEA as f32;

#[test]
fn a_masonry_block_sinks_to_the_bed() {
    let mut s = shore();
    let (x, z) = offshore(&s);
    let a = block(
        AssemblyKind::Boat,
        [x, 0.0, z],
        [0.5, 0.5, 0.5],
        Stuff::Masonry,
    );
    let mut b = Bodies::new(&s, vec![a]);
    for _ in 0..(30.0 / DT) as usize {
        b.step(&mut s, DT);
    }
    let (p, _) = b.pose(0).unwrap();
    let bed = b.ground_height(x, z);
    assert!(p[1] < bed + 0.7, "at {} over a bed at {bed}", p[1]);
}

#[test]
fn a_dropped_part_rests_on_the_ground() {
    let mut s = shore();
    let (x, z) = inland(&s);
    let g = {
        let b = Bodies::new(&s, vec![]);
        b.ground_height(x, z)
    };
    let a = block(
        AssemblyKind::Boat,
        [x, g + 4.0, z],
        [0.6, 0.4, 0.6],
        Stuff::Concrete,
    );
    let mut b = Bodies::new(&s, vec![a]);
    for _ in 0..(6.0 / DT) as usize {
        b.step(&mut s, DT);
    }
    let (p, _) = b.pose(0).unwrap();
    assert!((p[1] - (g + 0.4)).abs() < 0.15, "at {} on ground {g}", p[1]);
    assert_eq!(b.stats.awake, 0, "it settles and sleeps");
}

fn test_house(s: &Shore, at: (f32, f32), storeys: u32) -> Assembly {
    let ground = s.ground_at(at.0 as f64, at.1 as f64);
    let b = Building {
        kind: BuildingKind::Cottage,
        x: at.0 as f64,
        z: at.1 as f64,
        yaw: 0.0,
        size: (8.0, 7.0),
        floor: ground + 0.3,
        storeys,
        colour: 1,
        roof: 0,
        value: 4,
        plinth: 0.3,
        style: 0,
        assembly: 0,
        damage: 0.0,
        flood: 0.0,
    };
    house(&b, ground as f32)
}

#[test]
fn a_house_in_still_air_stands_for_a_minute() {
    let mut s = shore();
    let at = inland(&s);
    let mut b = Bodies::new(&s, vec![test_house(&s, at, 2)]);
    for _ in 0..(60.0 / DT) as usize {
        b.step(&mut s, DT);
    }
    assert_eq!(b.damage(0), 0.0);
    assert_eq!(b.clusters().count(), 1);
}

#[test]
fn a_house_takes_its_own_weight_and_a_boat_on_its_roof() {
    let mut s = shore();
    let at = inland(&s);
    let h = test_house(&s, at, 1);
    let top = h.parts.iter().map(|p| part_aabb(p).1.y).fold(0.0, f32::max) + h.origin[1];
    // A 1 m³ timber crate dropped on the ridge from 1 m.
    let crate_ = block(
        AssemblyKind::Boat,
        [at.0 + 1.5, top + 1.5, at.1],
        [0.5, 0.5, 0.5],
        Stuff::Timber,
    );
    let mut b = Bodies::new(&s, vec![h, crate_]);
    for _ in 0..(10.0 / DT) as usize {
        b.step(&mut s, DT);
    }
    assert_eq!(b.damage(0), 0.0, "a light crate does not break a roof");
}

#[test]
fn a_strong_flow_knocks_a_house_apart() {
    let mut s = shore();
    let at = inland(&s);
    let mut b = Bodies::new(&s, vec![test_house(&s, at, 1)]);
    // A dam break: 3.5 m of water stood on the land seaward of the house.
    let (hx, hz) = (at.0 as f64, at.1 as f64);
    let ground = s.ground.clone();
    let g = s.grid();
    s.water.solver.set_surface(|x, z| {
        let (i, j) = g.cell_at(x, z).unwrap();
        let bed = ground[g.c(i, j)];
        if (x - hx).abs() < 60.0 && z < hz - 8.0 && z > hz - 60.0 {
            bed.max(bed + 3.5)
        } else {
            bed
        }
    });
    let mut most = 0.0f32;
    for _ in 0..(20.0 / DT) as usize {
        s.step(DT, None);
        b.step(&mut s, DT);
        most = most.max(b.damage(0));
    }
    assert!(most > 0.3, "damage {most}");
    assert!(b.clusters().count() > 3, "it broke into pieces");
}

#[test]
fn a_moored_boat_rides_the_water_and_the_rope_holds_in_a_calm() {
    let mut s = shore();
    let (x, z) = offshore(&s);
    let boat = standin::boat(x, z + 100.0, 0.0, 0xFF0000);
    let mut b = Bodies::new(&s, vec![boat]);
    for _ in 0..(20.0 / DT) as usize {
        b.step(&mut s, DT);
    }
    let (p, _) = b.pose(0).unwrap();
    assert!(
        p[1].abs() < 0.3,
        "the boat floats near the waterline: {}",
        p[1]
    );
    assert!(!b.adrift(0));
    assert_eq!(b.damage(0), 0.0);
}

#[test]
fn a_car_stays_put_while_dry_and_floats_off_in_deep_water() {
    let mut s = shore();
    let (x, z) = inland(&s);
    let g = s.ground_at(x as f64, z as f64) as f32;
    let car = standin::vehicle(x, g, z, 0.0, 0xFF0000, false);
    let mut b = Bodies::new(&s, vec![car]);
    b.set_kinematic_pose(0, [x + 2.0, g, z], 0.3);
    for _ in 0..30 {
        b.step(&mut s, DT);
    }
    let (p, _) = b.pose(0).unwrap();
    assert!((p[0] - (x + 2.0)).abs() < 0.01, "driven to {p:?}");
    assert!(!b.adrift(0));
    // Flood the land 1.5 m deep, still.
    let ground = s.ground.clone();
    let gr = s.grid();
    s.water.solver.set_surface(|xx, zz| {
        let (i, j) = gr.cell_at(xx, zz).unwrap();
        let bed = ground[gr.c(i, j)];
        if (xx - x as f64).abs() < 40.0 && (zz - z as f64).abs() < 40.0 {
            bed.max(g as f64 + 1.5)
        } else {
            bed
        }
    });
    for _ in 0..(10.0 / DT) as usize {
        b.step(&mut s, DT);
    }
    assert!(b.adrift(0));
    let (p, _) = b.pose(0).unwrap();
    assert!(p[1] > g + 0.3, "lifted: {} over {g}", p[1]);
}
