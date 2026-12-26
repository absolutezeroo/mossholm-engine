//! The `interact` component (ADR 0041, amendment of 2026-12-22): its action, checked and
//! compiled into the table of what a press writes from each value ([`Interact`]), and its timed
//! revert, the server's alone ([`RevertRule`]).

use std::collections::BTreeSet;

use game_voxel::{
    interact::{Interact, SneakPress},
    registry::BlockTypeDef,
    shape::CellTurn,
};
use serde::Deserialize;

use super::{Component, state_values};
use crate::ContentError;
use crate::blocks::BlockEntry;
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::{LocalFace, turn_of};

/// What a press writes. Values are written as the state key shows them (`"true"`, `"2"`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum InteractAction {
    /// The other value of a `bool` property.
    Toggle,
    /// The next value: of the property's own order, or of `values` (at least two; a press does
    /// nothing from a value left out). After the last, the first again, or nothing with
    /// `wraps: false`.
    Cycle {
        #[serde(default)]
        values: Vec<String>,
        #[serde(default = "yes")]
        wraps: bool,
    },
    /// `value`, from every other value or only from those of `from`.
    Set {
        value: String,
        #[serde(default)]
        from: Vec<String>,
    },
    /// Nothing: the block answers to the press and stays as it is, for a mod's script to hear
    /// (ADR 0050, `blocks.on_used`) or a `responds` rule. Names no `property`, has no `revert`.
    Use,
}

const fn yes() -> bool {
    true
}

/// `interact`'s `revert`: some time after a press, the property goes back by itself.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractRevert {
    /// Milliseconds from the last press, [`MIN_REVERT_MS`] to [`MAX_REVERT_MS`].
    pub after_ms: u32,
    /// The value it goes back to, one a press answers from; the default state's when left out.
    #[serde(default)]
    pub to: Option<String>,
}

/// The shortest revert: under it a press and its undoing would reach a client together.
pub const MIN_REVERT_MS: u32 = 100;
/// The longest revert, a day. An unloaded block goes back as soon as it is loaded again, so a
/// long one is a bound, never a clock.
pub const MAX_REVERT_MS: u32 = 86_400_000;

/// A type's timed revert as the server reads it, by type name: never in the registry, its
/// snapshot or its hash. A client predicts the press alone, whose table says all of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RevertRule {
    pub after_ms: u32,
    /// The value gone back to; `None`: the default state's.
    pub to: Option<String>,
}

/// The type's timed revert, when its `interact` has one.
pub(in crate::blocks) fn type_revert(block: &BlockEntry) -> Option<RevertRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Interact {
                revert: Some(revert),
                ..
            } => Some(RevertRule {
                after_ms: revert.after_ms,
                to: revert.to.clone(),
            }),
            _ => None,
        })
}

/// `interact`'s `sneaking` as a file writes it ([`SneakPress`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sneaking {
    #[default]
    Refused,
    Either,
    Required,
}

/// The type's press, from its `interact`; each mistake an error at the component's line.
pub(in crate::blocks) fn type_interact(
    block: &BlockEntry,
    def: &BlockTypeDef,
) -> Result<Option<Interact>, Vec<ContentError>> {
    let Some((placed, property, action, faces, sneaking, revert)) = block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Interact {
                property,
                action,
                faces,
                sneaking,
                revert,
            } => Some((placed, property, action, faces, sneaking, revert)),
            _ => None,
        })
    else {
        return Ok(None);
    };
    let mut problems = Vec::new();
    let uses = *action == InteractAction::Use;
    if uses && !property.is_empty() {
        problems.push("`use` changes nothing: it names no `property`".to_owned());
    }
    if uses && revert.is_some() {
        problems.push("`use` changes nothing: it has no `revert`".to_owned());
    }
    let index = def.properties.iter().position(|one| one.name == *property);
    let next = match (block.properties.get(property), index) {
        _ if uses => Vec::new(),
        (Some(kind), Some(index)) => {
            let values = def.properties.get(index).map_or(&[][..], |one| &one.values);
            let mut next = next_values(property, action, kind, values, &mut problems);
            if let Some(revert) = revert {
                let default = def.default.get(index).copied().map(usize::from);
                undone(
                    property,
                    action,
                    revert,
                    values,
                    default,
                    &mut next,
                    &mut problems,
                );
            }
            next
        }
        _ => {
            problems.push(format!(
                "`interact` names `{property}`, which is no property declared in `properties`"
            ));
            Vec::new()
        }
    };
    if let Some(faces) = faces {
        if faces.is_empty() {
            problems.push("`faces` names no face: a press could never answer".to_owned());
        }
        for (at, face) in faces.iter().enumerate() {
            if faces.iter().take(at).any(|earlier| earlier == face) {
                problems.push(format!("`faces` names `{}` twice", face.name()));
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|message| ContentError::Component {
                file: block.file.clone(),
                line: placed.line,
                col: placed.col,
                at: "interact".to_owned(),
                message,
            })
            .collect());
    }
    let mask = |turn: CellTurn, faces: &[LocalFace]| {
        faces
            .iter()
            .fold(0, |mask, face| mask | 1 << turn.face(face.face()) as u8)
    };
    Ok(index
        .and_then(|index| u8::try_from(index).ok())
        .or(uses.then_some(Interact::NO_PROPERTY))
        .map(|property| Interact {
            property,
            next,
            faces: faces.as_ref().map_or_else(Vec::new, |faces| {
                (0..def.state_keys().len())
                    .map(|state| mask(turn_of(&state_values(def, state)), faces))
                    .collect()
            }),
            sneaking: match sneaking {
                Sneaking::Refused => SneakPress::Refused,
                Sneaking::Either => SneakPress::Either,
                Sneaking::Required => SneakPress::Required,
            },
        }))
}

