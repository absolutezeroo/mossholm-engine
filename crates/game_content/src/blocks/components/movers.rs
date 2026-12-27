//! What goes in and out of a block that holds stacks without a player (ADR 0095): the `sides` of a
//! `container`, by which the blocks around it may put or take, and the two components of the blocks that move
//! stacks by themselves, `gathers` and `throws`. The groups of slots they name are looked for in the block's
//! own screen ([`group_problems`]), and the items once the packs' tags of items are read ([`load_moved`]). The
//! server's alone: it moves the stacks, and clients see what the containers hold.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use game_voxel::registry::BlockTypeDef;
use game_voxel::{BlockRegistry, shape::CellTurn};
use serde::Deserialize;

use super::responds::turns_of;
use super::senses::{box_problems, items_named, only_problems};
use super::{Component, every_component, of_state};
use crate::blocks::shapes::LocalFace;
use crate::blocks::{BlockEntry, LoadedPacks};
use crate::items::ItemTags;
use crate::screens::{ScreenDef, SlotHolder};
use crate::{ContentError, LoadError};

/// The most entries of a container's `sides`.
pub const MAX_CONTAINER_SIDES: usize = 16;
/// The most items a block moves at once.
pub const MAX_MOVED: u16 = 64;
/// The most times a block throws for one change of its state.
pub const MAX_THROWN_TIMES: u8 = 64;

/// What may pass by a side of a container without a player.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Passes {
    /// What another block puts there goes in.
    Put,
    /// Another block may take what is there.
    Take,
}

/// Some sides of a container, and the slots they lead to.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerSide {
    /// The block's own sides, turned with it: `up`, `down`, `front`, `back`, `left`, `right`.
    pub from: Vec<LocalFace>,
    /// The group `from: Block` of the block's screen that these sides lead to.
    pub group: String,
    /// `put`, `take`, or both.
    pub may: Vec<Passes>,
}

/// An entry of a container's `sides`, its group looked up.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SideRule {
    pub from: Vec<LocalFace>,
    pub slots: Range<u16>,
    pub put: bool,
    pub take: bool,
}

/// A type whose container has `sides`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SidedBlock {
    /// In the order of the file.
    pub sides: Vec<SideRule>,
    /// How each state is turned.
    pub turns: Vec<CellTurn>,
}

/// What a `gathers` or a `throws` moves, its group looked up.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MoveRule {
    /// The slots of the block's own container: those a `gathers` fills, those a `throws` empties.
    pub slots: Range<u16>,
    /// The sides where the other container stands, the first first.
    pub sides: Vec<LocalFace>,
    /// Where a `gathers` picks up what lies in the world, from its first cell to the one past its last,
    /// before the block is turned.
    pub cells: Option<[[i16; 3]; 2]>,
    /// Whether a `throws` throws into the world where no container stands.
    pub on_ground: bool,
    /// What the file names: items, or tags of them (`#pack:name`); empty: all.
    pub only: Vec<String>,
    /// The items these are, once [`load_moved`] looked for them; `None`: all.
    pub takes: Option<BTreeSet<String>>,
    /// The most items of one move.
    pub count: u16,
    pub every_ms: u32,
    /// How many times a `throws` does so when the block turns to such a state; `None`: as long as it is in it.
    pub times: Option<u8>,
}

/// A type that moves stacks by itself, by state index.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MovingBlock {
    pub gathers: Vec<Option<MoveRule>>,
    pub throws: Vec<Option<MoveRule>>,
    /// How each state is turned.
    pub turns: Vec<CellTurn>,
}

/// What the packs say of what moves without a player, by the name of the block.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Movers {
    pub blocks: BTreeMap<String, MovingBlock>,
    pub sides: BTreeMap<String, SidedBlock>,
}

/// One item, when a file does not say how many.
pub(super) const fn one() -> u16 {
    1
}

/// The milliseconds between two moves when a file does not say.
pub(super) const fn every_ms() -> u32 {
    400
}

