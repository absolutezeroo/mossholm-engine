//! Which stacks of a world are larger than the packs it is to play with let one be, and how many more slots
//! they would take cut to size. Nothing is cut nor lost: such a stack stays as it is, and is made smaller
//! only as it is taken from. Said before the update, so that who keeps the world can make room or ask the
//! pack for another limit.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use game_content::items::ItemRegistry;
use game_content::renamed::{NameKind, Renames};
use game_persistence::{DbError, ItemOwner, RealmId, WorldProbe, latest_schema_version};

use super::{WorldCheckError, hold_lock};
use crate::inventory::most_inside;
use crate::world::DATABASE_FILE;

/// How many holders a report names for one item (the rest are counted).
const NAMED_HOLDERS: usize = 50;
/// The most piles of one item that are looked at.
const MOST_PILES: u32 = 100_000;

/// What one holder has of an item, too much for its slots.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Overflow {
    /// Who or what holds it, as the report says it.
    pub holder: String,
    /// The slots it takes now, how many items that is, and how many slots more it needs.
    pub slots: u64,
    pub total: u64,
    pub more: u64,
}

/// An item some stacks of which are past what one may hold.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ItemOverflow {
    pub item: String,
    /// The type of what holds them, for those inside others.
    pub inside: Option<String>,
    /// The most one stack of it holds there.
    pub most: u16,
    /// The first [`NAMED_HOLDERS`], in the order they are kept, and how many in all.
    pub holders: Vec<Overflow>,
    pub holders_total: u64,
    /// The slots they need together.
    pub more: u64,
}

/// What [`check_stacks`] found.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StackCheck {
    /// The world's database is older than this build: its stacks are not read until it was opened once.
    pub older_schema: bool,
    pub items: Vec<ItemOverflow>,
}

impl StackCheck {
    /// The report a person reads; empty when every stack is within its limit.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if self.older_schema {
            text.push_str(
                "stacks not read: the world's database is older than this build; it is migrated when it next \
                 opens\n",
            );
        }
        if self.items.is_empty() {
            return text;
        }
        text.push_str(
            "stacks larger than their items now allow (nothing is lost: each stays as it is until it is \
             taken from; cut to size they need more slots, of those that take the item):\n",
        );
        for one in &self.items {
            let inside = (one.inside.as_ref())
                .map_or_else(String::new, |holder| format!(" inside {holder}"));
            let _ = writeln!(
                text,
                "  {}{inside}, now {} a stack: {} more slots for {} holders",
                one.item, one.most, one.more, one.holders_total
            );
            for held in &one.holders {
                let _ = writeln!(
                    text,
                    "    {}: {} in {} slots, {} more needed",
                    held.holder, held.total, held.slots, held.more
                );
            }
            let named = one.holders.len() as u64;
            if one.holders_total > named {
                let _ = writeln!(text, "    and {} more", one.holders_total - named);
            }
        }
        text
    }
}

/// The stacks of the world in folder `dir` that are past what `items` let one be. Never writes; a world never started has
/// none. An item is known by the name that `renames` gives it, as once the world is opened; one that `items` has no more is
/// left out: its stacks are kept whatever they are.
pub fn check_stacks(
    dir: &Path,
    items: &ItemRegistry,
    renames: &Renames,
) -> Result<StackCheck, WorldCheckError> {
    let lock = hold_lock(dir)?;
    let path = dir.join(DATABASE_FILE);
    let db_error = |source| WorldCheckError::Database {
        path: path.clone(),
        source,
    };
    let Some(mut probe) = WorldProbe::open(&path).map_err(db_error)? else {
        return Ok(StackCheck::default());
    };
    // A newer one is what `check_world` refuses.
    if probe.schema_version().map_err(db_error)? != latest_schema_version() {
        return Ok(StackCheck {
            older_schema: true,
            items: Vec::new(),
        });
    }
    let check = read(&mut probe, items, renames).map_err(db_error)?;
    probe.close().map_err(db_error)?;
    drop(lock);
    Ok(check)
}

/// The stacks of an item past what one may hold, by who holds them.
struct Past {
    item: String,
    inside: Option<String>,
    most: u16,
    by_holder: BTreeMap<ItemOwner, Overflow>,
}

