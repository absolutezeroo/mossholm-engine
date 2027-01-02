//! What containers hold, as the blocks beside them are told: after each change, whatever is not read yet.

use crate::realm::{MainMut, MainState as _, RealmBlocks};
use std::num::NonZeroU16;

use game_content::blocks::{LoadedPacks, PackSource, load_packs, load_sensed};
use game_content::pack_rules::load_item_tags;
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::ItemId;
use game_sim::Blocks;
use game_voxel::{BlockId, ChunkPos, ChunkStorage};

use super::*;
use crate::edit::EditHolds;
use crate::inventory::HeldStack;
use crate::inventory::containers::follow_content;
use crate::mechanisms::BlockContainers;
use crate::mechanisms::senses::SenseRules;

/// The cell between the two containers.
const HERE: BlockPos = BlockPos::new(5, 5, 5);
const WEST: BlockPos = BlockPos::new(4, 5, 5);
const EAST: BlockPos = BlockPos::new(6, 5, 5);

fn packs() -> LoadedPacks {
    let counting = |senses: &str| {
        format!(
            r#"(color: (1, 1, 1), properties: {{ "level": int(0, 15) }}, components: [
                senses(box: (-1, 0, 0, 1, 0, 0), shows: "level", keeps_ms: 0, {senses})])"#
        )
    };
    let mut loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "box.ron",
                r#"(color: (1, 1, 1), components: [interact(action: use), push(reaction: stays),
                    container(screen: "mossholm:box")])"#,
            ),
            ("all.ron", &counting("counts: held")),
            ("gems.ron", &counting(r#"counts: held, only: ["mossholm:gem"]"#)),
            ("full.ron", &counting("counts: fullness")),
        ],
        tag_files: &[],
        item_files: &[("gem.ron", "(stack: (max: 4))"), ("ore.ron", "()")],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[(
            "box.ron",
            r#"(slots: [(name: "one", count: 1, from: Block), (name: "two", count: 1, from: Block)])"#,
        )],
        sky_files: &[],
        gauge_files: &[], mode_files: &[], hand_files: &[],
        gauge_change_files: &[],
        mode_change_files: &[],
    }])
    .unwrap();
    let tags = load_item_tags::<&str>(&[], &loaded).unwrap();
    loaded.rules.senses = load_sensed(&loaded, &tags).unwrap();
    loaded
}

struct Room {
    app: App,
    ids: u64,
}

impl Room {
    /// `sensor` between two containers, whose stacks are not read yet.
    fn new(sensor: &str) -> Self {
        let loaded = packs();
        let id = |name: &str| {
            let block = loaded
                .registry
                .type_of(&format!("mossholm:{name}"))
                .unwrap();
            loaded.registry.default_state(block).unwrap()
        };
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::Uniform(BlockId::AIR));
        for (pos, name) in [(WEST, "box"), (HERE, sensor), (EAST, "box")] {
            world.set_block(pos, id(name)).unwrap();
        }
        let mut updates = BlockUpdates::default();
        updates.senses.rules = Arc::new(SenseRules::new(&loaded.rules.senses, &loaded.registry));
        updates.senses.settled(HERE, Some(id(sensor)));
        let mut app = App::new();
        app.insert_resource(BlockContainers(Arc::new(loaded.rules.containers.clone())))
            .insert_resource(PackScreens {
                inventory: None,
                defs: loaded.screens.clone(),
            })
            .insert_resource(Blocks(loaded.registry.clone()))
            .insert_resource(Items(loaded.items.clone()))
            .insert_main(RealmBlocks(world))
            .insert_main(updates)
            .init_main::<EditHolds>()
            .init_main::<Containers>()
            .init_resource::<ContainerBlocks>()
            .init_resource::<MoversLimits>()
            .add_systems(Update, (follow_content, tell, count_held).chain());
        Self { app, ids: 0 }
    }

    fn put(&mut self, cell: BlockPos, slot: u16, name: &str, count: u16) {
        self.ids += 1;
        let held = HeldStack {
            item: ItemId::new(self.ids).unwrap(),
            name: format!("mossholm:{name}"),
            quantity: NonZeroU16::new(count).unwrap(),
            wear: 0,
            data: None,
            inside: None,
        };
        let mut containers = self.app.world_mut().main_state_mut::<Containers>().unwrap();
        containers.get_mut(cell).unwrap().stacks.insert(slot, held);
    }

    /// Both containers are read, and hold nothing.
    fn read(&mut self) {
        for cell in [WEST, EAST] {
            let mut containers = self.app.world_mut().main_state_mut::<Containers>().unwrap();
            containers.hold(cell, Inventory::default());
            // As a read does.
            containers.get_mut(cell).unwrap();
        }
    }

    /// The step its sensor would show, and whether nothing is missing of what it counted.
    fn shows(&mut self) -> (u8, bool) {
        self.app.update();
        let updates = self.app.world().main_state::<BlockUpdates>().unwrap();
        let tally = updates.senses.tally(HERE).unwrap();
        let block = updates.senses.state(HERE).unwrap();
        let sensor = updates.senses.rules.sensor(block).unwrap();
        (sensor.showing(tally).unwrap().0, tally.known)
    }
}

