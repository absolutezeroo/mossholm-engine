//! Block edit rules (break / place), shared by client prediction and the authoritative server.
//!
//! [`try_edit`] is pure and deterministic: same world, registry, edit, players and tick give
//! the same result. Block properties (breakable, placeable, solid) come from the registry.
//!
//! It does **not** check reach or line of sight: those need the eye position and a raycast,
//! so the client checks them while aiming and the server re-checks them from its own eye
//! position before calling this function.

mod resolve;
mod trace;
mod writes;

pub use game_protocol::Edit;
use game_voxel::{Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, SUB_BLOCK_UNITS};
pub use resolve::{
    Resolution, part_at, resolve_interact, resolve_place, resolve_place_traced, selection_in,
    without_part,
};
pub use trace::{MAX_PLACE_STEPS, Obstruction, PlaceBranch, PlaceObserver, PlaceStep, PlaceTrace};
pub use writes::{change_whole, obstructs_player, standing_parts, stands_at, writes_obstruct};

use crate::{Tick, VoxelWorld};

/// Height of the eye above the feet, in 1/4096 block: 1.62 block (6635.52, rounded). Reach
/// is measured from there, by the client's aiming and by the server.
pub const EYE_HEIGHT: i32 = 6636;

/// Max distance from the eye to the closest point of the targeted block, in 1/4096 block
/// (5 blocks). The client aims within it; the server adds a slack for latency.
pub const EDIT_REACH: i32 = 5 * SUB_BLOCK_UNITS;

/// Minimum number of ticks between two accepted edits of one player (200 ms at 30 Hz).
pub const EDIT_COOLDOWN_TICKS: u32 = 6;

/// Per-player edit cooldown. Only accepted edits arm it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct EditCooldown {
    last_edit: Option<Tick>,
}

impl EditCooldown {
    /// Whether an edit is allowed at `now`. `wrapping_sub` keeps it correct across the tick
    /// wrap-around.
    pub fn is_ready(self, now: Tick) -> bool {
        self.last_edit
            .is_none_or(|last| now.0.wrapping_sub(last.0) >= EDIT_COOLDOWN_TICKS)
    }

    /// The cooldown after an edit accepted at `tick`.
    pub fn armed_at(tick: Tick) -> Self {
        Self {
            last_edit: Some(tick),
        }
    }

    /// The tick of the last accepted edit.
    pub fn last_edit(self) -> Option<Tick> {
        self.last_edit
    }
}

/// An accepted edit: callers remesh `pos.chunks_to_remesh()` of each of its
/// [`cells`](Self::cells). The cell it names before and after
/// (step M4, ADR 0036 amendment: a cell may hold the halves of two blocks), then the others.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Applied {
    pub pos: BlockPos,
    pub old: Cell,
    pub new: Cell,
    /// The cell's fluid before and after (ADR 0047), air for none: the same, or displaced by a
    /// new cell that cannot hold it.
    pub old_fluid: BlockId,
    pub new_fluid: BlockId,
    /// The other cells it changed (ADR 0056): a block of several cells is placed, pressed and
    /// broken whole. None for most edits.
    pub others: Vec<CellChange>,
}

/// One cell an edit changed, before and after, with its fluid (air for none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellChange {
    pub pos: BlockPos,
    pub old: Cell,
    pub new: Cell,
    pub old_fluid: BlockId,
    pub new_fluid: BlockId,
}

impl Applied {
    /// Every cell it changed, the one it names first.
    pub fn cells(&self) -> impl Iterator<Item = CellChange> + '_ {
        let named = CellChange {
            pos: self.pos,
            old: self.old,
            new: self.new,
            old_fluid: self.old_fluid,
            new_fluid: self.new_fluid,
        };
        std::iter::once(named).chain(self.others.iter().copied())
    }
}

/// Why an edit was rejected. The world and the cooldown are left unchanged.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum EditError {
    #[error("edit cooldown not elapsed")]
    Cooldown,
    #[error("block {0:?} is outside the world")]
    OutOfWorld(BlockPos),
    #[error("chunk of block {0:?} is not loaded")]
    NotLoaded(BlockPos),
    #[error("cannot break air")]
    BreakAir,
    #[error("block is unbreakable")]
    Unbreakable,
    #[error("block {0:?} is not in the block registry")]
    UnknownBlock(BlockId),
    #[error("block {0:?} cannot be placed")]
    NotPlaceable(BlockId),
    #[error("no solid block to place against")]
    NoSupport,
    #[error("target cell is occupied")]
    Occupied,
    /// A player's box overlaps the collision boxes of the state the placement writes (with
    /// the corner it forms there), or those a neighbour forming corners would take after the
    /// edit, a placement's or a break's (step B3-6b).
    #[error("a player is in the way of the block placed")]
    ObstructedByPlayer,
    /// The aimed surface is not on the aimed block any more (it changed since the click, or
    /// the aim names no face of its selection shape): refused as it is, never redirected
    /// (step B3-2b, ADR 0035).
    #[error("the aimed surface is not on the aimed block")]
    TargetChanged,
    /// An interact on a block no transition changes (ADR 0041).
    #[error("nothing happens when interacting with this block")]
    NotInteractive,
    /// An interact whose expected state is not the cell's (ADR 0041): another change came
    /// first, or the request is a duplicate.
    #[error("the block changed since the interaction was asked")]
    Stale,
}

