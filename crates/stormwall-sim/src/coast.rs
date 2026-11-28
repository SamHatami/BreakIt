//! The coast: a procedural stretch of shore with the open sea to the south
//! (low z) and the town's land to the north (high z). World units are
//! metres, y is up and `y = 0` is mean sea level.
//!
//! Across the shore the bed follows a concave profile from the deep water
//! at the offshore edge up to the shoreline, with a sand bar where storm
//! waves start to break, then a sand beach, a low dune line and the land the
//! town stands on. Rocky headlands close the bay at both ends, and one low
//! spot (an old stream mouth) behind the beach is where the sea gets in
//! first. On the side of the bay away from the low spot lies a small
//! harbour: a quay built out over the beach, a dredged basin in front of it
//! and a rock mole that shelters it ([`Harbour`]). Behind the first streets
//! the land climbs, so the back of the town is safe.

use crate::noise;

/// What the ground at a point is made of. It decides what a wall standing
/// on it can do: sand scours under a wall's toe, rock does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ground {
    /// Sea bed or beach sand.
    Sand,
    /// Grass over sandy soil: the land behind the beach.
    Grass,
    /// Bare rock of the headlands.
    Rock,
}

impl Ground {
    /// Friction coefficient of a wall base on this ground (concrete or
    /// stone on it), for sliding.
    pub fn friction(self) -> f64 {
        match self {
            Ground::Sand => 0.5,
            Ground::Grass => 0.55,
            Ground::Rock => 0.7,
        }
    }

    /// True where waves dig out the ground at a wall's toe.
    pub fn scours(self) -> bool {
        !matches!(self, Ground::Rock)
    }
}

/// A coast, generated from a seed.
#[derive(Clone, Debug)]
pub struct Coast {
    /// The seed everything procedural on this coast comes from.
    pub seed: u32,
    /// Alongshore extent of the play area (and the water), m.
    pub x: (f64, f64),
    /// Cross-shore extent of the play area (and the water), m: the open
    /// sea starts at `z.0`, the town's land ends at `z.1`.
    pub z: (f64, f64),
    /// Bed level at the offshore edge, m (negative: below sea level).
    pub offshore_bed: f64,
    /// Width of the dry beach from the shoreline to the dune foot, m.
    pub beach_width: f64,
    /// Beach slope, rise over run.
    pub beach_slope: f64,
    /// Height of the land behind the beach above mean sea level, m.
    pub land_height: f64,
    /// Alongshore position of the low spot, m.
    pub low_spot_x: f64,
    /// How far the low spot dips below the rest of the land, m.
    pub low_spot_depth: f64,
    /// Alongshore position of the middle of the harbour quay, m.
    pub harbour_x: f64,
}

/// The harbour: a quay with a vertical face, a dredged basin in front of
/// it and an L-shaped rock mole around the basin, open towards the nearer
/// headland. All in absolute coordinates, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Harbour {
    /// Alongshore middle of the quay.
    pub x: f64,
    /// Half the quay's length alongshore.
    pub half: f64,
    /// z of the quay face (the basin lies at lower z).
    pub face: f64,
    /// z of the back of the quay, where it meets the land.
    pub back: f64,
    /// Level of the quay top.
    pub top: f64,
    /// Bed level of the basin.
    pub basin_bed: f64,
    /// How far the basin reaches out from the face.
    pub basin_reach: f64,
    /// Which way along x the middle of the bay lies from the harbour, +1
    /// or -1: the mole stands on that side.
    pub bay: f64,
    /// Crest level of the mole.
    pub mole_top: f64,
}

impl Harbour {
    /// Corners of the mole's centre line, `(x, z)`: from the quay out to
    /// sea, then along the shore towards the headland.
    pub fn mole(&self) -> [(f64, f64); 3] {
        let x = self.x + self.bay * (self.half + 8.0);
        let z = self.face - self.basin_reach;
        [
            (x, self.face + 6.0),
            (x, z),
            (self.x - self.bay * (self.half - 22.0), z),
        ]
    }

