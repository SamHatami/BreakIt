//! Storms: a surge that lifts the sea, irregular waves on top of it, wind
//! and rain, all following one envelope that builds, peaks and dies away.
//!
//! The waves are a sum of a few regular components spread around the peak
//! period, with random phases, sized so their significant wave height is the
//! storm's. The offshore edge of the water is a piston wavemaker that makes
//! them (see [`Storm::paddle`]); it also soaks up what comes back from the
//! shore (active absorption), so the bay does not fill with reflected
//! energy over a long storm.

use std::f64::consts::TAU;

use breakit_water::paddle::model_wave_number;

use crate::noise::Rng;
use crate::walls::G;

/// One regular wave component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Component {
    /// Amplitude, m.
    pub amplitude: f64,
    /// Angular frequency, rad/s.
    pub omega: f64,
    /// Phase, rad.
    pub phase: f64,
}

/// A storm.
#[derive(Clone, Debug, PartialEq)]
pub struct Storm {
    /// Which storm of the run, from 1.
    pub number: u32,
    /// Its name in the forecast.
    pub name: String,
    /// How long it lasts, s.
    pub duration: f64,
    /// Peak rise of the still sea level, m.
    pub surge: f64,
    /// Peak significant wave height offshore, m.
    pub wave_height: f64,
    /// Peak period, s.
    pub period: f64,
    /// Peak wind speed, m/s (drives rain and spray, not the water).
    pub wind: f64,
    /// Wave components at full strength.
    pub components: Vec<Component>,
}

const NAMES: [&str; 12] = [
    "Agnes", "Bertil", "Cora", "Dagny", "Edvin", "Freja", "Gorm", "Hulda", "Ivar", "Jorun", "Knut",
    "Liv",
];

/// Share of the storm spent building up, then at the peak; the rest dies
/// away.
const RISE: f64 = 0.3;
const PEAK: f64 = 0.45;

impl Storm {
    /// The `n`th storm of a run (from 1): each is bigger than the last.
    pub fn nth(n: u32, seed: u32) -> Self {
        let k = n.max(1) as f64 - 1.0;
        let surge = (1.4 + 0.15 * k).min(3.2);
        let wave_height = (2.3 + 0.2 * k).min(4.5);
        let period = (8.0 + 0.4 * k).min(11.0);
        let wind = (14.0 + 3.5 * k).min(45.0);
        let name = NAMES[(n as usize - 1) % NAMES.len()].to_string();
        Self::new(n, name, 100.0, surge, wave_height, period, wind, seed ^ n)
    }

    /// A storm with these numbers.
    pub fn new(
        number: u32,
        name: String,
        duration: f64,
        surge: f64,
        wave_height: f64,
        period: f64,
        wind: f64,
        seed: u32,
    ) -> Self {
        let mut rng = Rng::new(seed as u64 * 977 + 13);
        // Periods from 0.8 to 1.35 times the peak, weighted like a peaked
        // spectrum.
        const N: usize = 6;
        let mut comps = Vec::with_capacity(N);
        let mut weights = [0.0; N];
        for (k, w) in weights.iter_mut().enumerate() {
            let r = 0.8 + 0.55 * k as f64 / (N - 1) as f64;
            *w = (-(r - 1.0).powi(2) / 0.03).exp() + 0.25;
        }
        let total: f64 = weights.iter().sum();
        for (k, w) in weights.iter().enumerate() {
            let r = 0.8 + 0.55 * k as f64 / (N - 1) as f64;
            // Hs = 4 sqrt(m0), m0 = sum a²/2.
            let amplitude = 0.25 * wave_height * (2.0 * w / total).sqrt();
            comps.push(Component {
                amplitude,
                omega: TAU / (period * r * (1.0 + 0.03 * rng.range(-1.0, 1.0))),
                phase: TAU * rng.uniform(),
            });
        }
        Self {
            number,
            name,
            duration,
            surge,
            wave_height,
            period,
            wind,
            components: comps,
        }
    }

