//! The behaviours' decisions, pure: the same seed decides the same way, each profile keeps
//! its promise.

use game_protocol::{
    CommandLine, CommandOutcome, Edit, EditResult, MoveInput, PlaceAim, SlotAction, WorldToClient,
};
use game_sim::EDIT_COOLDOWN_TICKS;
use game_voxel::Face;

use super::*;

/// The parameters of a builder that digs every `ticks`.
fn every(ticks: u32) -> BehaviourParams {
    let mut params = BehaviourParams::default();
    params.builder.interval_ticks = ticks;
    params
}

const FEET: BlockPos = BlockPos::new(3, 10, -4);
/// What the bots that place something place.
const BLOCK: BlockId = BlockId(7);

/// A decision that asks for one edit at most, as today's behaviours do.
fn step(behaviour: &mut Behaviour, feet: Option<BlockPos>) -> (MoveInput, Option<(u32, Edit)>) {
    let decision = behaviour.decide(feet, &[], &[], Some(BLOCK));
    let edit = match decision.intents.as_slice() {
        [] => None,
        [ClientIntent::EditRequest { seq, edit, .. }] => Some((*seq, *edit)),
        other => panic!("{other:?}"),
    };
    (decision.input, edit)
}

fn run(
    profile: Profile,
    seed: u64,
    index: u64,
    ticks: usize,
) -> Vec<(MoveInput, Option<(u32, Edit)>)> {
    let mut behaviour = Behaviour::new(profile, BotRng::for_bot(seed, index), &every(30));
    (0..ticks)
        .map(|_| step(&mut behaviour, Some(FEET)))
        .collect()
}

/// All that it decides, whatever it asks for.
fn decisions(profile: Profile, seed: u64, index: u64) -> Vec<Decision> {
    let mut behaviour = Behaviour::new(profile, BotRng::for_bot(seed, index), &every(30));
    (0..500)
        .map(|_| behaviour.decide(Some(FEET), &[], &[], Some(BLOCK)))
        .collect()
}

#[test]
fn the_same_seed_decides_the_same_way_and_bots_differ() {
    for profile in Profile::ALL {
        let first = decisions(profile, 7, 3);
        assert_eq!(first, decisions(profile, 7, 3), "{profile:?}");
    }
    assert_ne!(
        run(Profile::Crowd, 7, 3, 500),
        run(Profile::Crowd, 7, 4, 500)
    );
    assert_ne!(
        run(Profile::Crowd, 7, 3, 500),
        run(Profile::Crowd, 8, 3, 500)
    );
}

#[test]
fn an_idle_bot_does_nothing() {
    assert!(
        run(Profile::Idle, 1, 1, 300)
            .iter()
            .all(|step| *step == (MoveInput::default(), None))
    );
}

#[test]
fn a_crowd_bot_walks_short_legs_in_changing_directions() {
    let steps = run(Profile::Crowd, 11, 0, 3_000);
    assert!(steps.iter().all(|(_, edit)| edit.is_none()));
    // Legs: runs of one input, 15 to 90 ticks long (two legs in a row may draw the same
    // input only by a 1 in 65,536 chance of the heading, or both standing).
    let mut legs = Vec::new();
    let mut length = 1;
    for pair in steps.windows(2) {
        if pair[0].0 == pair[1].0 {
            length += 1;
        } else {
            legs.push(length);
            length = 1;
        }
    }
    assert!(legs.len() > 20, "{} legs", legs.len());
    assert!(legs.iter().all(|&leg| leg >= 15), "{legs:?}");
    let headings: std::collections::BTreeSet<u16> =
        steps.iter().map(|(input, _)| input.yaw).collect();
    assert!(headings.len() > 10, "{} headings", headings.len());
    assert!(
        steps
            .iter()
            .any(|(input, _)| input.buttons == MoveInput::FORWARD)
    );
    assert!(steps.iter().any(|(input, _)| input.buttons == 0));
}