/// Applies `edit` at tick `now` if every rule passes.
///
/// Rules, from `registry`: only [`BlockFlags::BREAKABLE`] blocks break, each leaving what its
/// type names in its place where that stands ([`BlockRegistry::left_by`]); a placement goes where
/// [`resolve_place`] decides (ADR 0035, step B3-2b: the aimed cell when the block replaces or
/// completes it, else its neighbour; the state from [`crate::placement_state`] or the `double`
/// state of a completed cell; the incoming block's support; no player inside the collision
/// boxes of the state written); neither a placement nor a break may turn a neighbour forming
/// corners into a shape around a player (step B3-6b: `writes::obstruction`). Ids
/// missing from the registry behave as [`BlockFlags::UNKNOWN_BLOCK`]: solid, never broken.
///
/// A block of several cells (ADR 0056) is placed, pressed and broken whole: every cell is judged
/// before the first is written.
///
/// `players` are the colliders of **all** players, the editor included. Standing exactly on
/// a box's boundary is allowed ([`Aabb::overlaps`] is strict).
pub fn try_edit(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    cooldown: &mut EditCooldown,
    now: Tick,
) -> Result<Applied, EditError> {
    try_edit_by(world, registry, edit, players, None, cooldown, now)
}

/// [`try_edit`] knowing the editor's box (`actor`, also among `players`): an interact opens a
/// `swing` away from it (ADR 0041); without one it opens toward the front.
pub fn try_edit_by(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    actor: Option<&Aabb>,
    cooldown: &mut EditCooldown,
    now: Tick,
) -> Result<Applied, EditError> {
    try_edit_traced(
        world,
        registry,
        edit,
        players,
        actor,
        cooldown,
        now,
        &mut (),
    )
}

/// [`try_edit_by`], telling `observer` the steps a placement's resolver takes
/// ([`resolve_place_traced`]; owner's audit V3, D12 O02-a). The result never depends on the
/// observer: the client's block inspector traces its own prediction with it.
#[expect(
    clippy::too_many_arguments,
    reason = "try_edit_by's arguments and the observer of a placement's steps"
)]
pub fn try_edit_traced<O: PlaceObserver>(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    actor: Option<&Aabb>,
    cooldown: &mut EditCooldown,
    now: Tick,
    observer: &mut O,
) -> Result<Applied, EditError> {
    if !cooldown.is_ready(now) {
        return Err(EditError::Cooldown);
    }
    let writes = match edit {
        Edit::Break { block } => {
            let old = loaded_block(world, block)?;
            if old == BlockId::AIR {
                return Err(EditError::BreakAir);
            }
            // A mixed cell is broken a part at a time (`BreakPart`, step M4): a plain break
            // names no part.
            if world.second(block).is_some() {
                return Err(EditError::TargetChanged);
            }
            if !registry.is(old, BlockFlags::BREAKABLE) {
                return Err(EditError::Unbreakable);
            }
            // A neighbour forming corners may become straight again around a player (step
            // B3-6b).
            writes::resolve_break(world, registry, block, old, players)?
        }
        Edit::BreakPart { block, face, hit } => {
            if loaded_block(world, block)? == BlockId::AIR {
                return Err(EditError::BreakAir);
            }
            let cell = world.cell(block).ok_or(EditError::NotLoaded(block))?;
            let (part, left) = if cell.is_mixed() {
                let (part, left) = without_part(registry, cell, face, hit)?;
                (part, Some(left))
            } else {
                // A single block: the whole of it, its hit read on the corner it forms
                // (`selection_in`, as a placement's aim; review of M4).
                let selection = selection_in(world, registry, cell.first, block);
                if !resolve::hit_on_selection(&selection, face, hit) {
                    return Err(EditError::TargetChanged);
                }
                (cell.first, None)
            };
            if !registry.is(part, BlockFlags::BREAKABLE) {
                return Err(EditError::Unbreakable);
            }
            match left {
                Some(left)
                    if writes::neighbours_obstruct(world, registry, block, left, players) =>
                {
                    return Err(EditError::ObstructedByPlayer);
                }
                Some(left) => vec![(block, left)],
                None => writes::resolve_break(world, registry, block, part, players)?,
            }
        }
        Edit::Place {
            against,
            face,
            block,
            aim,
        } => {
            // The cell written: a mixed one too since step M6d (the wire, the disk and the
            // client carry them).
            resolve_place_traced(
                world, registry, against, face, block, &aim, players, observer,
            )?
            .writes()
        }
        Edit::Interact {
            block,
            face,
            hit,
            expected,
        } => resolve_interact(world, registry, block, face, hit, expected, players, actor)?,
    };
    let applied = write_whole(world, registry, &writes)?;
    *cooldown = EditCooldown::armed_at(now);
    Ok(applied)
}

