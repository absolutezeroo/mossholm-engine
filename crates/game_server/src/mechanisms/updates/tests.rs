//! Block updates: the queue, the support rule, and a frame's settling.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_sim::{Edit, Tick};
use game_voxel::{BlockId, ChunkPos, ChunkStorage, Face};

use super::*;
use crate::ChunkMessages;
use crate::edit::{
    EditContext, EditLimiter, EditLimits, Editor, FlowContext, FrameEdits, Requester,
};
use crate::mechanisms::{FallLimits, SettleBudget};
use crate::world::{ChunkResidency, ModifiedCaps};
use game_persistence::RealmId;

/// Air, a flower that needs a support, a lantern hanging when `half=top`, a sconce needing the
/// upper part of the face behind it, two slabs (a mixed cell), stairs, stone.
fn registry() -> BlockRegistry {
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "flower.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
            ),
            (
                "lantern.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), components: [half, requires_support(side: below)])",
            ),
            (
                "sconce.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), components: [orientable(family: horizontal), requires_support(side: behind, area: area([(6, 10, 10, 14)]))])",
            ),
            (
                "other_slab.ron",
                "(color: (2, 2, 2), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap()
}

const CAPS: ModifiedCaps = ModifiedCaps {
    global: 100,
    per_client: 100,
};

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry.id_of(name).unwrap()
}

#[test]
fn the_queue_keeps_each_cell_once_in_order() {
    let mut updates = BlockUpdates::default();
    let a = BlockPos::new(0, 0, 0);
    let b = BlockPos::new(5, 1, 0);
    updates.push(a);
    updates.push(b);
    updates.push(a);
    assert_eq!(updates.len(), 2);
    assert_eq!(updates.next(), Some(a));
    // Out of the queue, a cell may come back.
    updates.push(a);
    assert_eq!(updates.next(), Some(b));
    assert_eq!(updates.next(), Some(a));
    assert_eq!(updates.next(), None);
}

#[test]
fn a_full_queue_drops_and_counts() {
    let mut updates = BlockUpdates::default();
    for x in 0..=i32::try_from(MAX_QUEUED_BLOCK_UPDATES).unwrap() {
        updates.push(BlockPos::new(x, 0, 0));
    }
    assert_eq!(updates.len(), MAX_QUEUED_BLOCK_UPDATES);
    assert_eq!(updates.dropped, 1);
}

#[test]
fn only_a_block_needing_support_over_a_known_non_solid_cell_is_unsupported() {
    let registry = registry();
    let (stone, flower) = (
        id(&registry, "mossholm:stone"),
        id(&registry, "mossholm:flower"),
    );
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let at = |x| BlockPos::new(x, 1, 0);
    world.set_block(at(0), flower);
    world.set_block(BlockPos::new(1, 0, 0), stone);
    world.set_block(at(1), flower);
    world.set_block(at(2), stone);
    assert!(unsupported(&world, &registry, at(0)), "over air");
    assert!(!unsupported(&world, &registry, at(1)), "on stone");
    assert!(
        !unsupported(&world, &registry, at(2)),
        "stone needs no support"
    );
    assert!(!unsupported(&world, &registry, at(3)), "air");
    // Over a chunk not loaded: unknown, never broken.
    world.set_block(BlockPos::new(4, 0, 0), flower);
    assert!(!unsupported(&world, &registry, BlockPos::new(4, 0, 0)));
}

/// A one-chunk world: stone at `stones`, flowers at `flowers`; its cached message; the frame
/// state an edit needs.
struct Scene {
    registry: BlockRegistry,
    world: VoxelWorld,
    messages: ChunkMessages,
    residency: ChunkResidency,
    updates: BlockUpdates,
    /// The players' boxes, as the settling sees them.
    bodies: Vec<game_voxel::Aabb>,
    /// Where the editing players stand (the edits must be within reach).
    feet: BlockPos,
}

const CHUNK: ChunkPos = ChunkPos::new(0, 0, 0);
/// The chunk above [`CHUNK`]: a support at y = 31 holds a block at y = 32 across the border.
const ABOVE: ChunkPos = ChunkPos::new(0, 1, 0);

