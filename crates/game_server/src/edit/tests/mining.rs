//! A block that takes time breaks only once it has been mined (ADR 0023).

use game_protocol::Edit;
use game_sim::{EditError, HandsChange, part_at};
use game_voxel::{Cell, Face, ItemTypeId, mining::Tool};

use super::{Fixture, NOW, brk, editor, fixture_with};
use crate::edit::limiter::MINING_TOLERANCE_TICKS;
use crate::edit::mining::START_KEPT_TICKS;
use crate::edit::*;
use crate::world::ChunkResidency;

const PICKAXE: &str = "mossholm_survival:pickaxe";
/// Its time with a tool of its class at a hand's speed; three times that by hand.
const TICKS: u32 = 30;

/// The fixture with a floor of stone that takes time.
fn slow_stone() -> Fixture {
    let mut files =
        game_content::test_support::without_mining(&game_content::test_support::GAME_BLOCK_FILES);
    for (file, src) in &mut files {
        if file == "stone.ron" {
            *src = format!(
                r#"(color: (1, 2, 3), mining: (ticks: {TICKS}, tool: "{PICKAXE}", requires_tool: true))"#
            );
        }
    }
    let loaded = game_content::test_support::shipped_with(&files).unwrap();
    fixture_with(loaded.registry)
}

fn pickaxe() -> Tool {
    Tool {
        class: PICKAXE.to_owned(),
        tier: 0,
        speed: 200,
    }
}

impl Fixture {
    fn start(&self, limiter: &mut EditLimiter, x: i32, tool: Option<Tool>) {
        let block = BlockPos::new(x, 0, 0);
        let held = tool.map(|tool| (ItemTypeId(0), tool));
        limiter.start_mining(&self.world, editor(self.feet), block, held, NOW);
    }

    /// Breaks `(x, 0, 0)`, `after` ticks past [`NOW`].
    fn break_after(
        &mut self,
        limiter: &mut EditLimiter,
        x: i32,
        after: u32,
    ) -> Option<EditRejection> {
        self.edit_after(limiter, brk(x, 0, 0), after)
    }

    fn edit_after(
        &mut self,
        limiter: &mut EditLimiter,
        edit: Edit,
        after: u32,
    ) -> Option<EditRejection> {
        let players = [game_sim::BodyMotion::DEFAULT.aabb(self.feet)];
        check_and_apply(
            &mut EditContext {
                world: &mut self.world,
                registry: &self.registry,
                players: &players,
                residency: &mut ChunkResidency::default(),
                caps: super::NO_CAP,
                now: Tick(NOW.0 + after),
                scheduled: None,
                timed: None,
                worked: None,
            },
            edit,
            editor(self.feet),
            limiter,
        )
        .err()
    }
}

fn limiter() -> EditLimiter {
    EditLimiter::new(NOW, &EditLimits::default())
}

fn not_mined(x: i32) -> Option<EditRejection> {
    Some(EditRejection::NotMined(BlockPos::new(x, 0, 0)))
}

#[test]
fn a_break_waits_for_the_blocks_time_with_what_is_held() {
    for (tool, needed) in [(None, TICKS * 3), (Some(pickaxe()), TICKS / 2)] {
        let mut f = slow_stone();
        let mut limiter = limiter();
        let before = f.world.clone();
        f.start(&mut limiter, 3, tool);
        let early = needed - MINING_TOLERANCE_TICKS - 1;
        assert_eq!(f.break_after(&mut limiter, 3, early), not_mined(3));
        assert_eq!(f.world, before);
        assert_eq!(f.break_after(&mut limiter, 3, early + 1), None);
    }
}

/// What wears is the tool that does a break's work (ADR 0023): the one held at the start of
/// that cell's mining, on the block that goes if it takes time; a hand is no tool.
#[test]
fn a_mined_cell_names_the_tool_at_work() {
    let mut f = slow_stone();
    let mut limiter = limiter();
    let at = BlockPos::new(3, 0, 0);
    let dirt = f.registry.id_of("mossholm_survival:dirt").unwrap();
    let mixed = Cell {
        first: f.stone,
        second: dirt,
    };
    f.world.set_cell(at, mixed);
    f.start(&mut limiter, 3, Some(pickaxe()));
    let tool =
        |limiter: &EditLimiter, pos, block| limiter.tool_at_work(&f.registry, pos, mixed, block);
    assert_eq!(tool(&limiter, at, f.stone), Some(ItemTypeId(0)));
    assert_eq!(tool(&limiter, at, dirt), None, "it takes no time");
    assert_eq!(tool(&limiter, BlockPos::new(4, 0, 0), f.stone), None);
    f.start(&mut limiter, 3, None);
    assert_eq!(tool(&limiter, at, f.stone), None);
}