/// What a `spread` bot does while its feet are where `at` says, tick by tick.
fn spread(seed: u64, ticks: u64, at: impl Fn(u64) -> Option<BlockPos>) -> Vec<MoveInput> {
    let params = BehaviourParams::default();
    let mut behaviour = Behaviour::new(Profile::Spread, BotRng::for_bot(seed, 2), &params);
    (0..ticks)
        .map(|tick| {
            let (input, edit) = step(&mut behaviour, at(tick));
            assert!(edit.is_none());
            input
        })
        .collect()
}

/// `feet` after `blocks` along Z.
fn along(blocks: u64) -> Option<BlockPos> {
    Some(BlockPos::new(
        FEET.x,
        FEET.y,
        FEET.z + i32::try_from(blocks).unwrap(),
    ))
}

#[test]
fn a_spread_bot_that_moves_keeps_its_heading_and_jumps_every_second() {
    // As slow as may be: two blocks between two looks. And one that does not know where it is.
    for steps in [
        spread(5, 900, |tick| along(tick / 30)),
        spread(5, 900, |_| None),
    ] {
        for (tick, input) in steps.iter().enumerate() {
            assert_eq!(input.yaw, steps[0].yaw, "tick {tick}");
            let walk = MoveInput::FORWARD | MoveInput::SPRINT;
            let jump = if tick % 30 == 0 { MoveInput::JUMP } else { 0 };
            assert_eq!(input.buttons, walk | jump, "tick {tick}");
        }
    }
}

/// How far `yaw` is from `heading`, either way.
fn turned(heading: u16, yaw: u16) -> u16 {
    yaw.wrapping_sub(heading).min(heading.wrapping_sub(yaw))
}

#[test]
fn a_held_spread_bot_turns_wider_and_wider_and_jumps_again_and_again() {
    let mut widest = [0; 3];
    for seed in 0..200 {
        // Falling or rising is not going away.
        let steps = spread(seed, 420, |tick| {
            Some(BlockPos::new(3, 60 - i32::try_from(tick / 10).unwrap(), -4))
        });
        let heading = steps[0].yaw;
        let mut ways = vec![heading];
        for (tick, input) in steps.iter().enumerate() {
            if input.yaw != *ways.last().unwrap() {
                assert_eq!(tick % 60, 0, "it looks every 60 ticks");
                ways.push(input.yaw);
            }
        }
        // Looks at ticks 60 to 360, one turn each (a draw of the same heading is not a turn).
        assert!((5..=7).contains(&ways.len()), "{ways:?}");
        for (look, widest) in widest.iter_mut().enumerate() {
            *widest = turned(heading, steps[60 * (look + 1)].yaw).max(*widest);
        }
        // Held from the first look on: a new press every ten ticks.
        for (tick, input) in steps.iter().enumerate().skip(60) {
            let jumps = input.buttons & MoveInput::JUMP != 0;
            assert_eq!(jumps, tick % 10 != 0, "tick {tick}");
        }
    }
    // Over 200 bots each bound is nearly reached, and never passed.
    for (reached, bound) in widest.into_iter().zip([0x4000_u16, 0x6000, 0x8000]) {
        assert!(
            reached <= bound && reached > bound - bound / 8,
            "{widest:x?}"
        );
    }
}

#[test]
fn a_spread_bot_freed_keeps_its_new_way_and_then_turns_from_its_first_heading() {
    let mut turned_again = 0;
    for seed in 0..50 {
        // Held until tick 200, free until 800, held again.
        let steps = spread(seed, 1_000, |tick| along(tick.clamp(200, 800) / 10));
        let heading = steps[0].yaw;
        // Free since the look at tick 240 (it had come 4 blocks).
        let way = steps[240].yaw;
        assert!(steps[240..840].iter().all(|input| input.yaw == way));
        assert!(
            (241..840).all(|tick| (steps[tick].buttons & MoveInput::JUMP != 0) == (tick % 30 == 0))
        );
        // The look at tick 840 still saw it move; the one at 900 did not: a first turn again.
        assert!(turned(heading, steps[900].yaw) <= 0x4000);
        turned_again += usize::from(steps[900].yaw != way);
    }
    assert!(turned_again > 45, "{turned_again}");
}