fn read(
    probe: &mut WorldProbe,
    items: &ItemRegistry,
    renames: &Renames,
) -> Result<StackCheck, DbError> {
    let today = |name: &str| renames.today(NameKind::Item, name).to_owned();
    let named = |name: &str| {
        let id = items.id_of(renames.today(NameKind::Item, name))?;
        items.get(id)
    };
    // By the names of today: those of a world may be two for one item.
    let mut past: Vec<Past> = Vec::new();
    for largest in probe.largest_stacks()? {
        let Some(item) = named(&largest.item) else {
            continue;
        };
        let most = match &largest.inside {
            None => item.max_stack,
            // What holds no more keeps what is inside, which comes out as it is.
            Some(holder) => match named(holder).and_then(|holder| holder.holds) {
                Some(holds) => most_inside(holds, item),
                None => continue,
            },
        };
        if largest.quantity <= u64::from(most) {
            continue;
        }
        let of = (largest.item.as_str(), largest.inside.as_deref());
        let (item, inside) = (today(&largest.item), largest.inside.as_deref().map(today));
        let known = (past.iter()).position(|past| past.item == item && past.inside == inside);
        let at = known.unwrap_or(past.len());
        if known.is_none() {
            past.push(Past {
                item,
                inside,
                most,
                by_holder: BTreeMap::new(),
            });
        }
        let Some(Past { by_holder, .. }) = past.get_mut(at) else {
            continue;
        };
        for alike in probe.stacks_past(of, most, MOST_PILES)? {
            let more = alike
                .total
                .div_ceil(most.max(1).into())
                .saturating_sub(alike.slots);
            if more == 0 {
                continue;
            }
            let entry = by_holder.entry(alike.holder).or_insert_with(|| Overflow {
                holder: String::new(),
                slots: 0,
                total: 0,
                more: 0,
            });
            entry.slots += alike.slots;
            entry.total += alike.total;
            entry.more += more;
        }
    }
    let mut found = Vec::new();
    for Past {
        item,
        inside,
        most,
        by_holder,
    } in past
    {
        let holders_total = by_holder.len() as u64;
        let more = by_holder.values().map(|held| held.more).sum();
        let mut holders = Vec::new();
        for (owner, held) in by_holder.into_iter().take(NAMED_HOLDERS) {
            let holder = holder_name(probe, owner)?;
            holders.push(Overflow { holder, ..held });
        }
        if holders_total > 0 {
            found.push(ItemOverflow {
                item,
                inside,
                most,
                holders,
                holders_total,
                more,
            });
        }
    }
    Ok(StackCheck {
        older_schema: false,
        items: found,
    })
}

/// Where the stacks of `owner` are, for a person to go there. A player by its number, as `/permissions` knows it.
fn holder_name(probe: &mut WorldProbe, owner: ItemOwner) -> Result<String, DbError> {
    if let ItemOwner::Item(stack) = owner {
        // One holder is never inside another.
        return Ok(match probe.place_of(stack)? {
            Some((owner, slot)) => format!("slot {slot} of {}", place_name(owner)),
            None => place_name(owner),
        });
    }
    Ok(place_name(owner))
}

fn place_name(owner: ItemOwner) -> String {
    match owner {
        ItemOwner::Player(player) => format!("player {}", player.get()),
        ItemOwner::Aside(player, set) => {
            format!("player {}, set {set} of its other modes", player.get())
        }
        ItemOwner::Block(realm, at) => {
            format!(
                "the block at ({}, {}, {}){}",
                at.x,
                at.y,
                at.z,
                in_realm(realm)
            )
        }
        ItemOwner::Item(stack) => format!("stack {}", stack.get()),
        ItemOwner::Lying(realm, chunk) => {
            let (x, y, z) = (chunk.x, chunk.y, chunk.z);
            format!("what lies in chunk ({x}, {y}, {z}){}", in_realm(realm))
        }
    }
}

/// What follows a place, for a person to find it: nothing in the main realm.
fn in_realm(realm: RealmId) -> String {
    if realm.is_main() {
        String::new()
    } else {
        format!(" of realm {}", realm.get())
    }
}

