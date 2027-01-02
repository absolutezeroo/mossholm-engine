//! The hour and the weather told to the clients. The hour (`WorldToClient::DayTime`, ADR 0080): to each when it enters the
//! world, then to all when a command moves the hour, and when the world's clock stops or starts
//! again. In between they compute it from the tick they follow: nothing is sent as time passes. The
//! weather (`WorldToClient::Weather`, ADR 0081): to each when it enters, then to all when a spell begins or
//! a person asks for another.

use crate::realm::Main;
use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{DayTime, WeatherNow, WorldToClient};
use game_sim::{Skies, Tick};
use lightyear::prelude::MessageSender;

use super::{WorldDay, WorldWeather};
use crate::session::{Sessions, time_passes};
use crate::streaming::ChunkStream;
use crate::world::{WorldClock, WorldLimits};

/// This link was told the hour.
#[derive(Component)]
pub(super) struct ToldDay;

/// Tells each link in game (it has a chunk stream) that does not know, but one cut off
/// ([`ChunkStream::cut_off`]). `ran`: whether the clock ran when this last looked.
pub(super) fn tell_day(
    (day, clock, tick): (Main<'_, '_, WorldDay>, Res<'_, WorldClock>, Res<'_, Tick>),
    limits: Res<'_, WorldLimits>,
    sessions: Res<'_, Sessions>,
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &ChunkStream,
            &mut MessageSender<WorldToClient>,
            Has<ToldDay>,
        ),
    >,
    mut ran: Local<'_, Option<bool>>,
    mut commands: Commands<'_, '_>,
) {
    let running = time_passes(limits, sessions);
    let news = ran.replace(running) != Some(running) || day.is_changed();
    for (link, stream, mut sender, told) in &mut links {
        if stream.cut_off() || (told && !news) {
            continue;
        }
        sender.send::<WorldChannel>(WorldToClient::DayTime(at(&day, *clock, *tick, running)));
        if !told {
            commands.entity(link).insert(ToldDay);
        }
    }
}

/// This link was told the weather.
#[derive(Component)]
pub(crate) struct ToldWeather;

/// What was last told of the weather, and the tick from which it is something else.
type Last = Option<(WeatherNow, Option<u64>)>;

/// Tells each link in game that does not know, as [`tell_day`]. Drawn again only when the spell ends or
/// the weather is changed: a comparison the other ticks.
pub(crate) fn tell_weather(
    (weather, skies, clock): (
        Main<'_, '_, WorldWeather>,
        Option<Res<'_, Skies>>,
        Res<'_, WorldClock>,
    ),
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &ChunkStream,
            &mut MessageSender<WorldToClient>,
            Has<ToldWeather>,
        ),
    >,
    mut last: Local<'_, Last>,
    mut commands: Commands<'_, '_>,
) {
    let Some((_, rules)) = skies.as_deref().and_then(|skies| skies.world()) else {
        return;
    };
    let ended = |last: &Last| {
        let until = last.as_ref().and_then(|(_, until)| *until);
        until.is_some_and(|until| until <= clock.ticks())
    };
    let mut news = false;
    if last.is_none() || weather.is_changed() || ended(&last) {
        let present = weather.told(rules, clock.ticks());
        news = *last != present;
        *last = present;
    }
    let Some((now, _)) = *last else {
        return;
    };
    for (link, stream, mut sender, told) in &mut links {
        if stream.cut_off() || (told && !news) {
            continue;
        }
        sender.send::<WorldChannel>(WorldToClient::Weather(now));
        if !told {
            commands.entity(link).insert(ToldWeather);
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
