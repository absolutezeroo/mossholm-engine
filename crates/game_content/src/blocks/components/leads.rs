//! `leads_to` (ADR 0109): a block by which a player goes to another realm. The server's alone; the realm it names is one of the
//! packs' (`world/realms/<name>.ron`), checked once these are read ([`crate::pack_rules::settle`]).

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::BlockRegistry;
use game_voxel::registry::{BlockTypeDef, is_valid_name};
use serde::Deserialize;

use super::{Component, of_state};
use crate::blocks::BlockEntry;
use crate::named::{MAIN_REALM, WAY_BACK};

/// The most of the `after_ms` of a `leads_to`.
pub const LEADS_MS_RANGE: RangeInclusive<u32> = 0..=60_000;

/// Whose the realm is that a block leads to, when its file is of several, made on demand.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadsFor {
    /// One for each player, by the key `player/<number>`.
    Player,
    /// One for all who go by such a block, by the key `everyone`.
    Everyone,
}

/// Where a block leads.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum LeadsTo {
    /// Where one comes in the main realm.
    Main,
    /// Where one was before the realm one is in.
    Back,
    /// A realm beside the main one, by its full name.
    Realm(String),
}

/// What one state of a block does to who is in it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Leads {
    pub to: LeadsTo,
    /// Whose, for a realm made on demand alone.
    pub whose: Option<LeadsFor>,
    /// How long one is in it before one goes.
    pub after_ms: u32,
}

/// Where each state of `block`'s type `def` leads, in state index order; `None` when none leads anywhere.
fn type_leads(block: &BlockEntry, def: &BlockTypeDef) -> Option<Vec<Option<Leads>>> {
    let states: Vec<Option<Leads>> = (0..def.state_keys().len())
        .map(|index| {
            let mut leads = None;
            for component in of_state(block, def, index) {
                if let Component::LeadsTo {
                    realm,
                    whose,
                    after_ms,
                } = component
                {
                    let to = match realm.as_str() {
                        MAIN_REALM => LeadsTo::Main,
                        WAY_BACK => LeadsTo::Back,
                        _ => LeadsTo::Realm(realm.clone()),
                    };
                    leads = Some(Leads {
                        to,
                        whose: *whose,
                        after_ms: *after_ms,
                    });
                }
            }
            leads
        })
        .collect();
    states.iter().any(Option::is_some).then_some(states)
}

/// Where the states of each of `blocks`, those of `registry`, lead, by type name; only those that lead somewhere.
pub(in crate::blocks) fn leads<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    registry: &BlockRegistry,
) -> BTreeMap<String, Vec<Option<Leads>>> {
    let does = |block: &&BlockEntry| {
        super::every_component(block)
            .any(|placed| matches!(placed.component, Component::LeadsTo { .. }))
    };
    let mut blocks = blocks.filter(does).peekable();
    if blocks.peek().is_none() {
        return BTreeMap::new();
    }
    let defs = registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    blocks
        .filter_map(|block| {
            let def = defs.get(block.name.as_str())?;
            Some((block.name.clone(), type_leads(block, def)?))
        })
        .collect()
}

/// What is wrong with a `leads_to` by itself.
pub(super) fn problems(component: &Component) -> Vec<String> {
    let Component::LeadsTo {
        realm,
        whose,
        after_ms,
    } = component
    else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    let is_word = [MAIN_REALM, WAY_BACK].contains(&realm.as_str());
    if !is_word && !is_valid_name(realm) {
        problems.push(format!(
            "`{realm}` is no realm: its full name, `pack:name`, or `{MAIN_REALM}` or `{WAY_BACK}`"
        ));
    }
    if is_word && whose.is_some() {
        problems.push(format!(
            "`for` is of a realm made on demand, and `{realm}` is none"
        ));
    }
    if !LEADS_MS_RANGE.contains(after_ms) {
        let (min, max) = LEADS_MS_RANGE.into_inner();
        problems.push(format!("`after_ms: {after_ms}`, expected {min} to {max}"));
    }
    problems
}
