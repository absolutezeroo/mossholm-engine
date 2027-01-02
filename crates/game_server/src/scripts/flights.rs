//! What scripts hear of what is drawn and flies (ADR 0106), and what they launch. One of theirs is a flight as any other,
//! within the same bounds: it takes no stack, and leaves none.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::items::THROW_SPEED;
use game_persistence::RealmId;
use game_protocol::PlayerId;
use game_script::{Event, ItemsReleasedEvent, ProjectilesLaunchCommand, ProjectilesMetEvent};
use game_sim::{FlightBody, Items, VoxelWorld};
use game_voxel::{BlockPos, SUB_BLOCK_UNITS, SubBlockPos};

use crate::creatures::harmed::Attacker;
use crate::flights::{FlightLimits, FlightMetSomething, Flights, Hits, ItemReleased, Launch};
use crate::realm::Realms;
use crate::session::SessionPlayer;

use super::Telling;
use super::run::{block_pos, script_pos_in, thousandths};

/// What flies, in a world that has it.
#[derive(SystemParam)]
pub(super) struct ScriptFlights<'w, 's> {
    /// Of every realm, for how many may fly in all.
    flights: Realms<'w, 's, Option<&'static mut Flights>>,
    limits: Option<Res<'w, FlightLimits>>,
}

impl ScriptFlights<'_, '_> {
    /// Launches in `realm`, whose blocks are those of `world`, what `launch` asks, as a blow of `by`. Why not, in words.
    pub(super) fn launch(
        &mut self,
        launch: &ProjectilesLaunchCommand,
        by: Option<Attacker>,
        (realm, world): (RealmId, &VoxelWorld),
        items: Option<&Items>,
    ) -> Result<(), String> {
        let all = (self.flights).sum(|flights| flights.map_or(0, |here| here.count()));
        let flights = self.flights.get_mut(realm).flatten();
        let (Some(mut flights), Some(limits)) = (flights, &self.limits) else {
            return Err("nothing flies in this world".to_owned());
        };
        let limits = limits.of_one(&flights, all);
        let items = items.ok_or("this world has no items")?;
        let projectile = (items.flights())
            .number(&launch.projectile)
            .ok_or_else(|| format!("no projectile {:?}", launch.projectile))?;
        let item = (launch.item.as_ref())
            .map(|name| items.id_of(name).ok_or_else(|| format!("no item {name:?}")))
            .transpose()?;
        let speed = (thousandths(launch.speed).and_then(|speed| u32::try_from(speed).ok()))
            .filter(|speed| THROW_SPEED.contains(speed))
            .ok_or("a speed is from 1 to 100 blocks a second")?;
        let angle = |degrees| {
            thousandths(degrees)
                .filter(|angle| (-360_000..=360_000).contains(angle))
                .ok_or("an angle is from -360 to 360 degrees")
        };
        let way = (angle(launch.yaw)?, angle(launch.pitch)?);
        let from = match (launch.at, by) {
            (Some(at), _) => middle_of(block_pos(at)),
            (None, Some(by)) => SubBlockPos {
                y: by.feet.y.saturating_add(by.eyes),
                ..by.feet
            },
            (None, None) => return Err("it leaves a cell, or the eyes of a player".to_owned()),
        };
        let cell = from.block();
        if !cell.is_in_world() || world.block(cell).is_none() {
            return Err("the world is not loaded there".to_owned());
        }
        (flights.has_room(by.map(|by| by.player), &limits)).map_err(|why| why.to_string())?;
        flights.launch(Launch {
            projectile,
            item,
            body: FlightBody::towards(from, way, speed),
            by,
            thrower: None,
            strength: 100,
            improved: false,
            aloft: None,
        });
        Ok(())
    }
}

fn middle_of(cell: BlockPos) -> SubBlockPos {
    let SubBlockPos { x, y, z } = SubBlockPos::from_block(cell);
    let half = |at: i32| at.saturating_add(SUB_BLOCK_UNITS / 2);
    SubBlockPos::new(half(x), half(y), half(z))
}

/// A player let go of what it drew, told after what it did before.
pub(super) fn released(released: On<'_, '_, ItemReleased>, mut telling: Telling<'_, '_>) {
    let Some((player, realm)) = telling.who(released.player) else {
        return;
    };
    let event = Event::ItemsReleased(ItemsReleasedEvent {
        player,
        item: released.item.clone(),
        power: u32::from(released.power),
    });
    telling.came(realm, event);
}

/// A flight met something, told after what happened before.
pub(super) fn met(
    met: On<'_, '_, FlightMetSomething>,
    items: Option<Res<'_, Items>>,
    players: Query<'_, '_, &SessionPlayer>,
    mut telling: Telling<'_, '_>,
) {
    let Some(items) = items else {
        return;
    };
    let Some((projectile, _)) = items.flights().get(met.projectile) else {
        return;
    };
    let (mut block, mut player, mut creature) = (None, None, None);
    match met.what {
        Hits::Block(cell, _) => block = Some(script_pos_in(met.realm, cell)),
        Hits::Player(entity) => {
            player = (players.get(entity).ok()).map(|session| session.player.get());
        }
        Hits::Creature(id) => creature = Some(id.0),
        Hits::Nothing => {}
    }
    let event = Event::ProjectilesMet(ProjectilesMetEvent {
        projectile: projectile.to_owned(),
        item: (met.item.and_then(|item| items.get(item))).map(|item| item.name.clone()),
        by: met.by.map(PlayerId::get),
        at: script_pos_in(met.realm, met.at.block()),
        block,
        player,
        creature,
        ends: met.ends,
        stack: met.lies.map(|id| id.0),
    });
    telling.came(met.realm, event);
}
