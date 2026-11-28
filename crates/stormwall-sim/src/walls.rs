//! Wall types, what they cost, and how the sea breaks them.
//!
//! A wall is a row of tiles, one water cell each. Every tile is checked on
//! its own, per metre of wall, against the water around it
//! ([`TileLoad`], filled in by [`crate::shore`]):
//!
//! - **Gravity walls** (sandbags, concrete) hold by their weight. They fail
//!   by **sliding** when the push of the water beats base friction on the
//!   weight left after uplift, or by **overturning** about the landward toe.
//! - **The timber palisade** is a row of posts driven into the ground. It
//!   fails in **bending** at the ground line (the posts or the soil holding
//!   them), whichever is weaker.
//! - **The rock revetment** is too heavy to slide; the waves pluck its
//!   armour stones instead, faster the higher the waves at its toe are
//!   against the height the stones are sized for (Hudson's formula), and it
//!   soaks up part of the impact.
//! - **Overtopping** water running over the crest **washes out** sandbags.
//! - **Scour**: fast water at the toe digs out sand and soil (not rock),
//!   which takes away from the wall's hold.
//!
//! Pressure on a face is hydrostatic from the water level against it plus
//! the momentum flux `ρ h v²` of water running at it, raised where the wave
//! is breaking (an impact). Damage accumulates: a tile loses health while
//! it is loaded past what it can take, its capacity drops with its health,
//! and at zero it is breached and drops to rubble.

/// Density of sea water, kg/m³.
pub const RHO_SEA: f64 = 1025.0;
/// Gravity, m/s².
pub const G: f64 = 9.81;

/// Stock of building materials, in units (a unit is about a cubic metre
/// of sand or stone, a few posts of timber, a mixer load of concrete).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Materials {
    /// Sand, for bags.
    pub sand: u32,
    /// Timber, for posts and planks.
    pub timber: u32,
    /// Quarried stone.
    pub stone: u32,
    /// Concrete.
    pub concrete: u32,
}

impl Materials {
    /// `sand, timber, stone, concrete`.
    pub const fn new(sand: u32, timber: u32, stone: u32, concrete: u32) -> Self {
        Self {
            sand,
            timber,
            stone,
            concrete,
        }
    }

    /// True if this stock covers `cost`.
    pub fn covers(&self, cost: &Materials) -> bool {
        self.sand >= cost.sand
            && self.timber >= cost.timber
            && self.stone >= cost.stone
            && self.concrete >= cost.concrete
    }

    /// Takes `cost` out, or returns false and takes nothing.
    pub fn take(&mut self, cost: &Materials) -> bool {
        if !self.covers(cost) {
            return false;
        }
        self.sand -= cost.sand;
        self.timber -= cost.timber;
        self.stone -= cost.stone;
        self.concrete -= cost.concrete;
        true
    }

    /// Puts `more` in.
    pub fn add(&mut self, more: &Materials) {
        self.sand += more.sand;
        self.timber += more.timber;
        self.stone += more.stone;
        self.concrete += more.concrete;
    }

    /// This amount scaled by `f`, rounded up.
    pub fn scaled(&self, f: f64) -> Materials {
        let s = |v: u32| (v as f64 * f).ceil() as u32;
        Materials::new(
            s(self.sand),
            s(self.timber),
            s(self.stone),
            s(self.concrete),
        )
    }
}

/// The kinds of wall the player can build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallKind {
    /// A berm of sand bags: cheap and quick, low, washes out when the sea
    /// runs over it.
    Sandbags,
    /// Timber posts driven into the ground with planks across: tall and
    /// quick, light; snaps or tilts out under breaking waves.
    Palisade,
    /// A mound of quarried rock: heavy and slow, soaks up waves, loses
    /// stones only to the biggest waves.
    Rock,
    /// A concrete gravity wall: the tallest and strongest, slow and dear;
    /// can be undermined on sand.
    Concrete,
}

/// How a tile is failing (the largest share of its damage).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailureMode {
    /// Pushed along its base.
    Sliding,
    /// Tipped over its landward toe.
    Overturning,
    /// Posts snapped or pulled over at the ground.
    Bending,
    /// Washed out by water running over the crest.
    Erosion,
    /// Armour stones plucked by waves.
    Armour,
    /// Ground dug out from under the toe.
    Scour,
}