impl Scene {
    fn new(stones: &[BlockPos], flowers: &[BlockPos]) -> Self {
        Self::of(registry(), stones, flowers)
    }

    fn of(registry: BlockRegistry, stones: &[BlockPos], flowers: &[BlockPos]) -> Self {
        let (stone, flower) = (
            id(&registry, "mossholm:stone"),
            id(&registry, "mossholm:flower"),
        );
        let mut world = VoxelWorld::default();
        world.insert_chunk(CHUNK, ChunkStorage::default());
        world.insert_chunk(ABOVE, ChunkStorage::default());
        for &pos in stones {
            world.set_block(pos, stone);
        }
        for &pos in flowers {
            world.set_block(pos, flower);
        }
        let mut messages = ChunkMessages::default();
        for chunk in [CHUNK, ABOVE] {
            messages.0.insert(
                chunk,
                crate::chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap(),
            );
        }
        Self {
            registry,
            world,
            messages,
            residency: ChunkResidency::default(),
            updates: BlockUpdates::default(),
            bodies: Vec::new(),
            feet: BlockPos::new(2, 1, 2),
        }
    }

    fn block(&self, name: &str) -> BlockId {
        id(&self.registry, name)
    }

    /// One frame: the players' `edits` (each from its own connection, so no cooldown between
    /// them), then the consequences with `budget`, then the encoding. Its changes, in order.
    fn frame(&mut self, edits: &[Edit], budget: usize) -> Vec<(BlockPos, BlockId)> {
        let mut frame = FrameEdits::new(false);
        for (seq, &edit) in (0..).zip(edits) {
            let mut limiter = EditLimiter::new(Tick(0), &EditLimits::default());
            let mut ctx = EditContext {
                world: &mut self.world,
                registry: &self.registry,
                players: &[],
                residency: &mut self.residency,
                caps: CAPS,
                now: Tick(100),
                scheduled: None,
                timed: None,
                worked: None,
            };
            let editor = Editor {
                feet: game_voxel::SubBlockPos::from_block(self.feet),
                body: game_sim::BodyMotion::DEFAULT,
                player: game_protocol::PlayerId::new(seq + 1).unwrap(),
                may_build: true,
                may_interact: true,
                breaks_at_once: false,
                hand: None,
                hands: game_sim::HandsChange::default(),
            };
            frame.request(
                &mut ctx,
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
        frame.settle(
            &mut FlowContext {
                world: &mut self.world,
                registry: &self.registry,
                residency: &mut self.residency,
                caps: CAPS,
                messages: &mut self.messages,
                now: 100,
            },
            &mut self.updates,
            &mut each(budget),
            &self.bodies,
        );
        frame.encode(&mut self.messages, &self.world);
        frame
            .records()
            .map(|record| (record.pos, record.block))
            .collect()
    }
}

/// `budget` checks from the queue, and as many from the catch-up.
fn each(budget: usize) -> SettleBudget {
    SettleBudget {
        updates: budget,
        catch_up: budget,
        falls: FallLimits::default(),
        push_retry_ticks: 1,
    }
}

fn dig(pos: BlockPos) -> Edit {
    Edit::Break { block: pos }
}

fn put(on: BlockPos, block: BlockId) -> Edit {
    Edit::Place {
        against: on,
        face: Face::PosY,
        block,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    }
}

/// End to end: digging out the stone under a column of three flowers breaks the first at
/// once (a direct consequence, whatever the budget), the others one budgeted check at a time;
/// one revision per change, and the cached chunk re-encoded to the final blocks.
#[test]
fn digging_out_a_support_breaks_the_column_it_held() {
    let column = [2, 3, 4].map(|y| BlockPos::new(2, y, 0));
    for (budget, first_tick) in [(16, 3), (1, 2), (0, 1)] {
        let mut scene = Scene::new(&[BlockPos::new(2, 0, 0), BlockPos::new(2, 1, 0)], &column);
        let changes = scene.frame(&[dig(BlockPos::new(2, 1, 0))], budget);
        let broken: Vec<BlockPos> = changes.iter().skip(1).map(|(pos, _)| *pos).collect();
        assert_eq!(broken, column[..first_tick], "budget {budget}");
        assert!(scene.residency.is_modified(CHUNK));
        assert_eq!(
            scene.messages.revision(CHUNK).map(|revision| revision.0),
            Some(1 + u32::try_from(first_tick).unwrap())
        );
        let Some(game_protocol::WorldToClient::ChunkData { payload, .. }) =
            scene.messages.0.get(&CHUNK)
        else {
            panic!("the chunk's cached message");
        };
        assert_eq!(
            Some(payload),
            crate::world::changed_chunk_payload(scene.world.chunk(CHUNK).unwrap())
                .ok()
                .as_ref()
        );
        // The rest falls over the next ticks, budget allowing.
        for _ in 0..3 {
            scene.frame(&[], budget.max(1));
        }
        for pos in column {
            assert_eq!(
                scene.world.block(pos),
                Some(BlockId::AIR),
                "budget {budget}"
            );
        }
    }
}

/// The owner's choice: a direct consequence is judged at the end of its frame.
/// A support removed and put back within one frame holds its flower; removed in one frame,
/// the flower falls in that frame, even with a full queue and no budget, and putting the
/// support back later changes nothing.
#[test]
fn a_direct_consequence_is_judged_at_the_end_of_its_frame_whatever_the_load() {
    let support = BlockPos::new(2, 1, 0);
    let flower_at = BlockPos::new(2, 2, 0);
    // Removed and put back in one frame: the flower stays.
    let mut scene = Scene::new(&[BlockPos::new(2, 0, 0), support], &[flower_at]);
    let stone = scene.block("mossholm:stone");
    scene.frame(&[dig(support), put(BlockPos::new(2, 0, 0), stone)], 16);
    assert_eq!(scene.world.block(support), Some(stone));
    assert_eq!(
        scene.world.block(flower_at),
        Some(scene.block("mossholm:flower"))
    );
    // Removed with the queue busy elsewhere and no budget: the flower falls in this frame.
    let mut scene = Scene::new(&[BlockPos::new(2, 0, 0), support], &[flower_at]);
    for x in 10..30 {
        scene.updates.push(BlockPos::new(x, 6, 0));
    }
    scene.frame(&[dig(support)], 0);
    assert_eq!(scene.world.block(flower_at), Some(BlockId::AIR));
    scene.frame(&[put(BlockPos::new(2, 0, 0), stone)], 16);
    assert_eq!(scene.world.block(flower_at), Some(BlockId::AIR));
}

/// An edit is accepted only if its change can be broadcast. A loaded chunk
/// without a cached message (an invariant broken) refuses the edit before anything changes:
/// no record, the world unchanged, the saves not halted.
#[test]
fn an_edit_in_a_chunk_without_its_cached_message_is_refused_before_anything_changes() {
    let mut scene = Scene::new(&[BlockPos::new(2, 0, 0), BlockPos::new(2, 1, 0)], &[]);
    scene.messages.0.remove(&CHUNK);
    let world = scene.world.clone();
    let mut frame = FrameEdits::new(false);
    let mut limiter = EditLimiter::new(Tick(0), &EditLimits::default());
    let mut ctx = EditContext {
        world: &mut scene.world,
        registry: &scene.registry,
        players: &[],
        residency: &mut scene.residency,
        caps: CAPS,
        now: Tick(100),
        scheduled: None,
        timed: None,
        worked: None,
    };
    frame.request(
        &mut ctx,
        &mut scene.messages,
        Requester {
            areas: None,
            judge: None,
            holds: None,
            unmet: None,
            asked_at: Tick(100),
            link: Entity::PLACEHOLDER,
            host: false,
            editor: Some(Editor {
                feet: game_voxel::SubBlockPos::from_block(BlockPos::new(2, 1, 2)),
                body: game_sim::BodyMotion::DEFAULT,
                player: game_protocol::PlayerId::new(1).unwrap(),
                may_build: true,
                may_interact: true,
                breaks_at_once: false,
                hand: None,
                hands: game_sim::HandsChange::default(),
            }),
            limiter: &mut limiter,
        },
        7,
        dig(BlockPos::new(2, 1, 0)),
    );
    assert_eq!(frame.records().count(), 0);
    assert_eq!(scene.world, world);
    assert!(!scene.residency.is_modified(CHUNK));
    assert_eq!(limiter.rejected, 1);
    let acks: Vec<_> = frame.acks(&scene.world, |_, _| true).collect();
    assert!(matches!(
        acks.as_slice(),
        [(
            _,
            game_protocol::WorldToClient::EditAck {
                seq: 7,
                result: game_protocol::EditResult::Rejected { .. }
            }
        )]
    ));
    let mut saves = crate::world::ChunkSaves::default();
    frame.journal(&mut saves.of_mut(RealmId::MAIN), 16, Tick(100));
    assert!(saves.accepts_edits(), "the saves keep going");
}

/// While the world cannot be saved, nothing breaks: the cells wait in the queue.
#[test]
fn nothing_breaks_while_the_saves_are_off() {
    let registry = registry();
    let flower = id(&registry, "mossholm:flower");
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(BlockPos::new(0, 1, 0), flower);
    let mut updates = BlockUpdates::default();
    updates.push(BlockPos::new(0, 1, 0));
    let mut frame = FrameEdits::new(true);
    frame.settle(
        &mut FlowContext {
            world: &mut world,
            registry: &registry,
            residency: &mut ChunkResidency::default(),
            caps: CAPS,
            messages: &mut ChunkMessages::default(),
            now: 100,
        },
        &mut updates,
        &mut each(16),
        &[],
    );
    assert_eq!(world.block(BlockPos::new(0, 1, 0)), Some(flower));
    assert_eq!(updates.len(), 1);
}

/// The modified chunks' bound holds for breaks: one that would modify a new chunk past it is
/// not made (counted); in a chunk already modified it is.
#[test]
fn a_break_never_modifies_a_new_chunk_past_the_cap() {
    let registry = registry();
    let flower = id(&registry, "mossholm:flower");
    for (already_modified, broken) in [(false, 0), (true, 1)] {
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(0, 0, 0);
        world.insert_chunk(chunk, ChunkStorage::default());
        world.set_block(BlockPos::new(0, 1, 0), flower);
        let mut messages = ChunkMessages::default();
        messages.0.insert(
            chunk,
            crate::chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap(),
        );
        let mut residency = ChunkResidency::default();
        // The cap is full with another chunk.
        residency.mark_modified_by(ChunkPos::new(9, 0, 0), None);
        if already_modified {
            residency.mark_modified_by(chunk, None);
        }
        let mut updates = BlockUpdates::default();
        updates.push(BlockPos::new(0, 1, 0));
        let mut frame = FrameEdits::new(false);
        frame.settle(
            &mut FlowContext {
                world: &mut world,
                registry: &registry,
                residency: &mut residency,
                caps: ModifiedCaps {
                    global: 1,
                    per_client: 100,
                },
                messages: &mut messages,
                now: 100,
            },
            &mut updates,
            &mut each(16),
            &[],
        );
        assert_eq!(updates.broken, broken);
        assert_eq!(updates.capped, 1 - broken);
        assert_eq!(frame.records().count(), usize::try_from(broken).unwrap());
    }
}

/// A support at the top of one chunk holding a block at the bottom of the chunk
/// above: digging it breaks the block in the other chunk in the same frame, each chunk
/// modified and bumped once, so each journals its own change.
#[test]
fn a_support_across_a_chunk_border_holds_and_drops_its_block() {
    let support = BlockPos::new(0, 31, 0);
    let flower_at = BlockPos::new(0, 32, 0);
    let mut scene = Scene::new(&[BlockPos::new(0, 30, 0), support], &[flower_at]);
    scene.feet = BlockPos::new(2, 31, 2);
    let changes = scene.frame(&[dig(support)], 16);
    assert_eq!(
        changes,
        [(support, BlockId::AIR), (flower_at, BlockId::AIR)]
    );
    for chunk in [CHUNK, ABOVE] {
        assert!(scene.residency.is_modified(chunk), "{chunk:?}");
        assert_eq!(
            scene.messages.revision(chunk).map(|r| r.0),
            Some(1),
            "{chunk:?}"
        );
    }
}

/// A queued cell whose block was replaced before its check is judged as the
/// block it now holds: a stone put where a falling flower was is never broken.
#[test]
fn a_block_replaced_before_its_check_is_judged_as_itself() {
    let column = [2, 3].map(|y| BlockPos::new(2, y, 0));
    let mut scene = Scene::new(&[BlockPos::new(2, 0, 0), BlockPos::new(2, 1, 0)], &column);
    // No budget: the first flower falls with its frame, the second waits in the queue.
    scene.frame(&[dig(BlockPos::new(2, 1, 0))], 0);
    assert_eq!(scene.world.block(column[0]), Some(BlockId::AIR));
    assert_eq!(scene.updates.len(), 1);
    // Meanwhile something else takes the waiting cell: a stone (no support needed).
    let stone = scene.block("mossholm:stone");
    scene.world.set_block(column[1], stone);
    scene.frame(&[], 16);
    assert_eq!(scene.world.block(column[1]), Some(stone));
    assert_eq!(scene.updates.broken, 1);
}

/// Removing a pack never cascades. A world's block whose pack is gone is a solid
/// placeholder (`BlockFlags::UNKNOWN_BLOCK`), and an id outside the registry reads the same:
/// a supported block standing on one is not broken when the cell below is checked.
#[test]
fn a_missing_packs_block_still_holds_what_stands_on_it() {
    let flower_at = BlockPos::new(2, 2, 0);
    let mut scene = Scene::new(&[], &[flower_at]);
    let gone = BlockId(u16::try_from(scene.registry.len()).unwrap() + 5);
    scene.world.set_block(BlockPos::new(2, 1, 0), gone);
    assert!(!unsupported(&scene.world, &scene.registry, flower_at));
    scene
        .updates
        .changed(&scene.world, &scene.registry, BlockPos::new(2, 1, 0));
    scene.frame(&[], 16);
    assert_eq!(
        scene.world.block(flower_at),
        Some(scene.block("mossholm:flower"))
    );
}

/// The rule is the offered support, not `SOLID`: a flower on stone breaks when the
/// stone becomes a bottom slab (solid, but its top offers nothing); a change beside it queues
/// nothing (the flower needs only the face below).
#[test]
fn a_support_turned_into_a_slab_drops_its_flower() {
    let support = BlockPos::new(2, 1, 0);
    let flower_at = Face::PosY.neighbor(support);
    let mut scene = Scene::new(&[support], &[flower_at]);
    let beside = BlockPos::new(3, 2, 0);
    assert_eq!(dependents(&scene.world, &scene.registry, beside).count(), 0);
    assert_eq!(
        dependents(&scene.world, &scene.registry, support).collect::<Vec<_>>(),
        [flower_at]
    );
    let slab = scene.block("mossholm:slab[half_cell=bottom]");
    scene.world.set_block(support, slab);
    assert!(unsupported(&scene.world, &scene.registry, flower_at));
    scene
        .updates
        .changed(&scene.world, &scene.registry, support);
    scene.frame(&[], 16);
    assert_eq!(scene.world.block(flower_at), Some(BlockId::AIR));
}

/// A need on another face than the one below. A lantern hung under a
/// ceiling (`half=top` flips `requires_support(side: below)` to the face above) is the
/// ceiling's dependent, not the floor's, and falls in the frame its ceiling is dug out.
#[test]
fn a_hanging_lantern_falls_with_its_ceiling() {
    let ceiling = BlockPos::new(2, 3, 0);
    let floor = BlockPos::new(2, 1, 0);
    let lantern_at = Face::NegY.neighbor(ceiling);
    let mut scene = Scene::new(&[ceiling, floor], &[]);
    let lantern = scene.block("mossholm:lantern[half=top]");
    scene.world.set_block(lantern_at, lantern);
    assert_eq!(
        scene
            .registry
            .required_support(lantern)
            .map(|need| need.face),
        Some(Face::PosY)
    );
    assert!(!unsupported(&scene.world, &scene.registry, lantern_at));
    assert_eq!(
        dependents(&scene.world, &scene.registry, ceiling).collect::<Vec<_>>(),
        [lantern_at]
    );
    assert_eq!(dependents(&scene.world, &scene.registry, floor).count(), 0);
    let changes = scene.frame(&[dig(ceiling)], 0);
    assert!(changes.contains(&(lantern_at, BlockId::AIR)), "{changes:?}");
    assert_eq!(scene.world.block(lantern_at), Some(BlockId::AIR));
}

/// The audit's witness T3: a wall mount needs a footprint of the face behind it.
/// On the back of stairs (a full face) it holds; when the stairs turn round, that face becomes
/// their front (its lower half only), the needed area is no longer covered, and it falls.
#[test]
fn a_wall_mount_falls_when_its_support_turns_away() {
    let stairs_at = BlockPos::new(2, 1, 0);
    let mount_at = Face::PosZ.neighbor(stairs_at);
    let mut scene = Scene::new(&[], &[]);
    let north = scene.block("mossholm:stairs[facing=north,half=bottom]");
    let south = scene.block("mossholm:stairs[facing=south,half=bottom]");
    let mount = scene.block("mossholm:sconce[facing=south]");
    scene.world.set_block(stairs_at, north);
    scene.world.set_block(mount_at, mount);
    assert_eq!(
        scene.registry.required_support(mount).map(|need| need.face),
        Some(Face::NegZ)
    );
    assert!(!unsupported(&scene.world, &scene.registry, mount_at));
    assert_eq!(
        dependents(&scene.world, &scene.registry, stairs_at).collect::<Vec<_>>(),
        [mount_at]
    );
    scene.world.set_block(stairs_at, south);
    assert!(unsupported(&scene.world, &scene.registry, mount_at));
    scene
        .updates
        .changed(&scene.world, &scene.registry, stairs_at);
    scene.frame(&[], 16);
    assert_eq!(scene.world.block(mount_at), Some(BlockId::AIR));
}

/// A flower stands on a mixed cell by its two parts together (the
/// top half offers the full top face); breaking that top half (`BreakPart`) leaves the bottom
/// slab, whose top does not hold the flower: it falls in the same frame.
#[test]
fn a_flower_on_a_mixed_cell_falls_when_its_top_half_is_broken() {
    let mut scene = Scene::new(&[], &[]);
    let (bottom, top, flower) = (
        scene.block("mossholm:slab[half_cell=bottom]"),
        scene.block("mossholm:other_slab[half_cell=top]"),
        scene.block("mossholm:flower"),
    );
    let cell = BlockPos::new(3, 1, 2);
    let above = BlockPos::new(3, 2, 2);
    scene.world.set_cell(
        cell,
        game_voxel::Cell {
            first: bottom,
            second: top,
        },
    );
    scene.world.set_block(above, flower);
    assert!(!unsupported(&scene.world, &scene.registry, above));
    let changes = scene.frame(
        &[Edit::BreakPart {
            block: cell,
            face: Face::PosY,
            hit: [128, 255, 128],
        }],
        16,
    );
    assert_eq!(changes, [(cell, bottom), (above, BlockId::AIR)]);
    assert_eq!(
        scene.world.cell(cell),
        Some(game_voxel::Cell::single(bottom))
    );
}

/// Blocks that leave another when their support goes (ADR 0033, amendment of 2026-12-23): the
/// flower a flat one that needs nothing, the bud one that needs a support too, the vine one that
/// hangs, the husk a full block.
fn leaving() -> BlockRegistry {
    let lost = |becomes: &str| {
        format!(
            "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below), becomes(on_unsupported: \"mossholm:{becomes}\")])"
        )
    };
    let (bud, flower, husk, vine) = (
        lost("sprout"),
        lost("petals"),
        lost("stone"),
        lost("tendril"),
    );
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("bud.ron", bud.as_str()),
            ("flower.ron", flower.as_str()),
            ("husk.ron", husk.as_str()),
            (
                "petals.ron",
                "(solid: false, opaque: false, color: (9, 0, 0))",
            ),
            (
                "sprout.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "tendril.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: above)])",
            ),
            ("vine.ron", vine.as_str()),
        ],
    )
    .unwrap()
}

