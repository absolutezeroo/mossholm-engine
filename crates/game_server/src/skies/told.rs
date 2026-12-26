//! The hour told to the clients (`WorldToClient::DayTime`, ADR 0080): to each when it enters the
//! world, then to all when a command moves the hour, and when the world's clock stops or starts
//! again. In between they compute it from the tick they follow: nothing is sent as time passes.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{DayTime, WorldToClient};
use game_sim::Tick;
use lightyear::prelude::MessageSender;

use super::WorldDay;
use crate::session::{Sessions, time_passes};
use crate::streaming::ChunkStream;
use crate::world::{WorldClock, WorldLimits};

/// This link was told the hour.
#[derive(Component)]
pub(super) struct ToldDay;

/// Tells each link in game (it has a chunk stream) that does not know, but one cut off
/// ([`ChunkStream::cut_off`]). `ran`: whether the clock ran when this last looked.
pub(super) fn tell_day(
    (day, clock, tick): (Res<'_, WorldDay>, Res<'_, WorldClock>, Res<'_, Tick>),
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
