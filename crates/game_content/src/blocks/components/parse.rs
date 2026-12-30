//! The two-pass read of a block file: the file once, with each component kept as
//! its raw text (a slice of the file, `ron::value::RawValue`), then each component parsed
//! alone, its error's position moved back into the file. serde stops at a document's first
//! error; this way every bad component of a file is reported, each at its own line and column.

use std::collections::BTreeMap;
use std::fmt;

use ron::value::RawValue;
use serde::Deserialize;
use serde::de::{self, Deserializer, SeqAccess, Visitor};

use super::{
    Component, FluidOutcome, FluidOutcomes, MAX_COMPONENT_BYTES, MAX_FLUID_OUTCOMES,
    MAX_PARAM_DEPTH, Permutation, Placed, ScriptParam,
};
use crate::ContentError;
use crate::blocks::properties::PropertyKind;

/// `blocks/<name>.ron`: the block `pack:name`.
// Its components are unread: what serde checks in one pass (fields, types, unknown fields),
// positioned by `ron` as before.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::blocks) struct BlockFile<'a> {
    /// Whether it stops bodies and holds what is placed on it.
    #[serde(default = "yes")]
    pub solid: bool,
    /// Whether it hides the faces of the blocks it touches, and darkens the corners beside it.
    #[serde(default = "yes")]
    pub opaque: bool,
    /// Whether players may break it.
    #[serde(default = "yes")]
    pub breakable: bool,
    /// Whether players may place it.
    #[serde(default = "yes")]
    pub placeable: bool,
    /// Whether an item places it.
    #[serde(default)]
    pub item: crate::blocks::BlockItem,
    /// What mining it takes; left out, it breaks at once.
    #[serde(default, deserialize_with = "some")]
    pub mining: Option<MiningFile>,
    /// What it gives when it goes: `itself` (when left out), `nothing`, `table("pack:name")`, a file of
    /// `crafting/loot/` that several blocks share, or a list. A block whose `mining` requires its tool gives
    /// nothing without it.
    #[serde(default, borrow, deserialize_with = "some")]
    pub drops: Option<&'a RawValue>,
    /// The render bucket (ADR 0022 stage D): `opaque` when left out.
    #[serde(default)]
    pub render: crate::blocks::Render,
    /// Its colour on maps, red, green and blue; in the world its textures show.
    pub color: [u8; 3],
    /// Its properties and the values of each: a state for every combination.
    #[serde(default)]
    pub properties: BTreeMap<String, PropertyKind>,
    /// The value of each property in the state it is placed in.
    #[serde(default)]
    pub default: BTreeMap<String, String>,
    /// Full names of the blocks it replaces, in worlds saved with an older pack.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Properties that changed name: the former name of each, and the one it has today. A former name is no
    /// property of the block any more.
    #[serde(default)]
    pub property_aliases: BTreeMap<String, String>,
    /// For a property, by the name it has today, its values that are gone and the one that takes the place of
    /// each.
    #[serde(default)]
    pub value_aliases: BTreeMap<String, BTreeMap<String, String>>,
    /// The groups of blocks it is in (`namespace:name`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// What it does, in every state.
    #[serde(default, borrow)]
    pub components: Vec<&'a RawValue>,
    /// What some of its states do differently.
    #[serde(default, borrow)]
    pub permutations: Vec<PermutationFile<'a>>,
}

fn yes() -> bool {
    true
}

/// A field that may be left out, written without `Some(...)` when it is there.
fn some<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    value: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

/// `mining: (ticks: 40, tool: "ns:class", tier: 1, requires_tool: true, wrong_tool: 300)`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::blocks) struct MiningFile {
    /// How long it takes by hand, in ticks (30 a second), 1 to 6000.
    ticks: u16,
    /// The class of tool it wants (`namespace:name`); left out, a hand is as good as any.
    #[serde(default, deserialize_with = "some")]
    tool: Option<String>,
    /// The least tier of that class it yields to, with `requires_tool`.
    #[serde(default)]
    tier: u8,
    /// Without such a tool it still breaks, and yields nothing.
    #[serde(default)]
    requires_tool: bool,
    /// What `ticks` is multiplied by without a tool of its class, in percent, 100 to 10000 (300).
    #[serde(default, deserialize_with = "some")]
    wrong_tool: Option<u16>,
}

