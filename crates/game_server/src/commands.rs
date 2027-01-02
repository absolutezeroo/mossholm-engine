//! Commands, the server's side (ADR 0031): who may run what, and running it.
//!
//! - Each link gets a [`CommandLimiter`] (a token bucket in ticks) when its identity is
//!   resolved (`LinkIdentity`), and its [`Rights`] when its player spawns
//!   (`joining::join`): the host is the owner (every capability), anyone else its
//!   stored role and grants ([`ServerRights::rights_for`], with its number: a configured admin
//!   of a dedicated server is at least admin; what the database holds is kept on the link as
//!   [`StoredRights`]), else the default role (`player`).
//! - `intents::read_intents`, the single `ClientIntent` reader, queues each link's command
//!   lines ([`FrameCommands`], at most [`MAX_COMMANDS_PER_FRAME`] per link and frame, the rest
//!   dropped and counted).
//! - [`dispatch_commands`] (exclusive, after it) takes a token, parses the line against the
//!   [`CommandRegistry`] (a command whose capability the link lacks, or names no capability
//!   registered, reads as unknown: fail closed), runs its handler, a one-shot system
//!   registered by [`AppCommandExt::add_command`], and answers `WorldToClient::CommandReply`.
//!   A privileged command (any capability but `mossholm.basic`) is logged at `info` with the
//!   player's number and the command's name, never the line; the rest at `debug`. A handler
//!   that panics is answered as failed. Past `command_silence_after` refusals in a row, a
//!   flooding link is no longer answered (one `warn`) until it takes a token again.
//! - The dedicated server's operator console ([`OperatorConsole`]): its stdin lines
//!   run after the players', at most [`CONSOLE_LINES_PER_TICK`] per tick, through the same
//!   parser, registry and handlers, as the owner, the issuer being [`Issuer::Console`].

mod about;
mod apart;
mod body;
mod builtin;
mod console;
mod creature;
mod danger;
mod fluid;
mod follow;
mod gauge;
mod give;
mod harm;
mod held;
mod improve;
mod limiter;
mod mode;
pub(crate) mod names;
mod noclip;
mod own;
mod particle;
mod permissions;
mod pvp;
mod realm;
mod realms;
mod repair;
mod sound;
mod status;
mod time;
mod vitals;
mod weather;
mod why;

use std::collections::BTreeMap;

use bevy::ecs::system::SystemId;
use bevy::log::{debug, error, info, warn};
use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{
    BoundedText, CommandFailure, CommandLine, CommandOutcome, MAX_REPLY_ARG_BYTES, PlayerId,
    ReplyText, WorldToClient,
};
use game_sim::Tick;
use lightyear::prelude::{ControlledBy, MessageSender};

#[cfg(test)]
pub(crate) use particle::tests::said;

pub use console::{ConsoleInput, OperatorConsole, console_channel, start_operator_console};
pub use limiter::{
    COMMAND_BURST_RANGE, COMMAND_MAX_BYTES_RANGE, COMMAND_REFILL_TICKS_RANGE,
    COMMAND_SILENCE_AFTER_RANGE, CommandLimiter, CommandLimits, DEFAULT_COMMAND_BURST,
    DEFAULT_COMMAND_MAX_BYTES, DEFAULT_COMMAND_REFILL_TICKS, DEFAULT_COMMAND_SILENCE_AFTER,
};
pub(crate) use own::OwnPlayer;

use crate::cheats::CheatMark;
use crate::command::{
    ArgValue, CommandError, CommandErrorKind, CommandSpec, CommandSpecs, SpecError, parse,
};
use crate::rights::{Rights, ServerRights, SessionGrants, StoredRights, merged_grants, now_ms};
use crate::schedule::{ServerSet, Step};
use crate::session::{LinkControls, LinkIdentity, SessionPlayer};

/// The most command lines read per link and frame; the rest are dropped and counted.
pub const MAX_COMMANDS_PER_FRAME: usize = 4;
/// The capability of the commands everyone may run (`/help`, `/whoami`): not audited at
/// `info`.
pub const BASIC: &str = "mossholm.basic";

