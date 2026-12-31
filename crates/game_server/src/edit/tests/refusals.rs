//! What the server refuses, in which order, and what a refusal tells.

use game_protocol::Edit;
use game_sim::{BodyMotion, EditError};
use game_voxel::{Face, SubBlockPos, WORLD_MAX_Y};

use crate::edit::Unmet;

use super::{Fixture, NO_CAP, NOW, Quotas, U, brk, editor, editor_of, fixture};
use crate::edit::*;
use crate::world::ChunkResidency;

#[test]
fn connection_without_player_is_rejected() {
    let mut f = fixture();
    let before = f.world.clone();
    let result = check_and_apply(
        &mut EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[],
            residency: &mut ChunkResidency::default(),
            caps: NO_CAP,
            now: NOW,
            scheduled: None,
            timed: None,
            worked: None,
        },
        brk(3, 0, 0),
        None,
        &mut EditLimiter::new(NOW, &EditLimits::default()),
    );
    assert_eq!(result, Err(EditRejection::NoPlayer));
    assert_eq!(f.world, before);
}

#[test]
fn out_of_world_is_rejected() {
    let mut f = fixture();
    let above = BlockPos::new(0, WORLD_MAX_Y, 0);
    f.assert_rejected(
        Edit::Break { block: above },
        EditRejection::OutOfWorld(above),
    );
    // The targeted block is fine, the changed cell wraps past i32::MAX.
    let edge = BlockPos::new(i32::MAX, 0, 0);
    let place = Edit::Place {
        against: edge,
        face: Face::PosX,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
    };
    f.assert_rejected(place, EditRejection::OutOfWorld(edge));
}

#[test]
fn unloaded_chunk_is_rejected() {
    let mut f = fixture();
    // Chunk (2, 0, 0) is not loaded; the player's reach is irrelevant here.
    let far = BlockPos::new(64, 0, 0);
    f.assert_rejected(Edit::Break { block: far }, EditRejection::NotLoaded(far));
    // Placing from a loaded block into an unloaded chunk (above y = 31: chunk (0, 1, 0)); the
    // player stands within reach of the aimed block, which reach is measured to first (the
    // destination is the resolver's, after the reach).
    let top = BlockPos::new(0, 31, 0);
    f.world.set_block(top, f.stone);
    f.feet = SubBlockPos::new(U / 2, 30 * U, U / 2);
    let place = Edit::Place {
        against: top,
        face: Face::PosY,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    f.assert_rejected(place, EditRejection::NotLoaded(BlockPos::new(0, 32, 0)));
}

#[test]
fn reach_is_measured_from_the_server_eye_with_one_block_of_slack() {
    let mut f = fixture();
    // Eye at (0.5, 1 + 1.62, 0.5). Floor block (x, 0, 0): closest point (x, 1, 0.5), so the
    // distance is sqrt((x - 0.5)² + 1.62²); 6 blocks of reach + slack reaches x = 6, not 7.
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    assert!(f.edit(brk(6, 0, 0), &mut limiter).is_ok());
    let far = BlockPos::new(7, 0, 0);
    f.assert_rejected(Edit::Break { block: far }, EditRejection::OutOfReach(far));
    // Placing: reach is measured to the block placed against, not to the new cell.
    let place = Edit::Place {
        against: far,
        face: Face::NegX,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::NegX),
    };
    f.assert_rejected(place, EditRejection::OutOfReach(far));
    // Breaking a part: measured to its cell, as a break.
    let part = Edit::BreakPart {
        block: far,
        face: Face::PosY,
        hit: [128, 255, 128],
    };
    f.assert_rejected(part, EditRejection::OutOfReach(far));
    let unloaded = BlockPos::new(0, 0, 200);
    f.assert_rejected(
        Edit::BreakPart {
            block: unloaded,
            face: Face::PosY,
            hit: [128, 255, 128],
        },
        EditRejection::NotLoaded(unloaded),
    );
}

