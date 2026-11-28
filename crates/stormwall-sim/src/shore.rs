//! The sea against the shore: the water solver over the coast, the walls in
//! it as raised ground, and the loads the water puts on every wall tile.
//!
//! A wall tile is one water cell whose bed is lifted to the wall's crest
//! (times how far it is built). The solver treats the step as a vertical
//! face: waves reflect from it, pile up against it and run over it once
//! the water is higher than the crest. When a tile is breached its cell
//! drops to the height of its rubble and the water goes through.

use breakit_water::{Config, Field, Grid, Side, Solver, WaterSim};

use crate::coast::{Coast, Ground};
use crate::storm::Storm;
use crate::walls::{FailureMode, TileLoad, TileState, WallKind, G, RHO_SEA};

/// Bed level below which a cell counts as open sea (the surge is fed in
/// there), m.
const SEA_BED: f64 = -5.0;
/// Fastest flow that loads a wall, as a Froude number of the water at it.
const MAX_FROUDE: f64 = 1.6;
/// Deepest water a wall may be built in, m below mean sea level.
pub const MAX_BUILD_DEPTH: f64 = 1.0;
/// Time constant of the running wave-height estimate at a tile's toe, s.
const WAVE_MEMORY: f64 = 10.0;

/// A wall tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    /// What it is.
    pub kind: WallKind,
    /// How far it is built, 0 to 1.
    pub built: f64,
    /// Its damage.
    pub state: TileState,
    /// The water on it last step.
    pub load: TileLoad,
    /// The line it was drawn along, if any: the point on that line
    /// nearest the cell centre and the line's direction (unit, x and z).
    /// The renderer lays the wall along it, so a slanted or curved wall
    /// looks smooth although the water sees cells.
    pub guide: Option<([f64; 2], [f64; 2])>,
    /// Running mean and mean square of the level at its toe.
    toe_stats: (f64, f64),
}

impl Tile {
    /// A tile not yet started.
    pub fn new(kind: WallKind) -> Self {
        Self {
            kind,
            built: 0.0,
            state: TileState::default(),
            load: TileLoad::default(),
            guide: None,
            toe_stats: (0.0, 0.0),
        }
    }

    /// Height of the tile above the ground now, m.
    pub fn height(&self) -> f64 {
        let spec = self.kind.spec();
        if self.state.breached() {
            spec.height * spec.rubble
        } else {
            spec.height * self.built
        }
    }
}

/// Something that happened at the shore in a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShoreEvent {
    /// A tile gave way.
    Breach {
        /// Its cell.
        cell: usize,
        /// What it was.
        kind: WallKind,
        /// How it failed.
        mode: FailureMode,
    },
}

/// The water, the ground and the walls.
pub struct Shore {
    /// The coast it was made from.
    pub coast: Coast,
    /// The water.
    pub water: WaterSim,
    /// Ground level per cell, without walls.
    pub ground: Vec<f64>,
    /// Ground kind per cell.
    pub ground_kind: Vec<Ground>,
    /// Wall tile per cell.
    pub tiles: Vec<Option<Tile>>,
    /// Extra drag per cell from things standing in the water (houses),
    /// `½ C_d A`, m², set by the game each step.
    pub obstacles: Vec<f64>,
    /// Drag from things drifting in the water, as `(x, z, ½ C_d A, vx,
    /// vz)`, set by the game each step.
    pub drifting: Vec<(f64, f64, f64, f64, f64)>,
    /// Cells whose bed is out of date with their tile.
    dirty: bool,
    /// Time since the bed was last brought up to date, s.
    since_refresh: f64,
    /// Mean sea level the surge is measured from: still level now, m.
    pub still_level: f64,
    /// The swell that runs between and under the storms.
    pub calm: Storm,
    /// Still depth at the wavemaker, m (for the open sea beyond).
    pub paddle_depth: f64,
}