/// What loses its support leaves what its type names, one change for each cell, and what is left
/// is not judged again for the same loss.
#[test]
fn a_lost_support_leaves_another_block() {
    let ground = BlockPos::new(2, 1, 0);
    let column = [2, 3].map(|y| BlockPos::new(2, y, 0));
    let mut scene = Scene::of(leaving(), &[ground], &column);
    let petals = scene.block("mossholm:petals");
    assert_eq!(
        scene.frame(&[dig(ground)], 16),
        [
            (ground, BlockId::AIR),
            (column[0], petals),
            (column[1], petals)
        ]
    );
    assert_eq!(scene.messages.revision(CHUNK).map(|r| r.0), Some(3));
    assert_eq!(scene.updates.broken, 2);
    assert!(scene.frame(&[], 16).is_empty());
    assert!(scene.updates.is_empty());
}

/// Nothing is left where it would not stand either, or where it would hold a player; a break is
/// never refused for it.
#[test]
fn nothing_is_left_where_it_cannot_be() {
    let (ground, over) = (BlockPos::new(2, 1, 0), BlockPos::new(2, 2, 0));
    let half = game_voxel::SUB_BLOCK_UNITS / 2;
    let mut feet = game_voxel::SubBlockPos::from_block(over);
    feet.x += half;
    feet.z += half;
    let inside = game_sim::BodyMotion::DEFAULT.aabb(feet);
    for (name, bodies, left) in [
        ("bud", vec![], "air"),
        ("husk", vec![], "stone"),
        ("husk", vec![inside], "air"),
        ("flower", vec![inside], "petals"),
    ] {
        let mut scene = Scene::of(leaving(), &[ground], &[]);
        let block = scene.block(&format!("mossholm:{name}"));
        scene.world.set_block(over, block);
        scene.bodies = bodies;
        let left = scene.block(&format!("mossholm:{left}"));
        assert_eq!(
            scene.frame(&[dig(ground)], 16),
            [(ground, BlockId::AIR), (over, left)],
            "{name}"
        );
    }
}