/// Its body says how far it reaches (ADR 0055), when it starts as when it breaks: failed before,
/// a start was measured with the ordinary player's eyes and reach whatever the body.
#[test]
fn a_start_is_within_the_bodys_own_reach() {
    let f = slow_stone();
    let block = BlockPos::new(3, 0, 0);
    let starts = |reach: i32| {
        let mut editor = editor(f.feet).unwrap();
        editor.body.reach = reach;
        let mut limiter = limiter();
        limiter.start_mining(&f.world, Some(editor), block, None, NOW);
        limiter.mining.is_some()
    };
    let eyes = editor(f.feet).unwrap().eyes();
    let far = (0..).find(|&reach| crate::edit::check::within_reach(eyes, block, reach));
    let slack = crate::edit::check::REACH_SLACK;
    let least = far.unwrap() - slack;
    assert!(starts(least));
    assert!(!starts(least - 1));
}

/// Whoever may not break a block is not seen mining it.
#[test]
fn a_player_who_may_not_build_starts_nothing() {
    let f = slow_stone();
    let mut asking = editor(f.feet).unwrap();
    let block = BlockPos::new(3, 0, 0);
    let mut limiter = limiter();
    limiter.start_mining(&f.world, Some(asking), block, None, NOW);
    assert_ne!(limiter.act(&f.registry), game_net::Act::Nothing);
    asking.may_build = false;
    limiter.start_mining(&f.world, Some(asking), block, None, NOW);
    assert_eq!(limiter.act(&f.registry), game_net::Act::Nothing);
}

#[test]
fn a_block_nobody_started_or_another_one_is_refused() {
    let mut f = slow_stone();
    let mut limiter = limiter();
    assert_eq!(f.break_after(&mut limiter, 3, 10_000), not_mined(3));
    // The start of the block beside it times nothing here.
    f.start(&mut limiter, 2, None);
    assert_eq!(f.break_after(&mut limiter, 3, 10_000), not_mined(3));
}

#[test]
fn another_block_in_the_cell_is_mined_from_its_own_start() {
    let mut f = slow_stone();
    let mut limiter = limiter();
    let block = BlockPos::new(3, 0, 0);
    let dirt = f.registry.id_of("mossholm_survival:dirt").unwrap();
    f.world.set_block(block, dirt);
    f.start(&mut limiter, 3, None);
    f.world.set_block(block, f.stone);
    assert_eq!(f.break_after(&mut limiter, 3, 10_000), not_mined(3));
}

#[test]
fn a_broken_block_put_back_is_mined_again() {
    let mut f = slow_stone();
    let mut limiter = limiter();
    f.start(&mut limiter, 3, Some(pickaxe()));
    assert_eq!(f.break_after(&mut limiter, 3, TICKS), None);
    f.world.set_block(BlockPos::new(3, 0, 0), f.stone);
    // `check_and_apply` leaves the start to the request path, which clears it: the cell alone
    // would let this one through.
    limiter.mining = None;
    assert_eq!(f.break_after(&mut limiter, 3, TICKS * 2), not_mined(3));
}

#[test]
fn a_block_that_takes_no_time_needs_no_start() {
    let mut f = slow_stone();
    let dirt = f.registry.id_of("mossholm_survival:dirt").unwrap();
    f.world.set_block(BlockPos::new(3, 0, 0), dirt);
    assert_eq!(f.break_after(&mut limiter(), 3, 0), None);
    // The rules that refuse a break still do.
    assert_eq!(
        f.break_after(&mut limiter(), 30, 0),
        Some(EditRejection::OutOfReach(BlockPos::new(30, 0, 0)))
    );
    let mut limiter = limiter();
    assert_eq!(
        f.break_after(&mut limiter, 3, 0),
        Some(EditRejection::Rule(EditError::BreakAir))
    );
}

#[test]
fn a_block_out_of_reach_is_not_started() {
    let mut f = slow_stone();
    let mut limiter = limiter();
    f.start(&mut limiter, 3, None);
    f.start(&mut limiter, 30, None);
    // The new start replaced the old one with nothing.
    assert_eq!(f.break_after(&mut limiter, 3, 10_000), not_mined(3));
}

