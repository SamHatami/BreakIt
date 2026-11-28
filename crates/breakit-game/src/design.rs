//! The player's design: nodes, beams, supports and loads, in game terms.
//!
//! This module has no rendering or input code, so it can be unit tested
//! headless. [`Design::to_structure`] is the single place where the game
//! hands a structure to `breakit-core`.

use std::sync::OnceLock;

use bevy::math::Vec3;
use bevy::prelude::Resource;
use breakit_core::{Material, NodeLoad, Section, Structure, Support};
use breakit_parts::{auto_joint, Catalog, JointSpec, MemberChoice};
use breakit_render::breakit_mesh::{MaterialKind, MemberStyle, Profile};
use breakit_scenario::{Bill, CostModel, JointClass};

pub use crate::build::kit::{Bar, Role, Shape};

/// The parts catalog shipped with the game (`breakit-parts`).
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(Catalog::standard)
}

/// Half the span of B-01's road bridge, m: its bearings are at x = +-this.
pub const ROAD_BRIDGE_HALF_SPAN: f32 = 15.0;
/// Height of the towers of B-01's sample suspension bridge above the
/// road, m.
pub const SUSPENSION_TOWER: f32 = 7.5;
/// Distance of B-01's cable anchor blocks from the middle of the span, m.
pub const SUSPENSION_ANCHOR: f32 = 20.0;

/// The kinds of road bridge B-01's sample designs show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeStyle {
    /// A truss on each side of the road, the deck between their bottoms.
    Through,
    /// A truss under each side of the road, the deck on their tops.
    Deck,
    /// Girders hung from two main cables over towers on the banks.
    Suspension,
}

/// What a beam is built from: a material, grade and real cross-section
/// from the parts catalog. The joints inside the choice are the ones last
/// picked; a beam's actual joints come from [`Design::joints`], which fills
/// in automatic ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeamKind(pub MemberChoice);

impl Default for BeamKind {
    /// Medium steel tube, CHS 114.3x5 S355.
    fn default() -> Self {
        BeamKind::part("steel-tube-m")
    }
}

impl BeamKind {
    /// A catalog part by id. Panics on an unknown id (a bug in game code).
    pub fn part(id: &str) -> Self {
        BeamKind(
            catalog()
                .part(id)
                .unwrap_or_else(|| panic!("no part {id} in the catalog"))
                .choice,
        )
    }

    /// Same material and section (joints are not compared).
    pub fn same_section(self, other: BeamKind) -> bool {
        self.0.material == other.0.material && self.0.profile == other.0.profile
    }

    pub fn material(self) -> Material {
        self.0.material.material()
    }

    /// The cross-section, the one description both the solver's section
    /// properties and the drawn mesh come from.
    pub fn profile(self) -> Profile {
        self.0.profile.profile()
    }

    pub fn section(self) -> Section {
        self.0.profile.section()
    }

    pub fn material_kind(self) -> breakit_core::MaterialKind {
        self.0.material.kind()
    }

    /// How the renderer draws this kind of beam.
    pub fn style(self) -> MemberStyle {
        MemberStyle {
            profile: self.profile(),
            kind: MaterialKind::from_material(&self.material()),
        }
    }

    /// The catalog part's name, or "custom member".
    pub fn label(self) -> &'static str {
        catalog()
            .part_of(&self.0)
            .map(|p| p.name.as_str())
            .unwrap_or("custom member")
    }

    /// Standard size and grade, e.g. "IPE 200 S355".
    pub fn designation(self) -> String {
        catalog().designation(&self.0)
    }

    /// Mass per metre of member, kg/m.
    pub fn mass_per_metre(self) -> f32 {
        (self.section().area * self.material().density) as f32
    }

    /// Price per metre of member under a scenario cost model (joints not
    /// included).
    pub fn cost_per_metre(self, costs: &CostModel) -> f32 {
        self.mass_per_metre() * costs.price_per_kg(self.material().kind.into()) as f32
    }
}

/// One standard size down the same family (diagonals, bracing), or the
/// same member when there is nothing smaller.
pub fn lighter(k: BeamKind) -> BeamKind {
    match catalog().family_of(&k.0) {
        Some((f, size, grade)) => {
            let mut c = f.choice(size.saturating_sub(1), grade);
            c.joints = k.0.joints;
            BeamKind(c)
        }
        None => k,
    }
}

