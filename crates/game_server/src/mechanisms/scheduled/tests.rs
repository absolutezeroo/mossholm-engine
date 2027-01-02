//! The scheduled changes over whole ticks, with a block pressed for a while: when it goes back,
//! what drops the change or puts it off, what a load finds, and that nothing pending costs
//! nothing.

use crate::edit::{FlowContext, FrameEdits};
use game_content::blocks::RevertRule;
use game_sim::VoxelWorld;
use game_voxel::Aabb;
use game_voxel::{ChunkStorage, Face};

use super::*;
use crate::world::{ChunkMessages, ChunkResidency, ModifiedCaps, chunk_data};

const BUTTON: &str = "mossholm_survival:stone_button";
/// The shipped button's 1500 ms.
const AFTER: u32 = 45;

struct Game {
    world: VoxelWorld,
    registry: BlockRegistry,
    scheduled: ScheduledChanges,
    residency: ChunkResidency,
    messages: ChunkMessages,
    caps: ModifiedCaps,
    limits: ScheduleLimits,
    now: u32,
}

fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

impl Game {
    /// Two chunks of air along x.
    fn new() -> Self {
        Self::of(game_content::test_support::shipped())
    }

    fn of(loaded: game_content::blocks::LoadedPacks) -> Self {
        let rules = RevertRules::new(&loaded.rules.reverts, &loaded.registry);
        let mut game = Self {
            world: VoxelWorld::default(),
            registry: loaded.registry,
            scheduled: ScheduledChanges {
                reverts: Arc::new(rules),
                ..ScheduledChanges::default()
            },
            residency: ChunkResidency::default(),
            messages: ChunkMessages(BTreeMap::new()),
            caps: ModifiedCaps {
                global: 100,
                per_client: 100,
            },
            limits: ScheduleLimits::default(),
            now: 10,
        };
        for x in 0..2 {
            game.load(ChunkPos::new(x, 0, 0), ChunkStorage::default());
        }
        game
    }

    fn load(&mut self, chunk: ChunkPos, blocks: ChunkStorage) {
        self.messages
            .0
            .insert(chunk, chunk_data(chunk, &blocks).unwrap());
        self.world.insert_chunk(chunk, blocks);
    }

    fn button(&self, pressed: bool) -> BlockId {
        self.registry
            .id_of(&format!(
                "{BUTTON}[facing=north,mount=behind,pressed={pressed}]"
            ))
            .unwrap()
    }

    /// One tick: `writes`, as edits make them, then what is due. Its frame.
    fn tick(
        &mut self,
        writes: &[(BlockPos, BlockId)],
        observed: impl Fn(ChunkPos) -> bool,
        bodies: &[Aabb],
    ) -> FrameEdits {
        let mut frame = FrameEdits::default();
        for &(pos, block) in writes {
            self.world.set_block(pos, block).unwrap();
            let cell = Cell::single(block);
            frame.record(&mut self.messages, pos, [cell, cell], BlockId::AIR);
        }
        let mut ctx = FlowContext {
            world: &mut self.world,
            registry: &self.registry,
            residency: &mut self.residency,
            caps: self.caps,
            messages: &mut self.messages,
            now: self.now,
        };
        frame.fire(
            &mut ctx,
            &mut self.scheduled,
            &mut { self.limits },
            observed,
            bodies,
        );
        frame.schedule(&mut self.scheduled, self.now);
        self.now += 1;
        frame
    }

    fn write(&mut self, pos: BlockPos, block: BlockId) {
        self.tick(&[(pos, block)], |_| true, &[]);
    }

    /// Ticks until `pos` no longer holds `block`; how many, `None` past `most`.
    fn changes_after(&mut self, pos: BlockPos, block: BlockId, most: u32) -> Option<u32> {
        (1..=most).find(|_| {
            self.tick(&[], |_| true, &[]);
            self.world.block(pos) != Some(block)
        })
    }
}

/// The box of a player standing in the middle of `pos`.
fn body(pos: BlockPos) -> Aabb {
    let mut feet = game_voxel::SubBlockPos::from_block(pos);
    feet.x += game_voxel::SUB_BLOCK_UNITS / 2;
    feet.z += game_voxel::SUB_BLOCK_UNITS / 2;
    game_sim::BodyMotion::DEFAULT.aabb(feet)
}