/// What `revert` asks of a press: a delay in range, a value to go back to (`default` when it names
/// none), another than the one `set` writes. A `toggle` answers at rest only: a press never undoes
/// what goes back by itself. A press of a `cycle` starts the time again.
fn undone(
    property: &str,
    action: &InteractAction,
    revert: &InteractRevert,
    values: &[String],
    default: Option<usize>,
    next: &mut [Option<u8>],
    problems: &mut Vec<String>,
) {
    if !(MIN_REVERT_MS..=MAX_REVERT_MS).contains(&revert.after_ms) {
        problems.push(format!(
            "`after_ms: {}` is out of {MIN_REVERT_MS} to {MAX_REVERT_MS} milliseconds",
            revert.after_ms
        ));
    }
    let rest = match &revert.to {
        Some(name) => numbers(property, std::slice::from_ref(name), values, problems)
            .first()
            .map(|&at| usize::from(at)),
        None => default,
    };
    let Some(rest) = rest else {
        return;
    };
    match action {
        InteractAction::Toggle => {
            for (from, to) in next.iter_mut().enumerate() {
                if from != rest {
                    *to = None;
                }
            }
        }
        InteractAction::Set { value, .. } if values.get(rest) == Some(value) => {
            problems.push(format!(
                "`revert` goes back to `{value}`, which is what `set` writes: name another in `to`"
            ));
        }
        // Refused before this.
        InteractAction::Use => {}
        InteractAction::Cycle { .. } | InteractAction::Set { .. } => {
            if problems.is_empty() && next.get(rest) == Some(&None) {
                problems.push(format!(
                    "`revert` goes back to `{}`, from which a press does nothing",
                    values.get(rest).map_or("", String::as_str)
                ));
            }
        }
    }
}

/// What `action` writes from each of `values`, the property's; what is wrong with it goes to
/// `problems`.
pub(super) fn next_values(
    property: &str,
    action: &InteractAction,
    kind: &PropertyKind,
    values: &[String],
    problems: &mut Vec<String>,
) -> Vec<Option<u8>> {
    let count = u8::try_from(values.len()).unwrap_or(u8::MAX);
    let mut next = vec![None; values.len()];
    let mut write = |from: u8, to: u8| {
        if from != to
            && let Some(slot) = next.get_mut(usize::from(from))
        {
            *slot = Some(to);
        }
    };
    match action {
        InteractAction::Toggle => {
            if matches!(kind, PropertyKind::Bool) {
                write(0, 1);
                write(1, 0);
            } else {
                problems.push(format!(
                    "`toggle` needs `{property}` to be a `bool`: use `cycle()` for other values"
                ));
            }
        }
        InteractAction::Cycle {
            values: chosen,
            wraps,
        } => {
            let order: Vec<u8> = if chosen.is_empty() {
                (0..count).collect()
            } else {
                numbers(property, chosen, values, problems)
            };
            if order.iter().collect::<BTreeSet<_>>().len() != order.len() {
                problems.push("`cycle` names a value twice".to_owned());
            } else if order.len() < 2 && (chosen.is_empty() || order.len() == chosen.len()) {
                problems.push("`cycle` needs two values at least".to_owned());
            }
            for pair in order.windows(2) {
                if let [from, to] = *pair {
                    write(from, to);
                }
            }
            if let (true, Some(first), Some(last)) = (*wraps, order.first(), order.last()) {
                write(*last, *first);
            }
        }
        InteractAction::Set { value, from } => {
            let to = numbers(property, std::slice::from_ref(value), values, problems)
                .first()
                .copied();
            let from: Vec<u8> = if from.is_empty() {
                (0..count).collect()
            } else {
                if from.contains(value) {
                    problems.push(format!("`set` writes `{value}` from itself"));
                }
                numbers(property, from, values, problems)
            };
            if let Some(to) = to {
                for from in from {
                    write(from, to);
                }
            }
        }
        // It changes nothing, and is no rule of any value.
        InteractAction::Use => {
            problems.push("`use` is an `interact`'s own action".to_owned());
        }
    }
    if problems.is_empty() && next.iter().all(Option::is_none) {
        problems.push("it would never change anything".to_owned());
    }
    next
}

/// The numbers of the values `named` among `values`, those of `property`; one it does not have
/// is a problem.
fn numbers(
    property: &str,
    named: &[String],
    values: &[String],
    problems: &mut Vec<String>,
) -> Vec<u8> {
    let mut found = Vec::with_capacity(named.len());
    for name in named {
        let at = values.iter().position(|one| one == name);
        match at.and_then(|at| u8::try_from(at).ok()) {
            Some(number) => found.push(number),
            None => problems.push(format!("`{name}` is no value of `{property}`")),
        }
    }
    found
}
