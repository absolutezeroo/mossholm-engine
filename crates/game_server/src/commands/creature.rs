//! `/creature <kind> [count] [x y z]` (capability `mossholm.creature`, a cheat; ADR 0096): puts creatures in
//! the world, on the ground around the issuer or around a place. The kind is named by its full name, or by the
//! part after the namespace when one kind alone has it. Many are spread: each has room of its own. They stay with
//! the world as any other; `/creature_remove <within> [kind]` takes those around the issuer out of it for good.
//! `/creature_region <kind> [missing]` says how many live in the region of the issuer (ADR 0105), or sets how many are
//! missing there.

use bevy::prelude::*;
use game_content::creatures::POPULATION_MOST_RANGE;
use game_protocol::ReplyText;
use game_sim::{Blocks, Bodies, SimPos};
use game_voxel::BlockPos;

use super::fluid::feet;
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::creatures::{CreatureLimits, Creatures, Kinds, Land, NotMade, WorldSpawns, floor_near};
use crate::realm::{RealmBlocks, RealmFile, Realms};
use crate::roles::CREATURE;
use crate::world::ChunkGenerator;

/// The most one command asks for.
const MAX_MADE: i64 = 500;
/// The farthest a place may be, on each axis: past any world.
const FARTHEST: i64 = 1 << 26;
/// How far around the issuer creatures are taken away at most, in blocks.
const MAX_REMOVED_WITHIN: i64 = 256;
/// How far apart those of one command stand, in blocks, about.
const APART: f32 = 1.7;

pub(super) fn register(app: &mut App) {
    let count = ArgKind::Integer {
        min: 1,
        max: MAX_MADE,
    };
    let (min, max) = (-FARTHEST, FARTHEST);
    let axes = ["x", "y", "z"].map(|axis| ArgSpec::optional(axis, ArgKind::Integer { min, max }));
    let mut args = vec![
        ArgSpec::required("kind", ArgKind::Word),
        ArgSpec::optional("count", count),
    ];
    args.extend(axes);
    app.add_command(
        CommandSpec {
            name: "creature".to_owned(),
            description: "Put creatures here or in a place".to_owned(),
            capability: CREATURE.to_owned(),
            args,
        },
        creature,
    );
    let within = ArgKind::Integer {
        min: 1,
        max: MAX_REMOVED_WITHIN,
    };
    app.add_command(
        CommandSpec {
            name: "creature_remove".to_owned(),
            description: "Take the creatures around you out of the world".to_owned(),
            capability: CREATURE.to_owned(),
            args: vec![
                ArgSpec::required("within", within),
                ArgSpec::optional("kind", ArgKind::Word),
            ],
        },
        creature_remove,
    );
    let missing = ArgKind::Integer {
        min: 0,
        max: i64::from(*POPULATION_MOST_RANGE.end()),
    };
    app.add_command(
        CommandSpec {
            name: "creature_region".to_owned(),
            description: "How many of a kind live in this region, or how many are missing"
                .to_owned(),
            capability: CREATURE.to_owned(),
            args: vec![
                ArgSpec::required("kind", ArgKind::Word),
                ArgSpec::optional("missing", missing),
            ],
        },
        creature_region,
    );
}

/// What says how many of a kind live in a region of a realm.
type CountedLand = (
    Option<&'static RealmFile>,
    Option<&'static ChunkGenerator>,
    &'static mut Creatures,
);