/// A press goes back once its time has passed, as a change of the frame; then nothing waits.
#[test]
fn a_pressed_block_goes_back_on_time() {
    let mut game = Game::new();
    let (rest, pressed) = (game.button(false), game.button(true));
    let pos = at(3, 4, 5);
    game.write(pos, rest);
    assert!(game.scheduled.is_empty(), "at rest nothing is owed");
    game.write(pos, pressed);
    assert_eq!(game.scheduled.len(), 1);
    assert_eq!(game.changes_after(pos, pressed, 100), Some(AFTER));
    assert_eq!(game.world.block(pos), Some(rest));
    assert!(game.residency.is_modified(pos.chunk()), "to be saved");
    assert_eq!((game.scheduled.made, game.scheduled.len()), (1, 0));
    assert!(!game.tick(&[], |_| true, &[]).has_changes());
}

/// What was owed goes with the state that owed it: a block broken, replaced or pressed again
/// after being broken keeps nothing of the first press.
#[test]
fn a_change_since_drops_what_was_owed() {
    let mut game = Game::new();
    let pressed = game.button(true);
    let stone = game.registry.id_of("mossholm_survival:stone").unwrap();
    let pos = at(3, 4, 5);
    game.write(pos, pressed);
    game.write(pos, stone);
    assert!(game.scheduled.is_empty());
    game.write(pos, pressed);
    for _ in 0..20 {
        game.tick(&[], |_| true, &[]);
    }
    // Broken and set again in one tick: the time starts again.
    game.tick(&[(pos, BlockId::AIR), (pos, pressed)], |_| true, &[]);
    assert_eq!(game.changes_after(pos, pressed, 100), Some(AFTER));
    // The same state written again (its fluid alone changed) keeps its time.
    game.write(pos, pressed);
    for _ in 0..20 {
        game.tick(&[], |_| true, &[]);
    }
    game.write(pos, pressed);
    assert_eq!(game.changes_after(pos, pressed, 100), Some(AFTER - 21));
    // A cell changed behind the frame's back is never written over.
    game.write(pos, pressed);
    game.world.set_block(pos, stone).unwrap();
    for _ in 0..=AFTER {
        game.tick(&[], |_| true, &[]);
    }
    assert_eq!(game.world.block(pos), Some(stone));
    assert_eq!((game.scheduled.stale, game.scheduled.len()), (1, 0));
}

/// A block edited in the tick its change is due: the edit wins.
#[test]
fn an_edit_in_the_tick_it_is_due_wins() {
    let mut game = Game::new();
    let pressed = game.button(true);
    let pos = at(3, 4, 5);
    game.write(pos, pressed);
    for _ in 1..AFTER {
        game.tick(&[], |_| true, &[]);
    }
    game.write(pos, BlockId::AIR);
    assert_eq!(game.world.block(pos), Some(BlockId::AIR));
    assert_eq!((game.scheduled.made, game.scheduled.len()), (0, 0));

    // Broken and pressed again in that very tick: its time starts again.
    game.write(pos, pressed);
    for _ in 1..AFTER {
        game.tick(&[], |_| true, &[]);
    }
    game.tick(&[(pos, BlockId::AIR), (pos, pressed)], |_| true, &[]);
    assert_eq!(game.changes_after(pos, pressed, 100), Some(AFTER));
}

/// Nothing changes where no client looks; it does, late, once one does.
#[test]
fn an_unobserved_chunk_waits() {
    let mut game = Game::new();
    let pressed = game.button(true);
    let (near, far) = (at(3, 4, 5), at(40, 4, 5));
    game.tick(&[(near, pressed), (far, pressed)], |_| true, &[]);
    for _ in 0..200 {
        game.tick(&[], |chunk| chunk.x == 0, &[]);
    }
    assert_ne!(game.world.block(near), Some(pressed));
    assert_eq!(game.world.block(far), Some(pressed));
    assert_eq!(game.changes_after(far, pressed, 5), Some(1));
}