impl Shore {
    /// The shore of `coast` with water cells of `dx` metres, sea at mean
    /// level and still.
    pub fn new(coast: Coast, dx: f64) -> Self {
        let grid = coast.grid(dx);
        let config = Config {
            manning: 0.025,
            max_substeps: 8,
            // Nothing on this coast runs faster (a bore in 6 m of water
            // does 7.7 m/s); it keeps the jets the solver makes at a step
            // in a tall wall from growing.
            max_speed: 8.0,
            ..Config::default()
        };
        let mut solver = Solver::new(grid, config);
        let n = grid.cells();
        let mut ground = vec![0.0; n];
        let mut kinds = vec![Ground::Sand; n];
        for j in 0..grid.nz {
            for i in 0..grid.nx {
                let (x, z) = grid.centre(i, j);
                let c = grid.c(i, j);
                ground[c] = coast.bed(x, z);
                kinds[c] = coast.ground(x, z);
            }
        }
        let g2 = ground.clone();
        solver.set_bed(|x, z| {
            let (i, j) = grid.cell_at(x, z).expect("centre is on the grid");
            g2[grid.c(i, j)]
        });
        // Fill the sea only: what is connected to the offshore edge below
        // mean level (a closed hollow inland stays dry).
        solver.fill_to(0.0, |_, _| true);
        let wet = connected_sea(&grid, &ground, 0.0);
        let g3 = ground.clone();
        solver.set_surface(|x, z| {
            let (i, j) = grid.cell_at(x, z).expect("centre is on the grid");
            let c = grid.c(i, j);
            if wet[c] {
                0.0
            } else {
                g3[c]
            }
        });
        solver.set_boundary(Side::ZMin, breakit_water::Boundary::Piston);
        let coast_seed = coast.seed;
        let mut water = WaterSim::new(solver, false);
        water.whitewater.max_droplets = 4000;
        Self {
            coast,
            water,
            ground,
            ground_kind: kinds,
            tiles: vec![None; n],
            obstacles: vec![0.0; n],
            drifting: Vec::new(),
            dirty: false,
            since_refresh: 0.0,
            still_level: 0.0,
            calm: Storm::calm(coast_seed),
            paddle_depth: 12.0,
        }
    }

    /// The grid.
    pub fn grid(&self) -> Grid {
        self.water.solver.grid
    }

