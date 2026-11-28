//! The kit: builds every thing in the town out of [`Part`]s.
//!
//! Each builder returns an [`Assembly`] in the thing's own frame: y up,
//! local +z its front (a building's street side, a vehicle's nose, the way
//! a pier runs), the origin on the ground under its middle (a building's
//! floor level, a boat's waterline, a pier's landward end at deck level).
//! Buildings are made from the pieces they would break into: a foundation,
//! one wall panel per bay and storey, window panes, a door, roof halves,
//! gables and a chimney.
//!
//! How the shapes are meant (the renderer and the physics agree on this):
//! a [`Shape::Hex`] has corners on its local ±x axis and flat faces to ±z;
//! a `Hex` of [`Stuff::Roof`] or [`Stuff::Foliage`] is drawn as a cone on
//! the same base (spires, parasols, pine tiers), and a `Box` of
//! `Foliage` as a faceted blob inside the box (tree crowns, hedges).

use std::f32::consts::FRAC_PI_2;

use crate::parts::{Assembly, AssemblyKind, Part, Shape, Stuff};
use crate::town::{Building, BuildingKind, Pier, Prop, PropKind, Vehicle, VehicleKind};

/// Wall colours, sRGB.
pub const WALLS: [u32; 10] = [
    0xF2D9A0, 0xE9B56A, 0xE59A7C, 0xC9D8DF, 0xA9C8B0, 0xF4EFE2, 0xE7C5B0, 0xD7A75C, 0x9DB7CF,
    0xD98B6A,
];
/// Roof colours, sRGB.
pub const ROOFS: [u32; 6] = [0xB94A3A, 0x9A4B38, 0x4E6E8E, 0x5B6068, 0xC0603C, 0x3F566B];
/// Timber shed colours, sRGB.
pub const SHEDS: [u32; 6] = [0xB5443A, 0x4F7391, 0xD9B26A, 0x7C8B8F, 0xF1EDE2, 0x7A9A6A];
/// Door colours, sRGB.
pub const DOORS: [u32; 4] = [0x6B4A2E, 0x2F5D7C, 0xA83A32, 0x3E6B4A];
/// Awning, parasol and hut colours, sRGB.
pub const BRIGHTS: [u32; 5] = [0xD64B3F, 0x3D7FB5, 0xE8A93A, 0x3F9B77, 0xE0719A];
/// Car, truck and boat colours, sRGB.
pub const PAINTS: [u32; 8] = [
    0xD9453A, 0x3B78B8, 0xF2C230, 0xF4F4F0, 0x3F9B77, 0x7A7F87, 0xE88A3A, 0x2C3E50,
];
/// Broad-leaved crowns, sRGB.
pub const LEAVES: [u32; 4] = [0x5FA34A, 0x4E9440, 0x79B356, 0xB9C24A];
/// Conifers, sRGB.
pub const NEEDLES: [u32; 4] = [0x2F6B45, 0x3A7A4C, 0x2A5E44, 0x44804A];

const TRIM: u32 = 0xF7F4EC;
const GLASS: u32 = 0x8FBBD0;
const LIT: u32 = 0xFFE9A8;
const BRICK: u32 = 0xA5583F;
const STONE: u32 = 0x9A958C;
const PAVING: u32 = 0xBDB8AC;
const BARK: u32 = 0x7A5536;
const PLANK: u32 = 0xA87943;
const PLANK_DARK: u32 = 0x96693A;
const PILE: u32 = 0x6E4E2E;
const TYRE: u32 = 0x26282C;
const IRON: u32 = 0x2F3B36;
const DARK_GLASS: u32 = 0x2E4254;

/// Thickness of a wall panel, m.
const WALL: f32 = 0.28;
/// Height of a storey, m.
const STOREY: f32 = 2.7;

/// Collects parts.
#[derive(Default)]
struct Kit {
    parts: Vec<Part>,
}

impl Kit {
    fn push(&mut self, shape: Shape, pos: [f32; 3], yaw: f32, stuff: Stuff, colour: u32) {
        self.parts.push(Part {
            shape,
            pos,
            yaw,
            stuff,
            colour,
            glow: false,
        });
    }

    /// A box by centre and half sizes.
    fn bx(&mut self, c: [f32; 3], half: [f32; 3], stuff: Stuff, colour: u32) {
        self.push(Shape::Box { half }, c, 0.0, stuff, colour);
    }

    /// An upright hexagonal prism standing on `base`.
    fn hex(&mut self, base: [f32; 3], r: f32, h: f32, stuff: Stuff, colour: u32) {
        let pos = [base[0], base[1] + 0.5 * h, base[2]];
        self.push(Shape::Hex { r, h }, pos, 0.0, stuff, colour);
    }

    /// Makes the last part glow at night.
    fn lit(&mut self) {
        if let Some(p) = self.parts.last_mut() {
            p.glow = true;
        }
    }

    /// Turns the last part about y.
    fn turned(&mut self, yaw: f32) {
        if let Some(p) = self.parts.last_mut() {
            p.yaw = yaw;
        }
    }

    /// A gable roof over a `span` by `len` rectangle centred on
    /// `(cx, cz)` whose eaves are at height `y`: two roof halves with an
    /// overhang, and the two gable walls. The ridge runs along x if
    /// `along_x`, else along z; `span` is across the ridge.
    #[allow(clippy::too_many_arguments)]
    fn gable_roof(
        &mut self,
        (cx, cz): (f32, f32),
        y: f32,
        span: f32,
        len: f32,
        rise: f32,
        along_x: bool,
        roof: u32,
        gable: Option<(Stuff, u32)>,
    ) {
        let over = 0.35;
        let hw = 0.5 * span + over;
        let h = rise * hw / (0.5 * span);
        let yc = y + rise - 0.5 * h + 0.12;
        for side in [-1.0f32, 1.0] {
            // The half on the -x side has its apex at its +x edge.
            let shape = Shape::Wedge {
                w: hw,
                h,
                l: len - 0.16,
                apex: -side * 0.5 * hw,
            };
            if along_x {
                // Turned a quarter: local x points to world -z.
                let pos = [cx, yc, cz - side * 0.5 * hw];
                self.push(shape, pos, FRAC_PI_2, Stuff::Roof, roof);
            } else {
                let pos = [cx + side * 0.5 * hw, yc, cz];
                self.push(shape, pos, 0.0, Stuff::Roof, roof);
            }
        }
        if let Some((stuff, colour)) = gable {
            let shape = Shape::Wedge {
                w: span,
                h: rise,
                l: WALL,
                apex: 0.0,
            };
            for end in [-1.0f32, 1.0] {
                let off = end * 0.5 * (len - WALL);
                if along_x {
                    let pos = [cx + off, y + 0.5 * rise, cz];
                    self.push(shape, pos, FRAC_PI_2, stuff, colour);
                } else {
                    self.push(shape, [cx, y + 0.5 * rise, cz + off], 0.0, stuff, colour);
                }
            }
        }
    }