/// What is wrong with a `gathers`, a `throws` or the `sides` of a `container` by itself: the groups and the
/// items they name are looked for later ([`group_problems`], [`load_moved`]).
pub(super) fn problems(component: &Component) -> Vec<String> {
    let mut problems = Vec::new();
    let twice = |field: &str, sides: &[LocalFace], problems: &mut Vec<String>| {
        for (at, side) in sides.iter().enumerate() {
            if sides.iter().take(at).any(|before| before == side) {
                problems.push(format!("`{field}` names `{}` twice", side.name()));
            }
        }
    };
    let counted = |count: u16, problems: &mut Vec<String>| {
        if !(1..=MAX_MOVED).contains(&count) {
            problems.push(format!("`count: {count}` is not from 1 to {MAX_MOVED}"));
        }
    };
    match component {
        Component::Container { sides, .. } => {
            if sides.len() > MAX_CONTAINER_SIDES {
                problems.push(format!(
                    "`sides` has {} entries, {MAX_CONTAINER_SIDES} at most",
                    sides.len()
                ));
            }
            for side in sides {
                if side.from.is_empty() {
                    problems.push("`from` names no side: it leads nowhere".to_owned());
                }
                if side.may.is_empty() {
                    problems.push("`may` is empty: write `put`, `take`, or both".to_owned());
                }
                twice("from", &side.from, &mut problems);
            }
        }
        Component::Gathers {
            from,
            cells,
            only,
            count,
            ..
        } => {
            if from.is_empty() && cells.is_none() {
                problems.push(
                    "it gathers from nowhere: give it sides, `from`, or cells, `box`".to_owned(),
                );
            }
            twice("from", from, &mut problems);
            problems.extend(cells.iter().flat_map(|&cells| box_problems(cells)));
            problems.extend(only_problems("only", only));
            counted(*count, &mut problems);
        }
        Component::Throws {
            to,
            only,
            count,
            times,
            ..
        } => {
            if to.is_empty() {
                problems.push("`to` names no side: it throws nowhere".to_owned());
            }
            twice("to", to, &mut problems);
            problems.extend(only_problems("only", only));
            counted(*count, &mut problems);
            if let Some(times) = times.filter(|times| !(1..=MAX_THROWN_TIMES).contains(times)) {
                problems.push(format!(
                    "`times: {times}` is not from 1 to {MAX_THROWN_TIMES}"
                ));
            }
        }
        _ => {}
    }
    problems
}

/// The slots of the group `name` of the block's `screen`, if it is one of the block's.
fn group_of(screen: &ScreenDef, name: &str) -> Option<Range<u16>> {
    let (group, slots) = screen.group(name)?;
    (group.from == SlotHolder::Block).then_some(slots)
}

/// The rule of `component` when it is a `gathers` or a `throws`, and whether it throws.
fn rule_of(component: &Component, screen: &ScreenDef) -> Option<(bool, MoveRule)> {
    match component {
        Component::Gathers {
            into,
            from,
            cells,
            only,
            count,
            every_ms,
        } => {
            let cells = cells.map(|[x, y, z, to_x, to_y, to_z]| {
                [
                    [x, y, z].map(i16::from),
                    [to_x, to_y, to_z].map(|to| i16::from(to) + 1),
                ]
            });
            let rule = MoveRule {
                slots: group_of(screen, into)?,
                sides: from.clone(),
                cells,
                on_ground: false,
                only: only.clone(),
                takes: None,
                count: *count,
                every_ms: *every_ms,
                times: None,
            };
            Some((false, rule))
        }
        Component::Throws {
            out_of,
            to,
            on_ground,
            only,
            count,
            every_ms,
            times,
        } => {
            let rule = MoveRule {
                slots: group_of(screen, out_of)?,
                sides: to.clone(),
                cells: None,
                on_ground: *on_ground,
                only: only.clone(),
                takes: None,
                count: *count,
                every_ms: *every_ms,
                times: *times,
            };
            Some((true, rule))
        }
        _ => None,
    }
}

/// Whether `block` moves stacks by itself, or lets others by the sides of its container.
fn concerned(block: &BlockEntry) -> bool {
    every_component(block).any(|placed| match &placed.component {
        Component::Gathers { .. } | Component::Throws { .. } => true,
        Component::Container { sides, .. } => !sides.is_empty(),
        _ => false,
    })
}

