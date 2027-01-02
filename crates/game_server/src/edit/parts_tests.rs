//! Blocks of several cells (ADR 0056) on the server: one request, one ack and a change per cell,
//! within the bounds of every chunk it touches; and whatever takes one part, the others follow.

use crate::mechanisms::{FallLimits, SettleBudget, Support, support_of, unsupported};
use std::collections::BTreeMap;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::{Edit, PlaceAim, PlayerId};
use game_sim::Applied;
use game_voxel::{BlockId, BlockRegistry, Cell, ChunkStorage, Face, SubBlockPos};

use super::*;
use crate::world::{ChunkResidency, ModifiedCaps};

const CHUNK: ChunkPos = ChunkPos::new(0, 0, 0);
/// The chunk above [`CHUNK`]: a block of two cells at y = 31 crosses the border.
const ABOVE: ChunkPos = ChunkPos::new(0, 1, 0);
const FLOOR: BlockPos = BlockPos::new(4, 0, 4);
/// A stone just under the border's lower side.
const LEDGE: BlockPos = BlockPos::new(4, 30, 4);

struct Server {
    registry: BlockRegistry,
    world: VoxelWorld,
    messages: ChunkMessages,
    residency: ChunkResidency,
    updates: BlockUpdates,
    caps: ModifiedCaps,
    /// Where every editor stands.
    feet: BlockPos,
}

/// What one frame did: each change in order, and each request's answer.
struct Done {
    changes: Vec<(BlockPos, BlockId)>,
    answers: Vec<Option<BlockPos>>,
}

