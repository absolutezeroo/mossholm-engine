//! Durations as packs write them, in seconds with decimals, kept as whole milliseconds.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, de::Error};

/// The milliseconds a duration of a work or of what burns may last: a twentieth of a second to a day.
pub const WORK_MS: RangeInclusive<u32> = 50..=86_400_000;

fn in_ms<E: Error>(seconds: f64) -> Result<u32, E> {
    let ms = (seconds * 1000.0).round();
    let (least, most) = (f64::from(*WORK_MS.start()), f64::from(*WORK_MS.end()));
    if (least..=most).contains(&ms) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number within `WORK_MS`, which a NaN is not"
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
    in_ms(f64::deserialize(from)?)
}

/// As [`seconds`], for what may be left out.
pub(crate) fn seconds_or_none<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    Option::<f64>::deserialize(from)?.map(in_ms).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_is_in_milliseconds_and_bounded() {
        let ms = |seconds| in_ms::<ron::Error>(seconds).ok();
        assert_eq!(ms(10.0), Some(10_000));
        assert_eq!(ms(0.05), Some(50));
        assert_eq!(ms(86_400.0), Some(86_400_000));
        for wrong in [0.0, -1.0, 0.04, 86_401.0, f64::NAN, f64::INFINITY] {
            assert_eq!(ms(wrong), None, "{wrong}");
        }
    }
}