#[test]
fn a_builder_breaks_the_block_under_its_feet_never_faster_than_its_interval() {
    let steps = run(Profile::Builder, 9, 1, 1_000);
    let edits: Vec<(usize, u32, Edit)> = steps
        .iter()
        .enumerate()
        .filter_map(|(tick, (input, edit))| {
            assert_eq!(*input, MoveInput::default());
            edit.map(|(seq, edit)| (tick, seq, edit))
        })
        .collect();
    // 1,000 ticks at one edit per 30: 33 or 34, depending on the first one's offset.
    assert!((33..=34).contains(&edits.len()), "{}", edits.len());
    for pair in edits.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, 30);
        assert_eq!(pair[1].1, pair[0].1.wrapping_add(1), "increasing sequence");
    }
    assert!(edits.iter().all(|(_, _, edit)| *edit
        == Edit::Break {
            block: BlockPos::new(3, 9, -4)
        }));
}

#[test]
fn a_builder_without_a_position_and_its_interval_floor() {
    let mut blind = Behaviour::new(Profile::Builder, BotRng::for_bot(1, 1), &every(30));
    assert!((0..200).all(|_| step(&mut blind, None).1.is_none()));
    // Asked for an edit every tick: never faster than the server's edit cooldown.
    let mut eager = Behaviour::new(Profile::Builder, BotRng::for_bot(1, 1), &every(1));
    let ticks: Vec<usize> = (0..200)
        .filter_map(|tick| step(&mut eager, Some(FEET)).1.map(|_| tick))
        .collect();
    for pair in ticks.windows(2) {
        assert_eq!(pair[1] - pair[0], EDIT_COOLDOWN_TICKS as usize);
    }
}

/// The draw goes through the list in order: a behaviour put before another one would give
/// every recorded seed other bots.
#[test]
fn the_list_only_grows_at_its_end() {
    let names = Profile::ALL.map(Profile::name);
    assert_eq!(names[..4], ["idle", "crowd", "spread", "builder"]);
    let mix = Mix::default();
    assert_eq!(
        [mix.idle, mix.crowd, mix.spread, mix.builder],
        [10, 50, 30, 10]
    );
    let played: u64 = Mix::default().total();
    assert_eq!(played, 100, "a new behaviour's default weight is 0");
}

#[test]
fn every_profile_plays_its_own_behaviour() {
    for profile in Profile::ALL {
        let behaviour = Behaviour::new(profile, BotRng::for_bot(1, 1), &every(30));
        assert_eq!(behaviour.profile(), profile);
    }
}

fn below() -> Edit {
    Edit::Break {
        block: BlockPos::new(3, 9, -4),
    }
}

fn line(text: &str) -> CommandLine {
    CommandLine::new(text).unwrap()
}

