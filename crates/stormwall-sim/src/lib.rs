//! Storm Wall, the engine-free half: a stretch of coast, the sea on it (the
//! `breakit-water` solver at full scale), the walls the player builds and
//! how the waves load and break them, storms, the build clock and the
//! town behind the wall. The Bevy game in `crates/stormwall` draws and
//! drives this. See `docs/stormwall.md`.

pub mod bodies;
pub mod coast;
pub mod game;
pub mod kit;
pub mod noise;
pub mod parts;
pub mod shore;
pub mod storm;
pub mod town;
pub mod walls;

pub use coast::{Coast, Ground, Harbour};
pub use game::{Game, Order, Phase, Plan, Report, Work};
pub use shore::{Shore, ShoreEvent, Tile};
pub use storm::Storm;
pub use town::Town;
pub use walls::{FailureMode, Materials, WallKind, WallSpec, CATALOGUE};
