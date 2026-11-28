//! The town behind the wall: buildings, roads, vehicles and coast props,
//! and what the water does to them.
//!
//! Everything here can be flooded and broken by the water from the shore:
//! a building is flooded once water stands over its floor, and is damaged
//! by the push of fast deep water (`h v²`, the momentum flux against its
//! walls) until it collapses. Vehicles and boats are carried off once the
//! water is deep enough to float them.

use crate::coast::Coast;
use crate::noise::Rng;
use crate::shore::Shore;

/// Water depth over a floor that counts as flooding it, m.
pub const FLOOD_DEPTH: f64 = 0.25;
/// Momentum flux per metre (`h v²`, m³/s²) a typical house wall stands.
const HOUSE_STRENGTH: f64 = 6.0;

/// What a building is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuildingKind {
    /// A house.
    House,
    /// A shop or café on a street corner.
    Shop,
    /// A boat shed or warehouse by the harbour.
    Shed,
    /// The town hall, church or another landmark.
    Landmark,
    /// A lighthouse on the rock.
    Lighthouse,
}

/// A building.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Building {
    /// What it is.
    pub kind: BuildingKind,
    /// Centre of its footprint, m.
    pub x: f64,
    /// Centre of its footprint, m.
    pub z: f64,
    /// Turn about y, rad.
    pub yaw: f64,
    /// Footprint width (along its local x) and depth, m.
    pub size: (f64, f64),
    /// Floor level, absolute y, m.
    pub floor: f64,
    /// Storeys.
    pub storeys: u32,
    /// Index of its wall colour in the palette.
    pub colour: u32,
    /// Index of its roof colour in the palette.
    pub roof: u32,
    /// What it is worth to the town (people living or working there).
    pub value: u32,
    /// Damage, 0 sound to 1 collapsed.
    pub damage: f64,
    /// Deepest water over its floor so far this storm, m.
    pub flood: f64,
}

impl Building {
    /// True once it has collapsed.
    pub fn collapsed(&self) -> bool {
        self.damage >= 1.0
    }

    /// True if water stood over its floor this storm.
    pub fn flooded(&self) -> bool {
        self.flood > FLOOD_DEPTH
    }
}

/// A stretch of road, straight between two points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Road {
    /// Ends, `(x, z)`, m.
    pub a: (f64, f64),
    /// Ends, `(x, z)`, m.
    pub b: (f64, f64),
    /// Width, m.
    pub width: f64,
}

/// A vehicle or boat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VehicleKind {
    /// A car.
    Car,
    /// A truck.
    Truck,
    /// A fishing boat moored in the harbour.
    Boat,
}

/// Something that moves: a car or truck driving along the roads, or a
/// boat at its mooring. Once the water floats it, it drifts with the flow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vehicle {
    /// What it is.
    pub kind: VehicleKind,
    /// Position, absolute, m.
    pub pos: [f64; 3],
    /// Heading about y, rad.
    pub yaw: f64,
    /// Road it is on and how far along, 0 to 1.
    pub road: Option<(usize, f64)>,
    /// Direction along its road, +1 or −1.
    pub dir: f64,
    /// Driving speed, m/s.
    pub speed: f64,
    /// Index of its colour in the palette.
    pub colour: u32,
    /// True once the water has carried it off.
    pub adrift: bool,
    /// Damage, 0 to 1.
    pub damage: f64,
}

/// A coast prop: trees, rocks, benches, lamp posts, crates, piers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropKind {
    /// A broad-leaved tree.
    Tree,
    /// A conifer.
    Pine,
    /// A boulder.
    Boulder,
    /// A street lamp.
    Lamp,
    /// A stack of crates.
    Crates,
}

/// A prop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prop {
    /// What it is.
    pub kind: PropKind,
    /// Position, absolute, m.
    pub pos: [f64; 3],
    /// Turn about y, rad.
    pub yaw: f64,
    /// Size factor.
    pub scale: f64,
    /// Knocked over by the water.
    pub down: bool,
}

/// The town.
#[derive(Clone, Debug, Default)]
pub struct Town {
    /// Buildings.
    pub buildings: Vec<Building>,
    /// Roads.
    pub roads: Vec<Road>,
    /// Vehicles and boats.
    pub vehicles: Vec<Vehicle>,
    /// Props.
    pub props: Vec<Prop>,
}

impl Town {
    /// A town on `coast`, laid out from `seed`.
    pub fn generate(coast: &Coast, seed: u32) -> Self {
        let mut rng = Rng::new(seed as u64 ^ 0x70_77_4E);
        let mut town = Town::default();
        // Placeholder layout: a main street along the shore behind the
        // dunes, side streets inland, houses along both.
        let z_main = |x: f64| coast.shoreline(x) + coast.beach_width + 24.0;
        let (x0, x1) = (coast.x.0 + 60.0, coast.x.1 - 60.0);
        let steps = 12;
        for k in 0..steps {
            let xa = x0 + (x1 - x0) * k as f64 / steps as f64;
            let xb = x0 + (x1 - x0) * (k + 1) as f64 / steps as f64;
            town.roads.push(Road {
                a: (xa, z_main(xa)),
                b: (xb, z_main(xb)),
                width: 6.0,
            });
        }
        let mut x = x0 + 10.0;
        while x < x1 - 10.0 {
            for side in [-1.0, 1.0] {
                let z = z_main(x) + side * 11.0;
                if !coast.buildable_land(x, z) || rng.uniform() < 0.15 {
                    continue;
                }
                town.buildings.push(Building {
                    kind: BuildingKind::House,
                    x,
                    z,
                    yaw: 0.0,
                    size: (rng.range(7.0, 10.0), rng.range(7.0, 9.0)),
                    floor: coast.bed(x, z) + 0.3,
                    storeys: 1 + rng.below(2) as u32,
                    colour: rng.below(8) as u32,
                    roof: rng.below(4) as u32,
                    value: 4,
                    damage: 0.0,
                    flood: 0.0,
                });
            }
            x += rng.range(13.0, 17.0);
        }
        town
    }

    /// Lets the water at the shore act on the town for `dt` seconds.
    pub fn step(&mut self, shore: &Shore, dt: f64) {
        for b in &mut self.buildings {
            if b.collapsed() {
                continue;
            }
            let h = (shore.depth_at(b.x, b.z) + shore.ground_at(b.x, b.z) - b.floor).max(0.0);
            b.flood = b.flood.max(h);
            let (u, v) = shore.velocity_at(b.x, b.z);
            let flux = shore.depth_at(b.x, b.z) * (u * u + v * v);
            if flux > HOUSE_STRENGTH {
                b.damage = (b.damage + 0.25 * (flux / HOUSE_STRENGTH - 1.0) * dt).min(1.0);
            }
        }
    }

    /// Drag each building puts on the water, as `(x, z, ½ C_d A per metre
    /// of depth)`: the shore multiplies by the depth.
    pub fn obstacles(&self) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
        self.buildings
            .iter()
            .filter(|b| !b.collapsed())
            .map(|b| (b.x, b.z, 0.5 * 1.2 * b.size.0.max(b.size.1)))
    }

    /// Clears the flood marks for a new storm.
    pub fn new_storm(&mut self) {
        for b in &mut self.buildings {
            b.flood = 0.0;
        }
    }

    /// Total value and the value still standing and dry.
    pub fn standing_value(&self) -> (u32, u32) {
        let total = self.buildings.iter().map(|b| b.value).sum();
        let ok = self
            .buildings
            .iter()
            .filter(|b| !b.collapsed())
            .map(|b| b.value)
            .sum();
        (total, ok)
    }
}
