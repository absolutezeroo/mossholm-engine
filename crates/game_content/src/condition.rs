//! What a file asks of a block's state, one property at a time: `{ "lit": true, "level": [1, 2] }`.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, SeqAccess, Visitor};

/// The values a condition accepts for one property: one value (`true`, `3`, `"north"`) or a
/// list of them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Condition(pub Vec<String>);

impl<'de> Deserialize<'de> for Condition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Values;

        impl<'de> Visitor<'de> for Values {
            type Value = Condition;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a property value (a boolean, an integer, a text) or a list of them")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Condition, E> {
                Ok(Condition(vec![value.to_string()]))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Condition, E> {
                Ok(Condition(vec![value.to_string()]))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Condition, E> {
                Ok(Condition(vec![value.to_string()]))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Condition, E> {
                Ok(Condition(vec![value.to_owned()]))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Condition, A::Error> {
                let mut values = Vec::new();
                while let Some(Scalar(Condition(one))) = seq.next_element::<Scalar>()? {
                    if values.len() >= game_voxel::registry::MAX_STATES_PER_BLOCK {
                        return Err(de::Error::custom("more values than a property has"));
                    }
                    values.extend(one);
                }
                Ok(Condition(values))
            }
        }

        deserializer.deserialize_any(Values)
    }
}

/// One value of a condition's list (never a list itself).
struct Scalar(Condition);

impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let condition = Condition::deserialize(deserializer)?;
        if condition.0.len() == 1 {
            Ok(Scalar(condition))
        } else {
            Err(de::Error::custom("a list inside a condition's list"))
        }
    }
}