fn creature_region(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    players: Query<'_, '_, &SimPos>,
    (kinds, spawns): (Res<'_, Kinds>, Option<Res<'_, WorldSpawns>>),
    mut realms: Realms<'_, '_, CountedLand>,
) -> CommandResult {
    let word = match call.args.first() {
        Some(ArgValue::Word(word)) => word.as_str(),
        _ => "",
    };
    let id =
        (kinds.named(word)).ok_or_else(|| ReplyText::new("mossholm.creature.unknown", &[word]))?;
    let missing = match call.args.get(1) {
        Some(ArgValue::Integer(missing)) => u16::try_from(*missing).ok(),
        _ => None,
    };
    let none = "mossholm.creature.no_player";
    let at = feet(&call, &own, &players, none)?;
    let (file, generator, mut creatures) = realms
        .get_mut(own.realm(&call))
        .ok_or_else(|| ReplyText::new(none, &[]))?;
    let biomes = generator.map_or_else(Default::default, |land| land.biomes_at(at));
    let name = kinds.get(id).map_or(word, |kind| kind.name.as_str());
    let stock = (spawns.as_ref())
        .and_then(|spawns| creatures.region_stock((id, at), spawns.of(file), biomes, missing))
        .ok_or_else(|| ReplyText::new("mossholm.creature.no_region", &[name]))?;
    let live = format!("{:.1}", stock.live);
    let (most, to_come) = (stock.most.to_string(), stock.to_come.to_string());
    let said = [name, &live, &most, &to_come];
    Ok(ReplyText::new("mossholm.creature.region", &said))
}

fn creature_remove(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    players: Query<'_, '_, &SimPos>,
    kinds: Res<'_, Kinds>,
    mut realms: Realms<'_, '_, &'static mut Creatures>,
) -> CommandResult {
    let mut within = 0;
    let mut only = None;
    for arg in &call.args {
        match arg {
            ArgValue::Integer(blocks) => within = i32::try_from(*blocks).unwrap_or(0),
            ArgValue::Word(word) => {
                let unknown = || ReplyText::new("mossholm.creature.unknown", &[word]);
                only = Some(kinds.named(word).ok_or_else(unknown)?);
            }
            _ => {}
        }
    }
    let none = "mossholm.creature.no_player";
    let at = feet(&call, &own, &players, none)?;
    let mut creatures = realms
        .get_mut(own.realm(&call))
        .ok_or_else(|| ReplyText::new(none, &[]))?;
    match creatures.remove_around(at, within, only) {
        0 => Err(ReplyText::new("mossholm.creature.none_near", &[])),
        gone => Ok(ReplyText::new(
            "mossholm.creature.removed",
            &[&gone.to_string()],
        )),
    }
}

/// Where the one numbered `which` stands around `at`: on a spiral that fills a disc evenly.
fn spread(at: BlockPos, which: i32) -> BlockPos {
    // The golden angle: no two lines of them.
    let (angle, far) = (which as f32 * 2.399_963, APART * (which as f32).sqrt());
    let off = |part: f32| (part * far).round() as i32;
    BlockPos::new(
        at.x.saturating_add(off(angle.cos())),
        at.y,
        at.z.saturating_add(off(angle.sin())),
    )
}

fn creature(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    players: Query<'_, '_, &SimPos>,
    (blocks, bodies): (Option<Res<'_, Blocks>>, Option<Res<'_, Bodies>>),
    (kinds, limits): (Res<'_, Kinds>, Res<'_, CreatureLimits>),
    mut realms: Realms<'_, '_, (Option<&'static RealmBlocks>, &'static mut Creatures)>,
) -> CommandResult {
    let word = match call.args.first() {
        Some(ArgValue::Word(word)) => word.as_str(),
        _ => "",
    };
    let id =
        (kinds.named(word)).ok_or_else(|| ReplyText::new("mossholm.creature.unknown", &[word]))?;
    let numbers: Vec<i32> = (call.args.iter().skip(1))
        .filter_map(|arg| match arg {
            ArgValue::Integer(number) => i32::try_from(*number).ok(),
            _ => None,
        })
        .collect();
    let (count, place) = match *numbers.as_slice() {
        [] => (1, None),
        [count] => (count, None),
        [count, x, y, z] => (count, Some(BlockPos::new(x, y, z))),
        _ => return Err(ReplyText::new("mossholm.creature.place", &[])),
    };
    let at = match place {
        Some(at) => at,
        None => {
            let none = "mossholm.creature.no_player";
            feet(&call, &own, &players, none)?
        }
    };
    let no_room = || ReplyText::new("mossholm.creature.no_room", &[]);
    let all = realms.sum(|(_, creatures)| creatures.counts().0);
    let here = realms.get_mut(own.realm(&call));
    let (Some((Some(world), mut creatures)), Some(blocks), Some(bodies)) = (here, blocks, bodies)
    else {
        return Err(no_room());
    };
    let kind = kinds.get(id).ok_or_else(no_room)?;
    let land = Land {
        world,
        blocks: &blocks,
        bodies: &bodies,
    };
    let most = creatures.most_here(all, limits.most);
    let mut made = 0;
    for which in 0..count {
        let Some(floor) = floor_near(land, kind, spread(at, which)) else {
            continue;
        };
        match creatures.make((id, kind), floor, land, most) {
            Ok(_) => made += 1,
            Err(NotMade::NoRoom) => {}
            Err(NotMade::TooMany) if made == 0 => {
                let most = limits.most.to_string();
                return Err(ReplyText::new("mossholm.creature.too_many", &[&most]));
            }
            Err(NotMade::TooMany) => break,
        }
    }
    let (name, made_of) = (kind.name.as_str(), made.to_string());
    if made == 0 {
        Err(no_room())
    } else if made < count {
        let asked = count.to_string();
        let said = [name, &made_of, &asked];
        Ok(ReplyText::new("mossholm.creature.fewer", &said))
    } else {
        Ok(ReplyText::new("mossholm.creature.made", &[name, &made_of]))
    }
}