/// The scenario cost model's name for a joint type.
pub fn joint_class(j: JointSpec) -> JointClass {
    match j {
        JointSpec::Rigid => JointClass::Rigid,
        JointSpec::Pinned => JointClass::Pinned,
        JointSpec::Bolted => JointClass::Bolted,
        JointSpec::Welded => JointClass::Welded,
        JointSpec::Monolithic => JointClass::Monolithic,
        JointSpec::Dowelled => JointClass::Dowelled,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub a: usize,
    pub b: usize,
    pub kind: BeamKind,
    /// Joint the player set at end a and end b; `None` adapts to the
    /// material and to what meets it at the node ([`auto_joint`]).
    pub joints: [Option<JointSpec>; 2],
    /// The placed part this member belongs to (see [`Design::add_part`]);
    /// 0 for a member added on its own.
    pub part: u32,
    /// What it does in its part, which picks its section.
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportKind {
    /// All six degrees of freedom fixed.
    Fixed,
    /// Translations fixed, rotations free.
    Pinned,
}

/// Point load on each of the starter bridge's three middle bottom nodes, N.
pub const STARTER_LOAD: f32 = 100_000.0;

/// Load steps the F key cycles through, N (downward).
pub const LOAD_STEPS: [f32; 5] = [0.0, 10_000.0, 50_000.0, 100_000.0, 200_000.0];

/// The structure the player is building. Node and beam indices map one to
/// one onto `Structure` nodes and members.
#[derive(Resource, Clone, Debug, Default)]
pub struct Design {
    pub nodes: Vec<Vec3>,
    pub beams: Vec<Beam>,
    /// Support per node, if any.
    pub supports: Vec<Option<SupportKind>>,
    /// Applied point load per node, in newtons (world frame).
    pub loads: Vec<Vec3>,
    /// Nodes the scenario placed (payload points). They can't be
    /// moved, deleted or have their support changed.
    pub locked: Vec<bool>,
    /// The sheet's foundations: a node placed on one gets its support.
    pub anchors: Vec<(Vec3, SupportKind)>,
    /// What each placed part is, by part id (ids from 1).
    pub parts: Vec<(u32, Shape)>,
    /// Bumped on every edit so systems can react to changes cheaply.
    pub revision: u64,
}

impl Design {
    /// A small starter truss so a new session has something to look at.
    pub fn starter_bridge() -> Self {
        let mut d = Design::default();
        d.place_road_bridge(BeamKind::part("steel-tube-l"));
        for z in [-2.25, 2.25] {
            for x in [-3.0, 0.0, 3.0] {
                if let Some(n) = d.node_at(Vec3::new(x, 0.0, z), 1e-3) {
                    d.loads[n] = Vec3::new(0.0, -STARTER_LOAD, 0.0);
                }
            }
        }
        d
    }

    /// B-01's road bridge from the kit, as a player builds it: a truss on
    /// each side of the 3.6 m road from bank to bank (30 m between the
    /// bearings, z = -2.25 and 2.25) and a road deck between them. Main
    /// members are `kind`, diagonals and bracing a lighter size of it.
    pub fn place_road_bridge(&mut self, kind: BeamKind) {
        self.place_bridge(BridgeStyle::Through, kind);
    }

    /// One of B-01's bridges from the kit, placed the way a player would:
    /// see [`BridgeStyle`]. Main members are `kind`, diagonals and bracing
    /// a lighter size of it, cables steel cable and tie rods.
    pub fn place_bridge(&mut self, style: BridgeStyle, kind: BeamKind) {
        use crate::build::kit::{bars, bars_on, deck};
        let pick = |r: Role| match r {
            Role::Main => kind,
            Role::Light => lighter(kind),
            Role::Tie => BeamKind::part("steel-rod"),
            Role::MainCable => BeamKind::part("steel-cable"),
        };
        let h = ROAD_BRIDGE_HALF_SPAN;
        let side_shape = match style {
            BridgeStyle::Through => Shape::Truss,
            BridgeStyle::Deck => Shape::TrussBelow,
            BridgeStyle::Suspension => Shape::Girder,
        };
        let mut sides = Vec::new();
        for z in [-2.25, 2.25] {
            let b = bars(side_shape, Vec3::new(-h, 0.0, z), Vec3::new(h, 0.0, z));
            if let Some(id) = self.add_part(side_shape, &b, pick) {
                sides.push(id);
            }
        }
        if let [a, b] = sides[..] {
            let bars = deck(&self.part_points(a), &self.part_points(b));
            self.add_part(Shape::Deck, &bars, pick);
        }
        if style == BridgeStyle::Suspension {
            let top = SUSPENSION_TOWER;
            for z in [-2.25, 2.25] {
                for x in [-h, h] {
                    let tower = bars(Shape::Pier, Vec3::new(x, 0.0, z), Vec3::new(x, top, z));
                    self.add_part(Shape::Pier, &tower, pick);
                    // Back to the cable anchor on the bank.
                    let stay = bars(
                        Shape::Cable,
                        Vec3::new(x, top, z),
                        Vec3::new(x.signum() * SUSPENSION_ANCHOR, 0.0, z),
                    );
                    self.add_part(Shape::Cable, &stay, |_| BeamKind::part("steel-cable"));
                }
                let (a, b) = (Vec3::new(-h, top, z), Vec3::new(h, top, z));
                let cable = bars_on(Shape::MainCable, a, b, &self.nodes);
                self.add_part(Shape::MainCable, &cable, pick);
            }
            // A portal beam across the tower tops, above the headroom.
            for x in [-h, h] {
                let portal = bars(
                    Shape::Girder,
                    Vec3::new(x, top, -2.25),
                    Vec3::new(x, top, 2.25),
                );
                self.add_part(Shape::Girder, &portal, pick);
            }
        }
        for (i, sup) in self.supports.iter_mut().enumerate() {
            let p = self.nodes[i];
            let seat = (p.x.abs() - h).abs() < 1e-3
                || (style == BridgeStyle::Suspension
                    && (p.x.abs() - SUSPENSION_ANCHOR).abs() < 1e-3);
            if sup.is_none() && p.y.abs() < 1e-3 && seat {
                *sup = Some(SupportKind::Pinned);
            }
        }
    }

    fn touch(&mut self) {
        self.revision += 1;
    }

    /// Adds a node, or returns the existing one at (nearly) the same spot.
    pub fn add_node(&mut self, p: Vec3) -> usize {
        if let Some(i) = self.node_at(p, 1e-3) {
            return i;
        }
        self.nodes.push(p);
        let anchor = self.anchors.iter().find(|(a, _)| a.distance(p) <= 0.05);
        self.supports.push(anchor.map(|(_, k)| *k));
        self.loads.push(Vec3::ZERO);
        self.locked.push(false);
        self.touch();
        self.nodes.len() - 1
    }

    /// Adds a node the player can't move or delete, with an optional
    /// support.
    pub fn add_locked_node(&mut self, p: Vec3, support: Option<SupportKind>) -> usize {
        let i = self.add_node(p);
        self.locked[i] = true;
        self.supports[i] = support;
        i
    }

    pub fn is_locked(&self, node: usize) -> bool {
        self.locked.get(node).copied().unwrap_or(false)
    }

    pub fn node_at(&self, p: Vec3, tol: f32) -> Option<usize> {
        self.nodes.iter().position(|n| n.distance(p) <= tol)
    }

    /// Adds a beam between two distinct nodes. Returns `None` for a
    /// zero-length or duplicate beam.
    pub fn add_beam(&mut self, a: usize, b: usize, kind: BeamKind) -> Option<usize> {
        if a == b || a >= self.nodes.len() || b >= self.nodes.len() {
            return None;
        }
        if self
            .beams
            .iter()
            .any(|m| (m.a == a && m.b == b) || (m.a == b && m.b == a))
        {
            return None;
        }
        self.beams.push(Beam {
            a,
            b,
            kind,
            joints: [None; 2],
            part: 0,
            role: Role::Main,
        });
        self.touch();
        Some(self.beams.len() - 1)
    }

    /// Places a part: its bars become members, their ends nodes (joining
    /// any node already there, so parts connect where they meet). `kind`
    /// picks each member's section from its role. Returns the new part's
    /// id, or `None` if every bar was already there.
    pub fn add_part(
        &mut self,
        shape: Shape,
        bars: &[Bar],
        kind: impl Fn(Role) -> BeamKind,
    ) -> Option<u32> {
        let id = self.parts.iter().map(|p| p.0).max().unwrap_or(0) + 1;
        let mut added = false;
        for bar in bars {
            let (a, b) = (self.add_node(bar.a), self.add_node(bar.b));
            if let Some(m) = self.add_beam(a, b, kind(bar.role)) {
                self.beams[m].part = id;
                self.beams[m].role = bar.role;
                added = true;
            }
        }
        // Nodes made for bars that were all duplicates stay only if
        // something uses them.
        self.drop_loose_nodes();
        if !added {
            return None;
        }
        self.parts.push((id, shape));
        self.touch();
        Some(id)
    }

    /// What part `id` is.
    pub fn shape_of(&self, id: u32) -> Option<Shape> {
        self.parts.iter().find(|p| p.0 == id).map(|p| p.1)
    }

    /// The members of part `id` (none for 0).
    pub fn part_beams(&self, id: u32) -> Vec<usize> {
        if id == 0 {
            return Vec::new();
        }
        (0..self.beams.len())
            .filter(|&i| self.beams[i].part == id)
            .collect()
    }

    /// The members selected with `beam`: its whole part, or just itself.
    pub fn with_part(&self, beam: usize) -> Vec<usize> {
        match self.beams.get(beam) {
            Some(b) if b.part != 0 => self.part_beams(b.part),
            Some(_) => vec![beam],
            None => Vec::new(),
        }
    }

    /// The connection points of part `id`.
    pub fn part_points(&self, id: u32) -> Vec<Vec3> {
        let mut out: Vec<Vec3> = Vec::new();
        for i in self.part_beams(id) {
            for n in [self.beams[i].a, self.beams[i].b] {
                let p = self.nodes[n];
                if !out.iter().any(|q| q.distance(p) < 1e-4) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Removes the members of `beam`'s part (or just `beam`), and the
    /// connections nothing else uses.
    pub fn remove_part_of(&mut self, beam: usize) {
        let mut gone = self.with_part(beam);
        if gone.is_empty() {
            return;
        }
        let id = self.beams[beam].part;
        gone.sort_unstable();
        for &i in gone.iter().rev() {
            self.beams.remove(i);
        }
        self.parts.retain(|p| p.0 != id || id == 0);
        self.drop_loose_nodes();
        self.touch();
    }

    /// Removes nodes no member uses, except the sheet's locked ones and
    /// loaded ones.
    fn drop_loose_nodes(&mut self) {
        let mut used = vec![false; self.nodes.len()];
        for b in &self.beams {
            used[b.a] = true;
            used[b.b] = true;
        }
        for i in (0..self.nodes.len()).rev() {
            if !used[i] && !self.locked[i] && self.loads[i] == Vec3::ZERO {
                self.remove_node(i);
            }
        }
    }

    /// Sets the section of `beam`'s whole part from one choice: main
    /// members and main cables get `kind`, light ones a lighter size of
    /// it, ties (hangers, stays) keep theirs.
    pub fn set_part_kind(&mut self, beam: usize, kind: BeamKind) {
        for i in self.with_part(beam) {
            let k = match self.beams[i].role {
                Role::Main | Role::MainCable => kind,
                Role::Light if self.beams[i].part != 0 => lighter(kind),
                Role::Light => kind,
                Role::Tie => continue,
            };
            self.set_beam_kind(i, k);
        }
    }

    pub fn set_support(&mut self, node: usize, s: Option<SupportKind>) {
        self.supports[node] = s;
        self.touch();
    }

    /// Cycles a node's support: none, pinned, fixed, none. Locked nodes keep
    /// theirs.
    pub fn cycle_support(&mut self, node: usize) {
        if self.is_locked(node) {
            return;
        }
        let next = match self.supports[node] {
            None => Some(SupportKind::Pinned),
            Some(SupportKind::Pinned) => Some(SupportKind::Fixed),
            Some(SupportKind::Fixed) => None,
        };
        self.set_support(node, next);
    }

    /// Cycles a node's downward load through [`LOAD_STEPS`].
    pub fn cycle_load(&mut self, node: usize) {
        const STEPS: [f32; 5] = LOAD_STEPS;
        let cur = -self.loads[node].y;
        let i = STEPS
            .iter()
            .position(|&s| (s - cur).abs() < 1.0)
            .unwrap_or(0);
        self.loads[node] = Vec3::new(0.0, -STEPS[(i + 1) % STEPS.len()], 0.0);
        self.touch();
    }

    /// Removes a node and every beam touching it, keeping indices dense.
    /// Returns false, and changes nothing, for a locked node.
    pub fn remove_node(&mut self, node: usize) -> bool {
        if self.is_locked(node) || node >= self.nodes.len() {
            return false;
        }
        self.nodes.remove(node);
        self.supports.remove(node);
        self.loads.remove(node);
        self.locked.remove(node);
        self.beams.retain(|m| m.a != node && m.b != node);
        for m in &mut self.beams {
            if m.a > node {
                m.a -= 1;
            }
            if m.b > node {
                m.b -= 1;
            }
        }
        self.touch();
        true
    }

    pub fn set_beam_kind(&mut self, beam: usize, kind: BeamKind) {
        if let Some(b) = self.beams.get_mut(beam) {
            if b.kind != kind {
                b.kind = kind;
                // A joint set by hand that the new material can't have goes
                // back to automatic.
                let allowed = catalog().joints_for(&kind.0);
                for j in &mut b.joints {
                    if j.is_some_and(|j| !allowed.contains(&j)) {
                        *j = None;
                    }
                }
                self.touch();
            }
        }
    }

    /// Sets the joint at one end (0 = a, 1 = b); `None` makes it automatic.
    pub fn set_joint(&mut self, beam: usize, end: usize, j: Option<JointSpec>) {
        if let Some(b) = self.beams.get_mut(beam) {
            if b.joints[end] != j {
                b.joints[end] = j;
                self.touch();
            }
        }
    }

    /// The joints a beam actually has, automatic ends filled in from its
    /// material and the other members at each node.
    pub fn joints(&self, beam: usize) -> [JointSpec; 2] {
        let m = &self.beams[beam];
        let allowed = catalog().joints_for(&m.kind.0);
        let auto = |node: usize| {
            let others: Vec<_> = self
                .beams
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != beam && (o.a == node || o.b == node))
                .map(|(_, o)| o.kind.material_kind())
                .collect();
            auto_joint(&m.kind.0, &others, &allowed)
        };
        [
            m.joints[0].unwrap_or_else(|| auto(m.a)),
            m.joints[1].unwrap_or_else(|| auto(m.b)),
        ]
    }

    /// The full member choice of a beam, with its actual joints.
    pub fn member(&self, beam: usize) -> MemberChoice {
        MemberChoice {
            joints: self.joints(beam),
            ..self.beams[beam].kind.0
        }
    }

    /// Bill of materials and joints under a scenario cost model.
    pub fn bill(&self, s: &Structure, costs: &CostModel) -> Bill {
        let ends: Vec<[JointClass; 2]> = (0..self.beams.len())
            .map(|i| self.joints(i).map(joint_class))
            .collect();
        costs.estimate_with_joints(s, &ends)
    }

    pub fn beam_length(&self, beam: usize) -> f32 {
        let m = &self.beams[beam];
        self.nodes[m.a].distance(self.nodes[m.b])
    }

    pub fn total_length(&self) -> f32 {
        self.beams
            .iter()
            .map(|m| self.nodes[m.a].distance(self.nodes[m.b]))
            .sum()
    }

    /// Converts the design to a core `Structure`. Node `i` and beam `j` map
    /// to node `i` and member `j`.
    pub fn to_structure(&self) -> Structure {
        let mut s = Structure::new();
        for &p in &self.nodes {
            s.add_node(to_core(p));
        }
        for i in 0..self.beams.len() {
            let m = &self.beams[i];
            let r = self.member(i).resolve(self.beam_length(i) as f64);
            let id = s.add_member(m.a, m.b, r.material, r.section);
            s.set_ends(id, r.joints[0], r.joints[1]);
        }
        for (i, sup) in self.supports.iter().enumerate() {
            match sup {
                Some(SupportKind::Fixed) => s.add_support(Support::fixed(i)),
                Some(SupportKind::Pinned) => s.add_support(Support::pinned(i)),
                None => {}
            }
        }
        s
    }

    /// Player-applied point loads as core loads.
    pub fn node_loads(&self) -> Vec<NodeLoad> {
        self.loads
            .iter()
            .enumerate()
            .filter(|(_, f)| **f != Vec3::ZERO)
            .map(|(i, f)| NodeLoad::force(i, to_core(*f)))
            .collect()
    }
}

pub fn to_core(v: Vec3) -> breakit_core::Vec3 {
    breakit_core::Vec3::new(v.x as f64, v.y as f64, v.z as f64)
}

pub fn from_core(v: breakit_core::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use breakit_core::solve_static;

    #[test]
    fn starter_bridge_maps_one_to_one_and_solves() {
        let d = Design::starter_bridge();
        let s = d.to_structure();
        assert_eq!(s.nodes.len(), d.nodes.len());
        assert_eq!(s.members.len(), d.beams.len());
        assert_eq!(s.supports.len(), 4);
        let r = solve_static(&s, &d.node_loads()).expect("starter bridge is stable");
        assert_eq!(r.member_forces.len(), d.beams.len());
        // Midspan sags under the load.
        let mid = 5;
        assert!(r.displacements[mid].y < 0.0);
    }

    #[test]
    fn parts_join_where_they_meet_and_come_out_whole() {
        let mut d = Design::default();
        d.place_road_bridge(BeamKind::part("steel-tube-m"));
        // Two trusses of 39 members and a deck of 11 cross girders and 10
        // braces, sharing the trusses' bottom connections.
        assert_eq!(d.parts.len(), 3);
        assert_eq!(d.beams.len(), 2 * 39 + 21);
        assert_eq!(d.nodes.len(), 2 * 21);
        let deck = d.beams.iter().position(|b| b.part == 3).unwrap();
        assert_eq!(d.with_part(deck).len(), 21);
        // Diagonals are lighter than chords.
        let truss = d.part_beams(1);
        let light = truss
            .iter()
            .find(|&&i| d.beams[i].role == Role::Light)
            .unwrap();
        assert!(d.beams[*light].kind.mass_per_metre() < d.beams[truss[0]].kind.mass_per_metre());
        // Changing the part changes all of it, keeping the web lighter.
        d.set_part_kind(truss[0], BeamKind::part("steel-tube-l"));
        let large = BeamKind::part("steel-tube-l");
        for i in d.part_beams(1) {
            let b = d.beams[i];
            assert_eq!(b.kind == large, b.role == Role::Main);
        }
        // Removing the deck leaves the trusses and their connections.
        d.remove_part_of(deck);
        assert_eq!((d.beams.len(), d.nodes.len(), d.parts.len()), (78, 42, 2));
        // Removing a truss takes its connections with it.
        d.remove_part_of(0);
        assert_eq!((d.beams.len(), d.nodes.len()), (39, 21));
        // Placing the same part twice adds nothing.
        let bars = crate::build::kit::bars(
            Shape::Truss,
            Vec3::new(-ROAD_BRIDGE_HALF_SPAN, 0.0, 2.25),
            Vec3::new(ROAD_BRIDGE_HALF_SPAN, 0.0, 2.25),
        );
        assert!(d
            .add_part(Shape::Truss, &bars, |_| BeamKind::default())
            .is_none());
        assert_eq!(d.nodes.len(), 21);
    }

    #[test]
    fn duplicate_nodes_and_beams_are_rejected() {
        let mut d = Design::default();
        let a = d.add_node(Vec3::ZERO);
        let b = d.add_node(Vec3::X);
        assert_eq!(d.add_node(Vec3::ZERO), a);
        assert!(d.add_beam(a, b, BeamKind::part("steel-tube-m")).is_some());
        assert!(d.add_beam(b, a, BeamKind::part("steel-tube-m")).is_none());
        assert!(d.add_beam(a, a, BeamKind::part("steel-tube-m")).is_none());
    }

    #[test]
    fn locked_nodes_survive_delete_and_keep_their_support() {
        let mut d = Design::default();
        let a = d.add_locked_node(Vec3::ZERO, Some(SupportKind::Pinned));
        let b = d.add_node(Vec3::X);
        d.add_beam(a, b, BeamKind::part("steel-tube-m"));
        assert!(!d.remove_node(a));
        d.cycle_support(a);
        assert_eq!(d.supports[a], Some(SupportKind::Pinned));
        assert!(d.remove_node(b));
        assert_eq!(d.nodes.len(), 1);
        assert!(d.beams.is_empty());
    }

    #[test]
    fn member_mass_and_price_per_metre() {
        let steel = BeamKind::part("steel-tube-m");
        // CHS 114.3x5: 13.5 kg/m in the steel tables.
        assert!((steel.mass_per_metre() - 13.5).abs() < 0.1);
        let costs = breakit_scenario::CostModel::default();
        assert!(
            BeamKind::part("timber-joist").cost_per_metre(&costs) < steel.cost_per_metre(&costs)
        );
    }

    #[test]
    fn removing_a_node_reindexes_beams() {
        let mut d = Design::default();
        let a = d.add_node(Vec3::ZERO);
        let b = d.add_node(Vec3::X);
        let c = d.add_node(Vec3::Y);
        d.add_beam(a, b, BeamKind::part("steel-tube-m"));
        d.add_beam(b, c, BeamKind::part("timber-joist"));
        d.add_beam(a, c, BeamKind::part("steel-tube-m"));
        d.remove_node(a);
        assert_eq!(d.nodes.len(), 2);
        assert_eq!(d.beams.len(), 1);
        assert_eq!((d.beams[0].a, d.beams[0].b), (0, 1));
        assert_eq!(d.beams[0].kind, BeamKind::part("timber-joist"));
    }

    #[test]
    fn load_cycles_back_to_zero() {
        let mut d = Design::default();
        let a = d.add_node(Vec3::ZERO);
        for _ in 0..LOAD_STEPS.len() {
            d.cycle_load(a);
        }
        assert_eq!(d.loads[a], Vec3::ZERO);
    }

    #[test]
    fn joints_adapt_to_what_meets_at_the_node_unless_set() {
        use breakit_parts::JointSpec::*;
        let mut d = Design::default();
        let a = d.add_node(Vec3::ZERO);
        let b = d.add_node(Vec3::X);
        let c = d.add_node(Vec3::new(1.0, 1.0, 0.0));
        let steel = d.add_beam(a, b, BeamKind::part("steel-tube-m")).unwrap();
        assert_eq!(d.joints(steel), [Bolted, Bolted]);
        let timber = d.add_beam(b, c, BeamKind::part("timber-joist")).unwrap();
        // Timber meets steel at b: bolted there, dowelled at its free end.
        assert_eq!(d.joints(timber), [Bolted, Dowelled]);
        d.set_joint(steel, 0, Some(Welded));
        assert_eq!(d.joints(steel), [Welded, Bolted]);
        // A hand-set joint the new material can't have goes back to auto.
        d.set_joint(timber, 1, Some(Dowelled));
        d.set_beam_kind(timber, BeamKind::part("steel-tube-s"));
        assert_eq!(d.beams[timber].joints, [None, None]);
        assert_eq!(d.joints(timber), [Bolted, Bolted]);
    }

    #[test]
    fn structure_gets_real_sections_and_joints() {
        let mut d = Design::default();
        let a = d.add_locked_node(Vec3::ZERO, Some(SupportKind::Fixed));
        let b = d.add_node(Vec3::new(4.0, 0.0, 0.0));
        let ipe = BeamKind::part("steel-ibeam-m");
        let m = d.add_beam(a, b, ipe).unwrap();
        d.set_joint(m, 0, Some(breakit_parts::JointSpec::Pinned));
        let s = d.to_structure();
        // IPE 200: A = 28.5 cm^2, Iy = 1943 cm^4 (strong axis is the
        // solver's iz, deflection in local y = up).
        assert!((s.members[0].section.area - 28.5e-4).abs() < 1.5e-4);
        assert!((s.members[0].section.iz - 1943e-8).abs() < 100e-8);
        let [pin, bolt] = &s.members[0].ends;
        assert_eq!(pin.stiffness, [0.0, 0.0]);
        assert!(bolt.stiffness[0] > 0.0 && bolt.stiffness[0].is_finite());
        let costs = CostModel::default();
        let bill = d.bill(&s, &costs);
        assert_eq!(bill.joints, costs.joints.pinned + costs.joints.bolted);
    }
}
