//! The units of a body's file (ADR 0055): an author writes blocks, blocks per second and shares as
//! decimals, [`Body`](super::Body) holds integers. Those integers are also what the snapshot
//! carries: a format that is not for people (postcard) reads and writes them as they are.

use game_voxel::SUB_BLOCK_UNITS;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// Past anything a field may hold, in its integer's units: a larger number, an infinity or a NaN
/// is refused here, before it is made an integer.
const LARGEST: f64 = 1e9;

fn scaled<'de, D, T>(deserializer: D, units: f64) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + TryFrom<i64>,
{
    if !deserializer.is_human_readable() {
        return Option::<T>::deserialize(deserializer);
    }
    let Some(value) = Option::<f64>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let units = (value * units).round();
    let whole = if units.abs() <= LARGEST {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of at most `LARGEST`, which a NaN is not"
        )]
        T::try_from(units as i64).ok()
    } else {
        None
    };
    // What fits its integer is judged by `Body::out_of_range`, which knows the range.
    whole
        .map(Some)
        .ok_or_else(|| D::Error::custom(format!("{value} is far out of what this field may be")))
}

/// Blocks, in 1/4096.
pub(super) fn blocks<'de, D: Deserializer<'de>>(from: D) -> Result<Option<i32>, D::Error> {
    scaled(from, f64::from(SUB_BLOCK_UNITS))
}

/// A width in blocks, as its half in 1/4096.
pub(super) fn half_blocks<'de, D: Deserializer<'de>>(from: D) -> Result<Option<i32>, D::Error> {
    scaled(from, f64::from(SUB_BLOCK_UNITS / 2))
}

/// Blocks per second, or a share of another value, in thousandths.
pub(super) fn thousandths<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + TryFrom<i64>,
{
    scaled(from, 1000.0)
}
