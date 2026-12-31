//! What scripts read and set of the inputs of a screen: by the names of its file, and a row by its id, where the engine
//! goes by places and numbers ([`crate::screens`]). A kind of input to come has its line in [`param`] and in [`value`],
//! and nothing else here. What a value takes is [`number`], [`flag`] and [`text`], and one that shows an item
//! [`shown_item`].

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use game_content::blocks::ScriptParam;
use game_content::screens::{InputDef, InputKind, ScreenDef, ScreenDefs, ValueKind};
use game_protocol::{BoundedText, InputValue, ScreenValue};
use game_voxel::ItemTypeId;

use crate::screens::{Held, Lists, Looking, OnScreen, ScreenSession};

/// `held` as a script has it: the key of the option, for a choice; the id of the row, nothing while none is chosen.
pub(super) fn param(input: &InputDef, held: &Held) -> Option<ScriptParam> {
    match held {
        Held::Choice(option) => {
            let key = input.options().get(usize::from(*option))?;
            Some(ScriptParam::Text(key.clone()))
        }
        Held::Row(id) => id.clone().map(ScriptParam::Text),
    }
}

/// What a script gave, as `input` of the open screen holds it; `None` for what it does not take.
fn value(
    (shown, session): (OnScreen<'_>, &ScreenSession),
    input: &InputDef,
    param: Option<&ScriptParam>,
) -> Option<InputValue> {
    match (&input.kind, param) {
        (InputKind::Choice { options, .. }, Some(ScriptParam::Text(key))) => {
            place_of(options, key).map(InputValue::Choice)
        }
        (InputKind::Row { .. }, None) => Some(InputValue::Row(None)),
        (InputKind::Row { .. }, Some(ScriptParam::Text(id))) => {
            let row = session.row_named(shown, input, id)?;
            Some(InputValue::Row(Some(row)))
        }
        _ => None,
    }
}

pub(super) fn place_of(names: &[String], name: &str) -> Option<u8> {
    let at = names.iter().position(|held| held == name)?;
    u8::try_from(at).ok()
}

/// What an input of the open screen holds, for the length of the scripts' calls.
enum Holds {
    Is(ScriptParam),
    /// The row of that number, in what the player looks at. Which it is, and whether it is there still, is looked up as
    /// a script asks: another script may just have taken it away.
    Row(Looking, u64),
}

/// The screen a player has open.
pub(super) struct Shown {
    /// `pack:name`.
    pub name: String,
    /// By name; nothing for one that holds no row.
    inputs: BTreeMap<String, Holds>,
}

impl Shown {
    pub fn of(defs: &ScreenDefs, session: Option<&ScreenSession>) -> Option<Self> {
        let session = session?;
        let (name, definition) = defs.get(session.current()?)?;
        let inputs = (0..).zip(&definition.inputs).filter_map(|(place, input)| {
            let holds = match session.input(definition, place)? {
                InputValue::Choice(option) => Holds::Is(param(input, &Held::Choice(option))?),
                InputValue::Row(row) => Holds::Row(*session.rows_of(definition, input)?, row?.0),
            };
            Some((input.name.clone(), holds))
        });
        Some(Self {
            name: name.to_owned(),
            inputs: inputs.collect(),
        })
    }

    /// What the input of that name holds, `lists` being those of the server.
    pub fn input(&self, lists: &Lists, name: &str) -> Option<ScriptParam> {
        match self.inputs.get(name)? {
            Holds::Is(param) => Some(param.clone()),
            Holds::Row(looking, row) => {
                let id = lists.row(looking, *row)?;
                Some(ScriptParam::Text(id.to_owned()))
            }
        }
    }

    /// The same where the lists are not at hand: a row is what it is now.
    pub fn settled(self, lists: &Lists) -> Self {
        let settle = |name: &String| Some((name.clone(), Holds::Is(self.input(lists, name)?)));
        let inputs = self.inputs.keys().filter_map(settle).collect();
        Self {
            name: self.name,
            inputs,
        }
    }
}

/// What the inputs of `definition` hold by name, `held` being theirs in its order: those that hold something.
pub(super) fn named(definition: &ScreenDef, held: &[Held]) -> BTreeMap<String, ScriptParam> {
    (definition.inputs.iter().zip(held))
        .filter_map(|(input, held)| Some((input.name.clone(), param(input, held)?)))
        .collect()
}

fn found<'a>(definition: &'a ScreenDef, name: &str) -> Result<(u8, &'a InputDef), String> {
    let input = definition.input(name);
    input.ok_or_else(|| format!("the screen has no input {name:?}"))
}

/// Sets the input `name` of the open screen, that of `shown`; no row is chosen without `to`.
pub(super) fn set(
    (shown, session): (OnScreen<'_>, &mut ScreenSession),
    name: &str,
    to: Option<&ScriptParam>,
) -> Result<(), String> {
    let (place, input) = found(shown.definition, name)?;
    let to = value((shown, &*session), input, to);
    let to = to.ok_or("the input does not take that value, or its list has no such row")?;
    let done = session.set_input(shown, place, &to);
    done.then_some(())
        .ok_or_else(|| "too much told in this tick".to_owned())
}

/// Refuses an option of the input `name` for `reason`, or allows it without one.
pub(super) fn refuse(
    (definition, session): (&ScreenDef, &mut ScreenSession),
    (name, option): (&str, &str),
    reason: Option<&str>,
) -> Result<(), String> {
    let (place, input) = found(definition, name)?;
    let option = place_of(input.options(), option)
        .ok_or_else(|| format!("the input has no option {option:?}"))?;
    let reason = match reason {
        Some(reason) => Some(
            place_of(&input.reasons, reason)
                .ok_or_else(|| format!("the input has no reason {reason:?}"))?,
        ),
        None => None,
    };
    let done = session.refuse_option(definition, (place, option), reason);
    done.then_some(())
        .ok_or_else(|| "too much told in this tick".to_owned())
}

/// `number` as a value of that kind holds it; `None` for one of another kind, or past its bounds.
pub(super) fn number(kind: ValueKind, number: i32) -> Option<ScreenValue> {
    let ValueKind::Number { min, max } = kind else {
        return None;
    };
    (min..=max)
        .contains(&number)
        .then_some(ScreenValue::Number(number))
}

/// As [`number`].
pub(super) fn flag(kind: ValueKind, flag: bool) -> Option<ScreenValue> {
    (kind == ValueKind::Flag).then_some(ScreenValue::Flag(flag))
}

/// As [`number`].
pub(super) fn text(kind: ValueKind, text: &str) -> Option<ScreenValue> {
    let ValueKind::Text { max_length } = kind else {
        return None;
    };
    let fits = text.chars().count() <= usize::from(max_length);
    fits.then(|| BoundedText::new(text))
        .flatten()
        .map(ScreenValue::Text)
}

/// What a script asks to show: `count` of the item named `item`, which `id_of` finds; nothing without a name,
/// and `count` is then not looked at.
pub(super) fn shown_item(
    item: Option<&str>,
    count: u32,
    id_of: impl FnOnce(&str) -> Option<ItemTypeId>,
) -> Result<Option<(ItemTypeId, NonZeroU16)>, &'static str> {
    let Some(name) = item else {
        return Ok(None);
    };
    let count = u16::try_from(count).ok().and_then(NonZeroU16::new);
    let shown = id_of(name).zip(count);
    shown.map(Some).ok_or("no such item, or no count of it")
}

#[cfg(test)]
mod tests;
