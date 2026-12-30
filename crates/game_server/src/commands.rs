//! Commands, the server's side (ADR 0031): who may run what, and running it.
//!
//! - Each link gets a [`CommandLimiter`] (a token bucket in ticks) when its identity is
//!   resolved (`LinkIdentity`), and its [`Rights`] when its player spawns
//!   (`session::join`): the host is the owner (every capability), anyone else its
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

mod body;
mod builtin;
mod console;
mod creature;
mod fluid;
mod gauge;
mod give;
mod harm;
mod limiter;
mod mode;
pub(crate) mod names;
mod noclip;
mod particle;
mod permissions;
mod pvp;
mod repair;
mod scripts;
mod sound;
mod status;
mod time;
mod vitals;
mod weather;
mod why;

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemId;
use bevy::log::{debug, error, info, warn};
use bevy::prelude::*;
use game_net::WorldChannel;
use game_persistence::{IdentityProvider, StoredGrants};
use game_protocol::{
    BoundedText, CommandFailure, CommandLine, CommandOutcome, PlayerId, ReplyText, WorldToClient,
};
use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN, Tick};
use lightyear::prelude::{ControlledBy, MessageSender};

pub use console::{ConsoleInput, OperatorConsole, console_channel, start_operator_console};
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
    ADMIN, Capabilities, CapabilityId, CapabilitySet, OWNER_RANK, PLAYER, Roles, builtin_roles,
};
use crate::schedule::{ServerSet, Step};
use crate::session::{LinkControls, LinkIdentity, SessionPlayer};

/// The most command lines read per link and frame; the rest are dropped and counted.
pub const MAX_COMMANDS_PER_FRAME: usize = 4;
/// The capability of the commands everyone may run (`/help`, `/whoami`): not audited at
/// `info`.
pub const BASIC: &str = "mossholm.basic";

