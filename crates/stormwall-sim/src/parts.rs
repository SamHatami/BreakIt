//! Parts: the low-poly pieces everything breakable is made of.
//!
//! A building, a pier, a boat or a car is an [`Assembly`]: a list of
//! [`Part`]s placed in the assembly's own frame, with what each is made
//! of. Intact, the whole assembly moves (or stands) as one; the physics
//! (`bodies.rs`) holds neighbouring parts together with joints of the
//! strength their material gives and lets them go when the water, debris
//! or a collision loads a joint past it. A part let go is a rigid body of
//! its own that floats or sinks by its density.
//!
//! The renderer draws every part as its shape at its body's transform, so
//! intact and broken things are drawn the same way.

/// Shape of a part, in its own frame (centred on the origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A box with these half sizes, m.
    Box {
        /// Half sizes along x, y, z, m.
        half: [f32; 3],
    },
    /// A triangular prism along z: a roof half or a gable. The triangle
    /// has its base on y = −h/2 from x = −w/2 to x = w/2 and its apex at
    /// x = `apex` (−w/2 for a lean-to, 0 for a symmetric gable), y = h/2.
    Wedge {
        /// Width along x, m.
        w: f32,
        /// Height along y, m.
        h: f32,
        /// Length along z, m.
        l: f32,
        /// Apex x, m.
        apex: f32,
    },
    /// An upright hexagonal prism (posts, trunks, chimneys, masts).
    Hex {
        /// Radius, m.
        r: f32,
        /// Height, m.
        h: f32,
    },
}

impl Shape {
    /// Volume, m³.
    pub fn volume(&self) -> f32 {
        match *self {
            Shape::Box { half } => 8.0 * half[0] * half[1] * half[2],
            Shape::Wedge { w, h, l, .. } => 0.5 * w * h * l,
            Shape::Hex { r, h } => 2.598 * r * r * h,
        }
    }
}

/// What a part is made of: sets its density, how strongly it is held to
/// its neighbours, and how it looks when it breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stuff {
    /// Sawn timber: floats.
    Timber,
    /// Brick or stone masonry.
    Masonry,
    /// Concrete.
    Concrete,
    /// Roof tiles on battens.
    Roof,
    /// Glass (windows): breaks first.
    Glass,
    /// Steel (vehicle bodies, cranes, boats' hulls are timber).
    Steel,
    /// Leaves and foliage: light, no strength.
    Foliage,
}

impl Stuff {
    /// Bulk density of the part as modelled (a solid box standing for a
    /// hollow wall or a car body), kg/m³.
    pub fn density(self) -> f32 {
        match self {
            Stuff::Timber => 480.0,
            Stuff::Masonry => 1900.0,
            Stuff::Concrete => 2400.0,
            // A solid wedge stands for tiles on battens over an attic.
            Stuff::Roof => 150.0,
            Stuff::Glass => 2500.0,
            // A car's body box is mostly air.
            Stuff::Steel => 350.0,
            Stuff::Foliage => 120.0,
        }
    }

    /// Strength of a joint to a neighbour, N per m² of shared contact.
    pub fn bond(self) -> f32 {
        match self {
            Stuff::Timber => 6.0e4,
            Stuff::Masonry => 9.0e4,
            Stuff::Concrete => 4.0e5,
            Stuff::Roof => 2.5e4,
            Stuff::Glass => 6.0e3,
            Stuff::Steel => 3.0e5,
            Stuff::Foliage => 2.0e3,
        }
    }
}

/// One part of an assembly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// Its shape.
    pub shape: Shape,
    /// Position in the assembly frame, m.
    pub pos: [f32; 3],
    /// Rotation about y in the assembly frame, rad (parts only turn about
    /// y; a roof slope is a wedge, not a tilted box).
    pub yaw: f32,
    /// What it is made of.
    pub stuff: Stuff,
    /// Colour, sRGB `0xRRGGBB`.
    pub colour: u32,
    /// Emissive at night (lit windows, lamps).
    pub glow: bool,
}

/// What kind of thing an assembly is (for the physics' defaults and the
/// report).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssemblyKind {
    /// A building; stands on the ground until it breaks.
    Building,
    /// A pier or jetty; stands on piles.
    Pier,
    /// A boat; floats and is moored.
    Boat,
    /// A car or truck; drives until the water lifts it.
    Vehicle,
    /// A tree, lamp or other prop.
    Prop,
}

/// A thing made of parts, placed in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    /// What it is.
    pub kind: AssemblyKind,
    /// Origin of its frame (ground level under its centre for things that
    /// stand), absolute, m.
    pub origin: [f32; 3],
    /// Turn about y, rad.
    pub yaw: f32,
    /// Its parts.
    pub parts: Vec<Part>,
}
