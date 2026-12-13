//! Commands, the server's side (step D5-4, ADR 0031): who may run what, and running it.
//!
//! - Each link gets its [`Rights`] when its identity is resolved (`LinkIdentity`): the host is
//!   the owner (every capability), anyone else the default role (`player`); stored grants come
//!   with step D5-5. And a [`CommandLimiter`], a token bucket in ticks.
//! - `intents::handle_intents`, the single `ClientIntent` reader, queues each link's command
//!   lines ([`FrameCommands`], at most [`MAX_COMMANDS_PER_FRAME`] per link and frame, the rest
//!   dropped and counted).
//! - [`dispatch_commands`] (exclusive, after it) takes a token, parses the line against the
//!   [`CommandRegistry`] (a command whose capability the link lacks, or names no capability
//!   registered, reads as unknown: fail closed), runs its handler, a one-shot system
//!   registered by [`AppCommandExt::add_command`], and answers `WorldToClient::CommandReply`.
//!   A privileged command (any capability but `core.basic`) is logged at `info` with the
//!   player's number and the command's name, never the line; the rest at `debug`. A handler
//!   that panics is answered as failed. Past `command_silence_after` refusals in a row, a
//!   flooding link is no longer answered (one `warn`) until it takes a token again.

mod builtin;
mod limiter;

use std::collections::BTreeMap;

use bevy::ecs::system::SystemId;
use bevy::log::{debug, error, info, warn};
use bevy::prelude::*;
use game_net::WorldChannel;
use game_persistence::IdentityProvider;
use game_protocol::{
    BoundedText, CommandFailure, CommandLine, CommandOutcome, ReplyText, WorldToClient,
};
use game_sim::Tick;
use lightyear::prelude::{ControlledBy, MessageSender};

pub use limiter::{
    COMMAND_BURST_RANGE, COMMAND_MAX_BYTES_RANGE, COMMAND_REFILL_TICKS_RANGE,
    COMMAND_SILENCE_AFTER_RANGE, CommandLimiter, CommandLimits, DEFAULT_COMMAND_BURST,
    DEFAULT_COMMAND_MAX_BYTES, DEFAULT_COMMAND_REFILL_TICKS, DEFAULT_COMMAND_SILENCE_AFTER,
};

use crate::cheats::CheatMark;
use crate::command::{
    ArgValue, CommandError, CommandErrorKind, CommandSpec, CommandSpecs, SpecError, parse,
};
use crate::roles::{
    Capabilities, CapabilityId, CapabilitySet, OWNER_RANK, PLAYER, Roles, builtin_roles,
};
use crate::session::{LinkIdentity, SessionPlayer};

/// The most command lines read per link and frame; the rest are dropped and counted.
pub const MAX_COMMANDS_PER_FRAME: usize = 4;
/// The capability of the commands everyone may run (`/help`, `/whoami`): not audited at
/// `info`.
pub const BASIC: &str = "core.basic";

/// This run's capabilities and roles (built-in until D5-5 reads them from configuration).
#[derive(Resource)]
pub struct ServerRights {
    pub capabilities: Capabilities,
    pub roles: Roles,
    /// The role of anyone without a stored one.
    pub default_role: String,
    /// Whether the world allows cheats (ADR 0031): its `world.ron`, set by
    /// [`insert_world_rules`](crate::insert_world_rules) in both binaries. `false` until then
    /// (fail closed: a server that never read its world's rules grants no cheat).
    pub cheats_allowed: bool,
}

impl ServerRights {
    /// The built-in capabilities and roles.
    pub fn builtin() -> Self {
        let capabilities = Capabilities::builtin();
        let roles = match Roles::build(&capabilities, &builtin_roles()) {
            Ok((roles, _)) => roles,
            Err(error) => {
                // Never: the built-in tables are tested (`roles::tests`).
                error!("the built-in roles are invalid: {error}");
                Roles::default()
            }
        };
        Self {
            capabilities,
            roles,
            default_role: PLAYER.to_owned(),
            cheats_allowed: false,
        }
    }