/// A block solid at rest only never closes on a player: it waits for them to leave, however
/// long, trying at its pace; and past the modified chunks' cap it waits for room.
#[test]
fn a_player_in_the_way_puts_it_off_until_they_leave() {
    let mut game = Game::new();
    let state = |game: &Game, open: &str| {
        game.registry
            .id_of(&format!(
                "mossholm_survival:oak_planks_gate[facing=north,open={open}]"
            ))
            .unwrap()
    };
    let (closed, open) = (state(&game, "closed"), state(&game, "front"));
    // A gate that closes by itself, as a pack could write one with `interact`.
    let mut of = vec![None; game.registry.len()];
    of[usize::from(open.0)] = Some(Revert {
        to: Some(closed),
        after: 5,
    });
    game.scheduled.reverts = Arc::new(RevertRules::from_states(of));
    game.limits.retry_ticks = 3;
    let pos = at(3, 4, 5);
    let blocked = [body(pos)];

    game.write(pos, open);
    for _ in 0..3_000 {
        game.tick(&[], |_| true, &blocked);
        assert_eq!(game.world.block(pos), Some(open));
    }
    // Due after 5 ticks, then every third.
    assert_eq!((game.scheduled.put_off, game.scheduled.len()), (999, 1));
    assert!(game.changes_after(pos, open, 3).is_some());
    assert_eq!(game.world.block(pos), Some(closed));

    let other = at(40, 4, 5);
    game.caps.global = 1;
    game.write(other, open);
    for _ in 0..60 {
        game.tick(&[], |_| true, &[]);
    }
    assert_eq!(game.world.block(other), Some(open), "no room to save it");
    game.caps.global = 2;
    assert!(game.changes_after(other, open, 3).is_some());
}

/// Blocks left pressed in many chunks modify no more of them, going back, than one client may:
/// they are no player's. The others wait, and follow as chunks are saved and leave.
#[test]
fn going_back_takes_one_clients_share_of_the_modified_chunks() {
    let mut game = Game::new();
    game.caps.per_client = 1;
    let pressed = game.button(true);
    let cells = [at(3, 4, 5), at(40, 4, 5)];
    game.tick(&cells.map(|pos| (pos, pressed)), |_| true, &[]);
    for _ in 0..200 {
        game.tick(&[], |_| true, &[]);
    }
    assert_eq!(game.residency.modified_len(), 1);
    assert_eq!((game.scheduled.made, game.scheduled.len()), (1, 1));
    // A chunk its player modified already has its place.
    game.residency.mark_modified_by(cells[1].chunk(), None);
    assert!(game.changes_after(cells[1], pressed, 20).is_some());
}

/// The tick's budget, in all and per chunk, bounds the changes; the others come next.
#[test]
fn a_burst_is_spread_over_ticks() {
    let mut game = Game::new();
    let pressed = game.button(true);
    game.limits.per_tick = 5;
    game.limits.per_chunk = 3;
    let writes: Vec<_> = (0..10)
        .flat_map(|z| [(at(1, 1, z), pressed), (at(40, 1, z), pressed)])
        .collect();
    game.tick(&writes, |_| true, &[]);
    let mut made = Vec::new();
    while !game.scheduled.is_empty() {
        let before = game.scheduled.made;
        let frame = game.tick(&[], |_| true, &[]);
        let count = game.scheduled.made - before;
        assert_eq!(frame.records().count() as u64, count);
        for x in 0..2 {
            let here = frame.records().filter(|record| record.pos.chunk().x == x);
            assert!(here.count() <= 3, "a chunk's share");
        }
        if count > 0 {
            made.push(count);
        }
    }
    assert_eq!(made.iter().sum::<u64>(), 20);
    assert!(made.iter().all(|&count| count <= 5), "{made:?}");
}

/// A chunk that comes back pressed goes back at once, whatever stopped its time; one that left
/// is owed nothing meanwhile. A chunk without such a state is not read.
#[test]
fn a_load_finds_what_a_stop_left() {
    let mut game = Game::new();
    let pressed = game.button(true);
    let pos = at(3, 4, 5);
    game.write(pos, pressed);
    game.scheduled.unloaded(pos.chunk());
    assert!(game.scheduled.is_empty());

    let blocks = game.world.chunk(pos.chunk()).unwrap().clone();
    let rules = Arc::clone(&game.scheduled.reverts);
    let owed = rules.scan(&blocks, None);
    assert_eq!(owed, [pos.split().1]);
    let mut parts = ChunkStorage::default();
    parts.set(pos.split().1, pressed);
    assert!(rules.scan(&blocks, Some(&parts)).is_empty(), "a mixed cell");
    assert!(rules.scan(&ChunkStorage::default(), None).is_empty());

    let world = game.world.clone();
    game.scheduled
        .integrated(pos.chunk(), &owed, |at| world.block(at), game.now);
    assert_eq!(game.changes_after(pos, pressed, 5), Some(1));
}