    /// The swell between storms: low, long waves that never stop.
    pub fn calm(seed: u32) -> Self {
        Self::new(
            0,
            "Calm".into(),
            f64::INFINITY,
            0.0,
            0.7,
            7.5,
            6.0,
            seed ^ 0xCA1,
        )
    }

    /// Strength of the storm at time `t` since it started, 0 to 1.
    pub fn envelope(&self, t: f64) -> f64 {
        if self.duration.is_infinite() {
            return 1.0;
        }
        let s = t / self.duration;
        let smooth = |x: f64| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        if s < RISE {
            smooth(s / RISE)
        } else if s < RISE + PEAK {
            1.0
        } else {
            1.0 - smooth((s - RISE - PEAK) / (1.0 - RISE - PEAK))
        }
    }

    /// Still level of the sea at `t`, m above mean sea level. The surge
    /// lags the waves a little and stays up a little longer.
    pub fn surge_at(&self, t: f64) -> f64 {
        self.surge * self.envelope(t - 0.06 * self.duration).max(0.0)
    }

    /// True once the storm is over.
    pub fn over(&self, t: f64) -> bool {
        t >= self.duration
    }

    /// The water level the waves should have at the paddle (m about the
    /// still level) and the depth-averaged velocity under it (m/s) at
    /// time `t`, on still depth `depth`.
    pub fn target(&self, t: f64, depth: f64) -> (f64, f64) {
        let env = self.envelope(t);
        if env <= 0.0 || depth <= 0.5 {
            return (0.0, 0.0);
        }
        let (mut eta, mut u) = (0.0, 0.0);
        for c in &self.components {
            let Some(k) = model_wave_number(c.omega, depth, G) else {
                continue;
            };
            let s = (c.omega * t + c.phase).cos();
            eta += c.amplitude * s;
            u += c.amplitude * c.omega / (k * depth) * s;
        }
        (env * eta, env * u)
    }

    /// The level of the waves (m about the still level) at `t`, a
    /// distance `ahead` metres seaward of the wavemaker, for drawing the
    /// open sea beyond the simulated water. Same waves as [`Self::target`].
    pub fn level_ahead(&self, t: f64, depth: f64, ahead: f64) -> f64 {
        let env = self.envelope(t);
        if env <= 0.0 {
            return 0.0;
        }
        let mut eta = 0.0;
        for c in &self.components {
            let Some(k) = model_wave_number(c.omega, depth, G) else {
                continue;
            };
            eta += c.amplitude * (c.omega * t + c.phase + k * ahead).cos();
        }
        env * eta
    }

    /// Velocity of the wavemaker at `t` (m/s, towards the shore) given the
    /// level `measured` at it (m about the still level): the target wave's
    /// velocity, corrected by what comes back so reflected waves leave
    /// through the paddle instead of bouncing back at the shore.
    pub fn paddle(&self, t: f64, depth: f64, measured: f64) -> f64 {
        let (eta, u) = self.target(t, depth);
        if depth <= 0.5 {
            return 0.0;
        }
        u - (G / depth).sqrt() * (measured - eta)
    }

    /// Rain, 0 to 1, at `t`.
    pub fn rain(&self, t: f64) -> f64 {
        (self.envelope(t + 0.05 * self.duration) * (0.5 + 0.1 * self.number as f64)).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storms_grow() {
        let a = Storm::nth(1, 3);
        let b = Storm::nth(3, 3);
        assert!(b.surge > a.surge && b.wave_height > a.wave_height && b.period > a.period);
    }

    #[test]
    fn envelope_builds_peaks_and_ends() {
        let s = Storm::nth(1, 1);
        assert_eq!(s.envelope(0.0), 0.0);
        assert_eq!(s.envelope(0.5 * s.duration), 1.0);
        assert!(s.envelope(s.duration) < 1e-9);
    }

    #[test]
    fn components_carry_the_significant_wave_height() {
        let s = Storm::nth(2, 9);
        let m0: f64 = s.components.iter().map(|c| 0.5 * c.amplitude.powi(2)).sum();
        assert!((4.0 * m0.sqrt() - s.wave_height).abs() < 1e-9);
    }
}
