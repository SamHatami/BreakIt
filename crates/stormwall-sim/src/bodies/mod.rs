//! Rigid bodies: everything breakable in the town, as parts that collide,
//! float and come apart under the water and each other.
//!
//! Every [`Part`] of every [`Assembly`] is a collider (a box, or the
//! convex hull of a wedge or hexagonal prism) with the mass its
//! [`crate::parts::Stuff::density`] gives it. The parts that still hold together form a
//! **cluster**: one rigid body with all their colliders. An intact
//! building is one fixed cluster standing on the ground; a car is one
//! kinematic cluster the town drives; a boat is one floating cluster on a
//! mooring rope.
//!
//! Touching parts are joined by **bonds** of the strength their material
//! gives per square metre of shared face, and standing parts are bonded to
//! the ground over their footprint ([`network`]). Each step the loads on a
//! cluster's parts (its weight, the water on every part, the contact
//! forces of whatever hits or lies on it) are solved through the bond
//! network; a bond loaded past its strength breaks, and a group of parts
//! no longer held to the ground (or, for a free cluster, to the rest of
//! it) becomes a cluster of its own, a free rigid body that floats, sinks,
//! tumbles and hits things. Nothing is scripted: houses come apart where
//! the water and the debris load them past what their joints hold.
//!
//! The water acts on every part through sample points over its volume
//! ([`water`]): buoyancy, the push of the surface slope, drag against the
//! flow and some damping. Standing walls of the shore are fixed colliders
//! and the ground is a heightfield; what hits a wall tile loads it
//! ([`crate::shore::Shore::hit`]). In return the bodies slow the water: the
//! standing ones as drag per cell, the big floating ones as moving drag.

pub mod network;
pub mod standin;
pub mod water;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use rapier3d::prelude::*;
use rayon::prelude::*;

use crate::parts::{Assembly, AssemblyKind, Part, Shape};
use crate::shore::{Shore, ShoreEvent};
use network::{local_pose, part_aabb, Bond, Network};
use water::{part_forces, samples, Sample, WaterView};

/// Water depth at a vehicle that lifts it off the road, m.
pub const FLOAT_DEPTH: f32 = 0.4;
/// A part's bottom this close to the ground stands on it, m.
const ON_GROUND: f32 = 0.15;
/// Colliders are this much smaller than their part on every side, m, so
/// that parts let go next to their neighbours do not start overlapping.
const SKIN: f32 = 0.015;
/// Vertical speed into the water that throws a splash, m/s.
const SPLASH_SPEED: f32 = 2.0;
/// Submerged volume above which a free body slows the water, m³.
const DRAG_VOLUME: f32 = 1.0;

const TAG_PART: u128 = 1;
const TAG_TILE: u128 = 2;
const TAG_GROUND: u128 = 3;

fn tag(kind: u128, index: usize) -> u128 {
    (kind << 64) | index as u128
}

fn untag(data: u128) -> (u128, usize) {
    (data >> 64, (data & 0xFFFF_FFFF_FFFF_FFFF) as usize)
}

/// Something that happened to the bodies in a step (for sound, effects
/// and the report).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyEvent {
    /// Parts of an assembly broke away as a body of `mass` kg at `at`.
    Broke {
        /// Which assembly.
        assembly: usize,
        /// Where, m.
        at: [f32; 3],
        /// Mass let go, kg.
        mass: f32,
    },
    /// A building or pier lost most of its mass.
    Collapsed {
        /// Which assembly.
        assembly: usize,
    },
    /// A vehicle was lifted off the road by the water.
    Afloat {
        /// Which assembly.
        assembly: usize,
    },
    /// A boat's mooring rope snapped.
    Snapped {
        /// Which assembly.
        assembly: usize,
    },
    /// Something hit the water.
    Splash {
        /// Where, m.
        at: [f32; 3],
        /// How fast, m/s.
        speed: f32,
        /// Size of what hit, m.
        size: f32,
    },
}

/// What the bodies cost and how many there are.
#[derive(Clone, Copy, Debug, Default)]
pub struct BodyStats {
    /// Clusters (rigid bodies of parts).
    pub clusters: usize,
    /// Of those, free and awake.
    pub awake: usize,
    /// Free and asleep.
    pub asleep: usize,
    /// Parts in the world.
    pub parts: usize,
    /// Parts broken free of what they belonged to.
    pub free_parts: usize,
    /// Bond-network solves this step.
    pub solves: usize,
    /// Highest bond utilisation this step.
    pub worst: f32,
    /// Time in the last step: water forces, ms.
    pub water_ms: f32,
    /// Rapier, ms.
    pub rapier_ms: f32,
    /// Bond checks and breaking, ms.
    pub bonds_ms: f32,
    /// Whole step, ms.
    pub total_ms: f32,
}

/// A boat's rope to the sea bed.
#[derive(Clone, Copy, Debug)]
pub struct Mooring {
    /// Fixed end, world, m.
    pub anchor: Vector,
    /// Where it is tied on the boat, in its assembly frame, m.
    pub attach: Vector,
    /// Unstretched length, m.
    pub length: f32,
    /// Stiffness, N/m.
    pub stiffness: f32,
    /// Breaking load, N.
    pub strength: f32,
    /// Still holding.
    pub holding: bool,
    /// Tension last step, N.
    pub tension: f32,
}

#[derive(Clone, Debug)]
struct AsmState {
    kind: AssemblyKind,
    mass: f32,
    damage: f32,
    collapsed: bool,
    mooring: Option<Mooring>,
    /// Kinematic target (vehicles while dry).
    target: Option<Pose>,
    afloat: bool,
    main: u32,
}

#[derive(Clone, Debug)]
struct PartState {
    asm: u32,
    index: u32,
    collider: ColliderHandle,
    cluster: u32,
    mass: f32,
    samples: Vec<Sample>,
    local: Pose,
    /// Half of the part's vertical extent, m.
    half_height: f32,
    /// Size, m (for splashes).
    size: f32,
    wet: bool,
    lost: bool,
    free: bool,
}

/// A group of parts held together: one rigid body.
#[derive(Clone, Debug)]
struct Cluster {
    body: RigidBodyHandle,
    asm: u32,
    parts: Vec<u32>,
    anchored: bool,
    version: u32,
    gone: bool,
    /// In the water this step.
    check: bool,
    /// Hit by something this step.
    hit: bool,
    /// Water level at it when it fell asleep afloat.
    rest_level: Option<f32>,
    /// Its bond network, factored (until a bond breaks).
    net: Option<Network>,
}

