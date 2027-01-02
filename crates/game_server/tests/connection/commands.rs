//! Commands: answers in order, the names a client may run, the rate limit.

use game_net::IntentChannel;
use game_protocol::{ClientIntent, WorldToClient};
use game_server::ServerRights;
use lightyear::prelude::MessageSender;

use crate::support::{Handshake, Net, NetOptions, Received, session_player};

/// Client: sends the command `line` as request `request_id`.
pub(crate) fn send_command(net: &mut Net, request_id: u32, line: &str) {
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::Command {
            request_id,
            line: game_protocol::CommandLine::new(line).unwrap(),
        });
}

/// Client: the command replies received so far, in order.
pub(crate) fn command_replies(net: &Net) -> Vec<(u32, game_protocol::CommandOutcome)> {
    net.client
        .world()
        .resource::<Received>()
        .messages
        .iter()
        .filter_map(|message| match message {
            WorldToClient::CommandReply {
                request_id,
                outcome,
            } => Some((*request_id, outcome.clone())),
            _ => None,
        })
        .collect()
}

/// Over the real link: a player's commands are parsed, checked against its rights
/// (a development client has the default role) and answered in order; an unknown one names
/// its span.
#[test]
fn a_players_commands_are_answered_in_order_with_its_rights() {
    use game_protocol::{CommandFailure, CommandOutcome, ReplyText};

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let (session, _) = session_player(&mut net).unwrap();
    send_command(&mut net, 1, "help");
    send_command(&mut net, 2, "whoami");
    send_command(&mut net, 3, "fly up");
    net.step_until(|net| command_replies(net).len() >= 3);
    let player = session.player.get().to_string();
    assert_eq!(
        command_replies(&net),
        [
            (
                1,
                CommandOutcome::Done(ReplyText::new(
                    "mossholm.help.list",
                    &["apart, held, help, whoami"]
                ))
            ),
            (
                2,
                CommandOutcome::Done(ReplyText::new("mossholm.whoami", &["player", &player]))
            ),
            (
                3,
                CommandOutcome::Failed {
                    failure: CommandFailure::UnknownCommand,
                    start: 0,
                    end: 3
                }
            ),
        ]
    );
}

/// Client: every command-name list received so far, each one assembled from its parts.
fn command_name_lists(net: &Net) -> Vec<Vec<String>> {
    let mut lists: Vec<Vec<String>> = Vec::new();
    for message in &net.client.world().resource::<Received>().messages {
        if let WorldToClient::CommandNames { first, names } = message {
            if *first || lists.is_empty() {
                lists.push(Vec::new());
            }
            if let Some(list) = lists.last_mut() {
                list.extend(names.as_slice().iter().map(|name| name.as_str().to_owned()));
            }
        }
    }
    lists
}