impl FailureMode {
    /// A short name for the report.
    pub fn label(self) -> &'static str {
        match self {
            FailureMode::Sliding => "slid",
            FailureMode::Overturning => "toppled",
            FailureMode::Bending => "snapped",
            FailureMode::Erosion => "washed out",
            FailureMode::Armour => "lost its stones",
            FailureMode::Scour => "undermined",
        }
    }
}

/// How a wall kind holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Holding {
    /// By its weight on the ground.
    Gravity {
        /// Base friction relative to the ground's (a shear key or the
        /// grip of bags), times [`crate::coast::Ground::friction`].
        grip: f64,
        /// Lever arm of the weight about the landward toe over the base
        /// width.
        lever: f64,
    },
    /// Posts driven `embed` metres into the ground.
    Posts {
        /// Bending capacity of the posts, N·m per metre of wall.
        moment: f64,
        /// Embedment, m.
        embed: f64,
        /// Bending capacity of the soil holding the posts at full
        /// embedment, N·m per metre (grass; sand is 30 % weaker).
        soil: f64,
    },
    /// Loose armour stone.
    Armour {
        /// Wave height at the toe the stones are sized for, m.
        design_wave: f64,
    },
}

/// Everything about one wall kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallSpec {
    /// Which kind.
    pub kind: WallKind,
    /// Name in the build menu.
    pub name: &'static str,
    /// One line on what it is good for.
    pub blurb: &'static str,
    /// Crest above the ground, m.
    pub height: f64,
    /// Width at the base, m.
    pub base: f64,
    /// Width at the crest, m.
    pub crest: f64,
    /// Bulk density, kg/m³.
    pub density: f64,
    /// Materials per tile.
    pub cost: Materials,
    /// Crew-seconds to build one tile.
    pub build_time: f64,
    /// How it holds.
    pub holding: Holding,
    /// Share of the impact of running water it takes (1 for a vertical
    /// face; less for a sloped, porous mound).
    pub impact: f64,
    /// Share of the overtopping speed above which it washes out, m/s
    /// (`f64::INFINITY` where it does not).
    pub erodes_above: f64,
    /// Height of what is left of a breached tile over its full height.
    pub rubble: f64,
}

impl WallSpec {
    /// Cross-section area, m².
    pub fn area(&self) -> f64 {
        0.5 * (self.base + self.crest) * self.height
    }

    /// Weight per metre of wall, N/m.
    pub fn weight(&self) -> f64 {
        self.density * G * self.area()
    }
}

/// The catalogue, in build-menu order.
pub const CATALOGUE: [WallSpec; 4] = [
    WallSpec {
        kind: WallKind::Sandbags,
        name: "Sandbags",
        blurb: "Cheap and quick. Low, and washes out if the sea runs over it.",
        height: 1.4,
        base: 2.6,
        crest: 0.8,
        density: 1700.0,
        cost: Materials::new(8, 0, 0, 0),
        build_time: 3.0,
        holding: Holding::Gravity {
            grip: 1.1,
            lever: 0.5,
        },
        impact: 0.9,
        erodes_above: 1.6,
        rubble: 0.35,
    },
    WallSpec {
        kind: WallKind::Palisade,
        name: "Timber palisade",
        blurb: "Tall and quick to drive. Breaking waves can snap it.",
        height: 3.2,
        base: 0.35,
        crest: 0.35,
        density: 600.0,
        cost: Materials::new(0, 6, 0, 0),
        build_time: 4.5,
        holding: Holding::Posts {
            // Two 350 mm posts per metre at 24 MPa: 2 × 24e6 × π 0.35³ / 32.
            moment: 2.0e5,
            embed: 2.5,
            soil: 1.6e5,
        },
        impact: 1.0,
        erodes_above: f64::INFINITY,
        rubble: 0.0,
    },
    WallSpec {
        kind: WallKind::Rock,
        name: "Rock revetment",
        blurb: "Heavy and slow to place. Soaks up waves; only the biggest move it.",
        height: 3.0,
        base: 8.0,
        crest: 2.5,
        density: 1650.0,
        cost: Materials::new(0, 0, 18, 0),
        build_time: 8.0,
        holding: Holding::Armour {
            // Hudson: H = Δ D (K_D cot α)^(1/3) = 1.6 × 1.2 m × (4 × 1.5)^(1/3).
            design_wave: 3.5,
        },
        impact: 0.45,
        erodes_above: f64::INFINITY,
        rubble: 0.55,
    },
    WallSpec {
        kind: WallKind::Concrete,
        name: "Concrete seawall",
        blurb: "Tallest and strongest. Slow and dear; sand can wash out under it.",
        height: 4.2,
        base: 3.6,
        crest: 1.2,
        density: 2400.0,
        cost: Materials::new(0, 0, 4, 12),
        build_time: 12.0,
        holding: Holding::Gravity {
            // A keyed footing.
            grip: 1.4,
            lever: 0.62,
        },
        impact: 1.0,
        erodes_above: f64::INFINITY,
        rubble: 0.3,
    },
];