    /// A lean-to roof (an awning, a porch) against a wall facing +z: its
    /// high edge at `z`, coming out `out` metres, `wide` along x, its
    /// middle at height `y`.
    fn lean_to(&mut self, x: f32, y: f32, z: f32, wide: f32, out: f32, h: f32, colour: u32) {
        let shape = Shape::Wedge {
            w: out,
            h,
            l: wide,
            apex: 0.5 * out,
        };
        let pos = [x, y, z + 0.5 * out];
        self.push(shape, pos, FRAC_PI_2, Stuff::Roof, colour);
    }

    /// A striped awning along a front.
    fn awning(&mut self, x: f32, y: f32, z: f32, wide: f32, colour: u32) {
        let n = ((wide / 1.3).round() as usize).max(3) | 1;
        let each = wide / n as f32;
        for k in 0..n {
            let c = if k % 2 == 0 { colour } else { TRIM };
            let xk = x - 0.5 * wide + each * (k as f32 + 0.5);
            self.lean_to(xk, y, z, each, 1.5, 0.6, c);
        }
    }
}

/// A side of a block.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    Front,
    Back,
    Left,
    Right,
}

/// A rectangular block of a building: centre, width along x, depth
/// along z.
#[derive(Clone, Copy)]
struct Block {
    cx: f32,
    cz: f32,
    w: f32,
    d: f32,
}

impl Block {
    /// Centre and half sizes of a flat piece on a face: `u` along the
    /// face from its middle, at height `y`, half as wide as `hw` and half
    /// as tall as `hh`, its middle `out` proud of the wall and half as
    /// thick as `ht`.
    #[allow(clippy::too_many_arguments)]
    fn on(&self, face: Face, u: f32, y: f32, hw: f32, hh: f32, out: f32, ht: f32) -> [[f32; 3]; 2] {
        match face {
            Face::Front => [[self.cx + u, y, self.cz + 0.5 * self.d + out], [hw, hh, ht]],
            Face::Back => [[self.cx + u, y, self.cz - 0.5 * self.d - out], [hw, hh, ht]],
            Face::Left => [[self.cx - 0.5 * self.w - out, y, self.cz + u], [ht, hh, hw]],
            Face::Right => [[self.cx + 0.5 * self.w + out, y, self.cz + u], [ht, hh, hw]],
        }
    }

    /// One storey of walls from `y0` up `h`: `bays` panels front and
    /// back, one each side.
    fn walls(&self, k: &mut Kit, y0: f32, h: f32, bays: usize, stuff: Stuff, colour: u32) {
        let pw = self.w / bays as f32;
        let y = y0 + 0.5 * h;
        for i in 0..bays {
            let x = self.cx - 0.5 * self.w + pw * (i as f32 + 0.5);
            for s in [-1.0f32, 1.0] {
                let z = self.cz + s * 0.5 * (self.d - WALL);
                k.bx([x, y, z], [0.5 * pw, 0.5 * h, 0.5 * WALL], stuff, colour);
            }
        }
        for s in [-1.0f32, 1.0] {
            let x = self.cx + s * 0.5 * (self.w - WALL);
            let half = [0.5 * WALL, 0.5 * h, 0.5 * self.d - WALL];
            k.bx([x, y, self.cz], half, stuff, colour);
        }
    }

    /// Where bay `i` of `bays` is along the front, from the middle.
    fn bay(&self, i: usize, bays: usize) -> f32 {
        self.w * ((i as f32 + 0.5) / bays as f32 - 0.5)
    }

    /// A window: a lit pane, with a white frame if `framed`.
    #[allow(clippy::too_many_arguments)]
    fn window(&self, k: &mut Kit, face: Face, u: f32, y: f32, hw: f32, hh: f32, framed: bool) {
        if framed {
            let [c, half] = self.on(face, u, y, hw + 0.13, hh + 0.13, 0.03, 0.03);
            k.bx(c, half, Stuff::Timber, TRIM);
        }
        let [c, half] = self.on(face, u, y, hw, hh, 0.065, 0.035);
        k.bx(c, half, Stuff::Glass, GLASS);
        k.lit();
    }

    /// A door on the front with a step.
    fn door(&self, k: &mut Kit, u: f32, hw: f32, hh: f32, colour: u32) {
        let [c, half] = self.on(Face::Front, u, hh, hw, hh, 0.04, 0.05);
        k.bx(c, half, Stuff::Timber, colour);
        let [c, half] = self.on(Face::Front, u, -0.1, hw + 0.3, 0.12, 0.45, 0.45);
        k.bx(c, half, Stuff::Concrete, PAVING);
    }
}

fn pick(table: &[u32], i: u32) -> u32 {
    table[i as usize % table.len()]
}

