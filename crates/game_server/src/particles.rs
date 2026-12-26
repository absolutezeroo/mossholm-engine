//! The effects of particles the server has players see (ADR 0083): those a block's rule or a command asks
//! for. Only seen, and never needed: what does not fit in a tick is left out, and nothing is kept for who
//! comes later. All the others, a client starts by itself from what it sees.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ParticlesAt, ParticlesStarted, WorldToClient};
use game_voxel::ChunkPos;
use lightyear::prelude::MessageSender;

use crate::schedule::ServerSet;
use crate::streaming::{ChunkStream, distance_squared};

/// The most effects asked for in a tick.
const MAX_ASKED: usize = 512;
/// The most a client is told in a tick.
const MAX_TOLD: usize = 16;
/// How far from its own chunk a client is told of them, in chunks: no effect is seen from farther than
/// 128 blocks.
const NEAR: i64 = 5;

/// The effects to start, until the end of the tick.
#[derive(Resource, Default, Debug)]
pub(crate) struct ParticlesAsked(Vec<ParticlesStarted>);

impl ParticlesAsked {
    /// Past [`MAX_ASKED`], it does not start: whether it will.
    pub fn ask(&mut self, started: ParticlesStarted) -> bool {
        let room = self.0.len() < MAX_ASKED;
        if room {
            self.0.push(started);
        }
        room
    }

    #[cfg(test)]
    pub fn is(&self, asked: &[ParticlesStarted]) -> bool {
        self.0 == asked
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<ParticlesAsked>().add_systems(
        Update,
        // After the changes of the tick, and one after the other with the senders of this channel.
        tell_particles
            .in_set(ServerSet::Send)
            .after(crate::skies::told::tell_weather)
            .before(crate::streaming::stream_chunks)
            .run_if(crate::shutdown::running),
    );
}

fn chunk_of(started: &ParticlesStarted) -> ChunkPos {
    match started.at {
        ParticlesAt::Block(pos) => pos,
        ParticlesAt::Point(pos) => pos.block(),
    }
    .chunk()
}

/// What of `asked` a client whose player is in chunk `centre` and which holds the chunks for which
/// `holds` is true is told.
fn told(
    asked: &[ParticlesStarted],
    centre: Option<ChunkPos>,
    holds: impl Fn(ChunkPos) -> bool,
) -> impl Iterator<Item = &ParticlesStarted> {
    asked
        .iter()
        .filter(move |started| {
            let chunk = chunk_of(started);
            centre.is_some_and(|centre| distance_squared(centre, chunk) <= NEAR * NEAR)
                && holds(chunk)
        })
        .take(MAX_TOLD)
}

fn tell_particles(
    mut asked: ResMut<'_, ParticlesAsked>,
    mut links: Query<'_, '_, (&ChunkStream, &mut MessageSender<WorldToClient>)>,
) {
    if asked.0.is_empty() {
        return;
    }
    let asked = std::mem::take(&mut asked.0);
    for (stream, mut sender) in &mut links {
        if stream.cut_off() {
            continue;
        }
        for started in told(&asked, stream.chunks().centre(), |chunk| {
            stream.holds(chunk)
        }) {
            sender.send::<WorldChannel>(WorldToClient::Particles(started.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::EffectName;
    use game_voxel::BlockPos;

    use super::*;

    fn at(x: i32) -> ParticlesStarted {
        ParticlesStarted {
            effect: EffectName::new("a:b").unwrap(),
            at: ParticlesAt::Block(BlockPos::new(x, 0, 0)),
        }
    }

    #[test]
    fn those_near_are_told_and_no_more_than_a_few() {
        let here = Some(ChunkPos::new(0, 0, 0));
        let asked = [at(0), at(32 * 5), at(32 * 6), at(i32::MIN), at(i32::MAX)];
        assert_eq!(told(&asked, here, |_| true).count(), 2);
        // Not where the client has nothing to show it on, nor before it has a place.
        assert_eq!(told(&asked, here, |chunk| chunk.x == 5).count(), 1);
        assert_eq!(told(&asked, None, |_| true).count(), 0);
        let crowd = vec![at(0); 100];
        assert_eq!(told(&crowd, here, |_| true).count(), MAX_TOLD);
    }

    #[test]
    fn a_tick_asks_for_so_many() {
        let mut asked = ParticlesAsked::default();
        assert!((0..MAX_ASKED).all(|_| asked.ask(at(0))));
        assert!(!asked.ask(at(0)));
        assert_eq!(asked.0.len(), MAX_ASKED);
    }
}
