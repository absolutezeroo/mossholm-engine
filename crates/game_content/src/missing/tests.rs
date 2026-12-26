use std::collections::BTreeSet;

use game_voxel::{
    AIR_NAME, BlockFlags, BlockId, BlockRegistry, ChunkPos,
    registry::{BlockDef, BlockNameRow},
};

use super::*;
use crate::blocks::assign_block_ids;

fn content(names: &[&str]) -> BlockRegistry {
    let mut defs = vec![BlockDef {
        name: AIR_NAME.to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    }];
    defs.extend(names.iter().map(|name| BlockDef {
        name: (*name).to_owned(),
        flags: BlockFlags::SOLID.union(BlockFlags::BREAKABLE),
        color: [1; 3],
    }));
    BlockRegistry::new(defs).unwrap()
}

fn rows(names: &[&str]) -> Vec<BlockNameRow> {
    names
        .iter()
        .enumerate()
        .map(|(i, name)| BlockNameRow {
            id: BlockId(u16::try_from(i).unwrap()),
            name: (*name).to_owned(),
        })
        .collect()
}

/// A world whose table holds a stone, two states of a mod's lamp, a mod's ore and a lantern
/// of a second mod, opened with only the base pack.
fn world_without_mods() -> WorldBlocks {
    let table = rows(&[
        AIR_NAME,
        "mossholm:stone",
        "glow:lamp[lit=false]",
        "glow:lamp[lit=true]",
        "glow:ore",
        "lights:lantern",
    ]);
    assign_block_ids(&content(&["mossholm:stone"]), &table).unwrap()
}

fn ids(ids: &[u16]) -> BTreeSet<BlockId> {
    ids.iter().copied().map(BlockId).collect()
}

#[test]
fn every_placeholder_not_yet_removed_is_missing() {
    let world = world_without_mods();
    let found = MissingContent::detect(&world, &BTreeSet::new());
    let missing = &found.missing;
    assert_eq!(
        missing.blocks().iter().map(|b| b.id.0).collect::<Vec<_>>(),
        [2, 3, 4, 5]
    );
    assert!(missing.contains(BlockId(3)) && !missing.contains(BlockId(1)));
    assert_eq!(
        missing.block_names(),
        ["glow:lamp", "glow:ore", "lights:lantern"]
    );
    assert_eq!(missing.packs(), [("glow", 2), ("lights", 1)]);
    assert!(found.removed.is_empty() && found.restored.is_empty());

    // A world whose packs are all there misses nothing.
    let table = rows(&[AIR_NAME, "mossholm:stone"]);
    let whole = assign_block_ids(&content(&["mossholm:stone"]), &table).unwrap();
    assert!(
        MissingContent::detect(&whole, &BTreeSet::new())
            .missing
            .is_empty()
    );
}

#[test]
fn an_accepted_removal_is_not_asked_again() {
    let world = world_without_mods();
    let found = MissingContent::detect(&world, &ids(&[2, 3, 4]));
    assert_eq!(found.missing.block_names(), ["lights:lantern"]);
    assert_eq!(found.removed, ids(&[2, 3, 4]));
    assert!(found.restored.is_empty());

    let all = MissingContent::detect(&world, &ids(&[2, 3, 4, 5]));
    assert!(all.missing.is_empty());
}

/// A pack that comes back after a removal gets its ids back: they leave the removed set, so
/// losing that pack again is missing content again, never unseen placeholders.
#[test]
fn a_pack_back_after_a_removal_leaves_the_removed_set() {
    let table = rows(&[AIR_NAME, "mossholm:stone", "glow:ore", "lights:lantern"]);
    let back = assign_block_ids(&content(&["glow:ore", "mossholm:stone"]), &table).unwrap();
    let found = MissingContent::detect(&back, &ids(&[2, 3, 9]));
    assert_eq!(found.removed, ids(&[3]));
    assert_eq!(found.restored, [BlockId(2)]);
    assert!(found.missing.is_empty());

    let gone_again = assign_block_ids(&content(&["mossholm:stone"]), &table).unwrap();
    let found = MissingContent::detect(&gone_again, &found.removed);
    assert_eq!(found.missing.block_names(), ["glow:ore"]);
}