/// A cluster as the renderer sees it.
#[derive(Clone, Copy, Debug)]
pub struct ClusterView<'a> {
    /// Stable id (never reused).
    pub id: usize,
    /// Goes up whenever its parts change.
    pub version: u32,
    /// The assembly its parts came from.
    pub assembly: usize,
    /// Pose of the body: the assembly frame moved with it. Its parts sit
    /// at their own `pos`/`yaw` in it.
    pub translation: [f32; 3],
    /// Rotation, quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Its parts (global part indices, see [`Bodies::part`]).
    pub parts: &'a [u32],
    /// Still standing where it was built.
    pub standing: bool,
    /// Moving now.
    pub awake: bool,
}

#[derive(Default)]
struct Contacts(Mutex<Vec<(ColliderHandle, ColliderHandle, Vector)>>);

impl EventHandler for Contacts {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _event: CollisionEvent,
        _contact_pair: Option<&ContactPair>,
    ) {
    }

    fn handle_contact_force_event(
        &self,
        dt: Real,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        contact_pair: &ContactPair,
        _total_force_magnitude: Real,
    ) {
        let f = contact_pair.total_impulse() / dt.max(1e-6);
        if let Ok(mut v) = self.0.lock() {
            v.push((contact_pair.collider1, contact_pair.collider2, f));
        }
    }

    fn handle_soft_body_tear_event(&self, _soft_bodies: &SoftBodySet, _event: &SoftBodyTearEvent) {}
}

/// Loose pieces of at most this many parts count as small debris.
const DEBRIS_PARTS: usize = 2;
/// Small debris kept at most; the oldest beyond it is retired.
const MAX_DEBRIS: usize = 400;

/// Every breakable thing as rigid bodies.
pub struct Bodies {
    world: PhysicsWorld,
    assemblies: Vec<Assembly>,
    asm: Vec<AsmState>,
    parts: Vec<PartState>,
    bonds: Vec<Bond>,
    /// Bonds of each part (indices into `bonds`).
    part_bonds: Vec<Vec<u32>>,
    clusters: Vec<Cluster>,
    tiles: HashMap<usize, (ColliderHandle, f32)>,
    /// Ground height at the grid's cell corners.
    corners: Vec<f32>,
    grid: breakit_water::Grid,
    load: Vec<Vector>,
    /// Moments about each part's centre this step, N·m, world frame.
    load_m: Vec<Vector>,
    contacts: Contacts,
    /// What happened since the caller last took them.
    pub events: Vec<BodyEvent>,
    /// Last step's numbers.
    pub stats: BodyStats,
    steps: u64,
}

impl Bodies {
    /// Bodies for `assemblies` on `shore`'s ground and walls.
    pub fn new(shore: &Shore, assemblies: Vec<Assembly>) -> Self {
        let grid = shore.grid();
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = 1.0 / 30.0;
        world.integration_parameters.num_solver_iterations = 4;
        world
            .integration_parameters
            .normalized_max_corrective_velocity = 2.0;
        // The ground, as the terrain is drawn: one height per cell corner,
        // the mean of the cells around it.
        let (vx, vz) = (grid.nx + 1, grid.nz + 1);
        let mut corners = vec![0.0f32; vx * vz];
        for b in 0..vz {
            for a in 0..vx {
                let (mut s, mut n) = (0.0, 0.0);
                for (i, j) in [
                    (a.wrapping_sub(1), b.wrapping_sub(1)),
                    (a, b.wrapping_sub(1)),
                    (a.wrapping_sub(1), b),
                    (a, b),
                ] {
                    if i < grid.nx && j < grid.nz {
                        s += shore.ground[grid.c(i, j)];
                        n += 1.0;
                    }
                }
                corners[b * vx + a] = (s / n) as f32;
            }
        }
        // Heightfield rows run along z, columns along x.
        let mut data = vec![0.0f32; vx * vz];
        for b in 0..vz {
            for a in 0..vx {
                data[b + a * vz] = corners[b * vx + a];
            }
        }
        let heights = Array2::new(vz, vx, data);
        let scale = Vector::new(
            (grid.nx as f64 * grid.dx) as f32,
            1.0,
            (grid.nz as f64 * grid.dx) as f32,
        );
        let centre = Vector::new(
            (0.5 * (grid.x0 + grid.x1())) as f32,
            0.0,
            (0.5 * (grid.z0 + grid.z1())) as f32,
        );
        let ground = ColliderBuilder::heightfield(heights, scale)
            .translation(centre)
            .friction(0.8)
            .user_data(tag(TAG_GROUND, 0))
            .build();
        world.insert_collider(ground, None);

        let mut me = Self {
            world,
            assemblies: Vec::new(),
            asm: Vec::new(),
            parts: Vec::new(),
            bonds: Vec::new(),
            part_bonds: Vec::new(),
            clusters: Vec::new(),
            tiles: HashMap::new(),
            corners,
            grid,
            load: Vec::new(),
            load_m: Vec::new(),
            contacts: Contacts::default(),
            events: Vec::new(),
            stats: BodyStats::default(),
            steps: 0,
        };
        for a in assemblies {
            me.add(a, shore);
        }
        me.sync_walls(shore);
        me
    }

    /// Ground height (without walls) at `(x, z)`, m, as the bodies feel it.
    pub fn ground_height(&self, x: f32, z: f32) -> f32 {
        let g = &self.grid;
        let fx = ((x as f64 - g.x0) / g.dx).clamp(0.0, g.nx as f64 - 1e-6);
        let fz = ((z as f64 - g.z0) / g.dx).clamp(0.0, g.nz as f64 - 1e-6);
        let (a, b) = (fx.floor() as usize, fz.floor() as usize);
        let (tx, tz) = ((fx - a as f64) as f32, (fz - b as f64) as f32);
        let vx = g.nx + 1;
        let h = |a: usize, b: usize| self.corners[b * vx + a];
        let lo = h(a, b) * (1.0 - tx) + h(a + 1, b) * tx;
        let hi = h(a, b + 1) * (1.0 - tx) + h(a + 1, b + 1) * tx;
        lo * (1.0 - tz) + hi * tz
    }

