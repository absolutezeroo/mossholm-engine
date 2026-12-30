//! What scripts read and set of the inputs of a screen: by the names of its file, where the engine goes by places
//! ([`crate::screens`]). A kind of input to come has its line in [`param`] and in [`value`], and nothing else here.
//! What a value that shows an item takes is [`shown_item`].

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use game_content::blocks::ScriptParam;
use game_content::screens::{InputDef, ScreenDef, ScreenDefs};
use game_protocol::InputValue;
use game_voxel::ItemTypeId;

use crate::screens::{OnScreen, ScreenSession};

/// What each input of a screen holds, by name.
pub(super) type Inputs = BTreeMap<String, ScriptParam>;

/// `value` as a script has it: the key of the option, for a choice; nothing while no row is chosen.
pub(super) fn param(input: &InputDef, value: &InputValue) -> Option<ScriptParam> {
    match value {
        InputValue::Choice(option) => {
            let key = input.options().get(usize::from(*option))?;
            Some(ScriptParam::Text(key.clone()))
        }
        InputValue::Row(_) => None,
    }
}

/// What a script gave, as `input` holds it; `None` for what it does not take.
fn value(input: &InputDef, param: &ScriptParam) -> Option<InputValue> {
    let ScriptParam::Text(key) = param else {
        return None;
    };
    place_of(input.options(), key).map(InputValue::Choice)
}

fn place_of(names: &[String], name: &str) -> Option<u8> {
    let at = names.iter().position(|held| held == name)?;
    u8::try_from(at).ok()
}

/// The screen a player has open.
pub(super) struct Shown {
    /// `pack:name`.
    pub name: String,
    pub inputs: Inputs,
}

impl Shown {
    pub fn of(defs: &ScreenDefs, session: Option<&ScreenSession>) -> Option<Self> {
        let session = session?;
        let (name, definition) = defs.get(session.current()?)?;
        Some(Self {
            name: name.to_owned(),
            inputs: named(definition, &session.inputs(definition)),
        })
    }
}

/// What the inputs of `definition` hold, `held` being theirs in its order.
pub(super) fn named(definition: &ScreenDef, held: &[InputValue]) -> Inputs {
    (definition.inputs.iter().zip(held))
        .filter_map(|(input, held)| Some((input.name.clone(), param(input, held)?)))
        .collect()
}

fn found<'a>(definition: &'a ScreenDef, name: &str) -> Result<(u8, &'a InputDef), String> {
    let input = definition.input(name);
    input.ok_or_else(|| format!("the screen has no input {name:?}"))
}

/// Sets the input `name` of the open screen, that of `shown`.
pub(super) fn set(
    (shown, session): (OnScreen<'_>, &mut ScreenSession),
    name: &str,
    to: Option<&ScriptParam>,
) -> Result<(), String> {
    let (place, input) = found(shown.definition, name)?;
    let to = to.and_then(|to| value(input, to));
    let to = to.ok_or("the input does not take that value")?;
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
