//! One run of the game: build before the storm, live through it, count
//! the cost, and again with a bigger storm.
//!
//! Building costs two things. **Materials** are taken when a tile is
//! ordered (and given back if the order is cancelled before work starts).
//! **Time**: every tile takes crew-seconds of work, the crews work through
//! the orders in turn, and the storm comes when the countdown runs out,
//! built or not. A tile half built when the storm arrives stands at half
//! height. The crews keep working through the storm, so a gap can still be
//! plugged with sandbags while the sea comes in.

use std::collections::VecDeque;

use crate::bodies::Bodies;
use crate::coast::Coast;
use crate::shore::{line_cells, Shore, ShoreEvent};
use crate::storm::Storm;
use crate::town::Source;
use crate::town::Town;
use crate::walls::{FailureMode, Materials, WallKind};

/// Where the run is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Building; the storm comes in `left` seconds.
    Build {
        /// Seconds to the storm.
        left: f64,
    },
    /// The storm, `t` seconds in.
    Storm {
        /// Seconds since it began.
        t: f64,
    },
    /// The storm is over; the report is up.
    Report,
    /// The town is lost.
    Lost,
}

/// What an order does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Build a new tile.
    Build,
    /// Bring a damaged tile back to full health.
    Repair,
}

/// A job for the crews.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    /// Cell of the tile.
    pub cell: usize,
    /// Wall kind.
    pub kind: WallKind,
    /// What to do.
    pub work: Work,
    /// Crew-seconds the whole job takes.
    pub total: f64,
    /// Crew-seconds done.
    pub done: f64,
    /// Materials it took.
    pub cost: Materials,
    /// Health of the tile when a repair started.
    pub from_health: f64,
}

/// A wall drawn but not yet ordered: what it would cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Cells it would build on (only the ones that can take a tile).
    pub cells: Vec<usize>,
    /// For each of `cells`, the point of the drawn line nearest it and the
    /// line's direction there.
    pub guides: Vec<([f64; 2], [f64; 2])>,
    /// Cells on the line that cannot, with why.
    pub blocked: Vec<(usize, &'static str)>,
    /// Materials for all of it.
    pub cost: Materials,
    /// Crew-seconds for all of it.
    pub time: f64,
    /// True if the stock covers it.
    pub affordable: bool,
}

/// What a storm did, for the report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Which storm.
    pub storm: u32,
    /// Buildings flooded (standing water over the floor).
    pub flooded: u32,
    /// Buildings collapsed in this storm.
    pub collapsed: u32,
    /// Buildings standing after it.
    pub standing: u32,
    /// Tiles breached in this storm, by how.
    pub breaches: Vec<(WallKind, FailureMode)>,
    /// Tiles that came through damaged.
    pub damaged: u32,
    /// Highest water against the wall, m above mean sea level.
    pub peak_level: f64,
    /// Materials the town sends for the next storm.
    pub income: Materials,
}

/// One run.
pub struct Game {
    /// Water, ground and walls.
    pub shore: Shore,
    /// The town.
    pub town: Town,
    /// Everything breakable in it as rigid bodies.
    pub bodies: Bodies,
    /// What each of the bodies' assemblies stands for in the town.
    pub owners: Vec<Source>,
    /// Building stock.
    pub stock: Materials,
    /// Crews; each works on one order at a time.
    pub crews: usize,
    /// Jobs in the order they were given.
    pub orders: VecDeque<Order>,
    /// The next storm, or the one going on.
    pub storm: Storm,
    /// Where the run is.
    pub phase: Phase,
    /// The last report.
    pub report: Option<Report>,
    /// Breaches since the caller last took them (for sound and effects).
    pub events: Vec<ShoreEvent>,
    /// Water time step, s.
    pub water_dt: f64,
    seed: u32,
    carry: f64,
    collapsed_before: u32,
}

/// Seconds to build before the first storm.
pub const FIRST_COUNTDOWN: f64 = 150.0;
/// Seconds to build between storms.
pub const COUNTDOWN: f64 = 120.0;
/// Share of the town's value that may be lost before the run ends.
pub const LOSE_SHARE: f64 = 0.5;