impl WallKind {
    /// Every kind, in build-menu order.
    pub const ALL: [WallKind; 4] = [
        WallKind::Sandbags,
        WallKind::Palisade,
        WallKind::Rock,
        WallKind::Concrete,
    ];

    /// The catalogue entry.
    pub fn spec(self) -> &'static WallSpec {
        CATALOGUE
            .iter()
            .find(|s| s.kind == self)
            .expect("every kind is in the catalogue")
    }
}

/// The water acting on one tile at one instant, per metre of wall.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TileLoad {
    /// Net horizontal push of the water on the tile, N/m, as `(x, z)`.
    pub force: [f64; 2],
    /// Overturning moment of that push about the base, N·m/m.
    pub moment: f64,
    /// Uplift under the base, N/m.
    pub uplift: f64,
    /// Speed of water running over the crest, m/s (0 if none).
    pub overtopping: f64,
    /// Speed of the water at the toe, m/s: digs out sand.
    pub toe_speed: f64,
    /// Running estimate of the wave height at the toe, m.
    pub toe_wave: f64,
}

impl TileLoad {
    /// Size of the horizontal push, N/m.
    pub fn push(&self) -> f64 {
        self.force[0].hypot(self.force[1])
    }
}

/// The state of one built tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileState {
    /// 1 as built, 0 breached.
    pub health: f64,
    /// Depth dug out at the toe, m.
    pub scour: f64,
    /// Utilisation last step: load over capacity in the worst mode.
    pub utilisation: f64,
    /// Damage taken per mode over the life of the tile.
    pub damage_by: [f64; 6],
}

impl Default for TileState {
    fn default() -> Self {
        Self {
            health: 1.0,
            scour: 0.0,
            utilisation: 0.0,
            damage_by: [0.0; 6],
        }
    }
}

impl TileState {
    /// True once it is breached.
    pub fn breached(&self) -> bool {
        self.health <= 0.0
    }

    /// The mode that did most of the damage.
    pub fn worst_mode(&self) -> Option<FailureMode> {
        const MODES: [FailureMode; 6] = [
            FailureMode::Sliding,
            FailureMode::Overturning,
            FailureMode::Bending,
            FailureMode::Erosion,
            FailureMode::Armour,
            FailureMode::Scour,
        ];
        let (k, d) = self
            .damage_by
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))?;
        (*d > 0.0).then_some(MODES[k])
    }
}

/// Health lost per second per unit of utilisation over 1.
const OVERLOAD_RATE: f64 = 2.0;
/// Wear from loads between this utilisation and 1.
const WEAR_FROM: f64 = 0.65;
/// Health lost per second at utilisation 1 from wear.
const WEAR_RATE: f64 = 0.025;
/// Health lost per second of overtopping at twice the erosion speed.
const EROSION_RATE: f64 = 0.08;
/// Health lost per second with waves at the armour's design height.
const ARMOUR_RATE: f64 = 0.02;
/// Toe speed above which sand scours, m/s.
const SCOUR_SPEED: f64 = 1.5;
/// Scour rate per (m/s over the threshold)², m/s.
const SCOUR_RATE: f64 = 0.01;
/// Deepest scour hole, m.
const SCOUR_MAX: f64 = 1.5;

fn mode_index(m: FailureMode) -> usize {
    match m {
        FailureMode::Sliding => 0,
        FailureMode::Overturning => 1,
        FailureMode::Bending => 2,
        FailureMode::Erosion => 3,
        FailureMode::Armour => 4,
        FailureMode::Scour => 5,
    }
}

/// Health a tile loses per second per unit of impact utilisation over 1.
const IMPACT_RATE: f64 = 8.0;

impl WallSpec {
    /// The horizontal force a tile `length` metres long takes from a body
    /// hitting or leaning on it before it starts to give, N: the hold of
    /// its weight on the ground (gravity walls, rock) or of its posts.
    pub fn impact_capacity(&self, length: f64, friction: f64, state: &TileState) -> f64 {
        let fitness = 0.35 + 0.65 * state.health.clamp(0.0, 1.0);
        let per_metre = match self.holding {
            Holding::Gravity { grip, .. } => grip * friction * self.weight(),
            Holding::Posts { moment, soil, .. } => moment.min(soil) / (0.5 * self.height).max(0.1),
            Holding::Armour { .. } => friction * self.weight(),
        };
        per_metre * length * fitness
    }