    /// Adds an assembly; returns its index.
    pub fn add(&mut self, a: Assembly, shore: &Shore) -> usize {
        let ai = self.asm.len();
        let first = self.parts.len() as u32;
        let frame = Pose::from_parts(
            Vector::new(a.origin[0], a.origin[1], a.origin[2]),
            Rotation::from_rotation_y(a.yaw),
        );
        let standing = matches!(
            a.kind,
            AssemblyKind::Building | AssemblyKind::Pier | AssemblyKind::Prop
        );
        let body = if standing {
            RigidBodyBuilder::fixed()
        } else if a.kind == AssemblyKind::Vehicle {
            RigidBodyBuilder::kinematic_position_based()
        } else {
            RigidBodyBuilder::dynamic()
        }
        .pose(frame)
        .soft_ccd_prediction(0.4)
        .build();
        let body = self.world.insert_body(body);
        let ci = self.clusters.len() as u32;

        // Bonds between touching parts.
        let n = a.parts.len();
        let first_bond = self.bonds.len();
        for i in 0..n {
            self.part_bonds.push(Vec::new());
            for j in 0..i {
                let (pi, pj) = (&a.parts[i], &a.parts[j]);
                if let Some((axis, sign, point, ext, area)) = network::contact(pj, pi) {
                    self.bonds.push(Bond {
                        a: first + j as u32,
                        b: Some(first + i as u32),
                        axis,
                        sign,
                        point,
                        ext,
                        area,
                        strength: pi.stuff.bond().min(pj.stuff.bond()),
                        alive: true,
                    });
                }
            }
        }
        // Standing parts are held by the ground under them.
        if standing {
            let bottoms: Vec<(f32, f32)> = a
                .parts
                .iter()
                .map(|p| {
                    let (lo, hi) = part_aabb(p);
                    let c = frame.transform_point(0.5 * (lo + hi));
                    (frame.translation.y + lo.y, self.ground_height(c.x, c.z))
                })
                .collect();
            let mut on: Vec<bool> = bottoms.iter().map(|&(b, g)| b <= g + ON_GROUND).collect();
            if !on.iter().any(|&o| o) {
                // Nothing reaches the ground: hold it by its lowest parts.
                let low = bottoms
                    .iter()
                    .map(|b| b.0 - b.1)
                    .fold(f32::INFINITY, f32::min);
                on = bottoms.iter().map(|b| b.0 - b.1 <= low + 0.3).collect();
            }
            for (i, p) in a.parts.iter().enumerate() {
                if on[i] {
                    let (lo, hi) = part_aabb(p);
                    let area = footprint(&p.shape);
                    let (ez, ex) = (hi.z - lo.z, hi.x - lo.x);
                    // The face's extents scaled to its true area.
                    let f = (area / (ez * ex).max(1e-4)).sqrt();
                    self.bonds.push(Bond {
                        a: first + i as u32,
                        b: None,
                        axis: 1,
                        sign: 1.0,
                        point: Vector::new(0.5 * (lo.x + hi.x), lo.y, 0.5 * (lo.z + hi.z)),
                        ext: [ez * f, ex * f],
                        area,
                        strength: p.stuff.bond(),
                        alive: true,
                    });
                }
            }
        }
        for (k, b) in self.bonds.iter().enumerate().skip(first_bond) {
            self.part_bonds[b.a as usize].push(k as u32);
            if let Some(o) = b.b {
                self.part_bonds[o as usize].push(k as u32);
            }
        }

        let mut total = 0.0;
        for (i, p) in a.parts.iter().enumerate() {
            let gi = first as usize + i;
            let mass = p.shape.volume() * p.stuff.density();
            total += mass;
            let weakest = self.part_bonds[gi]
                .iter()
                .map(|&k| self.bonds[k as usize].strength * self.bonds[k as usize].area)
                .fold(f32::INFINITY, f32::min);
            let threshold = if weakest.is_finite() {
                (0.25 * weakest).max(200.0)
            } else {
                2000.0
            };
            let collider = part_collider(p)
                .mass(mass)
                .friction(0.7)
                .restitution(0.05)
                .user_data(tag(TAG_PART, gi))
                .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
                .contact_force_event_threshold(threshold)
                .position(local_pose(p))
                .build();
            let handle =
                self.world
                    .colliders
                    .insert_with_parent(collider, body, &mut self.world.bodies);
            let (lo, hi) = part_aabb(p);
            self.parts.push(PartState {
                asm: ai as u32,
                index: i as u32,
                collider: handle,
                cluster: ci,
                mass,
                samples: samples(&p.shape),
                local: local_pose(p),
                half_height: 0.5 * (hi.y - lo.y),
                size: (hi - lo).max_element(),
                wet: false,
                lost: false,
                free: false,
            });
            self.load.push(Vector::ZERO);
            self.load_m.push(Vector::ZERO);
        }
        self.clusters.push(Cluster {
            body,
            asm: ai as u32,
            parts: (first..first + n as u32).collect(),
            anchored: standing,
            version: 0,
            gone: false,
            check: false,
            hit: false,
            rest_level: None,
            net: None,
        });
        let mut state = AsmState {
            kind: a.kind,
            mass: total,
            damage: 0.0,
            collapsed: false,
            mooring: None,
            target: (a.kind == AssemblyKind::Vehicle).then_some(frame),
            afloat: false,
            main: ci,
        };
        if a.kind == AssemblyKind::Boat {
            // Tied at the bow to the bed a little shoreward.
            let (_, hi) = a.parts.iter().map(part_aabb).fold(
                (Vector::splat(f32::MAX), Vector::splat(f32::MIN)),
                |(l, h), (a, b)| (l.min(a), h.max(b)),
            );
            let attach = Vector::new(0.0, hi.y.min(0.6), hi.z);
            let bow = frame.transform_point(attach);
            let toward = frame.rotation * Vector::Z;
            let ax = bow.x + 3.0 * toward.x;
            let az = bow.z + 3.0 * toward.z;
            let anchor = Vector::new(ax, shore.ground_at(ax as f64, az as f64) as f32, az);
            state.mooring = Some(Mooring {
                anchor,
                attach,
                length: (bow - anchor).length() + 1.5,
                stiffness: 25.0 * total,
                strength: 3.0 * total * 9.81,
                holding: true,
                tension: 0.0,
            });
        }
        self.asm.push(state);
        self.assemblies.push(a);
        if standing {
            self.proof_against_gravity(ci as usize);
        }
        ai
    }