impl Game {
    /// A new run on the coast from `seed`, with water cells of `dx` m.
    pub fn new(seed: u32, dx: f64) -> Self {
        let coast = Coast::new(seed);
        let town = Town::generate(&coast, seed);
        let mut shore = Shore::new(coast, dx);
        // Everything in the town is a breakable assembly, in the order of
        // `Town::sources`.
        let owners = town.sources();
        let bodies = Bodies::new(&shore, town.assemblies());
        bodies.apply_obstacles(&mut shore);
        Self {
            shore,
            town,
            bodies,
            owners,
            stock: Materials::new(500, 260, 420, 240),
            crews: 4,
            orders: VecDeque::new(),
            storm: Storm::nth(1, seed),
            phase: Phase::Build {
                left: FIRST_COUNTDOWN,
            },
            report: None,
            events: Vec::new(),
            water_dt: 1.0 / 30.0,
            seed,
            carry: 0.0,
            collapsed_before: 0,
        }
    }

    /// The cell at `(x, z)`.
    pub fn cell_at(&self, x: f64, z: f64) -> Option<usize> {
        let g = self.shore.grid();
        g.cell_at(x, z).map(|(i, j)| g.c(i, j))
    }

    /// What a wall of `kind` from cell `a` to cell `b` would take.
    pub fn plan(&self, a: usize, b: usize, kind: WallKind) -> Plan {
        let g = self.shore.grid();
        let at = |c: usize| {
            let (x, z) = g.centre(c % g.nx, c / g.nx);
            [x, z]
        };
        self.plan_path(&[at(a), at(b)], kind)
    }

    /// What a wall of `kind` along the polyline `points` (world x, z)
    /// would take: every cell the line passes through, without diagonal
    /// gaps.
    pub fn plan_path(&self, points: &[[f64; 2]], kind: WallKind) -> Plan {
        let g = self.shore.grid();
        let spec = kind.spec();
        let mut plan = Plan {
            cells: Vec::new(),
            guides: Vec::new(),
            blocked: Vec::new(),
            cost: Materials::default(),
            time: 0.0,
            affordable: true,
        };
        let cell = |p: [f64; 2]| {
            let fx = ((p[0] - g.x0) / g.dx).floor().clamp(0.0, g.nx as f64 - 1.0);
            let fz = ((p[1] - g.z0) / g.dx).floor().clamp(0.0, g.nz as f64 - 1.0);
            (fx as i32, fz as i32)
        };
        let mut seen = std::collections::HashSet::new();
        let segments: Vec<([f64; 2], [f64; 2])> = if points.len() == 1 {
            vec![(points[0], points[0])]
        } else {
            points.windows(2).map(|w| (w[0], w[1])).collect()
        };
        for (p, q) in segments {
            // Lay the wall from cell centre to cell centre: a 4-connected
            // line advances one cell per step, so the guides share it out
            // evenly, and segments that meet share an exact end.
            let (a, b) = (cell(p), cell(q));
            let centre = |(i, j): (i32, i32)| {
                let (x, z) = g.centre(i as usize, j as usize);
                [x, z]
            };
            let (ca, cb) = (centre(a), centre(b));
            let d = [cb[0] - ca[0], cb[1] - ca[1]];
            let len = d[0].hypot(d[1]);
            let raw = [q[0] - p[0], q[1] - p[1]];
            let dir = if len > 1e-6 {
                [d[0] / len, d[1] / len]
            } else if raw[0].hypot(raw[1]) > 1e-6 {
                let l = raw[0].hypot(raw[1]);
                [raw[0] / l, raw[1] / l]
            } else {
                [1.0, 0.0]
            };
            let cells = line_cells(a, b);
            let steps = (cells.len().max(2) - 1) as f64;
            for (k, (i, j)) in cells.into_iter().enumerate() {
                let c = g.c(i as usize, j as usize);
                if !seen.insert(c) {
                    continue;
                }
                if self.orders.iter().any(|o| o.cell == c) {
                    plan.blocked.push((c, "already ordered"));
                    continue;
                }
                if let Some(why) = self.shore.cannot_build(c, kind) {
                    plan.blocked.push((c, why));
                    continue;
                }
                let s = k as f64 / steps * len;
                plan.cells.push(c);
                plan.guides
                    .push(([ca[0] + dir[0] * s, ca[1] + dir[1] * s], dir));
                plan.cost.add(&spec.cost);
                plan.time += spec.build_time;
            }
        }
        plan.affordable = self.stock.covers(&plan.cost);
        plan
    }

