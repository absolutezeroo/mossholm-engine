//! What the server has those near a place see and hear: the effects of particles (ADR 0083) and the
//! sounds (ADR 0084) a block's rule or a command asks for, and the items that break. Never needed: what does not fit in a tick is
//! left out, and nothing is kept for who comes later. All the others, a client starts by itself from
//! what it sees.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ItemBroke, ParticlesStarted, SoundStarted, StartsAt, WorldToClient};
use game_voxel::ChunkPos;
use lightyear::prelude::MessageSender;

use crate::realm::{InRealm, MainState as _, Realms};
use crate::schedule::{ServerSet, Step};
use crate::streaming::{ChunkStream, distance_squared};

/// The most effects asked for in a tick, and the most sounds.
const MAX_ASKED: usize = 512;
/// The most of each a client is told in a tick.
const MAX_TOLD: usize = 16;

/// What starts somewhere.
pub(crate) trait Starts: Clone + Send + Sync + 'static {
    /// How far from its own chunk a client is told of it, in chunks: nothing is seen or heard from farther
    /// than 128 blocks.
    const NEAR: i64 = 5;

    fn at(&self) -> StartsAt;
    /// What tells a client of it.
    fn message(self) -> WorldToClient;
}

impl Starts for ParticlesStarted {
    fn at(&self) -> StartsAt {
        self.at
    }

    fn message(self) -> WorldToClient {
        WorldToClient::Particles(self)
    }
}

impl Starts for SoundStarted {
    fn at(&self) -> StartsAt {
        self.at
    }

    fn message(self) -> WorldToClient {
        WorldToClient::Sound(self)
    }
}

impl Starts for ItemBroke {
    /// It says where a player is: only to those near enough to hear it.
    const NEAR: i64 = 2;

    fn at(&self) -> StartsAt {
        StartsAt::Point(self.at)
    }

    fn message(self) -> WorldToClient {
        WorldToClient::ItemBroke(self)
    }
}

/// What is to start, until the end of the tick.
#[derive(Component, Debug)]
pub(crate) struct Asked<T: Starts>(Vec<T>);

pub(crate) type ParticlesAsked = Asked<ParticlesStarted>;
pub(crate) type SoundsAsked = Asked<SoundStarted>;
pub(crate) type BreaksAsked = Asked<ItemBroke>;

// Not derived: it would ask the same of `T`.
impl<T: Starts> Default for Asked<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Starts> Asked<T> {
    /// Past [`MAX_ASKED`], it does not start: whether it will.
    pub fn ask(&mut self, started: T) -> bool {
        let room = self.0.len() < MAX_ASKED;
        if room {
            self.0.push(started);
        }
        room
    }

    #[cfg(test)]
    pub fn is(&self, asked: &[T]) -> bool
    where
        T: PartialEq,
    {
        self.0 == asked
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_main::<ParticlesAsked>()
        .init_main::<SoundsAsked>()
        .init_main::<BreaksAsked>()
        .add_systems(
            Update,
            // After the changes of the tick, and one after the other with the senders of this channel.
            (
                tell::<ParticlesStarted>,
                tell::<SoundStarted>,
                tell::<ItemBroke>,
            )
                .chain()
                .in_set(ServerSet::Send)
                .after(Step::TellWeather)
                .before(Step::SendChunks)
                .run_if(crate::schedule::running),
        );
}

fn chunk_of(started: &impl Starts) -> ChunkPos {
    match started.at() {
        StartsAt::Block(pos) => pos,
        StartsAt::Point(pos) => pos.block(),
    }
    .chunk()
}

/// What of `asked` a client whose player is in chunk `centre` and which holds the chunks for which
/// `holds` is true is told.
fn told<T: Starts>(
    asked: &[T],
    centre: Option<ChunkPos>,
    holds: impl Fn(ChunkPos) -> bool,
) -> Vec<&T> {
    let Some(centre) = centre else {
        return Vec::new();
    };
    let mut near: Vec<_> = (asked.iter())
        .filter_map(|started| {
            let chunk = chunk_of(started);
            let far = distance_squared(centre, chunk);
            (far <= T::NEAR * T::NEAR && holds(chunk)).then_some((far, started))
        })
        .collect();
    // The nearest; those as near, in the order they were asked for.
    near.sort_by_key(|&(far, _)| far);
    near.truncate(MAX_TOLD);
    near.into_iter().map(|(_, started)| started).collect()
}

/// Tells each client what starts near its player, in the realm it is shown.
pub(crate) fn tell<T: Starts>(
    mut realms: Realms<'_, '_, &'static mut Asked<T>>,
    mut links: Query<'_, '_, (&ChunkStream, &mut MessageSender<WorldToClient>, &InRealm)>,
) {
    for &realm in &*realms.numbers() {
        let asked = realms.get_mut(realm);
        let Some(mut asked) = asked.filter(|asked| !asked.0.is_empty()) else {
            continue;
        };
        let asked = std::mem::take(&mut asked.0);
        for (stream, mut sender, shown) in &mut links {
            if shown.0 != realm || stream.cut_off() {
                continue;
            }
            let holds = |chunk| stream.holds(chunk);
            for started in told(&asked, stream.chunks().centre(), holds) {
                sender.send::<WorldChannel>(started.clone().message());
            }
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
            at: StartsAt::Block(BlockPos::new(x, 0, 0)),
        }
    }

    #[test]
    fn those_near_are_told_and_no_more_than_a_few() {
        let here = Some(ChunkPos::new(0, 0, 0));
        let asked = [at(0), at(32 * 5), at(32 * 6), at(i32::MIN), at(i32::MAX)];
        assert_eq!(told(&asked, here, |_| true).len(), 2);
        // Not where the client has nothing to show it on, nor before it has a place.
        assert_eq!(told(&asked, here, |chunk| chunk.x == 5).len(), 1);
        assert_eq!(told(&asked, None, |_| true).len(), 0);
        let mut crowd = vec![at(32 * 2); 100];
        crowd.push(at(0));
        let first = told(&crowd, here, |_| true);
        assert_eq!(first.len(), MAX_TOLD);
        assert_eq!(first[0], &at(0), "the nearest, whenever it was asked for");
        // An item that broke says where its player is: to fewer.
        let broke = |chunk: i32| ItemBroke {
            item: game_voxel::ItemTypeId(0),
            at: game_voxel::SubBlockPos::new(32 * 4096 * chunk, 0, 0),
        };
        let told = told(&[broke(2), broke(3)], here, |_| true).len();
        assert_eq!(told, 1);
    }

    #[test]
    fn a_tick_asks_for_so_many() {
        let mut asked = ParticlesAsked::default();
        assert!((0..MAX_ASKED).all(|_| asked.ask(at(0))));
        assert!(!asked.ask(at(0)));
        assert_eq!(asked.0.len(), MAX_ASKED);
    }
}