/// ADR 0031, completion's first phase: the client gets the names its player may
/// run when it spawns, and a new list when its rights change what it may run; rights that
/// change nothing it may run send nothing.
#[test]
fn a_client_learns_the_commands_it_may_run_and_their_changes() {
    use game_server::Rights;

    let mut net = Net::new();
    net.step_until(|net| !command_name_lists(net).is_empty());
    assert_eq!(
        command_name_lists(&net),
        [vec!["apart", "held", "help", "whoami"]]
    );
    // The same rights inserted again: the same names, nothing sent.
    let rights = net.server.world().get::<Rights>(net.link).unwrap().clone();
    net.server.world_mut().entity_mut(net.link).insert(rights);
    net.steps(10);
    assert_eq!(command_name_lists(&net).len(), 1);
    // The owner's rights (in a world without cheats: no /noclip): every other command too.
    let owner = net
        .server
        .world()
        .resource::<ServerRights>()
        .rights_of(game_persistence::IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    net.step_until(|net| command_name_lists(net).len() == 2);
    let names = command_name_lists(&net).pop().unwrap();
    assert_eq!(
        names,
        [
            "apart", "danger", "grant", "help", "particle", "pvp", "remember", "revoke", "role",
            "scripts", "sound", "vitals", "whoami", "why"
        ],
        "sorted, no cheat command where cheats are forbidden"
    );
}

/// At most four lines read per frame (the rest dropped unanswered), and past the
/// bucket the rest of a burst is answered `RateLimited`, never run. The link's bucket is set
/// to two tokens refilled every 600 ticks, so no refill happens while the test runs.
#[test]
fn a_burst_of_commands_is_rate_limited() {
    use game_protocol::{CommandFailure, CommandOutcome};
    use game_server::{CommandLimiter, CommandLimits};

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let now = *net.server.world().resource::<game_sim::Tick>();
    let limits = CommandLimits {
        max_bytes: 256,
        burst: 2,
        refill_ticks: 600,
        silence_after: 20,
    };
    net.server
        .world_mut()
        .entity_mut(net.link)
        .insert(CommandLimiter::new(now, &limits));
    // Six in one frame (one packet, delivered whole by the in-memory link): four read (two
    // run, two over the bucket), two dropped unanswered.
    for id in 0..6 {
        send_command(&mut net, id, "whoami");
    }
    net.step_until(|net| command_replies(net).len() >= 4);
    net.steps(5);
    let replies = command_replies(&net);
    assert_eq!(
        replies.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [0, 1, 2, 3],
        "four read, two dropped"
    );
    let limited: Vec<u32> = replies
        .iter()
        .filter(|(_, outcome)| {
            matches!(
                outcome,
                CommandOutcome::Failed {
                    failure: CommandFailure::RateLimited,
                    ..
                }
            )
        })
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(limited, [2, 3]);
    let limiter = net.server.world().get::<CommandLimiter>(net.link).unwrap();
    assert_eq!((limiter.limited, limiter.dropped), (2, 2));
}

/// A link cut off for confirming nothing, and refused: its command lines are read and dropped,
/// neither run nor answered. Failed before: the command ran, and its reply was one more message for
/// lightyear to hold.
#[test]
fn a_command_of_a_link_cut_off_is_neither_run_nor_answered() {
    use bevy::prelude::{In, ResMut, Resource};
    use game_protocol::ReplyText;
    use game_server::{
        AppCommandExt, BASIC, CommandCall, CommandLimiter, CommandResult, CommandSpec,
    };

    #[derive(Resource, Default)]
    struct Runs(u32);
    fn count(In(_): In<CommandCall>, mut runs: ResMut<'_, Runs>) -> CommandResult {
        runs.0 += 1;
        Ok(ReplyText::new("mossholm.test", &[]))
    }

    let mut net = Net::with(NetOptions::near());
    net.server.init_resource::<Runs>().add_command(
        CommandSpec {
            name: "count".to_owned(),
            description: "Counts its runs".to_owned(),
            capability: BASIC.to_owned(),
            args: Vec::new(),
        },
        count,
    );
    net.step_until(|net| session_player(net).is_some());
    let runs = |net: &Net| net.server.world().resource::<Runs>().0;
    let dropped = |net: &Net| {
        let limiter = net.server.world().get::<CommandLimiter>(net.link);
        limiter.unwrap().dropped
    };
    send_command(&mut net, 1, "count");
    net.step_until(|net| command_replies(net).len() == 1);
    assert_eq!((runs(&net), dropped(&net)), (1, 0));

    net.cut_off();
    send_command(&mut net, 2, "count");
    net.steps(20);
    assert_eq!(runs(&net), 1);
    assert_eq!(command_replies(&net).len(), 1, "not answered");
}

/// A link without a player (here still in the pre-game, never `Ready`)
/// gets no answer to a command: nothing runs before its player exists.
#[test]
fn a_link_without_a_player_gets_no_command_answer() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    net.steps(10);
    send_command(&mut net, 1, "help");
    net.steps(30);
    assert!(command_replies(&net).is_empty());
}

// The far view (ADR 0046): the server streams surface tiles to the clients
// that ask, after their chunks, and sends a newer revision when an edit changes one.