/// One tick of a behaviour that would do `play`, whatever the list holds.
fn act<T>(desk: &mut Desk, tick: u64, play: impl FnOnce(&mut Act<'_>) -> T) -> (T, Decision) {
    let mut act = Act::new(tick, desk);
    let result = play(&mut act);
    (result, act.done())
}

/// Whatever the seed and the fastest setting: a bot loads the server as a player who keeps to
/// its rules. A behaviour that asks for more fails here and not in a load test.
#[test]
fn no_behaviour_is_ever_held_back() {
    for profile in Profile::ALL {
        for seed in 0..8 {
            let mut behaviour = Behaviour::new(profile, BotRng::for_bot(seed, 5), &every(0));
            for tick in 0..5_000_i32 {
                let feet = Some(BlockPos::new(tick / 7, 60 - tick / 50, 0));
                let decision = behaviour.decide(feet, &[], &["whoami".to_owned()], Some(BLOCK));
                let answers: Vec<Answer> = decision
                    .intents
                    .iter()
                    .filter_map(|intent| match intent {
                        ClientIntent::EditRequest { seq, .. } => Some(Answer::Edit {
                            seq: *seq,
                            result: EditResult::Accepted,
                        }),
                        _ => None,
                    })
                    .collect();
                behaviour.hear(&answers);
            }
            for (kind, counts) in behaviour.counts().iter() {
                assert_eq!(counts.held_back, 0, "{profile:?}, seed {seed}: {kind:?}");
            }
        }
    }
}

#[test]
fn edits_and_commands_are_numbered_apart_and_a_held_one_takes_no_number() {
    let mut desk = Desk::default();
    let (numbers, decision) = act(&mut desk, 0, |act| {
        (
            act.edit(below()),
            act.edit(below()),
            act.command(line("spawn")),
        )
    });
    assert_eq!(numbers, (Some(1), None, Some(1)));
    assert_eq!(
        decision.intents,
        [
            ClientIntent::EditRequest {
                seq: 1,
                tick: 0,
                edit: below()
            },
            ClientIntent::Command {
                request_id: 1,
                line: line("spawn")
            },
        ]
    );
    let interval = IntentKind::EditRequest.interval_ticks();
    assert_eq!(
        act(&mut desk, interval - 1, |act| act.edit(below())).0,
        None
    );
    assert_eq!(act(&mut desk, interval, |act| act.edit(below())).0, Some(2));
    let edits = desk.counts.get(IntentKind::EditRequest);
    assert_eq!((edits.sent, edits.held_back), (2, 2));
    assert_eq!(desk.counts.get(IntentKind::Command).held_back, 0);
}

/// The general door numbers too: a behaviour cannot send a number of its own.
#[test]
fn an_edit_sent_as_any_other_action_is_numbered() {
    let mut desk = Desk::default();
    let forged = ClientIntent::EditRequest {
        seq: 900,
        tick: 0,
        edit: below(),
    };
    let (sent, decision) = act(&mut desk, 0, |act| act.send(forged));
    assert!(sent);
    assert_eq!(
        decision.intents,
        [ClientIntent::EditRequest {
            seq: 1,
            tick: 0,
            edit: below()
        }]
    );
}

#[test]
fn each_kind_has_its_own_pace() {
    let mut desk = Desk::default();
    let view = |chunks| ClientIntent::SetViewDistance { chunks };
    let far = |chunks| ClientIntent::SetFarView { chunks };
    let (sent, decision) = act(&mut desk, 0, |act| {
        [act.send(view(8)), act.send(far(64)), act.send(view(9))]
    });
    assert_eq!(sent, [true, true, false]);
    assert_eq!(decision.intents, [view(8), far(64)]);
    let interval = IntentKind::SetViewDistance.interval_ticks();
    assert!(act(&mut desk, interval, |act| act.send(view(9))).0);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "acknowledgement")]
fn a_behaviour_cannot_acknowledge() {
    act(&mut Desk::default(), 0, |act| {
        act.send(ClientIntent::ChunkAck { count: 1 })
    });
}

#[test]
fn answers_are_read_from_the_world_and_counted_by_action() {
    let messages = [
        WorldToClient::EditAck {
            seq: 1,
            result: EditResult::Accepted,
        },
        WorldToClient::EditAck {
            seq: 2,
            result: EditResult::Rejected {
                pos: FEET,
                actual: game_voxel::BlockId::AIR,
                actual_second: game_voxel::BlockId::AIR,
                actual_fluid: game_voxel::BlockId::AIR,
            },
        },
        WorldToClient::CommandReply {
            request_id: 1,
            outcome: CommandOutcome::Failed {
                failure: game_protocol::CommandFailure::UnknownCommand,
                start: 0,
                end: 1,
            },
        },
        WorldToClient::ViewDistance { chunks: 6 },
        // The world's news is nobody's answer.
        WorldToClient::ChunkUnload { pos: FEET.chunk() },
    ];
    let answers: Vec<Answer> = messages.into_iter().filter_map(Answer::of).collect();
    assert_eq!(answers.len(), 4);
    let mut behaviour = Behaviour::new(Profile::Idle, BotRng::for_bot(1, 1), &every(30));
    behaviour.hear(&answers);
    let verdicts = |kind| {
        let counts = behaviour.counts().get(kind);
        (counts.accepted, counts.rejected)
    };
    assert_eq!(verdicts(IntentKind::EditRequest), (1, 1));
    assert_eq!(verdicts(IntentKind::Command), (0, 1));
    assert_eq!(verdicts(IntentKind::SetViewDistance), (1, 0));
}