impl From<MiningFile> for game_voxel::mining::Mining {
    fn from(file: MiningFile) -> Self {
        Self {
            ticks: file.ticks,
            tool: file.tool,
            tier: file.tier,
            requires_tool: file.requires_tool,
            wrong_tool: file
                .wrong_tool
                .unwrap_or(game_voxel::mining::DEFAULT_WRONG_TOOL_PERCENT),
        }
    }
}

/// A permutation with its components unread.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::blocks) struct PermutationFile<'a> {
    pub when: BTreeMap<String, Condition>,
    #[serde(borrow)]
    pub components: Vec<&'a RawValue>,
}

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

impl<'de> Deserialize<'de> for FluidOutcomes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Outcomes;

        impl<'de> Visitor<'de> for Outcomes {
            type Value = FluidOutcomes;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a block's name, or a list of `(name: \"ns:block\", weight: 1)`")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<FluidOutcomes, E> {
                Ok(FluidOutcomes(vec![FluidOutcome {
                    name: value.to_owned(),
                    weight: 1,
                }]))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<FluidOutcomes, A::Error> {
                let mut outcomes = Vec::new();
                while let Some(outcome) = seq.next_element()? {
                    if outcomes.len() >= MAX_FLUID_OUTCOMES {
                        return Err(de::Error::custom(format!(
                            "a reaction gives more than {MAX_FLUID_OUTCOMES} things"
                        )));
                    }
                    outcomes.push(outcome);
                }
                Ok(FluidOutcomes(outcomes))
            }
        }

        deserializer.deserialize_any(Outcomes)
    }
}

/// A script's `params`: any RON value but floats, characters, bytes, options and units,
/// maps keyed by text, at most [`MAX_PARAM_DEPTH`] deep. Its errors are spanned over the
/// value by `ron`.
pub(super) fn script_params<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ScriptParam, D::Error> {
    let value = ron::Value::deserialize(deserializer)?;
    param(value, 1).map_err(de::Error::custom)
}

fn param(value: ron::Value, depth: usize) -> Result<ScriptParam, String> {
    if depth > MAX_PARAM_DEPTH {
        return Err(format!("params nest deeper than {MAX_PARAM_DEPTH}"));
    }
    match value {
        ron::Value::Bool(value) => Ok(ScriptParam::Bool(value)),
        ron::Value::String(text) => Ok(ScriptParam::Text(text)),
        ron::Value::Number(number) => integer(number).map(ScriptParam::Int),
        ron::Value::Seq(values) => values
            .into_iter()
            .map(|value| param(value, depth + 1))
            .collect::<Result<_, _>>()
            .map(ScriptParam::List),
        ron::Value::Map(map) => {
            let mut params = BTreeMap::new();
            for (key, value) in map {
                let ron::Value::String(key) = key else {
                    return Err("a params map is keyed by texts".to_owned());
                };
                params.insert(key, param(value, depth + 1)?);
            }
            Ok(ScriptParam::Map(params))
        }
        ron::Value::Char(_) | ron::Value::Bytes(_) | ron::Value::Option(_) | ron::Value::Unit => {
            Err("params hold booleans, integers, texts, lists and maps only".to_owned())
        }
    }
}