/// What the blocks that move stacks do of it for those that count.
fn tell(mut containers: MainMut<'_, '_, Containers>, mut updates: MainMut<'_, '_, BlockUpdates>) {
    updates.senses.contents(containers.take_stirred());
}

#[test]
fn what_the_containers_around_hold_is_counted_together() {
    for (sensor, steps) in [("all", [0, 3, 5, 5]), ("gems", [0, 0, 2, 2])] {
        let mut room = Room::new(sensor);
        assert_eq!(room.shows(), (0, false), "not read: asked for");
        let containers = room.app.world().main_state::<Containers>().unwrap();
        assert_eq!(containers.reading(WEST), Some(true));
        room.read();
        assert_eq!(room.shows(), (steps[0], true));
        room.put(WEST, 0, "ore", 3);
        assert_eq!(room.shows(), (steps[1], true));
        room.put(EAST, 1, "gem", 2);
        assert_eq!(room.shows(), (steps[2], true));
        // Nothing changed: nothing is counted.
        assert_eq!(room.shows(), (steps[3], true));
        assert_eq!(
            room.app
                .world()
                .main_state::<BlockUpdates>()
                .unwrap()
                .senses
                .len(),
            1,
            "only to be shown"
        );
    }
}

#[test]
fn how_full_they_are_is_by_whole_stacks() {
    let mut room = Room::new("full");
    room.shows();
    room.read();
    assert_eq!(room.shows(), (0, true));
    room.put(WEST, 0, "ore", 1);
    assert_eq!(room.shows(), (1, true), "not empty");
    for (cell, slot) in [(WEST, 0), (WEST, 1), (EAST, 0)] {
        room.put(cell, slot, "gem", 4);
    }
    // Three slots of four: 1 and 14 × 3 / 4.
    assert_eq!(room.shows(), (11, true));
    room.put(EAST, 1, "gem", 3);
    assert_eq!(room.shows().0, 14, "not full");
    room.put(EAST, 1, "gem", 4);
    assert_eq!(room.shows(), (15, true));
    // Of a type the content lost: its slot is taken.
    room.put(EAST, 1, "lost", 1);
    assert_eq!(room.shows(), (15, true));
}

#[test]
fn a_container_in_a_chunk_not_loaded_is_missing() {
    let mut room = Room::new("all");
    room.shows();
    room.read();
    room.put(WEST, 0, "ore", 3);
    assert_eq!(room.shows(), (3, true));
    let mut world = room
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.remove_chunk(ChunkPos::new(0, 0, 0));
    let mut updates = room
        .app
        .world_mut()
        .main_state_mut::<BlockUpdates>()
        .unwrap();
    updates.senses.contents([WEST]);
    assert_eq!(room.shows(), (0, false), "nothing is taken off for it");
}
