//! The operator console: the bounded line reader on in-memory input (never a real stdin), and
//! its lines run headless through the dispatcher as the owner, injected through the channel.

use std::io::{BufReader, Cursor, Read};
use std::sync::{Arc, Mutex};

use async_channel::Sender;
use game_persistence::{
    IdentityKey, PermissionActor, PermissionChange, PlayerSession, StoredGrants,
};
use game_protocol::PlayerId;
use game_sim::Tick;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::*;
use crate::commands::{CommandLimiter, CommandLimits, dispatch_commands, plugin};
use crate::rights::{Rights, StoredRights};
use crate::roles::{ADMIN, MODERATOR};
use crate::schedule::Stopping;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

// --- The reader ---

fn read_all(input: impl Read, capacity: usize, max_bytes: usize) -> Vec<ReadLine> {
    let mut reader = BufReader::with_capacity(capacity, input);
    let mut kept = Vec::new();
    let mut lines = Vec::new();
    loop {
        let line = read_line_bounded(&mut reader, max_bytes, &mut kept).unwrap();
        if line == ReadLine::End {
            return lines;
        }
        lines.push(line);
    }
}

fn line(text: &str) -> ReadLine {
    ReadLine::Line(text.to_owned())
}

/// A line past the bound is refused with its length, and the next line reads normally.
#[test]
fn a_long_line_is_refused_and_the_next_one_reads() {
    let input = format!("{}\nhelp\n", "a".repeat(100_000));
    assert_eq!(
        read_all(Cursor::new(input), 8, 16),
        [ReadLine::TooLong { bytes: 100_000 }, line("help")]
    );
}

/// A giant line without any newline is read through, never kept: the buffer stays at the
/// bound (it would hold the whole line if the reader appended everything).
#[test]
fn a_giant_line_without_a_newline_grows_nothing() {
    let mut reader = BufReader::with_capacity(64, std::io::repeat(b'a').take(10_000_000));
    let mut kept = Vec::new();
    assert_eq!(
        read_line_bounded(&mut reader, 16, &mut kept).unwrap(),
        ReadLine::TooLong { bytes: 10_000_000 }
    );
    assert!(kept.len() <= 17, "kept {} bytes", kept.len());
    assert!(kept.capacity() < 1_024, "grew to {}", kept.capacity());
    assert_eq!(
        read_line_bounded(&mut reader, 16, &mut kept).unwrap(),
        ReadLine::End
    );
}

/// `\r\n` ends a line as `\n` does and is not counted; a line of exactly the bound fits; the
/// last line may lack its newline; the end of input is `End`, at once on an empty input.
#[test]
fn crlf_ends_a_line_and_the_bound_excludes_it() {
    let input = format!(
        "abc\r\n{}\r\n{}\r\n\r\nlast",
        "x".repeat(16),
        "y".repeat(17)
    );
    assert_eq!(
        read_all(Cursor::new(input), 4, 16),
        [
            line("abc"),
            line(&"x".repeat(16)),
            ReadLine::TooLong { bytes: 17 },
            line(""),
            line("last"),
        ]
    );
    assert!(read_all(Cursor::new(""), 4, 16).is_empty());
}

#[test]
fn a_line_that_is_not_utf8_is_refused() {
    assert_eq!(
        read_all(Cursor::new(vec![b'o', 0xff, b'\n', b'k', b'\n']), 4, 16),
        [ReadLine::NotUtf8, line("k")]
    );
}

#[test]
fn the_slash_is_optional_and_blank_lines_are_nothing() {
    assert_eq!(console_line("/help"), Some("help"));
    assert_eq!(console_line("  help  "), Some("help"));
    assert_eq!(console_line("//x"), Some("/x"));
    assert_eq!(console_line("/"), None);
    assert_eq!(console_line("  "), None);
}

fn drain(lines: &async_channel::Receiver<ConsoleInput>) -> Vec<ConsoleInput> {
    std::iter::from_fn(|| lines.try_recv().ok()).collect()
}

/// The reader thread's body: commands without their `/`, blank lines skipped, refusals
/// passed on, and it returns at the end of input.
#[test]
fn the_reader_hands_over_lines_and_ends_with_its_input() {
    let (sender, receiver) = console_channel();
    let input = format!("/help\n\n   \r\nwhoami\r\n/\n{}\n", "z".repeat(40));
    read_console(&mut BufReader::new(Cursor::new(input)), 32, &sender);
    assert_eq!(
        drain(&receiver),
        [
            ConsoleInput::Line("help".to_owned()),
            ConsoleInput::Line("whoami".to_owned()),
            ConsoleInput::TooLong { bytes: 40 },
        ]
    );
}