/// Makes `writes`, whole or not at all: the first is the cell the edit names.
fn write_whole(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    writes: &[(BlockPos, Cell)],
) -> Result<Applied, EditError> {
    if let Some(&(pos, _)) = writes.iter().find(|(pos, _)| world.block(*pos).is_none()) {
        return Err(EditError::NotLoaded(pos));
    }
    let mut changes = Vec::with_capacity(writes.len());
    for &(pos, new) in writes {
        let (old, [old_fluid, new_fluid]) = world
            .write_cell(registry, pos, new)
            .ok_or(EditError::NotLoaded(pos))?;
        changes.push(CellChange {
            pos,
            old,
            new,
            old_fluid,
            new_fluid,
        });
    }
    // An edit always writes the cell it names.
    let (named, others) = changes.split_first().ok_or(EditError::TargetChanged)?;
    Ok(Applied {
        pos: named.pos,
        old: named.old,
        new: named.new,
        old_fluid: named.old_fluid,
        new_fluid: named.new_fluid,
        others: others.to_vec(),
    })
}

/// The cells `edit` would change in `world` if its rules pass, the one it names first (the broken
/// block, or the placement's destination, [`resolve_place`]), then those of a block of several
/// cells (ADR 0056): what the server caps by chunk, the first what it names in a
/// refusal (ADR 0035: `Edit::Place`'s `against` is the aimed cell, not its neighbour). Pure;
/// the cooldown is not looked at.
pub fn edit_cells(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
) -> Result<Vec<BlockPos>, EditError> {
    match edit {
        Edit::Break { block } | Edit::BreakPart { block, .. } | Edit::Interact { block, .. } => {
            let mut cells = vec![block];
            // A mixed cell holds no such block: its first part has no other.
            if let Some(there) = world.block(block) {
                let others = standing_parts(world, registry, there, block);
                cells.extend(others.into_iter().map(|(at, _)| at));
            }
            Ok(cells)
        }
        Edit::Place {
            against,
            face,
            block,
            aim,
        } => {
            resolve_place(world, registry, against, face, block, &aim, players).map(|resolution| {
                resolution
                    .writes()
                    .into_iter()
                    .map(|(pos, _)| pos)
                    .collect()
            })
        }
    }
}

