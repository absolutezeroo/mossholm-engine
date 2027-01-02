//! Every component rule of a block file, checked with a position for each error: the caps, what a
//! list may hold, the values out of range, and the permutations' conditions.

use std::collections::BTreeMap;

use game_voxel::registry::is_valid_name;

use super::collapse::collapse_problems;
use super::fluid::fluid_problems;
use super::generated::all_properties;
use super::surface::{climb_of, surface_problems};
use super::{
    Component, MAX_COMPONENTS, MAX_PERMUTATIONS, Placed, RESERVED, becomes, falls, leads, matches,
    motion, movers, multi_cell, network, pushes, reservoirs, responds, rules, senses, signal,
    spreads, timed, touch, worked,
};
use crate::blocks::{BlockEntry, shapes};
use crate::{ContentError, pack::PackManifest};

/// Every component rule `block` breaks (empty = valid): traits root-only, once each, their
/// properties not declared again; one component of a kind per list; the caps; script ids;
/// permutation conditions naming the block's properties and values; no two permutations
/// setting one kind for one state.
pub(in crate::blocks) fn check(pack: &PackManifest, block: &BlockEntry) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let error = |placed: Option<&Placed>, at: String, message: String| ContentError::Component {
        file: block.file.clone(),
        line: placed.map_or(0, |placed| placed.line),
        col: placed.map_or(0, |placed| placed.col),
        at,
        message,
    };
    if block.permutations.len() > MAX_PERMUTATIONS {
        errors.push(error(
            None,
            "permutations".to_owned(),
            format!("more than {MAX_PERMUTATIONS} permutations"),
        ));
    }
    let lists = std::iter::once(("components".to_owned(), &block.components)).chain(
        block
            .permutations
            .iter()
            .enumerate()
            .map(|(index, permutation)| {
                (
                    format!("permutations[{index}].components"),
                    &permutation.components,
                )
            }),
    );
    for (list_at, list) in lists {
        let root = list_at == "components";
        if list.len() > MAX_COMPONENTS {
            errors.push(error(
                None,
                list_at.clone(),
                format!("more than {MAX_COMPONENTS} components"),
            ));
        }
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for (index, placed) in list.iter().enumerate() {
            let at = format!("{list_at}[{index}]");
            let kind = placed.component.kind();
            if let Some(first) = kinds.insert(kind.clone(), index) {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!("`{kind}` is already {list_at}[{first}]"),
                ));
            }
            if placed.component.per_type() && !root {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!("`{kind}` is the same for every state: it belongs in the root `components` list"),
                ));
            }
            if let Component::Connects { group } = &placed.component
                && (!is_valid_name(group) || group.len() > game_voxel::registry::MAX_BLOCK_NAME_LEN)
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!("connection group `{group}` is not a `namespace:name` id"),
                ));
            }
            if let Component::Light { level, .. } = &placed.component
                && *level > game_voxel::light::MAX_LIGHT_LEVEL
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!(
                        "light level {level} is past {}",
                        game_voxel::light::MAX_LIGHT_LEVEL
                    ),
                ));
            }
            if let Component::SkyCap { level } = &placed.component
                && !(1..game_voxel::light::MAX_LIGHT_LEVEL).contains(level)
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!(
                        "sky cap {level} is not a level from 1 to {}",
                        game_voxel::light::MAX_LIGHT_LEVEL - 1
                    ),
                ));
            }
            if let Component::Dampens {
                level,
                red,
                green,
                blue,
            } = &placed.component
            {
                let levels = [
                    ("level", level),
                    ("red", red),
                    ("green", green),
                    ("blue", blue),
                ];
                if levels.iter().all(|(_, taken)| taken.is_none()) {
                    errors.push(error(
                        Some(placed),
                        at.clone(),
                        "`dampens` takes nothing: give it a `level`, or a channel's (`red`, \
                         `green`, `blue`)"
                            .to_owned(),
                    ));
                }
                for (name, taken) in levels {
                    if let Some(taken) =
                        taken.filter(|taken| *taken > game_voxel::light::MAX_LIGHT_LEVEL)
                    {
                        errors.push(error(
                            Some(placed),
                            at.clone(),
                            format!(
                                "{name}: {taken} is past {}",
                                game_voxel::light::MAX_LIGHT_LEVEL
                            ),
                        ));
                    }
                }
            }
            if let Component::Surface { .. } = &placed.component {
                for message in surface_problems(&placed.component) {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            for message in becomes::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in multi_cell::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in falls::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in pushes::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in responds::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in timed::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in spreads::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in touch::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in leads::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in senses::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in network::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in matches::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in worked::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in movers::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in reservoirs::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in signal::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in motion::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            if let Some(Err(problems)) = climb_of(&placed.component) {
                for message in problems {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            if let Component::Branching { solid_from } = &placed.component
                && !(1..=game_voxel::shape::MAX_BRANCH_RADIUS + 1).contains(solid_from)
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!(
                        "`solid_from: {solid_from}` is not a radius from 1 to {} (or {}: \
                         nothing collides)",
                        game_voxel::shape::MAX_BRANCH_RADIUS,
                        game_voxel::shape::MAX_BRANCH_RADIUS + 1
                    ),
                ));
            }
            if let Component::Collapse {
                structure,
                cap,
                owns,
            } = &placed.component
            {
                for message in collapse_problems(structure, *cap, owns.as_ref()) {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            if let Component::Fluid {
                spread,
                motion,
                contact,
                reactions,
            } = &placed.component
            {
                for message in fluid_problems(spread, motion, contact, reactions) {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            if let Some(message) = shapes::problem(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            if let Component::Script { id, .. } = &placed.component
                && let Some(message) = script_id_problem(pack, id)
            {
                errors.push(error(Some(placed), at, message));
            }
        }
    }
    // Trait property names are reserved (as other engines reserve their states): a plain
    // property of that name would read as the trait's to `placement_state`, which knows the
    // traits by them.
    for property in block.properties.keys() {
        if let Some((_, owner)) = RESERVED.iter().find(|(name, _)| name == property) {
            errors.push(error(
                None,
                "properties".to_owned(),
                format!("`{property}` is reserved: the `{owner}` trait generates it"),
            ));
        }
    }
    // Two traits generating one property (`orientable` twice is caught above as one kind).
    let generated: Vec<&str> = block
        .components
        .iter()
        .flat_map(|placed| placed.component.generated_all())
        .map(|(name, _, _)| name)
        .collect();
    for (index, name) in generated.iter().enumerate() {
        if generated
            .get(..index)
            .is_some_and(|before| before.contains(name))
        {
            errors.push(error(
                None,
                "components".to_owned(),
                format!("two traits generate `{name}`"),
            ));
        }
    }
    // Which components go together (`rules.rs`), judged over every list.
    for problem in rules::problems(block) {
        errors.push(error(Some(problem.placed), problem.at, problem.message));
    }
    // A fluid (ADR 0047) is never solid nor opaque: a flag of its file, not a combination
    // (what it never goes with is its row in `rules.rs`).
    let fluid = block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Fluid { .. }));
    if fluid && (block.solid || block.opaque) {
        errors.push(error(
            None,
            "components".to_owned(),
            "a `fluid` is never `solid` nor `opaque`: bodies move through it and its \
             neighbours show through it"
                .to_owned(),
        ));
    }
    if fluid && block.placeable {
        errors.push(error(
            None,
            "placeable".to_owned(),
            "a `fluid` is never placed as a block: it fills the cell of one (write \
             `placeable: false`)"
                .to_owned(),
        ));
    }
    errors.extend(check_permutations(block, &error));
    errors
}

/// Why `id` cannot name a script of this pack, if it cannot.
fn script_id_problem(pack: &PackManifest, id: &str) -> Option<String> {
    let Some((namespace, _)) = id.split_once(':').filter(|_| is_valid_name(id)) else {
        return Some(format!("script id `{id}` is not a `namespace:name` id"));
    };
    let known = namespace == pack.id || pack.depends.iter().any(|dep| dep.id == namespace);
    (!known).then(|| {
        format!("script id `{id}`: `{namespace}` is neither this pack nor one of its dependencies")
    })
}

/// The permutations' conditions, and their conflicts: for each pair setting one kind, their
/// conditions overlap when every property both constrain shares a value (a property only one
/// constrains leaves the other's states free).
fn check_permutations(
    block: &BlockEntry,
    error: &dyn Fn(Option<&Placed>, String, String) -> ContentError,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let properties = all_properties(block);
    for (index, permutation) in block.permutations.iter().enumerate() {
        let at = format!("permutations[{index}].when");
        let first = permutation.components.first();
        if permutation.when.is_empty() {
            errors.push(error(
                first,
                at.clone(),
                "an empty condition matches every state: put its components in the root list"
                    .to_owned(),
            ));
        }
        for (property, values) in &permutation.when {
            let Some(kind) = properties.get(property) else {
                errors.push(error(
                    first,
                    at.clone(),
                    format!("the block has no property `{property}`"),
                ));
                continue;
            };
            let known = kind.values();
            for value in values.iter().filter(|value| !known.contains(value)) {
                errors.push(error(
                    first,
                    at.clone(),
                    format!("`{value}` is not a value of `{property}`"),
                ));
            }
            if values.is_empty() {
                errors.push(error(
                    first,
                    at.clone(),
                    format!("`{property}` lists no value"),
                ));
            }
        }
    }
    for (index, later) in block.permutations.iter().enumerate() {
        for (earlier_index, earlier) in block.permutations.iter().enumerate().take(index) {
            if !overlap(&earlier.when, &later.when) {
                continue;
            }
            for placed in &later.components {
                let kind = placed.component.kind();
                if earlier
                    .components
                    .iter()
                    .any(|other| other.component.kind() == kind)
                {
                    errors.push(error(
                        Some(placed),
                        format!("permutations[{index}]"),
                        format!(
                            "permutations[{earlier_index}] also sets `{kind}` for some state \
                             both match"
                        ),
                    ));
                }
            }
        }
    }
    errors
}

/// Whether some state matches both conditions.
pub(super) fn overlap(
    a: &BTreeMap<String, Vec<String>>,
    b: &BTreeMap<String, Vec<String>>,
) -> bool {
    a.iter().all(|(property, values)| {
        b.get(property)
            .is_none_or(|others| values.iter().any(|value| others.contains(value)))
    })
}