/// Who issued a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issuer {
    /// A player's link (its player is the one it controls).
    Link(Entity),
    /// The dedicated server's operator console: the owner, without a player, so
    /// never the target of a command.
    Console,
}

/// What a handler receives: the issuer, its rights, the parsed arguments (one per argument of
/// the spec).
pub struct CommandCall {
    pub issuer: Issuer,
    pub rights: Rights,
    pub args: Vec<ArgValue>,
}

impl CommandCall {
    /// The issuing link, `None` for the console.
    pub fn link(&self) -> Option<Entity> {
        match self.issuer {
            Issuer::Link(link) => Some(link),
            Issuer::Console => None,
        }
    }
}

/// A handler's answer: what to show (`Ok`), or why it refused (`Err`).
pub type CommandResult = Result<ReplyText, ReplyText>;

/// `names` one after the other, as many as one value of a reply holds, and a sign that there are more.
fn joined(names: impl IntoIterator<Item: AsRef<str>>) -> String {
    const MORE: &str = "...";
    const NEXT: &str = ", ";
    let mut list = String::new();
    for name in names {
        let name = name.as_ref();
        if list.len() + name.len() + NEXT.len() + MORE.len() > MAX_REPLY_ARG_BYTES {
            return list + MORE;
        }
        if !list.is_empty() {
            list.push_str(NEXT);
        }
        list.push_str(name);
    }
    list
}

pub(crate) type Handler = SystemId<In<CommandCall>, CommandResult>;

/// Every command of this run: specs and their handlers.
#[derive(Resource, Default)]
pub struct CommandRegistry {
    specs: CommandSpecs,
    handlers: BTreeMap<String, Handler>,
}

impl CommandRegistry {
    pub fn specs(&self) -> &CommandSpecs {
        &self.specs
    }

    /// Registers `spec`, whose handler `handler` makes once it is known to be accepted.
    pub(crate) fn add(
        &mut self,
        spec: CommandSpec,
        handler: impl FnOnce() -> Handler,
    ) -> Result<Handler, SpecError> {
        let name = spec.name.clone();
        self.specs.register(spec)?;
        let handler = handler();
        self.handlers.insert(name, handler);
        Ok(handler)
    }

    /// Takes the command `name` away; its handler is the caller's to unregister.
    pub(crate) fn remove(&mut self, name: &str) {
        self.specs.remove(name);
        self.handlers.remove(name);
    }
}

/// Registering commands from plugins (and, later, Wasm mods through the same specs).
pub trait AppCommandExt {
    /// Registers `spec` and its handler; a spec the registry refuses is logged at `error` and
    /// left out (start-up: a programming or mod error, never a panic, INV-03).
    fn add_command<M>(
        &mut self,
        spec: CommandSpec,
        handler: impl IntoSystem<In<CommandCall>, CommandResult, M> + 'static,
    ) -> &mut Self;
}

impl AppCommandExt for App {
    fn add_command<M>(
        &mut self,
        spec: CommandSpec,
        handler: impl IntoSystem<In<CommandCall>, CommandResult, M> + 'static,
    ) -> &mut Self {
        let name = spec.name.clone();
        let world = self.world_mut();
        let registered: Result<(), SpecError> = world
            .get_resource_or_init::<CommandRegistry>()
            .specs
            .register(spec);
        match registered {
            Ok(()) => {
                let id = world.register_system(handler);
                world
                    .resource_mut::<CommandRegistry>()
                    .handlers
                    .insert(name, id);
            }
            Err(error) => error!("command refused at start-up: {error}"),
        }
        self
    }
}

/// The command lines read this frame, by link, in arrival order.
#[derive(Resource, Default)]
pub struct FrameCommands {
    /// Without its line, one that is not to be run.
    lines: Vec<(Entity, u32, Option<CommandLine>)>,
}

/// To a player that typed a command in the realm it left: the places it names are of another land.
const WRITTEN_BEFORE: &str = "mossholm.realm.written_before";

impl FrameCommands {
    pub fn push(&mut self, link: Entity, request_id: u32, line: CommandLine) {
        self.lines.push((link, request_id, Some(line)));
    }