/// An input that never ends: `help` lines for ever.
struct Endless;

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        for (i, byte) in buf.iter_mut().enumerate() {
            *byte = b"help\n"[i % 5];
        }
        Ok(buf.len())
    }
}

/// Once the server is gone (the receiver dropped with the app), the reader stops at its next
/// line, whatever its input still holds.
#[test]
fn the_reader_stops_once_the_server_is_gone() {
    let (sender, receiver) = console_channel();
    drop(receiver);
    read_console(&mut BufReader::new(Endless), 32, &sender);
}

// --- The tick side ---

/// What the console printed.
#[derive(Clone, Default)]
struct Printed(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Printed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Printed {
    fn lines(&self) -> Vec<String> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

/// A server app with an operator console: what it prints, and the sender standing for stdin.
fn app() -> (App, Printed, Sender<ConsoleInput>) {
    let mut app = App::new();
    // The scripts register `/scripts` themselves.
    app.add_plugins((plugin, crate::scripts::plugin))
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>();
    let printed = Printed::default();
    let (sender, receiver) = console_channel();
    app.insert_resource(OperatorConsole::new(receiver, Box::new(printed.clone())));
    (app, printed, sender)
}

/// A player `raw` online, its link of `identity` holding `grants`: returns the link.
fn online(app: &mut App, raw: u32, identity: IdentityKey, grants: StoredGrants) -> Entity {
    let rights =
        app.world()
            .resource::<ServerRights>()
            .rights_with(identity.provider(), &grants, 0);
    let link = app
        .world_mut()
        .spawn((
            rights,
            StoredRights(grants),
            crate::rights::SessionGrants::default(),
            LinkIdentity(identity),
            CommandLimiter::new(Tick(0), &CommandLimits::default()),
        ))
        .id();
    let player = app
        .world_mut()
        .spawn((
            SessionPlayer {
                player: id(raw),
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
        ))
        .id();
    app.world_mut()
        .resource_mut::<Sessions>()
        .mark_online(id(raw), player);
    link
}

fn role(name: &str) -> StoredGrants {
    StoredGrants {
        role: Some(name.to_owned()),
        capabilities: Vec::new(),
    }
}

fn type_line(sender: &Sender<ConsoleInput>, line: &str) {
    sender
        .try_send(ConsoleInput::Line(line.to_owned()))
        .unwrap();
}

/// The permission changes the tick's batch carries.
fn batch(app: &mut App) -> Vec<PermissionChange> {
    let mut sent = Vec::new();
    app.world_mut().resource_mut::<ChunkSaves>().send_with(
        &crate::world::ChunkMessages::default(),
        crate::world::SaveSchedule {
            budget: 0,
            age_ticks: u32::MAX,
            max_journal_rows: usize::MAX,
            now: Tick(0),
            clock: None,
        },
        |request| {
            if let game_persistence::Request::CommitTick(batch) = request {
                sent = batch.permissions;
            }
            Ok(game_persistence::RequestId(1))
        },
    );
    sent
}

#[test]
fn whoami_tells_the_console_it_is_the_owner() {
    let (mut app, printed, sender) = app();
    type_line(&sender, "whoami");
    type_line(&sender, "help");
    dispatch_commands(app.world_mut());
    // Every command: the owner's rights (a player's `/help` lists only `apart, held, help, whoami`).
    assert_eq!(
        printed.lines(),
        [
            "You are the server console (owner).",
            "Commands: apart, danger, grant, held, help, particle, pvp, realms, remember, revoke, role, scripts, sound, vitals, whoami, why",
        ]
    );
}

/// The console acts on anyone, an admin (the highest rank below the owner) included, and its
/// changes are recorded with the console as their actor; an admin cannot do the same.
#[test]
fn console_lines_run_as_the_owner_on_players_of_any_rank() {
    let (mut app, printed, sender) = app();
    let admin = online(&mut app, 2, IdentityKey::dev_client(2), role(ADMIN));
    let other_admin = online(&mut app, 3, IdentityKey::dev_client(3), role(ADMIN));
    // A player cannot: the rules refuse an equal rank.
    let admin_rights = app.world().get::<Rights>(admin).unwrap().clone();
    let refused = crate::commands::run(
        app.world_mut(),
        admin,
        &admin_rights,
        "role 3 moderator",
        256,
    );
    let CommandOutcome::Failed {
        failure: game_protocol::CommandFailure::Refused(text),
        ..
    } = &refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(text.key.as_str(), "mossholm.rule.target_not_below");
    assert_eq!(app.world().get::<Rights>(other_admin).unwrap().role, ADMIN);

    type_line(&sender, "role 3 moderator");
    type_line(&sender, "grant 2 mossholm.kick");
    type_line(&sender, "revoke 2 mossholm.kick");
    dispatch_commands(app.world_mut());
    assert_eq!(
        printed.lines(),
        [
            "Player 3 is now moderator.",
            "Player 2 now holds mossholm.kick.",
            "Player 2 no longer holds mossholm.kick as a grant.",
        ]
    );
    assert_eq!(
        app.world().get::<Rights>(other_admin).unwrap().role,
        MODERATOR
    );
    assert_eq!(
        batch(&mut app),
        [
            PermissionChange::SetRole {
                actor: PermissionActor::Console,
                target: id(3),
                role: MODERATOR.to_owned(),
            },
            PermissionChange::Grant {
                actor: PermissionActor::Console,
                target: id(2),
                capability: "mossholm.kick".to_owned(),
                expires_ms: None,
            },
            PermissionChange::Revoke {
                actor: PermissionActor::Console,
                target: id(2),
                capability: "mossholm.kick".to_owned(),
            },
        ]
    );
}

/// Failures read as on the client: the reason, then the line with its failing part marked;
/// refusals of the reader are answered too.
#[test]
fn failures_and_refused_lines_are_answered() {
    let (mut app, printed, sender) = app();
    type_line(&sender, "role 2");
    sender
        .try_send(ConsoleInput::TooLong { bytes: 999 })
        .unwrap();
    sender.try_send(ConsoleInput::NotUtf8).unwrap();
    dispatch_commands(app.world_mut());
    let lines = printed.lines();
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert_eq!(lines[0], "Missing argument: role.");
    assert_eq!(lines[1], "/role 2<--[HERE]");
    assert_eq!(
        lines[2],
        "Too long: 999 bytes, at most 256. Nothing was run."
    );
    assert_eq!(lines[3], "Not UTF-8 text. Nothing was run.");
}

/// A pasted block runs over several ticks, at most `CONSOLE_LINES_PER_TICK` a tick.
#[test]
fn at_most_a_few_lines_run_per_tick() {
    let (mut app, printed, sender) = app();
    for _ in 0..CONSOLE_LINES_PER_TICK + 2 {
        type_line(&sender, "whoami");
    }
    dispatch_commands(app.world_mut());
    assert_eq!(printed.lines().len(), CONSOLE_LINES_PER_TICK);
    dispatch_commands(app.world_mut());
    assert_eq!(printed.lines().len(), CONSOLE_LINES_PER_TICK + 2);
}

/// While the server stops, no console line runs (they would change a world being saved).
#[test]
fn nothing_runs_while_stopping() {
    let (mut app, printed, sender) = app();
    let target = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants::default(),
    );
    app.insert_resource(Stopping);
    type_line(&sender, "role 2 moderator");
    app.update();
    assert!(printed.lines().is_empty());
    assert!(batch(&mut app).is_empty());
    assert_ne!(app.world().get::<Rights>(target).unwrap().role, MODERATOR);
    // Running, the same schedule runs it.
    app.world_mut().remove_resource::<Stopping>();
    app.update();
    assert_eq!(printed.lines(), ["Player 2 is now moderator."]);
}

/// Review of D5-6: the console holds no cheat the world forbids, so it grants none (its rule
/// never checks what it holds): refused, nothing recorded.
#[test]
fn the_console_grants_no_cheat_the_world_forbids() {
    let (mut app, printed, sender) = app();
    let _ = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants::default(),
    );
    assert!(!app.world().resource::<ServerRights>().cheats_allowed);
    type_line(&sender, "grant 2 mossholm.fly");
    dispatch_commands(app.world_mut());
    assert_eq!(
        printed.lines(),
        [
            "You cannot grant a capability you do not hold.",
            "/[grant 2 mossholm.fly]"
        ]
    );
    assert!(batch(&mut app).is_empty());
}
