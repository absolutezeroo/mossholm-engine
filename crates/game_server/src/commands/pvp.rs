//! `/pvp [on|off|follow]` (capability `mossholm.pvp`; ADR 0101): says whether players may harm one another in this world, or
//! has it be so from then on. A rule of the world and no cheat: it gives nobody anything. Typed in a realm beside the main
//! one, it is of that realm, and `follow` undoes it there.

use crate::realm::EachOwn;
use bevy::prelude::*;
use game_persistence::MetaKey;
use game_protocol::ReplyText;

use super::follow::{FOLLOW, follow};
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::between_players::PlayersHarmPlayers;
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::PVP;
use crate::world::ChunkSaves;

/// What it may be, the place of the first word being the constant below.
const STATES: [&str; 3] = ["on", "off", FOLLOW];
const ON: usize = 0;
const FOLLOWS: usize = 2;

pub(super) fn register(app: &mut App) {
    let states = STATES.map(str::to_owned).to_vec();
    app.add_command(
        CommandSpec {
            name: "pvp".to_owned(),
            description: "Say whether players may harm one another, or change it".to_owned(),
            capability: PVP.to_owned(),
            args: vec![ArgSpec::optional("state", ArgKind::Choice(states))],
        },
        pvp,
    );
}

fn pvp(
    In(call): In<CommandCall>,
    (own, mut rules): (OwnPlayer<'_, '_>, EachOwn<'_, '_, PlayersHarmPlayers>),
    (mut saves, mut commands): (ResMut<'_, ChunkSaves>, Commands<'_, '_>),
) -> CommandResult {
    let realm = own.realm(&call);
    if call.args.first() == Some(&ArgValue::Choice(FOLLOWS)) {
        return follow(
            &mut commands,
            &mut saves,
            realm,
            MetaKey::PlayersHarmPlayers,
        );
    }
    // An argument left out is there too, as `Absent`: only a state that is said changes anything.
    let asked = match call.args.first() {
        Some(&ArgValue::Choice(state)) => Some(state == ON),
        _ => None,
    };
    let mut harm = false;
    if let Some(mut rule) = rules.get_mut(realm) {
        if let Some(asked) = asked
            && !rule.change(asked, realm, &mut saves)
        {
            return Err(ReplyText::new("mossholm.saves.halted", &[]));
        }
        harm = rule.0;
    }
    if asked.is_some() {
        rules.is_its_own(realm);
    }
    let key = if harm {
        "mossholm.pvp.on"
    } else {
        "mossholm.pvp.off"
    };
    Ok(ReplyText::new(key, &[]))
}

#[cfg(test)]
mod tests {
    use crate::realm::MainState as _;
    use game_persistence::IdentityProvider;
    use game_protocol::{CommandFailure, CommandOutcome};

    use super::super::{Issuer, ServerRights, plugin, run_as};
    use super::*;

    /// The answer's key; `None` for a command that is not there, or that one may not run.
    fn run_by(app: &mut App, provider: IdentityProvider, line: &str) -> Option<String> {
        let rights = app.world().resource::<ServerRights>().rights_of(provider);
        match run_as(app.world_mut(), Issuer::Console, &rights, line, 256) {
            CommandOutcome::Done(text)
            | CommandOutcome::Failed {
                failure: CommandFailure::Refused(text),
                ..
            } => Some(text.key.as_str().to_owned()),
            CommandOutcome::Failed { .. } => None,
        }
    }

    fn server_app() -> App {
        let mut app = App::new();
        app.add_plugins(plugin)
            .init_resource::<crate::session::Sessions>()
            .init_resource::<ChunkSaves>()
            .init_main::<PlayersHarmPlayers>();
        app
    }

    /// No cheat: a world whose cheats are not allowed has the command.
    #[test]
    fn an_operator_says_whether_players_harm_one_another() {
        let mut app = server_app();
        let mut answers = |line| run_by(&mut app, IdentityProvider::LocalHost, line);
        let [on, off] = ["mossholm.pvp.on", "mossholm.pvp.off"].map(|key| Some(key.to_owned()));
        assert_eq!(answers("pvp"), off);
        assert_eq!(answers("pvp on"), on);
        assert_eq!(answers("pvp"), on);
        assert_eq!(answers("pvp maybe"), None);
        assert_eq!(answers("pvp"), on);
        assert_eq!(answers("pvp off"), off);
        assert_eq!(answers("pvp"), off);
    }

    #[test]
    fn it_is_said_only_with_the_right_and_where_it_is_saved() {
        let mut app = server_app();
        assert_eq!(
            run_by(&mut app, IdentityProvider::DevClient, "pvp on"),
            None
        );
        let harm = |app: &App| app.world().main_state::<PlayersHarmPlayers>().unwrap().0;
        assert!(!harm(&app));
        app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
        let halted = run_by(&mut app, IdentityProvider::LocalHost, "pvp on");
        assert_eq!(halted.as_deref(), Some("mossholm.saves.halted"));
        assert!(!harm(&app));
    }
}
