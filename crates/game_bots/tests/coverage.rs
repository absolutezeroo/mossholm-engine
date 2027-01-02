//! Every action of the protocol is played by some bot (its behaviour or its session), or its absence is explained here (step
//! B8 of `docs/specs/ai-control-and-bots.md`): a feature that no bot plays is a cost that no
//! load test measures.
//!
//! An action added to the protocol does not compile here until it has a line in [`actions`];
//! the test then asks for a behaviour that sends it, or for an excuse. An excuse that is no
//! longer true fails too.

use std::collections::BTreeSet;

use game_bots::behaviour::{Behaviour, BehaviourParams, BotRng, Profile};
use game_bots::session::{LookParams, Session, SessionParams};
use game_protocol::{ClientIntent, Edit};
use game_voxel::{BlockId, BlockPos};

/// Makes the list of the actions and the name of one from the same lines.
macro_rules! actions {
    ($($name:literal = $action:pat,)+) => {
        const ACTIONS: &[&str] = &[$($name),+];

        fn name_of(intent: &ClientIntent) -> &'static str {
            match intent {
                $($action => $name,)+
            }
        }
    };
}

actions! {
    "break" = ClientIntent::EditRequest { edit: Edit::Break { .. }, .. },
    "place" = ClientIntent::EditRequest { edit: Edit::Place { .. }, .. },
    "break part" = ClientIntent::EditRequest { edit: Edit::BreakPart { .. }, .. },
    "interact" = ClientIntent::EditRequest { edit: Edit::Interact { .. }, .. },
    "scoop" = ClientIntent::EditRequest { edit: Edit::Scoop { .. }, .. },
    "pour" = ClientIntent::EditRequest { edit: Edit::Pour { .. }, .. },
    "chunk ack" = ClientIntent::ChunkAck { .. },
    "view distance" = ClientIntent::SetViewDistance { .. },
    "command" = ClientIntent::Command { .. },
    "appearance" = ClientIntent::SetAppearance(_),
    "far view" = ClientIntent::SetFarView { .. },
    "tile ack" = ClientIntent::TileAck { .. },
    "mine" = ClientIntent::Mine { .. },
    "slot action" = ClientIntent::Slot(_),
    "open inventory" = ClientIntent::OpenInventory,
    "screen action" = ClientIntent::ScreenAction { .. },
    "close screen" = ClientIntent::CloseScreen { .. },
    "stop mining" = ClientIntent::StopMining { .. },
    "hold" = ClientIntent::Hold { .. },
    "emote" = ClientIntent::Emote { .. },
    "come back" = ClientIntent::ComeBack,
    "consume" = ClientIntent::Consume { .. },
    "let go" = ClientIntent::LetGo { .. },
    "use item" = ClientIntent::UseItem { .. },
    "use on" = ClientIntent::UseOn { .. },
    "strike" = ClientIntent::Strike { .. },
    "screen input" = ClientIntent::ScreenInput { .. },
    "screen confirm" = ClientIntent::ScreenConfirm { .. },
    "realm entered" = ClientIntent::RealmEntered { .. },
}

/// Actions that no behaviour sends, and why that is right for now.
const EXCUSED: &[(&str, &str)] = &[
    (
        "strike",
        "a bot holds nothing but blocks, which strike nobody, until it is given a weapon and someone to strike",
    ),
    (
        "use item",
        "what it costs is what a mod's script does of it, and the bots' content has none",
    ),
    ("use on", "names a creature it sees: a bot follows none"),
    (
        "chunk ack",
        "the bot's own (`bot.rs`); `tests/one_bot.rs` counts them",
    ),
    (
        "tile ack",
        "the bot's own (`bot.rs`); `tests/session.rs` counts them",
    ),
    (
        "realm entered",
        "the bot's own answer (`bot.rs`) to a server that puts it in another realm",
    ),
    (
        "break part",
        "needs a cell of two halves: a bot holds no world",
    ),
    ("interact", "names the state it sees: a bot holds no world"),
    ("scoop", "names the fluid it sees: a bot holds no world"),
    ("pour", "a bot holds nothing but blocks"),
    (
        "mine",
        "needs the block's time: a bot holds no world, the load test's server asks for none",
    ),
    (
        "open inventory",
        "the server opens no screen yet (step I3d)",
    ),
    ("screen action", "the server opens no screen yet (step I3d)"),
    ("close screen", "the server opens no screen yet (step I3d)"),
    (
        "screen input",
        "no script of the bots' content opens a screen that asks for one",
    ),
    (
        "screen confirm",
        "no script of the bots' content opens a screen that has one",
    ),
    ("stop mining", "comes after a \"mine\""),
    (
        "hold",
        "a bot draws nothing, so it says of no hand what it shows",
    ),
    (
        "emote",
        "a pack's, and a bot reads no pack; it costs what a look does, which bots send",
    ),
    (
        "come back",
        "a dead player's, once: the load test's server has no gauge that kills",
    ),
    ("consume", "a bot holds nothing but blocks"),
    (
        "let go",
        "a bot holds nothing but blocks, which are not drawn",
    ),
];

/// What the bots send in a few minutes, whatever the server answers.
fn played() -> BTreeSet<&'static str> {
    let params = BehaviourParams::default();
    let commands = [params.commander.line.clone()];
    let session = Session::new(
        &SessionParams {
            view_distance: 8,
            far_view: 64,
            looks: vec![LookParams {
                shape: "slim".to_owned(),
                ..LookParams::default()
            }],
        },
        0,
    );
    let mut played: BTreeSet<_> = (session.on_connection.iter())
        .chain(&session.in_game)
        .map(name_of)
        .collect();
    let shipped = game_content::test_support::shipped();
    let registry = game_content::test_support::shipped_registry();
    let block = registry.id_of("mossholm_survival:stone");
    for profile in Profile::ALL {
        let mut behaviour = Behaviour::new(profile, BotRng::for_bot(1, 1), &params);
        if behaviour.places() {
            behaviour.stock_up(&registry, &shipped.items, block);
        }
        for tick in 0..5_000_i32 {
            // On its way, then held by something.
            let feet = Some(BlockPos::new(tick.min(2_500) / 6, 9, 0));
            let decision = behaviour.decide(feet, &[], &commands, Some(BlockId(1)));
            played.extend(decision.intents.iter().map(name_of));
        }
    }
    played
}

#[test]
fn every_action_is_played_or_excused() {
    let played = played();
    let excused: BTreeSet<&str> = EXCUSED.iter().map(|&(action, _)| action).collect();
    for &action in ACTIONS {
        assert!(
            played.contains(action) || excused.contains(action),
            "no bot plays \"{action}\": give it a behaviour, or say why not in EXCUSED"
        );
    }
    for (action, why) in EXCUSED {
        assert!(ACTIONS.contains(action), "no such action: \"{action}\"");
        assert!(
            !played.contains(action),
            "a bot plays \"{action}\": it needs no excuse (\"{why}\")"
        );
    }
}
