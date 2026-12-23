//! Locks what every bot of a run decides (step B1 of `docs/specs/ai-control-and-bots.md`): a
//! load test compares with an earlier one only if the same seed still gives the same bots.
//!
//! A bot's decisions depend on the number and the order of its random draws: the profile's draw
//! from the mix comes first, then the constructor's (for every profile, used or not), then the
//! behaviour's. So the test goes through [`BotsConfig::bot`], as the runner does, and not
//! through a behaviour alone.
//!
//! A difference means that new load tests no longer compare with the recorded ones. If that is
//! wanted, copy the file the failure names over `tests/golden/decisions.txt` and say so in the
//! commit.

#![expect(
    clippy::expect_used,
    reason = "test helpers: a failure is the test's failure"
)]

use std::fmt::Write as _;
use std::path::Path;

use game_bots::behaviour::{Behaviour, BehaviourParams, BotRng, Decision, Profile};
use game_bots::config::{BotsConfig, CommandLine};
use game_protocol::ClientIntent;
use game_voxel::{BlockId, BlockPos};

const GOLDEN: &str = include_str!("golden/decisions.txt");

/// The mix is written here, so that a new default does not hide a changed draw.
const CONFIG: &str = "(seed: 1, bots: 400, mix: (idle: 10, crowd: 50, spread: 30, builder: 10), \
     edit_interval_ticks: 30)";
/// The behaviours of that mix. One added since weighs 0 there: it changes nothing here.
const PLAYED: [Profile; 4] = [
    Profile::Idle,
    Profile::Crowd,
    Profile::Spread,
    Profile::Builder,
];
/// Bots whose profile is listed.
const LISTED: u32 = 400;
/// Bots whose decisions are hashed, over [`HASHED_TICKS`].
const HASHED: u32 = 64;
const HASHED_TICKS: u64 = 3_000;
/// Ticks written in full for the first bot of each profile: what a reader compares.
const SHOWN_TICKS: u64 = 400;
/// The bot does not know its position before this tick (a builder must wait for it).
const POSITION_FROM: u64 = 40;

/// Where the bot stands at `tick`: it moves, so an edit that ignores its position shows.
fn feet(tick: u64) -> Option<BlockPos> {
    let moved = i32::try_from(tick / 100).expect("a short run");
    (tick >= POSITION_FROM).then(|| BlockPos::new(3 + moved, 10 - moved, -4))
}

fn behaviour(config: &BotsConfig, index: u32) -> Behaviour {
    let (rng, profile) = config.bot(index);
    Behaviour::new(profile, rng, &config.behaviours.value)
}

/// One tick's decision, field by field: a field added to the input later does not change it.
fn line(Decision { input, intents }: Decision) -> String {
    let mut line = format!(
        "yaw {} buttons {:#04x} fly {} modes {}",
        input.yaw, input.buttons, input.fly_speed, input.modes
    );
    for intent in intents {
        match intent {
            ClientIntent::EditRequest { seq, edit, .. } => {
                write!(line, " edit {seq} {edit:?}").expect("writing to a string");
            }
            other => write!(line, " {other:?}").expect("writing to a string"),
        }
    }
    line
}

/// FNV-1a, written out: a hash that no toolchain update changes.
fn fnv(hash: u64, text: &str) -> u64 {
    text.bytes().fold(hash, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn decisions(config: &BotsConfig) -> String {
    let mut text = String::from("# profiles, bot by bot\n");
    for index in 0..LISTED {
        let separator = if (index + 1).is_multiple_of(10) {
            "\n"
        } else {
            " "
        };
        write!(text, "{:?}{separator}", config.bot(index).1).expect("writing to a string");
    }

    for profile in PLAYED {
        let index = (0..LISTED)
            .find(|&index| config.bot(index).1 == profile)
            .expect("every profile is played");
        writeln!(
            text,
            "\n# {profile:?}: bot {index}, tick by tick (runs of one decision)"
        )
        .expect("writing to a string");
        let mut bot = behaviour(config, index);
        let mut last = String::new();
        for tick in 0..SHOWN_TICKS {
            let now = line(bot.decide(feet(tick), &[], &[], None));
            if now != last {
                writeln!(text, "{tick}: {now}").expect("writing to a string");
                last = now;
            }
        }
    }

    writeln!(text, "\n# hash of {HASHED_TICKS} ticks, bot by bot").expect("writing to a string");
    for index in 0..HASHED {
        let mut bot = behaviour(config, index);
        let hash = (0..HASHED_TICKS).fold(0xcbf2_9ce4_8422_2325, |hash, tick| {
            fnv(
                fnv(hash, &line(bot.decide(feet(tick), &[], &[], None))),
                "\n",
            )
        });
        writeln!(text, "{index} {hash:016x}").expect("writing to a string");
    }

    settlers(&mut text);
    text
}

/// The settlers, apart: they are in no mix above, where one more profile would move every draw.
/// They walk, then something holds them, in turn: both of what they do shows.
fn settlers(text: &mut String) {
    let params = BehaviourParams::default();
    let feet = |tick: u64| {
        let (round, tick) = (tick / 500, tick % 500);
        let blocks = i32::try_from(round * 50 + tick.min(300) / 6).expect("a short run");
        let up = i32::from(tick < 300 && (5..13).contains(&(tick % 30)));
        Some(BlockPos::new(blocks, 10 + up, -4))
    };
    let block = Some(BlockId(7));
    writeln!(text, "\n# Settler: bot 0's edits").expect("writing to a string");
    let mut bot = Behaviour::new(Profile::Settler, BotRng::for_bot(1, 0), &params);
    for tick in 0..1_000 {
        let decision = bot.decide(feet(tick), &[], &[], block);
        if !decision.intents.is_empty() {
            writeln!(text, "{tick}: {}", line(decision)).expect("writing to a string");
        }
    }
    writeln!(
        text,
        "\n# Settler: hash of {HASHED_TICKS} ticks, bot by bot"
    )
    .expect("writing to a string");
    for index in 0..8 {
        let mut bot = Behaviour::new(Profile::Settler, BotRng::for_bot(1, index), &params);
        let hash = (0..HASHED_TICKS).fold(0xcbf2_9ce4_8422_2325, |hash, tick| {
            let decision = line(bot.decide(feet(tick), &[], &[], block));
            fnv(fnv(hash, &decision), "\n")
        });
        writeln!(text, "{index} {hash:016x}").expect("writing to a string");
    }
}

#[test]
fn a_seed_gives_the_bots_it_always_gave() {
    let config = BotsConfig::load(Some(("bots.ron", CONFIG)), &CommandLine::default())
        .expect("a valid configuration");
    let actual = decisions(&config);
    let golden = GOLDEN.replace("\r\n", "\n");
    if actual == golden {
        return;
    }
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("decisions.txt");
    std::fs::write(&path, &actual).expect("the test folder is writable");
    let first = actual
        .lines()
        .zip(golden.lines())
        .position(|(actual, golden)| actual != golden)
        .unwrap_or_else(|| actual.lines().count().min(golden.lines().count()));
    panic!(
        "the bots decide otherwise from line {}: {:?}, was {:?}. New load tests would not \
         compare with the recorded ones. What they decide now: {}",
        first + 1,
        actual.lines().nth(first).unwrap_or("(end)"),
        golden.lines().nth(first).unwrap_or("(end)"),
        path.display()
    );
}
