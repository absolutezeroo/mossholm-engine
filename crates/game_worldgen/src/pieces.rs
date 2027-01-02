//! What is drawn once for each piece of the land, such as who lives there: numbers that come from the world's seed, a
//! name and the piece alone. The server gives by them when the land is first seen, and a map shows beforehand
//! where. No chunk reads them.

use crate::hash::splitmix64;

/// How many chunks a side a piece of land has.
pub const PIECE: i32 = 2;
/// How many places of a piece are tried before none is found.
pub const PIECE_TRIES: u32 = 4;
/// How far from the sides of its chunk column a place is, in blocks: what comes beside it is in that column too.
pub const PIECE_MARGIN: i32 = 4;

/// Blocks along the side of a chunk column.
const SIDE: i32 = game_voxel::CHUNK_SIZE;

/// The seed of what is drawn for `name` in the `piece`, in a world of this `seed`. Names draw apart: a new one changes
/// nothing of what the others give.
#[must_use]
pub fn piece_seed(seed: u64, name: &str, (x, z): (i32, i32)) -> u64 {
    let place = (u64::from(x.cast_unsigned()) << 32) | u64::from(z.cast_unsigned());
    let name = (name.bytes()).fold(seed, |hash, byte| splitmix64(hash ^ u64::from(byte)));
    name ^ splitmix64(place)
}

/// Numbers drawn one after the other, a row of its own for each seed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Draws(u64);

impl Draws {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(splitmix64(seed))
    }

    /// Those of a piece that has something, one piece in so many; `None` for the others. `seed`: [`piece_seed`].
    #[must_use]
    pub fn of_one_in(seed: u64, one_in: u32) -> Option<Self> {
        let mut draws = Self::new(seed);
        (draws.below(one_in) == 0).then_some(draws)
    }

    fn next(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }

    /// Under `most`; 0 when that is 0.
    pub fn below(&mut self, most: u32) -> u32 {
        u32::try_from(self.next() % u64::from(most.max(1))).unwrap_or(0)
    }

    /// From `least` to `most`, both included.
    pub fn within(&mut self, least: i32, most: i32) -> i32 {
        let wide = most.abs_diff(least).saturating_add(1);
        least.saturating_add_unsigned(self.below(wide))
    }

    /// How many of a group, from the least to the most.
    pub fn between(&mut self, (least, most): (u8, u8)) -> u32 {
        u32::from(least) + self.below(u32::from(most.saturating_sub(least)) + 1)
    }

    /// From 0 to 1, 1 excluded.
    pub fn share(&mut self) -> f32 {
        // 24 bits: what an `f32` holds exactly.
        (self.next() >> 40) as f32 / (1_u32 << 24) as f32
    }

    pub fn yaw(&mut self) -> u16 {
        // The high bits: `as` keeps the low ones of what is left.
        (self.next() >> 48) as u16
    }

    /// A block column of the piece `(x, z)`.
    pub fn place_in(&mut self, (x, z): (i32, i32)) -> (i32, i32) {
        let mut along = |piece: i32| {
            let chunk = (piece * PIECE + self.within(0, PIECE - 1)) * SIDE;
            chunk + self.within(PIECE_MARGIN, SIDE - 1 - PIECE_MARGIN)
        };
        (along(x), along(z))
    }
}

#[cfg(test)]
mod tests;
