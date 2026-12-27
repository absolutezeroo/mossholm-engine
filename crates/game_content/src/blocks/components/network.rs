//! `network`: the block belongs to networks of blocks against each other, joined where both offer a kind on
//! the face they share. The server's alone: it keeps the networks and tells scripts of them.

use std::collections::BTreeMap;

use game_voxel::Face;
use game_voxel::registry::{BlockRegistry, BlockTypeDef, is_valid_name};

use super::Component;
use super::responds::turns_of;
use crate::blocks::BlockEntry;
use crate::blocks::shapes::LocalFace;

/// The most kinds of network one block is in.
pub(super) const MAX_KINDS: usize = 4;

/// A kind a block type offers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NetworkOffer {
    /// What the kind is called, `ns:name`.
    pub kind: String,
    /// For each state of the type, by its index: the world's faces it offers the kind on, the bit
    /// `1 << face` for each.
    pub sides: Vec<u8>,
}

/// Every `network` of a set of packs, by the name of its block.
pub type Networks = BTreeMap<String, Vec<NetworkOffer>>;

pub(in crate::blocks) fn networks_of<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    registry: &BlockRegistry,
) -> Networks {
    let offering: Vec<(&BlockEntry, Vec<(&String, &Vec<LocalFace>)>)> = blocks
        .filter_map(|block| {
            let own = block
                .components
                .iter()
                .filter_map(|placed| match &placed.component {
                    Component::Network { kind, sides } => Some((kind, sides)),
                    _ => None,
                });
            let own: Vec<_> = own.collect();
            (!own.is_empty()).then_some((block, own))
        })
        .collect();
    if offering.is_empty() {
        return Networks::new();
    }
    let defs = registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    let offers = offering.into_iter().filter_map(|(block, own)| {
        let turns = turns_of(defs.get(block.name.as_str())?);
        let offers = own.into_iter().map(|(kind, sides)| {
            // None named: every face, however the block is turned.
            let local = sides
                .iter()
                .fold(0_u8, |bits, side| bits | 1 << side.face() as u8);
            NetworkOffer {
                kind: kind.clone(),
                sides: turns
                    .iter()
                    .map(|turn| match local {
                        0 => 0b11_1111,
                        _ => Face::ALL
                            .into_iter()
                            .filter(|&face| local & (1 << face as u8) != 0)
                            .fold(0, |bits, face| bits | 1 << turn.face(face) as u8),
                    })
                    .collect(),
            }
        });
        Some((block.name.clone(), offers.collect()))
    });
    offers.collect()
}

/// What is wrong with a `network` of `block`.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Component::Network { kind, .. } = component else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if !is_valid_name(kind) {
        problems.push(format!(
            "`{kind}` is no name of a kind of network, `ns:name`"
        ));
    }
    let mut kinds = block
        .components
        .iter()
        .filter_map(|placed| match &placed.component {
            Component::Network { kind, .. } => Some(kind),
            _ => None,
        });
    // Said once, on the one too many.
    if kinds.nth(MAX_KINDS) == Some(kind) {
        problems.push(format!(
            "a block is in {MAX_KINDS} kinds of network at most"
        ));
    }
    problems
}
