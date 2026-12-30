//! `/scripts reload|profile|storage|clear` (capability `mossholm.scripts`; ADR 0050): the packs' scripts read
//! again without a restart, what they cost since last asked, what their packs keep and forgetting it, each
//! one's in the server's log.
//! And the mods' own `/name` commands, which everyone may run: registered as the scripts add
//! them, each handing what was typed to its script.

use bevy::log::warn;
use bevy::prelude::*;
use game_protocol::ReplyText;
use game_script::ScriptStats;
use lightyear::prelude::ControlledBy;

use super::{
    AppCommandExt, BASIC, CommandCall, CommandRegistry, CommandResult, Handler, Rights,
    ServerRights, dispatch_commands,
};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::SCRIPTS;
use crate::schedule::ServerSet;
use crate::scripts::{CommandsTypedEvent, ModCommands, Modding, Unable};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};

const ACTIONS: [&str; 4] = ["reload", "profile", "storage", "clear"];
/// Their places among [`ACTIONS`].
const RELOAD: usize = 0;
const STORAGE: usize = 2;
const CLEAR: usize = 3;

pub(super) fn register(app: &mut App) {
    let actions = ACTIONS.map(str::to_owned).to_vec();
    app.add_command(
        CommandSpec {
            name: "scripts".to_owned(),
            description: "Load the mods' scripts again, say what they cost or what they keep"
                .to_owned(),
            capability: SCRIPTS.to_owned(),
            args: vec![
                ArgSpec::required("action", ArgKind::Choice(actions)),
                // A script for `profile`, a pack for `storage` and `clear`.
                ArgSpec::optional("name", ArgKind::Rest),
            ],
        },
        scripts,
    );
    app.add_systems(
        Update,
        // Before the dispatcher, and so before `follow_rights` and the names told, which read
        // the rights it marks.
        register_mod_commands
            .before(dispatch_commands)
            .before(crate::session::follow_rights)
            .in_set(ServerSet::Commands),
    );
}

/// Why a script could not be asked, in words for who typed.
fn refused(why: Unable) -> ReplyText {
    let key = match why {
        Unable::NoScripts => "mossholm.scripts.none",
        Unable::Busy => "mossholm.scripts.busy",
        Unable::Stopped => "mossholm.scripts.stopped",
    };
    ReplyText::new(key, &[])
}

/// Puts the scripts' commands in the registry, in place of those there before.
fn register_mod_commands(
    mods: Option<Res<'_, ModCommands>>,
    mut registry: ResMut<'_, CommandRegistry>,
    mut links: Query<'_, '_, &mut Rights>,
    mut registered: Local<'_, Vec<(String, Handler)>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(mods) = mods.filter(|mods| mods.is_changed()) else {
        return;
    };
    for (name, handler) in registered.drain(..) {
        registry.specs.remove(&name);
        registry.handlers.remove(&name);
        commands.unregister_system(handler);
    }
    for (script, name) in &mods.0 {
        let spec = CommandSpec {
            name: name.clone(),
            description: "A mod's command".to_owned(),
            capability: BASIC.to_owned(),
            args: vec![ArgSpec::optional("args", ArgKind::Rest)],
        };
        if let Err(error) = registry.specs.register(spec) {
            warn!(script = %script, "command left out: {error}");
            continue;
        }
        let (script, name) = (script.clone(), name.clone());
        let typed_name = name.clone();
        let handler = commands.register_system(
            move |In(call): In<CommandCall>,
                  server: Res<'_, ServerRights>,
                  sessions: Res<'_, Sessions>,
                  identities: Query<'_, '_, &LinkIdentity>,
                  controlled: Query<'_, '_, &ControlledBy>,
                  players: Query<'_, '_, &SessionPlayer>,
                  mut modding: Modding<'_>|
                  -> CommandResult {
                let player = call
                    .link()
                    .and_then(|link| {
                        sessions.player_of_link(link, identities.get(link).ok(), |entity| {
                            controlled.get(entity).ok().map(|by| by.owner)
                        })
                    })
                    .and_then(|entity| players.get(entity).ok())
                    .ok_or_else(|| ReplyText::new("mossholm.scripts.no_player", &[]))?;
                let args = match call.args.first() {
                    Some(ArgValue::Rest(args)) => args.clone(),
                    _ => String::new(),
                };
                let admin = (server.capabilities.id(SCRIPTS))
                    .is_some_and(|id| call.rights.capabilities.contains(id));
                let typed = CommandsTypedEvent {
                    player: player.player.get(),
                    name: typed_name.clone(),
                    args,
                    admin,
                };
                modding.typed(&script, typed).map_err(refused)?;
                Ok(ReplyText::new("mossholm.scripts.sent", &[&typed_name]))
            },
        );
        registry.handlers.insert(name.clone(), handler);
        registered.push((name, handler));
    }
    // Their completion lists follow their rights: said again with the new names.
    for mut rights in &mut links {
        rights.set_changed();
    }
}

