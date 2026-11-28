//! The town behind the wall: streets, buildings, a harbour, vehicles and
//! coast props, laid out from a seed, and what the water does to them.
//!
//! The layout, from the sea inland: the beach (umbrellas, huts, a wooden
//! pier), a strip along its top kept free for the player's walls
//! ([`WALL_STRIP`]), the shore road with its promenade, the main street
//! with the square, the town hall and the shops, and a back street up the
//! slope with the church. Cross streets join them. The harbour (see
//! [`crate::coast::Harbour`]) has sheds on the quay, two piers and the
//! fishing boats; a lighthouse stands on the far headland.
//!
//! Everything is also a [`crate::parts::Assembly`] built by [`crate::kit`]:
//! [`Town::assemblies`] lists them and each building, pier, vehicle and
//! prop knows its index there.
//!
//! Until the rigid bodies take over, the water acts on the town in a
//! simple way: a building is flooded once water stands over its floor, and
//! is damaged by the push of fast deep water (`h v²`, the momentum flux
//! against its walls) until it collapses. Vehicles are carried off once the
//! water is deep enough to float them.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::coast::{Coast, Ground};
use crate::kit;
use crate::noise::{self, Rng};
use crate::parts::Assembly;
use crate::shore::Shore;

/// Water depth over a floor that counts as flooding it, m.
pub const FLOOD_DEPTH: f64 = 0.25;
/// Momentum flux per metre (`h v²`, m³/s²) a typical house wall stands.
const HOUSE_STRENGTH: f64 = 6.0;
/// The strip along the top of the beach that the town leaves free for the
/// player's walls: from and to, m inland of the shoreline.
pub const WALL_STRIP: (f64, f64) = (26.0, 40.0);
/// How far the road surface lies above the ground, m.
pub const ROAD_LIFT: f64 = 0.14;
/// Width of a sidewalk, m.
pub const WALK: f64 = 1.6;
/// Width of a row of parking bays, m.
pub const BAY: f64 = 2.2;
/// Distance from a junction at which vehicles leave their lane to turn, m.
const TURN: f64 = 7.0;

/// What a building is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuildingKind {
    /// A detached house with a garden.
    Cottage,
    /// A narrow house in a terrace.
    Townhouse,
    /// A shop with an awning.
    Shop,
    /// A café or inn.
    Cafe,
    /// A warehouse on the quay.
    Warehouse,
    /// A boat shed on the quay.
    BoatShed,
    /// The town hall with its clock tower.
    TownHall,
    /// The church.
    Church,
    /// The lighthouse on the headland.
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
    /// Turn about y, rad: its front (local +z) faces `(sin yaw, cos yaw)`.
    pub yaw: f64,
    /// Footprint width (along its local x) and depth, m.
    pub size: (f64, f64),
    /// Floor level, absolute y, m.
    pub floor: f64,
    /// How far its foundation reaches below the floor, m (to below the
    /// lowest ground under it).
    pub plinth: f64,
    /// Storeys.
    pub storeys: u32,
    /// Index of its wall colour in the kit's palette.
    pub colour: u32,
    /// Index of its roof colour in the kit's palette.
    pub roof: u32,
    /// Random bits that pick its details (porch, roof direction...).
    pub style: u32,
    /// What it is worth to the town (people living or working there).
    pub value: u32,
    /// Damage, 0 sound to 1 collapsed.
    pub damage: f64,
    /// Deepest water over its floor so far this storm, m.
    pub flood: f64,
    /// Index of its assembly in [`Town::assemblies`].
    pub assembly: usize,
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

    /// Its footprint.
    pub fn footprint(&self) -> Obb {
        Obb::new(
            (self.x, self.z),
            (0.5 * self.size.0, 0.5 * self.size.1),
            self.yaw,
        )
    }
}

/// A rectangle on the ground, turned about y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obb {
    /// Centre `(x, z)`, m.
    pub c: (f64, f64),
    /// Half sizes along its local x and z, m.
    pub half: (f64, f64),
    /// Turn about y, rad: local +z points to `(sin yaw, cos yaw)`.
    pub yaw: f64,
}

impl Obb {
    /// A rectangle.
    pub fn new(c: (f64, f64), half: (f64, f64), yaw: f64) -> Self {
        Self { c, half, yaw }
    }

    /// World direction of its local x and z axes.
    pub fn axes(&self) -> [(f64, f64); 2] {
        let (s, c) = self.yaw.sin_cos();
        [(c, -s), (s, c)]
    }

    /// World position of the local point `(lx, lz)`.
    pub fn world(&self, lx: f64, lz: f64) -> (f64, f64) {
        let [ax, az] = self.axes();
        (
            self.c.0 + ax.0 * lx + az.0 * lz,
            self.c.1 + ax.1 * lx + az.1 * lz,
        )
    }

    /// Local coordinates of the world point `p`.
    pub fn local(&self, p: (f64, f64)) -> (f64, f64) {
        let [ax, az] = self.axes();
        let d = (p.0 - self.c.0, p.1 - self.c.1);
        (d.0 * ax.0 + d.1 * ax.1, d.0 * az.0 + d.1 * az.1)
    }

    /// Its corners.
    pub fn corners(&self) -> [(f64, f64); 4] {
        let (a, b) = self.half;
        [
            self.world(-a, -b),
            self.world(a, -b),
            self.world(a, b),
            self.world(-a, b),
        ]
    }

    /// Distance from `p` to the rectangle, m (0 inside).
    pub fn distance(&self, p: (f64, f64)) -> f64 {
        let l = self.local(p);
        let dx = (l.0.abs() - self.half.0).max(0.0);
        let dz = (l.1.abs() - self.half.1).max(0.0);
        dx.hypot(dz)
    }

    /// True if the two rectangles overlap by more than `slack` metres.
    pub fn overlaps(&self, other: &Obb, slack: f64) -> bool {
        let (ca, cb) = (self.corners(), other.corners());
        for axis in self.axes().into_iter().chain(other.axes()) {
            let span = |c: &[(f64, f64); 4]| {
                let p = c.map(|p| p.0 * axis.0 + p.1 * axis.1);
                (
                    p.iter().copied().fold(f64::INFINITY, f64::min),
                    p.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                )
            };
            let (a, b) = (span(&ca), span(&cb));
            if a.1 - slack <= b.0 || b.1 - slack <= a.0 {
                return false;
            }
        }
        true
    }
}

/// Which street a road is part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadClass {
    /// The shore road behind the dunes, with the promenade.
    Shore,
    /// The main street.
    Main,
    /// The back street up the slope.
    Back,
    /// A cross street climbing inland.
    Cross,
    /// The lane down to the quay.
    Quay,
}

/// A stretch of road between two junctions.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    /// Which street it belongs to.
    pub class: RoadClass,
    /// Centre line, `[x, y, z]` every 2.5 m or less; y is the road
    /// surface.
    pub pts: Vec<[f64; 3]>,
    /// Distance along the centre line at each point, m.
    pub cum: Vec<f64>,
    /// Width of the carriageway (two lanes), m.
    pub width: f64,
    /// Parking bays on its left and right side (looking from its first
    /// point to its last).
    pub bays: [bool; 2],
    /// Sidewalk width, m (0: none).
    pub walk: f64,
    /// The junctions at its first and last point.
    pub ends: [usize; 2],
}

impl Road {
    /// Its length, m.
    pub fn length(&self) -> f64 {
        *self.cum.last().expect("a road has points")
    }