/// A hit on an arm the neighbours give lands on no box of the block's own shape: the block is
/// mined all the same. It broke at once before.
#[test]
fn a_hit_on_a_connected_arm_is_mined_like_the_rest() {
    let mut f = fixture_with(game_content::test_support::shipped_registry());
    let fence = f
        .registry
        .id_of("mossholm_survival:oak_planks_fence")
        .unwrap();
    let pos = BlockPos::new(2, 1, 0);
    f.world.set_block(pos, fence);
    f.world.set_block(Face::NegZ.neighbor(pos), fence);
    // The top of the rail reaching the neighbour, in 1/256 of the cell.
    let arm = *game_sim::selection_in(&f.world, &f.registry, fence, pos)
        .boxes()
        .iter()
        .find(|one| one.min[2] == 0)
        .unwrap();
    let middle = |a: u8, b: u8| u8::try_from((u16::from(a) + u16::from(b)) * 8).unwrap();
    let hit = [
        middle(arm.min[0], arm.max[0]),
        arm.max[1].saturating_mul(16),
        middle(arm.min[2], arm.max[2]),
    ];
    let cell = Cell::single(fence);
    assert_eq!(part_at(&f.registry, cell, Face::PosY, hit), None);
    let edit = Edit::BreakPart {
        block: pos,
        face: Face::PosY,
        hit,
    };
    let mut limiter = limiter();
    let refused = Some(EditRejection::NotMined(pos));
    assert_eq!(f.edit_after(&mut limiter, edit, 0), refused);
    limiter.start_mining(&f.world, editor(f.feet), pos, None, NOW);
    assert_eq!(f.edit_after(&mut limiter, edit, 90), None);
}

/// A half of a mixed cell takes its own block's time, not the other's.
#[test]
fn a_part_of_a_mixed_cell_takes_its_own_time() {
    let mut f = fixture_with(game_content::test_support::shipped_registry());
    let id = |key: &str| {
        f.registry
            .resolve_name(key)
            .and_then(|full| f.registry.id_of(&full))
            .unwrap()
    };
    let (stone, wood) = (
        id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
        id("mossholm_survival:oak_planks_slab[half_cell=top]"),
    );
    let pos = BlockPos::new(2, 1, 0);
    f.world.set_cell(
        pos,
        Cell {
            first: stone,
            second: wood,
        },
    );
    let edit = Edit::BreakPart {
        block: pos,
        face: Face::PosY,
        hit: game_protocol::PlaceAim::at_face_centre(Face::PosY).hit,
    };
    // By hand: the planks' half takes 90 ticks, the stone's 210.
    let mut limiter = limiter();
    limiter.start_mining(&f.world, editor(f.feet), pos, None, NOW);
    let refused = Some(EditRejection::NotMined(pos));
    assert_eq!(f.edit_after(&mut limiter, edit, 60), refused);
    assert_eq!(f.edit_after(&mut limiter, edit, 90), None);
    assert_eq!(f.world.block(pos), Some(stone));
}

/// What was started long ago has likely gone and come back: it times nothing.
#[test]
fn a_start_long_over_times_nothing() {
    let mut f = slow_stone();
    let mut limiter = limiter();
    let needed = TICKS * 3;
    f.start(&mut limiter, 3, None);
    let late = needed + START_KEPT_TICKS;
    assert_eq!(f.break_after(&mut limiter, 3, late + 1), not_mined(3));
    assert_eq!(f.break_after(&mut limiter, 3, late), None);
}

/// What a status changes of the hands counts from the start or at the end, the better of the two: the client
/// may have learnt of it, or of its end, a little later.
#[test]
fn the_hands_change_how_long_a_block_takes() {
    let hands = |mine| HandsChange { mine, reach: 0 };
    let (fast, plain) = (hands(100), hands(0));
    let needed = TICKS * 3;
    for (at_first, at_last, takes) in [
        (plain, plain, needed),
        (fast, fast, needed / 2),
        (fast, plain, needed / 2),
        (plain, fast, needed / 2),
        (hands(-50), hands(-50), needed * 2),
    ] {
        let f = slow_stone();
        let mut limiter = limiter();
        let block = BlockPos::new(3, 0, 0);
        let by = Editor {
            hands: at_first,
            ..editor(f.feet).unwrap()
        };
        limiter.start_mining(&f.world, Some(by), block, None, NOW);
        let cell = f.world.cell(block).unwrap();
        let mined = |after: u32| {
            let now = Tick(NOW.0 + after);
            limiter.has_mined(&f.registry, block, (cell, cell.first), at_last, now)
        };
        let early = takes - MINING_TOLERANCE_TICKS - 1;
        assert!(
            !mined(early) && mined(early + 1),
            "{at_first:?} {at_last:?}"
        );
    }
}