    /// One written before its player was shown the realm it is in (ADR 0109): answered, and not run.
    pub fn push_late(&mut self, link: Entity, request_id: u32) {
        self.lines.push((link, request_id, None));
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.insert_resource(ServerRights::builtin())
        .init_resource::<CommandRegistry>()
        .init_resource::<FrameCommands>()
        .add_observer(grant_rights)
        .add_systems(
            Update,
            // After every intent is read (stage `Intents`), before the chunks are streamed
            // (stage `Send`: a command that moves a player streams in the same tick): an
            // exclusive system conflicts with every system it is not ordered against (the LAN
            // reaper and the looks order themselves after it).
            dispatch_commands
                .in_set(ServerSet::Commands)
                .in_set(Step::RunCommands)
                .run_if(crate::schedule::running),
        )
        // Stage `Join`, once the players are placed: the intents (edit rights), the dispatcher
        // and `follow_rights` all see rights whose ended grants are gone (fail closed).
        .add_systems(
            Update,
            end_grants
                .in_set(ServerSet::Join)
                .after(crate::session::place_players),
        )
        // Once a tick's rights are settled (`follow_rights` comes after every change), before
        // the open-sky changes and the chunks (stage `Send`; all send on the world channel).
        .add_systems(
            Update,
            names::send_command_names
                .in_set(ServerSet::Commands)
                .after(crate::joining::follow_rights),
        );
    builtin::register(app);
    permissions::register(app);
    noclip::register(app);
    fluid::register(app);
    body::register(app);
    gauge::register(app);
    mode::register(app);
    harm::register(app);
    status::register(app);
    give::register(app);
    repair::register(app);
    improve::register(app);
    apart::register(app);
    creature::register(app);
    time::register(app);
    weather::register(app);
    particle::register(app);
    pvp::register(app);
    danger::register(app);
    realm::register(app);
    realms::register(app);
    held::register(app);
    sound::register(app);
    why::register(app);
    vitals::register(app);
}

/// A link's identity is resolved: its command bucket. Its rights come with its player
/// (`joining::join`), which knows its stored grants.
fn grant_rights(
    add: On<'_, '_, Add<LinkIdentity>>,
    limits: Option<Res<'_, CommandLimits>>,
    tick: Option<Res<'_, Tick>>,
    mut commands: Commands<'_, '_>,
) {
    let limits = limits.map(|limits| *limits).unwrap_or_default();
    let now = tick.map(|tick| *tick).unwrap_or(Tick(0));
    commands
        .entity(add.entity)
        .insert(CommandLimiter::new(now, &limits));
}

/// The wire's failure for a parse error.
fn failure_of(error: &CommandError) -> CommandFailure {
    let clamp = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    match &error.kind {
        CommandErrorKind::TooLong { max } => CommandFailure::TooLong { max: clamp(*max) },
        CommandErrorKind::TooManyTokens => CommandFailure::TooManyTokens,
        CommandErrorKind::UnterminatedQuote => CommandFailure::UnterminatedQuote,
        CommandErrorKind::Empty => CommandFailure::Empty,
        CommandErrorKind::UnknownCommand => CommandFailure::UnknownCommand,
        CommandErrorKind::MissingArgument { name } => {
            CommandFailure::MissingArgument(BoundedText::truncated(name))
        }
        CommandErrorKind::UnexpectedArgument => CommandFailure::UnexpectedArgument,
        CommandErrorKind::NotAnInteger => CommandFailure::NotAnInteger,
        CommandErrorKind::OutOfRange { min, max } => CommandFailure::OutOfRange {
            min: *min,
            max: *max,
        },
        CommandErrorKind::NotAChoice => CommandFailure::NotAChoice,
    }
}

fn failed(failure: CommandFailure, start: usize, end: usize) -> CommandOutcome {
    let clamp = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    CommandOutcome::Failed {
        failure,
        start: clamp(start),
        end: clamp(end),
    }
}

/// Runs this frame's command lines, in arrival order, and answers each.
pub(crate) fn dispatch_commands(world: &mut World) {
    let Some(mut frame) = world.get_resource_mut::<FrameCommands>() else {
        return;
    };
    let lines = std::mem::take(&mut frame.lines);
    let now = world.get_resource::<Tick>().copied().unwrap_or(Tick(0));
    let max_bytes = world
        .get_resource::<CommandLimits>()
        .copied()
        .unwrap_or_default()
        .max_bytes;
    // One read of the wall clock per frame with commands (grants' ends).
    let now_ms = if lines.is_empty() { 0 } else { now_ms() };
    for (link, request_id, line) in lines {
        refresh_ended_rights(world, link, now_ms);
        let Some(rights) = world.get::<Rights>(link).cloned() else {
            // No identity yet (or gone): nothing to run as.
            debug!(
                ?link,
                request_id, "command of a link without rights dropped"
            );
            continue;
        };
        let Some(mut limiter) = world.get_mut::<CommandLimiter>(link) else {
            continue;
        };
        let outcome = if limiter.take_token(now) {
            match line {
                Some(line) => run(world, link, &rights, line.as_str(), max_bytes),
                None => {
                    let why = CommandFailure::Refused(ReplyText::new(WRITTEN_BEFORE, &[]));
                    failed(why, 0, 0)
                }
            }
        } else if limiter.silenced() {
            // A flood past the bucket: no more answers until a token is taken again, so a
            // client cannot keep the server replying at its own pace.
            limiter.dropped = limiter.dropped.saturating_add(1);
            if limiter.take_silence_warning() {
                warn!(
                    ?link,
                    "commands flooding past the rate limit: no longer answered"
                );
            }
            continue;
        } else {
            debug!(?link, request_id, "command over the rate limit");
            failed(CommandFailure::RateLimited, 0, 0)
        };
        if let Some(mut sender) = world.get_mut::<MessageSender<WorldToClient>>(link) {
            sender.send::<WorldChannel>(WorldToClient::CommandReply {
                request_id,
                outcome,
            });
        }
    }
    // The operator console's lines after the players'.
    console::run_console_lines(world, max_bytes);
}

/// Every tick, the links whose grants ended get their rights computed again (security review
/// of D5-5d): an ended `mossholm.fly` grant must stop the flight at its end, not at the player's
/// next command. The wall clock is read only when some link's rights have an end; only links
/// past theirs are computed (their players found by `ControlledBy`), so the cost follows the
/// grants that end (INV-30). `joining::follow_rights` then applies the change to the player.
pub(crate) fn end_grants(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut Rights,
            &StoredRights,
            Option<&SessionGrants>,
            &LinkIdentity,
        ),
    >,
    players: Query<'_, '_, (&SessionPlayer, &ControlledBy)>,
    server: Option<Res<'_, ServerRights>>,
) {
    let Some(server) = server else {
        return;
    };
    if !links
        .iter()
        .any(|(_, rights, ..)| rights.until_ms.is_some())
    {
        return;
    }
    let now = now_ms();
    if !links
        .iter()
        .any(|(_, rights, ..)| rights.until_ms.is_some_and(|end| end <= now))
    {
        return;
    }
    // One pass over the players for all the ended links (review: a find per link was
    // quadratic when many grants end at once).
    let player_of: BTreeMap<Entity, PlayerId> = players
        .iter()
        .map(|(session, owner)| (owner.owner, session.player))
        .collect();
    for (link, mut rights, stored, session, identity) in &mut links {
        if !rights.until_ms.is_some_and(|end| end <= now) {
            continue;
        }
        let player = player_of.get(&link).copied();
        let grants = merged_grants(&stored.0, session);
        *rights = server.rights_for(identity.0.provider(), player, &grants, now);
        debug!(?link, role = %rights.role, "a grant ended: rights computed again");
    }
}