    /// Raises any bond that its assembly's own weight would load past 60 %
    /// to that: what stands, stands.
    fn proof_against_gravity(&mut self, ci: usize) {
        let parts = self.clusters[ci].parts.clone();
        let f: Vec<Vector> = parts
            .iter()
            .map(|&p| Vector::new(0.0, -9.81 * self.parts[p as usize].mass, 0.0))
            .collect();
        let m = vec![Vector::ZERO; parts.len()];
        for (k, u) in self.bond_utilisation(ci, &f, &m) {
            if u > 0.6 {
                self.bonds[k as usize].strength *= u / 0.6;
            }
        }
    }

    /// The bond network of a cluster as it is now.
    fn network_for(&self, ci: usize) -> Option<Network> {
        let c = &self.clusters[ci];
        let local: HashMap<u32, usize> = c.parts.iter().enumerate().map(|(k, &p)| (p, k)).collect();
        let centres: Vec<Vector> = c
            .parts
            .iter()
            .map(|&p| self.parts[p as usize].local.translation)
            .collect();
        let mut list = Vec::new();
        for &p in &c.parts {
            for &k in &self.part_bonds[p as usize] {
                let b = &self.bonds[k as usize];
                if !b.alive || b.a != p {
                    continue;
                }
                match b.b {
                    Some(o) => {
                        if let Some(&lo) = local.get(&o) {
                            list.push((k, Some(local[&p]), lo, *b));
                        }
                    }
                    None if c.anchored => list.push((k, None, local[&p], *b)),
                    None => {}
                }
            }
        }
        Network::new(&centres, &list, !c.anchored)
    }

    /// Utilisation of every bond in `net` (cluster `ci`'s) under forces
    /// `f` and moments `m` (world frame, one per part in the cluster's
    /// order).
    fn utilisation(&self, ci: usize, net: &Network, f: &[Vector], m: &[Vector]) -> Vec<(u32, f32)> {
        if net.ids.is_empty() {
            return Vec::new();
        }
        let inv = self
            .world
            .bodies
            .get(self.clusters[ci].body)
            .map_or(Rotation::IDENTITY, |b| b.rotation().inverse());
        let fb: Vec<Vector> = f.iter().map(|v| inv * *v).collect();
        let mb: Vec<Vector> = m.iter().map(|v| inv * *v).collect();
        net.solve(&fb, &mb)
            .into_iter()
            .zip(&net.ids)
            .map(|(l, &k)| {
                let b = &self.bonds[k as usize];
                (k, l.utilisation(b.strength, b.area, b.ext))
            })
            .collect()
    }

    /// [`Self::utilisation`], building the network first if need be.
    fn bond_utilisation(&mut self, ci: usize, f: &[Vector], m: &[Vector]) -> Vec<(u32, f32)> {
        if self.clusters[ci].net.is_none() {
            self.clusters[ci].net = self.network_for(ci);
        }
        match &self.clusters[ci].net {
            Some(net) => self.utilisation(ci, net, f, m),
            None => Vec::new(),
        }
    }

    /// The loads a cluster's bonds carry this step: forces and moments
    /// per part, world frame. A standing cluster carries its weight; a
    /// free one only what differs from its rigid motion.
    fn cluster_loads(&self, ci: usize) -> (Vec<Vector>, Vec<Vector>) {
        let c = &self.clusters[ci];
        let anchored = c.anchored;
        let parts = &c.parts;
        let mut f: Vec<Vector> = parts
            .iter()
            .map(|&p| {
                let mut l = self.load[p as usize];
                if anchored {
                    l.y -= 9.81 * self.parts[p as usize].mass;
                }
                l
            })
            .collect();
        let mut m: Vec<Vector> = parts.iter().map(|&p| self.load_m[p as usize]).collect();
        if !anchored {
            // Take out each part's share of the cluster's linear and
            // angular acceleration (d'Alembert).
            let pose = self
                .world
                .bodies
                .get(c.body)
                .map_or(Pose::IDENTITY, |b| *b.position());
            let info: Vec<(f32, Vector, f32)> = parts
                .iter()
                .map(|&p| {
                    let ps = &self.parts[p as usize];
                    (
                        ps.mass,
                        (pose * ps.local).translation,
                        0.1 * ps.size * ps.size,
                    )
                })
                .collect();
            let mt: f32 = info.iter().map(|i| i.0).sum::<f32>().max(1e-6);
            let com: Vector = info.iter().map(|i| i.1 * i.0).sum::<Vector>() / mt;
            let total: Vector = f.iter().copied().sum();
            let mut moment = Vector::ZERO;
            let mut inertia = Mat3::ZERO;
            for (k, &(mi, x, g)) in info.iter().enumerate() {
                let r = x - com;
                moment += m[k] + r.cross(f[k]);
                inertia += Mat3::from_diagonal(Vector::splat(mi * (g + r.length_squared())))
                    - Mat3::from_cols(r * (mi * r.x), r * (mi * r.y), r * (mi * r.z));
            }
            let alpha = if inertia.determinant().abs() > 1e-9 {
                inertia.inverse() * moment
            } else {
                Vector::ZERO
            };
            let acc = total / mt;
            for (k, &(mi, x, g)) in info.iter().enumerate() {
                f[k] -= (acc + alpha.cross(x - com)) * mi;
                m[k] -= alpha * (mi * g);
            }
        }
        (f, m)
    }

    /// Sets where a dry vehicle is: `pos` on the ground under its centre,
    /// turned `yaw` about y. Ignored once the water has lifted it.
    pub fn set_kinematic_pose(&mut self, assembly: usize, pos: [f32; 3], yaw: f32) {
        if let Some(a) = self.asm.get_mut(assembly) {
            if a.target.is_some() && !a.afloat {
                a.target = Some(Pose::from_parts(
                    Vector::new(pos[0], pos[1], pos[2]),
                    Rotation::from_rotation_y(yaw),
                ));
            }
        }
    }

    /// The assemblies as built.
    pub fn assemblies(&self) -> &[Assembly] {
        &self.assemblies
    }

    /// Damage of an assembly, 0 intact to 1: the share of its mass broken
    /// off what holds it (the ground for buildings, piers and props; its
    /// biggest piece for vehicles and boats).
    pub fn damage(&self, assembly: usize) -> f32 {
        self.asm.get(assembly).map_or(0.0, |a| a.damage)
    }

    /// True once a building or pier has lost most of its mass.
    pub fn collapsed(&self, assembly: usize) -> bool {
        self.asm.get(assembly).is_some_and(|a| a.collapsed)
    }

