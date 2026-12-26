//! A number a file writes alone, or as the least and the most of what may be drawn.

use std::fmt;

use serde::de::{Deserialize, Deserializer, Error as _, SeqAccess, Visitor};

/// A number, `0.5`, or a pair of them, `(0.2, 0.8)`: each particle then has its own, drawn between the
/// two.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Between {
    pub least: f32,
    pub most: f32,
}

impl Between {
    #[must_use]
    pub const fn new(least: f32, most: f32) -> Self {
        Self { least, most }
    }

    /// One number.
    #[must_use]
    pub const fn one(value: f32) -> Self {
        Self::new(value, value)
    }

    /// The value `share` of the way from the least to the most.
    #[must_use]
    pub fn at(self, share: f32) -> f32 {
        self.least + (self.most - self.least) * share
    }
}

impl<'de> Deserialize<'de> for Between {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OneOrTwo;

        impl<'de> Visitor<'de> for OneOrTwo {
            type Value = Between;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number, or `(least, most)`")
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Between, E> {
                Ok(Between::one(value as f32))
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Between, E> {
                Ok(Between::one(value as f32))
            }

            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Between, E> {
                Ok(Between::one(value as f32))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Between, A::Error> {
                let mut next = || {
                    seq.next_element::<f32>()?
                        .ok_or_else(|| A::Error::custom("expected two numbers, `(least, most)`"))
                };
                Ok(Between::new(next()?, next()?))
            }
        }

        deserializer.deserialize_any(OneOrTwo)
    }
}
