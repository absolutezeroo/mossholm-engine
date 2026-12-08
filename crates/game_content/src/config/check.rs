//! Validation helpers run on the merged value, so no source can skip them.

use std::{fmt::Display, ops::RangeInclusive};

use super::{ConfigError, ConfigErrors, Sourced};

/// Pushes an error unless `value` is in `range`. NaN is never in range.
pub fn check_range<T: PartialOrd + Display>(
    field: &str,
    value: &Sourced<T>,
    range: RangeInclusive<T>,
    errors: &mut ConfigErrors,
) {
    if !range.contains(&value.value) {
        errors.push(ConfigError {
            field: field.to_owned(),
            origin: value.origin.clone(),
            message: format!(
                "{} is out of range: expected {} to {}",
                value.value,
                range.start(),
                range.end()
            ),
        });
    }
}

/// Pushes an error if `value` exceeds `ceiling`, a hard limit in code that bounds server work
/// (ADR 0020): a setting may lower it, never raise it. NaN is refused.
pub fn check_ceiling<T: PartialOrd + Display>(
    field: &str,
    value: &Sourced<T>,
    ceiling: T,
    errors: &mut ConfigErrors,
) {
    // `contains` rather than `value > ceiling`: a NaN compares false both ways and must fail.
    let allowed = ..=ceiling;
    if !allowed.contains(&value.value) {
        errors.push(ConfigError {
            field: field.to_owned(),
            origin: value.origin.clone(),
            message: format!(
                "{} exceeds the code ceiling {}: a setting may lower it, never raise it",
                value.value, allowed.end
            ),
        });
    }
}
