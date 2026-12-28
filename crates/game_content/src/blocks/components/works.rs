//! The `works` component (ADR 0092): a block that makes the recipes of its kinds of place by itself, out of
//! the slots of its own container. What it needs of the rest of the content is looked for once the screens
//! are read ([`working`]): the groups of its screen it takes from and gives to, and the values that show how
//! far it is. The server's alone.

use std::collections::BTreeMap;
use std::ops::{Range, RangeInclusive};

use super::{BlockEntry, Component};
use crate::screens::{ScreenDef, SlotHolder, ValueKind};

/// The percents a block may work at.
pub const WORK_SPEEDS: RangeInclusive<u16> = 1..=10_000;

pub(super) fn speed() -> u16 {
    100
}

pub(super) fn takes_ms() -> u32 {
    10_000
}

/// A value of a screen that shows how far something is: its place in the screen, and its bounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorkGauge {
    pub value: u8,
    pub min: i32,
    pub max: i32,
}

/// A block type's `works` component, its names looked up in its screen.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WorkingBlock {
    /// The kinds of place it is, as its input group `makes` them.
    pub makes: Vec<String>,
    /// How its input is laid, for recipes that have a shape.
    pub columns: u16,
    /// The slots of its container that a recipe takes from, gives to, and burns from.
    pub input: Range<u16>,
    pub output: Range<u16>,
    /// `None`: it needs nothing to burn.
    pub fuel: Option<Range<u16>>,
    /// In percent.
    pub speed: u16,
    /// What a recipe that says no time takes.
    pub takes_ms: u32,
    /// What its properties are while it works, by name; otherwise they are as in its default state.
    pub state: BTreeMap<String, String>,
    /// How much of the recipe is done.
    pub done: Option<WorkGauge>,
    /// How much is left of what burns.
    pub burning: Option<WorkGauge>,
}

/// The `works` of `block`, if it has one, with the `screen` its container shows; or all that is wrong
/// with it.
pub(in crate::blocks) fn working(
    block: &BlockEntry,
    screen: Option<&ScreenDef>,
) -> Option<Result<WorkingBlock, Vec<String>>> {
    let mut placed = block.components.iter();
    let works = placed.find_map(|placed| match &placed.component {
        Component::Works {
            input,
            output,
            fuel,
            speed,
            takes_ms,
            state,
            done,
            burning,
        } => Some((input, output, fuel, *speed, *takes_ms, state, done, burning)),
        _ => None,
    });
    let (input, output, fuel, speed, takes_ms, state, done, burning) = works?;
    // One without a container, or without its screen, is told already.
    let screen = screen?;
    let mut wrong = Vec::new();
    let mut group = |field: &str, name: &str| {
        let found = screen.group(name);
        let slots = found.and_then(|(group, slots)| {
            (group.from == SlotHolder::Block).then_some((group.makes.as_slice(), slots, group))
        });
        if slots.is_none() {
            wrong.push(format!(
                "`works`: `{field}: \"{name}\"` is no group `from: Block` of the block's screen"
            ));
        }
        slots
    };
    let input = group("input", input);
    let output = group("output", output);
    let burns = fuel.as_ref().map(|name| group("fuel", name));
    let slots = [&input, &output];
    let slots = slots.into_iter().chain(&burns).flatten();
    let mut starts: Vec<u16> = slots.map(|(_, slots, _)| slots.start).collect();
    let count = starts.len();
    starts.sort_unstable();
    starts.dedup();
    if starts.len() < count {
        wrong.push("`works`: `input`, `output` and `fuel` are groups of their own".to_owned());
    }
    if input.as_ref().is_some_and(|(makes, ..)| makes.is_empty()) {
        wrong.push(
            "`works`: the group of its `input` says the kinds of place it is, `makes: [..]`"
                .to_owned(),
        );
    }
    if !WORK_SPEEDS.contains(&speed) {
        let (least, most) = WORK_SPEEDS.into_inner();
        wrong.push(format!(
            "`works`: `speed: {speed}` is not from {least} to {most}, in percent"
        ));
    }
    if fuel.is_none() && burning.is_some() {
        wrong.push("`works`: `burning` shows its `fuel`, and it has none".to_owned());
    }
    let mut working = BTreeMap::new();
    for (property, value) in state {
        let known = block.properties.get(property);
        match value.0.as_slice() {
            [value] if known.is_some_and(|kind| kind.values().contains(value)) => {
                working.insert(property.clone(), value.clone());
            }
            _ => wrong.push(format!(
                "`works`: `state` gives `{property}` one of the values it has in the block's \
                 `properties`"
            )),
        }
    }
    let mut gauge = |field: &str, name: &Option<String>| {
        let name = name.as_ref()?;
        let mut values = (0..=u8::MAX).zip(&screen.values);
        let found = values.find_map(|(at, value)| match value.kind {
            ValueKind::Number { min, max } if &value.name == name => Some(WorkGauge {
                value: at,
                min,
                max,
            }),
            _ => None,
        });
        if found.is_none() {
            wrong.push(format!(
                "`works`: `{field}: \"{name}\"` is no value `Number` of the block's screen"
            ));
        }
        // It moves by itself, and an offer waits for a script to set what it commits to.
        if (screen.confirms.iter()).any(|confirm| confirm.of.contains(name)) {
            wrong.push(format!(
                "`works`: `{field}: \"{name}\"` is of a `confirms` of the block's screen, and no action commits \
                 to what moves by itself"
            ));
        }
        found
    };
    let (done, burning) = (gauge("done", done), gauge("burning", burning));
    if !wrong.is_empty() {
        return Some(Err(wrong));
    }
    let ((makes, input, group), (_, output, _)) = input.zip(output)?;
    Some(Ok(WorkingBlock {
        makes: makes.to_vec(),
        columns: group.width(),
        input,
        output,
        fuel: burns.flatten().map(|(_, slots, _)| slots),
        speed,
        takes_ms,
        state: working,
        done,
        burning,
    }))
}

#[cfg(test)]
mod tests;