/// What is wrong with the groups that what moves without a player in `block` names. `screen`: the one its
/// container shows; `None` without a container, `Some(None)` when no pack has it, which is told already.
pub(in crate::blocks) fn group_problems(
    block: &BlockEntry,
    screen: Option<Option<&ScreenDef>>,
) -> Vec<String> {
    if !concerned(block) {
        return Vec::new();
    }
    let screen = match screen {
        Some(Some(screen)) => screen,
        Some(None) => return Vec::new(),
        None => {
            return vec![
                "`gathers` and `throws` fill and empty the block's own `container`: it has none"
                    .to_owned(),
            ];
        }
    };
    let mut wrong = Vec::new();
    for placed in every_component(block) {
        let named: Vec<(&str, &str)> = match &placed.component {
            Component::Container { sides, .. } => {
                let groups = sides.iter().map(|side| side.group.as_str());
                groups.map(|group| ("group", group)).collect()
            }
            Component::Gathers { into, .. } => vec![("into", into.as_str())],
            Component::Throws { out_of, .. } => vec![("out_of", out_of.as_str())],
            _ => Vec::new(),
        };
        for (field, name) in named {
            if group_of(screen, name).is_none() {
                wrong.push(format!(
                    "`{}`: `{field}: \"{name}\"` is no group `from: Block` of the block's screen",
                    placed.component.name()
                ));
            }
        }
    }
    wrong
}

/// What moves without a player in `blocks`, those of `registry`, each with the screen its container shows. The
/// items they name are not looked for yet.
pub(in crate::blocks) fn moving<'a>(
    blocks: impl Iterator<Item = (&'a BlockEntry, &'a ScreenDef)>,
    registry: &BlockRegistry,
) -> Movers {
    let mut all = Movers::default();
    let blocks: Vec<_> = blocks.filter(|(block, _)| concerned(block)).collect();
    if blocks.is_empty() {
        return all;
    }
    let defs = registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    for (block, screen) in blocks {
        let Some(def) = defs.get(block.name.as_str()) else {
            continue;
        };
        let turns = turns_of(def);
        let mut sides = Vec::new();
        for placed in &block.components {
            let Component::Container { sides: own, .. } = &placed.component else {
                continue;
            };
            sides.extend(own.iter().filter_map(|side| {
                Some(SideRule {
                    from: side.from.clone(),
                    slots: group_of(screen, &side.group)?,
                    put: side.may.contains(&Passes::Put),
                    take: side.may.contains(&Passes::Take),
                })
            }));
        }
        if !sides.is_empty() {
            let turns = turns.clone();
            let sided = SidedBlock { sides, turns };
            all.sides.insert(block.name.clone(), sided);
        }
        let (mut gathers, mut throws) = (Vec::new(), Vec::new());
        for state in 0..def.state_keys().len() {
            let (mut gathered, mut thrown) = (None, None);
            for component in of_state(block, def, state) {
                match rule_of(component, screen) {
                    Some((true, rule)) => thrown = Some(rule),
                    Some((false, rule)) => gathered = Some(rule),
                    None => {}
                }
            }
            gathers.push(gathered);
            throws.push(thrown);
        }
        if gathers.iter().chain(&throws).any(Option::is_some) {
            let moving = MovingBlock {
                gathers,
                throws,
                turns,
            };
            all.blocks.insert(block.name.clone(), moving);
        }
    }
    all
}

/// What moves without a player in `loaded`, with the items each block names, those of its tags included.
/// Every name that nothing has is reported, once for each block.
pub fn load_moved(loaded: &LoadedPacks, tags: &ItemTags) -> Result<Movers, LoadError> {
    let mut errors: Vec<ContentError> = Vec::new();
    let mut movers = loaded.rules.movers.clone();
    for (block, moving) in &mut movers.blocks {
        for (component, rules) in [
            ("gathers", &mut moving.gathers),
            ("throws", &mut moving.throws),
        ] {
            // The states of a type mostly share one rule.
            let mut known: BTreeMap<Vec<String>, BTreeSet<String>> = BTreeMap::new();
            for rule in rules.iter_mut().flatten() {
                if rule.only.is_empty() {
                    continue;
                }
                let takes = known.entry(rule.only.clone()).or_insert_with(|| {
                    items_named(
                        loaded,
                        tags,
                        (block.as_str(), component),
                        &rule.only,
                        &mut errors,
                    )
                });
                rule.takes = Some(takes.clone());
            }
        }
    }
    if errors.is_empty() {
        Ok(movers)
    } else {
        Err(LoadError::Invalid(errors))
    }
}