    /// Orders the tiles of `plan` as far as the stock goes. Returns how
    /// many were ordered.
    pub fn order(&mut self, plan: &Plan, kind: WallKind) -> usize {
        if matches!(self.phase, Phase::Report | Phase::Lost) {
            return 0;
        }
        let spec = kind.spec();
        let mut n = 0;
        for (k, &c) in plan.cells.iter().enumerate() {
            if self.shore.cannot_build(c, kind).is_some() || !self.stock.take(&spec.cost) {
                continue;
            }
            self.shore.place(c, kind);
            if let Some(t) = &mut self.shore.tiles[c] {
                t.guide = plan.guides.get(k).copied();
            }
            self.orders.push_back(Order {
                cell: c,
                kind,
                work: Work::Build,
                total: spec.build_time,
                done: 0.0,
                cost: spec.cost,
                from_health: 1.0,
            });
            n += 1;
        }
        n
    }

    /// Orders repairs of every damaged tile along a line from `a` to `b`
    /// that the stock covers. Returns how many.
    pub fn repair(&mut self, a: usize, b: usize) -> usize {
        let g = self.shore.grid();
        let at = |c: usize| ((c % g.nx) as i32, (c / g.nx) as i32);
        let mut n = 0;
        for (i, j) in line_cells(at(a), at(b)) {
            let c = g.c(i as usize, j as usize);
            let Some(t) = self.shore.tiles[c] else {
                continue;
            };
            if t.state.health >= 0.98 || t.built < 1.0 || self.orders.iter().any(|o| o.cell == c) {
                continue;
            }
            let spec = t.kind.spec();
            let missing = 1.0 - t.state.health;
            let cost = spec.cost.scaled(0.7 * missing);
            if !self.stock.take(&cost) {
                continue;
            }
            self.orders.push_back(Order {
                cell: c,
                kind: t.kind,
                work: Work::Repair,
                total: spec.build_time * (0.3 + 0.7 * missing),
                done: 0.0,
                cost,
                from_health: t.state.health,
            });
            n += 1;
        }
        n
    }

    /// Removes the tiles (built or ordered) along a line from `a` to `b`.
    /// Orders not yet started give their materials back; built tiles give
    /// back a third.
    pub fn demolish(&mut self, a: usize, b: usize) -> usize {
        let g = self.shore.grid();
        let at = |c: usize| ((c % g.nx) as i32, (c / g.nx) as i32);
        let mut n = 0;
        for (i, j) in line_cells(at(a), at(b)) {
            let c = g.c(i as usize, j as usize);
            if let Some(k) = self.orders.iter().position(|o| o.cell == c) {
                let o = self.orders.remove(k).expect("index is in range");
                let back = 1.0 - o.done / o.total;
                self.stock.add(&o.cost.scaled(back).min_with(&o.cost));
                if o.work == Work::Build {
                    self.shore.remove(c);
                }
                n += 1;
                continue;
            }
            if let Some(t) = self.shore.tiles[c] {
                if !t.state.breached() {
                    self.stock
                        .add(&t.kind.spec().cost.scaled(t.state.health / 3.0));
                }
                self.shore.remove(c);
                n += 1;
            }
        }
        n
    }

    /// Brings the storm now instead of waiting for the countdown.
    pub fn start_storm(&mut self) {
        if let Phase::Build { .. } = self.phase {
            self.town.new_storm();
            self.collapsed_before =
                self.town.buildings.iter().filter(|b| b.collapsed()).count() as u32;
            self.report = Some(Report {
                storm: self.storm.number,
                ..Report::default()
            });
            self.phase = Phase::Storm { t: 0.0 };
        }
    }

    /// Goes on from the report to building for the next storm.
    pub fn next_storm(&mut self) {
        if self.phase != Phase::Report {
            return;
        }
        if let Some(r) = &self.report {
            self.stock.add(&r.income);
        }
        self.storm = Storm::nth(self.storm.number + 1, self.seed);
        self.phase = Phase::Build { left: COUNTDOWN };
    }

