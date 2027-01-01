//! What creatures may do to blocks, and what they may not.

use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::edit::gone::{Gives, Gone};
use crate::edit::test_game::{Game, at, body};

const FILES: [(&str, &str); 6] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("cube.ron", "(color: (1, 1, 1))"),
    (
        "door.ron",
        "(color: (1, 1, 1), properties: { \"open\": bool }, default: { \"open\": \"false\" },
          components: [multi_cell(cells: [(0, 1, 0)]), interact(property: \"open\", action: toggle)])",
    ),
    (
        "gate.ron",
        "(color: (1, 1, 1), properties: { \"open\": enum([\"closed\", \"front\", \"back\"]) },
          components: [orientable(family: horizontal), swing(property: \"open\")])",
    ),
    ("stump.ron", "(color: (1, 1, 1), components: [becomes(on_break: \"mossholm:cube\")])"),
    ("hard.ron", "(color: (1, 1, 1), breakable: false)"),
];
const LOW: BlockPos = BlockPos::new(4, 4, 4);
const HIGH: BlockPos = BlockPos::new(4, 5, 4);

fn world() -> Game {
    let mut game = Game::of(&FILES);
    game.load(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let door = game.id("door");
    for (pos, part) in [(LOW, 0), (HIGH, 1)] {
        let block = game.registry.as_part(door, part).unwrap();
        game.world.set_block(pos, block).unwrap();
    }
    game
}

/// One that stands south of `cells` does `does` to them, where `may`; whether it did, and the frame.
fn works(
    game: &mut Game,
    (does, cells): (WorksOn, &[BlockPos]),
    bodies: &[Aabb],
    may: impl Fn(BlockPos, bool) -> bool,
) -> (bool, FrameEdits) {
    let mut frame = FrameEdits::default();
    let by = CreatureId(7);
    let seen = |&at: &BlockPos| (at, game.world.block(at).unwrap_or(BlockId::AIR));
    let mut asked = CreatureWorks {
        asked: vec![Work {
            by,
            number: 1,
            from: SubBlockPos::from_block(at(4, 4, 6)),
            cells: cells.iter().map(seen).collect(),
            does,
        }],
        done: Vec::new(),
    };
    let kept = BTreeSet::from([game.id("cube")]);
    let mut ctx = FlowContext {
        world: &mut game.world,
        registry: &game.registry,
        residency: &mut game.residency,
        caps: game.caps,
        messages: &mut game.messages,
        now: game.now,
    };
    frame.work_for_creatures(&mut ctx, bodies, &mut asked, may, Some(&kept));
    assert!(asked.asked.is_empty());
    let [(work, done)] = &asked.done[..] else {
        panic!("{:?}", asked.done);
    };
    let done = *done;
    assert_eq!(work.by, by);
    assert_eq!(done, frame.has_changes());
    (done, frame)
}

/// Whichever of its cells is struck, and it gives once.
#[test]
fn a_block_of_several_cells_is_broken_whole() {
    for cell in [LOW, HIGH] {
        let mut game = world();
        let (done, mut frame) = works(&mut game, (WorksOn::Breaks, &[cell]), &[], |_, _| true);
        assert!(done);
        for pos in [LOW, HIGH] {
            assert_eq!(game.world.block(pos), Some(BlockId::AIR));
        }
        let gone: Vec<Gone> = frame.take_gone();
        assert!(gone.iter().all(|gone| gone.way == Way::Crushed));
        let gives = gone.iter().filter(|gone| gone.gives == Gives::Own);
        assert_eq!((gone.len(), gives.count()), (2, 1));
    }
}

#[test]
fn what_it_may_not_break_stays() {
    let mut game = world();
    game.set(at(8, 4, 4), "hard");
    game.set(at(9, 4, 4), "cube");
    let broken = |game: &mut Game, cell, may: fn(BlockPos, bool) -> bool| {
        works(game, (WorksOn::Breaks, &[cell]), &[], may).0
    };
    assert!(
        !broken(&mut game, at(8, 4, 4), |_, _| true),
        "nobody breaks it"
    );
    assert!(
        !broken(&mut game, at(9, 4, 4), |_, _| true),
        "it holds stacks"
    );
    assert!(
        !broken(&mut game, at(10, 4, 4), |_, _| true),
        "nothing is there"
    );
    assert!(!broken(&mut game, at(400, 4, 4), |_, _| true), "not loaded");
    // The other half of it is somebody's, and who may use it alone breaks nothing.
    assert!(!broken(&mut game, LOW, |at, _| at != HIGH));
    assert!(!broken(&mut game, LOW, |_, using| using));
    assert!(broken(&mut game, LOW, |_, using| !using));
}

#[test]
fn what_is_opened_changes_as_when_a_player_uses_it() {
    let mut game = world();
    let opens = |game: &mut Game, cell, bodies: &[Aabb]| {
        works(game, (WorksOn::Opens, &[cell]), bodies, |_, using| using).0
    };
    assert!(
        !opens(&mut game, LOW, &[body(LOW)]),
        "a player is in the way"
    );
    assert!(opens(&mut game, HIGH, &[]));
    let open = game.id("door[open=true]");
    for (pos, part) in [(LOW, 0), (HIGH, 1)] {
        assert_eq!(game.world.block(pos), game.registry.as_part(open, part));
    }
    // Away from who opens it: the one that faces north is opened to the front from the south.
    let gate = at(8, 4, 4);
    game.set(gate, "gate[facing=north]");
    assert!(opens(&mut game, gate, &[]));
    let to = game.id("gate[facing=north,open=front]");
    assert_eq!(game.world.block(gate), Some(to));
    // What does nothing to who uses it.
    game.set(at(12, 4, 4), "hard");
    assert!(!opens(&mut game, at(12, 4, 4), &[]));
}

/// Those past the most of a frame wait for the next.
#[test]
fn so_many_work_in_a_frame() {
    let mut game = world();
    let door = game.world.block(LOW).unwrap();
    let work = |n: u32| Work {
        by: CreatureId(n),
        number: 1,
        from: SubBlockPos::from_block(LOW),
        cells: vec![(LOW, door)],
        does: WorksOn::Breaks,
    };
    let mut works = CreatureWorks {
        asked: (1..=MOST_AT_ONCE as u32 + 3).map(work).collect(),
        done: Vec::new(),
    };
    let mut ctx = FlowContext {
        world: &mut game.world,
        registry: &game.registry,
        residency: &mut game.residency,
        caps: game.caps,
        messages: &mut game.messages,
        now: game.now,
    };
    let mut frame = FrameEdits::default();
    frame.work_for_creatures(&mut ctx, &[], &mut works, |_, _| true, None);
    assert_eq!((works.asked.len(), works.done.len()), (3, MOST_AT_ONCE));
    // The first has it, and the others find nothing there.
    let did = works.done.iter().filter(|(_, done)| *done);
    assert_eq!(did.count(), 1);
}

/// Two that see one door shut open it once: the second does not shut it. Nor does one break what was put there since.
#[test]
fn what_is_no_longer_as_it_was_seen_is_left() {
    let mut game = world();
    let door = game.world.block(LOW).unwrap();
    let work = |n: u32, does: WorksOn, seen: BlockId| Work {
        by: CreatureId(n),
        number: 1,
        from: SubBlockPos::from_block(at(4, 4, 6)),
        cells: vec![(LOW, seen)],
        does,
    };
    let cube = game.id("cube");
    let mut works = CreatureWorks {
        asked: vec![
            work(1, WorksOn::Opens, door),
            work(2, WorksOn::Opens, door),
            work(3, WorksOn::Breaks, cube),
        ],
        done: Vec::new(),
    };
    let mut ctx = FlowContext {
        world: &mut game.world,
        registry: &game.registry,
        residency: &mut game.residency,
        caps: game.caps,
        messages: &mut game.messages,
        now: game.now,
    };
    FrameEdits::default().work_for_creatures(&mut ctx, &[], &mut works, |_, _| true, None);
    let did: Vec<bool> = works.done.iter().map(|(_, done)| *done).collect();
    assert_eq!(did, [true, false, false]);
    let open = game.registry.as_part(game.id("door[open=true]"), 0);
    assert_eq!(game.world.block(LOW), open);
}

/// As when a player breaks it.
#[test]
fn what_is_broken_leaves_what_its_file_says() {
    let mut game = world();
    let stump = at(8, 4, 4);
    game.set(stump, "stump");
    let (done, _) = works(&mut game, (WorksOn::Breaks, &[stump]), &[], |_, _| true);
    assert!(done);
    assert_eq!(game.world.block(stump), Some(game.id("cube")));
}