#[cfg(test)]
mod tests {
    use game_content::blocks::{LoadedPacks, PackSource, load_packs};
    use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
    use game_persistence::{ItemOp, ItemSlot, Stack, TickBatch};
    use game_protocol::ItemId;
    use game_voxel::BlockPos;
    use std::num::{NonZeroU16, NonZeroU32};

    use super::*;
    use crate::opening::OpenedStore;
    use crate::opening::missing_content::tests::{commit, content, database_bytes, store};
    use crate::test_support::TempDir;

    /// `a:dust` that stacks to `most`, and `a:bag` that holds stacks of `inside`.
    fn packs(most: u16, inside: u16) -> ItemRegistry {
        packs_named(["bag.ron", "dust.ron"], most, inside)
    }

    /// The same, of these files.
    fn packs_named([bag_file, dust_file]: [&str; 2], most: u16, inside: u16) -> ItemRegistry {
        let engine = PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &ENGINE_BLOCK_FILES[..],
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        };
        let dust = format!("(stack: (max: {most}))");
        let bag = format!("(holds: (slots: 9, per_slot: {inside}))");
        let files = [(bag_file, bag.as_str()), (dust_file, dust.as_str())];
        let pack = PackSource {
            dir: "content/a",
            manifest: r#"(id: "a", version: "0.1.0", api_version: 1,
                depends: [(id: "mossholm", version: "*")])"#,
            block_files: &[],
            item_files: &files,
            item_change_files: &[],
            ..engine
        };
        let loaded: LoadedPacks = load_packs(&[engine, pack]).unwrap();
        loaded.items
    }

    /// The packs call them otherwise since: their stacks are judged as they will be once the world is opened.
    #[test]
    fn a_renamed_item_is_held_to_its_limit_of_today() {
        let worlds = TempDir::new("check", "stacks-renamed");
        world(&worlds, &[(1, 33, None)]);
        let items = packs_named(["bag_of_old.ron", "grit.ron"], 16, 50);
        assert_eq!(needs(&worlds, &items), [], "nobody's");
        let names = [("a:bag", "a:bag_of_old"), ("a:dust", "a:grit")];
        let names = names.map(|(was, is)| (NameKind::Item, was.to_owned(), is.to_owned()));
        let renames = names.into_iter().collect();
        let check = check_stacks(&worlds.0.join("default"), &items, &renames).unwrap();
        let found = check.items.iter().map(|one| {
            let inside = one.inside.as_deref();
            (one.item.as_str(), inside, one.most, one.more)
        });
        assert_eq!(
            found.collect::<Vec<_>>(),
            [
                ("a:grit", None, 16, 2),
                ("a:grit", Some("a:bag_of_old"), 50, 3)
            ]
        );
    }

    /// A world that was played with both names has one item under them: it is told once, with all its stacks.
    #[test]
    fn an_item_known_by_two_names_is_told_once() {
        let worlds = TempDir::new("check", "stacks-both-names");
        world_with(&worlds, &[(1, 33, None)], &[(2, "a:grit", 40)]);
        let items = packs_named(["bag.ron", "grit.ron"], 16, 250);
        let renames = [(NameKind::Item, "a:dust".to_owned(), "a:grit".to_owned())];
        let renames = renames.into_iter().collect();
        let check = check_stacks(&worlds.0.join("default"), &items, &renames).unwrap();
        let [grit] = check.items.as_slice() else {
            panic!("{:?}", check.items);
        };
        assert_eq!(
            (grit.item.as_str(), grit.inside.as_deref()),
            ("a:grit", None)
        );
        assert_eq!((grit.holders_total, grit.more), (1, 4));
        assert_eq!((grit.holders[0].slots, grit.holders[0].total), (2, 73));
    }

    /// A chest with `a:dust` by `stacks` of (slot, count, data), and a bag in it with one of 200.
    fn world(worlds: &TempDir, stacks: &[(u16, u16, Option<u8>)]) {
        world_with(worlds, stacks, &[]);
    }

    /// [`world`], with `others` of (slot, name, count) in the chest.
    fn world_with(
        worlds: &TempDir,
        stacks: &[(u16, u16, Option<u8>)],
        others: &[(u16, &str, u16)],
    ) {
        let OpenedStore { mut world, closer } = store(worlds, &content(&[]), None).unwrap();
        let chest = ItemOwner::Block(RealmId::MAIN, BlockPos::new(3, 64, -5));
        // A stack is made with an id that was reserved.
        let count = NonZeroU32::new(100).unwrap();
        let bag = world.database.0.reserve_item_ids_blocking(count).unwrap();
        let stack = |number: u64, owner, slot, quantity| Stack {
            item: ItemId::new(bag.get() + number).unwrap(),
            at: ItemSlot { owner, slot },
            quantity: NonZeroU16::new(quantity).unwrap(),
        };
        let create = |stack, name: &str| ItemOp::Create {
            stack,
            name: name.to_owned(),
        };
        let mut ops = vec![
            create(stack(0, chest, 0, 1), "a:bag"),
            create(stack(1, ItemOwner::Item(bag), 4, 200), "a:dust"),
        ];
        for (number, &(slot, count, data)) in (2..).zip(stacks) {
            let from = stack(number, chest, slot, count);
            ops.push(create(from, "a:dust"));
            if let Some(data) = data {
                let data = Some(vec![data].into());
                ops.push(ItemOp::SetData { from, data });
            }
        }
        for (number, &(slot, name, count)) in (50..).zip(others) {
            ops.push(create(stack(number, chest, slot, count), name));
        }
        commit(
            &mut world,
            TickBatch {
                items: ops,
                ..TickBatch::default()
            },
        );
        drop(world);
        closer.close().unwrap();
    }

    fn needs(worlds: &TempDir, items: &ItemRegistry) -> Vec<(Option<String>, u16, u64)> {
        let check = check_stacks(&worlds.0.join("default"), items, &Renames::default()).unwrap();
        (check.items.into_iter())
            .map(|one| (one.inside, one.most, one.more))
            .collect()
    }

    #[test]
    fn a_lower_limit_says_how_many_more_slots_and_writes_nothing() {
        let worlds = TempDir::new("check", "stacks");
        world(&worlds, &[(1, 33, None)]);
        let before = database_bytes(&worlds);
        assert_eq!(needs(&worlds, &packs(64, 200)), []);
        assert_eq!(needs(&worlds, &packs(16, 200)), [(None, 16, 2)]);
        let bag = Some("a:bag".to_owned());
        // 200 in stacks of 50 are four, three more than the one there is.
        assert_eq!(needs(&worlds, &packs(64, 50)), [(bag, 50, 3)]);
        assert_eq!(database_bytes(&worlds), before, "nothing written");

        let check = check_stacks(
            &worlds.0.join("default"),
            &packs(16, 50),
            &Renames::default(),
        )
        .unwrap();
        let text = check.to_text();
        for said in [
            "a:dust, now 16 a stack: 2 more slots for 1 holders",
            "the block at (3, 64, -5): 33 in 1 slots, 2 more needed",
            "a:dust inside a:bag, now 50 a stack: 3 more slots for 1 holders",
            "slot 0 of the block at (3, 64, -5): 200 in 1 slots, 3 more needed",
        ] {
            assert!(text.contains(said), "{text}");
        }
    }

    /// What is not alike is never one stack: each is cut by itself. Alike, one fills what the other leaves.
    #[test]
    fn stacks_that_carry_otherwise_are_counted_apart() {
        for (data, more) in [(Some(7), 3), (None, 2)] {
            let worlds = TempDir::new("check", if more == 3 { "apart" } else { "alike" });
            world(&worlds, &[(1, 33, None), (2, 31, data)]);
            // Apart, three stacks and two; alike, the 64 of them are four.
            assert_eq!(needs(&worlds, &packs(16, 200)), [(None, 16, more)]);
        }
    }

    #[test]
    fn what_the_packs_no_longer_have_is_left_alone() {
        let worlds = TempDir::new("check", "gone");
        world(&worlds, &[(1, 33, None)]);
        let shipped = game_content::test_support::shipped().items;
        assert_eq!(needs(&worlds, &shipped), []);
        let nowhere = TempDir::new("check", "nowhere");
        std::fs::create_dir_all(nowhere.0.join("default")).unwrap();
        assert_eq!(needs(&nowhere, &shipped), []);
    }
}
