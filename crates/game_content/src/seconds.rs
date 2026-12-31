//! Durations as packs write them, in seconds with decimals, kept as whole milliseconds.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, de::Error};

/// The milliseconds a duration of a work or of what burns may last: a twentieth of a second to a day.
pub const WORK_MS: RangeInclusive<u32> = 50..=86_400_000;
/// The milliseconds a wait before something may be done may last: none at all to a minute.
pub const WAIT_MS: RangeInclusive<u32> = 0..=60_000;

fn in_ms<E: Error>(seconds: f64, within: &RangeInclusive<u32>) -> Result<u32, E> {
    let ms = (seconds * 1000.0).round();
    let (least, most) = (f64::from(*within.start()), f64::from(*within.end()));
    if (least..=most).contains(&ms) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number within a range of `u32`, which a NaN is not"
        )]
        Ok(ms as u32)
    } else {
        Err(E::custom(format!(
            "{seconds} is not from {} to {} seconds",
            least / 1000.0,
            most / 1000.0
        )))
    }
}

/// So many seconds, in milliseconds.
pub(crate) fn seconds<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    in_ms(f64::deserialize(from)?, &WORK_MS)
}

/// As [`seconds`], for what may be left out.
pub(crate) fn seconds_or_none<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    let seconds = Option::<f64>::deserialize(from)?;
    seconds.map(|seconds| in_ms(seconds, &WORK_MS)).transpose()
}

/// A wait of so many seconds, in milliseconds, for what may be left out.
pub(crate) fn wait_or_none<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    let seconds = Option::<f64>::deserialize(from)?;
    seconds.map(|seconds| in_ms(seconds, &WAIT_MS)).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_is_in_milliseconds_and_bounded() {
        let ms = |seconds| in_ms::<ron::Error>(seconds, &WORK_MS).ok();
        assert_eq!(ms(10.0), Some(10_000));
        assert_eq!(ms(0.05), Some(50));
        assert_eq!(ms(86_400.0), Some(86_400_000));
        for wrong in [0.0, -1.0, 0.04, 86_401.0, f64::NAN, f64::INFINITY] {
            assert_eq!(ms(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_wait_may_be_none_and_a_minute_at_most() {
        let ms = |seconds| in_ms::<ron::Error>(seconds, &WAIT_MS).ok();
        assert_eq!(ms(0.0), Some(0));
        assert_eq!(ms(0.5), Some(500));
        assert_eq!(ms(60.0), Some(60_000));
        for wrong in [-0.1, 60.1, f64::NAN, f64::INFINITY] {
            assert_eq!(ms(wrong), None, "{wrong}");
        }
    }
}