/// A requirement is looked for in the rows under this name.
#[test]
fn an_actions_name_is_the_one_written_in_the_rows() {
    for kind in IntentKind::ALL {
        assert_eq!(serde_json::to_value(kind).unwrap(), kind.name());
    }
}

fn commander(line: &str, needs: &[&str]) -> Behaviour {
    let mut params = BehaviourParams::default();
    params.commander.line = line.to_owned();
    params.commander.interval_ticks = 40;
    params.commander.needs = needs.iter().map(|&need| need.to_owned()).collect();
    Behaviour::new(Profile::Commander, BotRng::for_bot(1, 1), &params)
}

/// The commands `behaviour` sends over `ticks`, each with its tick.
fn commands(behaviour: &mut Behaviour, ticks: u64, known: &[&str]) -> Vec<(u64, String)> {
    let known: Vec<String> = known.iter().map(|&name| name.to_owned()).collect();
    let mut sent = Vec::new();
    for tick in 0..ticks {
        for intent in behaviour.decide(Some(FEET), &[], &known, None).intents {
            match intent {
                ClientIntent::Command { line, .. } => sent.push((tick, line.as_str().to_owned())),
                other => panic!("{other:?}"),
            }
        }
    }
    sent
}

#[test]
fn a_commander_runs_its_command_at_its_pace_once_it_may() {
    let mut bot = commander("dance twice", &[]);
    assert_eq!(commands(&mut bot, 200, &["whoami", "danc"]), []);
    let sent = commands(&mut bot, 400, &["whoami", "dance"]);
    assert_eq!(sent.len(), 10);
    assert!(sent.iter().all(|(_, line)| line == "dance twice"));
    assert!(sent.windows(2).all(|pair| pair[1].0 - pair[0].0 == 40));
    // It needs no right: it never asks who it is, and wants nothing.
    assert_eq!(bot.wants(), None);
}

/// There, then back, each time it has stayed long enough, and nothing before it may.
#[test]
fn a_traveller_goes_and_comes_back() {
    let mut params = BehaviourParams::default();
    params.traveller.goes = "deep now".to_owned();
    params.traveller.comes_back = "surface".to_owned();
    params.traveller.stays_ticks = 100;
    params.traveller.needs = Vec::new();
    let mut bot = Behaviour::new(Profile::Traveller, BotRng::for_bot(1, 1), &params);
    assert_eq!(commands(&mut bot, 300, &["deeper", "surface"]), []);
    let sent = commands(&mut bot, 400, &["deep", "surface"]);
    let lines: Vec<_> = sent.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["deep now", "surface", "deep now", "surface"]);
    assert!(sent.windows(2).all(|pair| pair[1].0 - pair[0].0 == 100));
}

/// So many blocks each time it is there, and none once it came back.
#[test]
fn a_traveller_digs_where_it_goes() {
    let mut params = BehaviourParams::default();
    params.traveller.goes = "whoami".to_owned();
    params.traveller.comes_back = "whoami".to_owned();
    params.traveller.stays_ticks = 400;
    params.traveller.digs = 3;
    let mut bot = Behaviour::new(Profile::Traveller, BotRng::for_bot(1, 1), &params);
    let known = ["whoami".to_owned()];
    // It goes somewhere in the first 400 ticks, and comes back as long after.
    let mut digs = || {
        let asked = (0..800).flat_map(|_| bot.decide(Some(FEET), &[], &known, None).intents);
        asked
            .filter(|intent| matches!(intent, ClientIntent::EditRequest { .. }))
            .count()
    };
    assert_eq!([digs(), digs()], [3, 3]);
}

