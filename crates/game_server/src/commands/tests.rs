//! The dispatcher headless: rights per identity, a forbidden command answered as an unknown
//! one, an unknown capability failing closed, a handler's refusal, the built-in commands, the
//! token bucket.

use game_content::pack::OnDeath;
use game_persistence::IdentityProvider;
use game_protocol::{CommandFailure, CommandOutcome, ReplyText};
use game_sim::Tick;

use super::*;
use crate::command::{ArgKind, ArgSpec, CommandSpec};
use crate::rights::AdminList;
use crate::roles::{OWNER_RANK, PLAYER};

fn app() -> App {
    let mut app = App::new();
    // The scripts register `/scripts` themselves.
    app.add_plugins((plugin, crate::scripts::plugin))
        .add_command(
            CommandSpec {
                name: "kick".to_owned(),
                description: "Kick".to_owned(),
                capability: "mossholm.kick".to_owned(),
                args: vec![ArgSpec::required("player", ArgKind::Word)],
            },
            |In(call): In<CommandCall>| -> CommandResult {
                match call.args.first() {
                    Some(ArgValue::Word(name)) if name == "nobody" => {
                        Err(ReplyText::new("mossholm.kick.none", &[name]))
                    }
                    _ => Ok(ReplyText::new("mossholm.kick.done", &[])),
                }
            },
        )
        .add_command(
            CommandSpec {
                name: "boom".to_owned(),
                description: "A handler that panics".to_owned(),
                capability: "mossholm.basic".to_owned(),
                args: Vec::new(),
            },
            |In(_): In<CommandCall>| -> CommandResult { panic!("a handler bug") },
        )
        .add_command(
            CommandSpec {
                name: "ghost".to_owned(),
                description: "A capability nothing registered".to_owned(),
                capability: "mymod.ghost".to_owned(),
                args: Vec::new(),
            },
            |In(_): In<CommandCall>| -> CommandResult { Ok(ReplyText::new("ghost", &[])) },
        );
    app
}

fn rights(app: &App, provider: IdentityProvider) -> Rights {
    app.world().resource::<ServerRights>().rights_of(provider)
}

fn outcome(app: &mut App, rights: &Rights, line: &str) -> CommandOutcome {
    let link = app.world_mut().spawn_empty().id();
    run(app.world_mut(), link, rights, line, 256)
}

#[test]
fn the_host_is_the_owner_and_others_get_the_default_role() {
    let app = app();
    let host = rights(&app, IdentityProvider::LocalHost);
    assert_eq!((host.role.as_str(), host.rank), ("owner", OWNER_RANK));
    for provider in [IdentityProvider::DevClient, IdentityProvider::LanDevice] {
        let guest = rights(&app, provider);
        assert_eq!((guest.role.as_str(), guest.rank), (PLAYER, 0));
        let server = app.world().resource::<ServerRights>();
        let kick = server.capabilities.id("mossholm.kick").unwrap();
        assert!(!guest.capabilities.contains(kick));
        assert!(host.capabilities.contains(kick));
    }
}

/// A command one may not run answers exactly as one that does not exist.
#[test]
fn a_forbidden_command_answers_as_an_unknown_one() {
    let mut app = app();
    let guest = rights(&app, IdentityProvider::DevClient);
    let forbidden = outcome(&mut app, &guest, "kick someone");
    let unknown = outcome(&mut app, &guest, "kock someone");
    assert_eq!(forbidden, unknown);
    assert_eq!(
        forbidden,
        CommandOutcome::Failed {
            failure: CommandFailure::UnknownCommand,
            start: 0,
            end: 4
        }
    );
    let host = rights(&app, IdentityProvider::LocalHost);
    assert_eq!(
        outcome(&mut app, &host, "kick someone"),
        CommandOutcome::Done(ReplyText::new("mossholm.kick.done", &[]))
    );
}

/// A spec naming a capability nobody registered runs for nobody, the owner included (fail
/// closed: a typo in a mod's spec never opens its command to everyone).
#[test]
fn an_unregistered_capability_fails_closed() {
    let mut app = app();
    let host = rights(&app, IdentityProvider::LocalHost);
    assert!(matches!(
        outcome(&mut app, &host, "ghost"),
        CommandOutcome::Failed {
            failure: CommandFailure::UnknownCommand,
            ..
        }
    ));
}