    /// True once a vehicle is afloat, or a boat has broken its mooring.
    pub fn adrift(&self, assembly: usize) -> bool {
        self.asm
            .get(assembly)
            .is_some_and(|a| a.afloat || a.mooring.is_some_and(|m| !m.holding))
    }

    /// A boat's mooring.
    pub fn mooring(&self, assembly: usize) -> Option<Mooring> {
        self.asm.get(assembly).and_then(|a| a.mooring)
    }

    /// Pose of an assembly's main piece: translation and quaternion.
    pub fn pose(&self, assembly: usize) -> Option<([f32; 3], [f32; 4])> {
        let a = self.asm.get(assembly)?;
        let c = &self.clusters[a.main as usize];
        if c.gone {
            return None;
        }
        let p = self.world.bodies.get(c.body)?.position();
        Some((p.translation.to_array(), p.rotation.to_array()))
    }

    /// A part by its global index.
    pub fn part(&self, global: u32) -> &Part {
        let p = &self.parts[global as usize];
        &self.assemblies[p.asm as usize].parts[p.index as usize]
    }

    /// The assembly a part (global index) belongs to, and its index in it.
    pub fn part_owner(&self, global: u32) -> (usize, usize) {
        let p = &self.parts[global as usize];
        (p.asm as usize, p.index as usize)
    }

    /// World pose of a part (global index): translation and quaternion.
    pub fn part_pose(&self, global: u32) -> Option<([f32; 3], [f32; 4])> {
        let p = &self.parts[global as usize];
        if p.lost {
            return None;
        }
        let c = &self.world.colliders.get(p.collider)?;
        let pose = c.position();
        Some((pose.translation.to_array(), pose.rotation.to_array()))
    }

