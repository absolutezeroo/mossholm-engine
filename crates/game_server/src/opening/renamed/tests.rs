//! A world whose packs gave names up: opened, it has those of today, for good.

use std::num::{NonZeroU16, NonZeroU32};
use std::path::Path;

use game_content::pack::ENGINE_PACK_ID;
use game_persistence::{
    ItemOp, ItemOwner, ItemSlot, MetaChange, MetaKey, Outcome, RealmId, Request, Stack, TickBatch,
};
use game_protocol::ItemId;
use game_voxel::BlockPos;
use sqlx::{ConnectOptions as _, Connection as _};

use super::*;
use crate::inventory::kept;
use crate::test_support::{TempDir, shipped_content, worlds_config};
use crate::{open_world, opening::OpenedStore, opening::open_world_database};

/// The world of `worlds`, its packs having given `names` up.
fn open(worlds: &TempDir, names: &[(NameKind, &str, &str)]) -> OpenedStore {
    let config = worlds_config(&worlds.0);
    let (registry, mut pack) = shipped_content();
    let names = names
        .iter()
        .map(|&(kind, from, to)| (kind, from.to_owned(), to.to_owned()));
    pack.content.renames = names.collect();
    let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
    open_world_database(&config.world_store_settings(), opened, &registry).unwrap()
}

/// What an item carries of these improvements.
fn improved(all: &[(&str, u8)]) -> StackData {
    let mut bytes = Vec::new();
    for (name, level) in all {
        bytes.extend(improvement_bytes(name).unwrap());
        bytes.push(*level);
    }
    let mods = StackData::with(None, "m", Some(&b"kept by m:keen"[..]));
    StackData::with(mods.as_ref(), ENGINE_PACK_ID, Some(&bytes)).unwrap()
}

/// The stacks of the world's database: what each is, and what it carries.
fn stacks(database: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(database)
            .connect()
            .await
            .unwrap();
        let all = sqlx::query_as("SELECT type_name, data FROM item ORDER BY item_id")
            .fetch_all(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        all
    })
}

#[test]
fn a_world_has_the_names_of_today_once_it_is_opened() {
    let worlds = TempDir::new("opening", "renamed");
    let OpenedStore { mut world, closer } = open(&worlds, &[]);
    assert_eq!(world.report.renamed, 0);
    let count = NonZeroU32::new(9).unwrap();
    let first = world.database.0.reserve_item_ids_blocking(count).unwrap();
    let mut items = Vec::new();
    let both = improved(&[("m:keen", 2), ("m:sharp", 1), ("m:tough", 4)]);
    for (number, name, data) in [
        (0, "m:gem", None),
        (1, "m:stone", Some(improved(&[("m:tough", 1)]))),
        (2, "m:gem", Some(both)),
        (3, "m:blade", Some(improved(&[("m:keen", 3)]))),
    ] {
        let stack = Stack {
            item: ItemId::new(first.get() + number).unwrap(),
            at: ItemSlot {
                owner: ItemOwner::Block(RealmId::MAIN, BlockPos::new(3, 64, -5)),
                slot: u16::try_from(number).unwrap(),
            },
            quantity: NonZeroU16::MIN,
        };
        items.push(ItemOp::Create {
            stack,
            name: name.to_owned(),
        });
        if let Some(data) = data {
            let data = Some(Box::from(&*data.into_bytes()));
            items.push(ItemOp::SetData { from: stack, data });
        }
    }
    let danger = MetaChange {
        key: MetaKey::Danger,
        value: Some("m:grim".to_owned()),
    };
    let batch = TickBatch {
        items,
        meta: vec![danger],
        ..TickBatch::default()
    };
    let saved = world.database.0.call_blocking(Request::CommitTick(batch));
    assert!(matches!(saved, Ok(Outcome::TickCommitted(_))), "{saved:?}");
    let database = world.dir.join(crate::world::DATABASE_FILE);
    drop(world);
    closer.close().unwrap();
    let before = stacks(&database);

    let names = [
        (NameKind::Item, "m:gem", "m:ruby"),
        (NameKind::Improvement, "m:keen", "m:sharp"),
        // No item, whatever the name.
        (NameKind::Creature, "m:stone", "m:golem"),
        (NameKind::Danger, "m:grim", "mossholm_survival:calm"),
    ];
    let OpenedStore { world, closer } = open(&worlds, &names);
    // Two items, the data of two stacks, the danger.
    assert_eq!(world.report.renamed, 5);
    assert_eq!(world.danger.name(), Some("mossholm_survival:calm"));
    drop(world);
    closer.close().unwrap();
    let after = stacks(&database);
    let all: Vec<&str> = after.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(all, ["m:ruby", "m:stone", "m:ruby", "m:blade"]);
    let carried = |number: usize| after[number].1.clone().map(StackData::new);
    assert_eq!(carried(0), None);
    assert_eq!(after[1].1, before[1].1, "nothing of it changed its name");
    // Under both names, the higher of its levels; beside it, what a mod keeps is its own.
    let of_two = carried(2).unwrap();
    assert_eq!(kept(Some(&of_two)), [("m:sharp", 2), ("m:tough", 4)]);
    assert_eq!(of_two.compartment("m"), Some(&b"kept by m:keen"[..]));
    assert_eq!(kept(carried(3).as_ref()), [("m:sharp", 3)]);

    let OpenedStore { world, closer } = open(&worlds, &names);
    assert_eq!(world.report.renamed, 0, "once");
    drop(world);
    closer.close().unwrap();
    assert_eq!(stacks(&database), after);
}
