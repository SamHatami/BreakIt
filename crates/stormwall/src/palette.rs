//! The colours of the low-poly world, in linear RGBA for vertex colours.

use bevy::prelude::*;

/// sRGB hex to linear vertex colour.
pub fn hex(rgb: u32) -> [f32; 4] {
    let c = Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8).to_linear();
    [c.red, c.green, c.blue, 1.0]
}

/// Linear blend of two colours.
pub fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// Scales the brightness of a colour.
pub fn shade(a: [f32; 4], f: f32) -> [f32; 4] {
    [a[0] * f, a[1] * f, a[2] * f, a[3]]
}

pub const SAND: u32 = 0xE6C88A;
pub const WET_SAND: u32 = 0xB89B62;
pub const GRASS: u32 = 0x86B44E;
pub const GRASS_DARK: u32 = 0x5F9440;
pub const ROCK: u32 = 0x8C8379;
pub const ROCK_DARK: u32 = 0x6A635C;
pub const SEABED: u32 = 0x9C8A5E;

pub const DEEP: u32 = 0x08405E;
pub const MID: u32 = 0x0E7088;
pub const SHALLOW: u32 = 0x2AAAA2;
pub const FOAM: u32 = 0xF2F7F7;
pub const CREST: u32 = 0x45C2B5;