/// Computes `link`'s rights again when a grant they count has ended (`Rights::until_ms`),
/// from what is stored ([`StoredRights`]) and its identity; untouched otherwise.
fn refresh_ended_rights(world: &mut World, link: Entity, now_ms: i64) {
    let ended = world
        .get::<Rights>(link)
        .and_then(|rights| rights.until_ms)
        .is_some_and(|end| end <= now_ms);
    if !ended {
        return;
    }
    let (Some(identity), Some(stored)) = (
        world.get::<LinkIdentity>(link),
        world.get::<StoredRights>(link),
    ) else {
        return;
    };
    let provider = identity.0.provider();
    let grants = merged_grants(&stored.0, world.get::<SessionGrants>(link));
    let player = player_of(world, link).and_then(PlayerId::new);
    let Some(server) = world.get_resource::<ServerRights>() else {
        return;
    };
    let rights = server.rights_for(provider, player, &grants, now_ms);
    debug!(?link, role = %rights.role, "a grant ended: rights computed again");
    world.entity_mut(link).insert(rights);
}

/// The player number of `link` (its player's `SessionPlayer`), for the audit log: a stable id
/// across sessions, never the link's `Entity` (INV-10).
fn player_of(world: &World, link: Entity) -> Option<u32> {
    world
        .get::<LinkControls>(link)?
        .iter()
        .find_map(|entity| world.get::<SessionPlayer>(entity))
        .map(|session| session.player.get())
}