/// An integer `ron` read; a float, or one past `i64`, is refused (ADR 0013: no float).
fn integer(number: ron::value::Number) -> Result<i64, String> {
    use ron::value::Number;
    let refused = || "params hold integers within i64, never floats".to_owned();
    match number {
        Number::I8(value) => Ok(i64::from(value)),
        Number::I16(value) => Ok(i64::from(value)),
        Number::I32(value) => Ok(i64::from(value)),
        Number::I64(value) => Ok(value),
        Number::U8(value) => Ok(i64::from(value)),
        Number::U16(value) => Ok(i64::from(value)),
        Number::U32(value) => Ok(i64::from(value)),
        Number::U64(value) => i64::try_from(value).map_err(|_| refused()),
        // Floats, and variants a later `ron` may add.
        _ => Err(refused()),
    }
}

/// The components and permutations of a file whose shell parsed: each component parsed
/// alone and placed, every error collected with its position in `src`.
pub(in crate::blocks) fn components_of(
    file: &str,
    src: &str,
    components: &[&RawValue],
    permutations: Vec<PermutationFile<'_>>,
) -> Result<(Vec<Placed>, Vec<Permutation>), Vec<ContentError>> {
    let mut errors = Vec::new();
    let root = placed_list(file, src, "components", components, &mut errors);
    let permutations: Vec<Permutation> = permutations
        .into_iter()
        .enumerate()
        .map(|(index, permutation)| Permutation {
            when: permutation
                .when
                .into_iter()
                .map(|(property, Condition(values))| (property, values))
                .collect(),
            components: placed_list(
                file,
                src,
                &format!("permutations[{index}].components"),
                &permutation.components,
                &mut errors,
            ),
        })
        .collect();
    if errors.is_empty() {
        Ok((root, permutations))
    } else {
        Err(errors)
    }
}

/// One component's text parsed alone: `RawValue::into_rust` with `implicit_some`, so an
/// optional field is written `shape(collision: full)`, not `Some(full)`. An error's
/// position starts at the text's own 1:1.
pub(super) fn parse_component(text: &str) -> ron::error::SpannedResult<Component> {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(text)
}

fn placed_list(
    file: &str,
    src: &str,
    list_at: &str,
    raws: &[&RawValue],
    errors: &mut Vec<ContentError>,
) -> Vec<Placed> {
    let mut placed = Vec::with_capacity(raws.len());
    for (index, raw) in raws.iter().enumerate() {
        let raw = raw.trim();
        let (line, col) = start_of(src, raw.get_ron());
        let error = |line, col, message| ContentError::Component {
            file: file.to_owned(),
            line,
            col,
            at: format!("{list_at}[{index}]"),
            message,
        };
        let text = raw.get_ron();
        if text.len() > MAX_COMPONENT_BYTES {
            errors.push(error(
                line,
                col,
                format!(
                    "{} bytes, past the {MAX_COMPONENT_BYTES} a component may take",
                    text.len()
                ),
            ));
            continue;
        }
        match parse_component(raw.get_ron()) {
            Ok(component) => placed.push(Placed {
                component,
                line,
                col,
                text: super::written::canonical(text),
            }),
            Err(spanned) => {
                // A position inside the component, from its own 1:1.
                let (at_line, at_col) = (spanned.span.start.line, spanned.span.start.col);
                let (line, col) = if at_line <= 1 {
                    (line, col + at_col.saturating_sub(1))
                } else {
                    (line + at_line - 1, at_col)
                };
                errors.push(error(line, col, spanned.code.to_string()));
            }
        }
    }
    placed
}

/// The 1-based line and column where `slice` starts in `src` (a column counts characters);
/// `(0, 0)` if `slice` is not a part of `src`, which `ron` never gives.
pub(in crate::blocks) fn start_of(src: &str, slice: &str) -> (usize, usize) {
    let offset = (slice.as_ptr() as usize).wrapping_sub(src.as_ptr() as usize);
    let Some(before) = src.get(..offset).filter(|_| offset <= src.len()) else {
        return (0, 0);
    };
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let col = before
        .get(line_start..)
        .map_or(0, |text| text.chars().count())
        + 1;
    (line, col)
}