#[test]
fn a_refusal_and_a_parse_error_keep_their_reason_and_span() {
    let mut app = app();
    let host = rights(&app, IdentityProvider::LocalHost);
    assert_eq!(
        outcome(&mut app, &host, "kick nobody"),
        CommandOutcome::Failed {
            failure: CommandFailure::Refused(ReplyText::new("mossholm.kick.none", &["nobody"])),
            start: 0,
            end: 11
        }
    );
    assert!(matches!(
        outcome(&mut app, &host, "kick"),
        CommandOutcome::Failed {
            failure: CommandFailure::MissingArgument(_),
            start: 4,
            end: 4
        }
    ));
}

/// `/help` lists only what the issuer may run; `/help name` describes a runnable command and
/// answers a forbidden one as an unknown one.
#[test]
fn help_lists_and_describes_only_runnable_commands() {
    let mut app = app();
    let guest = rights(&app, IdentityProvider::DevClient);
    assert_eq!(
        outcome(&mut app, &guest, "help"),
        CommandOutcome::Done(ReplyText::new(
            "mossholm.help.list",
            &["apart, boom, held, help, whoami"]
        ))
    );
    let host = rights(&app, IdentityProvider::LocalHost);
    assert_eq!(
        outcome(&mut app, &host, "help"),
        CommandOutcome::Done(ReplyText::new(
            "mossholm.help.list",
            // As many names as an argument holds, then the next one.
            &[
                "apart, boom, danger, grant, held, help, kick, particle, pvp, remember, revoke, role, scripts, sound",
                "vitals, whoami, why"
            ]
        ))
    );
    let forbidden = outcome(&mut app, &guest, "help kick");
    let unknown = outcome(&mut app, &guest, "help kock");
    assert!(matches!(
        &forbidden,
        CommandOutcome::Failed {
            failure: CommandFailure::Refused(text),
            ..
        } if text.key.as_str() == "mossholm.help.unknown"
    ));
    // The same reason, naming what was typed.
    let reason = |outcome: &CommandOutcome| match outcome {
        CommandOutcome::Failed {
            failure: CommandFailure::Refused(text),
            ..
        } => text.key.as_str().to_owned(),
        other => format!("{other:?}"),
    };
    assert_eq!(reason(&forbidden), reason(&unknown));
    assert_eq!(
        outcome(&mut app, &host, "help kick"),
        CommandOutcome::Done(ReplyText::new("mossholm.help.command", &["kick", "Kick"]))
    );
}

#[test]
fn whoami_names_the_role_and_no_player_before_it_exists() {
    let mut app = app();
    let guest = rights(&app, IdentityProvider::DevClient);
    assert_eq!(
        outcome(&mut app, &guest, "whoami"),
        CommandOutcome::Done(ReplyText::new("mossholm.whoami", &["player", ""]))
    );
}

/// The bucket: a burst, then one token per refill period, across the tick wrap-around.
#[test]
fn the_bucket_allows_a_burst_then_one_per_refill() {
    let limits = CommandLimits {
        max_bytes: 256,
        burst: 3,
        refill_ticks: 10,
        silence_after: 20,
    };
    let start = Tick(u32::MAX - 5);
    let mut limiter = CommandLimiter::new(start, &limits);
    for _ in 0..3 {
        assert!(limiter.take_token(start));
    }
    assert!(!limiter.take_token(start));
    assert_eq!(limiter.limited, 1);
    assert!(!limiter.take_token(Tick(start.0.wrapping_add(9))));
    assert!(limiter.take_token(Tick(start.0.wrapping_add(10))));
    assert!(!limiter.take_token(Tick(start.0.wrapping_add(10))));
    // A long silence refills up to the burst, never past it.
    let later = Tick(start.0.wrapping_add(1_000));
    for _ in 0..3 {
        assert!(limiter.take_token(later));
    }
    assert!(!limiter.take_token(later));
}

/// Review of D5-4: a handler that panics is answered as failed and the next command still
/// runs (a mod's handler must never unwind into the tick).
#[test]
fn a_panicking_handler_is_answered_as_failed() {
    let mut app = app();
    let guest = rights(&app, IdentityProvider::DevClient);
    assert_eq!(
        outcome(&mut app, &guest, "boom"),
        CommandOutcome::Failed {
            failure: CommandFailure::Refused(ReplyText::new("mossholm.command.failed", &[])),
            start: 0,
            end: 4
        }
    );
    assert!(matches!(
        outcome(&mut app, &guest, "whoami"),
        CommandOutcome::Done(_)
    ));
}