    /// Why a tile of `kind` cannot go in `cell`, or `None` if it can.
    pub fn cannot_build(&self, cell: usize, kind: WallKind) -> Option<&'static str> {
        if cell >= self.ground.len() {
            return Some("off the map");
        }
        if self.ground[cell] < -MAX_BUILD_DEPTH {
            return Some("too deep to build");
        }
        let depth = self.water.solver.depth()[cell];
        if depth > 0.3 {
            return Some("under water");
        }
        match self.tiles[cell] {
            Some(t) if t.kind == kind && !t.state.breached() => Some("already built"),
            Some(t) if !t.state.breached() => Some("another wall is here"),
            _ => None,
        }
    }

    /// Starts a tile of `kind` in `cell` (not yet built; nothing changes in
    /// the water until it is).
    pub fn place(&mut self, cell: usize, kind: WallKind) {
        self.tiles[cell] = Some(Tile::new(kind));
        self.dirty = true;
    }

    /// Removes the tile in `cell`.
    pub fn remove(&mut self, cell: usize) {
        if self.tiles[cell].take().is_some() {
            self.dirty = true;
        }
    }

    /// Sets how far the tile in `cell` is built.
    pub fn set_built(&mut self, cell: usize, built: f64) {
        if let Some(t) = &mut self.tiles[cell] {
            t.built = built.clamp(0.0, 1.0);
            self.dirty = true;
        }
    }

    /// Repairs the tile in `cell` to `health`.
    pub fn set_health(&mut self, cell: usize, health: f64) {
        if let Some(t) = &mut self.tiles[cell] {
            let was = t.state.breached();
            t.state.health = health.clamp(0.0, 1.0);
            if t.state.health > 0.0 {
                t.state.scour *= 0.3;
            }
            if was != t.state.breached() {
                self.dirty = true;
            }
        }
    }

    /// Bed level of `cell` with its tile, m.
    pub fn bed_with_walls(&self, cell: usize) -> f64 {
        self.ground[cell] + self.tiles[cell].map_or(0.0, |t| t.height())
    }

    /// Brings the water's bed up to date with the tiles. Water standing on
    /// a cell that drops keeps its depth (it does not appear from nowhere).
    pub fn refresh_bed(&mut self) {
        let g = self.grid();
        let old_bed = self.water.solver.bed().to_vec();
        let old_surface = self.water.solver.surface().to_vec();
        let new_bed: Vec<f64> = (0..g.cells()).map(|c| self.bed_with_walls(c)).collect();
        if new_bed == old_bed {
            self.dirty = false;
            return;
        }
        let nb = new_bed.clone();
        self.water.solver.set_bed(|x, z| {
            let (i, j) = g.cell_at(x, z).expect("centre is on the grid");
            nb[g.c(i, j)]
        });
        let lowered: Vec<f64> = (0..g.cells())
            .map(|c| {
                if new_bed[c] < old_bed[c] {
                    let depth = (old_surface[c] - old_bed[c]).max(0.0);
                    new_bed[c] + depth
                } else {
                    old_surface[c].max(new_bed[c])
                }
            })
            .collect();
        self.water.solver.set_surface(|x, z| {
            let (i, j) = g.cell_at(x, z).expect("centre is on the grid");
            lowered[g.c(i, j)]
        });
        self.dirty = false;
        self.since_refresh = 0.0;
    }

    /// Advances the water by `dt` (s) with the storm (if any) at time `t`
    /// since it began, then loads and wears every wall tile. Returns what
    /// broke.
    pub fn step(&mut self, dt: f64, storm: Option<(&Storm, f64)>) -> Vec<ShoreEvent> {
        self.since_refresh += dt;
        if self.dirty && self.since_refresh > 0.2 {
            self.refresh_bed();
        }
        let g = self.grid();
        let surge = storm.map_or(0.0, |(s, t)| s.surge_at(t));
        self.still_level = surge;

        // The surge: water fed in or out through the open-sea bed until
        // its mean level follows the storm's.
        let (mut sum, mut count) = (0.0, 0usize);
        for (b, z) in self.ground.iter().zip(self.water.solver.surface()) {
            if *b < SEA_BED {
                sum += z;
                count += 1;
            }
        }
        let mean = if count > 0 { sum / count as f64 } else { 0.0 };
        let rate = ((surge - mean) / 4.0).clamp(-0.5, 0.5);
        let ground = &self.ground;
        self.water.solver.set_source(|x, z| {
            let (i, j) = g.cell_at(x, z).expect("centre is on the grid");
            if ground[g.c(i, j)] < SEA_BED {
                rate
            } else {
                0.0
            }
        });

        // The wavemaker along the offshore edge, absorbing what comes back.
        let row: Vec<usize> = (0..g.nx).map(|i| g.c(i, 0)).collect();
        let s = self.water.solver.surface();
        let b = self.water.solver.bed();
        let level = row.iter().map(|&c| s[c]).sum::<f64>() / g.nx as f64;
        let depth = row
            .iter()
            .map(|&c| mean.max(0.0) - b[c] + surge.min(0.0))
            .sum::<f64>()
            / g.nx as f64;
        let depth = depth.max(1.0);
        self.paddle_depth = depth;
        let now = self.water.solver.time();
        let (mut eta, mut u) = self.calm.target(now, depth);
        if let Some((st, t)) = storm {
            let (e, v) = st.target(t, depth);
            eta += e;
            u += v;
        }
        let paddle = u - (G / depth).sqrt() * (level - mean - eta);
        let drive = breakit_water::Drive {
            paddle_velocity: paddle,
            paddle_position: 0.0,
            current: 0.0,
            still_level: surge,
        };

        // Houses and the porous mounds slow the water.
        self.water.solver.clear_blockage();
        for c in 0..g.cells() {
            let mut k = self.obstacles[c];
            if let Some(t) = self.tiles[c] {
                if t.kind == WallKind::Rock && t.built > 0.0 {
                    k += 4.0 * t.height() * g.dx;
                }
            }
            if k > 0.0 {
                let (x, z) = g.centre(c % g.nx, c / g.nx);
                self.water.solver.add_blockage(x, z, k, 0.0, 0.0);
            }
        }
        for &(x, z, k, vx, vz) in &self.drifting {
            self.water.solver.add_blockage(x, z, k, vx, vz);
        }
        self.water.advance(dt, drive);
        self.load_walls(dt)
    }

    fn load_walls(&mut self, dt: f64) -> Vec<ShoreEvent> {
        let field = self.water.field();
        let g = self.grid();
        let mut events = Vec::new();
        let mut breached_any = false;
        let fade = (dt / WAVE_MEMORY).min(1.0);
        for c in 0..g.cells() {
            let Some(mut tile) = self.tiles[c] else {
                continue;
            };
            if tile.built <= 0.0 || tile.state.breached() {
                continue;
            }
            let (i, j) = (c % g.nx, c / g.nx);
            let base = self.ground[c];
            let wall = tile.height();
            let spec = tile.kind.spec();
            let mut load = TileLoad::default();
            let mut moments = [0.0f64; 4];
            let mut pushes = [[0.0f64; 2]; 4];
            let (mut h_max, mut h_min) = (0.0f64, f64::INFINITY);
            let mut toe_level = None::<(f64, f64)>;
            for (k, (di, dj)) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                .into_iter()
                .enumerate()
            {
                let (a, b) = (i as i32 + di, j as i32 + dj);
                if a < 0 || b < 0 || a >= g.nx as i32 || b >= g.nz as i32 {
                    continue;
                }
                let n = g.c(a as usize, b as usize);
                if self.tiles[n].is_some_and(|t| t.built > 0.0 && !t.state.breached()) {
                    continue;
                }
                let h = (field.surface[n] - base).max(0.0);
                let wet = field.depth(n) > 0.01;
                h_max = h_max.max(if wet { h } else { 0.0 });
                h_min = h_min.min(if wet { h } else { 0.0 });
                if !wet || h <= 0.0 {
                    continue;
                }
                // Push points from the neighbour into the tile.
                let dir = [-(di as f64), -(dj as f64)];
                // No faster than a bore in this depth runs: the thin jets
                // the solver makes along a wall into a step in it are not
                // loads a real wall would see.
                let fastest = MAX_FROUDE * (G * field.depth(n).max(0.0)).sqrt();
                let toward = (field.u[n] * dir[0] + field.v[n] * dir[1]).min(fastest);
                let (f_h, arm_h) = if h <= wall {
                    (0.5 * RHO_SEA * G * h * h, h / 3.0)
                } else {
                    let (p1, p2) = (RHO_SEA * G * (h - wall), RHO_SEA * G * h);
                    (
                        0.5 * (p1 + p2) * wall,
                        wall * (2.0 * p1 + p2) / (3.0 * (p1 + p2)),
                    )
                };
                let (mut f_m, mut arm_m) = (0.0, 0.0);
                if toward > 0.0 {
                    let hm = h.min(wall);
                    let breaking = self.water.solver.break_strength()[n].min(1.0);
                    f_m = spec.impact * RHO_SEA * hm * toward * toward * (1.0 + 1.5 * breaking);
                    arm_m = 0.5 * hm;
                }
                pushes[k] = [(f_h + f_m) * dir[0], (f_h + f_m) * dir[1]];
                moments[k] = f_h * arm_h + f_m * arm_m;
                let speed = field.u[n].hypot(field.v[n]).min(fastest);
                load.toe_speed = load.toe_speed.max(speed);
                if toe_level.is_none_or(|(hh, _)| h > hh) {
                    toe_level = Some((h, field.surface[n]));
                }
            }
            for p in pushes {
                load.force[0] += p[0];
                load.force[1] += p[1];
            }
            let push = load.push();
            if push > 1e-6 {
                let d = [load.force[0] / push, load.force[1] / push];
                for k in 0..4 {
                    let f = pushes[k][0].hypot(pushes[k][1]);
                    if f > 0.0 {
                        let along = (pushes[k][0] * d[0] + pushes[k][1] * d[1]) / f;
                        load.moment += moments[k] * along;
                    }
                }
                load.moment = load.moment.max(0.0);
            }
            if h_min.is_finite() {
                load.uplift = 0.5 * RHO_SEA * G * (h_max + h_min) * spec.base;
            }
            if field.depth(c) > 0.02 {
                load.overtopping = field.u[c].hypot(field.v[c]);
            }
            // Running wave height at the toe: 4 standard deviations of
            // the level there.
            if let Some((_, level)) = toe_level {
                let (m, sq) = &mut tile.toe_stats;
                *m += fade * (level - *m);
                *sq += fade * (level * level - *sq);
                // Waves at the toe can be no higher than the depth lets
                // them before they break (H ≈ 0.78 h).
                let depth = (*m - base).max(0.0);
                load.toe_wave = (4.0 * (*sq - *m * *m).max(0.0).sqrt()).min(0.78 * depth);
            }
            tile.load = load;
            let kind = self.ground_kind[c];
            // A half-built tile holds what its built part can.
            let mut part = *spec;
            part.height *= tile.built;
            part.crest = part.crest.min(part.base);
            part.wear(&load, kind.friction(), kind.scours(), &mut tile.state, dt);
            if tile.state.breached() {
                breached_any = true;
                events.push(ShoreEvent::Breach {
                    cell: c,
                    kind: tile.kind,
                    mode: tile.state.worst_mode().unwrap_or(FailureMode::Sliding),
                });
            }
            self.tiles[c] = Some(tile);
        }
        if breached_any {
            self.dirty = true;
            self.since_refresh = 1.0;
        }
        events
    }

    /// Something pushes on the tile in `cell` with `force` (N, horizontal)
    /// for `dt` seconds: debris, a boat, a car. Returns the breach if it
    /// gave way.
    pub fn hit(&mut self, cell: usize, force: f64, dt: f64) -> Option<ShoreEvent> {
        let mut tile = self.tiles.get(cell).copied().flatten()?;
        if tile.built <= 0.0 || tile.state.breached() {
            return None;
        }
        let friction = self.ground_kind[cell].friction();
        let mut spec = *tile.kind.spec();
        spec.height *= tile.built;
        let dx = self.grid().dx;
        spec.hit(force, dx, friction, &mut tile.state, dt);
        self.tiles[cell] = Some(tile);
        if tile.state.breached() {
            self.dirty = true;
            self.since_refresh = 1.0;
            return Some(ShoreEvent::Breach {
                cell,
                kind: tile.kind,
                mode: tile.state.worst_mode().unwrap_or(FailureMode::Sliding),
            });
        }
        None
    }

    /// Level of the open sea beyond the simulated water (absolute y, m) at
    /// `ahead` metres seaward of its offshore edge.
    pub fn ocean_level(&self, ahead: f64, storm: Option<(&Storm, f64)>) -> f64 {
        let d = self.paddle_depth + 0.0005 * ahead.max(0.0);
        let mut y = self.still_level + self.calm.level_ahead(self.water.solver.time(), d, ahead);
        if let Some((s, t)) = storm {
            y += s.level_ahead(t, d, ahead);
        }
        y
    }

    /// The water now.
    pub fn field(&self) -> std::sync::Arc<Field> {
        self.water.field()
    }

    /// Water depth over the ground at `(x, z)`, m (0 where dry or off the
    /// map).
    pub fn depth_at(&self, x: f64, z: f64) -> f64 {
        let g = self.grid();
        match g.cell_at(x, z) {
            Some((i, j)) => self.water.solver.depth()[g.c(i, j)],
            None => 0.0,
        }
    }

    /// Ground level (with walls) at `(x, z)`, m.
    pub fn ground_at(&self, x: f64, z: f64) -> f64 {
        let g = self.grid();
        match g.cell_at(x, z) {
            Some((i, j)) => self.water.solver.bed()[g.c(i, j)],
            None => self.coast.bed(x, z),
        }
    }

    /// Water surface at `(x, z)`, absolute y, m (the ground where dry).
    pub fn surface_at(&self, x: f64, z: f64) -> f64 {
        let g = self.grid();
        match g.cell_at(x, z) {
            Some((i, j)) => self.water.solver.surface()[g.c(i, j)],
            None => self.coast.bed(x, z).max(self.still_level),
        }
    }

    /// Water velocity at `(x, z)`, m/s.
    pub fn velocity_at(&self, x: f64, z: f64) -> (f64, f64) {
        let g = self.grid();
        match g.cell_at(x, z) {
            Some((i, j)) => self.water.solver.cell_velocity(i, j),
            None => (0.0, 0.0),
        }
    }
}