/// A block whose remains hang from a cell that is not loaded stays as it is, waiting for it: a
/// guess would leave the wrong one for good.
#[test]
fn what_is_left_waits_for_the_chunk_that_holds_it() {
    let (ground, over) = (BlockPos::new(2, 30, 0), BlockPos::new(2, 31, 0));
    let mut scene = Scene::of(leaving(), &[ground], &[]);
    scene.feet = BlockPos::new(2, 29, 2);
    let (vine, tendril, stone) = (
        scene.block("mossholm:vine"),
        scene.block("mossholm:tendril"),
        scene.block("mossholm:stone"),
    );
    scene.world.set_block(over, vine);
    let above = scene.world.remove_chunk(ABOVE).unwrap();
    assert_eq!(scene.frame(&[dig(ground)], 16), [(ground, BlockId::AIR)]);
    assert_eq!(scene.world.block(over), Some(vine));
    assert_eq!(scene.updates.catch_up.waiting(), 1);
    assert!(scene.frame(&[], 16).is_empty());

    scene.world.insert_chunk(ABOVE, ChunkStorage::clone(&above));
    scene.world.set_block(Face::PosY.neighbor(over), stone);
    let world = &scene.world;
    scene.updates.catch_up.integrated(
        ABOVE,
        &SupportScan::default(),
        |other| world.chunk(other).is_some(),
        |other| !other.is_in_world(),
    );
    assert_eq!(scene.frame(&[], 16), [(over, tendril)]);
    assert_eq!(scene.updates.catch_up.waiting(), 0);
}