    /// Point `[x, y, z]` and unit direction `(x, z)` at `s` metres along.
    pub fn at(&self, s: f64) -> ([f64; 3], (f64, f64)) {
        let s = s.clamp(0.0, self.length());
        let k = self
            .cum
            .partition_point(|c| *c <= s)
            .clamp(1, self.pts.len() - 1);
        let (a, b) = (self.pts[k - 1], self.pts[k]);
        let seg = (self.cum[k] - self.cum[k - 1]).max(1e-9);
        let t = (s - self.cum[k - 1]) / seg;
        let dir = ((b[0] - a[0]) / seg, (b[2] - a[2]) / seg);
        let n = dir.0.hypot(dir.1).max(1e-9);
        (
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ],
            (dir.0 / n, dir.1 / n),
        )
    }

    /// Half the paved width on `side` (0 left, 1 right): the lane and the
    /// parking bay if there is one, m.
    pub fn half(&self, side: usize) -> f64 {
        0.5 * self.width + if self.bays[side] { BAY } else { 0.0 }
    }

    /// Distance from the centre line to the outer edge of the sidewalk on
    /// `side`, m.
    pub fn reach(&self, side: usize) -> f64 {
        self.half(side) + self.walk
    }

    /// Distance from `(x, z)` to the centre line, how far along the
    /// nearest point is, and the side `(x, z)` lies on.
    pub fn nearest(&self, x: f64, z: f64) -> (f64, f64, usize) {
        let mut best = (f64::INFINITY, 0.0, 0);
        for k in 1..self.pts.len() {
            let (a, b) = (self.pts[k - 1], self.pts[k]);
            let (vx, vz) = (b[0] - a[0], b[2] - a[2]);
            let (wx, wz) = (x - a[0], z - a[2]);
            let l2 = (vx * vx + vz * vz).max(1e-12);
            let t = ((wx * vx + wz * vz) / l2).clamp(0.0, 1.0);
            let d = (wx - t * vx).hypot(wz - t * vz);
            if d < best.0 {
                // Right of the direction is (-vz, vx).
                let right = wx * -vz + wz * vx > 0.0;
                best = (
                    d,
                    self.cum[k - 1] + t * (self.cum[k] - self.cum[k - 1]),
                    right as usize,
                );
            }
        }
        best
    }

    /// Centre of the lane for traffic going `dir` (+1 from the first
    /// point to the last, -1 back) at `s` metres along, and the heading
    /// there, rad.
    pub fn lane(&self, s: f64, dir: f64) -> ([f64; 3], f64) {
        let (p, t) = self.at(s);
        let off = 0.25 * self.width * dir;
        (
            [p[0] - t.1 * off, p[1], p[2] + t.0 * off],
            (t.0 * dir).atan2(t.1 * dir),
        )
    }
}

/// Where roads meet (or one ends).
#[derive(Clone, Debug, PartialEq)]
pub struct Junction {
    /// Position `(x, z)`, m.
    pub pos: (f64, f64),
    /// The roads that meet here.
    pub roads: Vec<usize>,
}

/// A paved place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PavedKind {
    /// The town square.
    Square,
    /// The quay apron.
    Quay,
}

/// A paved rectangle on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paved {
    /// What it is.
    pub kind: PavedKind,
    /// Where it is.
    pub area: Obb,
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

impl VehicleKind {
    /// Length and width, m.
    pub fn size(self) -> (f64, f64) {
        match self {
            VehicleKind::Car => (4.2, 1.8),
            VehicleKind::Truck => (7.0, 2.4),
            VehicleKind::Boat => (9.0, 3.0),
        }
    }
}

/// A turn through a junction: a cubic Bézier from one lane to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Control points `(x, z)`.
    pub p: [(f64, f64); 4],
    /// Road surface level at its start and end, m.
    pub y: (f64, f64),
    /// How far through, 0 to 1.
    pub t: f64,
    /// Its length, m.
    pub len: f64,
    /// The junction it crosses.
    pub junction: usize,
    /// The road it leads onto, and the direction and distance along it
    /// where it ends.
    pub onto: (usize, f64, f64),
}

/// Something that moves: a car or truck driving along the roads or
/// parked, or a boat at its mooring. Its pose is `pos` and `yaw` (local +z
/// is forward); [`Town::drive`] moves the driving ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vehicle {
    /// What it is.
    pub kind: VehicleKind,
    /// Position, absolute, m: on the ground under its middle (boats: on
    /// the waterline).
    pub pos: [f64; 3],
    /// Heading about y, rad: it faces `(sin yaw, cos yaw)`.
    pub yaw: f64,
    /// The road it is on (none for boats).
    pub road: Option<usize>,
    /// How far along that road it is, m from the road's first point.
    pub s: f64,
    /// Direction along its road, +1 or -1.
    pub dir: f64,
    /// Speed now, m/s.
    pub speed: f64,
    /// Speed it likes to drive at, m/s.
    pub cruise: f64,
    /// True for a parked car and a moored boat: it does not drive.
    pub parked: bool,
    /// The turn it is making, if any.
    pub turn: Option<Turn>,
    /// Seconds it has stood waiting in traffic.
    pub waited: f64,
    /// Index of its colour in the kit's palette.
    pub colour: u32,
    /// Random bits that pick its details.
    pub style: u32,
    /// True once the water has carried it off: [`Town::drive`] leaves it
    /// alone from then on.
    pub adrift: bool,
    /// Damage, 0 to 1.
    pub damage: f64,
    /// Index of its assembly in [`Town::assemblies`].
    pub assembly: usize,
}

/// A coast or street prop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropKind {
    /// A broad-leaved tree.
    Tree,
    /// A conifer.
    Pine,
    /// A bush.
    Bush,
    /// A length of hedge (`scale` is its length, m).
    Hedge,
    /// A street lamp.
    Lamp,
    /// A bench.
    Bench,
    /// A beach umbrella with a towel.
    Umbrella,
    /// A beach hut.
    BeachHut,
    /// A stack of crates.
    Crates,
    /// A mooring bollard.
    Bollard,
    /// The fountain in the square.
    Fountain,
    /// A café table with a parasol.
    Table,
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
    /// Size factor (hedges: length, m).
    pub scale: f64,
    /// Index of its colour among the kit's colours for its kind.
    pub colour: u32,
    /// Knocked over by the water.
    pub down: bool,
    /// Index of its assembly in [`Town::assemblies`].
    pub assembly: usize,
}

/// A wooden pier on piles.
#[derive(Clone, Debug, PartialEq)]
pub struct Pier {
    /// Its landward end `(x, z)`, m.
    pub start: (f64, f64),
    /// Direction it runs in, rad about y: towards `(sin yaw, cos yaw)`.
    pub yaw: f64,
    /// Length, m.
    pub length: f64,
    /// Deck width, m.
    pub width: f64,
    /// Level of the deck's top, m.
    pub deck: f64,
    /// Bed level under each pair of piles, m; the pairs stand
    /// [`Pier::BENT`] metres apart, the first one half that from the start.
    pub bed: Vec<f64>,
    /// Index of its assembly in [`Town::assemblies`].
    pub assembly: usize,
}

impl Pier {
    /// Spacing of the pile pairs, m.
    pub const BENT: f64 = 6.0;

    /// Its outer end `(x, z)`.
    pub fn end(&self) -> (f64, f64) {
        (
            self.start.0 + self.yaw.sin() * self.length,
            self.start.1 + self.yaw.cos() * self.length,
        )
    }
}

/// What an assembly in [`Town::assemblies`] was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// `Town::buildings[i]`.
    Building(usize),
    /// `Town::piers[i]`.
    Pier(usize),
    /// `Town::vehicles[i]`.
    Vehicle(usize),
    /// `Town::props[i]`.
    Prop(usize),
}

/// The town.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Town {
    /// Buildings.
    pub buildings: Vec<Building>,
    /// Roads.
    pub roads: Vec<Road>,
    /// Where the roads meet.
    pub junctions: Vec<Junction>,
    /// Paved places: the square and the quay.
    pub paved: Vec<Paved>,
    /// Vehicles and boats.
    pub vehicles: Vec<Vehicle>,
    /// Props.
    pub props: Vec<Prop>,
    /// Piers.
    pub piers: Vec<Pier>,
    /// Counts the turns taken, to vary them.
    turns: u32,
    seed: u32,
}

impl Town {
    /// A town on `coast`, laid out from `seed`.
    pub fn generate(coast: &Coast, seed: u32) -> Self {
        let mut l = Layout {
            coast,
            rng: Rng::new(seed as u64 ^ 0x70_77_4E),
            town: Town {
                seed,
                ..Town::default()
            },
            lots: Vec::new(),
            trees: Vec::new(),
            square_x: 0.0,
        };
        l.streets();
        l.square();
        l.harbour();
        l.landmarks();
        l.houses();
        l.street_furniture();
        l.beach();
        l.greenery();
        l.traffic();
        let mut town = l.town;
        for (k, s) in town.sources().into_iter().enumerate() {
            match s {
                Source::Building(i) => town.buildings[i].assembly = k,
                Source::Pier(i) => town.piers[i].assembly = k,
                Source::Vehicle(i) => town.vehicles[i].assembly = k,
                Source::Prop(i) => town.props[i].assembly = k,
            }
        }
        town
    }

    /// What each assembly of [`Self::assemblies`] is made from, in the
    /// same order: buildings, piers, vehicles, props.
    pub fn sources(&self) -> Vec<Source> {
        (0..self.buildings.len())
            .map(Source::Building)
            .chain((0..self.piers.len()).map(Source::Pier))
            .chain((0..self.vehicles.len()).map(Source::Vehicle))
            .chain((0..self.props.len()).map(Source::Prop))
            .collect()
    }

