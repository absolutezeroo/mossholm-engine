//! The built-in commands everyone may run (capability `mossholm.basic`): `/help [command]` and
//! `/whoami`. Their replies are message keys the client renders (`mossholm.help.list`,
//! `mossholm.help.command`, `mossholm.help.unknown`, `mossholm.whoami`, and `mossholm.whoami.console` for the
//! operator console).

use bevy::prelude::*;
use game_protocol::{MAX_REPLY_ARG_BYTES, MAX_REPLY_ARGS, ReplyText};

use super::{AppCommandExt, BASIC, CommandCall, CommandRegistry, CommandResult, ServerRights};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::session::{LinkControls, SessionPlayer};

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "help".to_owned(),
            description: "List the commands you may run, or describe one".to_owned(),
            capability: BASIC.to_owned(),
            args: vec![ArgSpec::optional("command", ArgKind::Word)],
        },
        help,
    )
    .add_command(
        CommandSpec {
            name: "whoami".to_owned(),
            description: "Show your role and player number".to_owned(),
            capability: BASIC.to_owned(),
            args: Vec::new(),
        },
        whoami,
    );
}

/// `/help`: the names of the commands the issuer may run, packed into the reply's arguments
/// (each at most `MAX_REPLY_ARG_BYTES`, comma separated); `/help name`: its description, or,
/// for a command it may not run, the same answer as for one that does not exist.
fn help(
    In(call): In<CommandCall>,
    registry: Res<'_, CommandRegistry>,
    rights: Res<'_, ServerRights>,
) -> CommandResult {
    let runnable = |spec: &CommandSpec| rights.may_run(&call.rights, spec);
    if let Some(ArgValue::Word(name)) = call.args.first() {
        return match registry.specs().get(name).filter(|spec| runnable(spec)) {
            Some(spec) => Ok(ReplyText::new(
                "mossholm.help.command",
                &[&spec.name, &spec.description],
            )),
            None => Err(ReplyText::new("mossholm.help.unknown", &[name])),
        };
    }
    let mut packed: Vec<String> = Vec::new();
    for spec in registry.specs().iter().filter(|spec| runnable(spec)) {
        let fits = packed
            .last()
            .is_some_and(|last| last.len() + 2 + spec.name.len() <= MAX_REPLY_ARG_BYTES);
        if fits {
            if let Some(last) = packed.last_mut() {
                last.push_str(", ");
                last.push_str(&spec.name);
            }
        } else if packed.len() < MAX_REPLY_ARGS {
            packed.push(spec.name.clone());
        } else {
            // More names than a reply holds: the rest are left out (`/help name` still works).
            break;
        }
    }
    let args: Vec<&str> = packed.iter().map(String::as_str).collect();
    Ok(ReplyText::new("mossholm.help.list", &args))
}

/// `/whoami`: the issuer's role and player number (none before its player exists); the
/// operator console (step D5-6) is told it is the console (its role, no player).
fn whoami(
    In(call): In<CommandCall>,
    links: Query<'_, '_, &LinkControls>,
    players: Query<'_, '_, &SessionPlayer>,
) -> CommandResult {
    let Some(link) = call.link() else {
        return Ok(ReplyText::new(
            "mossholm.whoami.console",
            &[&call.rights.role],
        ));
    };
    let player = links
        .get(link)
        .ok()
        .and_then(|controls| controls.iter().find_map(|entity| players.get(entity).ok()))
        .map(|session| session.player.get().to_string())
        .unwrap_or_default();
    Ok(ReplyText::new(
        "mossholm.whoami",
        &[&call.rights.role, &player],
    ))
}