impl Server {
    /// Stone at y = 0 and [`LEDGE`], air above, two chunks. Blocks: a door (two cells up, the lower
    /// one on a floor, `open`), a bed (its foot behind it, both on a floor), a statue of three.
    fn new() -> Self {
        let files = [
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "bed.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), \
                 requires_support(side: below), multi_cell(cells: [(0, 0, 1)])])",
            ),
            (
                "door.ron",
                "(color: (1, 1, 1), properties: { \"open\": bool }, components: [\
                 requires_support(side: below), multi_cell(cells: [(0, 1, 0)]), \
                 interact(property: \"open\", action: toggle)])",
            ),
            (
                "statue.ron",
                "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0), (0, 2, 0)])])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ];
        let registry =
            game_content::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
        let stone = registry.id_of("mossholm:stone").unwrap();
        let mut world = VoxelWorld::default();
        let mut messages = ChunkMessages::default();
        world.insert_chunk(CHUNK, ChunkStorage::default());
        world.insert_chunk(ABOVE, ChunkStorage::default());
        for x in 0..16 {
            for z in 0..16 {
                world.set_block(BlockPos::new(x, 0, z), stone);
            }
        }
        world.set_block(LEDGE, stone);
        for chunk in [CHUNK, ABOVE] {
            let message = crate::chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap();
            messages.0.insert(chunk, message);
        }
        Self {
            registry,
            world,
            messages,
            residency: ChunkResidency::default(),
            updates: BlockUpdates::default(),
            caps: ModifiedCaps {
                global: 100,
                per_client: 100,
            },
            feet: BlockPos::new(2, 1, 4),
        }
    }

    fn id(&self, key: &str) -> BlockId {
        let key = format!("mossholm:{key}");
        self.registry
            .resolve_name(&key)
            .and_then(|full| self.registry.id_of(&full))
            .unwrap_or_else(|| panic!("no {key}"))
    }

    fn block(&self, pos: BlockPos) -> &str {
        self.registry.name(self.world.block(pos).unwrap()).unwrap()
    }

    fn placing(&self, on: BlockPos, key: &str) -> Edit {
        Edit::Place {
            against: on,
            face: Face::PosY,
            block: self.id(key),
            aim: PlaceAim::at_face_centre(Face::PosY),
        }
    }

    fn press(&self, pos: BlockPos) -> Edit {
        Edit::Interact {
            block: pos,
            face: Face::NegX,
            hit: [0, 128, 128],
            expected: self.world.block(pos).unwrap(),
        }
    }

    /// `edit` asked by player `player`, as the pure checks answer it, on a copy of the world.
    fn asked(&mut self, edit: Edit, player: u32) -> Result<Applied, EditRejection> {
        let editor = self.editor(player);
        check_and_apply(
            &mut EditContext {
                world: &mut self.world.clone(),
                registry: &self.registry,
                players: &[],
                residency: &mut self.residency,
                caps: self.caps,
                now: Tick(100),
                scheduled: None,
                timed: None,
                worked: None,
            },
            edit,
            Some(editor),
            &mut EditLimiter::new(Tick(0), &EditLimits::default()),
        )
    }

    fn editor(&self, player: u32) -> Editor {
        Editor {
            feet: SubBlockPos::from_block(self.feet),
            body: game_sim::BodyMotion::DEFAULT,
            player: PlayerId::new(player).unwrap(),
            may_build: true,
            may_interact: true,
            breaks_at_once: false,
            hand: None,
            hands: game_sim::HandsChange::default(),
        }
    }

    /// One frame: `edits`, each from a player of its own, then `lost`, cells something else
    /// emptied, then the consequences with `budget` checks.
    fn frame(&mut self, edits: &[Edit], lost: &[BlockPos], budget: usize) -> Done {
        let mut frame = FrameEdits::new(false);
        for (seq, &edit) in (0..).zip(edits) {
            let editor = self.editor(seq + 1);
            let mut limiter = EditLimiter::new(Tick(0), &EditLimits::default());
            frame.request(
                &mut EditContext {
                    world: &mut self.world,
                    registry: &self.registry,
                    players: &[],
                    residency: &mut self.residency,
                    caps: self.caps,
                    now: Tick(100),
                    scheduled: None,
                    timed: None,
                    worked: None,
                },
                &mut self.messages,
                Requester {
                    areas: None,
                    judge: None,
                    holds: None,
                    unmet: None,
                    asked_at: Tick(100),
                    link: Entity::PLACEHOLDER,
                    host: false,
                    editor: Some(editor),
                    limiter: &mut limiter,
                },
                seq,
                edit,
            );
        }
        for &pos in lost {
            self.world.set_block(pos, BlockId::AIR).unwrap();
            let empty = Cell::single(BlockId::AIR);
            frame.record(&mut self.messages, pos, [empty, empty], BlockId::AIR);
        }
        frame.settle(
            &mut FlowContext {
                world: &mut self.world,
                registry: &self.registry,
                residency: &mut self.residency,
                caps: self.caps,
                messages: &mut self.messages,
                now: 100,
            },
            &mut self.updates,
            &mut SettleBudget {
                updates: budget,
                catch_up: budget,
                falls: FallLimits::default(),
                push_retry_ticks: 1,
            },
            &[],
        );
        frame.encode(&mut self.messages, &self.world);
        assert!(!frame.unjournaled);
        let changes: Vec<_> = frame
            .records()
            .map(|record| (record.pos, record.block))
            .collect();
        // Who follows the changes holds the server's cells.
        let followed: BTreeMap<_, _> = changes.iter().copied().collect();
        for (pos, block) in followed {
            assert_eq!(self.world.block(pos), Some(block), "{pos:?}");
        }
        Done {
            changes,
            answers: frame.acks.iter().map(|&(_, _, refused)| refused).collect(),
        }
    }

    fn revision(&self, chunk: ChunkPos) -> u32 {
        self.messages.revision(chunk).unwrap().0
    }
}

fn up(pos: BlockPos, by: i32) -> BlockPos {
    BlockPos::new(pos.x, pos.y + by, pos.z)
}

/// Across a chunk border: one answer, a change and a revision in each chunk, both the player's
/// modified chunks, for a placement, a press and a break.
#[test]
fn an_edit_of_several_cells_is_one_request_and_a_change_per_cell() {
    let mut server = Server::new();
    server.feet = BlockPos::new(2, 31, 4);
    let (lower, upper) = (up(LEDGE, 1), up(LEDGE, 2));
    assert_eq!([lower, upper].map(BlockPos::chunk), [CHUNK, ABOVE]);
    let place = server.placing(LEDGE, "door");
    let done = server.frame(&[place], &[], 16);
    assert_eq!(done.answers, [None]);
    let parts = ["door[open=false,part=0]", "door[open=false,part=1]"].map(|key| server.id(key));
    assert_eq!(done.changes, [(lower, parts[0]), (upper, parts[1])]);
    assert_eq!([CHUNK, ABOVE].map(|chunk| server.revision(chunk)), [1, 1]);
    assert_eq!(server.residency.modified_by(PlayerId::new(1).unwrap()), 2);
    let press = server.press(upper);
    let done = server.frame(&[press], &[], 16);
    assert_eq!(done.answers, [None]);
    let opened = ["door[open=true,part=1]", "door[open=true,part=0]"].map(|key| server.id(key));
    assert_eq!(done.changes, [(upper, opened[0]), (lower, opened[1])]);
    let done = server.frame(&[Edit::Break { block: upper }], &[], 16);
    assert_eq!(
        done.changes,
        [(upper, BlockId::AIR), (lower, BlockId::AIR)],
        "nothing left for the supports to break"
    );
    assert_eq!([CHUNK, ABOVE].map(|chunk| server.revision(chunk)), [3, 3]);
}

/// The modified chunks' bounds count every chunk the edit would modify: past one, nothing is
/// written, and the answer names the cell aimed at alone.
#[test]
fn the_bounds_count_every_chunk_of_an_edit() {
    let mut server = Server::new();
    server.feet = BlockPos::new(2, 31, 4);
    let place = server.placing(LEDGE, "door");
    for (global, per_client, expected) in [
        (1, 100, EditRejection::ModifiedChunksFull(CHUNK)),
        (100, 1, EditRejection::ModifiedChunkQuota(CHUNK)),
    ] {
        server.caps = ModifiedCaps { global, per_client };
        assert_eq!(server.asked(place, 1), Err(expected));
        let done = server.frame(&[place], &[], 16);
        assert_eq!(done.changes, []);
        assert_eq!(done.answers, [Some(LEDGE)]);
        assert_eq!(server.block(up(LEDGE, 1)), "mossholm:air");
        assert_eq!(server.residency.modified_len(), 0);
    }
    // One of the two modified already: room for the other is enough.
    server.caps = ModifiedCaps {
        global: 2,
        per_client: 1,
    };
    let stone = server.placing(FLOOR, "stone");
    server.feet = BlockPos::new(2, 1, 4);
    assert_eq!(server.frame(&[stone], &[], 16).answers, [None]);
    server.feet = BlockPos::new(2, 31, 4);
    assert_eq!(
        server.asked(place, 1),
        Err(EditRejection::ModifiedChunkQuota(ABOVE)),
        "its quota of one is spent"
    );
    assert!(server.asked(place, 2).is_ok());
}

/// A chunk of any part that could not be told: refused before anything changes.
#[test]
fn an_edit_is_refused_when_the_chunk_of_a_part_is_not_cached() {
    let mut server = Server::new();
    server.feet = BlockPos::new(2, 31, 4);
    let message = server.messages.0.remove(&ABOVE).unwrap();
    let place = server.placing(LEDGE, "door");
    let done = server.frame(&[place], &[], 16);
    assert_eq!(done.changes, []);
    assert_eq!(done.answers, [Some(up(LEDGE, 1))]);
    assert_eq!(server.block(up(LEDGE, 1)), "mossholm:air");
    server.messages.0.insert(ABOVE, message);
    assert_eq!(server.frame(&[place], &[], 16).answers, [None]);
}

/// Two players on the two parts within a frame: the first request takes the block whole, the
/// second finds nothing to break, or a state it did not ask about.
#[test]
fn two_players_on_the_parts_of_one_block_in_a_frame() {
    let mut server = Server::new();
    let (lower, upper) = (up(FLOOR, 1), up(FLOOR, 2));
    let place = server.placing(FLOOR, "door");
    server.frame(&[place], &[], 16);
    let presses = [lower, upper].map(|pos| server.press(pos));
    let done = server.frame(&presses, &[], 16);
    assert_eq!(done.answers, [None, Some(upper)]);
    assert_eq!(server.block(upper), "mossholm:door[open=true,part=1]");
    let breaks = [upper, lower].map(|block| Edit::Break { block });
    let done = server.frame(&breaks, &[], 16);
    assert_eq!(done.answers, [None, Some(lower)]);
    assert_eq!(done.changes.len(), 2);
}

/// Whatever empties one cell of a block, a fluid, a fall or a structure coming down: the part
/// beside it goes in the same frame whatever the load, the next ones within the budget.
#[test]
fn whatever_takes_a_part_takes_the_block() {
    let cells = [1, 2, 3].map(|by| up(FLOOR, by));
    for lost in 0..3 {
        let mut server = Server::new();
        let place = server.placing(FLOOR, "statue");
        server.frame(&[place], &[], 16);
        assert_eq!(server.block(cells[2]), "mossholm:statue[part=2]");
        server.frame(&[], &[cells[lost]], 16);
        for cell in cells {
            assert_eq!(server.block(cell), "mossholm:air", "part {lost} lost");
        }
    }
    let mut server = Server::new();
    let place = server.placing(FLOOR, "statue");
    server.frame(&[place], &[], 16);
    server.frame(&[], &[cells[0]], 0);
    assert_eq!(server.block(cells[1]), "mossholm:air");
    assert_eq!(server.block(cells[2]), "mossholm:statue[part=2]");
    server.frame(&[], &[], 1);
    assert_eq!(server.block(cells[2]), "mossholm:air");
    assert_eq!(server.updates.broken, 2);
}

/// The floor under one part alone holds the block: without it, both cells empty.
#[test]
fn a_block_that_loses_the_floor_of_one_part_goes_whole() {
    let mut server = Server::new();
    let place = server.placing(FLOOR, "bed");
    let done = server.frame(&[place], &[], 16);
    let cells: Vec<BlockPos> = done.changes.iter().map(|&(pos, _)| pos).collect();
    assert_eq!(cells.len(), 2);
    let floor = up(cells[1], -1);
    server.frame(&[Edit::Break { block: floor }], &[], 16);
    for cell in cells {
        assert_eq!(server.block(cell), "mossholm:air");
    }
    // Put back within the frame that took it, it holds the block.
    let mut server = Server::new();
    server.frame(&[place], &[], 16);
    let refill = Edit::Place {
        against: up(floor, 1),
        face: Face::NegY,
        block: server.id("stone"),
        aim: PlaceAim::at_face_centre(Face::NegY),
    };
    let done = server.frame(&[Edit::Break { block: floor }, refill], &[], 16);
    assert_eq!(done.answers, [None, None]);
    assert!(server.block(up(floor, 1)).starts_with("mossholm:bed["));
}

/// A part in a chunk that is not there: never broken on a guess, judged once it loads.
#[test]
fn a_part_across_an_unknown_border_waits_for_it() {
    let mut server = Server::new();
    server.feet = BlockPos::new(2, 31, 4);
    let (lower, upper) = (up(LEDGE, 1), up(LEDGE, 2));
    let place = server.placing(LEDGE, "door");
    server.frame(&[place], &[], 16);
    let whole = server.world.chunk(ABOVE).unwrap().clone();
    server.world.remove_chunk(ABOVE);
    assert_eq!(
        support_of(&server.world, &server.registry, lower),
        Support::Unknown(ABOVE)
    );
    server.updates.push(lower);
    server.frame(&[], &[], 16);
    assert_eq!(server.updates.catch_up.waiting(), 1);
    assert!(server.block(lower).starts_with("mossholm:door["));
    // It comes back as it was, then with the part gone.
    for (above, expected) in [
        (whole, "mossholm:door[open=false,part=0]"),
        (ChunkStorage::default(), "mossholm:air"),
    ] {
        server.updates.push(lower);
        server.frame(&[], &[], 16);
        server.world.insert_chunk(ABOVE, above);
        server.updates.catch_up.integrated(
            ABOVE,
            &game_voxel::chunk::SupportScan::default(),
            |_| true,
            |_| false,
        );
        server.frame(&[], &[], 16);
        assert_eq!(server.block(lower), expected);
        assert_eq!(server.updates.catch_up.waiting(), 0);
        server.world.remove_chunk(ABOVE);
    }
    // A break while the other part is unknown takes the part that is there.
    let mut server = Server::new();
    server.feet = BlockPos::new(2, 31, 4);
    server.frame(&[place], &[], 16);
    let above = server.world.chunk(ABOVE).unwrap().clone();
    server.world.remove_chunk(ABOVE);
    let done = server.frame(&[Edit::Break { block: lower }], &[], 16);
    assert_eq!(done.changes, [(lower, BlockId::AIR)]);
    server.world.insert_chunk(ABOVE, above);
    assert!(unsupported(&server.world, &server.registry, upper));
}