    /// The assembly of one thing, at its pose now.
    pub fn assembly(&self, source: Source) -> Assembly {
        match source {
            Source::Building(i) => kit::building(&self.buildings[i]),
            Source::Pier(i) => kit::pier(&self.piers[i]),
            Source::Vehicle(i) => kit::vehicle(&self.vehicles[i]),
            Source::Prop(i) => kit::prop(&self.props[i]),
        }
    }

    /// Everything in the town as assemblies of parts, in the order of
    /// [`Self::sources`]. The `assembly` field of a building, pier,
    /// vehicle or prop is its index here.
    pub fn assemblies(&self) -> Vec<Assembly> {
        self.sources()
            .into_iter()
            .map(|s| self.assembly(s))
            .collect()
    }

    /// Moves the traffic on by `dt` seconds: each driving vehicle follows
    /// its lane, slows for whatever is in front of it, waits for a free
    /// junction and turns there onto a road picked at random. Parked,
    /// moored and drifting vehicles are left alone.
    pub fn drive(&mut self, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let n = self.vehicles.len();
        for i in 0..n {
            let v = self.vehicles[i];
            let Some(r) = v.road else { continue };
            if v.parked || v.adrift {
                continue;
            }
            let road = &self.roads[r];
            let len = road.length();
            let to_end = if v.dir > 0.0 { len - v.s } else { v.s };
            let here = road.ends[(v.dir > 0.0) as usize];
            let mut target = v.cruise;
            if v.turn.is_some() || to_end < TURN + 8.0 {
                target = target.min(3.5);
            }
            // Whatever is in the way along its path ahead.
            let my_len = v.kind.size().0;
            let patient = v.waited < 8.0;
            let look = 4.0 + 1.5 * v.speed + my_len;
            let mut d = 0.5 * my_len + 0.5;
            'look: while d < look && patient {
                let q = self.ahead(&v, d);
                for (j, o) in self.vehicles.iter().enumerate() {
                    if j == i || o.parked || o.kind == VehicleKind::Boat {
                        continue;
                    }
                    let reach = 0.5 * o.kind.size().0;
                    if (o.pos[0] - q.0).hypot(o.pos[2] - q.1) < reach.min(2.2) + 0.2 {
                        let gap = d - 0.5 * my_len - (reach - reach.min(2.2));
                        target = target.min(((gap - 1.5) * 0.8).max(0.0));
                        break 'look;
                    }
                }
                d += 1.0;
            }
            // One vehicle at a time in a junction.
            let must_turn = v.turn.is_none() && to_end <= TURN;
            let taken = self
                .vehicles
                .iter()
                .enumerate()
                .any(|(j, o)| j != i && o.turn.is_some_and(|t| t.junction == here));
            if v.turn.is_none() && to_end < TURN + 3.0 && taken && patient {
                target = 0.0;
            }
            let v = &mut self.vehicles[i];
            let dv = (target - v.speed).clamp(-7.0 * dt, 2.5 * dt);
            v.speed = (v.speed + dv).max(0.0);
            v.waited = if v.speed < 0.2 { v.waited + dt } else { 0.0 };
            if v.waited > 9.0 {
                v.waited = 0.0;
            }
            if must_turn && !(taken && patient) {
                // Pick the way on: any other road here, or back the way it
                // came at a dead end.
                self.turns = self.turns.wrapping_add(1);
                let ways = &self.junctions[here].roads;
                let others: Vec<usize> = ways.iter().copied().filter(|w| *w != r).collect();
                let pick = noise::hash(i as i32, self.turns as i32, self.seed) as usize;
                let (next, next_dir, u_turn) = if others.is_empty() {
                    (r, -v.dir, true)
                } else {
                    let next = others[pick % others.len()];
                    let d = if self.roads[next].ends[0] == here {
                        1.0
                    } else {
                        -1.0
                    };
                    (next, d, false)
                };
                let onto = &self.roads[next];
                let s1 = if next_dir > 0.0 {
                    TURN
                } else {
                    onto.length() - TURN
                };
                let (p0, yaw0) = road.lane(v.s, v.dir);
                let (p3, yaw3) = onto.lane(s1, next_dir);
                let reach = (p3[0] - p0[0]).hypot(p3[2] - p0[2]);
                let k = if u_turn { 5.5 } else { 0.4 * reach };
                let p = [
                    (p0[0], p0[2]),
                    (p0[0] + yaw0.sin() * k, p0[2] + yaw0.cos() * k),
                    (p3[0] - yaw3.sin() * k, p3[2] - yaw3.cos() * k),
                    (p3[0], p3[2]),
                ];
                let mut turn = Turn {
                    p,
                    y: (p0[1], p3[1]),
                    t: 0.0,
                    len: 0.0,
                    junction: here,
                    onto: (next, next_dir, s1),
                };
                let mut last = p[0];
                for k in 1..=12 {
                    let q = turn.point(k as f64 / 12.0).0;
                    turn.len += (q.0 - last.0).hypot(q.1 - last.1);
                    last = q;
                }
                turn.len = turn.len.max(0.5);
                v.turn = Some(turn);
            }
            if let Some(mut turn) = v.turn {
                turn.t += v.speed * dt / turn.len;
                if turn.t >= 1.0 {
                    let (next, next_dir, s1) = turn.onto;
                    v.road = Some(next);
                    v.dir = next_dir;
                    v.s = s1;
                    v.turn = None;
                    let (p, yaw) = self.roads[next].lane(s1, next_dir);
                    v.pos = p;
                    v.yaw = yaw;
                } else {
                    let (p, d) = turn.point(turn.t);
                    v.pos = [p.0, turn.y.0 + (turn.y.1 - turn.y.0) * turn.t, p.1];
                    v.yaw = d.0.atan2(d.1);
                    v.turn = Some(turn);
                }
            } else {
                v.s = (v.s + v.dir * v.speed * dt).clamp(0.0, len);
                let (p, yaw) = road.lane(v.s, v.dir);
                v.pos = p;
                v.yaw = yaw;
            }
        }
    }

    /// Where vehicle `v` will be `d` metres further along its path: on
    /// through its turn and onto the next road, or along its lane (as far
    /// as the next junction).
    fn ahead(&self, v: &Vehicle, d: f64) -> (f64, f64) {
        if let Some(turn) = v.turn {
            let left = (1.0 - turn.t) * turn.len;
            if d < left {
                return turn.point(turn.t + d / turn.len).0;
            }
            let (next, dir, s1) = turn.onto;
            let p = self.roads[next].lane(s1 + dir * (d - left), dir).0;
            return (p[0], p[2]);
        }
        let Some(r) = v.road else {
            return (v.pos[0], v.pos[2]);
        };
        let p = self.roads[r].lane(v.s + v.dir * d, v.dir).0;
        (p[0], p[2])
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
        for v in &mut self.vehicles {
            if v.adrift || v.kind == VehicleKind::Boat {
                continue;
            }
            // A car floats in about half a metre of water.
            let float = if v.kind == VehicleKind::Truck {
                0.9
            } else {
                0.5
            };
            if shore.depth_at(v.pos[0], v.pos[2]) > float {
                v.adrift = true;
                v.speed = 0.0;
            }
        }
        for p in &mut self.props {
            if p.down {
                continue;
            }
            let (u, v) = shore.velocity_at(p.pos[0], p.pos[2]);
            if shore.depth_at(p.pos[0], p.pos[2]) * (u * u + v * v) > 2.0 {
                p.down = true;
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

impl Turn {
    /// Point and unit direction `(x, z)` at `t`.
    pub fn point(&self, t: f64) -> ((f64, f64), (f64, f64)) {
        let u = 1.0 - t;
        let [a, b, c, d] = self.p;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let p = (
            w[0] * a.0 + w[1] * b.0 + w[2] * c.0 + w[3] * d.0,
            w[0] * a.1 + w[1] * b.1 + w[2] * c.1 + w[3] * d.1,
        );
        let g = [3.0 * u * u, 6.0 * u * t, 3.0 * t * t];
        let dx = g[0] * (b.0 - a.0) + g[1] * (c.0 - b.0) + g[2] * (d.0 - c.0);
        let dz = g[0] * (b.1 - a.1) + g[1] * (c.1 - b.1) + g[2] * (d.1 - c.1);
        let n = dx.hypot(dz).max(1e-9);
        (p, (dx / n, dz / n))
    }
}

/// A building to be placed along a street.
struct Plot {
    kind: BuildingKind,
    w: f64,
    depth: f64,
    storeys: u32,
    /// Front garden, m.
    setback: f64,
    /// Space kept at each side, m.
    side: f64,
    /// Garden behind, m.
    back: f64,
    value: u32,
}

/// The generator's working state.
struct Layout<'a> {
    coast: &'a Coast,
    rng: Rng,
    town: Town,
    /// Ground taken by buildings with their gardens and by paved places.
    lots: Vec<Obb>,
    /// Trees and other round things `(x, z, radius)`.
    trees: Vec<(f64, f64, f64)>,
    square_x: f64,
}

impl Layout<'_> {
    /// Distance inland of the shoreline.
    fn inland(&self, x: f64, z: f64) -> f64 {
        z - self.coast.shoreline(x)
    }

    /// z of street `m` (0 shore road, 1 main street, 2 back street) at x.
    fn line(&self, m: usize, x: f64) -> f64 {
        let c = self.coast;
        let smooth = (c.shoreline(x - 14.0) + c.shoreline(x) + c.shoreline(x + 14.0)) / 3.0;
        let (front, back) = (smooth + 47.5, 120.0);
        match m {
            0 => front,
            1 => 0.5 * (front + back),
            _ => back,
        }
    }

    fn add_road(
        &mut self,
        class: RoadClass,
        line: Vec<(f64, f64)>,
        bays: [bool; 2],
        walk: f64,
        ends: [usize; 2],
    ) {
        let mut pts = Vec::with_capacity(line.len());
        let mut cum = Vec::with_capacity(line.len());
        let mut s = 0.0;
        for (k, &(x, z)) in line.iter().enumerate() {
            if k > 0 {
                s += (x - line[k - 1].0).hypot(z - line[k - 1].1);
            }
            pts.push([x, self.coast.bed(x, z) + ROAD_LIFT, z]);
            cum.push(s);
        }
        let id = self.town.roads.len();
        for e in ends {
            self.town.junctions[e].roads.push(id);
        }
        self.town.roads.push(Road {
            class,
            pts,
            cum,
            width: 6.0,
            bays,
            walk,
            ends,
        });
    }

    fn junction(&mut self, x: f64, z: f64) -> usize {
        self.town.junctions.push(Junction {
            pos: (x, z),
            roads: Vec::new(),
        });
        self.town.junctions.len() - 1
    }

    /// The street grid: three streets along the shore, five across, and
    /// the lane to the quay.
    fn streets(&mut self) {
        let h = self.coast.harbour();
        let mut xs = [-132.0, -66.0, 0.0, 66.0, 132.0];
        for (k, x) in xs.iter_mut().enumerate() {
            let j = if k == 0 || k == 4 { 2.5 } else { 5.0 };
            *x += self.rng.range(-j, j);
        }
        let classes = [RoadClass::Shore, RoadClass::Main, RoadClass::Back];
        let mut nodes = [[0usize; 5]; 3];
        for m in 0..3 {
            let mut stops: Vec<(f64, Option<usize>)> =
                xs.iter().enumerate().map(|(k, x)| (*x, Some(k))).collect();
            if m == 0 {
                stops.push((h.x, None));
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            let ids: Vec<usize> = stops
                .iter()
                .map(|&(x, k)| {
                    let id = self.junction(x, self.line(m, x));
                    if let Some(k) = k {
                        nodes[m][k] = id;
                    }
                    id
                })
                .collect();
            for k in 1..stops.len() {
                let (xa, xb) = (stops[k - 1].0, stops[k].0);
                let n = ((xb - xa) / 2.5).ceil() as usize;
                let line = (0..=n)
                    .map(|i| {
                        let x = xa + (xb - xa) * i as f64 / n as f64;
                        (x, self.line(m, x))
                    })
                    .collect();
                // The promenade's bays are on the sea side, the main
                // street's on both.
                let bays = [m < 2, m == 1];
                self.add_road(classes[m], line, bays, WALK, [ids[k - 1], ids[k]]);
            }
            if m == 0 {
                // The lane down to the quay.
                let top = ids[stops.iter().position(|s| s.1.is_none()).expect("added")];
                let (za, zb) = (self.line(0, h.x), h.face + 15.0);
                let end = self.junction(h.x, zb);
                let n = ((za - zb) / 2.5).ceil() as usize;
                let line = (0..=n)
                    .map(|i| (h.x, za + (zb - za) * i as f64 / n as f64))
                    .collect();
                self.add_road(RoadClass::Quay, line, [true, true], 0.0, [top, end]);
            }
        }
        for (k, &x) in xs.iter().enumerate() {
            for m in 0..2 {
                let (za, zb) = (self.line(m, x), self.line(m + 1, x));
                let n = ((zb - za) / 2.5).ceil() as usize;
                let line = (0..=n)
                    .map(|i| (x, za + (zb - za) * i as f64 / n as f64))
                    .collect();
                self.add_road(
                    RoadClass::Cross,
                    line,
                    [false, false],
                    WALK,
                    [nodes[m][k], nodes[m + 1][k]],
                );
            }
        }
        // The square lies beside the middle cross street, on the side
        // away from the low spot.
        let side = if self.coast.low_spot_x > xs[2] {
            -1.0
        } else {
            1.0
        };
        self.square_x = xs[2] + side * (3.0 + WALK + 0.8 + 15.0);
    }

    /// The square between the shore road and the main street, with the
    /// fountain.
    fn square(&mut self) {
        let (x0, x1) = (self.square_x - 15.0, self.square_x + 15.0);
        let (mut z0, mut z1) = (f64::NEG_INFINITY, f64::INFINITY);
        for k in 0..=12 {
            let x = x0 + (x1 - x0) * k as f64 / 12.0;
            z0 = z0.max(self.line(0, x) + 3.0 + WALK + 0.5);
            z1 = z1.min(self.line(1, x) - 3.0 - BAY - WALK - 0.5);
        }
        let area = Obb::new(
            (self.square_x, 0.5 * (z0 + z1)),
            (15.0, 0.5 * (z1 - z0)),
            0.0,
        );
        self.lots.push(area);
        self.town.paved.push(Paved {
            kind: PavedKind::Square,
            area,
        });
        let (cx, cz) = area.c;
        self.prop(PropKind::Fountain, cx, cz, 0.0, 1.0, 0);
        for (k, (dx, dz)) in [(-5.5, 0.0), (5.5, 0.0), (0.0, -4.6), (0.0, 4.6)]
            .into_iter()
            .enumerate()
        {
            // Benches look at the fountain.
            let yaw = f64::atan2(-dx, -dz);
            self.prop(PropKind::Bench, cx + dx, cz + dz, yaw, 1.0, k as u32);
        }
        for sx in [-1.0, 1.0] {
            for sz in [-1.0, 1.0] {
                let (x, z) = (cx + sx * 12.5, cz + sz * (area.half.1 - 2.2));
                self.prop(PropKind::Tree, x, z, 0.0, 0.85, 1);
                self.trees.push((x, z, 2.0));
                self.prop(
                    PropKind::Lamp,
                    cx + sx * 8.0,
                    cz + sz * (area.half.1 - 0.8),
                    0.0,
                    1.0,
                    0,
                );
            }
        }
        for k in 0..3u32 {
            let x = cx - 9.0 + 9.0 * k as f64;
            self.prop(PropKind::Table, x, cz + 0.55 * area.half.1, 0.0, 1.0, k);
        }
    }

    /// The quay: sheds, the two piers, boats, crates and bollards.
    fn harbour(&mut self) {
        let h = self.coast.harbour();
        let area = Obb::new(
            (h.x, 0.5 * (h.face + h.back)),
            (h.half, 0.5 * (h.back - h.face)),
            0.0,
        );
        self.town.paved.push(Paved {
            kind: PavedKind::Quay,
            area,
        });
        // Sheds either side of the lane, doors to the water.
        let z = h.face + 22.5;
        let lane = 3.0 + BAY + 1.2;
        for side in [-1.0, 1.0] {
            let wide = self.rng.range(11.0, 12.5);
            let x = h.x + side * (lane + 0.5 * wide);
            self.special(BuildingKind::Warehouse, x, z, PI, (wide, 9.0), 1, 6);
            let x2 = h.x + side * (lane + wide + 1.2 + 3.4);
            self.special(BuildingKind::BoatShed, x2, z - 0.5, PI, (6.8, 10.0), 1, 2);
        }
        for side in [-1.0, 1.0] {
            let x = h.x + side * 13.0;
            let start = (x, h.face + 0.6);
            self.pier(start, PI, 24.0, 2.8, h.top - 0.3);
            // Boats along it, on its outer side.
            for (k, along) in [8.0, 18.5].into_iter().enumerate() {
                let bx = x + side * (1.4 + 1.5 + 0.6);
                let yaw = if k == 0 { 0.0 } else { PI };
                self.boat(bx, h.face - along, yaw);
            }
            for k in 0..3 {
                let bx = h.x + side * (4.0 + 9.5 * k as f64);
                self.prop(PropKind::Bollard, bx, h.face + 0.8, 0.0, 1.0, 0);
            }
            self.prop(PropKind::Lamp, h.x + side * 22.0, h.face + 2.0, 0.0, 1.0, 0);
            let cx = h.x + side * self.rng.range(6.0, 9.0);
            let cz = h.face + self.rng.range(5.0, 9.0);
            self.prop(PropKind::Crates, cx, cz, 0.4, 1.0, 0);
        }
        // One more boat against the quay wall.
        let side = -h.bay;
        self.boat(h.x + side * 23.5, h.face - 2.2, FRAC_PI_2);
        let cx = h.x - side * 25.0;
        self.prop(PropKind::Crates, cx, h.face + 4.0, 1.1, 1.2, 1);
        // A light on the end of the mole.
        let tip = h.mole()[2];
        self.prop(PropKind::Lamp, tip.0, tip.1, 0.0, 1.0, 0);
    }

    fn pier(&mut self, start: (f64, f64), yaw: f64, length: f64, width: f64, deck: f64) {
        let n = (length / Pier::BENT).round().max(1.0) as usize;
        let bed = (0..n)
            .map(|k| {
                let s = (k as f64 + 0.5) * Pier::BENT;
                self.coast
                    .bed(start.0 + yaw.sin() * s, start.1 + yaw.cos() * s)
            })
            .collect();
        self.town.piers.push(Pier {
            start,
            yaw,
            length,
            width,
            deck,
            bed,
            assembly: 0,
        });
    }

    fn boat(&mut self, x: f64, z: f64, yaw: f64) {
        let colour = self.rng.below(8) as u32;
        let style = self.rng.next_u64() as u32;
        self.town.vehicles.push(Vehicle {
            kind: VehicleKind::Boat,
            pos: [x, 0.0, z],
            yaw,
            road: None,
            s: 0.0,
            dir: 1.0,
            speed: 0.0,
            cruise: 0.0,
            parked: true,
            turn: None,
            waited: 0.0,
            colour,
            style,
            adrift: false,
            damage: 0.0,
            assembly: 0,
        });
    }

    fn prop(&mut self, kind: PropKind, x: f64, z: f64, yaw: f64, scale: f64, colour: u32) {
        self.town.props.push(Prop {
            kind,
            pos: [x, self.coast.bed(x, z), z],
            yaw,
            scale,
            colour,
            down: false,
            assembly: 0,
        });
    }

    /// Floor level and foundation depth for a footprint.
    fn footing(&self, o: &Obb) -> (f64, f64) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in o.corners().into_iter().chain([o.c]) {
            let y = self.coast.bed(p.0, p.1);
            lo = lo.min(y);
            hi = hi.max(y);
        }
        (hi + 0.25, hi - lo + 0.75)
    }

    /// Places a building at a fixed spot (no checks but the footing).
    #[allow(clippy::too_many_arguments)]
    fn special(
        &mut self,
        kind: BuildingKind,
        x: f64,
        z: f64,
        yaw: f64,
        size: (f64, f64),
        storeys: u32,
        value: u32,
    ) {
        let o = Obb::new((x, z), (0.5 * size.0, 0.5 * size.1), yaw);
        let (floor, plinth) = self.footing(&o);
        self.lots.push(o);
        let b = Building {
            kind,
            x,
            z,
            yaw,
            size,
            floor,
            plinth,
            storeys,
            colour: self.rng.below(10) as u32,
            roof: self.rng.below(6) as u32,
            style: self.rng.next_u64() as u32,
            value,
            damage: 0.0,
            flood: 0.0,
            assembly: 0,
        };
        self.town.buildings.push(b);
    }

    /// True if a lot may lie on `o`: dry grass behind the wall strip, off
    /// the rock, off every road and clear of the other lots.
    fn free(&self, o: &Obb, slack: f64) -> bool {
        let c = self.coast;
        let (a, b) = o.half;
        let mut ys = (f64::INFINITY, f64::NEG_INFINITY);
        for (lx, lz) in [
            (-a, -b),
            (a, -b),
            (a, b),
            (-a, b),
            (0.0, 0.0),
            (0.0, -b),
            (0.0, b),
            (-a, 0.0),
            (a, 0.0),
        ] {
            let (x, z) = o.world(lx, lz);
            if x.abs() > 0.5 * (c.x.1 - c.x.0) - 52.0 || z > c.z.1 - 3.5 {
                return false;
            }
            if !c.buildable_land(x, z)
                || c.headland(x, z) > 0.03
                || self.inland(x, z) < WALL_STRIP.1 + 0.5
            {
                return false;
            }
            let y = c.bed(x, z);
            ys = (ys.0.min(y), ys.1.max(y));
        }
        if ys.1 - ys.0 > 1.5 {
            return false;
        }
        if self.lots.iter().any(|l| l.overlaps(o, slack)) {
            return false;
        }
        if self.trees.iter().any(|t| o.distance((t.0, t.1)) < t.2) {
            return false;
        }
        self.off_roads(o, -0.05)
    }

    /// True if `o` stays `margin` metres clear of every road and its
    /// sidewalks.
    fn off_roads(&self, o: &Obb, margin: f64) -> bool {
        let big = o.half.0.hypot(o.half.1) + 9.0 + margin.max(0.0);
        for r in &self.town.roads {
            let (dist, _, side) = r.nearest(o.c.0, o.c.1);
            if dist > big {
                continue;
            }
            let keep = r.reach(side) + margin;
            if r.pts.iter().any(|p| o.distance((p[0], p[2])) < keep) {
                return false;
            }
        }
        true
    }

    /// The lot and the footprint of a plot fronting `road` on `side`,
    /// its middle `s` metres along.
    fn front(&self, road: &Road, side: usize, s: f64, p: &Plot) -> (Obb, Obb) {
        let (q, t) = road.at(s);
        // Out from the road on this side, and the yaw that faces back at
        // it.
        let sign = if side == 1 { 1.0 } else { -1.0 };
        let out = (-t.1 * sign, t.0 * sign);
        let yaw = (-out.0).atan2(-out.1);
        let reach = road.reach(side);
        let deep = p.setback + p.depth + p.back;
        let lot_c = reach + 0.5 * deep;
        let house_c = reach + p.setback + 0.5 * p.depth;
        (
            Obb::new(
                (q[0] + out.0 * lot_c, q[2] + out.1 * lot_c),
                (0.5 * p.w + p.side, 0.5 * deep),
                yaw,
            ),
            Obb::new(
                (q[0] + out.0 * house_c, q[2] + out.1 * house_c),
                (0.5 * p.w, 0.5 * p.depth),
                yaw,
            ),
        )
    }

    /// Tries to place `p` on `road`; true if it went in.
    fn place(&mut self, road: &Road, side: usize, s: f64, p: &Plot) -> bool {
        let (lot, house) = self.front(road, side, s, p);
        if !self.free(&lot, 0.02) {
            return false;
        }
        let (floor, plinth) = self.footing(&house);
        self.lots.push(lot);
        let cottage = p.kind == BuildingKind::Cottage;
        let b = Building {
            kind: p.kind,
            x: house.c.0,
            z: house.c.1,
            yaw: house.yaw,
            size: (p.w, p.depth),
            floor,
            plinth,
            storeys: p.storeys,
            colour: self.rng.below(10) as u32,
            roof: self.rng.below(6) as u32,
            style: self.rng.next_u64() as u32,
            value: p.value,
            damage: 0.0,
            flood: 0.0,
            assembly: 0,
        };
        self.town.buildings.push(b);
        // A hedge along the front garden, with a gap for the path.
        if cottage && p.setback >= 1.7 && self.rng.uniform() < 0.75 {
            let lz = 0.5 * p.depth + p.setback - 0.45;
            let half = 0.5 * p.w + p.side - 0.2;
            for (a, b) in [(-half, -1.0), (1.0, half)] {
                let (x, z) = house.world(0.5 * (a + b), lz);
                self.prop(PropKind::Hedge, x, z, house.yaw, b - a, 0);
            }
        }
        if p.kind == BuildingKind::Cafe && p.setback >= 2.5 {
            for lx in [-0.25 * p.w, 0.25 * p.w] {
                let (x, z) = house.world(lx, 0.5 * p.depth + 0.5 * p.setback + 0.3);
                let colour = self.rng.below(4) as u32;
                self.prop(PropKind::Table, x, z, house.yaw, 1.0, colour);
            }
        }
        true
    }

    /// The town hall opposite the square, the church up the slope and the
    /// lighthouse on the headland away from the harbour.
    fn landmarks(&mut self) {
        let roads = self.town.roads.clone();
        // The stretch of a street along the shore that passes x, and how
        // far along it x is.
        let on = |class: RoadClass, x: f64| -> Option<(usize, f64)> {
            roads.iter().enumerate().find_map(|(i, r)| {
                let (a, b) = (r.pts[0], r.pts[r.pts.len() - 1]);
                (r.class == class && x >= a[0] && x <= b[0]).then(|| {
                    let z = a[2] + (b[2] - a[2]) * (x - a[0]) / (b[0] - a[0]);
                    (i, r.nearest(x, z).1)
                })
            })
        };
        if let Some((r, s)) = on(RoadClass::Main, self.square_x) {
            let hall = Plot {
                kind: BuildingKind::TownHall,
                w: 16.0,
                depth: 10.0,
                storeys: 2,
                setback: 2.4,
                side: 1.0,
                back: 0.5,
                value: 20,
            };
            // The inland side of the main street is its right.
            for ds in [0.0, -3.0, 3.0, -6.0, 6.0] {
                if self.place(&roads[r], 1, s + ds, &hall) {
                    break;
                }
            }
        }
        let church_x = self.square_x - 62.0 * self.square_x.signum();
        if let Some((r, s)) = on(RoadClass::Back, church_x) {
            let church = Plot {
                kind: BuildingKind::Church,
                w: 19.0,
                depth: 8.6,
                storeys: 1,
                setback: 2.2,
                side: 1.5,
                back: 0.5,
                value: 12,
            };
            let mut s = s;
            for _ in 0..12 {
                if self.place(&roads[r], 1, s, &church) {
                    break;
                }
                s += 2.0;
            }
        }
        // The lighthouse: the most seaward flat rock on the far headland.
        let c = self.coast;
        let end = -c.harbour_x.signum();
        let mut best: Option<(f64, f64)> = None;
        for kz in 0..28 {
            let z = -50.0 + 2.5 * kz as f64;
            for kx in 0..12 {
                let x = end * (192.0 - 2.5 * kx as f64);
                let o = Obb::new((x, z), (4.5, 4.5), 0.0);
                let ys: Vec<f64> = o
                    .corners()
                    .into_iter()
                    .chain([o.c])
                    .map(|p| c.bed(p.0, p.1))
                    .collect();
                let lo = ys.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                if lo > 5.0 && hi - lo < 1.6 && c.headland(x, z) > 0.97 && best.is_none() {
                    best = Some((x, z));
                }
            }
        }
        let (x, z) = best.unwrap_or((end * 184.0, 6.0));
        self.special(BuildingKind::Lighthouse, x, z, PI, (7.0, 7.0), 5, 8);
    }

    /// What to build `s` metres along a street of `class` at `(x, z)`.
    fn pick(&mut self, class: RoadClass, x: f64, run: &mut u32) -> Plot {
        let r = self.rng.uniform();
        let centre = (x - self.square_x).abs() < 58.0;
        let (shops, terraces) = match class {
            RoadClass::Main if centre => (0.55, 0.4),
            RoadClass::Main => (0.12, 0.45),
            RoadClass::Shore if centre => (0.5, 0.2),
            RoadClass::Shore => (0.15, 0.15),
            RoadClass::Cross if centre => (0.2, 0.35),
            _ => (0.0, 0.12),
        };
        let kind = if *run > 0 {
            *run -= 1;
            BuildingKind::Townhouse
        } else if r < shops {
            if self.rng.uniform() < 0.4 {
                BuildingKind::Cafe
            } else {
                BuildingKind::Shop
            }
        } else if r < shops + terraces {
            *run = 1 + self.rng.below(3) as u32;
            BuildingKind::Townhouse
        } else {
            BuildingKind::Cottage
        };
        let rng = &mut self.rng;
        match kind {
            BuildingKind::Townhouse => Plot {
                kind,
                w: rng.range(5.2, 6.4),
                depth: rng.range(7.2, 8.4),
                storeys: 2 + (rng.uniform() < 0.35) as u32,
                setback: 0.4,
                side: 0.05,
                back: 0.6,
                value: 6,
            },
            BuildingKind::Shop | BuildingKind::Cafe => Plot {
                kind,
                w: rng.range(7.0, 9.5),
                depth: rng.range(7.0, 8.2),
                storeys: 1 + (rng.uniform() < 0.55) as u32,
                setback: if kind == BuildingKind::Cafe && class != RoadClass::Main {
                    2.8
                } else {
                    0.4
                },
                side: 0.15,
                back: 0.5,
                value: 5,
            },
            _ => Plot {
                kind,
                w: rng.range(7.0, 9.6),
                depth: rng.range(6.4, 7.8),
                storeys: 1 + (rng.uniform() < 0.45) as u32,
                setback: match class {
                    RoadClass::Back | RoadClass::Cross => rng.range(1.8, 3.2),
                    _ => rng.range(0.8, 2.0),
                },
                side: rng.range(0.7, 1.8),
                back: rng.range(0.5, 1.5),
                value: 4,
            },
        }
    }

    /// Fills the streets with houses and shops, the main street first.
    fn houses(&mut self) {
        let roads = self.town.roads.clone();
        let order = [
            RoadClass::Main,
            RoadClass::Shore,
            RoadClass::Back,
            RoadClass::Cross,
        ];
        for class in order {
            for road in roads.iter().filter(|r| r.class == class) {
                for side in 0..2 {
                    let len = road.length();
                    let mut s = 3.0;
                    let mut run = 0u32;
                    while s < len - 3.0 {
                        let x = road.at(s).0[0];
                        let mut p = self.pick(class, x, &mut run);
                        let mut done = false;
                        // Try it as it is, then shallower.
                        for _ in 0..3 {
                            let mid = s + 0.5 * p.w + p.side;
                            if mid + 0.5 * p.w + p.side > len - 2.0 {
                                break;
                            }
                            if self.place(road, side, mid, &p) {
                                s = mid + 0.5 * p.w + p.side + 0.05;
                                done = true;
                                break;
                            }
                            p.depth -= 0.8;
                            p.setback = (p.setback - 0.8).max(0.4);
                            p.back = 0.3;
                            if p.depth < 5.6 {
                                break;
                            }
                        }
                        if !done {
                            run = 0;
                            s += 1.0;
                        }
                    }
                }
            }
        }
    }

    /// Lamps and benches along the streets.
    fn street_furniture(&mut self) {
        let roads = self.town.roads.clone();
        let mut n = 0u32;
        for road in &roads {
            let len = road.length();
            match road.class {
                RoadClass::Main | RoadClass::Shore | RoadClass::Back => {
                    let mut s = 11.0;
                    while s < len - 9.0 {
                        n += 1;
                        let side = (n % 2) as usize;
                        self.kerb(road, side, s, 0.35, PropKind::Lamp, 0.0);
                        s += if road.class == RoadClass::Back {
                            34.0
                        } else {
                            23.0
                        };
                    }
                }
                _ => {}
            }
            if road.class == RoadClass::Shore {
                // Benches on the promenade look out to sea.
                let mut s = 17.0;
                while s < len - 9.0 {
                    self.kerb(road, 0, s, 0.5, PropKind::Bench, PI);
                    s += 27.0;
                }
            }
        }
    }

    /// A prop on the sidewalk of `road`, `inset` metres in from its outer
    /// edge, turned `turn` from facing the road.
    fn kerb(&mut self, road: &Road, side: usize, s: f64, inset: f64, kind: PropKind, turn: f64) {
        let (q, t) = road.at(s);
        let sign = if side == 1 { 1.0 } else { -1.0 };
        let out = (-t.1 * sign, t.0 * sign);
        let d = road.reach(side) - inset;
        let (x, z) = (q[0] + out.0 * d, q[2] + out.1 * d);
        // Not in the mouth of another street.
        for r in &self.town.roads {
            let (dist, _, sd) = r.nearest(x, z);
            if dist < r.half(sd) + 0.3 {
                return;
            }
        }
        let yaw = (-out.0).atan2(-out.1) + turn;
        self.prop(kind, x, z, yaw, 1.0, 0);
        if kind == PropKind::Lamp {
            self.trees.push((x, z, 0.5));
        }
    }

    /// The beach: a pier, a row of huts, umbrellas.
    fn beach(&mut self) {
        let c = self.coast;
        let h = c.harbour();
        // The pier stands in the half of the bay away from the harbour,
        // clear of the low spot.
        let far = -h.x.signum();
        let x = [35.0, 60.0, 85.0]
            .into_iter()
            .map(|d| far * d)
            .max_by(|a, b| {
                (a - c.low_spot_x)
                    .abs()
                    .total_cmp(&(b - c.low_spot_x).abs())
            })
            .expect("three spots");
        let s = c.shoreline(x);
        let start = (x, s + WALL_STRIP.0 - 3.0);
        let deck = c.bed(start.0, start.1) + 0.9;
        self.pier(start, PI, 54.0, 3.2, deck);
        self.boat(x + 4.0, s - 24.0, PI);
        // Huts in a row at the top of the beach.
        let hx = x - far * 22.0;
        for k in 0..6u32 {
            let x = hx - far * 3.1 * k as f64;
            let z = c.shoreline(x) + WALL_STRIP.0 - 3.5;
            self.prop(PropKind::BeachHut, x, z, PI, 1.0, k);
        }
        let mut placed: Vec<(f64, f64)> = Vec::new();
        for _ in 0..400 {
            if placed.len() >= 22 {
                break;
            }
            let ux = self.rng.range(-145.0, 145.0);
            let d = self.rng.range(8.0, WALL_STRIP.0 - 5.0);
            let uz = c.shoreline(ux) + d;
            if (ux - h.x).abs() < h.half + 14.0
                || c.headland(ux, uz) > 0.02
                || (ux - x).abs() < 5.0
                || placed.iter().any(|p| (p.0 - ux).hypot(p.1 - uz) < 4.5)
            {
                continue;
            }
            placed.push((ux, uz));
            let yaw = self.rng.range(0.0, TAU);
            let colour = self.rng.below(5) as u32;
            self.prop(PropKind::Umbrella, ux, uz, yaw, 1.0, colour);
        }
    }

    /// Trees and bushes wherever there is room, pines on the high ground.
    fn greenery(&mut self) {
        let c = self.coast;
        let half = 0.5 * (c.x.1 - c.x.0);
        let mut n = 0;
        for _ in 0..9000 {
            if n >= 300 {
                break;
            }
            let x = self.rng.range(-half + 6.0, half - 6.0);
            // The headlands are wooded all the way out.
            let from = if c.headland(x, 30.0) > 0.5 {
                -45.0
            } else {
                c.shoreline(x) + WALL_STRIP.1 + 1.5
            };
            let z = self.rng.range(from, c.z.1 - 2.0);
            let r = self.rng.uniform();
            let scale = self.rng.range(0.75, 1.25);
            let yaw = self.rng.range(0.0, TAU);
            let rock = c.headland(x, z);
            let y = c.bed(x, z);
            // On the headlands only where the top is flat enough to be
            // grassed.
            let steep = (c.bed(x + 2.0, z) - y)
                .abs()
                .max((c.bed(x, z + 2.0) - y).abs());
            if steep > 1.1 || y < 1.0 || (rock > 0.05 && (y < 6.2 || r < 0.35)) {
                continue;
            }
            if c.ground(x, z) == Ground::Sand {
                continue;
            }
            let h = c.harbour();
            if (x - h.x).abs() < h.half + 4.0 && z < h.back + 12.0 {
                continue;
            }
            let high = rock > 0.05 || z > 124.0;
            let kind = if high || r < 0.22 {
                PropKind::Pine
            } else if r < 0.36 {
                PropKind::Bush
            } else {
                PropKind::Tree
            };
            let radius = match kind {
                PropKind::Bush => 0.9,
                PropKind::Pine => 1.5 * scale,
                _ => 2.0 * scale,
            };
            if self
                .trees
                .iter()
                .any(|t| (t.0 - x).hypot(t.1 - z) < 0.8 * (t.2 + radius) + 0.6)
            {
                continue;
            }
            // Gardens may have trees; walls, roads and paving may not.
            let o = Obb::new((x, z), (0.6, 0.6), 0.0);
            if self
                .town
                .paved
                .iter()
                .any(|p| p.area.distance((x, z)) < 1.2)
                || !self.off_roads(&o, radius * 0.6)
                || self
                    .town
                    .buildings
                    .iter()
                    .any(|b| b.footprint().distance((x, z)) < 0.55 * radius + 0.6)
            {
                continue;
            }
            self.trees.push((x, z, radius));
            let colour = self.rng.below(4) as u32;
            self.prop(kind, x, z, yaw, scale, colour);
            n += 1;
        }
    }

    /// Parked cars in the bays, cars and trucks on the roads.
    fn traffic(&mut self) {
        let roads = self.town.roads.clone();
        for (r, road) in roads.iter().enumerate() {
            let len = road.length();
            for side in 0..2 {
                if !road.bays[side] {
                    continue;
                }
                let quay = road.class == RoadClass::Quay;
                let (mut s, end) = if quay {
                    (len - 11.0, len - 4.0)
                } else {
                    (10.0, len - 10.0)
                };
                while s < end {
                    let u = self.rng.uniform();
                    let truck = quay || u < 0.03;
                    let step = if truck { 8.2 } else { 5.6 };
                    if u < if quay { 0.8 } else { 0.34 } {
                        let dir = if side == 1 { 1.0 } else { -1.0 };
                        let (p, t) = road.at(s);
                        let off = (0.5 * road.width + 0.5 * BAY + 0.05) * dir;
                        let pos = [p[0] - t.1 * off, p[1], p[2] + t.0 * off];
                        let yaw = (t.0 * dir).atan2(t.1 * dir);
                        let kind = if truck {
                            VehicleKind::Truck
                        } else {
                            VehicleKind::Car
                        };
                        self.vehicle(kind, pos, yaw, r, s, dir, true);
                    }
                    s += step;
                }
            }
        }
        // Driving: spread over the streets.
        let mut k = 0;
        let mut tries = 0;
        while k < 16 && tries < 400 {
            tries += 1;
            let r = self.rng.below(roads.len());
            let road = &roads[r];
            if road.class == RoadClass::Quay && k != 3 {
                continue;
            }
            let dir = if self.rng.uniform() < 0.5 { 1.0 } else { -1.0 };
            let s = self.rng.range(TURN + 3.0, road.length() - TURN - 3.0);
            let (pos, yaw) = road.lane(s, dir);
            if self
                .town
                .vehicles
                .iter()
                .any(|v| !v.parked && (v.pos[0] - pos[0]).hypot(v.pos[2] - pos[2]) < 14.0)
            {
                continue;
            }
            let kind = if k % 5 == 3 {
                VehicleKind::Truck
            } else {
                VehicleKind::Car
            };
            self.vehicle(kind, pos, yaw, r, s, dir, false);
            k += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn vehicle(
        &mut self,
        kind: VehicleKind,
        pos: [f64; 3],
        yaw: f64,
        road: usize,
        s: f64,
        dir: f64,
        parked: bool,
    ) {
        let cruise = if kind == VehicleKind::Truck {
            self.rng.range(5.0, 6.5)
        } else {
            self.rng.range(6.5, 9.0)
        };
        let colour = self.rng.below(8) as u32;
        let style = self.rng.next_u64() as u32;
        self.town.vehicles.push(Vehicle {
            kind,
            pos,
            yaw,
            road: Some(road),
            s,
            dir,
            speed: if parked { 0.0 } else { cruise },
            cruise,
            parked,
            turn: None,
            waited: 0.0,
            colour,
            style,
            adrift: false,
            damage: 0.0,
            assembly: 0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::AssemblyKind;

    fn town(seed: u32) -> (Coast, Town) {
        let coast = Coast::new(seed);
        let town = Town::generate(&coast, seed);
        (coast, town)
    }

    #[test]
    fn the_same_seed_gives_the_same_town() {
        let (_, a) = town(5);
        let (_, b) = town(5);
        assert_eq!(a, b);
        let (_, c) = town(6);
        assert_ne!(a.buildings, c.buildings);
    }

    #[test]
    fn a_town_has_everything() {
        for seed in 1..=8 {
            let (_, t) = town(seed);
            let n = t.buildings.len();
            assert!((100..=170).contains(&n), "seed {seed}: {n} buildings");
            let count = |k: BuildingKind| t.buildings.iter().filter(|b| b.kind == k).count();
            for kind in [
                BuildingKind::TownHall,
                BuildingKind::Church,
                BuildingKind::Lighthouse,
            ] {
                assert_eq!(count(kind), 1, "seed {seed}: {kind:?}");
            }
            assert!(count(BuildingKind::Cottage) > 30, "seed {seed}");
            assert!(count(BuildingKind::Townhouse) > 10, "seed {seed}");
            assert!(count(BuildingKind::Shop) + count(BuildingKind::Cafe) > 6);
            assert_eq!(
                count(BuildingKind::Warehouse) + count(BuildingKind::BoatShed),
                4
            );
            let of = |k: VehicleKind| t.vehicles.iter().filter(|v| v.kind == k).count();
            assert!(of(VehicleKind::Car) > 15, "seed {seed}: cars");
            assert!(of(VehicleKind::Truck) >= 3, "seed {seed}: trucks");
            assert!(of(VehicleKind::Boat) >= 5, "seed {seed}: boats");
            assert!(t.vehicles.iter().filter(|v| !v.parked).count() >= 10);
            assert_eq!(t.piers.len(), 3);
            let trees = t
                .props
                .iter()
                .filter(|p| matches!(p.kind, PropKind::Tree | PropKind::Pine))
                .count();
            assert!(trees > 100, "seed {seed}: {trees} trees");
        }
    }

    #[test]
    fn buildings_stand_on_dry_land_off_the_roads_and_the_wall_strip() {
        for seed in 1..=8 {
            let (coast, t) = town(seed);
            let h = coast.harbour();
            for b in &t.buildings {
                let f = b.footprint();
                for p in f.corners().into_iter().chain([f.c]) {
                    let y = coast.bed(p.0, p.1);
                    assert!(y > 0.8, "seed {seed}: {:?} at {p:?} is wet", b.kind);
                    assert!(b.floor >= y, "floor above the ground");
                    assert!(b.floor - b.plinth < y, "foundation reaches the ground");
                    let d = p.1 - coast.shoreline(p.0);
                    assert!(
                        d < WALL_STRIP.0 || d > WALL_STRIP.1,
                        "seed {seed}: {:?} at {p:?} is on the wall strip",
                        b.kind
                    );
                    match b.kind {
                        BuildingKind::Warehouse | BuildingKind::BoatShed => {
                            assert!(h.on_quay(p.0, p.1), "sheds stand on the quay")
                        }
                        BuildingKind::Lighthouse => {
                            assert_eq!(coast.ground(p.0, p.1), Ground::Rock)
                        }
                        _ => assert!(coast.buildable_land(p.0, p.1), "seed {seed}: {:?}", b.kind),
                    }
                    for r in &t.roads {
                        let (dist, _, side) = r.nearest(p.0, p.1);
                        assert!(
                            dist > r.reach(side) - 0.15,
                            "seed {seed}: {:?} at {p:?} is on a road",
                            b.kind
                        );
                    }
                }
                // No road runs through it either.
                for r in &t.roads {
                    for q in &r.pts {
                        assert!(f.distance((q[0], q[2])) > 0.5 * r.width);
                    }
                }
            }
        }
    }

    #[test]
    fn footprints_do_not_overlap() {
        for seed in 1..=8 {
            let (_, t) = town(seed);
            for (i, a) in t.buildings.iter().enumerate() {
                for b in &t.buildings[i + 1..] {
                    assert!(
                        !a.footprint().overlaps(&b.footprint(), 0.01),
                        "seed {seed}: {:?} at ({:.1}, {:.1}) overlaps {:?} at ({:.1}, {:.1})",
                        a.kind,
                        a.x,
                        a.z,
                        b.kind,
                        b.x,
                        b.z
                    );
                }
                // Trees keep clear of walls.
                for p in &t.props {
                    if matches!(p.kind, PropKind::Tree | PropKind::Pine) {
                        assert!(a.footprint().distance((p.pos[0], p.pos[2])) > 0.4);
                    }
                }
            }
        }
    }

    #[test]
    fn some_of_the_town_is_low_and_some_is_safe() {
        for seed in 1..=8 {
            let (_, t) = town(seed);
            let low = t.buildings.iter().filter(|b| b.floor < 3.6).count();
            let high = t.buildings.iter().filter(|b| b.floor > 5.0).count();
            assert!(low >= 12, "seed {seed}: {low} low buildings");
            assert!(high >= 20, "seed {seed}: {high} high buildings");
        }
    }

    #[test]
    fn every_vehicle_is_on_a_road_and_every_boat_afloat() {
        for seed in 1..=8 {
            let (coast, t) = town(seed);
            for v in &t.vehicles {
                if v.kind == VehicleKind::Boat {
                    assert!(
                        coast.bed(v.pos[0], v.pos[2]) < -1.0,
                        "seed {seed}: boat aground"
                    );
                    continue;
                }
                let road = &t.roads[v.road.expect("cars have a road")];
                let (d, s, side) = road.nearest(v.pos[0], v.pos[2]);
                assert!((s - v.s).abs() < 0.5);
                if v.parked {
                    assert!(road.bays[side], "parked in a bay");
                    assert!(d > 0.5 * road.width && d < road.half(side));
                } else {
                    assert!((d - 0.25 * road.width).abs() < 0.05, "in its lane");
                    // On the right.
                    assert_eq!(side, (v.dir > 0.0) as usize);
                }
            }
        }
    }

    #[test]
    fn traffic_keeps_to_the_roads_and_keeps_its_distance() {
        let (_, mut t) = town(3);
        let start: Vec<[f64; 3]> = t.vehicles.iter().map(|v| v.pos).collect();
        let mut travelled = vec![0.0; t.vehicles.len()];
        let mut closest = f64::INFINITY;
        for step in 0..(240.0 / 0.05) as usize {
            let before: Vec<[f64; 3]> = t.vehicles.iter().map(|v| v.pos).collect();
            t.drive(0.05);
            for (i, v) in t.vehicles.iter().enumerate() {
                let moved = (v.pos[0] - before[i][0]).hypot(v.pos[2] - before[i][2]);
                travelled[i] += moved;
                if v.parked || v.kind == VehicleKind::Boat {
                    assert_eq!(v.pos, start[i], "parked vehicles stay");
                    continue;
                }
                assert!(moved < 0.6, "step {step}: vehicle {i} jumped {moved} m");
                let d = t
                    .roads
                    .iter()
                    .map(|r| r.nearest(v.pos[0], v.pos[2]).0)
                    .fold(f64::INFINITY, f64::min);
                assert!(d < 6.0, "step {step}: vehicle {i} is {d} m off the road");
                for (j, o) in t.vehicles.iter().enumerate() {
                    if j != i && !o.parked {
                        closest = closest.min((v.pos[0] - o.pos[0]).hypot(v.pos[2] - o.pos[2]));
                    }
                }
            }
        }
        for (i, v) in t.vehicles.iter().enumerate() {
            if !v.parked {
                assert!(travelled[i] > 300.0, "vehicle {i} went {} m", travelled[i]);
            }
        }
        assert!(closest > 1.6, "two vehicles came within {closest} m");
    }

    #[test]
    fn everything_has_an_assembly_made_of_parts() {
        let (_, t) = town(2);
        let all = t.assemblies();
        let sources = t.sources();
        assert_eq!(all.len(), sources.len());
        for (i, b) in t.buildings.iter().enumerate() {
            assert_eq!(sources[b.assembly], Source::Building(i));
            let a = &all[b.assembly];
            assert_eq!(a.kind, AssemblyKind::Building);
            assert!(
                (10..=48).contains(&a.parts.len()),
                "{:?} has {} parts",
                b.kind,
                a.parts.len()
            );
        }
        for (i, v) in t.vehicles.iter().enumerate() {
            assert_eq!(sources[v.assembly], Source::Vehicle(i));
            let want = if v.kind == VehicleKind::Boat {
                AssemblyKind::Boat
            } else {
                AssemblyKind::Vehicle
            };
            assert_eq!(all[v.assembly].kind, want);
            assert_eq!(all[v.assembly].origin[0], v.pos[0] as f32);
        }
        for (i, p) in t.piers.iter().enumerate() {
            assert_eq!(sources[p.assembly], Source::Pier(i));
            assert_eq!(all[p.assembly].kind, AssemblyKind::Pier);
        }
        for (i, p) in t.props.iter().enumerate() {
            assert_eq!(sources[p.assembly], Source::Prop(i));
            assert!(!all[p.assembly].parts.is_empty());
        }
        let parts: usize = all.iter().map(|a| a.parts.len()).sum();
        assert!(parts < 9000, "{parts} parts");
    }
}