/// The assembly of a building.
pub fn building(b: &Building) -> Assembly {
    let mut k = Kit::default();
    let (w, d) = (b.size.0 as f32, b.size.1 as f32);
    // The foundation, down into the ground.
    let p = b.plinth as f32;
    if b.kind != BuildingKind::Lighthouse {
        let half = [0.5 * w + 0.12, 0.5 * p, 0.5 * d + 0.12];
        k.bx([0.0, -0.5 * p, 0.0], half, Stuff::Concrete, STONE);
    }
    match b.kind {
        BuildingKind::Cottage | BuildingKind::Townhouse => house(&mut k, b, w, d),
        BuildingKind::Shop | BuildingKind::Cafe => shop(&mut k, b, w, d),
        BuildingKind::Warehouse | BuildingKind::BoatShed => shed(&mut k, b, w, d),
        BuildingKind::TownHall => town_hall(&mut k, b, w, d),
        BuildingKind::Church => church(&mut k, b, w, d),
        BuildingKind::Lighthouse => lighthouse(&mut k, p),
    }
    Assembly {
        kind: AssemblyKind::Building,
        origin: [b.x as f32, b.floor as f32, b.z as f32],
        yaw: b.yaw as f32,
        parts: k.parts,
    }
}

fn house(k: &mut Kit, b: &Building, w: f32, d: f32) {
    let town = b.kind == BuildingKind::Townhouse;
    let wall = pick(&WALLS, b.colour);
    let stuff = if town || b.style & 1 == 0 {
        Stuff::Masonry
    } else {
        Stuff::Timber
    };
    let block = Block {
        cx: 0.0,
        cz: 0.0,
        w,
        d,
    };
    let bays = ((w / 3.1).round() as usize).max(2);
    let door_bay = if bays == 2 {
        (b.style >> 1 & 1) as usize
    } else {
        1
    };
    let top_storey = b.storeys - 1;
    for s in 0..b.storeys {
        let y0 = s as f32 * STOREY;
        block.walls(k, y0, STOREY, bays, stuff, wall);
        for i in 0..bays {
            let u = block.bay(i, bays);
            if s == 0 && i == door_bay {
                block.door(k, u, 0.48, 1.05, pick(&DOORS, b.style >> 8));
            } else {
                block.window(k, Face::Front, u, y0 + 1.5, 0.48, 0.65, true);
            }
            if s == top_storey && (i == 0 || i + 1 == bays) {
                block.window(k, Face::Back, u, y0 + 1.5, 0.48, 0.6, false);
            }
        }
        if s == top_storey && !town {
            for face in [Face::Left, Face::Right] {
                block.window(k, face, 0.0, y0 + 1.5, 0.45, 0.6, false);
            }
        }
    }
    let top = b.storeys as f32 * STOREY;
    let along_x = if town {
        b.style & 4 == 0
    } else {
        !(b.style & 12 == 12 && w < 8.4)
    };
    let (span, len) = if along_x { (d, w) } else { (w, d) };
    let slope = 0.78 + 0.07 * (b.style >> 4 & 3) as f32;
    let rise = slope * 0.5 * span;
    let roof = pick(&ROOFS, b.roof);
    k.gable_roof(
        (0.0, 0.0),
        top,
        span,
        len,
        rise,
        along_x,
        roof,
        Some((stuff, wall)),
    );
    // The chimney, beside the ridge.
    let side = if b.style & 64 == 0 { -1.0 } else { 1.0 };
    let (cx, cz) = if along_x {
        (side * 0.28 * len, -0.55)
    } else {
        (0.55, side * 0.25 * len)
    };
    let base = top + 0.35 * rise;
    k.hex(
        [cx, base, cz],
        0.34,
        rise + 0.8 - 0.35 * rise,
        Stuff::Masonry,
        BRICK,
    );
    if !town && b.style & 128 != 0 {
        // A porch over the door.
        let u = block.bay(door_bay, bays);
        k.lean_to(u, 2.5, 0.5 * d, 2.6, 1.4, 0.55, roof);
        for s in [-1.0f32, 1.0] {
            k.hex(
                [u + s * 1.15, -0.1, 0.5 * d + 1.25],
                0.08,
                2.35,
                Stuff::Timber,
                TRIM,
            );
        }
    } else if town && b.style & 128 != 0 && !along_x {
        // A little round window in the gable.
        let [c, half] = block.on(Face::Front, 0.0, top + 0.4 * rise, 0.3, 0.3, 0.05, 0.04);
        k.bx(c, half, Stuff::Glass, GLASS);
        k.lit();
    }
}

fn shop(k: &mut Kit, b: &Building, w: f32, d: f32) {
    let wall = pick(&WALLS, b.colour);
    let bright = pick(&BRIGHTS, b.style >> 3);
    let block = Block {
        cx: 0.0,
        cz: 0.0,
        w,
        d,
    };
    let ground = 3.1;
    let bays = ((w / 3.1).round() as usize).max(2);
    block.walls(k, 0.0, ground, bays, Stuff::Masonry, wall);
    // The shop front: a wide window and a glazed door.
    let door_u = 0.5 * w - 1.25;
    let pane = 0.5 * (w - 3.3);
    block.window(
        k,
        Face::Front,
        -0.5 * w + 0.7 + pane,
        1.45,
        pane,
        0.95,
        true,
    );
    block.door(k, door_u, 0.5, 1.1, pick(&DOORS, b.style >> 8));
    block.window(k, Face::Back, 0.0, 1.6, 0.5, 0.6, false);
    k.awning(0.0, 2.72, 0.5 * d, w - 0.5, bright);
    let mut top = ground;
    for s in 1..b.storeys {
        let y0 = ground + (s - 1) as f32 * STOREY;
        block.walls(k, y0, STOREY, bays, Stuff::Masonry, wall);
        for i in 0..bays {
            let u = block.bay(i, bays);
            block.window(k, Face::Front, u, y0 + 1.45, 0.48, 0.65, true);
        }
        block.window(k, Face::Back, 0.0, y0 + 1.45, 0.48, 0.6, false);
        top = y0 + STOREY;
    }
    if b.kind == BuildingKind::Cafe {
        // A sign board over the awning.
        let [c, half] = block.on(Face::Front, 0.0, ground + 0.12, 0.3 * w, 0.24, 0.05, 0.05);
        k.bx(c, half, Stuff::Timber, bright);
    }
    let roof = pick(&ROOFS, b.roof);
    if b.style & 1 == 0 {
        // A flat roof behind a parapet.
        let slab = [0.5 * w + 0.1, 0.1, 0.5 * d + 0.1];
        k.bx([0.0, top + 0.1, 0.0], slab, Stuff::Concrete, 0x8F8E88);
        let [c, half] = block.on(Face::Front, 0.0, top + 0.5, 0.5 * w, 0.3, -0.14, 0.14);
        k.bx(c, half, Stuff::Masonry, wall);
        k.bx(
            [0.0, top + 0.82, 0.5 * d - 0.14],
            [0.5 * w + 0.06, 0.05, 0.2],
            Stuff::Concrete,
            TRIM,
        );
        k.bx(
            [-0.2 * w, top + 0.5, -0.15 * d],
            [0.6, 0.3, 0.5],
            Stuff::Steel,
            0xA9ADB0,
        );
    } else {
        let rise = 0.7 * 0.5 * d;
        k.gable_roof(
            (0.0, 0.0),
            top,
            d,
            w,
            rise,
            true,
            roof,
            Some((Stuff::Masonry, wall)),
        );
        k.hex(
            [0.3 * w, top + 0.3 * rise, -0.5],
            0.34,
            0.7 * rise + 0.8,
            Stuff::Masonry,
            BRICK,
        );
    }
}