/// This run's capabilities and roles (built-in until D5-5 reads them from configuration).
#[derive(Resource)]
pub struct ServerRights {
    pub capabilities: Capabilities,
    pub roles: Roles,
    /// The role of anyone without a stored one.
    pub default_role: String,
    /// Players who are at least `admin` on this server whatever their stored role
    /// (`server.ron`'s `admins`): applied at run time, never stored; the owner
    /// changes them through the configuration.
    pub initial_admins: BTreeSet<PlayerId>,
    /// Whether the world allows cheats (ADR 0031): its `world.ron`, set by
    /// [`insert_world_rules`](crate::insert_world_rules) in both binaries. `false` until then
    /// (fail closed: a server that never read its world's rules grants no cheat).
    pub cheats_allowed: bool,
    /// Whether anybody may join as any development identity here
    /// ([`ServerConfig::identities_are_forgeable`](crate::ServerConfig::identities_are_forgeable)):
    /// what the world stored for one, on this server or on an earlier run, then gives nothing
    /// above the default role.
    pub forgeable_identities: bool,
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
            initial_admins: BTreeSet::new(),
            cheats_allowed: false,
            forgeable_identities: false,
        }
    }

    /// Whether an identity of `provider` proves who holds it on this server. One that does not
    /// is worth what anybody gets ([`Self::forgeable_identities`]).
    pub fn proves_identity(&self, provider: IdentityProvider) -> bool {
        provider != IdentityProvider::DevClient || !self.forgeable_identities
    }

    /// What is left of `grants` when anybody may claim the identity they were given to: a role
    /// below the default one, which only takes rights away.
    fn without_proof(&self, grants: &StoredGrants) -> StoredGrants {
        let rank = |id: &str| self.roles.get(id).map(|role| role.rank);
        StoredGrants {
            role: grants
                .role
                .clone()
                .filter(|id| rank(id) < rank(&self.default_role)),
            capabilities: Vec::new(),
        }
    }

    /// The rights of a link of `provider` with nothing stored: the owner for the world's
    /// host, else the default role, its cheats removed where the world forbids them.
    pub fn rights_of(&self, provider: IdentityProvider) -> Rights {
        self.rights_with(provider, &StoredGrants::default(), 0)
    }

    /// The rights of a link of `provider` whose player holds `grants` in the world database,
    /// at `now_ms` (Unix ms, wall clock): the owner for the world's host (never stored),
    /// else its stored role if this run defines it (a role no longer defined is inert: the
    /// default one), plus its grants of registered capabilities that have not ended, minus
    /// the cheats where the world forbids them.
    pub fn rights_with(
        &self,
        provider: IdentityProvider,
        grants: &StoredGrants,
        now_ms: i64,
    ) -> Rights {
        self.rights_for(provider, None, grants, now_ms)
    }

    /// [`Self::rights_with`] for the player `player`: one of the configured
    /// [`initial_admins`](Self::initial_admins) is at least `admin` (its stored role counts
    /// when it ranks higher; its grants count as for anyone). None of that where the identity
    /// proves nothing ([`Self::proves_identity`]).
    pub fn rights_for(
        &self,
        provider: IdentityProvider,
        player: Option<PlayerId>,
        grants: &StoredGrants,
        now_ms: i64,
    ) -> Rights {
        if provider == IdentityProvider::LocalHost {
            let mut capabilities = self.capabilities.all();
            if !self.cheats_allowed {
                capabilities.remove_all(&self.capabilities.cheats());
            }
            return Rights {
                role: "owner".to_owned(),
                rank: OWNER_RANK,
                capabilities,
                until_ms: None,
                max_fly_speed: FLY_SPEED_MAX,
            };
        }
        let left = (!self.proves_identity(provider)).then(|| self.without_proof(grants));
        let (player, grants) = match &left {
            None => (player, grants),
            Some(left) => (None, left),
        };
        let stored_role = grants.role.as_deref().and_then(|id| self.roles.get(id));
        if let Some(id) = &grants.role
            && stored_role.is_none()
        {
            debug!(role = %id, "a stored role this run does not define: the default one");
        }
        let current = || {
            grants
                .capabilities
                .iter()
                .filter(move |grant| grant.expires_ms.is_none_or(|end| end > now_ms))
        };
        let extra: Vec<CapabilityId> = current()
            .filter_map(|grant| self.capabilities.id(&grant.name))
            .collect();
        // The next end among the grants that count: the rights are computed again then.
        let until_ms = current().filter_map(|grant| grant.expires_ms).min();
        let role = stored_role.or_else(|| self.roles.get(&self.default_role));
        let admin = player
            .filter(|player| self.initial_admins.contains(player))
            .and_then(|_| self.roles.get(ADMIN));
        let role = match (role, admin) {
            (Some(role), Some(admin)) if admin.rank > role.rank => Some(admin),
            (None, Some(admin)) => Some(admin),
            (role, _) => role,
        };
        match role {
            Some(role) => Rights {
                role: role.id.clone(),
                rank: role.rank,
                capabilities: Roles::effective(
                    role,
                    &extra,
                    &self.capabilities,
                    self.cheats_allowed,
                ),
                until_ms,
                max_fly_speed: role.max_fly_speed,
            },
            // A default role nobody defined: no rights at all (fail closed).
            None => Rights {
                role: self.default_role.clone(),
                rank: i32::MIN,
                capabilities: CapabilitySet::default(),
                until_ms: None,
                max_fly_speed: FLY_SPEED_MIN,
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

/// `server.ron`'s `admins`: player numbers, each at least `admin` on this
/// server whatever its stored role. Checked at load (`ServerConfig::initial_admins`): at most
/// [`MAX_INITIAL_ADMINS`], none 0, no duplicate.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(transparent)]
pub struct AdminList(pub Vec<u32>);

/// Most players `admins` may list.
pub const MAX_INITIAL_ADMINS: usize = 64;

impl std::fmt::Display for AdminList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let numbers: Vec<String> = self.0.iter().map(u32::to_string).collect();
        write!(f, "[{}]", numbers.join(", "))
    }
}

/// What the world database holds of a link's player's role and grants, as
/// loaded at its join and kept in step with the changes recorded since: whether a clear or a
/// revoke has a row to remove is decided from it, never from a fresh read (a change in flight
/// would not be seen; a clear without its row halts the saves).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredRights(pub StoredGrants);

/// Changes of a link's role and grants that last its session only (ADR 0031):
/// a LAN guest's, unless the host remembers it (`/remember`). Never stored; they count on top
/// of [`StoredRights`] ([`merged_grants`]) and go with the link.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionGrants(pub StoredGrants);

/// What counts for a link: its stored role and grants with its session's on top (a session
/// role replaces the stored one, a session grant replaces the stored grant of its name),
/// grants by name.
pub fn merged_grants(stored: &StoredGrants, session: Option<&SessionGrants>) -> StoredGrants {
    let Some(session) = session.filter(|session| session.0 != StoredGrants::default()) else {
        return stored.clone();
    };
    let mut capabilities: BTreeMap<&str, Option<i64>> = stored
        .capabilities
        .iter()
        .map(|grant| (grant.name.as_str(), grant.expires_ms))
        .collect();
    for grant in &session.0.capabilities {
        capabilities.insert(grant.name.as_str(), grant.expires_ms);
    }
    StoredGrants {
        role: session.0.role.clone().or_else(|| stored.role.clone()),
        capabilities: capabilities
            .into_iter()
            .map(|(name, expires_ms)| game_persistence::StoredCapability {
                name: name.to_owned(),
                expires_ms,
            })
            .collect(),
    }
}

/// Now, in Unix milliseconds (grants' ends; the wall clock is the server's, never the
/// simulation's).
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        // A clock before 1970 ends every grant with an end (fail closed).
        .map_or(i64::MAX, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A link's rights: its role, rank, effective capabilities and quotas. Its player's movement
/// abilities follow them whenever they change (`session::follow_rights`).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Rights {
    pub role: String,
    pub rank: i32,
    pub capabilities: CapabilitySet,
    /// The next end (Unix ms) among the grants these rights count: past it, they are
    /// computed again from [`StoredRights`] before the link's next command (review of
    /// D5-5b2: a grant must stop counting at its end, not at the next login).
    pub until_ms: Option<i64>,
    /// The fastest fly speed level it allows: its role's quota, every level for
    /// the owner. Counts only while `mossholm.fly` is held (`session::move_abilities`).
    pub max_fly_speed: i8,
}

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
                .after(crate::session::follow_rights),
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
    creature::register(app);
    time::register(app);
    weather::register(app);
    particle::register(app);
    pvp::register(app);
    sound::register(app);
    scripts::register(app);
    why::register(app);
    vitals::register(app);
}

/// A link's identity is resolved: its command bucket. Its rights come with its player
/// (`session::join`), which knows its stored grants.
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
    // The operator console's lines after the players'.
    console::run_console_lines(world, max_bytes);
}

/// Every tick, the links whose grants ended get their rights computed again (security review
/// of D5-5d): an ended `mossholm.fly` grant must stop the flight at its end, not at the player's
/// next command. The wall clock is read only when some link's rights have an end; only links
/// past theirs are computed (their players found by `ControlledBy`), so the cost follows the
/// grants that end (INV-30). `session::follow_rights` then applies the change to the player.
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