/// Review of D5-4: past `silence_after` refusals in a row a link is no longer answered (one
/// warning), until it takes a token again.
#[test]
fn a_flood_past_the_limit_is_silenced_until_it_slows_down() {
    let limits = CommandLimits {
        max_bytes: 256,
        burst: 1,
        refill_ticks: 100,
        silence_after: 3,
    };
    let mut limiter = CommandLimiter::new(Tick(0), &limits);
    assert!(limiter.take_token(Tick(0)));
    for _ in 0..3 {
        assert!(!limiter.take_token(Tick(1)));
        assert!(!limiter.silenced());
    }
    assert!(!limiter.take_token(Tick(1)));
    assert!(limiter.silenced());
    assert!(limiter.take_silence_warning());
    assert!(!limiter.take_silence_warning(), "warned once");
    assert!(limiter.take_token(Tick(100)));
    assert!(!limiter.silenced(), "answered again once it slows down");
}

/// Cheats count only in a world that allows them, for everyone, the host
/// included; the built-in rights allow none until the world's rules are read (fail closed).
#[test]
fn cheats_count_only_where_the_world_allows_them_the_host_included() {
    let mut app = app();
    let fly = |app: &App| {
        let server = app.world().resource::<ServerRights>();
        server.capabilities.id("mossholm.fly").unwrap()
    };
    let kick = |app: &App| {
        let server = app.world().resource::<ServerRights>();
        server.capabilities.id("mossholm.kick").unwrap()
    };
    assert!(!app.world().resource::<ServerRights>().cheats_allowed);
    let host = rights(&app, IdentityProvider::LocalHost);
    assert!(
        !host.capabilities.contains(fly(&app)),
        "a cheat without the world's leave"
    );
    assert!(host.capabilities.contains(kick(&app)), "not a cheat: kept");
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    let host = rights(&app, IdentityProvider::LocalHost);
    assert!(host.capabilities.contains(fly(&app)));
    // The default role holds no cheat either way.
    let guest = rights(&app, IdentityProvider::LanDevice);
    assert!(!guest.capabilities.contains(fly(&app)));
}

/// Both binaries apply the world's `allow_cheats` through `insert_world_rules`.
#[test]
fn the_worlds_rules_set_whether_cheats_count() {
    let mut app = app();
    let meta = |allow_cheats| crate::opening::WorldRules {
        allow_cheats,
        on_death: OnDeath::Keep,
        mode: None,
        cheats_used: false,
        next_player: None,
    };
    crate::insert_world_rules(&mut app, meta(true));
    assert!(app.world().resource::<ServerRights>().cheats_allowed);
    crate::insert_world_rules(&mut app, meta(false));
    assert!(!app.world().resource::<ServerRights>().cheats_allowed);
}

/// In a world without cheats nobody flies, the owner included and whatever `allow_flight`
/// says (flying is a cheat); a world that allows them lets the owner fly at every
/// level and, with `allow_flight`, the default role at its `max_fly_speed`.
#[test]
fn a_world_without_cheats_grants_no_flight() {
    use game_sim::{FLY_SPEED_MAX, MoveAbilities};

    let meta = |allow_cheats| crate::opening::WorldRules {
        allow_cheats,
        on_death: OnDeath::Keep,
        mode: None,
        cheats_used: false,
        next_player: None,
    };
    let mut app = app();
    crate::insert_default_role_flight(
        &mut app,
        crate::roles::DefaultRoleFlight {
            fly: true,
            max_fly_speed: 3,
        },
    );
    let abilities = |app: &App, provider| {
        let server = app.world().resource::<ServerRights>();
        crate::joining::move_abilities(server, &server.rights_of(provider))
    };
    crate::insert_world_rules(&mut app, meta(true));
    assert_eq!(
        abilities(&app, IdentityProvider::LocalHost),
        MoveAbilities {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
            noclip: true,
            inert: false,
            aloft: false,
        }
    );
    assert_eq!(
        abilities(&app, IdentityProvider::DevClient),
        MoveAbilities {
            fly: true,
            max_fly_speed: 3,
            noclip: false,
            inert: false,
            aloft: false,
        }
    );
    crate::insert_world_rules(&mut app, meta(false));
    for provider in [
        IdentityProvider::LocalHost,
        IdentityProvider::DevClient,
        IdentityProvider::LanDevice,
    ] {
        assert_eq!(
            abilities(&app, provider),
            MoveAbilities::default(),
            "{provider:?}"
        );
    }
}

