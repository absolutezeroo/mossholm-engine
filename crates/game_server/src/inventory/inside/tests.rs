use game_content::blocks::{LoadedPacks, PackSource, load_packs};
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_content::{items::ItemTags, pack_rules::load_holders};
use game_persistence::{RealmId, StoredStack};
use game_protocol::ItemId;

use super::*;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const ITEMS: [(&str, &str); 7] = [
    ("disk.ron", "(holds: (slots: 2, per_slot: 100))"),
    ("dust.ron", "(stack: (max: 8))"),
    ("blade.ron", "(durability: (max: 5))"),
    ("grain.ron", "(stack: (max: 8))"),
    (
        "pouch.ron",
        r#"(holds: (slots: 2, per_slot: 10, accepts: ["m:dust", "m:disk"], collects: true))"#,
    ),
    (
        "sack.ron",
        "(holds: (slots: 1, per_slot: 6, collects: true))",
    ),
    (
        "case.ron",
        r#"(holds: (slots: 1, per_slot: 6, rejects: ["m:dust"], collects: true))"#,
    ),
];
const HELD: ItemOwner = ItemOwner::Block(RealmId::MAIN, game_voxel::BlockPos::new(0, 0, 0));

fn items() -> Items {
    Items(loaded().items)
}

/// What the items say of what goes into them.
fn holders() -> HolderItems {
    load_holders(&loaded(), &ItemTags::default()).expect("names items")
}

fn loaded() -> LoadedPacks {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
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
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[],
        item_files: &ITEMS,
        item_change_files: &[],
        ..engine
    };
    load_packs(&[engine, pack]).expect("loads")
}

fn stack(slot: u16, name: &str, quantity: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(u64::from(slot) + 1).expect("not 0"),
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).expect("not 0"),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }
}

/// An inventory of 6 slots: a disk in the first, then `stacks`.
fn with_disk(stacks: &[(u16, &str, u16)]) -> Inventory {
    let mut all = vec![stack(0, "m:disk", 1)];
    all.extend((stacks.iter()).map(|&(slot, name, quantity)| stack(slot, name, quantity)));
    Inventory::from_stored(all)
}

struct Moving {
    items: Items,
    ids: ItemIds,
    most: usize,
}

impl Moving {
    fn new() -> Self {
        Self {
            items: items(),
            ids: ItemIds::of(100..200),
            most: 64,
        }
    }

    fn of(&self) -> Of<'static> {
        Of {
            owner: HELD,
            slots: 6,
            most: self.most,
            takes: &|_, _| true,
            holders: None,
        }
    }

    fn put(
        &mut self,
        inventory: &mut Inventory,
        what: (u16, u16, u32),
    ) -> Result<usize, &'static str> {
        let of = self.of();
        put(&self.items, &mut self.ids, inventory, &of, what).map(|ops| ops.len())
    }

    fn take(
        &mut self,
        inventory: &mut Inventory,
        what: (u16, u16, u32),
    ) -> Result<usize, &'static str> {
        let of = self.of();
        take_out(&self.items, &mut self.ids, inventory, &of, what).map(|ops| ops.len())
    }
}

/// Each slot's item and count.
fn held<'a>(stacks: impl Iterator<Item = (u16, &'a HeldStack)>) -> Vec<(u16, &'a str, u16)> {
    stacks
        .map(|(slot, stack)| (slot, stack.name.as_str(), stack.quantity.get()))
        .collect()
}

fn inside(inventory: &Inventory) -> Vec<(u16, &str, u16)> {
    let disk = inventory.get(0).expect("the disk");
    held((disk.inside.as_deref().into_iter().flatten()).map(|(&slot, stack)| (slot, stack)))
}