#[cfg(test)]
mod tests {
    use crate::realm::{MainState as _, RealmBlocks};
    use game_persistence::IdentityProvider;

    use super::super::particle::tests::said;
    use super::super::{ServerRights, plugin};
    use super::*;
    use crate::creatures::tests::{field, shipped};
    use crate::session::Sessions;

    #[test]
    fn they_are_put_where_there_is_room_by_who_may() {
        let mut app = App::new();
        let shipped = shipped();
        app.add_plugins(plugin)
            .init_resource::<Sessions>()
            .init_main::<Creatures>()
            .insert_resource(CreatureLimits {
                most: 12,
                ..CreatureLimits::default()
            })
            .insert_main(RealmBlocks(field()))
            .insert_resource(Blocks(shipped.blocks))
            .insert_resource(shipped.bodies)
            .insert_resource(shipped.kinds);
        app.world_mut()
            .resource_mut::<ServerRights>()
            .cheats_allowed = true;
        let owner = IdentityProvider::LocalHost;
        for (line, key, all) in [
            ("creature nobody", "unknown", 0),
            // The console stands nowhere.
            ("creature cow", "no_player", 0),
            ("creature cow 1 2 3", "place", 0),
            // No chunk is loaded there.
            ("creature cow 1 900 0 900", "no_room", 0),
            // Past the world, where a place in it would come round again.
            ("creature cow 1 1048576 3 0", "no_room", 0),
            ("creature cow 1 0 3 0", "made", 1),
            ("creature mossholm_survival:hen 9 0 0 0", "made", 10),
            ("creature hen 9 20 0 20", "fewer", 12),
            ("creature hen 1 -20 0 -20", "too_many", 12),
            // Nor is anything around the console.
            ("creature_remove 9 nobody", "unknown", 12),
            ("creature_remove 9", "no_player", 12),
            ("creature_region nobody", "unknown", 12),
            ("creature_region cow 2", "no_player", 12),
        ] {
            let key = format!("mossholm.creature.{key}");
            assert_eq!(said(&mut app, owner, line), key, "{line}");
            let (there, _) = app.world().main_state::<Creatures>().unwrap().counts();
            assert_eq!(there, all, "{line}");
        }
        let other = said(&mut app, IdentityProvider::LanDevice, "creature cow");
        assert_eq!(other, "UnknownCommand");
    }

    #[test]
    fn those_of_one_command_stand_apart() {
        let at = BlockPos::new(-3, 7, 5);
        assert_eq!(spread(at, 0), at);
        let cells: std::collections::BTreeSet<_> =
            (0..500).map(|which| spread(at, which)).collect();
        assert_eq!(cells.len(), 500);
    }
}