/// Block at `pos`, which must be in the world and loaded.
fn loaded_block(world: &VoxelWorld, pos: BlockPos) -> Result<BlockId, EditError> {
    if !pos.is_in_world() {
        return Err(EditError::OutOfWorld(pos));
    }
    world.block(pos).ok_or(EditError::NotLoaded(pos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{BEDROCK, FLOWER, STONE, UNKNOWN, test_registry};
    use game_voxel::{ChunkPos, ChunkStorage, Face, SubBlockPos, WORLD_MAX_Y, WORLD_MIN_Y};

    const U: i32 = SUB_BLOCK_UNITS;
    const NOW: Tick = Tick(100);

    /// `try_edit` with the test registry.
    fn try_edit(
        world: &mut VoxelWorld,
        edit: Edit,
        players: &[Aabb],
        cooldown: &mut EditCooldown,
        now: Tick,
    ) -> Result<Applied, EditError> {
        super::try_edit(world, test_registry(), edit, players, cooldown, now)
    }

    /// Chunk (0,0,0) loaded, all air except a stone floor at y = 0 with bedrock at (0,0,1),
    /// a flower at (3,1,0) and an unknown id at (0,0,2).
    fn world() -> VoxelWorld {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        for x in 0..4 {
            for z in 0..4 {
                world.set_block(BlockPos::new(x, 0, z), STONE);
            }
        }
        world.set_block(BlockPos::new(0, 0, 1), BEDROCK);
        world.set_block(BlockPos::new(0, 0, 2), UNKNOWN);
        world.set_block(BlockPos::new(3, 1, 0), FLOWER);
        world
    }

    fn place(against: BlockPos, block: BlockId) -> Edit {
        Edit::Place {
            against,
            face: Face::PosY,
            block,
            // A click on the centre of the full block's top, as the game sends it.
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        }
    }

    fn place_on_floor(x: i32, z: i32) -> Edit {
        place(BlockPos::new(x, 0, z), STONE)
    }

    /// 0.6 x 1.8 x 0.6 player with feet at `feet` (sub-block units).
    fn player(feet: SubBlockPos) -> Aabb {
        Aabb::from_feet(feet, U * 3 / 10, U * 18 / 10)
    }

    /// Runs `edit` on a fresh world and checks it is rejected with `expected`, leaving the
    /// world and the cooldown unchanged.
    fn assert_rejected(edit: Edit, players: &[Aabb], cooldown: EditCooldown, expected: EditError) {
        let mut w = world();
        let mut cd = cooldown;
        assert_eq!(try_edit(&mut w, edit, players, &mut cd, NOW), Err(expected));
        assert_eq!(w, world(), "world changed on rejection");
        assert_eq!(cd, cooldown, "cooldown changed on rejection");
    }

    #[test]
    fn break_accepted() {
        let mut w = world();
        let mut cd = EditCooldown::default();
        let pos = BlockPos::new(2, 0, 2);
        let applied = try_edit(&mut w, Edit::Break { block: pos }, &[], &mut cd, NOW);
        assert_eq!(
            applied,
            Ok(Applied {
                pos,
                old: Cell::single(STONE),
                new: Cell::single(BlockId::AIR),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            })
        );
        assert_eq!(w.block(pos), Some(BlockId::AIR));
        assert!(!cd.is_ready(NOW));
    }

    #[test]
    fn place_accepted() {
        let mut w = world();
        let mut cd = EditCooldown::default();
        let applied = try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, NOW);
        let pos = BlockPos::new(2, 1, 2);
        assert_eq!(
            applied,
            Ok(Applied {
                pos,
                old: Cell::single(BlockId::AIR),
                new: Cell::single(STONE),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            })
        );
        assert_eq!(w.block(pos), Some(STONE));
    }

    #[test]
    fn place_accepted_with_player_on_cell_boundary() {
        // Target cell (2,1,2): one player standing on top of it, one touching its +X face.
        let on_top = player(SubBlockPos::new(2 * U + U / 2, 2 * U, 2 * U + U / 2));
        let beside = player(SubBlockPos::new(3 * U + U * 3 / 10, U, 2 * U + U / 2));
        let mut w = world();
        let mut cd = EditCooldown::default();
        assert!(
            try_edit(
                &mut w,
                place_on_floor(2, 2),
                &[on_top, beside],
                &mut cd,
                NOW
            )
            .is_ok()
        );
    }

    #[test]
    fn place_rejected_when_player_inside() {
        // Standing on the floor at (2,1,2), and one sub-block unit into the +X face.
        let inside = player(SubBlockPos::new(2 * U + U / 2, U, 2 * U + U / 2));
        let grazing = player(SubBlockPos::new(3 * U + U * 3 / 10 - 1, U, 2 * U + U / 2));
        for p in [inside, grazing] {
            assert_rejected(
                place_on_floor(2, 2),
                &[p],
                EditCooldown::default(),
                EditError::ObstructedByPlayer,
            );
        }
    }

    /// Step B3-2b: `against` is the aimed cell; air has no surface to aim at, so a placement
    /// naming it is a target that changed (it was a block when clicked), never a placement in
    /// mid-air.
    #[test]
    fn place_against_air_is_a_changed_target() {
        let edit = Edit::Place {
            against: BlockPos::new(2, 5, 2),
            face: Face::PosX,
            block: STONE,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
        };
        assert_rejected(edit, &[], EditCooldown::default(), EditError::TargetChanged);
    }

    #[test]
    fn place_rejected_on_occupied_cell() {
        // Against (1,0,2) on +X: the cell (2,0,2) is stone.
        let edit = Edit::Place {
            against: BlockPos::new(1, 0, 2),
            face: Face::PosX,
            block: STONE,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
        };
        assert_rejected(edit, &[], EditCooldown::default(), EditError::Occupied);
    }

    #[test]
    fn place_air_rejected() {
        let edit = Edit::Place {
            against: BlockPos::new(2, 0, 2),
            face: Face::PosY,
            block: BlockId::AIR,
            aim: game_protocol::PlaceAim::default(),
        };
        assert_rejected(
            edit,
            &[],
            EditCooldown::default(),
            EditError::NotPlaceable(BlockId::AIR),
        );
    }

    #[test]
    fn place_unplaceable_rejected() {
        assert_rejected(
            place(BlockPos::new(2, 0, 2), BEDROCK),
            &[],
            EditCooldown::default(),
            EditError::NotPlaceable(BEDROCK),
        );
    }

    /// A registry whose fluid is flagged placeable (a hostile server's; a pack's is refused at
    /// load): never written among the blocks (ADR 0047).
    #[test]
    fn place_a_fluid_rejected_whatever_its_flags() {
        let shipped = game_content::test_support::shipped_registry();
        let water = shipped
            .id_of(&shipped.resolve_name("mossholm_survival:water").unwrap())
            .unwrap();
        let blocks = shipped
            .iter()
            .map(|(id, name, flags, color)| game_voxel::BlockDef {
                name: name.to_owned(),
                flags: if id == water {
                    flags.union(BlockFlags::PLACEABLE)
                } else {
                    flags
                },
                color,
            })
            .collect();
        let registry = BlockRegistry::with_types(blocks, shipped.type_defs()).unwrap();
        assert!(registry.is(water, BlockFlags::PLACEABLE));
        let mut world = world();
        let before = world.clone();
        let placed = super::try_edit(
            &mut world,
            &registry,
            place(BlockPos::new(0, 0, 0), water),
            &[],
            &mut EditCooldown::default(),
            Tick(100),
        );
        assert_eq!(placed, Err(EditError::NotPlaceable(water)));
        let changed = before
            .chunk_positions()
            .any(|chunk| before.chunk(chunk) != world.chunk(chunk));
        assert!(!changed);
    }

    #[test]
    fn place_unknown_id_rejected() {
        assert_rejected(
            place(BlockPos::new(2, 0, 2), UNKNOWN),
            &[],
            EditCooldown::default(),
            EditError::UnknownBlock(UNKNOWN),
        );
    }

    #[test]
    fn place_against_non_solid_block_rejected() {
        assert_rejected(
            place(BlockPos::new(3, 1, 0), STONE),
            &[],
            EditCooldown::default(),
            EditError::NoSupport,
        );
    }

    #[test]
    fn place_against_unknown_id_and_non_solid_placeable_accepted() {
        // Unknown ids are solid, so they support; a non-solid block can still be placed.
        let mut w = world();
        let mut cd = EditCooldown::default();
        let applied = try_edit(
            &mut w,
            place(BlockPos::new(0, 0, 2), FLOWER),
            &[],
            &mut cd,
            NOW,
        );
        assert_eq!(
            applied,
            Ok(Applied {
                pos: BlockPos::new(0, 1, 2),
                old: Cell::single(BlockId::AIR),
                new: Cell::single(FLOWER),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            })
        );
    }

    #[test]
    fn place_into_non_air_cell_rejected() {
        // Against (3,0,0) on +Y: the cell (3,1,0) holds a flower, not air.
        assert_rejected(
            place(BlockPos::new(3, 0, 0), STONE),
            &[],
            EditCooldown::default(),
            EditError::Occupied,
        );
    }

    #[test]
    fn place_rejected_when_target_chunk_not_loaded() {
        // Against (0,0,0) on -X: the cell (-1,0,0) is in chunk (-1,0,0), not loaded.
        let edit = Edit::Place {
            against: BlockPos::new(0, 0, 0),
            face: Face::NegX,
            block: STONE,
            aim: game_protocol::PlaceAim::default(),
        };
        let expected = EditError::NotLoaded(BlockPos::new(-1, 0, 0));
        assert_rejected(edit, &[], EditCooldown::default(), expected);
    }

    #[test]
    fn break_rejected_when_chunk_not_loaded() {
        let pos = BlockPos::new(40, 0, 0);
        assert_rejected(
            Edit::Break { block: pos },
            &[],
            EditCooldown::default(),
            EditError::NotLoaded(pos),
        );
    }

    #[test]
    fn edits_rejected_out_of_world() {
        // Top of the world: the support is the last row, the target cell is just above it.
        let mut w = world();
        let top = BlockPos::new(0, WORLD_MAX_Y - 1, 0);
        let top_chunk = top.chunk();
        w.insert_chunk(top_chunk, ChunkStorage::Uniform(STONE));
        w.insert_chunk(
            ChunkPos::new(0, top_chunk.y + 1, 0),
            ChunkStorage::default(),
        );
        let before = w.clone();
        let mut cd = EditCooldown::default();
        let above = Face::PosY.neighbor(top);
        let place = Edit::Place {
            against: top,
            face: Face::PosY,
            block: STONE,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        };
        let out = Edit::Break { block: above };
        for (edit, expected) in [
            (place, EditError::OutOfWorld(above)),
            (out, EditError::OutOfWorld(above)),
        ] {
            assert_eq!(try_edit(&mut w, edit, &[], &mut cd, NOW), Err(expected));
            assert_eq!(w, before);
        }
        // `neighbor` wraps at the i32 limits: still out of world, no panic.
        let wrap = Edit::Place {
            against: BlockPos::new(i32::MAX, 0, 0),
            face: Face::PosX,
            block: STONE,
            aim: game_protocol::PlaceAim::default(),
        };
        let expected = EditError::OutOfWorld(BlockPos::new(i32::MAX, 0, 0));
        assert_rejected(wrap, &[], EditCooldown::default(), expected);
    }

    #[test]
    fn break_unbreakable_rejected() {
        // Bedrock (flags without BREAKABLE) and an unknown id (never breakable).
        for z in [1, 2] {
            assert_rejected(
                Edit::Break {
                    block: BlockPos::new(0, 0, z),
                },
                &[],
                EditCooldown::default(),
                EditError::Unbreakable,
            );
        }
    }

    #[test]
    fn break_air_rejected() {
        assert_rejected(
            Edit::Break {
                block: BlockPos::new(2, 3, 2),
            },
            &[],
            EditCooldown::default(),
            EditError::BreakAir,
        );
    }

    #[test]
    fn cooldown_rejects_until_elapsed() {
        let mut w = world();
        let mut cd = EditCooldown::default();
        assert!(try_edit(&mut w, place_on_floor(1, 1), &[], &mut cd, NOW).is_ok());
        let (armed, before) = (cd, w.clone());
        for dt in 0..EDIT_COOLDOWN_TICKS {
            let now = Tick(NOW.0 + dt);
            assert_eq!(
                try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, now),
                Err(EditError::Cooldown),
                "dt = {dt}"
            );
            assert_eq!((cd, &w), (armed, &before), "dt = {dt}");
        }
        let ready = Tick(NOW.0 + EDIT_COOLDOWN_TICKS);
        assert!(try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, ready).is_ok());
    }

    #[test]
    fn cooldown_survives_tick_wrap_around() {
        let mut w = world();
        let mut cd = EditCooldown::default();
        let last = Tick(u32::MAX - 2);
        assert!(try_edit(&mut w, place_on_floor(1, 1), &[], &mut cd, last).is_ok());
        // u32::MAX - 2 + 5 wraps to 2: still 1 tick short.
        let early = Tick(last.0.wrapping_add(EDIT_COOLDOWN_TICKS - 1));
        assert_eq!(early, Tick(2));
        let before = w.clone();
        assert_eq!(
            try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, early),
            Err(EditError::Cooldown)
        );
        assert_eq!(w, before);
        let ready = Tick(last.0.wrapping_add(EDIT_COOLDOWN_TICKS));
        assert!(try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, ready).is_ok());
    }

    #[test]
    fn same_edits_give_same_world() {
        let run = || {
            let mut w = world();
            let mut cd = EditCooldown::default();
            let edits = [
                place_on_floor(1, 1),
                Edit::Break {
                    block: BlockPos::new(2, 0, 2),
                },
                place_on_floor(3, 3),
            ];
            let results: Vec<_> = edits
                .iter()
                .enumerate()
                .map(|(i, &e)| try_edit(&mut w, e, &[], &mut cd, Tick(NOW.0 + 3 * i as u32)))
                .collect();
            (w, cd, results)
        };
        assert_eq!(run(), run());
    }

    /// Step B1-7: a placement writes the state `placement_state` chooses from the aim, into
    /// air or a `replaceable` cell; any state but the block's default is refused.
    #[test]
    fn a_placement_writes_the_aimed_state_into_air_or_a_replaceable_cell() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_protocol::PlaceAim;
        let registry = game_content::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "grass.ron",
                    "(solid: false, opaque: false, color: (0, 0, 0), components: [replaceable])",
                ),
                (
                    "log.ron",
                    "(color: (1, 1, 1), components: [orientable(family: axis)])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let id = |key: &str| registry.id_of(key).unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(BlockPos::new(0, 0, 0), id("mossholm:stone"));
        world.set_block(BlockPos::new(1, 0, 0), id("mossholm:grass"));
        let log = id("mossholm:log[axis=y]");
        let place = |face, block| Edit::Place {
            against: BlockPos::new(0, 0, 0),
            face,
            block,
            aim: PlaceAim::at_face_centre(face),
        };
        let mut cooldown = EditCooldown::default();
        let mut now = Tick(1000);
        let mut edit = |world: &mut VoxelWorld, edit| {
            now = Tick(now.0 + 100);
            super::try_edit(world, &registry, edit, &[], &mut cooldown, now)
        };
        // Into the grass beside: replaced, the log lying along x.
        let applied = edit(&mut world, place(Face::PosX, log)).unwrap();
        assert_eq!(applied.new, Cell::single(id("mossholm:log[axis=x]")));
        assert_eq!(applied.old, Cell::single(id("mossholm:grass")));
        // Into the air above: standing.
        assert_eq!(
            edit(&mut world, place(Face::PosY, log)).unwrap().new,
            Cell::single(id("mossholm:log[axis=y]"))
        );
        // A log is not replaceable; another state than the default is not placeable.
        assert_eq!(
            edit(&mut world, place(Face::PosX, log)),
            Err(EditError::Occupied)
        );
        let lying = id("mossholm:log[axis=z]");
        assert_eq!(
            edit(&mut world, place(Face::NegZ, lying)),
            Err(EditError::NotPlaceable(lying))
        );
    }

    /// Step B1-7: a `replaceable` cell is taken even when its block is not breakable (the
    /// liquids' rule: a pack protects a block by not making it replaceable), but never while a
    /// player stands in it.
    #[test]
    fn a_replaceable_cell_is_taken_whatever_breakable_says_but_never_from_a_player() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_protocol::PlaceAim;
        let registry = game_content::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "water.ron",
                    "(solid: false, opaque: false, breakable: false, color: (0, 0, 9), components: [replaceable])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let (stone, water) = (
            registry.id_of("mossholm:stone").unwrap(),
            registry.id_of("mossholm:water").unwrap(),
        );
        let fresh = || {
            let mut world = VoxelWorld::default();
            world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
            world.set_block(BlockPos::new(0, 0, 0), stone);
            world.set_block(BlockPos::new(0, 1, 0), water);
            world
        };
        let place = Edit::Place {
            against: BlockPos::new(0, 0, 0),
            face: Face::PosY,
            block: stone,
            aim: PlaceAim::at_face_centre(Face::PosY),
        };
        // A player in the water cell: refused, nothing changed.
        let mut world = fresh();
        let mut cooldown = EditCooldown::default();
        let in_water = player(SubBlockPos::new(U / 2, U, U / 2));
        assert_eq!(
            super::try_edit(
                &mut world,
                &registry,
                place,
                &[in_water],
                &mut cooldown,
                NOW
            ),
            Err(EditError::ObstructedByPlayer)
        );
        assert_eq!(world, fresh());
        assert_eq!(cooldown, EditCooldown::default());
        // Nobody there: the unbreakable water is replaced.
        let applied =
            super::try_edit(&mut world, &registry, place, &[], &mut cooldown, NOW).unwrap();
        assert_eq!(
            (applied.old, applied.new),
            (Cell::single(water), Cell::single(stone))
        );
    }

    /// Step B1-10: a block that needs a support is placed only on a solid block (here on the
    /// stone floor, not against a wall with air below).
    #[test]
    fn a_block_that_needs_support_stands_only_on_a_solid_block() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_protocol::PlaceAim;
        let registry = game_content::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "flower.ron",
                    "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
                ),
                (
                    "grass.ron",
                    "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let (stone, flower) = (
            registry.id_of("mossholm:stone").unwrap(),
            registry.id_of("mossholm:flower").unwrap(),
        );
        assert_eq!(
            registry.required_support(flower).map(|need| need.face),
            Some(Face::NegY)
        );
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(BlockPos::new(0, 0, 0), stone);
        world.set_block(BlockPos::new(1, 1, 0), stone);
        let place = |against, face| Edit::Place {
            against,
            face,
            block: flower,
            aim: PlaceAim::at_face_centre(face),
        };
        let mut cooldown = EditCooldown::default();
        // Against the wall block's west face, into (0, 1, 0): stone below, it stands.
        assert!(
            super::try_edit(
                &mut world,
                &registry,
                place(BlockPos::new(1, 1, 0), Face::NegX),
                &[],
                &mut cooldown,
                NOW
            )
            .is_ok()
        );
        // Against its east face, into (2, 1, 0): air below, refused, nothing changed.
        let before = world.clone();
        let mut cooldown = EditCooldown::default();
        assert_eq!(
            super::try_edit(
                &mut world,
                &registry,
                place(BlockPos::new(1, 1, 0), Face::PosX),
                &[],
                &mut cooldown,
                NOW
            ),
            Err(EditError::NoSupport)
        );
        assert_eq!(world, before);
        // Above a replaceable, not solid block (grass): no support either.
        let grass = registry.id_of("mossholm:grass").unwrap();
        world.set_block(BlockPos::new(2, 0, 0), grass);
        let before = world.clone();
        assert_eq!(
            super::try_edit(
                &mut world,
                &registry,
                place(BlockPos::new(1, 1, 0), Face::PosX),
                &[],
                &mut cooldown,
                NOW
            ),
            Err(EditError::NoSupport)
        );
        assert_eq!(world, before);
        // The cell below in a chunk not loaded: refused as unknown, nothing changed.
        let mut edge = VoxelWorld::default();
        edge.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        edge.set_block(BlockPos::new(1, 0, 0), stone);
        let before = edge.clone();
        assert_eq!(
            super::try_edit(
                &mut edge,
                &registry,
                place(BlockPos::new(1, 0, 0), Face::NegX),
                &[],
                &mut cooldown,
                NOW
            ),
            Err(EditError::NotLoaded(BlockPos::new(0, -1, 0)))
        );
        assert_eq!(edge, before);
        assert_eq!(cooldown, EditCooldown::default());
    }

    /// Blocks that leave another in their place (ADR 0033, amendment of 2026-12-23): a trunk
    /// leaves the bare one laid as it was, a web a full block, a vine a plant that needs a floor.
    fn leaving() -> BlockRegistry {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        game_content::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "bare.ron",
                    "(color: (1, 1, 1), components: [orientable(family: axis)])",
                ),
                (
                    "plant.ron",
                    "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
                (
                    "trunk.ron",
                    r#"(color: (1, 1, 1), components: [orientable(family: axis), becomes(on_break: "mossholm:bare")])"#,
                ),
                (
                    "vine.ron",
                    r#"(solid: false, opaque: false, color: (9, 0, 0), components: [becomes(on_break: "mossholm:plant")])"#,
                ),
                (
                    "web.ron",
                    r#"(solid: false, opaque: false, color: (9, 0, 0), components: [becomes(on_break: "mossholm:stone")])"#,
                ),
            ],
        )
        .unwrap()
    }

    /// A broken block leaves what its type names, whichever message breaks it, and that breaks in
    /// its turn for good.
    #[test]
    fn a_broken_block_leaves_another() {
        let registry = leaving();
        let id = |key: &str| registry.id_of(key).unwrap();
        let (trunk, bare) = (id("mossholm:trunk[axis=x]"), id("mossholm:bare[axis=x]"));
        let pos = BlockPos::new(1, 1, 1);
        let whole = Edit::Break { block: pos };
        let part = Edit::BreakPart {
            block: pos,
            face: Face::PosY,
            hit: game_protocol::PlaceAim::at_face_centre(Face::PosY).hit,
        };
        for edit in [whole, part] {
            let mut world = VoxelWorld::default();
            world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
            world.set_block(pos, trunk);
            let mut cooldown = EditCooldown::default();
            let mut at = |tick: u32| {
                super::try_edit(&mut world, &registry, edit, &[], &mut cooldown, Tick(tick))
            };
            let applied = at(100).unwrap();
            assert_eq!(applied.old, Cell::single(trunk), "{edit:?}");
            assert_eq!(applied.new, Cell::single(bare), "{edit:?}");
            // The same request again meets the cooldown, never what was left.
            assert_eq!(at(101), Err(EditError::Cooldown));
            let applied = at(100 + EDIT_COOLDOWN_TICKS).unwrap();
            assert_eq!(applied.new, Cell::single(BlockId::AIR), "{edit:?}");
            assert_eq!(world.block(pos), Some(BlockId::AIR));
        }
    }

    /// What is left stands, or nothing is: the cell under it says, and where that one is not
    /// known the break is refused.
    #[test]
    fn what_is_left_stands_or_is_not_there() {
        let registry = leaving();
        let id = |key: &str| registry.id_of(key).unwrap();
        let (vine, plant) = (id("mossholm:vine"), id("mossholm:plant"));
        let break_at = |world: &mut VoxelWorld, block: BlockPos| {
            let mut cooldown = EditCooldown::default();
            super::try_edit(
                world,
                &registry,
                Edit::Break { block },
                &[],
                &mut cooldown,
                NOW,
            )
            .map(|applied| applied.new)
        };
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let (held, hanging) = (BlockPos::new(1, 2, 1), BlockPos::new(5, 2, 1));
        world.set_block(Face::NegY.neighbor(held), id("mossholm:stone"));
        world.set_block(held, vine);
        world.set_block(hanging, vine);
        assert_eq!(break_at(&mut world, held), Ok(Cell::single(plant)));
        assert_eq!(
            break_at(&mut world, hanging),
            Ok(Cell::single(BlockId::AIR))
        );
        // Over a chunk that is not loaded.
        let edge = BlockPos::new(1, 0, 1);
        world.set_block(edge, vine);
        let before = world.clone();
        assert_eq!(
            break_at(&mut world, edge),
            Err(EditError::NotLoaded(Face::NegY.neighbor(edge)))
        );
        assert_eq!(world, before);
        // Nothing past the world's floor holds it, and nothing there ever loads.
        let floor = BlockPos::new(1, WORLD_MIN_Y, 1);
        world.insert_chunk(floor.chunk(), ChunkStorage::default());
        world.set_block(floor, vine);
        assert_eq!(break_at(&mut world, floor), Ok(Cell::single(BlockId::AIR)));
    }

    /// A block a player stands in never closes on them by leaving a full one.
    #[test]
    fn what_is_left_never_holds_a_player() {
        let registry = leaving();
        let id = |key: &str| registry.id_of(key).unwrap();
        let pos = BlockPos::new(1, 1, 1);
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(pos, id("mossholm:web"));
        let before = world.clone();
        let inside = player(SubBlockPos::new(U + U / 2, U, U + U / 2));
        let mut cooldown = EditCooldown::default();
        let mut breaks = |players: &[Aabb]| {
            let edit = Edit::Break { block: pos };
            super::try_edit(&mut world, &registry, edit, players, &mut cooldown, NOW)
                .map(|applied| applied.new)
        };
        assert_eq!(breaks(&[inside]), Err(EditError::ObstructedByPlayer));
        assert_eq!(breaks(&[]), Ok(Cell::single(id("mossholm:stone"))));
        assert_ne!(world, before);
        // The refusal alone writes nothing.
        let mut untouched = before.clone();
        let edit = Edit::Break { block: pos };
        let mut cooldown = EditCooldown::default();
        let refused = super::try_edit(
            &mut untouched,
            &registry,
            edit,
            &[inside],
            &mut cooldown,
            NOW,
        );
        assert_eq!(refused, Err(EditError::ObstructedByPlayer));
        assert_eq!(untouched, before);
    }
}