    /// Crew-seconds of queued work left.
    pub fn queued_work(&self) -> f64 {
        self.orders.iter().map(|o| o.total - o.done).sum()
    }

    /// Advances the run by `dt` seconds of play.
    pub fn update(&mut self, dt: f64) {
        let dt = dt.clamp(0.0, 0.1);
        match &mut self.phase {
            Phase::Build { left } => {
                *left -= dt;
                if *left <= 0.0 {
                    self.start_storm();
                }
            }
            Phase::Storm { t } => {
                *t += dt;
            }
            Phase::Report | Phase::Lost => {}
        }
        self.work(dt);
        // The water runs on a fixed step.
        self.carry += dt;
        let storm_t = match self.phase {
            Phase::Storm { t } => Some(t),
            _ => None,
        };
        while self.carry >= self.water_dt {
            self.carry -= self.water_dt;
            self.bodies.apply_obstacles(&mut self.shore);
            let storm = storm_t.map(|t| (&self.storm, t));
            let ev = self.shore.step(self.water_dt, storm);
            self.note(ev);
            self.drive(self.water_dt);
            let ev = self.bodies.step(&mut self.shore, self.water_dt);
            self.note(ev);
            self.sync_town();
            self.town.step(&self.shore, self.water_dt);
        }
        if let Phase::Storm { t } = self.phase {
            self.track_peak();
            if self.storm.over(t) {
                self.finish_storm();
            }
        }
    }

    /// Copies the bodies' damage into the town: a building is collapsed
    /// once most of its mass has broken away.
    fn sync_town(&mut self) {
        for (k, o) in self.owners.iter().enumerate() {
            match *o {
                Source::Building(i) => {
                    if let Some(b) = self.town.buildings.get_mut(i) {
                        b.damage = (self.bodies.damage(k) as f64 / 0.5).min(1.0);
                    }
                }
                Source::Vehicle(i) => {
                    if let Some(v) = self.town.vehicles.get_mut(i) {
                        v.damage = self.bodies.damage(k) as f64;
                        v.adrift |= self.bodies.adrift(k);
                    }
                }
                Source::Prop(i) => {
                    if let Some(p) = self.town.props.get_mut(i) {
                        p.down |= self.bodies.damage(k) > 0.5;
                    }
                }
                Source::Pier(_) => {}
            }
        }
    }

    /// Moves the traffic on and puts each driven vehicle's body where the
    /// town has it (the bodies take over once the water lifts it).
    fn drive(&mut self, dt: f64) {
        self.town.drive(dt);
        for v in &self.town.vehicles {
            if v.parked || v.adrift || v.road.is_none() {
                continue;
            }
            self.bodies.set_kinematic_pose(
                v.assembly,
                [v.pos[0] as f32, v.pos[1] as f32, v.pos[2] as f32],
                v.yaw as f32,
            );
        }
    }

    fn work(&mut self, dt: f64) {
        let mut crews = self.crews;
        let mut finished = Vec::new();
        for (k, o) in self.orders.iter_mut().enumerate() {
            if crews == 0 {
                break;
            }
            // A tile under water cannot be worked on.
            if self.shore.water.solver.depth()[o.cell] > 0.4 {
                continue;
            }
            crews -= 1;
            o.done = (o.done + dt).min(o.total);
            let f = o.done / o.total;
            match o.work {
                Work::Build => self.shore.set_built(o.cell, f),
                Work::Repair => self
                    .shore
                    .set_health(o.cell, o.from_health + (1.0 - o.from_health) * f),
            }
            if o.done >= o.total {
                finished.push(k);
            }
        }
        for k in finished.into_iter().rev() {
            self.orders.remove(k);
        }
    }

    fn track_peak(&mut self) {
        let level = self.peak_against_wall();
        let r = self.report.get_or_insert_with(Report::default);
        if r.storm != self.storm.number {
            *r = Report {
                storm: self.storm.number,
                ..Report::default()
            };
        }
        r.peak_level = r.peak_level.max(level);
    }

