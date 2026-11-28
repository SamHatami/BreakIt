//! Simple test assemblies (box houses with gable roofs, boats, cars and
//! trucks, trees, a timber pier) for the body tests and the bench. The
//! game builds the real town from `kit`.

use crate::parts::{Assembly, AssemblyKind, Part, Shape, Stuff};
use crate::shore::Shore;
use crate::town::Building;

const WALLS: [u32; 8] = [
    0xF2E6D0, 0xE8C9A0, 0xF4F1EA, 0xD98B6A, 0xA9C7D9, 0xF0D27A, 0xC7D9B0, 0xE7B8B8,
];
const ROOFS: [u32; 4] = [0xB5523B, 0x5C6B7A, 0x8E4A3A, 0x3F5866];

fn part(shape: Shape, pos: [f32; 3], stuff: Stuff, colour: u32) -> Part {
    Part {
        shape,
        pos,
        yaw: 0.0,
        stuff,
        colour,
        glow: false,
    }
}

fn cube(half: [f32; 3], pos: [f32; 3], stuff: Stuff, colour: u32) -> Part {
    part(Shape::Box { half }, pos, stuff, colour)
}

/// A box house for a building: plinth, walls per storey, windows, door,
/// a gable roof in two halves and a chimney.
pub fn house(b: &Building, ground: f32) -> Assembly {
    let (w, d) = (b.size.0 as f32, b.size.1 as f32);
    let t = 0.25;
    let storey = 2.8;
    let plinth = (b.floor as f32 - ground).clamp(0.15, 0.6);
    let wall = WALLS[b.colour as usize % WALLS.len()];
    let stuff = if b.colour.is_multiple_of(3) {
        Stuff::Timber
    } else {
        Stuff::Masonry
    };
    let mut parts = vec![cube(
        [0.5 * w, 0.5 * plinth, 0.5 * d],
        [0.0, 0.5 * plinth, 0.0],
        Stuff::Concrete,
        0xB8B2A6,
    )];
    // Walls in panels about 2.7 m wide, so a wall pushed flat-on can
    // break at its joints and its foot like a real one.
    let nf = (w / 2.7).ceil().max(1.0) as usize;
    let pw = w / nf as f32;
    let inner = d - 2.0 * t;
    let ns = (inner / 3.2).ceil().max(1.0) as usize;
    let pl = inner / ns as f32;
    let door = nf / 2;
    for s in 0..b.storeys.max(1) {
        let y0 = plinth + s as f32 * storey;
        let yc = y0 + 0.5 * storey;
        for side in [-1.0f32, 1.0] {
            for k in 0..nf {
                let x = -0.5 * w + (k as f32 + 0.5) * pw;
                parts.push(cube(
                    [0.5 * pw, 0.5 * storey, 0.5 * t],
                    [x, yc, side * (0.5 * d - 0.5 * t)],
                    stuff,
                    wall,
                ));
                let face = side * (0.5 * d + 0.04);
                if s == 0 && side < 0.0 && k == door {
                    parts.push(cube(
                        [0.45, 1.0, 0.04],
                        [x, y0 + 1.0, face],
                        Stuff::Timber,
                        0x7A4A2A,
                    ));
                } else {
                    let mut g = cube(
                        [(0.3 * pw).min(0.5), 0.45, 0.04],
                        [x, y0 + 1.55, face],
                        Stuff::Glass,
                        0x9CC4D8,
                    );
                    g.glow = true;
                    parts.push(g);
                }
            }
            for k in 0..ns {
                let z = -0.5 * inner + (k as f32 + 0.5) * pl;
                parts.push(cube(
                    [0.5 * t, 0.5 * storey, 0.5 * pl],
                    [side * (0.5 * w - 0.5 * t), yc, z],
                    stuff,
                    wall,
                ));
            }
        }
    }
    let top = plinth + b.storeys.max(1) as f32 * storey;
    let half = 0.5 * w + 0.3;
    let rise = 0.55 * half;
    let roof = ROOFS[b.roof as usize % ROOFS.len()];
    for side in [-1.0f32, 1.0] {
        parts.push(part(
            Shape::Wedge {
                w: half,
                h: rise,
                l: d + 0.4,
                apex: -side * 0.5 * half,
            },
            [side * 0.5 * half, top + 0.5 * rise, 0.0],
            Stuff::Roof,
            roof,
        ));
    }
    parts.push(part(
        Shape::Hex {
            r: 0.3,
            h: rise + 0.8,
        },
        [0.5 * w - 0.5 * t, top + 0.5 * (rise + 0.8), 0.25 * d],
        Stuff::Masonry,
        0x9A6A55,
    ));
    Assembly {
        kind: AssemblyKind::Building,
        origin: [b.x as f32, ground, b.z as f32],
        yaw: b.yaw as f32,
        parts,
    }
}