    /// Distance from `(x, z)` to the mole's centre line, m.
    pub fn mole_distance(&self, x: f64, z: f64) -> f64 {
        let m = self.mole();
        segment_distance((x, z), m[0], m[1]).min(segment_distance((x, z), m[1], m[2]))
    }

    /// True on the flat top of the quay.
    pub fn on_quay(&self, x: f64, z: f64) -> bool {
        (x - self.x).abs() <= self.half && z >= self.face && z <= self.back
    }

    /// The harbour's shape worked into natural ground at level `y`.
    fn shape(&self, x: f64, z: f64, y: f64) -> f64 {
        let smooth = |t: f64| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let ax = (x - self.x).abs();
        let mut y = y;
        if z >= self.face {
            // The quay: flat, a short bank at its sides, a ramp up to the
            // land at its back.
            let wx = 1.0 - smooth((ax - self.half) / 3.0);
            let wz = 1.0 - smooth((z - self.back) / 10.0);
            y += (self.top - y) * wx * wz;
        } else {
            // The basin: dredged, with banks to the sides and out to sea.
            let wx = 1.0 - smooth((ax - (self.half - 2.0)) / 9.0);
            let wz = 1.0 - smooth((self.face - self.basin_reach - z) / 8.0);
            y += (y.min(self.basin_bed) - y) * wx * wz;
        }
        // The mole: a rock bank with 1:1 sides.
        let d = self.mole_distance(x, z);
        y.max(self.mole_top - (d - 2.2).max(0.0))
    }
}

fn segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (vx, vz) = (b.0 - a.0, b.1 - a.1);
    let (wx, wz) = (p.0 - a.0, p.1 - a.1);
    let t = ((wx * vx + wz * vz) / (vx * vx + vz * vz).max(1e-9)).clamp(0.0, 1.0);
    (wx - t * vx).hypot(wz - t * vz)
}

impl Coast {
    /// The default coast for `seed`: 400 m of shore, 330 m from the open
    /// sea to the back of the town.
    pub fn new(seed: u32) -> Self {
        let mut r = noise::Rng::new(seed as u64);
        let low_spot_x = r.range(-70.0, 70.0);
        Self {
            seed,
            x: (-200.0, 200.0),
            z: (-190.0, 140.0),
            offshore_bed: -12.0,
            beach_width: 32.0,
            beach_slope: 0.055,
            land_height: 2.9,
            low_spot_x,
            low_spot_depth: 1.3,
            // The harbour takes the other half of the bay.
            harbour_x: if low_spot_x > 0.0 { -104.0 } else { 104.0 },
        }
    }

    /// Distance of the shoreline (where the bed crosses mean sea level)
    /// from `z = 0` at alongshore position `x`, m: positive bends inland.
    pub fn shoreline(&self, x: f64) -> f64 {
        let s = self.seed;
        let span = self.x.1 - self.x.0;
        // A gentle bay between the headlands...
        let u = (x - 0.5 * (self.x.0 + self.x.1)) / (0.5 * span);
        let bay = 14.0 * (1.0 - u * u);
        // ...with a wobble.
        bay + 7.0 * noise::fbm(x / 90.0, 0.5, 3, s)
    }

    /// The harbour.
    pub fn harbour(&self) -> Harbour {
        let s = self.shoreline(self.harbour_x);
        Harbour {
            x: self.harbour_x,
            half: 30.0,
            face: s - 6.0,
            back: s + self.beach_width + 6.0,
            top: 2.0,
            basin_bed: -2.6,
            basin_reach: 40.0,
            bay: -self.harbour_x.signum(),
            mole_top: 1.9,
        }
    }