#[test]
fn what_is_put_inside_comes_out_in_stacks_of_its_usual_size() {
    let mut moving = Moving::new();
    let mut mine = with_disk(&[(1, "m:dust", 8), (2, "m:dust", 8), (3, "m:dust", 5)]);
    for from in 1..4 {
        let count = u32::from(mine.get(from).expect("held").quantity.get());
        assert_eq!(moving.put(&mut mine, (0, from, count)), Ok(1));
    }
    // One stack of 21 inside, past the item's 8.
    assert_eq!(inside(&mine), [(0, "m:dust", 21)]);
    assert_eq!(held(mine.iter()), [(0, "m:disk", 1)]);

    assert_eq!(moving.take(&mut mine, (0, 0, 20)), Ok(3));
    assert_eq!(inside(&mine), [(0, "m:dust", 1)]);
    let out = held(mine.iter());
    assert_eq!(
        out,
        [
            (0, "m:disk", 1),
            (1, "m:dust", 8),
            (2, "m:dust", 8),
            (3, "m:dust", 4),
        ]
    );
    // The last of it: the disk holds nothing again, and nothing was made or lost.
    assert_eq!(moving.take(&mut mine, (0, 0, 1)), Ok(1));
    assert!(!mine.get(0).expect("the disk").holds_stacks());
    assert_eq!(super::super::plain(&mine, 6, "m:dust"), 21);
}

#[test]
fn a_put_that_does_not_fit_changes_nothing() {
    let mut moving = Moving::new();
    let mut mine = with_disk(&[(1, "m:dust", 8), (2, "m:grain", 8), (3, "m:blade", 1)]);
    let before = mine.clone();
    // Past what is held, into itself, from an empty slot, into what holds nothing.
    for what in [(0, 1, 9), (0, 1, 0), (0, 0, 1), (0, 5, 1), (1, 2, 1)] {
        assert!(moving.put(&mut mine, what).is_err(), "{what:?}");
        assert_eq!(mine, before, "{what:?}");
    }
    // Two slots inside, taken: a third kind has none.
    assert_eq!(moving.put(&mut mine, (0, 1, 8)), Ok(1));
    assert_eq!(moving.put(&mut mine, (0, 3, 1)), Ok(1));
    let full = mine.clone();
    assert_eq!(moving.put(&mut mine, (0, 2, 1)), Err("no room inside"));
    assert_eq!(mine, full);
}

#[test]
fn a_pile_of_holders_takes_nothing() {
    let mut moving = Moving::new();
    let mut mine = Inventory::from_stored(vec![stack(0, "m:disk", 2), stack(1, "m:dust", 8)]);
    let before = mine.clone();
    assert!(moving.put(&mut mine, (0, 1, 8)).is_err());
    assert_eq!(mine, before);
}

#[test]
fn a_move_may_not_bring_more_stacks_inside_than_its_side_holds() {
    let mut moving = Moving::new();
    let mut mine = with_disk(&[(1, "m:dust", 8)]);
    assert_eq!(moving.put(&mut mine, (0, 1, 8)), Ok(1));
    let theirs = Inventory::default();
    let mover = ItemOwner::Player(game_protocol::PlayerId::FIRST);
    let disk = mine.get(0).expect("the disk");
    let at = |owner, slot| ItemSlot { owner, slot };
    let ops = [ItemOp::Move {
        from: saved(mover, 0, disk),
        to: at(HELD, 0),
    }];
    let sides = [(mover, &mine), (HELD, &theirs)];
    assert!(overfills(&ops, sides, 0));
    assert!(!overfills(&ops, sides, 1));
}

#[test]
fn an_item_that_stacks_to_one_stays_alone_inside() {
    let mut moving = Moving::new();
    let mut mine = with_disk(&[(1, "m:blade", 1), (2, "m:blade", 1)]);
    assert_eq!(moving.put(&mut mine, (0, 1, 1)), Ok(1));
    assert_eq!(moving.put(&mut mine, (0, 2, 1)), Ok(1));
    assert_eq!(inside(&mine), [(0, "m:blade", 1), (1, "m:blade", 1)]);
}