/// A cheat command that succeeded marks the world; one that failed, or a command
/// that is not a cheat, does not.
#[test]
fn a_cheat_command_that_succeeded_marks_the_world() {
    use crate::cheats::CheatMark;
    let mut app = app();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    app.init_resource::<CheatMark>();
    let spec = |name: &str, capability: &str| CommandSpec {
        name: name.to_owned(),
        capability: capability.to_owned(),
        description: String::new(),
        args: Vec::new(),
    };
    app.add_command(
        spec("soar", "mossholm.fly"),
        |_: In<CommandCall>| -> CommandResult { Ok(ReplyText::new("ok", &[])) },
    )
    .add_command(
        spec("stall", "mossholm.fly"),
        |_: In<CommandCall>| -> CommandResult { Err(ReplyText::new("no", &[])) },
    )
    .add_command(
        spec("boot", "mossholm.kick"),
        |_: In<CommandCall>| -> CommandResult { Ok(ReplyText::new("ok", &[])) },
    );
    let host = rights(&app, IdentityProvider::LocalHost);
    let due = |app: &App| app.world().resource::<CheatMark>().is_due();
    outcome(&mut app, &host, "boot");
    assert!(!due(&app), "not a cheat");
    outcome(&mut app, &host, "stall");
    assert!(!due(&app), "a cheat that did nothing");
    outcome(&mut app, &host, "soar");
    assert!(due(&app));
}

/// A world whose database records a cheat used starts with the mark recorded,
/// so it is never sent again; one without starts unmarked.
#[test]
fn the_worlds_rules_carry_whether_a_cheat_was_used() {
    use crate::cheats::CheatMark;
    let mut app = app();
    let rules = |cheats_used| crate::opening::WorldRules {
        allow_cheats: true,
        on_death: OnDeath::Keep,
        mode: None,
        cheats_used,
        next_player: None,
    };
    crate::insert_world_rules(&mut app, rules(true));
    assert!(app.world().resource::<CheatMark>().is_recorded());
    crate::insert_world_rules(&mut app, rules(false));
    assert!(!app.world().resource::<CheatMark>().is_recorded());
}

/// Rights from stored grants. The host stays the owner whatever is stored; a
/// stored role counts, an unknown one is the default; grants count until their end; a cheat
/// granted counts only where the world allows cheats.
#[test]
fn rights_come_from_the_stored_role_and_grants() {
    use game_persistence::{StoredCapability, StoredGrants};
    let mut app = app();
    let grant = |name: &str, expires_ms| StoredCapability {
        name: name.to_owned(),
        expires_ms,
    };
    let stored = StoredGrants {
        role: Some("moderator".to_owned()),
        capabilities: vec![
            grant("mossholm.role.assign", Some(100)),
            grant("mossholm.fly", None),
            grant("mymod.gone", None),
        ],
    };
    let server = app.world().resource::<ServerRights>();
    let id = |name: &str| server.capabilities.id(name).unwrap();
    let host = server.rights_with(IdentityProvider::LocalHost, &stored, 50);
    assert_eq!(host.rank, OWNER_RANK);
    let guest = server.rights_with(IdentityProvider::LanDevice, &stored, 50);
    assert_eq!(guest.role, "moderator");
    assert!(guest.capabilities.contains(id("mossholm.role.assign")));
    assert!(
        !guest.capabilities.contains(id("mossholm.fly")),
        "no cheats here"
    );
    let later = server.rights_with(IdentityProvider::LanDevice, &stored, 100);
    assert!(
        !later.capabilities.contains(id("mossholm.role.assign")),
        "ended at its time"
    );
    let unknown = StoredGrants {
        role: Some("retired_role".to_owned()),
        capabilities: Vec::new(),
    };
    let default = server.rights_with(IdentityProvider::DevClient, &unknown, 0);
    assert_eq!((default.role.as_str(), default.rank), (PLAYER, 0));
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    let server = app.world().resource::<ServerRights>();
    let guest = server.rights_with(IdentityProvider::LanDevice, &stored, 50);
    assert!(
        guest
            .capabilities
            .contains(server.capabilities.id("mossholm.fly").unwrap())
    );
}