fn shed(k: &mut Kit, b: &Building, w: f32, d: f32) {
    let warehouse = b.kind == BuildingKind::Warehouse;
    let wall = pick(&SHEDS, b.colour);
    let block = Block {
        cx: 0.0,
        cz: 0.0,
        w,
        d,
    };
    let h = if warehouse { 4.2 } else { 3.2 };
    let bays = if warehouse { 3 } else { 2 };
    block.walls(k, 0.0, h, bays, Stuff::Timber, wall);
    // White corner boards.
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            let c = [sx * 0.5 * w, 0.5 * h, sz * 0.5 * d];
            k.bx(c, [0.11, 0.5 * h, 0.11], Stuff::Timber, TRIM);
        }
    }
    let roof = if b.roof.is_multiple_of(2) {
        0x5B6068
    } else {
        0x44505C
    };
    if warehouse {
        for u in [-0.27 * w, 0.27 * w] {
            let [c, half] = block.on(Face::Front, u, 1.5, 1.4, 1.5, 0.04, 0.05);
            k.bx(c, half, Stuff::Timber, TRIM);
        }
        for face in [Face::Left, Face::Right] {
            block.window(k, face, 0.0, 2.9, 0.7, 0.45, true);
        }
        block.window(k, Face::Back, 0.0, 2.9, 0.7, 0.45, false);
        let rise = 0.45 * 0.5 * d;
        k.gable_roof(
            (0.0, 0.0),
            h,
            d,
            w,
            rise,
            true,
            roof,
            Some((Stuff::Timber, wall)),
        );
    } else {
        // The boat door, in the gable end that faces the water.
        let [c, half] = block.on(Face::Front, 0.0, 1.35, 1.7, 1.35, 0.04, 0.05);
        k.bx(c, half, Stuff::Timber, pick(&DOORS, b.style));
        block.window(k, Face::Left, 0.0, 2.0, 0.5, 0.45, false);
        block.window(k, Face::Right, 0.0, 2.0, 0.5, 0.45, false);
        let rise = 0.6 * 0.5 * w;
        k.gable_roof(
            (0.0, 0.0),
            h,
            w,
            d,
            rise,
            false,
            roof,
            Some((Stuff::Timber, wall)),
        );
        let [c, half] = block.on(Face::Front, 0.0, h + 0.4 * rise, 0.35, 0.35, 0.05, 0.04);
        k.bx(c, half, Stuff::Glass, GLASS);
        k.lit();
    }
}

fn town_hall(k: &mut Kit, b: &Building, w: f32, d: f32) {
    let wall = 0xEADFC4;
    let roof = 0x4A5D73;
    let h = 3.2;
    // The hall stands back a little; the tower stands at its front.
    let tower = 4.4;
    let hall = Block {
        cx: 0.0,
        cz: -0.7,
        w,
        d: d - 1.4,
    };
    let bays = 3;
    for s in 0..2 {
        let y0 = s as f32 * h;
        hall.walls(k, y0, h, bays, Stuff::Masonry, wall);
        // The middle bay is behind the tower.
        for i in [0, 2] {
            let u = hall.bay(i, bays);
            hall.window(k, Face::Front, u, y0 + 1.7, 1.1, 0.85, true);
        }
        hall.window(
            k,
            Face::Back,
            hall.bay(2 * s, bays),
            y0 + 1.7,
            0.9,
            0.8,
            false,
        );
    }
    let rise = 0.62 * 0.5 * hall.d;
    k.gable_roof(
        (hall.cx, hall.cz),
        2.0 * h,
        hall.d,
        w,
        rise,
        true,
        roof,
        Some((Stuff::Masonry, wall)),
    );
    let tz = 0.5 * d - 0.5 * tower;
    let levels = [h, h, 2.6, 2.4];
    let mut y = 0.0;
    for (i, level) in levels.into_iter().enumerate() {
        let half = [0.5 * tower, 0.5 * level, 0.5 * tower];
        let colour = if i == 3 { TRIM } else { wall };
        k.bx([0.0, y + 0.5 * level, tz], half, Stuff::Masonry, colour);
        y += level;
    }
    let front = Block {
        cx: 0.0,
        cz: tz,
        w: tower,
        d: tower,
    };
    front.door(k, 0.0, 0.8, 1.3, DOORS[0]);
    front.window(k, Face::Front, 0.0, h + 1.6, 0.5, 0.85, true);
    // The clock.
    let [c, half] = front.on(Face::Front, 0.0, 2.0 * h + 1.3, 0.8, 0.8, 0.04, 0.04);
    k.bx(c, half, Stuff::Timber, TRIM);
    k.lit();
    let [c, half] = front.on(Face::Front, 0.0, 2.0 * h + 1.45, 0.07, 0.4, 0.09, 0.02);
    k.bx(c, half, Stuff::Steel, IRON);
    k.hex([0.0, y, tz], 0.6 * tower, 3.6, Stuff::Roof, roof);
    k.hex([0.0, y + 3.2, tz], 0.05, 2.2, Stuff::Steel, IRON);
    k.bx(
        [0.5, y + 5.1, tz],
        [0.5, 0.3, 0.03],
        Stuff::Foliage,
        pick(&BRIGHTS, b.style),
    );
    // Columns either side of the door, and the steps.
    for s in [-1.0f32, 1.0] {
        k.hex(
            [s * 1.5, 0.0, 0.5 * d + 0.35],
            0.2,
            h,
            Stuff::Concrete,
            TRIM,
        );
    }
    k.bx(
        [0.0, -0.12, 0.5 * d + 0.9],
        [2.6, 0.13, 0.8],
        Stuff::Concrete,
        PAVING,
    );
}