    /// How much of a headland stands at `(x, z)`: 0 in the bay, 1 on the
    /// rock.
    pub fn headland(&self, x: f64, z: f64) -> f64 {
        let s = self.seed.wrapping_add(31);
        let edge = 0.5 * (self.x.1 - self.x.0);
        let mid = 0.5 * (self.x.0 + self.x.1);
        // Distance from the closer end of the bay, m.
        let from_end = edge - (x - mid).abs();
        // The rock reaches out to sea, narrowing; rough on its seaward face.
        let reach = 55.0 + 18.0 * noise::fbm(x / 40.0, z / 40.0, 3, s);
        let width = 38.0 * (1.0 - ((-z).max(0.0) / reach).min(1.0)).sqrt() + 12.0;
        let t = ((width - from_end) / 18.0).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Ground level (absolute y, m) at `(x, z)`, without walls.
    pub fn bed(&self, x: f64, z: f64) -> f64 {
        let s = self.seed;
        let d = z - self.shoreline(x);
        let base = if d < 0.0 {
            // Under water: concave profile out to the offshore depth, and a
            // bar where the big waves break.
            let depth = -self.offshore_bed * (1.0 - (d / 70.0).exp());
            let bar_at = -48.0 + 8.0 * noise::value(x / 70.0, 3.0, s.wrapping_add(5));
            let bar = 1.4 * (-((d - bar_at) / 11.0).powi(2)).exp();
            -depth + bar + 0.3 * noise::fbm(x / 25.0, z / 25.0, 2, s.wrapping_add(9))
        } else if d < self.beach_width {
            d * self.beach_slope
        } else {
            // The dune foot, a low dune crest, then the land.
            let top = self.beach_width * self.beach_slope;
            let r = d - self.beach_width;
            let dune = 0.9 * (-((r - 6.0) / 5.0).powi(2)).exp();
            let rise = (self.land_height - top) * (1.0 - (-r / 10.0).exp());
            // Behind the first streets the land climbs.
            let inland = 0.012 * (r - 20.0).max(0.0) + 0.055 * (r - 42.0).max(0.0);
            let hills =
                0.9 * noise::fbm(x / 80.0, z / 80.0, 3, s.wrapping_add(17)) * (r / 60.0).min(1.0);
            top + rise + dune + inland + hills
        };
        // The low spot: a shallow valley running inland behind the beach.
        let low = if d > 0.0 {
            let across = ((x - self.low_spot_x) / 22.0).powi(2);
            let along = (d / 25.0).min(1.0);
            self.low_spot_depth * (-across).exp() * along
        } else {
            0.0
        };
        let rock = self.headland(x, z);
        let rock_top = 7.0 + 3.0 * noise::fbm(x / 30.0, z / 30.0, 3, s.wrapping_add(23));
        let ground = self.harbour().shape(x, z, base - low);
        ground + rock * (rock_top - ground).max(0.0)
    }

    /// What the ground at `(x, z)` is made of.
    pub fn ground(&self, x: f64, z: f64) -> Ground {
        let h = self.harbour();
        if self.headland(x, z) > 0.5 || h.on_quay(x, z) || h.mole_distance(x, z) < 4.5 {
            Ground::Rock
        } else if z - self.shoreline(x) < self.beach_width + 3.0 {
            Ground::Sand
        } else {
            Ground::Grass
        }
    }

    /// True if `(x, z)` is land the town may use: dry at mean sea level,
    /// behind the beach, off the rock.
    pub fn buildable_land(&self, x: f64, z: f64) -> bool {
        self.ground(x, z) == Ground::Grass && self.bed(x, z) > 0.8
    }

    /// Ground level anywhere, for drawing the land around the play area:
    /// [`Self::bed`] inside it; outside, the headlands carry on as high
    /// rocky land along the coast, the land behind the town rises into
    /// hills, and the sea floor deepens out to the horizon.
    pub fn world_bed(&self, x: f64, z: f64) -> f64 {
        let inside_x = x >= self.x.0 && x <= self.x.1;
        let inside_z = z >= self.z.0 && z <= self.z.1;
        if inside_x && inside_z {
            return self.bed(x, z);
        }
        let s = self.seed.wrapping_add(41);
        let xc = x.clamp(self.x.0, self.x.1);
        let zc = z.clamp(self.z.0, self.z.1);
        let base = self.bed(xc, zc);
        let out_x = (x - xc).abs();
        let out_z = (z - zc).abs();
        let hills = |k: f64| k * (0.5 + 0.5 * noise::fbm(x / 160.0, z / 160.0, 4, s));
        if !inside_x {
            // The outer coast: rocky land down to a wobbly cliff line.
            let cliff = -60.0 - 25.0 * noise::fbm(x / 120.0, 0.0, 3, s.wrapping_add(3))
                + 0.15 * (out_x - 40.0).max(0.0);
            if z < cliff {
                return -14.0 - 0.02 * (cliff - z);
            }
            let up = ((z - cliff) / 25.0).min(1.0);
            let land = 6.0 + 4.0 * up + hills(18.0) * (out_x / 200.0 + out_z / 300.0).min(1.0);
            return if inside_z {
                // Blend from the headland at the edge into the land.
                let t = (out_x / 30.0).min(1.0);
                base + (land - base) * t
            } else {
                land + 0.03 * out_z
            };
        }
        if z < self.z.0 {
            return base - 0.03 * out_z;
        }
        // Behind the town: rising hills.
        base + 0.05 * out_z + hills(22.0) * (out_z / 250.0).min(1.0)
    }

    /// The water grid covering the play area with cells of `dx` metres.
    pub fn grid(&self, dx: f64) -> breakit_water::Grid {
        breakit_water::Grid::covering(self.x, self.z, dx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_is_deep_offshore_and_land_is_dry_inland() {
        let c = Coast::new(1);
        for x in [-120.0, -40.0, 0.0, 60.0, 120.0] {
            assert!(c.bed(x, c.z.0 + 1.0) < -9.0, "offshore at {x}");
            assert!(c.bed(x, c.z.1 - 5.0) > 1.0, "inland at {x}");
            // The beach runs up from the sea.
            let s = c.shoreline(x);
            assert!(c.bed(x, s - 5.0) < 0.0);
            assert!(c.bed(x, s + 5.0) > 0.0);
        }
    }

    #[test]
    fn headlands_are_rock_and_high() {
        let c = Coast::new(2);
        assert_eq!(c.ground(c.x.0 + 3.0, 0.0), Ground::Rock);
        assert_eq!(c.ground(c.x.1 - 3.0, 0.0), Ground::Rock);
        assert!(c.bed(c.x.0 + 3.0, 0.0) > 4.0);
        assert_eq!(c.ground(0.0, c.shoreline(0.0) + 5.0), Ground::Sand);
    }

    #[test]
    fn the_harbour_has_a_quay_a_basin_and_a_mole() {
        for seed in 1..6 {
            let c = Coast::new(seed);
            let h = c.harbour();
            assert!((h.x - c.low_spot_x).abs() > 60.0, "away from the low spot");
            // The quay is flat and dry, the basin in front of it deep.
            for dx in [-20.0, 0.0, 20.0] {
                assert!((c.bed(h.x + dx, h.face + 8.0) - h.top).abs() < 0.05);
                assert!(c.bed(h.x + dx, h.face - 6.0) < -2.0, "basin");
                assert_eq!(c.ground(h.x + dx, h.face + 8.0), Ground::Rock);
            }
            // The mole stands out of the sea.
            let m = h.mole();
            assert!(c.bed(m[1].0, m[1].1) > 1.5);
            assert!(c.bed(0.5 * (m[1].0 + m[2].0), m[1].1) > 1.5);
            // The way in is open water.
            let gap = (m[2].0 - h.bay * 12.0, m[2].1);
            assert!(c.bed(gap.0, gap.1) < -1.5, "entrance");
        }
    }

    #[test]
    fn the_land_climbs_behind_the_first_streets() {
        let c = Coast::new(4);
        let x = c.low_spot_x + 80.0 * if c.low_spot_x > 0.0 { -1.0 } else { 1.0 };
        let s = c.shoreline(x);
        assert!(c.bed(x, s + 125.0) > c.bed(x, s + 60.0) + 1.5);
    }

    #[test]
    fn the_low_spot_is_lower_than_the_land_around_it() {
        let c = Coast::new(3);
        let z = c.shoreline(c.low_spot_x) + c.beach_width + 30.0;
        let low = c.bed(c.low_spot_x, z);
        let side = c.bed(c.low_spot_x + 70.0, z);
        assert!(low < side - 0.6, "low {low} side {side}");
        assert!(low > 0.3, "the low spot is still dry at mean sea level");
    }
}