/// Review of D5-5b2: a grant that ends during the session stops counting at the link's next
/// command (computed again from what is stored), not at its next login.
#[test]
fn a_grant_that_ends_during_the_session_stops_counting_at_the_next_command() {
    use crate::session::LinkIdentity;
    use game_persistence::{IdentityKey, StoredCapability, StoredGrants};
    let mut app = app();
    let stored = StoredGrants {
        role: None,
        capabilities: vec![StoredCapability {
            name: "mossholm.kick".to_owned(),
            expires_ms: Some(1_000),
        }],
    };
    let server = app.world().resource::<ServerRights>();
    let kick = server.capabilities.id("mossholm.kick").unwrap();
    let rights = server.rights_with(IdentityProvider::DevClient, &stored, 500);
    assert!(rights.capabilities.contains(kick));
    assert_eq!(rights.until_ms, Some(1_000));
    let link = app
        .world_mut()
        .spawn((
            rights,
            StoredRights(stored),
            LinkIdentity(IdentityKey::dev_client(3)),
            CommandLimiter::new(game_sim::Tick(0), &CommandLimits::default()),
        ))
        .id();
    // Before its end: untouched.
    refresh_ended_rights(app.world_mut(), link, 999);
    assert!(
        app.world()
            .get::<Rights>(link)
            .unwrap()
            .capabilities
            .contains(kick)
    );
    // Through the dispatcher, with the real clock long past the end.
    app.world_mut().resource_mut::<FrameCommands>().push(
        link,
        1,
        game_protocol::CommandLine::new("kick someone").unwrap(),
    );
    dispatch_commands(app.world_mut());
    let rights = app.world().get::<Rights>(link).unwrap();
    assert!(
        !rights.capabilities.contains(kick),
        "an ended grant still counted"
    );
    assert_eq!(rights.until_ms, None);
}

/// A configured admin is at least admin whatever its stored role; anyone else,
/// and the host, are unchanged.
#[test]
fn a_configured_admin_is_at_least_admin() {
    use game_persistence::StoredGrants;
    use game_protocol::PlayerId;
    let mut app = app();
    let admin = PlayerId::new(7).unwrap();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .initial_admins
        .insert(admin);
    let server = app.world().resource::<ServerRights>();
    let none = StoredGrants::default();
    let listed = server.rights_for(IdentityProvider::DevClient, Some(admin), &none, 0);
    assert_eq!(listed.role, crate::roles::ADMIN);
    let other = server.rights_for(IdentityProvider::DevClient, PlayerId::new(8), &none, 0);
    assert_eq!(other.role, PLAYER);
    let host = server.rights_for(IdentityProvider::LocalHost, Some(admin), &none, 0);
    assert_eq!(host.rank, OWNER_RANK);
}

/// Review of D5-5c2a: `admins` reaches the server's rights only through
/// `insert_initial_admins`, and only for numbers this world already gave (a number not given
/// yet would make admin whoever joins next).
#[test]
fn the_configured_admins_are_the_worlds_players_only() {
    use game_protocol::PlayerId;
    let mut app = app();
    let config = crate::ServerConfig::from_env(&|_| None).unwrap().config;
    let mut config = config;
    config.admins.value = AdminList(vec![1, 5]);
    let rules = |next: u32| crate::opening::WorldRules {
        allow_cheats: false,
        on_death: OnDeath::Keep,
        mode: None,
        cheats_used: false,
        next_player: PlayerId::new(next),
    };
    crate::insert_initial_admins(&mut app, &config, rules(3));
    let admins = &app.world().resource::<ServerRights>().initial_admins;
    assert_eq!(admins.iter().map(|p| p.get()).collect::<Vec<_>>(), [1]);
    crate::insert_initial_admins(&mut app, &config, rules(9));
    let admins = &app.world().resource::<ServerRights>().initial_admins;
    assert_eq!(admins.iter().map(|p| p.get()).collect::<Vec<_>>(), [1, 5]);
}