fn church(k: &mut Kit, b: &Building, w: f32, d: f32) {
    let wall = 0xF4EFE2;
    let roof = if b.roof.is_multiple_of(2) {
        0x9A4B38
    } else {
        0x4A5D73
    };
    // The tower at the left end, the nave to its right.
    let tower = 4.6;
    let nave = Block {
        cx: 0.5 * tower - 0.2,
        cz: 0.0,
        w: w - tower + 0.4,
        d,
    };
    let h = 4.6;
    let bays = 4;
    nave.walls(k, 0.0, h, bays, Stuff::Masonry, wall);
    for i in 0..bays {
        let u = nave.bay(i, bays);
        nave.window(k, Face::Front, u, 2.4, 0.4, 1.3, true);
        if i % 2 == 0 {
            nave.window(k, Face::Back, u, 2.4, 0.4, 1.3, false);
        }
    }
    nave.window(k, Face::Right, 0.0, 3.0, 0.6, 1.2, true);
    let rise = 1.05 * 0.5 * d;
    k.gable_roof(
        (nave.cx, 0.0),
        h,
        d,
        nave.w,
        rise,
        true,
        roof,
        Some((Stuff::Masonry, wall)),
    );
    let tx = -0.5 * w + 0.5 * tower;
    let mut y = 0.0;
    for level in [4.6, 4.2, 3.4] {
        let half = [0.5 * tower, 0.5 * level, 0.5 * tower];
        k.bx([tx, y + 0.5 * level, 0.0], half, Stuff::Masonry, wall);
        y += level;
    }
    let front = Block {
        cx: tx,
        cz: 0.0,
        w: tower,
        d: tower,
    };
    front.door(k, 0.0, 0.75, 1.35, DOORS[0]);
    front.window(k, Face::Front, 0.0, 6.4, 0.4, 0.9, true);
    // The bell openings.
    for face in [Face::Front, Face::Left, Face::Back] {
        let [c, half] = front.on(face, 0.0, y - 1.7, 0.55, 0.9, 0.03, 0.04);
        k.bx(c, half, Stuff::Timber, 0x4A4038);
    }
    k.hex([tx, y, 0.0], 0.64 * tower, 0.25, Stuff::Concrete, TRIM);
    k.hex([tx, y + 0.25, 0.0], 0.58 * tower, 6.2, Stuff::Roof, roof);
    k.bx(
        [tx, y + 6.9, 0.0],
        [0.06, 0.65, 0.06],
        Stuff::Steel,
        0xD9B44A,
    );
    k.bx(
        [tx, y + 7.1, 0.0],
        [0.32, 0.06, 0.06],
        Stuff::Steel,
        0xD9B44A,
    );
}

fn lighthouse(k: &mut Kit, plinth: f32) {
    k.hex(
        [0.0, -plinth, 0.0],
        3.5,
        plinth + 0.6,
        Stuff::Concrete,
        STONE,
    );
    let mut y = 0.6;
    for i in 0..5 {
        let r = 2.5 - 0.2 * i as f32;
        let colour = if i % 2 == 0 { TRIM } else { 0xC8402F };
        k.hex([0.0, y, 0.0], r, 3.0, Stuff::Masonry, colour);
        if i == 1 || i == 3 {
            let z = 0.866 * r + 0.03;
            k.bx([0.0, y + 1.6, z], [0.3, 0.45, 0.035], Stuff::Glass, GLASS);
            k.lit();
        }
        y += 3.0;
    }
    k.bx(
        [0.0, 1.65, 0.866 * 2.5 + 0.03],
        [0.5, 1.05, 0.05],
        Stuff::Timber,
        DOORS[2],
    );
    k.hex([0.0, y, 0.0], 2.4, 0.3, Stuff::Steel, IRON);
    k.hex([0.0, y + 0.3, 0.0], 1.25, 2.0, Stuff::Glass, LIT);
    k.lit();
    k.hex([0.0, y + 2.3, 0.0], 1.75, 1.5, Stuff::Roof, 0xC8402F);
}

/// The assembly of a car, truck or boat at its pose now.
pub fn vehicle(v: &Vehicle) -> Assembly {
    let mut k = Kit::default();
    let paint = pick(&PAINTS, v.colour);
    match v.kind {
        VehicleKind::Car => car(&mut k, paint, v.style),
        VehicleKind::Truck => truck(&mut k, paint, v.style),
        VehicleKind::Boat => boat(&mut k, paint, v.style),
    }
    Assembly {
        kind: if v.kind == VehicleKind::Boat {
            AssemblyKind::Boat
        } else {
            AssemblyKind::Vehicle
        },
        origin: [v.pos[0] as f32, v.pos[1] as f32, v.pos[2] as f32],
        yaw: v.yaw as f32,
        parts: k.parts,
    }
}

fn wheels(k: &mut Kit, x: f32, zs: &[f32], r: f32) {
    for &z in zs {
        for s in [-1.0f32, 1.0] {
            k.hex([s * x, 0.0, z], r, 1.9 * r, Stuff::Steel, TYRE);
        }
    }
}