fn scripts(In(call): In<CommandCall>, mut modding: Modding<'_>) -> CommandResult {
    let only = match call.args.get(1) {
        Some(ArgValue::Rest(name)) => Some(name.trim()).filter(|name| !name.is_empty()),
        _ => None,
    };
    match call.args.first() {
        Some(&ArgValue::Choice(RELOAD)) => {
            modding.reload().map_err(refused)?;
            return Ok(ReplyText::new("mossholm.scripts.reloading", &[]));
        }
        Some(&ArgValue::Choice(STORAGE)) => return storage(&modding, only),
        Some(&ArgValue::Choice(CLEAR)) => return clear(&mut modding, only),
        _ => {}
    }
    let cost = modding.profile(only).map_err(refused)?;
    if let Some(name) = only {
        return Ok(match cost.one {
            Some(stats) => said_of_one(&stats),
            None => ReplyText::new("mossholm.scripts.unknown", &[name]),
        });
    }
    let args = [
        cost.scripts.to_string(),
        cost.events.to_string(),
        cost.steps.to_string(),
        cost.waiting.to_string(),
        cost.dropped.to_string(),
        cost.refused.to_string(),
        cost.stopped.to_string(),
    ];
    let args = args.each_ref().map(String::as_str);
    Ok(ReplyText::new("mossholm.scripts.profile", &args))
}

/// How much the packs keep, or `only` that one.
fn storage(modding: &Modding<'_>, only: Option<&str>) -> CommandResult {
    let all = modding.stored(only).map_err(refused)?;
    let keys: usize = all.iter().map(|stored| stored.keys).sum();
    let bytes: usize = all.iter().map(|stored| stored.bytes).sum();
    let (keys, bytes) = (keys.to_string(), bytes.to_string());
    Ok(match only {
        Some(pack) if all.is_empty() => ReplyText::new("mossholm.scripts.keeps_nothing", &[pack]),
        Some(pack) => ReplyText::new("mossholm.scripts.storage_one", &[pack, &keys, &bytes]),
        None => {
            let packs = all.len().to_string();
            ReplyText::new("mossholm.scripts.storage", &[&packs, &keys, &bytes])
        }
    })
}

/// Forgets what one pack keeps: never all of them at once.
fn clear(modding: &mut Modding<'_>, pack: Option<&str>) -> CommandResult {
    let Some(pack) = pack else {
        return Err(ReplyText::new("mossholm.scripts.clear_which", &[]));
    };
    Ok(match modding.clear_storage(pack).map_err(refused)? {
        Some(keys) => ReplyText::new("mossholm.scripts.cleared", &[pack, &keys.to_string()]),
        None => ReplyText::new("mossholm.scripts.keeps_nothing", &[pack]),
    })
}

/// What one script cost and lost, or why it is stopped.
fn said_of_one(stats: &ScriptStats) -> ReplyText {
    let refused: u64 = stats.refused.iter().map(|(_, count)| count).sum();
    let (events, dropped) = (stats.events.to_string(), stats.dropped.to_string());
    let refused = refused.to_string();
    if let Some(why) = &stats.stopped {
        let args = [&*stats.script, why, &*events, &*dropped, &*refused];
        return ReplyText::new("mossholm.scripts.one_stopped", &args);
    }
    let (steps, waiting) = (stats.steps.to_string(), stats.waiting.to_string());
    let oldest = format!(
        "{}.{}",
        stats.oldest_ms / 1000,
        stats.oldest_ms % 1000 / 100
    );
    // The command refused the most; the log has them all.
    let most = (stats.refused.first()).map_or_else(
        || "-".to_owned(),
        |(command, count)| format!("{command} x{count}"),
    );
    let waits = format!("{waiting} ({oldest} s)");
    let args = [
        &*stats.script,
        &*events,
        &*steps,
        &*waits,
        &*dropped,
        &*refused,
        &*most,
    ];
    ReplyText::new("mossholm.scripts.one", &args)
}

#[cfg(test)]
mod tests {
    use game_persistence::IdentityProvider;

    use super::super::particle::tests::said;
    use super::super::plugin;
    use super::*;
    use crate::session::Sessions;

    #[test]
    fn a_server_without_scripts_says_so() {
        let mut app = App::new();
        app.add_plugins(plugin).init_resource::<Sessions>();
        let owner = IdentityProvider::LocalHost;
        for line in [
            "scripts profile",
            "scripts reload",
            "scripts storage",
            "scripts clear ns",
        ] {
            assert_eq!(
                said(&mut app, owner, line),
                "mossholm.scripts.none",
                "{line}"
            );
        }
        // Never every pack's at once.
        let all = said(&mut app, owner, "scripts clear");
        assert_eq!(all, "mossholm.scripts.clear_which");
    }
}