#[test]
fn the_stacks_inside_all_holders_are_bounded() {
    let mut moving = Moving::new();
    moving.most = 1;
    let mut mine = with_disk(&[(1, "m:dust", 8), (2, "m:grain", 8)]);
    assert_eq!(moving.put(&mut mine, (0, 1, 8)), Ok(1));
    assert_eq!(
        moving.put(&mut mine, (0, 2, 1)),
        Err("too many stacks inside its stacks")
    );
}

#[test]
fn a_holder_that_holds_goes_into_no_other_and_merges_with_none() {
    let mut moving = Moving::new();
    let mut mine = with_disk(&[(1, "m:dust", 8)]);
    let other = stack(2, "m:disk", 1);
    let mut all = Inventory::from_stored(vec![stack(0, "m:disk", 1), stack(1, "m:dust", 8), other]);
    // Empty, one disk goes into another; full, it does not.
    assert_eq!(moving.put(&mut all, (0, 2, 1)), Ok(1));
    assert_eq!(moving.put(&mut mine, (0, 1, 8)), Ok(1));
    let full = mine.get(0).expect("the disk");
    assert!(full.holds_stacks() && !full.stacks_with(full) && !full.is_plain());
    let mut two = Inventory::from_stored(vec![stack(0, "m:disk", 1), stack(1, "m:disk", 1)]);
    two.stacks.insert(1, full.clone());
    assert_eq!(
        moving.put(&mut two, (0, 1, 1)),
        Err("a stack that holds stacks goes into no other")
    );
}

/// [`put`], with the rule of what goes in.
fn put_by_rule(
    moving: &mut Moving,
    inventory: &mut Inventory,
    what: (u16, u16, u32),
) -> Result<usize, &'static str> {
    let holders = holders();
    let of = Of {
        holders: Some(&holders),
        ..moving.of()
    };
    put(&moving.items, &mut moving.ids, inventory, &of, what).map(|ops| ops.len())
}

#[test]
fn only_what_a_holder_accepts_goes_in_and_what_is_there_comes_out() {
    let mut moving = Moving::new();
    let mut mine = Inventory::from_stored(vec![
        stack(0, "m:pouch", 1),
        stack(1, "m:dust", 8),
        stack(2, "m:grain", 8),
        stack(3, "m:disk", 1),
    ]);
    let refused = Err("that stack does not take such an item");
    let before = mine.clone();
    assert_eq!(put_by_rule(&mut moving, &mut mine, (0, 2, 1)), refused);
    assert_eq!(mine, before);
    assert_eq!(put_by_rule(&mut moving, &mut mine, (0, 1, 8)), Ok(1));
    // A holder it accepts, empty.
    assert_eq!(put_by_rule(&mut moving, &mut mine, (0, 3, 1)), Ok(1));
    assert_eq!(moving.take(&mut mine, (0, 1, 1)), Ok(1));

    // What came in before the rule stays, comes out, and does not go back.
    assert_eq!(moving.put(&mut mine, (0, 2, 8)), Ok(1));
    assert_eq!(inside(&mine), [(0, "m:dust", 8), (1, "m:grain", 8)]);
    assert_eq!(moving.take(&mut mine, (0, 1, 8)), Ok(1));
    let back = (mine.iter()).find(|(_, held)| held.name == "m:grain");
    let (slot, _) = back.expect("out");
    assert_eq!(put_by_rule(&mut moving, &mut mine, (0, slot, 8)), refused);
}

const GROUND: ItemOwner = ItemOwner::Lying(RealmId::MAIN, game_voxel::ChunkPos::new(0, 0, 0));