fn headlights(k: &mut Kit, x: f32, y: f32, z: f32) {
    for s in [-1.0f32, 1.0] {
        k.bx([s * x, y, z], [0.17, 0.09, 0.03], Stuff::Glass, LIT);
        k.lit();
    }
}

fn car(k: &mut Kit, paint: u32, style: u32) {
    k.bx([0.0, 0.62, 0.0], [0.9, 0.32, 2.1], Stuff::Steel, paint);
    if style & 3 == 0 {
        // A van.
        k.bx([0.0, 1.32, -0.45], [0.86, 0.38, 1.6], Stuff::Steel, paint);
        k.bx([0.0, 1.3, 1.17], [0.8, 0.3, 0.03], Stuff::Steel, DARK_GLASS);
    } else {
        k.bx(
            [0.0, 1.2, -0.25],
            [0.8, 0.27, 1.05],
            Stuff::Steel,
            DARK_GLASS,
        );
        k.bx([0.0, 1.5, -0.25], [0.83, 0.05, 1.0], Stuff::Steel, paint);
    }
    wheels(k, 0.84, &[1.3, -1.3], 0.31);
    headlights(k, 0.6, 0.68, 2.11);
}

fn truck(k: &mut Kit, paint: u32, style: u32) {
    k.bx([0.0, 0.72, 0.0], [1.05, 0.14, 3.4], Stuff::Steel, 0x3A3D42);
    k.bx([0.0, 1.7, 2.45], [1.15, 0.85, 0.95], Stuff::Steel, paint);
    k.bx(
        [0.0, 2.0, 3.41],
        [1.0, 0.33, 0.03],
        Stuff::Steel,
        DARK_GLASS,
    );
    let load = if style & 1 == 0 { 0xECE8DC } else { 0xB8894E };
    let stuff = if style & 1 == 0 {
        Stuff::Steel
    } else {
        Stuff::Timber
    };
    k.bx([0.0, 1.9, -1.0], [1.2, 1.05, 2.35], stuff, load);
    wheels(k, 0.98, &[2.4, -1.3, -2.6], 0.42);
    headlights(k, 0.8, 1.05, 3.41);
}

fn boat(k: &mut Kit, paint: u32, style: u32) {
    let (len, beam) = (9.0f32, 3.0f32);
    // A hexagon makes the pointed bow.
    let bow = beam / 3f32.sqrt();
    let hull = 0.5 * (len - bow);
    let zc = -0.5 * bow;
    k.bx(
        [0.0, 0.3, zc],
        [0.5 * beam, 0.7, hull],
        Stuff::Timber,
        paint,
    );
    k.hex([0.0, -0.4, 0.5 * len - bow], bow, 1.4, Stuff::Timber, paint);
    k.turned(FRAC_PI_2);
    // The deck, inside the painted bulwark.
    let deck = [0.5 * beam - 0.22, 0.04, hull - 0.15];
    k.bx([0.0, 1.0, zc], deck, Stuff::Timber, TRIM);
    k.hex(
        [0.0, 0.96, 0.5 * len - bow],
        bow - 0.25,
        0.08,
        Stuff::Timber,
        TRIM,
    );
    k.turned(FRAC_PI_2);
    // The wheelhouse, aft of the middle.
    let cz = -1.3;
    let house = Block {
        cx: 0.0,
        cz,
        w: 1.9,
        d: 2.2,
    };
    k.bx([0.0, 1.04 + 0.9, cz], [0.95, 0.9, 1.1], Stuff::Timber, TRIM);
    house.window(k, Face::Front, 0.0, 2.3, 0.7, 0.3, false);
    house.window(k, Face::Left, 0.1, 2.3, 0.6, 0.3, false);
    house.window(k, Face::Right, 0.1, 2.3, 0.6, 0.3, false);
    let top = pick(&PAINTS, style >> 4);
    k.bx([0.0, 2.9, cz + 0.1], [1.1, 0.06, 1.3], Stuff::Timber, top);
    k.hex([0.0, 1.04, 1.4], 0.07, 4.2, Stuff::Timber, BARK);
    k.bx([0.0, 3.7, 0.6], [0.04, 0.04, 0.85], Stuff::Timber, BARK);
    k.bx(
        [0.55, 1.34, -3.4],
        [0.45, 0.3, 0.4],
        Stuff::Timber,
        0xB8894E,
    );
}

/// The assembly of a pier: deck planks on cross beams on pairs of piles.
pub fn pier(p: &Pier) -> Assembly {
    let mut k = Kit::default();
    let (len, w, deck) = (p.length as f32, p.width as f32, p.deck as f32);
    let n = (len / 3.0).ceil().max(1.0) as usize;
    let each = len / n as f32;
    for i in 0..n {
        let colour = if i % 2 == 0 { PLANK } else { PLANK_DARK };
        let c = [0.0, -0.09, each * (i as f32 + 0.5)];
        k.bx(c, [0.5 * w, 0.09, 0.5 * each - 0.03], Stuff::Timber, colour);
    }
    for (i, bed) in p.bed.iter().enumerate() {
        let z = (i as f32 + 0.5) * Pier::BENT as f32;
        let below = (*bed as f32 - deck).min(-0.4) - 0.5;
        for s in [-1.0f32, 1.0] {
            let base = [s * (0.5 * w - 0.14), below, z];
            k.hex(base, 0.17, 0.55 - below, Stuff::Timber, PILE);
        }
        k.bx([0.0, -0.3, z], [0.5 * w, 0.11, 0.12], Stuff::Timber, PILE);
    }
    Assembly {
        kind: AssemblyKind::Pier,
        origin: [p.start.0 as f32, deck, p.start.1 as f32],
        yaw: p.yaw as f32,
        parts: k.parts,
    }
}