/// The floor holds through the refresh of an ended grant (which finds the link's player).
#[test]
fn a_configured_admin_stays_admin_when_a_grant_ends() {
    use crate::session::{LinkIdentity, SessionPlayer};
    use game_persistence::{IdentityKey, PlayerSession, StoredCapability, StoredGrants};
    use game_protocol::PlayerId;
    use lightyear::prelude::{ControlledBy, Lifetime};
    let mut app = app();
    let player = PlayerId::new(7).unwrap();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .initial_admins
        .insert(player);
    let stored = StoredGrants {
        role: None,
        capabilities: vec![StoredCapability {
            name: "mossholm.kick".to_owned(),
            expires_ms: Some(1),
        }],
    };
    let rights = app.world().resource::<ServerRights>().rights_for(
        IdentityProvider::DevClient,
        Some(player),
        &stored,
        0,
    );
    assert_eq!(rights.role, crate::roles::ADMIN);
    let link = app
        .world_mut()
        .spawn((
            rights,
            StoredRights(stored),
            LinkIdentity(IdentityKey::dev_client(7)),
            CommandLimiter::new(game_sim::Tick(0), &CommandLimits::default()),
        ))
        .id();
    app.world_mut().spawn((
        SessionPlayer {
            player,
            session: PlayerSession::FIRST,
        },
        ControlledBy {
            owner: link,
            lifetime: Lifetime::SessionBased,
        },
    ));
    refresh_ended_rights(app.world_mut(), link, 10);
    let rights = app.world().get::<Rights>(link).unwrap();
    assert_eq!(
        rights.role,
        crate::roles::ADMIN,
        "the floor lost at the refresh"
    );
    assert_eq!(rights.until_ms, None);
}

/// ADR 0041 (review of I1-I2): an editor's rights come from its role: a visitor may neither
/// build nor interact, a player both; unknown rights, or no server rights, allow nothing.
#[test]
fn edit_rights_follow_the_role_and_fail_closed() {
    use game_persistence::StoredGrants;
    let app = app();
    let server = app.world().resource::<ServerRights>();
    let visitor = server.rights_with(
        IdentityProvider::DevClient,
        &StoredGrants {
            role: Some("visitor".to_owned()),
            capabilities: Vec::new(),
        },
        0,
    );
    let player = server.rights_of(IdentityProvider::DevClient);
    let plain = game_content::modes::ModeRules::default();
    // A mode takes each away, and gives neither.
    let looks = game_content::modes::ModeRules {
        builds: false,
        ..plain.clone()
    };
    assert_eq!(
        crate::rights::edit_rights(Some(server), Some(&player), &looks),
        (false, true)
    );
    assert_eq!(
        crate::rights::edit_rights(Some(server), Some(&visitor), &plain),
        (false, false)
    );
    assert_eq!(
        crate::rights::edit_rights(Some(server), Some(&player), &plain),
        (true, true)
    );
    assert_eq!(
        crate::rights::edit_rights(Some(server), None, &plain),
        (false, false)
    );
    assert_eq!(
        crate::rights::edit_rights(None, Some(&player), &plain),
        (false, false)
    );
}

/// Failed before: the roles and grants an earlier run stored for a development client counted on
/// a server where anybody on the network can take its identity.
#[test]
fn an_identity_anybody_can_claim_gives_no_right_above_the_default_role() {
    use game_persistence::{StoredCapability, StoredGrants};
    use game_protocol::PlayerId;
    let mut app = app();
    let player = PlayerId::new(7).unwrap();
    let holding = |role: &str| StoredGrants {
        role: Some(role.to_owned()),
        capabilities: vec![StoredCapability {
            name: "mossholm.kick".to_owned(),
            expires_ms: Some(50),
        }],
    };
    let mut server = app.world_mut().resource_mut::<ServerRights>();
    server.initial_admins.insert(player);
    let rights = |server: &ServerRights, provider, role: &str| {
        server.rights_for(provider, Some(player), &holding(role), 0)
    };
    let default = server.rights_of(IdentityProvider::DevClient);
    let trusted = rights(&server, IdentityProvider::DevClient, crate::roles::ADMIN);
    assert_eq!(trusted.role, crate::roles::ADMIN);

    server.forgeable_identities = true;
    for role in [crate::roles::ADMIN, crate::roles::MODERATOR, "gone"] {
        assert_eq!(
            rights(&server, IdentityProvider::DevClient, role),
            default,
            "{role}"
        );
    }
    // A role that takes rights away still does.
    let visitor = rights(&server, IdentityProvider::DevClient, "visitor");
    assert_eq!(visitor.role, "visitor");
    // The host's link and a guest its host signed for are proven otherwise.
    let host = rights(&server, IdentityProvider::LocalHost, PLAYER);
    assert_eq!(host.rank, OWNER_RANK);
    let guest = rights(
        &server,
        IdentityProvider::LanDevice,
        crate::roles::MODERATOR,
    );
    assert_eq!(guest.role, crate::roles::ADMIN);
}