/// [`run_as`] for a player's link.
fn run(
    world: &mut World,
    link: Entity,
    rights: &Rights,
    line: &str,
    max_bytes: usize,
) -> CommandOutcome {
    run_as(world, Issuer::Link(link), rights, line, max_bytes)
}

/// Parses and runs one line of `issuer` as `rights`. A handler that panics is answered as
/// failed and logged, never unwinding into the tick (a mod's handler later).
fn run_as(
    world: &mut World,
    issuer: Issuer,
    rights: &Rights,
    line: &str,
    max_bytes: usize,
) -> CommandOutcome {
    let parsed = {
        let (Some(registry), Some(server)) = (
            world.get_resource::<CommandRegistry>(),
            world.get_resource::<ServerRights>(),
        ) else {
            // Nothing to check rights against: fail closed.
            return failed(CommandFailure::UnknownCommand, 0, 0);
        };
        parse(line, max_bytes, &registry.specs, |spec| {
            server.may_run(rights, spec)
        })
        .map(|parsed| {
            let spec = registry.specs.get(&parsed.name);
            let privileged = spec.is_some_and(|spec| spec.capability != BASIC);
            let cheat = spec
                .and_then(|spec| server.capabilities.id(&spec.capability))
                .and_then(|id| server.capabilities.def(id))
                .is_some_and(|def| def.cheat);
            let handler = registry.handlers.get(&parsed.name).copied();
            (parsed, handler, privileged, cheat)
        })
    };
    let (parsed, handler, privileged, cheat) = match parsed {
        Ok(found) => found,
        Err(error) => return failed(failure_of(&error), error.span.start, error.span.end),
    };
    let Some(handler) = handler else {
        // A spec without a handler cannot be registered; read as unknown if it ever is.
        return failed(CommandFailure::UnknownCommand, 0, 0);
    };
    let player = match issuer {
        Issuer::Link(link) => player_of(world, link),
        Issuer::Console => None,
    };
    let call = CommandCall {
        issuer,
        rights: rights.clone(),
        args: parsed.args,
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_system_with(handler, call)
    }));
    let ok = matches!(result, Ok(Ok(Ok(_))));
    // A cheat command that did what it was asked marks the world.
    if ok
        && cheat
        && let Some(mut mark) = world.get_resource_mut::<CheatMark>()
    {
        mark.note();
    }
    if issuer == Issuer::Console {
        // Every console command, basic ones included: the operator acts as the owner.
        info!(issuer = "console", command = %parsed.name, ok, "console command");
    } else if privileged {
        info!(player_id = ?player, role = %rights.role, command = %parsed.name, ok, "privileged command");
    } else {
        debug!(player_id = ?player, command = %parsed.name, ok, "command");
    }
    let failed_to_run = || {
        failed(
            CommandFailure::Refused(ReplyText::new("mossholm.command.failed", &[])),
            0,
            line.len(),
        )
    };
    match result {
        Ok(Ok(Ok(text))) => CommandOutcome::Done(text),
        Ok(Ok(Err(text))) => failed(CommandFailure::Refused(text), 0, line.len()),
        Ok(Err(error)) => {
            error!(command = %parsed.name, "a command handler could not run: {error}");
            failed_to_run()
        }
        Err(_) => {
            error!(command = %parsed.name, "a command handler panicked");
            failed_to_run()
        }
    }
}

#[cfg(test)]
mod tests;
