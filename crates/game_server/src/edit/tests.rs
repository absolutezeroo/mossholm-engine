//! One rejection test per handler rule (INV-02), plus the accepted path and the cache bump,
//! through [`check_and_apply`] and [`FrameEdits`].
//! The network path (two clients) is tested in `game_client`'s `net` tests.

mod cells;
mod collapses;
mod limiter;
mod mining;
mod outcome;
mod quotas;
mod refusals;

use game_protocol::{Edit, PlayerId};
use game_sim::{Applied, BodyMotion, EditCooldown};
use game_voxel::{
    BlockId, BlockRegistry, Cell, ChunkStorage, Face, LocalPos, SUB_BLOCK_UNITS, SubBlockPos,
};

use super::*;
use crate::world::{ChunkResidency, ModifiedCaps, chunk_data};

/// Caps never reached in a test.
const NO_CAP: ModifiedCaps = ModifiedCaps {
    global: usize::MAX,
    per_client: usize::MAX,
};

/// Player `raw`'s id.
fn player(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

/// The player of link `link` (player `link`) standing at `feet`.
fn editor_of(link: u32, feet: SubBlockPos) -> Option<Editor> {
    Some(Editor {
        feet,
        body: game_sim::BodyMotion::DEFAULT,
        player: player(link),
        may_build: true,
        may_interact: true,
        breaks_at_once: false,
        hand: None,
        hands: game_sim::HandsChange::default(),
    })
}

/// The first player standing at `feet`.
fn editor(feet: SubBlockPos) -> Option<Editor> {
    editor_of(1, feet)
}

const U: i32 = SUB_BLOCK_UNITS;
const NOW: Tick = Tick(1_000);

/// The shipped registry with no block taking time, so that the breaks of these tests come at
/// once (`mining` tests the time).
fn registry() -> BlockRegistry {
    let files =
        game_content::test_support::without_mining(&game_content::test_support::GAME_BLOCK_FILES);
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// Chunks (-1..=1, 0, -1..=1) loaded: stone at y < 1 (a floor), air above; bedrock at
/// (2, 0, 2). The player stands at the centre of block (0, 1, 0).
struct Fixture {
    world: VoxelWorld,
    registry: BlockRegistry,
    stone: BlockId,
    bedrock: BlockId,
    feet: SubBlockPos,
}

fn fixture() -> Fixture {
    fixture_with(registry())
}

fn fixture_with(registry: BlockRegistry) -> Fixture {
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let bedrock = registry.id_of("mossholm_survival:bedrock").unwrap();
    let mut world = VoxelWorld::default();
    for x in -1..=1 {
        for z in -1..=1 {
            world.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
            world.insert_chunk(ChunkPos::new(x, -1, z), ChunkStorage::Uniform(stone));
        }
    }
    for x in -32..64 {
        for z in -32..64 {
            world.set_block(BlockPos::new(x, 0, z), stone);
        }
    }
    world.set_block(BlockPos::new(2, 0, 2), bedrock);
    let feet = SubBlockPos::new(U / 2, U, U / 2);
    Fixture {
        world,
        registry,
        stone,
        bedrock,
        feet,
    }
}

impl Fixture {
    fn edit(&mut self, edit: Edit, limiter: &mut EditLimiter) -> Result<Applied, EditRejection> {
        let players = [BodyMotion::DEFAULT.aabb(self.feet)];
        check_and_apply(
            &mut EditContext {
                world: &mut self.world,
                registry: &self.registry,
                players: &players,
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
                worked: None,
            },
            edit,
            editor(self.feet),
            limiter,
        )
    }

    /// `edit` is refused with `expected` and the world is unchanged.
    fn assert_rejected(&mut self, edit: Edit, expected: EditRejection) {
        let before = self.world.clone();
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        assert_eq!(self.edit(edit, &mut limiter), Err(expected));
        assert_eq!(self.world, before, "world changed on rejection");
        assert_eq!(limiter.cooldown, EditCooldown::default(), "cooldown armed");
    }
}

fn brk(x: i32, y: i32, z: i32) -> Edit {
    Edit::Break {
        block: BlockPos::new(x, y, z),
    }
}

/// The nine floor chunks of the fixture, cached, and a request helper: the player of `link`
/// stands two blocks west of the block it breaks, in chunk `chunk`.
struct Quotas {
    f: Fixture,
    messages: ChunkMessages,
    residency: ChunkResidency,
    caps: ModifiedCaps,
    frame: FrameEdits,
    now: Tick,
}

impl Quotas {
    fn new(caps: ModifiedCaps) -> Self {
        let f = fixture();
        let mut messages = ChunkMessages::default();
        for pos in floor_chunks() {
            messages
                .0
                .insert(pos, chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap());
        }
        Self {
            f,
            messages,
            residency: ChunkResidency::default(),
            caps,
            frame: FrameEdits::default(),
            now: NOW,
        }
    }

    /// Link `link` breaks the block at `local` (y = 0) of floor chunk `chunk`. Returns whether
    /// it was accepted.
    fn edit(
        &mut self,
        link: u32,
        limiter: &mut EditLimiter,
        chunk: ChunkPos,
        local: (u16, u16),
    ) -> bool {
        let block = chunk.block(LocalPos::new(local.0, 0, local.1).unwrap());
        let feet = SubBlockPos::new((block.x - 2) * U + U / 2, U, block.z * U + U / 2);
        let accepted = limiter.accepted;
        // One refill per request: rate and cooldown never interfere.
        self.now = Tick(self.now.0 + EDIT_REFILL_TICKS);
        self.frame.request(
            &mut EditContext {
                world: &mut self.f.world,
                registry: &self.f.registry,
                players: &[BodyMotion::DEFAULT.aabb(feet)],
                residency: &mut self.residency,
                caps: self.caps,
                now: self.now,
                scheduled: None,
                timed: None,
                worked: None,
            },
            &mut self.messages,
            Requester {
                areas: None,
                judge: None,
                holds: None,
                stocked: true,
                asked_at: self.now,
                link: Entity::from_raw_u32(link).unwrap(),
                host: false,
                editor: editor_of(link, feet),
                limiter: &mut *limiter,
            },
            0,
            Edit::Break { block },
        );
        limiter.accepted > accepted
    }
}

fn floor_chunks() -> Vec<ChunkPos> {
    let mut chunks = Vec::new();
    for x in -1..=1 {
        for z in -1..=1 {
            chunks.push(ChunkPos::new(x, 0, z));
        }
    }
    chunks
}

#[test]
fn valid_break_and_place_are_applied() {
    let mut f = fixture();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let pos = BlockPos::new(3, 0, 0);
    let applied = f.edit(brk(3, 0, 0), &mut limiter).unwrap();
    assert_eq!(
        (applied.pos, applied.old, applied.new),
        (pos, Cell::single(f.stone), Cell::single(BlockId::AIR))
    );
    assert_eq!(f.world.block(pos), Some(BlockId::AIR));

    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let place = Edit::Place {
        against: BlockPos::new(-2, 0, 0),
        face: Face::PosY,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let applied = f.edit(place, &mut limiter).unwrap();
    assert_eq!(applied.pos, BlockPos::new(-2, 1, 0));
    assert_eq!(f.world.block(applied.pos), Some(f.stone));
}