#[test]
fn a_bot_that_needs_a_right_says_which_player_it_is() {
    let mut bot = commander("dance", &["ns.dance"]);
    let asked = commands(&mut bot, 61, &["whoami"]);
    assert_eq!(asked, [(0, "whoami".to_owned()), (60, "whoami".to_owned())]);
    let reply = |args: &[&str]| Answer::Command {
        request_id: 1,
        outcome: CommandOutcome::Done(game_protocol::ReplyText::new("mossholm.whoami", args)),
    };
    // Its player does not exist yet.
    bot.hear(&[reply(&["player", ""])]);
    assert_eq!(bot.wants(), None);
    bot.hear(&[reply(&["player", "12"])]);
    assert_eq!(bot.wants(), Some((12, ["ns.dance".to_owned()].as_slice())));
    assert_eq!(commands(&mut bot, 200, &["whoami"]), [], "asks no more");
}

/// What a `settler` asks for while its feet are where `at` says, with the tick of each edit.
fn settler(seed: u64, ticks: u64, at: impl Fn(u64) -> BlockPos) -> Vec<(u64, BlockPos, Edit)> {
    let mut params = BehaviourParams::default();
    params.settler.interval_ticks = 60;
    let mut bot = Behaviour::new(Profile::Settler, BotRng::for_bot(seed, 3), &params);
    assert!(bot.places());
    (0..ticks)
        .filter_map(|tick| {
            let (_, edit) = step(&mut bot, Some(at(tick)));
            edit.map(|(_, edit)| (tick, at(tick), edit))
        })
        .collect()
}

/// On its way it places a block where it stood, on the ground, out of its body and within reach:
/// never at the height of a jump, where nothing would be under it.
#[test]
fn a_settler_on_its_way_places_blocks_where_it_stood() {
    // A block every six ticks, a jump every 30: 8 ticks one block higher.
    let walking = |tick: u64| {
        let up = i32::from((5..13).contains(&(tick % 30)));
        BlockPos::new(
            FEET.x + i32::try_from(tick / 6).unwrap(),
            FEET.y + up,
            FEET.z,
        )
    };
    let edits = settler(1, 3_000, walking);
    assert!((45..=50).contains(&edits.len()), "{} edits", edits.len());
    for (tick, feet, edit) in &edits {
        let Edit::Place {
            against,
            face,
            block,
            ..
        } = edit
        else {
            panic!("tick {tick}: {edit:?}");
        };
        assert_eq!((*face, *block), (game_voxel::Face::PosY, BLOCK));
        assert_eq!(against.y, FEET.y - 1, "tick {tick}");
        assert!((2..=4).contains(&(feet.x - against.x)), "tick {tick}");
        assert_eq!(against.z, FEET.z);
    }
    assert!(edits.windows(2).all(|pair| pair[1].0 - pair[0].0 >= 60));
}

/// Held, it breaks what is ahead, at its feet then at its head, on the sides it walks towards.
#[test]
fn a_held_settler_breaks_what_is_ahead_of_it() {
    for seed in 0..16 {
        let edits = settler(seed, 400, |_| FEET);
        assert!(edits.len() > 20, "{} edits", edits.len());
        assert!(edits.windows(2).all(|pair| pair[1].0 - pair[0].0 >= 10));
        for (index, (tick, _, edit)) in edits.iter().enumerate() {
            let Edit::Break { block } = edit else {
                panic!("tick {tick}: {edit:?}");
            };
            let (x, z) = (block.x - FEET.x, block.z - FEET.z);
            assert_eq!(x.abs() + z.abs(), 1, "beside it: tick {tick}");
            assert_eq!(block.y - FEET.y, i32::try_from(index % 2).unwrap());
        }
    }
}