    /// Every cluster still in the world.
    pub fn clusters(&self) -> impl Iterator<Item = ClusterView<'_>> + '_ {
        self.clusters
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.gone)
            .filter_map(|(id, c)| {
                let b = self.world.bodies.get(c.body)?;
                let p = b.position();
                Some(ClusterView {
                    id,
                    version: c.version,
                    assembly: c.asm as usize,
                    translation: p.translation.to_array(),
                    rotation: p.rotation.to_array(),
                    parts: &c.parts,
                    standing: c.anchored,
                    awake: b.is_dynamic_or_kinematic() && !b.is_sleeping(),
                })
            })
    }

    /// Number of cluster ids handed out (gone ones included).
    pub fn cluster_ids(&self) -> usize {
        self.clusters.len()
    }

    /// True if cluster `id` is still in the world.
    pub fn cluster_alive(&self, id: usize) -> bool {
        self.clusters.get(id).is_some_and(|c| !c.gone)
    }

    /// Brings the wall colliders up to date with the shore's tiles.
    pub fn sync_walls(&mut self, shore: &Shore) {
        let g = self.grid;
        let mut seen = Vec::new();
        for (c, t) in shore.tiles.iter().enumerate() {
            let Some(t) = t else { continue };
            let h = t.height() as f32;
            if h < 0.05 {
                continue;
            }
            seen.push(c);
            if let Some(&(handle, old)) = self.tiles.get(&c) {
                if (old - h).abs() < 0.02 {
                    continue;
                }
                self.world.remove_collider(handle);
            }
            let (x, z) = g.centre(c % g.nx, c / g.nx);
            let base = shore.ground[c] as f32;
            let half = 0.5 * g.dx as f32;
            // Down into the ground so nothing slips under its foot.
            let collider = ColliderBuilder::cuboid(half, 0.5 * (h + 0.6), half)
                .translation(Vector::new(x as f32, base + 0.5 * (h - 0.6), z as f32))
                .friction(0.7)
                .user_data(tag(TAG_TILE, c))
                .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
                .contact_force_event_threshold(1500.0)
                .build();
            let handle = self.world.insert_collider(collider, None);
            self.tiles.insert(c, (handle, h));
        }
        let gone: Vec<usize> = self
            .tiles
            .keys()
            .copied()
            .filter(|c| !seen.contains(c))
            .collect();
        for c in gone {
            if let Some((handle, _)) = self.tiles.remove(&c) {
                self.world.remove_collider(handle);
            }
        }
    }

    /// Sets the shore's drag from the bodies: standing parts in the water
    /// as drag per cell, big floating bodies as moving drag.
    pub fn apply_obstacles(&self, shore: &mut Shore) {
        shore.obstacles.fill(0.0);
        shore.drifting.clear();
        let g = shore.grid();
        let water = WaterView::new(shore);
        let mut obstacles = vec![0.0f64; g.cells()];
        let mut drifting = Vec::new();
        for c in self.clusters.iter().filter(|c| !c.gone) {
            let Some(body) = self.world.bodies.get(c.body) else {
                continue;
            };
            if c.anchored {
                for &p in &c.parts {
                    let ps = &self.parts[p as usize];
                    let Some(col) = self.world.colliders.get(ps.collider) else {
                        continue;
                    };
                    let at = col.position().translation;
                    let Some(w) = water.at(at.x, at.z) else {
                        continue;
                    };
                    let wet =
                        (w.surface - (at.y - ps.half_height)).clamp(0.0, 2.0 * ps.half_height);
                    if wet <= 0.0 {
                        continue;
                    }
                    if let Some((i, j)) = g.cell_at(at.x as f64, at.z as f64) {
                        // ½ C_d A with the part's width across the flow;
                        // about half of a building's parts stand in the
                        // lee of the others.
                        let width = ps.size.min(g.dx as f32);
                        obstacles[g.c(i, j)] += (0.5 * 0.6 * width * wet) as f64;
                    }
                }
            } else if body.is_dynamic() && !body.is_sleeping() {
                let mut sub = 0.0;
                for &p in &c.parts {
                    let ps = &self.parts[p as usize];
                    if ps.wet {
                        sub += ps.samples.iter().map(|s| s.volume).sum::<f32>();
                    }
                }
                if sub > DRAG_VOLUME {
                    let at = body.center_of_mass();
                    let v = body.linvel();
                    let area = sub.powf(2.0 / 3.0);
                    drifting.push((
                        at.x as f64,
                        at.z as f64,
                        (0.5 * 1.0 * area) as f64,
                        v.x as f64,
                        v.z as f64,
                    ));
                }
            }
        }
        for (o, k) in shore.obstacles.iter_mut().zip(obstacles) {
            *o += k;
        }
        shore.drifting = drifting;
    }

    /// Advances the bodies by `dt` seconds in the water of `shore` (call
    /// after [`Shore::step`]). Hits on wall tiles go to the shore; breaches
    /// they cause are returned.
    pub fn step(&mut self, shore: &mut Shore, dt: f64) -> Vec<ShoreEvent> {
        let t0 = Instant::now();
        self.sync_walls(shore);
        self.world.integration_parameters.dt = dt as f32;
        self.load.iter_mut().for_each(|l| *l = Vector::ZERO);
        self.load_m.iter_mut().for_each(|l| *l = Vector::ZERO);
        let mut splashes = Vec::new();

        // Vehicles: driven while dry, lifted off once the water is deep.
        for ai in 0..self.asm.len() {
            let Some(target) = self.asm[ai].target else {
                continue;
            };
            if self.asm[ai].afloat {
                continue;
            }
            let c = &self.clusters[self.asm[ai].main as usize];
            let depth = shore.depth_at(target.translation.x as f64, target.translation.z as f64);
            let Some(body) = self.world.bodies.get_mut(c.body) else {
                continue;
            };
            if depth as f32 > FLOAT_DEPTH {
                body.set_body_type(RigidBodyType::Dynamic, true);
                self.asm[ai].afloat = true;
                self.events.push(BodyEvent::Afloat { assembly: ai });
            } else {
                body.set_next_kinematic_position(target);
            }
        }

        // The water on every part.
        {
            let water = WaterView::new(shore);
            for ci in 0..self.clusters.len() {
                let c = &mut self.clusters[ci];
                if c.gone {
                    continue;
                }
                let Some(body) = self.world.bodies.get_mut(c.body) else {
                    continue;
                };
                if body.is_kinematic() {
                    continue;
                }
                let pose = *body.position();
                if c.anchored {
                    let mut wet = false;
                    for &p in &c.parts {
                        let ps = &mut self.parts[p as usize];
                        let pp = pose * ps.local;
                        let l = &mut self.load[p as usize];
                        let lm = &mut self.load_m[p as usize];
                        let centre = pp.translation;
                        let sub = part_forces(
                            &water,
                            &pp,
                            &ps.samples,
                            |_| Vector::ZERO,
                            false,
                            |f, at| {
                                *l += f;
                                *lm += (at - centre).cross(f);
                            },
                        );
                        ps.wet = sub > 0.0;
                        wet |= ps.wet;
                    }
                    c.check = wet;
                    continue;
                }
                if body.is_sleeping() {
                    // Asleep: wake when the water comes or moves.
                    let com = body.center_of_mass();
                    let wake = match water.at(com.x, com.z) {
                        Some(w) => match c.rest_level {
                            Some(level) => {
                                (w.surface - level).abs() > 0.03
                                    || w.velocity[0].hypot(w.velocity[1]) > 0.08
                            }
                            None => c.parts.iter().any(|&p| {
                                let ps = &self.parts[p as usize];
                                let pp = pose * ps.local;
                                w.surface > pp.translation.y - ps.half_height
                            }),
                        },
                        None => false,
                    };
                    if wake {
                        body.wake_up(true);
                        c.rest_level = None;
                    } else {
                        continue;
                    }
                }
                body.reset_forces(false);
                body.reset_torques(false);
                let multi = c.parts.len() > 1;
                let vel = (body.linvel(), body.angvel(), body.center_of_mass());
                let mut any_wet = false;
                for &p in &c.parts {
                    let ps = &mut self.parts[p as usize];
                    let pp = pose * ps.local;
                    let l = &mut self.load[p as usize];
                    let lm = &mut self.load_m[p as usize];
                    let centre = pp.translation;
                    let sub = part_forces(
                        &water,
                        &pp,
                        &ps.samples,
                        |q| vel.0 + vel.1.cross(q - vel.2),
                        true,
                        |f, at| {
                            body.add_force_at_point(f, at, true);
                            if multi {
                                *l += f;
                                *lm += (at - centre).cross(f);
                            }
                        },
                    );
                    let wet = sub > 0.0;
                    if wet && !ps.wet {
                        let v = vel.0 + vel.1.cross(pp.translation - vel.2);
                        if -v.y > SPLASH_SPEED {
                            splashes.push((pp.translation, -v.y, ps.size));
                        }
                    }
                    ps.wet = wet;
                    any_wet |= wet;
                }
                c.check = multi && any_wet;
            }
        }

        // Mooring ropes.
        for ai in 0..self.asm.len() {
            let Some(mut m) = self.asm[ai].mooring else {
                continue;
            };
            if !m.holding {
                continue;
            }
            let c = &self.clusters[self.asm[ai].main as usize];
            let Some(body) = self.world.bodies.get_mut(c.body) else {
                continue;
            };
            let at = body.position().transform_point(m.attach);
            let d = m.anchor - at;
            let len = d.length();
            m.tension = 0.0;
            if len > m.length {
                let dir = d / len;
                let rate = body.velocity_at_point(at).dot(-dir);
                let damping = 0.4 * (m.stiffness * self.asm[ai].mass).sqrt();
                m.tension = (m.stiffness * (len - m.length) + damping * rate).max(0.0);
                if m.tension > m.strength {
                    m.holding = false;
                    self.events.push(BodyEvent::Snapped { assembly: ai });
                } else {
                    body.add_force_at_point(dir * m.tension, at, true);
                }
            }
            self.asm[ai].mooring = Some(m);
        }
        let t_water = t0.elapsed();

        // Collide and move.
        if let Ok(mut v) = self.contacts.0.lock() {
            v.clear();
        }
        self.world.step_with_events(&(), &self.contacts);
        let t_rapier = t0.elapsed();

        // Contact forces: on parts as loads, on wall tiles as blows.
        let contacts = self
            .contacts
            .0
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default();
        let mut blows: HashMap<usize, f64> = HashMap::new();
        for (c1, c2, f) in contacts {
            for (h, force) in [(c1, -f), (c2, f)] {
                let Some(col) = self.world.colliders.get(h) else {
                    continue;
                };
                match untag(col.user_data) {
                    (TAG_PART, p) => {
                        self.load[p] += force;
                        let ci = self.parts[p].cluster as usize;
                        let c = &mut self.clusters[ci];
                        if c.anchored || c.parts.len() > 1 {
                            c.hit = true;
                        }
                    }
                    (TAG_TILE, cell) => {
                        let push = (force.x as f64).hypot(force.z as f64);
                        let e = blows.entry(cell).or_insert(0.0);
                        *e = e.max(push);
                    }
                    _ => {}
                }
            }
        }
        let mut breaches = Vec::new();
        for (cell, force) in blows {
            if let Some(e) = shore.hit(cell, force, dt) {
                breaches.push(e);
            }
        }

        // Bonds: every cluster that was hit this step, and every other
        // step the ones standing in the water, solved in parallel.
        let parity = (self.steps & 1) as usize;
        let jobs: Vec<usize> = (0..self.clusters.len())
            .filter(|&ci| {
                let c = &self.clusters[ci];
                !c.gone && (c.hit || (c.check && (ci & 1) == parity))
            })
            .collect();
        for c in &mut self.clusters {
            c.check = false;
            c.hit = false;
        }
        let results: Vec<(usize, Option<Network>, Vec<(u32, f32)>)> = {
            let me = &*self;
            jobs.par_iter()
                .map(|&ci| {
                    let (f, m) = me.cluster_loads(ci);
                    let c = &me.clusters[ci];
                    let built = if c.net.is_none() {
                        me.network_for(ci)
                    } else {
                        None
                    };
                    let u = match built.as_ref().or(c.net.as_ref()) {
                        Some(net) => me.utilisation(ci, net, &f, &m),
                        None => Vec::new(),
                    };
                    (ci, built, u)
                })
                .collect()
        };
        let solves = results.len();
        let mut worst = 0.0f32;
        for (ci, built, u) in results {
            if built.is_some() {
                self.clusters[ci].net = built;
            }
            let mut broke = false;
            for (k, u) in u {
                worst = worst.max(u);
                if u > 1.0 {
                    self.bonds[k as usize].alive = false;
                    broke = true;
                }
            }
            if broke {
                self.split(ci);
            }
        }
        self.steps += 1;

        // Out of the world.
        let (x0, x1, z0, z1) = (
            self.grid.x0 as f32 - 20.0,
            self.grid.x1() as f32 + 20.0,
            self.grid.z0 as f32 - 20.0,
            self.grid.z1() as f32 + 20.0,
        );
        for ci in 0..self.clusters.len() {
            let c = &self.clusters[ci];
            if c.gone || c.anchored {
                continue;
            }
            let Some(b) = self.world.bodies.get(c.body) else {
                continue;
            };
            let t = b.translation();
            if t.y < -40.0 || t.x < x0 || t.x > x1 || t.z < z0 || t.z > z1 {
                let body = c.body;
                for &p in &self.clusters[ci].parts.clone() {
                    self.parts[p as usize].lost = true;
                }
                self.world.remove_body(body);
                self.clusters[ci].gone = true;
            }
        }

        // Too much small debris: the oldest pieces go (they have drifted
        // off or sunk by then), which keeps the cost of a town coming
        // apart bounded.
        let small: Vec<usize> = (0..self.clusters.len())
            .filter(|&ci| {
                let c = &self.clusters[ci];
                !c.gone
                    && !c.anchored
                    && c.parts.len() <= DEBRIS_PARTS
                    && self.asm[c.asm as usize].main as usize != ci
            })
            .collect();
        if small.len() > MAX_DEBRIS {
            for &ci in &small[..small.len() - MAX_DEBRIS] {
                let body = self.clusters[ci].body;
                for &p in &self.clusters[ci].parts.clone() {
                    self.parts[p as usize].lost = true;
                }
                self.world.remove_body(body);
                self.clusters[ci].gone = true;
            }
        }

        // Floats that settle may sleep: remember the level they slept at.
        {
            let water = WaterView::new(shore);
            for c in self.clusters.iter_mut().filter(|c| !c.gone && !c.anchored) {
                if c.rest_level.is_some() {
                    continue;
                }
                if let Some(b) = self.world.bodies.get(c.body) {
                    if b.is_sleeping() {
                        let com = b.center_of_mass();
                        c.rest_level = Some(
                            water
                                .at(com.x, com.z)
                                .map_or(f32::NEG_INFINITY, |w| w.surface),
                        );
                    }
                }
            }
        }

        // Splashes.
        for (at, speed, size) in splashes {
            shore.water.splash(
                breakit_core::Vec3::new(at.x as f64, at.y as f64, at.z as f64),
                speed as f64,
                (size as f64 / 2.0).clamp(0.3, 2.0),
            );
            self.events.push(BodyEvent::Splash {
                at: at.to_array(),
                speed,
                size,
            });
        }

        self.update_damage();
        let t_end = t0.elapsed();
        let mut st = BodyStats {
            solves,
            worst,
            water_ms: t_water.as_secs_f32() * 1e3,
            rapier_ms: (t_rapier - t_water).as_secs_f32() * 1e3,
            bonds_ms: (t_end - t_rapier).as_secs_f32() * 1e3,
            total_ms: t_end.as_secs_f32() * 1e3,
            ..BodyStats::default()
        };
        for c in self.clusters.iter().filter(|c| !c.gone) {
            st.clusters += 1;
            if let Some(b) = self.world.bodies.get(c.body) {
                if b.is_dynamic() {
                    if b.is_sleeping() {
                        st.asleep += 1;
                    } else {
                        st.awake += 1;
                    }
                }
            }
        }
        st.parts = self.parts.iter().filter(|p| !p.lost).count();
        st.free_parts = self.parts.iter().filter(|p| p.free && !p.lost).count();
        self.stats = st;
        breaches
    }

    /// Splits cluster `ci` along its broken bonds.
    fn split(&mut self, ci: usize) {
        let parts = self.clusters[ci].parts.clone();
        let anchored = self.clusters[ci].anchored;
        let index: HashMap<u32, usize> = parts.iter().enumerate().map(|(k, &p)| (p, k)).collect();
        // Components over the bonds still holding.
        let mut comp = vec![usize::MAX; parts.len()];
        let mut comps: Vec<(Vec<u32>, bool, f32)> = Vec::new();
        for start in 0..parts.len() {
            if comp[start] != usize::MAX {
                continue;
            }
            let id = comps.len();
            let mut members = Vec::new();
            let mut grounded = false;
            let mut mass = 0.0;
            let mut stack = vec![start];
            comp[start] = id;
            while let Some(k) = stack.pop() {
                let p = parts[k];
                members.push(p);
                mass += self.parts[p as usize].mass;
                for &bk in &self.part_bonds[p as usize] {
                    let b = &self.bonds[bk as usize];
                    if !b.alive {
                        continue;
                    }
                    let other = if b.a == p { b.b } else { Some(b.a) };
                    let Some(other) = other else {
                        grounded = true;
                        continue;
                    };
                    if let Some(&ok) = index.get(&other) {
                        if comp[ok] == usize::MAX {
                            comp[ok] = id;
                            stack.push(ok);
                        }
                    }
                }
            }
            comps.push((members, grounded && anchored, mass));
        }
        if comps.len() == 1 && (comps[0].1 || !anchored) {
            return;
        }
        // What stays on the body: every grounded group of a standing
        // cluster, or the heaviest group.
        let mut keep: Vec<bool> = comps.iter().map(|c| c.1).collect();
        if !keep.iter().any(|&k| k) {
            let heaviest = (0..comps.len())
                .max_by(|&a, &b| comps[a].2.total_cmp(&comps[b].2))
                .expect("a cluster has parts");
            keep[heaviest] = true;
            if anchored {
                // Nothing holds it to the ground any more: it all comes
                // loose.
                self.clusters[ci].anchored = false;
                if let Some(b) = self.world.bodies.get_mut(self.clusters[ci].body) {
                    b.set_body_type(RigidBodyType::Dynamic, true);
                }
                let ai = self.clusters[ci].asm as usize;
                let at = self
                    .world
                    .bodies
                    .get(self.clusters[ci].body)
                    .map_or(Vector::ZERO, |b| b.center_of_mass());
                self.events.push(BodyEvent::Broke {
                    assembly: ai,
                    at: at.to_array(),
                    mass: comps[heaviest].2,
                });
                for &p in &comps[heaviest].0 {
                    self.parts[p as usize].free = true;
                }
            }
        }
        let (pose, linvel, angvel, com) = {
            let b = &self.world.bodies[self.clusters[ci].body];
            (*b.position(), b.linvel(), b.angvel(), b.center_of_mass())
        };
        let ai = self.clusters[ci].asm;
        let mut stay = Vec::new();
        for (k, (members, _, mass)) in comps.into_iter().enumerate() {
            if keep[k] {
                stay.extend(members);
                continue;
            }
            // A new body where the group is, moving as it moved.
            let mut centre = Vector::ZERO;
            for &p in &members {
                let ps = &self.parts[p as usize];
                centre += (pose * ps.local).translation * ps.mass;
            }
            centre /= mass.max(1e-6);
            let v = linvel + angvel.cross(centre - com);
            let body = RigidBodyBuilder::dynamic()
                .pose(pose)
                .linvel(v)
                .angvel(angvel)
                .soft_ccd_prediction(0.4)
                .build();
            let body = self.world.insert_body(body);
            let nc = self.clusters.len() as u32;
            for &p in &members {
                let ps = &mut self.parts[p as usize];
                ps.cluster = nc;
                ps.free = true;
                self.world
                    .colliders
                    .set_parent(ps.collider, Some(body), &mut self.world.bodies);
            }
            self.events.push(BodyEvent::Broke {
                assembly: ai as usize,
                at: centre.to_array(),
                mass,
            });
            self.clusters.push(Cluster {
                body,
                asm: ai,
                parts: members,
                anchored: false,
                version: 0,
                gone: false,
                check: false,
                hit: false,
                rest_level: None,
                net: None,
            });
        }
        let c = &mut self.clusters[ci];
        c.parts = stay;
        c.version += 1;
        c.net = None;
        if let Some(b) = self.world.bodies.get_mut(c.body) {
            b.wake_up(true);
        }
    }

    fn update_damage(&mut self) {
        let mut held = vec![0.0f32; self.asm.len()];
        let mut biggest = vec![0.0f32; self.asm.len()];
        for c in self.clusters.iter().filter(|c| !c.gone) {
            let m: f32 = c.parts.iter().map(|&p| self.parts[p as usize].mass).sum();
            let a = c.asm as usize;
            if c.anchored {
                held[a] += m;
            }
            biggest[a] = biggest[a].max(m);
        }
        for (ai, a) in self.asm.iter_mut().enumerate() {
            let standing = matches!(
                a.kind,
                AssemblyKind::Building | AssemblyKind::Pier | AssemblyKind::Prop
            );
            let kept = if standing { held[ai] } else { biggest[ai] };
            a.damage = (1.0 - kept / a.mass.max(1e-6)).clamp(0.0, 1.0);
            if standing && !a.collapsed && a.damage > 0.5 {
                a.collapsed = true;
                self.events.push(BodyEvent::Collapsed { assembly: ai });
            }
        }
    }
}