/// A small fishing boat, its frame on the waterline.
pub fn boat(x: f32, z: f32, yaw: f32, colour: u32) -> Assembly {
    Assembly {
        kind: AssemblyKind::Boat,
        origin: [x, 0.0, z],
        yaw,
        parts: vec![
            cube([1.2, 0.5, 3.4], [0.0, 0.0, 0.0], Stuff::Timber, colour),
            cube([0.8, 0.55, 0.9], [0.0, 1.05, -0.9], Stuff::Timber, 0xF4F1EA),
            part(
                Shape::Hex { r: 0.12, h: 3.6 },
                [0.0, 2.3, 1.2],
                Stuff::Steel,
                0xEDEDE8,
            ),
        ],
    }
}

/// A car (or, with `truck`, a box truck), its frame on the road.
pub fn vehicle(x: f32, ground: f32, z: f32, yaw: f32, colour: u32, truck: bool) -> Assembly {
    let mut parts = Vec::new();
    let (hw, wheel_z) = if truck { (1.15, 2.4) } else { (0.9, 1.35) };
    if truck {
        parts.push(cube(
            [1.15, 0.9, 0.9],
            [0.0, 1.35, 2.6],
            Stuff::Steel,
            colour,
        ));
        parts.push(cube(
            [1.2, 1.3, 2.6],
            [0.0, 1.85, -0.6],
            Stuff::Steel,
            0xEDEDE8,
        ));
        parts.push(cube(
            [1.1, 0.2, 3.6],
            [0.0, 0.45, 0.2],
            Stuff::Steel,
            0x3A3A3E,
        ));
    } else {
        parts.push(cube(
            [0.9, 0.38, 2.1],
            [0.0, 0.63, 0.0],
            Stuff::Steel,
            colour,
        ));
        parts.push(cube(
            [0.8, 0.33, 1.1],
            [0.0, 1.34, -0.2],
            Stuff::Steel,
            0xD8E6EE,
        ));
    }
    let body_bottom = 0.25;
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            parts.push(cube(
                [0.12, 0.3, 0.3],
                [sx * (hw - 0.05), body_bottom + 0.05, sz * wheel_z],
                Stuff::Steel,
                0x222226,
            ));
        }
    }
    Assembly {
        kind: AssemblyKind::Vehicle,
        origin: [x, ground, z],
        yaw,
        parts,
    }
}

/// A tree: trunk and crown.
pub fn tree(x: f32, ground: f32, z: f32, scale: f32) -> Assembly {
    let trunk = 2.2 * scale;
    let crown = 2.4 * scale;
    Assembly {
        kind: AssemblyKind::Prop,
        origin: [x, ground, z],
        yaw: 0.0,
        parts: vec![
            part(
                Shape::Hex {
                    r: 0.18 * scale,
                    h: trunk,
                },
                [0.0, 0.5 * trunk, 0.0],
                Stuff::Timber,
                0x7A5232,
            ),
            part(
                Shape::Hex {
                    r: 1.3 * scale,
                    h: crown,
                },
                [0.0, trunk + 0.5 * crown, 0.0],
                Stuff::Foliage,
                0x4F8F3A,
            ),
        ],
    }
}

/// A timber pier from `(x, z)` on the beach out `length` m to sea (−z):
/// a deck in 2.5 m bays on pairs of piles down to the bed.
pub fn pier(x: f32, z: f32, length: f32, deck: f32, shore: &Shore) -> Assembly {
    let bay = 2.5;
    let n = (length / bay).round().max(1.0) as usize;
    let mut parts = Vec::new();
    let thick = 0.3;
    for k in 0..n {
        let zc = -(k as f32 + 0.5) * bay;
        parts.push(cube(
            [1.5, 0.5 * thick, 0.5 * bay],
            [0.0, deck + 0.5 * thick, zc],
            Stuff::Timber,
            0xA87943,
        ));
        for side in [-1.0f32, 1.0] {
            let px = side * 1.3;
            let pz = zc;
            let bed = shore.ground_at((x + px) as f64, (z + pz) as f64) as f32 - 0.6;
            let h = (deck - bed).max(0.5);
            parts.push(part(
                Shape::Hex { r: 0.16, h },
                [px, bed + 0.5 * h, pz],
                Stuff::Timber,
                0x6E4A2C,
            ));
        }
    }
    Assembly {
        kind: AssemblyKind::Pier,
        origin: [x, 0.0, z],
        yaw: 0.0,
        parts,
    }
}