/// The assembly of a prop.
pub fn prop(p: &Prop) -> Assembly {
    let mut k = Kit::default();
    let s = p.scale as f32;
    match p.kind {
        PropKind::Tree => {
            let leaf = pick(&LEAVES, p.colour);
            k.hex([0.0, -0.2, 0.0], 0.2 * s, 2.4 * s, Stuff::Timber, BARK);
            k.bx(
                [0.0, 3.1 * s, 0.0],
                [1.7 * s, 1.35 * s, 1.6 * s],
                Stuff::Foliage,
                leaf,
            );
            let light = pick(&LEAVES, p.colour + 2);
            k.bx(
                [0.9 * s, 4.0 * s, 0.4 * s],
                [1.15 * s, 0.95 * s, 1.2 * s],
                Stuff::Foliage,
                light,
            );
            let dark = pick(&LEAVES, p.colour + 1);
            k.bx(
                [-0.9 * s, 2.7 * s, -0.7 * s],
                [1.1 * s, 0.9 * s, 1.1 * s],
                Stuff::Foliage,
                dark,
            );
        }
        PropKind::Pine => {
            let green = pick(&NEEDLES, p.colour);
            k.hex([0.0, -0.2, 0.0], 0.18 * s, 1.6 * s, Stuff::Timber, BARK);
            for (i, (r, h, y)) in [(1.65, 2.4, 1.0), (1.25, 2.2, 2.5), (0.85, 2.1, 3.9)]
                .into_iter()
                .enumerate()
            {
                let c = if i == 1 {
                    pick(&NEEDLES, p.colour + 1)
                } else {
                    green
                };
                k.hex([0.0, y * s, 0.0], r * s, h * s, Stuff::Foliage, c);
            }
        }
        PropKind::Bush => {
            let leaf = pick(&LEAVES, p.colour);
            k.bx(
                [0.0, 0.45 * s, 0.0],
                [0.8 * s, 0.55 * s, 0.7 * s],
                Stuff::Foliage,
                leaf,
            );
            let c = [0.55 * s, 0.35 * s, 0.4 * s];
            k.bx(
                c,
                [0.5 * s, 0.4 * s, 0.5 * s],
                Stuff::Foliage,
                pick(&LEAVES, p.colour + 1),
            );
        }
        PropKind::Hedge => {
            k.bx(
                [0.0, 0.5, 0.0],
                [0.5 * s, 0.55, 0.38],
                Stuff::Foliage,
                0x4E8A3E,
            );
        }
        PropKind::Lamp => {
            k.hex([0.0, -0.1, 0.0], 0.13, 0.6, Stuff::Steel, IRON);
            k.hex([0.0, 0.5, 0.0], 0.06, 3.6, Stuff::Steel, IRON);
            k.bx([0.0, 4.25, 0.0], [0.2, 0.16, 0.2], Stuff::Glass, LIT);
            k.lit();
            k.hex([0.0, 4.41, 0.0], 0.3, 0.2, Stuff::Roof, IRON);
        }
        PropKind::Bench => {
            k.bx([0.0, 0.45, 0.0], [0.9, 0.05, 0.25], Stuff::Timber, PLANK);
            k.bx([0.0, 0.78, -0.24], [0.9, 0.2, 0.04], Stuff::Timber, PLANK);
            for x in [-0.72f32, 0.72] {
                k.bx([x, 0.2, 0.0], [0.05, 0.22, 0.24], Stuff::Steel, IRON);
            }
        }
        PropKind::Umbrella => {
            let c = pick(&BRIGHTS, p.colour);
            k.hex([0.0, -0.3, 0.0], 0.04, 2.3, Stuff::Timber, TRIM);
            k.hex([0.0, 1.7, 0.0], 1.5, 0.6, Stuff::Roof, c);
            k.bx(
                [1.3, 0.04, 0.3],
                [0.45, 0.04, 0.95],
                Stuff::Foliage,
                pick(&BRIGHTS, p.colour + 2),
            );
        }
        PropKind::BeachHut => {
            let c = pick(&BRIGHTS, p.colour);
            k.bx([0.0, 1.15, 0.0], [1.2, 1.15, 1.3], Stuff::Timber, c);
            k.gable_roof(
                (0.0, 0.0),
                2.3,
                2.4,
                2.6,
                0.9,
                false,
                TRIM,
                Some((Stuff::Timber, c)),
            );
            k.bx([0.0, 0.95, 1.33], [0.42, 0.9, 0.04], Stuff::Timber, TRIM);
        }
        PropKind::Crates => {
            k.bx(
                [0.0, 0.5 * s, 0.0],
                [0.55 * s, 0.5 * s, 0.55 * s],
                Stuff::Timber,
                0xB8894E,
            );
            k.bx(
                [1.15 * s, 0.4 * s, 0.2],
                [0.45 * s, 0.4 * s, 0.45 * s],
                Stuff::Timber,
                0x9C7240,
            );
            k.bx(
                [0.3 * s, 1.35 * s, 0.1],
                [0.4 * s, 0.35 * s, 0.4 * s],
                Stuff::Timber,
                0xC79A5C,
            );
        }
        PropKind::Bollard => {
            k.hex([0.0, 0.0, 0.0], 0.16, 0.55, Stuff::Steel, IRON);
            k.hex([0.0, 0.55, 0.0], 0.22, 0.14, Stuff::Steel, IRON);
        }
        PropKind::Fountain => {
            k.hex([0.0, -0.2, 0.0], 2.5, 0.75, Stuff::Concrete, 0xCFCABD);
            k.hex([0.0, 0.55, 0.0], 2.15, 0.08, Stuff::Glass, 0x6CC5D8);
            k.hex([0.0, 0.5, 0.0], 0.3, 1.5, Stuff::Concrete, 0xCFCABD);
            k.hex([0.0, 2.0, 0.0], 0.95, 0.22, Stuff::Concrete, 0xCFCABD);
            k.hex([0.0, 2.22, 0.0], 0.75, 0.06, Stuff::Glass, 0x6CC5D8);
        }
        PropKind::Table => {
            let c = pick(&BRIGHTS, p.colour);
            k.hex([0.0, 0.0, 0.0], 0.04, 2.4, Stuff::Timber, TRIM);
            k.hex([0.0, 0.7, 0.0], 0.55, 0.06, Stuff::Timber, TRIM);
            k.hex([0.0, 1.95, 0.0], 1.35, 0.5, Stuff::Roof, c);
            for x in [-0.95f32, 0.95] {
                k.bx([x, 0.24, 0.0], [0.2, 0.24, 0.2], Stuff::Timber, PLANK);
            }
        }
    }
    Assembly {
        kind: AssemblyKind::Prop,
        origin: [p.pos[0] as f32, p.pos[1] as f32, p.pos[2] as f32],
        yaw: p.yaw as f32,
        parts: k.parts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn building_of(kind: BuildingKind, size: (f64, f64), storeys: u32, style: u32) -> Building {
        Building {
            kind,
            x: 10.0,
            z: 80.0,
            yaw: 0.3,
            size,
            floor: 3.0,
            plinth: 1.0,
            storeys,
            colour: style,
            roof: style / 3,
            style,
            value: 4,
            damage: 0.0,
            flood: 0.0,
            assembly: 0,
        }
    }

    /// Lowest and highest point and the largest reach from the origin
    /// of a part, roughly.
    fn extent(p: &Part) -> (f32, f32, f32) {
        let (half_y, reach) = match p.shape {
            Shape::Box { half } => (half[1], half[0].hypot(half[2])),
            Shape::Wedge { w, h, l, .. } => (0.5 * h, (0.5 * w).hypot(0.5 * l)),
            Shape::Hex { r, h } => (0.5 * h, r),
        };
        (
            p.pos[1] - half_y,
            p.pos[1] + half_y,
            p.pos[0].hypot(p.pos[2]) + reach,
        )
    }

    #[test]
    fn buildings_are_made_of_real_pieces() {
        let kinds = [
            (BuildingKind::Cottage, (8.0, 7.0), 1),
            (BuildingKind::Cottage, (9.5, 7.5), 2),
            (BuildingKind::Townhouse, (5.6, 8.0), 3),
            (BuildingKind::Shop, (8.0, 7.5), 2),
            (BuildingKind::Cafe, (9.0, 7.5), 1),
            (BuildingKind::Warehouse, (12.0, 9.0), 1),
            (BuildingKind::BoatShed, (6.8, 10.0), 1),
            (BuildingKind::TownHall, (16.0, 10.0), 2),
            (BuildingKind::Church, (19.0, 8.6), 1),
            (BuildingKind::Lighthouse, (7.0, 7.0), 5),
        ];
        for style in 0..40u32 {
            for (kind, size, storeys) in kinds {
                let b = building_of(kind, size, storeys, style.wrapping_mul(0x9E37_79B1));
                let a = building(&b);
                let n = a.parts.len();
                assert!((10..=48).contains(&n), "{kind:?}: {n} parts");
                let has = |s: Stuff| a.parts.iter().any(|p| p.stuff == s);
                assert!(has(Stuff::Glass) && has(Stuff::Roof), "{kind:?}");
                assert!(has(Stuff::Masonry) || has(Stuff::Timber), "{kind:?}");
                assert!(a.parts.iter().any(|p| p.glow), "{kind:?} has lit windows");
                let reach = 0.5 * (size.0.hypot(size.1)) as f32 + 3.5;
                for p in &a.parts {
                    assert!(p.shape.volume() > 0.0, "{kind:?}: {p:?}");
                    let (lo, hi, out) = extent(p);
                    assert!(lo > -1.6 && hi < 25.0, "{kind:?}: {p:?}");
                    assert!(out < reach, "{kind:?}: {p:?} sticks out {out}");
                }
                // The foundation reaches below the floor.
                let lowest = a.parts.iter().map(|p| extent(p).0).fold(0.0, f32::min);
                assert!(lowest <= -0.9, "{kind:?}");
            }
        }
    }

    #[test]
    fn a_timber_boat_floats_and_a_car_is_light() {
        let mut v = Vehicle {
            kind: VehicleKind::Boat,
            pos: [0.0; 3],
            yaw: 0.0,
            road: None,
            s: 0.0,
            dir: 1.0,
            speed: 0.0,
            cruise: 0.0,
            parked: true,
            turn: None,
            waited: 0.0,
            colour: 1,
            style: 5,
            adrift: false,
            damage: 0.0,
            assembly: 0,
        };
        let mass = |a: &Assembly| -> f32 {
            a.parts
                .iter()
                .map(|p| p.shape.volume() * p.stuff.density())
                .sum()
        };
        let volume = |a: &Assembly| -> f32 { a.parts.iter().map(|p| p.shape.volume()).sum() };
        let boat = vehicle(&v);
        assert!((8..=16).contains(&boat.parts.len()));
        assert!(mass(&boat) / volume(&boat) < 700.0, "a boat floats");
        v.kind = VehicleKind::Car;
        let car = vehicle(&v);
        assert!((8..=14).contains(&car.parts.len()));
        let m = mass(&car);
        assert!((700.0..3200.0).contains(&m), "car mass {m}");
        v.kind = VehicleKind::Truck;
        let truck = vehicle(&v);
        assert!(mass(&truck) > 2.0 * m);
        assert!(
            truck
                .parts
                .iter()
                .filter(|p| matches!(p.shape, Shape::Hex { .. }))
                .count()
                == 6
        );
    }

    #[test]
    fn a_pier_has_planks_and_piles_down_to_the_bed() {
        let p = Pier {
            start: (0.0, 30.0),
            yaw: std::f64::consts::PI,
            length: 24.0,
            width: 2.8,
            deck: 1.7,
            bed: vec![-0.5, -2.0, -2.6, -2.6],
            assembly: 0,
        };
        let a = pier(&p);
        let piles: Vec<&Part> = a
            .parts
            .iter()
            .filter(|p| matches!(p.shape, Shape::Hex { .. }))
            .collect();
        assert_eq!(piles.len(), 8);
        for (i, pile) in piles.iter().enumerate() {
            let Shape::Hex { h, .. } = pile.shape else {
                unreachable!()
            };
            let foot = a.origin[1] + pile.pos[1] - 0.5 * h;
            assert!(foot < p.bed[i / 2] as f32, "pile {i} stands in the bed");
        }
        let planks = a.parts.len() - 12;
        assert_eq!(planks, 8);
    }
}