#[test]
fn shared_rules_are_applied_after_the_server_checks() {
    let mut f = fixture();
    f.assert_rejected(brk(2, 0, 2), EditRejection::Rule(EditError::Unbreakable));
    // Placing into the editor's own body.
    let into_player = Edit::Place {
        against: BlockPos::new(0, 0, 0),
        face: Face::PosY,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    f.assert_rejected(
        into_player,
        EditRejection::Rule(EditError::ObstructedByPlayer),
    );
    let not_placeable = Edit::Place {
        against: BlockPos::new(1, 0, 0),
        face: Face::PosY,
        block: f.bedrock,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    f.assert_rejected(
        not_placeable,
        EditRejection::Rule(EditError::NotPlaceable(f.bedrock)),
    );
    // The cooldown is the connection's, in server ticks.
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    assert!(f.edit(brk(3, 0, 0), &mut limiter).is_ok());
    assert_eq!(
        f.edit(brk(4, 0, 0), &mut limiter),
        Err(EditRejection::Rule(EditError::Cooldown))
    );
}

#[test]
fn within_reach_is_exact_at_the_bound() {
    let eye = [0, 0, 0];
    // Block (5, 0, 0): closest point at x = 5 blocks exactly.
    assert!(within_reach(eye, BlockPos::new(5, 0, 0), 5 * U));
    assert!(!within_reach(eye, BlockPos::new(5, 0, 0), 5 * U - 1));
    // Inside the block: distance 0. Negative side: the far face is the closest one.
    assert!(within_reach(eye, BlockPos::new(0, 0, 0), 0));
    assert!(within_reach(eye, BlockPos::new(-6, 0, 0), 5 * U));
    assert!(!within_reach(eye, BlockPos::new(-7, 0, 0), 5 * U));
    // Extreme inputs do not overflow.
    assert!(!within_reach(
        [i64::from(i32::MAX); 3],
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        i32::MAX
    ));
}

#[test]
fn the_eyes_are_the_bodys_above_the_feet_inside_its_box() {
    let mut editor = editor(SubBlockPos::new(3, -7, 11)).unwrap();
    assert_eq!(editor.eyes(), [3, -7 + 6636, 11]);
    const { assert!(0 < BodyMotion::DEFAULT.eyes) };
    const { assert!(BodyMotion::DEFAULT.eyes < BodyMotion::DEFAULT.height) };
    editor.body.eyes = 100;
    editor.body.half_width = 50;
    assert_eq!(editor.eyes(), [3, 93, 11]);
    assert_eq!(editor.aabb(), editor.body.aabb(editor.feet));
    assert_eq!(editor.aabb().max.x, 53);
}

/// Review of B3-2b: a refusal before the reach is passed names the aimed cell, never the
/// resolver's destination. Otherwise an out-of-reach or rate-limited placement aimed at any
/// loaded block told the client whether that block is full and the cell beyond it free.
#[test]
fn a_refusal_before_the_reach_never_names_the_cell_beyond() {
    let mut q = Quotas::new(NO_CAP);
    // A full block far from the player, air above it: a placement on its top would resolve
    // to the cell above.
    let far = BlockPos::new(20, 0, 20);
    let place = Edit::Place {
        against: far,
        face: Face::PosY,
        block: q.f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let feet = SubBlockPos::new(U / 2, U, U / 2);
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let request = |q: &mut Quotas, limiter: &mut EditLimiter, seq| {
        q.frame.request(
            &mut EditContext {
                world: &mut q.f.world,
                registry: &q.f.registry,
                players: &[BodyMotion::DEFAULT.aabb(feet)],
                residency: &mut q.residency,
                caps: q.caps,
                now: q.now,
                scheduled: None,
                timed: None,
                worked: None,
            },
            &mut q.messages,
            Requester {
                areas: None,
                judge: None,
                holds: None,
                unmet: None,
                asked_at: q.now,
                link: Entity::from_raw_u32(1).unwrap(),
                host: false,
                editor: editor_of(1, feet),
                limiter,
            },
            seq,
            place,
        );
    };
    // Out of reach.
    request(&mut q, &mut limiter, 0);
    // Rate limited: the bucket emptied first.
    while limiter.take_token(q.now) {}
    request(&mut q, &mut limiter, 1);
    let named: Vec<_> = q
        .frame
        .acks
        .iter()
        .map(|&(_, seq, pos)| (seq, pos))
        .collect();
    assert_eq!(named, [(0, Some(far)), (1, Some(far))]);
    // Within reach, a refusal after the destination is decided names it: saves off, a click
    // on top of a nearby block names the cell above it.
    let near = BlockPos::new(2, 0, 0);
    q.frame.not_saving = true;
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    q.frame.request(
        &mut EditContext {
            world: &mut q.f.world,
            registry: &q.f.registry,
            players: &[BodyMotion::DEFAULT.aabb(feet)],
            residency: &mut q.residency,
            caps: q.caps,
            now: q.now,
            scheduled: None,
            timed: None,
            worked: None,
        },
        &mut q.messages,
        Requester {
            areas: None,
            judge: None,
            holds: None,
            unmet: None,
            asked_at: q.now,
            link: Entity::from_raw_u32(1).unwrap(),
            host: false,
            editor: editor_of(1, feet),
            limiter: &mut limiter,
        },
        2,
        Edit::Place {
            against: near,
            face: Face::PosY,
            block: q.f.stone,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    assert_eq!(
        q.frame.acks.last().map(|&(_, seq, pos)| (seq, pos)),
        Some((2, Some(BlockPos::new(2, 1, 0))))
    );
    // A player who holds none of the block, in a world where blocks are paid for: the same
    // cell is named and nothing is put there.
    q.frame.not_saving = false;
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let placed = q.frame.request(
        &mut EditContext {
            world: &mut q.f.world,
            registry: &q.f.registry,
            players: &[BodyMotion::DEFAULT.aabb(feet)],
            residency: &mut q.residency,
            caps: q.caps,
            now: q.now,
            scheduled: None,
            timed: None,
            worked: None,
        },
        &mut q.messages,
        Requester {
            areas: None,
            judge: None,
            holds: None,
            unmet: Some(Unmet::NotHeld),
            asked_at: q.now,
            link: Entity::from_raw_u32(1).unwrap(),
            host: false,
            editor: editor_of(1, feet),
            limiter: &mut limiter,
        },
        3,
        Edit::Place {
            against: near,
            face: Face::PosY,
            block: q.f.stone,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    assert!(placed.is_none());
    assert_eq!(
        q.frame.acks.last().map(|&(_, seq, pos)| (seq, pos)),
        Some((3, Some(BlockPos::new(2, 1, 0))))
    );
    assert_eq!(limiter.rejected, 1);
}

/// ADR 0041: each edit needs its own capability: without `mossholm.build` placing and
/// breaking are refused while interacting is judged by the rules; without `mossholm.interact`,
/// the reverse. Refused before the reach, nothing changed.
#[test]
fn an_editor_without_the_capability_is_refused() {
    let interact = |f: &Fixture| Edit::Interact {
        block: BlockPos::new(3, 0, 0),
        face: game_voxel::Face::PosY,
        hit: [128, 255, 128],
        expected: f.stone,
    };
    for (may_build, may_interact) in [(false, true), (true, false)] {
        let mut f = fixture();
        let before = f.world.clone();
        let mut who = editor(f.feet).unwrap();
        who.may_build = may_build;
        who.may_interact = may_interact;
        for edit in [brk(3, 0, 0), interact(&f)] {
            let players = [BodyMotion::DEFAULT.aabb(f.feet)];
            let result = check_and_apply(
                &mut EditContext {
                    world: &mut f.world,
                    registry: &f.registry,
                    players: &players,
                    residency: &mut ChunkResidency::default(),
                    caps: NO_CAP,
                    now: NOW,
                    scheduled: None,
                    timed: None,
                    worked: None,
                },
                edit,
                Some(who),
                &mut EditLimiter::new(NOW, &EditLimits::default()),
            );
            let needs_build = matches!(edit, Edit::Break { .. });
            if needs_build != may_build {
                assert_eq!(result, Err(EditRejection::Forbidden), "{edit:?}");
            } else {
                // Allowed: judged by the rules (stone has no transition).
                assert_ne!(result, Err(EditRejection::Forbidden), "{edit:?}");
            }
        }
        if !may_build {
            assert_eq!(f.world, before);
        }
    }
}

/// Who may only use what is there may not turn it into something else: to work a block takes the right to build
/// too, and the reach before it, whose refusal says nothing of the block.
#[test]
fn to_work_a_block_takes_the_right_to_build() {
    let recipes = game_content::test_support::shipped_recipes();
    let items = game_content::test_support::shipped().items;
    let hoe = items.id_of("mossholm_survival:wooden_hoe").unwrap();
    let worked = |may_build, x| {
        let mut f = fixture();
        let at = BlockPos::new(x, 0, 0);
        let (before, after) = (
            f.registry.id_of("mossholm_survival:coarse_dirt").unwrap(),
            f.registry.id_of("mossholm_survival:dirt").unwrap(),
        );
        f.world.set_block(at, before);
        let mut who = editor(f.feet).unwrap();
        who.may_build = may_build;
        who.hand = Some(game_content::recipes::InHand {
            item: hoe,
            count: Some(1),
        });
        let result = check_and_apply(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &[],
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
                worked: Some(recipes.worked()),
            },
            Edit::Interact {
                block: at,
                face: Face::PosY,
                hit: [128, 255, 128],
                expected: before,
            },
            Some(who),
            &mut EditLimiter::new(NOW, &EditLimits::default()),
        );
        let now = f.world.block(at).unwrap();
        assert_eq!(now, if result.is_ok() { after } else { before });
        result.map(|applied| applied.new.first == after)
    };
    assert_eq!(worked(true, 3), Ok(true));
    assert_eq!(worked(false, 3), Err(EditRejection::Forbidden));
    let far = BlockPos::new(30, 0, 0);
    assert_eq!(worked(false, 30), Err(EditRejection::OutOfReach(far)));
}

/// An area whose blocks anyone may use lets them be pressed, not worked: that changes them.
#[test]
fn a_block_of_an_area_that_may_be_used_is_not_worked_by_others() {
    use crate::protected::{Area, AreaRules, Areas};
    let recipes = game_content::test_support::shipped_recipes();
    let items = game_content::test_support::shipped().items;
    let hoe = items.id_of("mossholm_survival:wooden_hoe").unwrap();
    let at = BlockPos::new(2, 0, 0);
    let feet = SubBlockPos::new(U / 2, U, U / 2);
    let rules = AreaRules {
        usable: true,
        harmless: false,
    };
    // The first player alone may act there.
    let mut areas = Areas::default();
    assert!(areas.protect(1, "ns", "home", Area::new(at, at, &[1], rules)));
    let refusal = |link: u32, hand| {
        let mut q = Quotas::new(NO_CAP);
        let before = q.f.registry.id_of("mossholm_survival:coarse_dirt").unwrap();
        q.f.world.set_block(at, before);
        q.frame.decisions = Some(Vec::new());
        let mut editor = editor_of(link, feet);
        editor.as_mut().unwrap().hand = hand;
        q.frame.request(
            &mut EditContext {
                world: &mut q.f.world,
                registry: &q.f.registry,
                players: &[],
                residency: &mut q.residency,
                caps: q.caps,
                now: q.now,
                scheduled: None,
                timed: None,
                worked: Some(recipes.worked()),
            },
            &mut q.messages,
            Requester {
                areas: Some(&areas),
                judge: None,
                holds: None,
                unmet: None,
                asked_at: q.now,
                link: Entity::from_raw_u32(link).unwrap(),
                host: false,
                editor,
                limiter: &mut EditLimiter::new(NOW, &EditLimits::default()),
            },
            0,
            Edit::Interact {
                block: at,
                face: Face::PosY,
                hit: [128, 255, 128],
                expected: before,
            },
        );
        q.frame.decisions.unwrap()[0].refusal
    };
    let hand = Some(game_content::recipes::InHand {
        item: hoe,
        count: Some(1),
    });
    assert_eq!(refusal(1, hand), None);
    assert_eq!(refusal(2, hand), Some(EditRejection::Forbidden));
    // A plain press goes on to the rules, which say that nothing answers it.
    let unanswered = Some(EditRejection::from(EditError::NotInteractive));
    assert_eq!(refusal(2, None), unanswered);
}

/// A fluid is taken and poured as a block is broken and placed: with the right to build, where the player may, and
/// with room for what the item in hand becomes. A refusal changes nothing.
#[test]
fn a_fluid_is_taken_and_poured_as_a_block_is_broken_and_placed() {
    use crate::protected::{Area, AreaRules, Areas};
    let recipes = game_content::test_support::shipped_recipes();
    let items = game_content::test_support::shipped().items;
    let feet = SubBlockPos::new(U / 2, U, U / 2);
    let (scooped, against) = (BlockPos::new(2, 1, 0), BlockPos::new(1, 0, 0));
    let poured = Face::PosY.neighbor(against);
    let rules = AreaRules {
        usable: true,
        harmless: false,
    };
    // The first player alone may act where the fluid is taken and where it is poured.
    let mut areas = Areas::default();
    assert!(areas.protect(1, "ns", "home", Area::new(poured, scooped, &[1], rules)));

    let ask = |link: u32, pour: bool, item: &str, stocked: bool, may_build: bool| {
        let mut q = Quotas::new(NO_CAP);
        let water = (q.f.registry)
            .id_of("mossholm_survival:water[fluid_falling=false,fluid_level=0]")
            .unwrap();
        q.f.world.set_fluid(scooped, water);
        let before = q.f.world.clone();
        q.frame.decisions = Some(Vec::new());
        let mut editor = editor_of(link, feet).unwrap();
        editor.may_build = may_build;
        editor.hand = items
            .id_of(&format!("mossholm_survival:{item}"))
            .map(|item| game_content::recipes::InHand {
                item,
                count: Some(1),
            });
        let edit = if pour {
            Edit::Pour {
                against,
                face: Face::PosY,
                fluid: water,
            }
        } else {
            Edit::Scoop {
                cell: scooped,
                expected: water,
            }
        };
        q.frame.request(
            &mut EditContext {
                world: &mut q.f.world,
                registry: &q.f.registry,
                players: &[],
                residency: &mut q.residency,
                caps: q.caps,
                now: q.now,
                scheduled: None,
                timed: None,
                worked: Some(recipes.worked()),
            },
            &mut q.messages,
            Requester {
                areas: Some(&areas),
                judge: None,
                holds: None,
                unmet: (!stocked).then_some(Unmet::NoRoom),
                asked_at: q.now,
                link: Entity::from_raw_u32(link).unwrap(),
                host: false,
                editor: Some(editor),
                limiter: &mut EditLimiter::new(NOW, &EditLimits::default()),
            },
            0,
            edit,
        );
        let refusal = q.frame.decisions.unwrap()[0].refusal;
        assert_eq!(q.f.world == before, refusal.is_some(), "{edit:?}");
        let there = [scooped, poured].map(|at| q.f.world.fluid(at) == Some(water));
        assert_eq!(
            there,
            [pour || refusal.is_some(), pour && refusal.is_none()]
        );
        refusal
    };
    for (pour, item, cell) in [(false, "bucket", scooped), (true, "water_bucket", poured)] {
        assert_eq!(ask(1, pour, item, true, true), None);
        let no_room = Some(EditRejection::NoRoom(cell));
        assert_eq!(ask(1, pour, item, false, true), no_room);
        let forbidden = Some(EditRejection::Forbidden);
        assert_eq!(ask(1, pour, item, true, false), forbidden);
        // The area may be used by all, which is not to change what is in it.
        assert_eq!(ask(2, pour, item, true, true), forbidden);
        let not_carried = Some(EditRejection::from(EditError::NotCarried));
        assert_eq!(ask(1, pour, "stick", true, true), not_carried);
    }
}