/// Horizontal area a part stands on, m².
fn footprint(s: &Shape) -> f32 {
    match *s {
        Shape::Box { half } => 4.0 * half[0] * half[2],
        Shape::Wedge { w, l, .. } => w * l,
        Shape::Hex { r, .. } => 2.598 * r * r,
    }
}

/// The collider of a part's shape, a little inside it.
fn part_collider(p: &Part) -> ColliderBuilder {
    match p.shape {
        Shape::Box { half } => ColliderBuilder::cuboid(
            (half[0] - SKIN).max(0.5 * half[0]),
            (half[1] - SKIN).max(0.5 * half[1]),
            (half[2] - SKIN).max(0.5 * half[2]),
        ),
        Shape::Wedge { w, h, l, apex } => {
            let (x0, x1, y0, y1, z) = (-0.5 * w, 0.5 * w, -0.5 * h, 0.5 * h, 0.5 * l);
            let pts: Vec<Vector> = [(x0, y0), (x1, y0), (apex, y1)]
                .iter()
                .flat_map(|&(x, y)| [Vector::new(x, y, -z), Vector::new(x, y, z)])
                .map(|v| v * (1.0 - SKIN / w.min(h).min(l).max(0.1)))
                .collect();
            ColliderBuilder::convex_hull(&pts)
                .unwrap_or_else(|| ColliderBuilder::cuboid(0.5 * w, 0.5 * h, 0.5 * l))
        }
        Shape::Hex { r, h } => {
            let r = (r - SKIN).max(0.5 * r);
            let y = (0.5 * h - SKIN).max(0.25 * h);
            let pts: Vec<Vector> = (0..6)
                .flat_map(|k| {
                    let a = k as f32 * std::f32::consts::TAU / 6.0;
                    [
                        Vector::new(r * a.cos(), -y, r * a.sin()),
                        Vector::new(r * a.cos(), y, r * a.sin()),
                    ]
                })
                .collect();
            ColliderBuilder::convex_hull(&pts).unwrap_or_else(|| ColliderBuilder::cylinder(y, r))
        }
    }
}
