//! The hour and the weather told to the clients. The hour (`WorldToClient::DayTime`, ADR 0080): to each when it enters the
//! world, then to all when a command moves the hour, and when the world's clock stops or starts
//! again. In between they compute it from the tick they follow: nothing is sent as time passes. The
//! weather (`WorldToClient::Weather`, ADR 0081): to each when it enters, then to all when a spell begins or
//! a person asks for another.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_net::WorldChannel;
use game_persistence::RealmId;
use game_protocol::{DayTime, WeatherNow, WorldToClient};
use game_sim::{Skies, Tick};
use lightyear::prelude::MessageSender;

use super::{RealmSky, WorldDay, WorldWeather};
use crate::realm::{InRealm, LandLeft, Realms};
use crate::session::{Sessions, time_passes};
use crate::streaming::ChunkStream;
use crate::world::{WorldClock, WorldLimits};

/// This link was told the hour of that realm.
#[derive(Component)]
pub(super) struct ToldDay(RealmId);

/// Tells each link in game (it has a chunk stream) that does not know, but one cut off
/// ([`ChunkStream::cut_off`]). `ran`: whether the clock ran when this last looked.
pub(super) fn tell_day(
    days: Realms<'_, '_, Ref<'static, WorldDay>>,
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    limits: Res<'_, WorldLimits>,
    sessions: Res<'_, Sessions>,
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &ChunkStream,
            &mut MessageSender<WorldToClient>,
            Option<&ToldDay>,
            &InRealm,
        ),
    >,
    mut ran: Local<'_, Option<bool>>,
    mut commands: Commands<'_, '_>,
) {
    let running = time_passes(limits, sessions);
    let news = ran.replace(running) != Some(running);
    for (link, stream, mut sender, told, &InRealm(realm)) in &mut links {
        let Some(day) = days.get(realm) else {
            continue;
        };
        let told = told.is_some_and(|told| told.0 == realm);
        if stream.cut_off() || (told && !news && !day.is_changed()) {
            continue;
        }
        sender.send::<WorldChannel>(WorldToClient::DayTime(at(&day, *clock, *tick, running)));
        if !told {
            commands.entity(link).insert(ToldDay(realm));
        }
    }
}

/// This link was told the weather of that realm.
#[derive(Component)]
pub(crate) struct ToldWeather(RealmId);

/// The client forgets the sky with the land it leaves, be the next of the same realm.
pub(super) fn leave_land(left: On<'_, '_, LandLeft>, mut commands: Commands<'_, '_>) {
    if let Ok(mut link) = commands.get_entity(left.link) {
        link.try_remove::<(ToldDay, ToldWeather)>();
    }
}

/// What was last told of the weather of a realm, and the tick from which it is something else.
type Last = Option<(WeatherNow, Option<u64>)>;

/// Tells each link in game that does not know, as [`tell_day`]. Drawn again only when the spell ends or
/// the weather is changed: a comparison the other ticks.
pub(crate) fn tell_weather(
    weathers: Realms<'_, '_, (Ref<'static, WorldWeather>, &'static RealmSky)>,
    (skies, clock): (Option<Res<'_, Skies>>, Res<'_, WorldClock>),
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &ChunkStream,
            &mut MessageSender<WorldToClient>,
            Option<&ToldWeather>,
            &InRealm,
        ),
    >,
    mut all: Local<'_, BTreeMap<RealmId, Last>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(skies) = skies.as_deref() else {
        return;
    };
    let ended = |last: &Last| {
        let until = last.as_ref().and_then(|(_, until)| *until);
        until.is_some_and(|until| until <= clock.ticks())
    };
    let numbers = weathers.numbers();
    weathers.forget_closed(&mut all);
    // Those it changed for in this tick.
    let mut news = BTreeSet::new();
    for &realm in &*numbers {
        let (Some((weather, sky)), last) = (weathers.get(realm), all.entry(realm).or_default())
        else {
            continue;
        };
        if last.is_none() || weather.is_changed() || ended(last) {
            let rules = sky.rules(skies);
            let present = rules.and_then(|(_, rules)| weather.told(rules, clock.ticks()));
            if *last != present {
                news.insert(realm);
            }
            *last = present;
        }
    }
    for (link, stream, mut sender, told, &InRealm(realm)) in &mut links {
        let told = told.is_some_and(|told| told.0 == realm);
        if stream.cut_off() || (told && !news.contains(&realm)) {
            continue;
        }
        let Some((now, _)) = all.get(&realm).copied().flatten() else {
            continue;
        };
        sender.send::<WorldChannel>(WorldToClient::Weather(now));
        if !told {
            commands.entity(link).insert(ToldWeather(realm));
        }
    }
}

fn at(day: &WorldDay, clock: WorldClock, tick: Tick, running: bool) -> DayTime {
    let anchor = day.anchor();
    let now = anchor.moment(clock.ticks());
    DayTime {
        tick: tick.0,
        clock: clock.ticks(),
        day: now.day,
        ticks: now.ticks,
        rate: anchor.rate,
        running,
    }
}