#[test]
fn a_token_names_exactly_one_set() {
    let world = world_without_mods();
    let all = MissingContent::detect(&world, &BTreeSet::new()).missing;
    let fewer = MissingContent::detect(&world, &ids(&[5])).missing;
    let token = all.token("w", 0);
    assert_eq!(token.as_str().len(), TOKEN_LEN);
    assert!(
        token
            .as_str()
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert!(token.matches(&all, "w", 0));
    // Another world, or the same one after a removal: another token.
    assert!(!token.matches(&all, "v", 0));
    assert!(!token.matches(&all, "w", 1));
    assert!(!token.matches(&fewer, "w", 0));
    assert_ne!(fewer.token("w", 0), token);
    // The same set gives the same token, whatever its ids.
    let table = rows(&[
        AIR_NAME,
        "lights:lantern",
        "glow:ore",
        "glow:lamp[lit=true]",
        "glow:lamp[lit=false]",
        "mossholm:stone",
    ]);
    let shuffled = assign_block_ids(&content(&["mossholm:stone"]), &table).unwrap();
    assert_eq!(
        MissingContent::detect(&shuffled, &BTreeSet::new())
            .missing
            .token("w", 0),
        token
    );
    // No token consents to removing nothing.
    assert!(!token.matches(&MissingContent::default(), "w", 0));
}

/// Pinned: a token printed by one build must be accepted by the next.
#[test]
fn the_token_is_pinned() {
    let missing = MissingContent::detect(&world_without_mods(), &BTreeSet::new()).missing;
    assert_eq!(missing.token("default", 2).as_str(), "2c47d1e0027e");
}

#[test]
fn a_typed_token_is_read_leniently_and_checked_strictly() {
    let token = MissingContent::detect(&world_without_mods(), &BTreeSet::new())
        .missing
        .token("w", 0);
    let typed = format!("  {}\n", token.as_str().to_ascii_uppercase());
    assert_eq!(ConsentToken::parse(&typed), Ok(token.clone()));
    for bad in ["", "abc", "0123456789abc", "0123456789ag", "01234 6789ab"] {
        assert_eq!(ConsentToken::parse(bad), Err(BadToken), "{bad:?}");
    }
}

/// The token of a repair names exactly the chunks, the world and the repair it was printed for,
/// and is never the token of a removal.
#[test]
fn a_repair_token_is_bound_to_its_chunks_world_and_count() {
    let chunks = |xs: &[i32]| -> BTreeSet<ChunkPos> {
        xs.iter().map(|&x| ChunkPos::new(x, 0, -1)).collect()
    };
    let token = ConsentToken::for_chunks("alpha", 0, &chunks(&[1, 2]));
    assert_eq!(
        token,
        ConsentToken::for_chunks("alpha", 0, &chunks(&[2, 1]))
    );
    assert_eq!(ConsentToken::parse(token.as_str()), Ok(token.clone()));
    for other in [
        ConsentToken::for_chunks("alpha", 0, &chunks(&[1])),
        ConsentToken::for_chunks("alpha", 0, &chunks(&[1, 3])),
        ConsentToken::for_chunks("alpha", 1, &chunks(&[1, 2])),
        ConsentToken::for_chunks("beta", 0, &chunks(&[1, 2])),
    ] {
        assert_ne!(token, other);
    }
    assert_ne!(
        ConsentToken::for_chunks("alpha", 0, &BTreeSet::new()),
        MissingContent::default().token("alpha", 0)
    );
}

/// The token of a new version of the generator names the world and both versions, and is never
/// another consent's.
#[test]
fn a_new_land_token_is_bound_to_its_world_and_versions() {
    let token = ConsentToken::for_new_land("alpha", 3, 4);
    assert_eq!(ConsentToken::parse(token.as_str()), Ok(token.clone()));
    for other in [
        ConsentToken::for_new_land("beta", 3, 4),
        ConsentToken::for_new_land("alpha", 2, 4),
        ConsentToken::for_new_land("alpha", 3, 5),
        ConsentToken::for_new_land("alpha", 4, 3),
        ConsentToken::for_chunks("alpha", 0, &BTreeSet::new()),
        MissingContent::default().token("alpha", 0),
    ] {
        assert_ne!(token, other);
    }
}