    /// A body pushes on a tile `length` metres long with `force` (N,
    /// horizontal) for `dt` seconds: past the tile's capacity it loses
    /// health. Returns the health lost.
    pub fn hit(
        &self,
        force: f64,
        length: f64,
        friction: f64,
        state: &mut TileState,
        dt: f64,
    ) -> f64 {
        if state.breached() {
            return 0.0;
        }
        let u = force / self.impact_capacity(length, friction, state).max(1.0);
        state.utilisation = state.utilisation.max(u);
        if u <= 1.0 {
            return 0.0;
        }
        let d = (IMPACT_RATE * (u - 1.0) * dt).min(state.health);
        state.health -= d;
        let mode = match self.holding {
            Holding::Gravity { .. } => FailureMode::Sliding,
            Holding::Posts { .. } => FailureMode::Bending,
            Holding::Armour { .. } => FailureMode::Armour,
        };
        state.damage_by[mode_index(mode)] += d;
        if state.health < 1e-6 {
            state.health = 0.0;
        }
        d
    }
}

impl WallSpec {
    /// Utilisation of a tile in each mode that applies, for a load, on
    /// ground with friction `friction` (that scours if `scours`), at the
    /// tile's `state`. Capacity falls with health and scour.
    pub fn utilisation(
        &self,
        load: &TileLoad,
        friction: f64,
        scours: bool,
        state: &TileState,
    ) -> Vec<(FailureMode, f64)> {
        let fitness = 0.35 + 0.65 * state.health.clamp(0.0, 1.0);
        let undermined = if scours {
            1.0 - 0.45 * (state.scour / SCOUR_MAX).min(1.0)
        } else {
            1.0
        };
        let push = load.push() * self.impact_scale();
        let moment = load.moment * self.impact_scale();
        let mut out = Vec::with_capacity(2);
        match self.holding {
            Holding::Gravity { grip, lever } => {
                let weight = (self.weight() - load.uplift).max(0.05 * self.weight());
                let slide = grip * friction * weight * fitness * undermined;
                let stand = weight * lever * self.base * fitness * undermined;
                out.push((FailureMode::Sliding, push / slide));
                out.push((FailureMode::Overturning, moment / stand));
            }
            Holding::Posts {
                moment: posts,
                embed,
                soil,
            } => {
                let held = embed - if scours { state.scour } else { 0.0 };
                let soil = soil * (held / embed).max(0.1).powi(2) * if scours { 0.7 } else { 1.0 };
                let cap = posts.min(soil) * fitness;
                out.push((FailureMode::Bending, moment / cap));
            }
            Holding::Armour { .. } => {}
        }
        out
    }

    fn impact_scale(&self) -> f64 {
        // `impact` is applied to the momentum part in `shore`; nothing
        // more here.
        1.0
    }

