//! The `becomes` component (ADR 0033, amendment of 2026-12-23): the block left in the place of
//! one that goes, by what took it. Compiled into the registry
//! ([`BlockTypeDef::remains`](game_voxel::registry::BlockTypeDef)), since a player's break is predicted.

use game_voxel::{
    AIR_NAME,
    registry::{Loss, Remains},
};

use super::multi_cell::{cells_of, same_cells};
use super::{Component, Named, Placed, Turned};
use crate::ContentError;
use crate::blocks::BlockEntry;

/// Its fields that name a block, by [`Loss`].
const FIELDS: [&str; 3] = ["on_break", "on_wash", "on_unsupported"];

/// The names it holds, by [`Loss`], and whether they keep the properties both blocks have.
fn named(component: &Component) -> Option<([Option<&String>; 3], bool)> {
    let Component::Becomes {
        on_break,
        on_wash,
        on_unsupported,
        keeps,
    } = component
    else {
        return None;
    };
    let names = [on_break.as_ref(), on_wash.as_ref(), on_unsupported.as_ref()];
    Some((names, keeps.unwrap_or(true)))
}

/// What `block` leaves in its place, `None` when it names nothing (reported by [`problems`]).
pub(in crate::blocks) fn type_remains(block: &BlockEntry) -> Option<Remains> {
    let (names, keeps) = block
        .components
        .iter()
        .find_map(|placed| named(&placed.component))?;
    names.iter().any(Option::is_some).then(|| Remains {
        left: names.map(Option::<&String>::cloned),
        keeps,
    })
}

/// What is wrong with a `becomes` component of `block`, but for the blocks it names
/// ([`name_problems`]): a field for a loss the block never has would do nothing.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Some((names, _)) = named(component) else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if names.iter().all(Option::is_none) {
        problems.push(
            "`becomes` names no block: give it `on_break`, `on_wash` or `on_unsupported`"
                .to_owned(),
        );
    }
    let has = |name: &str| {
        let lists = block.permutations.iter().map(|one| &one.components);
        std::iter::once(&block.components)
            .chain(lists)
            .flatten()
            .any(|placed| placed.component.name() == name)
    };
    let named = |loss: Loss| names.get(loss as usize).is_some_and(Option::is_some);
    if named(Loss::Broken) && !block.breakable {
        problems.push("`on_break` on a block no player breaks (`breakable: false`)".to_owned());
    }
    if named(Loss::Washed) && !has("floodable") {
        problems.push("`on_wash` on a block no fluid washes away: it needs `floodable`".to_owned());
    }
    if named(Loss::Unsupported) && !has("requires_support") {
        problems.push(
            "`on_unsupported` on a block nothing holds up: it needs `requires_support`".to_owned(),
        );
    }
    problems
}

/// What the losses of every pack's blocks turn into what, but for a player's break: those come by
/// themselves, so a block they lead back to would be written again for ever.
pub(in crate::blocks) fn losses<'a>(blocks: impl Iterator<Item = &'a BlockEntry>) -> Turned {
    let mut turned = Turned::default();
    for block in blocks {
        let names = block
            .components
            .iter()
            .filter_map(|placed| named(&placed.component))
            .flat_map(|([_, washed, unsupported], _)| [washed, unsupported]);
        for name in names.flatten() {
            turned.add(&block.name, name);
        }
    }
    turned
}

/// What is wrong with the blocks a `becomes` of `block` names, once every pack is loaded (`known`
/// answers what a name is, `None` for no block; `losses` what every block's leave): a pack may
/// name another's.
pub(in crate::blocks) fn name_problems<'a>(
    block: &BlockEntry,
    known: impl Fn(&str) -> Option<Named<'a>>,
    losses: &Turned,
) -> Vec<ContentError> {
    let problem = |field: &str, name: &str, keeps: bool| match known(name) {
        None => Some("which is no block of the packs"),
        Some(_) if name == AIR_NAME => Some("which is nothing: leave the field out"),
        Some(_) if name == block.name => Some("the block itself"),
        Some(other) if other.fluid => Some("a fluid, which lies in a layer of its own"),
        // ADR 0056: only a player's break takes every part at once, so only it may leave a whole
        // block of several cells, one part in the place of each.
        Some(other) if cells_of(other.block).is_some() => match field {
            "on_break" if keeps && same_cells(block, other.block) => None,
            "on_break" => Some(
                "a block of several cells: it needs `keeps`, and the same `multi_cell` cells, \
                 `orientable` and `half` on both",
            ),
            _ => Some("a block of several cells, which only a player's break leaves whole"),
        },
        // Washed away in its turn, the two could go round for ever.
        Some(other) if field == "on_wash" && other.floodable => {
            Some("which a fluid washes away too: what a wash leaves stays")
        }
        Some(_) if field != "on_break" && losses.leads(name, &block.name) => {
            Some("whose own losses leave this block again: they would go on for ever")
        }
        Some(_) => None,
    };
    let at = |placed: &Placed, message: String| ContentError::Component {
        file: block.file.clone(),
        line: placed.line,
        col: placed.col,
        at: "becomes".to_owned(),
        message,
    };
    block
        .components
        .iter()
        .filter_map(|placed| Some((placed, named(&placed.component)?)))
        .flat_map(|(placed, (names, keeps))| {
            let fields = FIELDS.into_iter().zip(names);
            fields.map(move |(field, name)| (placed, field, name, keeps))
        })
        .filter_map(|(placed, field, name, keeps)| {
            let name = name?;
            let why = problem(field, name, keeps)?;
            Some(at(placed, format!("`{field}` names `{name}`, {why}")))
        })
        .collect()
}