    /// The rights of a link of `provider`: the owner for the world's host, else the default
    /// role, its cheats removed where the world forbids them.
    pub fn rights_of(&self, provider: IdentityProvider) -> Rights {
        if provider == IdentityProvider::LocalHost {
            let mut capabilities = self.capabilities.all();
            if !self.cheats_allowed {
                capabilities.remove_all(&self.capabilities.cheats());
            }
            return Rights {
                role: "owner".to_owned(),
                rank: OWNER_RANK,
                capabilities,
            };
        }
        match self.roles.get(&self.default_role) {
            Some(role) => Rights {
                role: role.id.clone(),
                rank: role.rank,
                capabilities: Roles::effective(role, &[], &self.capabilities, self.cheats_allowed),
            },
            // A default role nobody defined: no rights at all (fail closed).
            None => Rights {
                role: self.default_role.clone(),
                rank: i32::MIN,
                capabilities: CapabilitySet::default(),
            },
        }
    }

    /// Whether `rights` let one run `spec`: its capability is registered and held.
    pub fn may_run(&self, rights: &Rights, spec: &CommandSpec) -> bool {
        self.capabilities
            .id(&spec.capability)
            .is_some_and(|id: CapabilityId| rights.capabilities.contains(id))
    }
}

/// A link's rights: its role, rank and effective capabilities.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Rights {
    pub role: String,
    pub rank: i32,
    pub capabilities: CapabilitySet,
}

/// What a handler receives: the issuing link, its rights, the parsed arguments (one per
/// argument of the spec).
pub struct CommandCall {
    pub link: Entity,
    pub rights: Rights,
    pub args: Vec<ArgValue>,
}

/// A handler's answer: what to show (`Ok`), or why it refused (`Err`).
pub type CommandResult = Result<ReplyText, ReplyText>;

type Handler = SystemId<In<CommandCall>, CommandResult>;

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
    lines: Vec<(Entity, u32, CommandLine)>,
}

impl FrameCommands {
    pub fn push(&mut self, link: Entity, request_id: u32, line: CommandLine) {
        self.lines.push((link, request_id, line));
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.insert_resource(ServerRights::builtin())
        .init_resource::<CommandRegistry>()
        .init_resource::<FrameCommands>()
        .add_observer(grant_rights)
        .add_systems(
            Update,
            // After every intent is read, before the chunks are streamed (a command that moves
            // a player streams in the same tick): an exclusive system conflicts with every
            // system it is not ordered against (the LAN reaper orders itself after it).
            dispatch_commands
                .after(crate::intents::read_intents_without_player)
                .before(crate::streaming::stream_chunks)
                .run_if(crate::shutdown::running),
        );
    builtin::register(app);
}

/// A link's identity is resolved: its rights and its command bucket.
fn grant_rights(
    add: On<'_, '_, Add<LinkIdentity>>,
    identities: Query<'_, '_, &LinkIdentity>,
    rights: Res<'_, ServerRights>,
    limits: Option<Res<'_, CommandLimits>>,
    tick: Option<Res<'_, Tick>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(identity) = identities.get(add.entity) else {
        return;
    };
    let limits = limits.map(|limits| *limits).unwrap_or_default();
    let now = tick.map(|tick| *tick).unwrap_or(Tick(0));
    commands.entity(add.entity).insert((
        rights.rights_of(identity.0.provider()),
        CommandLimiter::new(now, &limits),
    ));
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
    for (link, request_id, line) in lines {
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
            run(world, link, &rights, line.as_str(), max_bytes)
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
}

/// The player number of `link` (its player's `SessionPlayer`), for the audit log: a stable id
/// across sessions, never the link's `Entity` (INV-10).
fn player_of(world: &mut World, link: Entity) -> Option<u32> {
    let mut players = world.query::<(&ControlledBy, &SessionPlayer)>();
    players
        .iter(world)
        .find(|(owner, _)| owner.owner == link)
        .map(|(_, session)| session.player.get())
}

/// Parses and runs one line as `rights`. A handler that panics is answered as failed and
/// logged, never unwinding into the tick (a mod's handler later).
fn run(
    world: &mut World,
    link: Entity,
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
    let player = player_of(world, link);
    let call = CommandCall {
        link,
        rights: rights.clone(),
        args: parsed.args,
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_system_with(handler, call)
    }));
    let ok = matches!(result, Ok(Ok(Ok(_))));
    // A cheat command that did what it was asked marks the world (step D5-5a2).
    if ok
        && cheat
        && let Some(mut mark) = world.get_resource_mut::<CheatMark>()
    {
        mark.note();
    }
    if privileged {
        info!(player_id = ?player, role = %rights.role, command = %parsed.name, ok, "privileged command");
    } else {
        debug!(player_id = ?player, command = %parsed.name, ok, "command");
    }
    let failed_to_run = || {
        failed(
            CommandFailure::Refused(ReplyText::new("core.command.failed", &[])),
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