    /// Takes the events of a step: kept for the view, and each breach
    /// counted once in the storm's report.
    fn note(&mut self, ev: Vec<ShoreEvent>) {
        if !ev.is_empty() {
            let r = self.report.get_or_insert_with(Report::default);
            for e in &ev {
                let ShoreEvent::Breach { kind, mode, .. } = *e;
                r.breaches.push((kind, mode));
            }
            self.events.extend(ev);
        }
    }

    fn peak_against_wall(&self) -> f64 {
        let s = self.shore.water.solver.surface();
        let d = self.shore.water.solver.depth();
        let mut peak = self.shore.still_level;
        for (c, t) in self.shore.tiles.iter().enumerate() {
            if t.is_some() && d[c] >= 0.0 {
                let g = self.shore.grid();
                let (i, j) = (c % g.nx, c / g.nx);
                if j > 0 {
                    let n = g.c(i, j - 1);
                    if d[n] > 0.05 && self.shore.tiles[n].is_none() {
                        peak = peak.max(s[n]);
                    }
                }
            }
        }
        peak
    }

    fn finish_storm(&mut self) {
        let mut r = self.report.take().unwrap_or_default();
        r.storm = self.storm.number;
        let b = &self.town.buildings;
        r.flooded = b.iter().filter(|b| b.flooded() && !b.collapsed()).count() as u32;
        let collapsed_now = b.iter().filter(|b| b.collapsed()).count() as u32;
        r.collapsed = collapsed_now - self.collapsed_before.min(collapsed_now);
        r.standing = b.len() as u32 - collapsed_now;
        r.damaged = self
            .shore
            .tiles
            .iter()
            .flatten()
            .filter(|t| !t.state.breached() && t.state.health < 0.98)
            .count() as u32;
        let (total, ok) = self.town.standing_value();
        let share = if total > 0 {
            ok as f64 / total as f64
        } else {
            1.0
        };
        // The town sends what it can spare: less if it is hurt, less still
        // for every flooded home.
        let dry = 1.0 - r.flooded as f64 / b.len().max(1) as f64;
        r.income = Materials::new(320, 150, 260, 110).scaled(share * (0.5 + 0.5 * dry));
        self.report = Some(r);
        self.phase = if share < 1.0 - LOSE_SHARE {
            Phase::Lost
        } else {
            Phase::Report
        };
    }
}

impl Materials {
    /// The smaller of each.
    pub fn min_with(&self, o: &Materials) -> Materials {
        Materials::new(
            self.sand.min(o.sand),
            self.timber.min(o.timber),
            self.stone.min(o.stone),
            self.concrete.min(o.concrete),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordering_takes_materials_and_crews_build_it() {
        let mut g = Game::new(1, 5.0);
        let coast = &g.shore.coast;
        let z = coast.shoreline(0.0) + coast.beach_width;
        let a = g.cell_at(-20.0, z).unwrap();
        let b = g.cell_at(20.0, z).unwrap();
        let plan = g.plan(a, b, WallKind::Sandbags);
        assert!(!plan.cells.is_empty() && plan.affordable);
        let before = g.stock.sand;
        let n = g.order(&plan, WallKind::Sandbags);
        assert_eq!(n, plan.cells.len());
        assert_eq!(g.stock.sand, before - plan.cost.sand);
        for _ in 0..(plan.time / 0.1) as usize + 20 {
            g.update(0.1);
        }
        assert!(g.orders.is_empty());
        let c = plan.cells[0];
        assert_eq!(g.shore.tiles[c].unwrap().built, 1.0);
        assert!(g.shore.water.solver.bed()[c] > g.shore.ground[c] + 1.0);
    }

    #[test]
    fn demolishing_an_unstarted_order_refunds_it() {
        let mut g = Game::new(2, 5.0);
        g.crews = 0;
        let coast = &g.shore.coast;
        let z = coast.shoreline(0.0) + coast.beach_width;
        let a = g.cell_at(-10.0, z).unwrap();
        let b = g.cell_at(10.0, z).unwrap();
        let before = g.stock;
        let plan = g.plan(a, b, WallKind::Concrete);
        g.order(&plan, WallKind::Concrete);
        g.demolish(a, b);
        assert_eq!(g.stock, before);
        assert!(g.orders.is_empty());
    }
}