/// It breaks where it walks: the side nearest to its way first, then the other one it goes
/// towards, never one behind it.
#[test]
fn a_settler_breaks_on_the_sides_it_walks_to() {
    let params = BehaviourParams::default();
    for seed in 0..32 {
        let mut bot = Behaviour::new(Profile::Settler, BotRng::for_bot(seed, 3), &params);
        let mut breaks = 0;
        for _ in 0..200 {
            let (input, edit) = step(&mut bot, Some(FEET));
            let Some((_, Edit::Break { block })) = edit else {
                continue;
            };
            // `MoveInput::yaw`: 0 faces −Z, a quarter turn faces −X.
            let turn = f64::from(input.yaw) / 65_536.0 * std::f64::consts::TAU;
            let (x, z) = (-turn.sin(), -turn.cos());
            let along = x * f64::from(block.x - FEET.x) + z * f64::from(block.z - FEET.z);
            let least = if breaks < 2 {
                std::f64::consts::FRAC_1_SQRT_2
            } else {
                0.0
            };
            assert!(along >= least - 1e-9, "seed {seed}, {breaks}: {along}");
            breaks += 1;
            if breaks == 4 {
                break;
            }
        }
        assert_eq!(breaks, 4, "seed {seed}: it is held");
    }
}

/// It places only what a player's hand could: not in a corner too far from its eye, nor above it
/// once it fell from a ledge.
#[test]
fn a_settler_places_nothing_out_of_its_hand() {
    use game_sim::BodyMotion;
    use game_voxel::SUB_BLOCK_UNITS;

    let diagonal = |tick: u64| {
        let steps = i32::try_from(tick / 9).unwrap();
        let up = i32::from((5..13).contains(&(tick % 30)));
        BlockPos::new(FEET.x + steps, FEET.y + up, FEET.z + steps)
    };
    let edits = settler(1, 3_000, diagonal);
    assert!(edits.len() > 20, "{} edits", edits.len());
    for (tick, feet, edit) in &edits {
        let Edit::Place { against, .. } = edit else {
            panic!("tick {tick}: {edit:?}");
        };
        // At worst its feet are at the far edge of their block, and nearly a block above its floor.
        let units = |blocks: i32| i64::from(blocks) * i64::from(SUB_BLOCK_UNITS);
        let up = units(feet.y + 1 - (against.y + 1)) + i64::from(BodyMotion::DEFAULT.eyes);
        let (x, z) = (units(feet.x - against.x), units(feet.z - against.z));
        let reach = i64::from(BodyMotion::DEFAULT.reach);
        // A jump's top is a quarter of a block above a block's floor, not a whole one.
        let up = if feet.y > FEET.y {
            up - units(3) / 4
        } else {
            up
        };
        assert!(x * x + z * z + up * up <= reach * reach, "tick {tick}");
    }

    // A ledge every 40 blocks: two blocks down, just after it stood on the upper level.
    let ledges = |tick: u64| {
        let x = i32::try_from(tick / 6).unwrap();
        BlockPos::new(FEET.x + x, FEET.y - 2 * (x / 3), FEET.z)
    };
    assert_eq!(settler(1, 1_000, ledges), [], "always two blocks lower");
}

/// A script of these steps, whose blocks the server's content has.
fn script(first: &[Step], then: &[Step]) -> Behaviour {
    let params = BehaviourParams {
        script: ScriptParams {
            interval_ticks: 10,
            first: first.to_vec(),
            then: then.to_vec(),
        },
        ..BehaviourParams::default()
    };
    let mut behaviour = Behaviour::new(Profile::Script, BotRng::for_bot(1, 1), &params);
    assert!(behaviour.reads_content() && !behaviour.places());
    behaviour.named.insert("ns:loose".to_owned(), BLOCK);
    behaviour
}