    /// Advances a tile's damage by `dt` seconds under `load`.
    pub fn wear(
        &self,
        load: &TileLoad,
        friction: f64,
        scours: bool,
        state: &mut TileState,
        dt: f64,
    ) {
        if state.breached() {
            return;
        }
        let mut hits: [(FailureMode, f64); 4] = [(FailureMode::Sliding, 0.0); 4];
        let mut n = 0;
        let mut worst: f64 = 0.0;
        for (mode, u) in self.utilisation(load, friction, scours, state) {
            worst = worst.max(u);
            let rate = if u > 1.0 {
                OVERLOAD_RATE * (u - 1.0) + WEAR_RATE
            } else if u > WEAR_FROM {
                WEAR_RATE * (u - WEAR_FROM) / (1.0 - WEAR_FROM)
            } else {
                0.0
            };
            hits[n] = (mode, rate);
            n += 1;
        }
        if load.overtopping > 0.0 && self.erodes_above.is_finite() {
            let r = load.overtopping / self.erodes_above;
            worst = worst.max(r);
            if r > 1.0 {
                hits[n] = (FailureMode::Erosion, EROSION_RATE * (r - 1.0).powi(2));
                n += 1;
            }
        }
        if let Holding::Armour { design_wave } = self.holding {
            let r = load.toe_wave / design_wave;
            worst = worst.max(r);
            hits[n] = (FailureMode::Armour, ARMOUR_RATE * r.powi(5));
            n += 1;
        }
        if scours && load.toe_speed > SCOUR_SPEED {
            let over = load.toe_speed - SCOUR_SPEED;
            state.scour = (state.scour + SCOUR_RATE * over * over * dt).min(SCOUR_MAX);
        }
        state.utilisation = worst;
        for &(mode, rate) in &hits[..n] {
            let d = (rate * dt).min(state.health.max(0.0));
            state.health -= d;
            // Scour shows up as the damage it lets the water do.
            let blame = if scours && state.scour > 0.5 * SCOUR_MAX && mode != FailureMode::Erosion {
                FailureMode::Scour
            } else {
                mode
            };
            state.damage_by[mode_index(blame)] += d;
        }
        if state.health < 1e-6 {
            state.health = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Still water of depth `h` against a vertical face, per metre.
    fn still(h: f64) -> TileLoad {
        let f = 0.5 * RHO_SEA * G * h * h;
        TileLoad {
            force: [0.0, f],
            moment: f * h / 3.0,
            uplift: 0.5 * RHO_SEA * G * h * 0.0,
            ..TileLoad::default()
        }
    }

    #[test]
    fn walls_hold_still_water_to_their_crest() {
        for kind in [WallKind::Sandbags, WallKind::Palisade, WallKind::Concrete] {
            let s = kind.spec();
            let st = TileState::default();
            for (mode, u) in s.utilisation(&still(s.height), 0.55, false, &st) {
                assert!(u < 1.0, "{} {mode:?} at {u}", s.name);
            }
        }
    }

    #[test]
    fn a_big_bore_breaks_sandbags_but_not_concrete() {
        // A 2 m bore at 5 m/s: momentum flux on top of the hydrostatic push.
        let h = 2.0;
        let f = 0.5 * RHO_SEA * G * h * h + RHO_SEA * h * 25.0;
        let load = TileLoad {
            force: [0.0, f],
            moment: 0.5 * RHO_SEA * G * h * h * h / 3.0 + RHO_SEA * h * 25.0 * h / 2.0,
            ..TileLoad::default()
        };
        let worst = |k: WallKind| {
            k.spec()
                .utilisation(&load, 0.5, false, &TileState::default())
                .iter()
                .map(|m| m.1)
                .fold(0.0, f64::max)
        };
        assert!(worst(WallKind::Sandbags) > 1.0);
        assert!(worst(WallKind::Concrete) < 1.0);
    }

    #[test]
    fn overload_breaches_in_seconds_and_names_the_mode() {
        let s = WallKind::Sandbags.spec();
        let mut st = TileState::default();
        let load = TileLoad {
            overtopping: 4.0,
            ..still(1.0)
        };
        let mut t = 0.0;
        while !st.breached() && t < 120.0 {
            s.wear(&load, 0.5, false, &mut st, 0.1);
            t += 0.1;
        }
        assert!(st.breached() && t > 2.0 && t < 60.0, "breached after {t} s");
        assert_eq!(st.worst_mode(), Some(FailureMode::Erosion));
    }

    #[test]
    fn rock_shrugs_off_small_waves() {
        let s = WallKind::Rock.spec();
        let mut st = TileState::default();
        let load = TileLoad {
            toe_wave: 1.5,
            ..still(2.0)
        };
        for _ in 0..600 {
            s.wear(&load, 0.5, false, &mut st, 0.1);
        }
        assert!(st.health > 0.95, "health {}", st.health);
    }

    #[test]
    fn a_heavy_blow_breaks_sandbags_but_not_concrete() {
        // A 3 t car at 3 m/s stopped in a step: about 270 kN.
        let f = 3000.0 * 3.0 * 30.0;
        let mut bags = TileState::default();
        let mut wall = TileState::default();
        for _ in 0..3 {
            WallKind::Sandbags
                .spec()
                .hit(f, 2.5, 0.5, &mut bags, 1.0 / 30.0);
            WallKind::Concrete
                .spec()
                .hit(f, 2.5, 0.5, &mut wall, 1.0 / 30.0);
        }
        assert!(bags.health < 0.5, "sandbags {}", bags.health);
        assert_eq!(wall.health, 1.0);
    }

    #[test]
    fn materials_are_taken_only_when_covered() {
        let mut m = Materials::new(10, 0, 0, 0);
        assert!(!m.take(&Materials::new(11, 0, 0, 0)));
        assert!(m.take(&Materials::new(8, 0, 0, 0)));
        assert_eq!(m.sand, 2);
    }
}