/// Only an edit that would add a change to a full chunk is refused.
#[test]
fn a_full_chunk_refuses_one_more() {
    let mut game = Game::new();
    let (rest, pressed) = (game.button(false), game.button(true));
    for x in 0..2 {
        game.write(at(x, 1, 1), pressed);
    }
    let press = |expected| Edit::Interact {
        block: at(5, 1, 1),
        face: Face::NegZ,
        hit: [128, 128, 0],
        expected,
    };
    let refuses = |edit, pos, max| {
        game.scheduled
            .refuses(&game.world, &game.registry, (edit, None), &[pos], max)
            .is_some()
    };
    assert!(refuses(press(rest), at(5, 1, 1), 2));
    assert!(!refuses(press(rest), at(5, 1, 1), 3), "room left");
    assert!(!refuses(press(rest), at(1, 1, 1), 2), "already counted");
    assert!(!refuses(press(rest), at(40, 1, 1), 2), "another chunk");
    assert!(!refuses(press(pressed), at(5, 1, 1), 2), "changes nothing");
    let brk = Edit::Break { block: at(1, 1, 1) };
    assert!(!refuses(brk, at(5, 1, 1), 2), "owes nothing");
}

/// A break counts what the block leaves in its place (ADR 0033, amendment of 2026-12-23): one
/// that would go back by itself needs room as a press does.
#[test]
fn a_full_chunk_refuses_a_break_that_leaves_one_more() {
    let mut files = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_cover.ron",
        "(color: (1, 1, 1), properties: { \"pressed\": bool }, components: [orientable(family: horizontal), becomes(on_break: \"mossholm_survival:stone_button\")])",
    ));
    files.sort_unstable();
    let mut game = Game::of(game_content::test_support::shipped_with(&files).unwrap());
    let cover = |pressed: bool| {
        let key = format!("mossholm_survival:test_cover[facing=north,pressed={pressed}]");
        game.registry.id_of(&key).unwrap()
    };
    let covers = [cover(false), cover(true)];
    let pressed = game.button(true);
    game.write(at(0, 1, 1), pressed);
    for (cover, refused) in covers.into_iter().zip([false, true]) {
        let pos = at(5, 1, 1);
        game.world.set_block(pos, cover);
        let brk = Edit::Break { block: pos };
        let refuses = |max| {
            game.scheduled
                .refuses(&game.world, &game.registry, (brk, None), &[pos], max)
                .is_some()
        };
        assert_eq!(refuses(1), refused);
        assert!(!refuses(2), "room left");
    }
}

/// The rules follow the content: from every value a press writes but the one at rest, that of
/// `to` or the default's, never a time shorter than asked.
#[test]
fn the_states_owed_a_change_are_those_a_press_writes() {
    let game = Game::new();
    let rules = |to: Option<&str>, after_ms| {
        let rule = RevertRule {
            after_ms,
            to: to.map(str::to_owned),
        };
        let content = BTreeMap::from([(BUTTON.to_owned(), rule)]);
        RevertRules::new(&content, &game.registry)
    };
    let (rest, pressed) = (game.button(false), game.button(true));
    let ordinary = rules(None, 1001);
    let expected = Some(Revert {
        to: Some(rest),
        after: 31,
    });
    assert_eq!((ordinary.of(rest), ordinary.of(pressed)), (None, expected));
    // The shipped button writes `true` only: from there `to: "true"` owes nothing.
    assert!(rules(Some("true"), 1001).is_empty());
    assert!(rules(Some("nowhere"), 1001).is_empty());
    assert_eq!(rules(Some("false"), 1).of(pressed).unwrap().after, 1);
    let unknown = BTreeMap::from([(
        "ns:gone".to_owned(),
        RevertRule {
            after_ms: 500,
            to: None,
        },
    )]);
    assert!(RevertRules::new(&unknown, &game.registry).is_empty());
}