fn placed(at: [i32; 3]) -> Step {
    Step::Place {
        block: "ns:loose".to_owned(),
        at,
        turn: 1,
    }
}

#[test]
fn a_script_does_its_first_steps_once_then_the_others_again_and_again() {
    let mut bot = script(
        &[Step::Break([0, -1, 0])],
        &[placed([1, -1, 0]), Step::Wait(40), Step::Break([1, -1, 0])],
    );
    let mut edits = Vec::new();
    for tick in 0..260_u64 {
        // It lands, then falls in what it digs: its cells stay counted from where it landed.
        let y = match tick {
            0..=20 => 12,
            21..=60 => 10,
            _ => 9,
        };
        let (input, edit) = step(&mut bot, Some(BlockPos::new(3, y, -4)));
        assert_eq!(input, MoveInput::default(), "it stands still");
        edits.extend(edit.map(|(_, edit)| (tick, edit)));
    }
    let broken = |x, y| Edit::Break {
        block: BlockPos::new(x, y, -4),
    };
    let put = Edit::Place {
        against: BlockPos::new(4, 8, -4),
        face: Face::PosY,
        block: BLOCK,
        aim: PlaceAim {
            yaw: 0x4000,
            ..PlaceAim::at_face_centre(Face::PosY)
        },
    };
    let (ticks, edits): (Vec<u64>, Vec<Edit>) = edits.into_iter().unzip();
    assert_eq!(
        edits[..5],
        [broken(3, 9), put, broken(4, 9), put, broken(4, 9)]
    );
    // Settled at 21, still for 30 ticks, then its own delay in one interval.
    assert!((51..61).contains(&ticks[0]), "{ticks:?}");
    let gaps: Vec<u64> = ticks.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(gaps[..4], [10, 50, 10, 50]);
}

#[test]
fn a_script_goes_on_without_a_block_the_content_lacks() {
    let unknown = Step::Place {
        block: "ns:absent".to_owned(),
        at: [1, 0, 0],
        turn: 0,
    };
    let mut bot = script(&[unknown, Step::Break([0, -1, 0])], &[]);
    let edits: Vec<Edit> = (0..200)
        .filter_map(|_| step(&mut bot, Some(FEET)).1)
        .map(|(_, edit)| edit)
        .collect();
    assert_eq!(edits, [below()], "once, and nothing after its last step");
}

/// Placing asks for the item: a full stack of each block it names and of the one it was given, each once, at the
/// server's pace.
#[test]
fn a_bot_takes_each_block_it_places_once() {
    let items = game_content::test_support::shipped().items;
    let registry = game_content::test_support::shipped_registry();
    let place = |block: &str| Step::Place {
        block: format!("mossholm_survival:{block}"),
        at: [1, 0, 0],
        turn: 0,
    };
    let mut bot = script(&[place("sand"), place("dirt"), place("sand")], &[]);
    bot.learn(&registry);
    let chosen = registry.id_of("mossholm_survival:stone");
    bot.stock_up(&registry, &items, chosen);
    let mut taken = Vec::new();
    for tick in 0..100_u64 {
        for intent in bot.decide(None, &[], &[], None).intents {
            let ClientIntent::Slot(SlotAction::Take {
                item, count, to, ..
            }) = intent
            else {
                panic!("{intent:?}");
            };
            let kind = items.get(item).unwrap();
            assert_eq!((count.get(), to), (kind.max_stack, None));
            taken.push((tick, kind.places.clone().unwrap()));
        }
    }
    let pace = IntentKind::SlotAction.interval_ticks();
    let expected = [(0, "stone"), (pace, "sand"), (2 * pace, "dirt")]
        .map(|(tick, block)| (tick, format!("mossholm_survival:{block}")));
    assert_eq!(taken, expected);
    assert_eq!(bot.counts().get(IntentKind::SlotAction).held_back, 0);
}
