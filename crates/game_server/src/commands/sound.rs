//! `/sound <sound> [x y z]` (capability `mossholm.sounds`; ADR 0084): those near hear a sound, from over
//! the issuer or from the block asked for. The sounds are in the looks of the packs, which the server does
//! not read: a client whose packs lack it hears nothing.

use bevy::prelude::*;
use game_protocol::{ReplyText, SoundName, SoundStarted};
use game_sim::SimPos;

use super::particle::{name_and_place, place};
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgValue, CommandSpec};
use crate::effects::SoundsAsked;
use crate::realm::Realms;
use crate::roles::SOUNDS;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "sound".to_owned(),
            description: "Start a sound, here or in a block".to_owned(),
            capability: SOUNDS.to_owned(),
            args: name_and_place("sound"),
        },
        sound,
    );
}

fn sound(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    players: Query<'_, '_, &SimPos>,
    mut asked: Realms<'_, '_, &'static mut SoundsAsked>,
) -> CommandResult {
    let word = match call.args.first() {
        Some(ArgValue::Word(word)) => word.as_str(),
        _ => "",
    };
    let sound =
        SoundName::new(word).ok_or_else(|| ReplyText::new("mossholm.sound.unknown", &[word]))?;
    let at = place(&call, &own, &players)?;
    let started = (asked.get_mut(own.realm(&call)))
        .is_some_and(|mut asked| asked.ask(SoundStarted { sound, at }));
    if !started {
        return Err(ReplyText::new("mossholm.sound.too_many", &[]));
    }
    Ok(ReplyText::new("mossholm.sound.started", &[word]))
}

#[cfg(test)]
mod tests {
    use crate::realm::MainState as _;
    use game_persistence::IdentityProvider;
    use game_protocol::StartsAt;
    use game_voxel::BlockPos;

    use super::super::particle::tests::said;
    use super::super::plugin;
    use super::*;
    use crate::session::Sessions;

    #[test]
    fn it_starts_where_it_is_told_by_who_may() {
        let mut app = App::new();
        app.add_plugins(plugin)
            .init_resource::<Sessions>()
            .init_main::<SoundsAsked>();
        let owner = IdentityProvider::LocalHost;
        for (line, key) in [
            ("sound a:b 1 2 3", "sound.started"),
            ("sound nowhere 1 2 3", "sound.unknown"),
            ("sound a:b 1 2", "particle.place"),
            ("sound a:b", "particle.no_player"),
        ] {
            assert_eq!(
                said(&mut app, owner, line),
                format!("mossholm.{key}"),
                "{line}"
            );
        }
        let started = SoundStarted {
            sound: SoundName::new("a:b").unwrap(),
            at: StartsAt::Block(BlockPos::new(1, 2, 3)),
        };
        assert!(
            app.world()
                .main_state::<SoundsAsked>()
                .unwrap()
                .is(&[started])
        );
        let other = said(&mut app, IdentityProvider::LanDevice, "sound a:b 1 2 3");
        assert_eq!(other, "UnknownCommand");
    }
}