/// ADR 0056: every part of a pressed block of several cells goes back at once, as one change,
/// whichever of its cells comes due first; put off for all of them while a player stands in one or
/// the chunk of one is not there.
#[test]
fn a_block_of_several_cells_goes_back_whole() {
    let mut files = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_gate.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"open\": bool }, components: [multi_cell(cells: [(1, 0, 0)]), interact(property: \"open\", action: toggle, revert: (after_ms: 1000)), shape(collision: boxes([(0, 0, 0, 16, 16, 16)]))], permutations: [(when: { \"open\": \"true\" }, components: [shape(collision: empty, selection: boxes([(0, 0, 0, 16, 16, 2)]))])])",
    ));
    files.sort_unstable();
    let start = || {
        let mut game = Game::of(game_content::test_support::shipped_with(&files).unwrap());
        let part = |open: bool, part: u8| {
            let key = format!("mossholm_survival:test_gate[open={open},part={part}]");
            game.registry.id_of(&key).unwrap()
        };
        let [closed, open] = [false, true].map(|open| [part(open, 0), part(open, 1)]);
        // Across the border of two chunks.
        let cells = [at(31, 4, 5), at(32, 4, 5)];
        game.tick(&[(cells[0], open[0]), (cells[1], open[1])], |_| true, &[]);
        assert_eq!(game.scheduled.len(), 2);
        (game, cells, closed, open)
    };
    let (mut game, cells, closed, open) = start();
    assert_eq!(game.changes_after(cells[0], open[0], 100), Some(30));
    assert_eq!(cells.map(|cell| game.world.block(cell).unwrap()), closed);
    assert_eq!((game.scheduled.made, game.scheduled.stale), (1, 0));
    assert!(game.scheduled.is_empty());
    // In the second cell, while the first comes due.
    let (mut game, cells, closed, open) = start();
    let inside = [body(cells[1])];
    for _ in 0..60 {
        game.tick(&[], |_| true, &inside);
        assert_eq!(cells.map(|cell| game.world.block(cell).unwrap()), open);
    }
    assert!(game.scheduled.put_off > 0);
    assert!(game.changes_after(cells[0], open[0], 100).is_some());
    assert_eq!(cells.map(|cell| game.world.block(cell).unwrap()), closed);
    // The chunk of the second gone, then back.
    let (mut game, cells, closed, open) = start();
    let chunk = cells[1].chunk();
    let away = game.world.chunk(chunk).unwrap().clone();
    game.world.remove_chunk(chunk);
    game.scheduled.unloaded(chunk);
    assert_eq!(game.changes_after(cells[0], open[0], 60), None);
    game.load(chunk, away);
    assert!(game.changes_after(cells[0], open[0], 60).is_some());
    assert_eq!(cells.map(|cell| game.world.block(cell).unwrap()), closed);
    // One part gone: what the other was owed is dropped, and it goes by the rule of supports.
    let (mut game, cells, _, open) = start();
    game.write(cells[1], BlockId::AIR);
    assert_eq!(game.changes_after(cells[0], open[0], 60), None);
    assert!(game.scheduled.is_empty());
    assert_eq!(
        crate::mechanisms::support_of(&game.world, &game.registry, cells[0]),
        crate::mechanisms::Support::Lost
    );
}

/// A chunk's bound counts each part that would be owed a change: the last place is no room for two.
#[test]
fn a_full_chunk_counts_every_part() {
    let mut files = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_gate.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"open\": bool }, components: [multi_cell(cells: [(1, 0, 0)]), interact(property: \"open\", action: toggle, revert: (after_ms: 1000))])",
    ));
    files.sort_unstable();
    let mut game = Game::of(game_content::test_support::shipped_with(&files).unwrap());
    let part = |part: u8| {
        let key = format!("mossholm_survival:test_gate[open=false,part={part}]");
        game.registry.id_of(&key).unwrap()
    };
    let parts = [part(0), part(1)];
    let pressed = game.button(true);
    game.write(at(1, 1, 1), pressed);
    for (cells, refused) in [
        ([at(5, 1, 1), at(6, 1, 1)], Some(ChunkPos::new(0, 0, 0))),
        // One in each chunk.
        ([at(31, 1, 1), at(32, 1, 1)], None),
    ] {
        for (cell, part) in cells.into_iter().zip(parts) {
            game.world.set_block(cell, part);
        }
        let press = Edit::Interact {
            block: cells[0],
            face: Face::NegZ,
            hit: [128, 128, 0],
            expected: parts[0],
        };
        let refuses = |max| {
            game.scheduled
                .refuses(&game.world, &game.registry, (press, None), &cells, max)
        };
        assert_eq!(refuses(2), refused);
        assert_eq!(refuses(3), None, "room left");
    }
}
