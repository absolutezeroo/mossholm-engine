//! `/particle <effect> [x y z]` (capability `mossholm.particles`; ADR 0083): those near see an effect of
//! particles start, over the issuer or in the block asked for. The effects are in the looks of the
//! packs, which the server does not read: a client whose packs lack it shows nothing.

use bevy::prelude::*;
use game_protocol::{EffectName, ParticlesStarted, ReplyText, StartsAt};
use game_sim::SimPos;
use game_voxel::{BlockPos, SubBlockPos};

use super::fluid::feet;
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::effects::ParticlesAsked;
use crate::realm::Realms;
use crate::roles::PARTICLES;

/// The farthest a block may be, on each axis: past any world.
const FARTHEST: i64 = 1 << 26;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "particle".to_owned(),
            description: "Start an effect of particles, here or in a block".to_owned(),
            capability: PARTICLES.to_owned(),
            args: name_and_place("effect"),
        },
        particle,
    );
}

/// A name, and where: a block, or nothing for over the issuer's head.
pub(super) fn name_and_place(name: &str) -> Vec<ArgSpec> {
    let (min, max) = (-FARTHEST, FARTHEST);
    let axes = ["x", "y", "z"].map(|axis| ArgSpec::optional(axis, ArgKind::Integer { min, max }));
    let name = ArgSpec::required(name, ArgKind::Word);
    std::iter::once(name).chain(axes).collect()
}

/// The place [`name_and_place`] asks for.
pub(super) fn place(
    call: &CommandCall,
    own: &OwnPlayer<'_, '_>,
    players: &Query<'_, '_, &SimPos>,
) -> Result<StartsAt, ReplyText> {
    let axes: Vec<i32> = (call.args.iter().skip(1))
        .filter_map(|arg| match arg {
            ArgValue::Integer(axis) => i32::try_from(*axis).ok(),
            _ => None,
        })
        .collect();
    match *axes.as_slice() {
        [x, y, z] => Ok(StartsAt::Block(BlockPos::new(x, y, z))),
        [] => {
            let no_player = "mossholm.particle.no_player";
            let feet = feet(call, own, players, no_player)?;
            // Over the head, in the middle of the cell.
            let over =
                SubBlockPos::from_block(BlockPos::new(feet.x, feet.y.saturating_add(2), feet.z));
            let half = SubBlockPos::from_block(BlockPos::new(1, 1, 1)).x / 2;
            Ok(StartsAt::Point(SubBlockPos {
                x: over.x.saturating_add(half),
                y: over.y.saturating_add(half),
                z: over.z.saturating_add(half),
            }))
        }
        _ => Err(ReplyText::new("mossholm.particle.place", &[])),
    }
}

fn particle(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    players: Query<'_, '_, &SimPos>,
    mut asked: Realms<'_, '_, &'static mut ParticlesAsked>,
) -> CommandResult {
    let word = match call.args.first() {
        Some(ArgValue::Word(word)) => word.as_str(),
        _ => "",
    };
    let effect = EffectName::new(word)
        .ok_or_else(|| ReplyText::new("mossholm.particle.unknown", &[word]))?;
    let at = place(&call, &own, &players)?;
    let started = (asked.get_mut(own.realm(&call)))
        .is_some_and(|mut asked| asked.ask(ParticlesStarted { effect, at }));
    if !started {
        return Err(ReplyText::new("mossholm.particle.too_many", &[]));
    }
    Ok(ReplyText::new("mossholm.particle.started", &[word]))
}

#[cfg(test)]
pub(super) mod tests {
    use crate::realm::MainState as _;
    use game_persistence::IdentityProvider;
    use game_protocol::{CommandFailure, CommandOutcome};

    use super::super::{Issuer, ServerRights, plugin, run_as};
    use super::*;
    use crate::session::Sessions;

    pub fn said(app: &mut App, provider: IdentityProvider, line: &str) -> String {
        let rights = app.world().resource::<ServerRights>().rights_of(provider);
        match run_as(app.world_mut(), Issuer::Console, &rights, line, 256) {
            CommandOutcome::Done(text)
            | CommandOutcome::Failed {
                failure: CommandFailure::Refused(text),
                ..
            } => text.key.as_str().to_owned(),
            CommandOutcome::Failed { failure, .. } => format!("{failure:?}"),
        }
    }

    #[test]
    fn it_starts_where_it_is_told_by_who_may() {
        let mut app = App::new();
        app.add_plugins(plugin)
            .init_resource::<Sessions>()
            .init_main::<ParticlesAsked>();
        let owner = IdentityProvider::LocalHost;
        for (line, key) in [
            ("particle a:b 1 2 3", "started"),
            ("particle nowhere 1 2 3", "unknown"),
            ("particle a:b 1 2", "place"),
            // The console stands nowhere.
            ("particle a:b", "no_player"),
        ] {
            let key = format!("mossholm.particle.{key}");
            assert_eq!(said(&mut app, owner, line), key, "{line}");
        }
        let started = ParticlesStarted {
            effect: EffectName::new("a:b").unwrap(),
            at: StartsAt::Block(BlockPos::new(1, 2, 3)),
        };
        assert!(
            app.world()
                .main_state::<ParticlesAsked>()
                .unwrap()
                .is(&[started])
        );
        let other = said(&mut app, IdentityProvider::LanDevice, "particle a:b 1 2 3");
        assert_eq!(other, "UnknownCommand");
    }
}