/// Cells below `level` connected to the offshore row through cells below
/// `level`.
fn connected_sea(g: &Grid, bed: &[f64], level: f64) -> Vec<bool> {
    let mut wet = vec![false; g.cells()];
    let mut stack: Vec<(usize, usize)> = (0..g.nx).map(|i| (i, 0)).collect();
    while let Some((i, j)) = stack.pop() {
        let c = g.c(i, j);
        if wet[c] || bed[c] >= level {
            continue;
        }
        wet[c] = true;
        if i > 0 {
            stack.push((i - 1, j));
        }
        if i + 1 < g.nx {
            stack.push((i + 1, j));
        }
        if j > 0 {
            stack.push((i, j - 1));
        }
        if j + 1 < g.nz {
            stack.push((i, j + 1));
        }
    }
    wet
}

/// The cells on a 4-connected line from `a` to `b` (cell coordinates):
/// every step moves along one axis, so a wall drawn along it has no
/// diagonal gaps for the water.
pub fn line_cells(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
    let (mut x, mut y) = a;
    let (dx, dy) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
    let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let mut out = vec![(x, y)];
    let (mut ix, mut iy) = (0, 0);
    while ix < dx || iy < dy {
        // Step along whichever axis keeps closer to the true line.
        if (1 + 2 * ix) * dy < (1 + 2 * iy) * dx {
            x += sx;
            ix += 1;
        } else {
            y += sy;
            iy += 1;
        }
        out.push((x, y));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_four_connected() {
        let cells = line_cells((0, 0), (7, 3));
        assert_eq!(cells.first(), Some(&(0, 0)));
        assert_eq!(cells.last(), Some(&(7, 3)));
        for w in cells.windows(2) {
            let d = (w[1].0 - w[0].0).abs() + (w[1].1 - w[0].1).abs();
            assert_eq!(d, 1);
        }
    }

    #[test]
    fn the_sea_starts_still_at_mean_level() {
        let shore = Shore::new(Coast::new(1), 4.0);
        let g = shore.grid();
        let s = shore.water.solver.surface();
        assert!((s[g.c(g.nx / 2, 0)]).abs() < 1e-9);
        // Inland stays dry.
        let c = g.c(g.nx / 2, g.nz - 2);
        assert!(shore.water.solver.depth()[c] < 1e-9);
    }
}