/// Has `inventory` collect `lies`, on the ground, `most` stacks inside at most: how many operations it took,
/// and what is left there.
fn gathered(inventory: &mut Inventory, lies: StoredStack, most: usize) -> (usize, u16) {
    let mut moving = Moving::new();
    let mut ground = Inventory::from_stored(vec![StoredStack {
        item: ItemId::new(50).expect("not 0"),
        slot: 0,
        ..lies
    }]);
    let held = ground.get(0).expect("lies").clone();
    let from = saved(GROUND, 0, &held);
    let rules = (&holders(), most);
    let ops = gather(
        &moving.items,
        &mut moving.ids,
        inventory,
        rules,
        (&held, from),
    );
    for (slot, op) in &ops {
        apply_gathered(&mut ground, inventory, (*slot, op));
    }
    let left = ground.get(0).map_or(0, |held| held.quantity.get());
    (ops.len(), left)
}

fn inside_of(inventory: &Inventory, slot: u16) -> Vec<(u16, &str, u16)> {
    let holder = inventory.get(slot).expect("a holder");
    held((holder.inside.as_deref().into_iter().flatten()).map(|(&slot, stack)| (slot, stack)))
}

#[test]
fn what_is_picked_up_goes_first_where_some_of_it_is_then_by_slot() {
    // Worn, the pouch comes after the sack; the case rejects it, the disk collects nothing, and what is in a
    // grid is no bag of its player's.
    let worn = FIRST_WORN_SLOT;
    let mut pouch = stack(4, "m:pouch", 1);
    pouch.slot = worn;
    pouch.inside = vec![StoredStack {
        item: ItemId::new(60).expect("not 0"),
        ..stack(0, "m:dust", 3)
    }];
    let mut in_grid = stack(5, "m:sack", 1);
    in_grid.slot = FIRST_GRID_SLOT;
    let mut mine = Inventory::from_stored(vec![
        stack(0, "m:disk", 1),
        stack(1, "m:case", 1),
        stack(2, "m:sack", 1),
        pouch,
        in_grid,
    ]);
    // 7 onto the 3 there, 10 in its second slot, 6 in the sack: 2 are left.
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 25), 64), (3, 2));
    assert_eq!(
        inside_of(&mine, worn),
        [(0, "m:dust", 10), (1, "m:dust", 10)]
    );
    assert_eq!(inside_of(&mine, 2), [(0, "m:dust", 6)]);
    for slot in [0, 1, FIRST_GRID_SLOT] {
        assert_eq!(inside_of(&mine, slot), [], "{slot}");
    }
    let full = mine.clone();
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 2), 64), (0, 2));
    assert_eq!(mine, full);
}

#[test]
fn a_whole_stack_picked_up_keeps_its_id() {
    let mut mine = Inventory::from_stored(vec![stack(0, "m:pouch", 1)]);
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 4), 64), (1, 0));
    let pouch = mine.get(0).and_then(|held| held.inside.as_deref());
    let there = pouch.and_then(|inside| inside.get(&0)).expect("in");
    assert_eq!(there.item.get(), 50);
}

#[test]
fn picking_up_keeps_to_the_stacks_that_all_holders_may_hold() {
    let mut mine = Inventory::from_stored(vec![stack(0, "m:pouch", 1), stack(1, "m:sack", 1)]);
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 25), 1), (1, 15));
    assert_eq!(mine.inside_total(), 1);
    // What needs no stack more still goes.
    let mut mine = Inventory::from_stored(vec![stack(0, "m:pouch", 1)]);
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 4), 1), (1, 0));
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 9), 1), (1, 3));
}

#[test]
fn a_full_holder_is_collected_by_none_and_a_pile_of_them_collects_nothing() {
    let mut mine = Inventory::from_stored(vec![stack(0, "m:pouch", 1)]);
    let mut disk = stack(1, "m:disk", 1);
    disk.inside = vec![stack(6, "m:dust", 1)];
    assert_eq!(gathered(&mut mine, disk, 64), (0, 1));
    let mut mine = Inventory::from_stored(vec![stack(0, "m:pouch", 2)]);
    assert_eq!(gathered(&mut mine, stack(0, "m:dust", 1), 64), (0, 1));
}
