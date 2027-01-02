//! The realms beside the main one, opened and closed while the server runs (ADR 0109). A realm is open for as long as somebody
//! asks for it ([`WorldRealms::ask`]) or is in it: nothing holds one that could forget to let go.
//!
//! **Opening**, none of it in the tick but its two ends:
//! 1. its row is asked of the writer, which makes it the first time ([`game_persistence::Request::OpenRealm`]), with the land
//!    the pack says that day; ever after it is the land the world kept;
//! 2. what it has beside its chunks is read and its generator is made, in one task of the generation pool (`land.rs`);
//! 3. its entity is made, whole, between two systems: no system sees a part of it.
//!
//! **Closing** (`closing.rs`): nobody in it nor asking for it for a while, its chunks unloaded, all it did on disk.
//!
//! One that cannot open says why to whoever asks, and is tried again later where time may mend it.

mod closing;
mod land;
mod limits;
mod rules;
#[cfg(test)]
pub(crate) mod tests;
mod usage;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::{Task, futures::check_ready};
use game_content::ContentError;
use game_content::realms::{
    Generation, KEPT_GENERATION_FORMAT, MAX_REALM_NAME_BYTES, PackRealms, realm_seed,
};
use game_persistence::{
    ChunkKey, ChunkLoads, DbError, MetaKey, NewRealm, Outcome, RealmId, RealmRows, Reply, Request,
    RequestId, SendError, StoredLand, StoredRealm,
};
use game_sim::Tick;
use game_voxel::ChunkPos;
use game_work::Kind;
use game_worldgen::GENERATOR_VERSION;

use crate::creatures::{Creatures, StoredIndex};
use crate::inventory::OwedGives;
use crate::lying::Lying;
pub use crate::realm::RealmName;
use crate::realm::{MainState as _, RealmBlocks, RealmFile, Realms, Wanted, WantedRealms};
use crate::schedule::{ServerSet, running};
use crate::world::{
    ChunkGeneration, ChunkSaves, SaveMark, WorkPlaces, WorldClock, WorldDatabase, WorldLimits,
    WorldLoads, ticks_since,
};

use land::Said;
pub(crate) use land::biome_numbers;
pub use land::{LandColumns, LandMaker, RealmLand, open_land};
pub(crate) use limits::{
    DEFAULT_REALM_IDLE_SECS, DEFAULT_REALM_MEMORY_MIB, DEFAULT_REALM_PASSAGE_COOLDOWN_MS,
    DEFAULT_REALMS_OPEN_MOST, DEFAULT_REALMS_OPENING_AT_ONCE, REALM_IDLE_SECS_RANGE,
    REALM_MEMORY_MIB_RANGE, REALM_PASSAGE_COOLDOWN_MS_RANGE, REALMS_OPEN_MOST_RANGE,
    REALMS_OPENING_AT_ONCE_RANGE,
};
pub use limits::{NeverLent, RealmGuards, RealmLimits};
pub(crate) use rules::ComesBackTo;
use rules::RealmRules;
pub(crate) use usage::{RealmUse, RealmsInUse};

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<RealmLimits>()
        .init_resource::<WantedRealms>()
        .init_main::<ComesBackTo>()
        .add_systems(
            Update,
            (
                // What is wanted from below is asked for as the rest is.
                answer_wanted.in_set(ServerSet::Arrive).before(open_realms),
                // A realm that opens has its first chunks made in this tick's turn.
                open_realms
                    .in_set(ServerSet::Arrive)
                    .before(crate::world::collect_generated),
                closing::close_empty_realms.in_set(ServerSet::Unload),
            )
                .run_if(running),
        );
}

/// How far a realm that somebody asked for is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RealmState {
    Opening,
    Open(RealmId),
}

/// Why a realm is not opened.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum RealmRefused {
    #[error("no pack has a realm `{0}`")]
    Unknown(String),
    #[error("as many realms are open as the server may have")]
    TooMany,
    #[error("the realms that are open hold as much land as they may")]
    TooMuchLand,
    #[error(
        "its mode or its statuses change `{0}`, which this server keeps as it is (`realm_modes_never`)"
    )]
    NeverLent(&'static str),
    /// A pack that guards it is not there, says nothing of realms, or has a script that does not run: until somebody mends it.
    #[error("`{0}` guards it, and not all the scripts of that pack run in realms")]
    Unguarded(String),
    #[error("the world cannot be saved any more")]
    Unsaved,
    #[error("the world's database did not answer: {0}")]
    Unread(String),
    /// Until its pack, or the world's database, is mended.
    #[error("{0}")]
    Broken(String),
}

impl RealmRefused {
    /// Whether it may be otherwise a little later, with nobody doing anything.
    pub(crate) const fn passes(&self) -> bool {
        matches!(self, Self::Unread(_) | Self::TooMany | Self::TooMuchLand)
    }
}

impl From<&DbError> for RealmRefused {
    fn from(error: &DbError) -> Self {
        match error {
            DbError::JournalHalted | DbError::Closed => Self::Unsaved,
            error if error.lasts() => Self::Broken(error.to_string()),
            _ => Self::Unread(error.to_string()),
        }
    }
}

/// What a realm of the packs is made from, the first time it opens.
struct Described {
    /// Its land, as a world keeps it.
    land: Arc<[u8]>,
    said: Said,
    rules: RealmRules,
    /// The packs it is let nobody in without.
    guards: Vec<String>,
}

/// The realms the packs describe, and those that somebody asked for. Absent from an app that was given no world.
#[derive(Resource)]
pub struct WorldRealms {
    described: BTreeMap<String, Described>,
    packs: PackRealms,
    /// The world's seed.
    seed: u64,
    maker: Arc<LandMaker>,
    known: BTreeMap<RealmName, Known>,
    /// The chunks loaded in all of them, as the last tick counted.
    chunks: usize,
    /// The packs that guard every one (`realm_guards`).
    guards: Vec<String>,
    /// The packs that guard what they say they do, all their scripts running.
    guarding: BTreeSet<String>,
}

/// One that somebody asked for.
struct Known {
    /// When somebody did last.
    asked: Tick,
    stage: Stage,
    /// Why it does not open, as the log has it: said once, however often it is tried again.
    told: Option<RealmRefused>,
}

enum Stage {
    /// Its row is to be asked for, once few enough others are on their way.
    Wanted,
    Asked(RequestId),
    Found(Box<StoredRealm>),
    Preparing(RealmId, Task<Result<Prepared, RealmRefused>>),
    /// Its entity is made before another system runs.
    Made,
    Open(Open),
    Refused {
        why: RealmRefused,
        /// It is tried again after so many ticks, if it may end well.
        wait: Option<u32>,
    },
}

struct Open {
    number: RealmId,
    /// When somebody was in it last.
    used: Tick,
    /// What was recorded once nothing kept it open any more: it closes when that is on disk.
    mark: Option<SaveMark>,
}

/// All that the entity of a realm is made of, as its components have it.
struct Prepared {
    seed: u64,
    /// The chunks where stacks lie.
    lying: Vec<ChunkPos>,
    owed: OwedGives,
    creatures: StoredIndex,
    /// What commands changed in it.
    kept: Vec<(MetaKey, String)>,
    land: RealmLand,
}

impl Stage {
    fn refused(why: RealmRefused) -> Self {
        let wait = why.passes().then_some(limits::TRIED_AGAIN_TICKS);
        Self::Refused { why, wait }
    }

    /// What whoever asks is told.
    const fn said(&self) -> Result<RealmState, &RealmRefused> {
        match self {
            Self::Open(open) => Ok(RealmState::Open(open.number)),
            Self::Refused { why, .. } => Err(why),
            _ => Ok(RealmState::Opening),
        }
    }

    /// Whether the server works for it now.
    const fn is_on_its_way(&self) -> bool {
        matches!(
            self,
            Self::Asked(_) | Self::Found(_) | Self::Preparing(..) | Self::Made
        )
    }
}

impl WorldRealms {
    /// Those that `realms` describes, for a world of seed `seed` whose lands `maker` makes.
    pub fn new(realms: &PackRealms, seed: u64, maker: LandMaker) -> Result<Self, ContentError> {
        let described = (realms.iter())
            .map(|(name, realm)| {
                let rules = RealmRules::of(realm, &maker.skies);
                let described = Described {
                    land: (realm.generation.to_kept(realm.edge)?).into_bytes().into(),
                    said: Said {
                        sky: rules.sky,
                        arrival: realm.arrival,
                        land: match &realm.generation {
                            Generation::Land(land) => Some(Arc::clone(&land.settings)),
                            Generation::Flat { .. } | Generation::Empty => None,
                        },
                    },
                    rules,
                    guards: realm.guards.clone(),
                };
                Ok((name.to_owned(), described))
            })
            .collect::<Result<_, ContentError>>()?;
        Ok(Self {
            described,
            packs: realms.clone(),
            seed,
            maker: Arc::new(maker),
            known: BTreeMap::new(),
            chunks: 0,
            guards: Vec::new(),
            guarding: BTreeSet::new(),
        })
    }

    /// The same, all of them guarded by `packs` too.
    #[must_use]
    pub fn guarded_by(mut self, packs: &RealmGuards) -> Self {
        self.guards.clone_from(&packs.0);
        self
    }

    /// Whether `packs` are not those that guard by now.
    pub(crate) fn has_other_guards(&self, packs: &BTreeSet<String>) -> bool {
        self.guarding != *packs
    }

    pub(crate) fn set_guarding(&mut self, packs: BTreeSet<String>) {
        self.guarding = packs;
    }

    /// Fails while a pack that guards the realm `described` does not.
    fn is_guarded(&self, described: &Described) -> Result<(), RealmRefused> {
        let mut guards = self.guards.iter().chain(&described.guards);
        let lacks = guards.find(|pack| !self.guarding.contains(*pack));
        lacks.map_or(Ok(()), |pack| Err(RealmRefused::Unguarded(pack.clone())))
    }

    /// Somebody wants to go to the realm `of` at the tick `now`: it opens, and stays open for a while. Whoever waits for it
    /// asks at each tick, and one that stops asking keeps nothing open.
    pub fn ask(
        &mut self,
        of: &RealmName,
        limits: &RealmLimits,
        now: Tick,
    ) -> Result<RealmState, RealmRefused> {
        // Even one that is open: who is in it stays, and nobody comes.
        if let Some(described) = self.described.get(&of.name) {
            self.is_guarded(described)?;
        }
        if let Some(known) = self.known.get_mut(of) {
            known.asked = now;
            return known.stage.said().map_err(Clone::clone);
        }
        let Some(described) = self.described.get(&of.name) else {
            return Err(RealmRefused::Unknown(of.name.clone()));
        };
        if let Some(rule) = described.rules.changes.first_shared(limits.modes_never) {
            // Kept for who asks how it is, and told once while somebody asks for it.
            let why = RealmRefused::NeverLent(rule);
            warn!(realm = of.name, %why, "a realm does not open");
            let known = Known {
                asked: now,
                stage: Stage::refused(why.clone()),
                told: Some(why.clone()),
            };
            self.known.insert(of.clone(), known);
            return Err(why);
        }
        // What a row has room for.
        if of.key.len() > MAX_REALM_NAME_BYTES {
            return Err(RealmRefused::Broken("its key is too long".to_owned()));
        }
        // One that is tried again has its place.
        let over = |known: &&Known| matches!(known.stage, Stage::Refused { wait: None, .. });
        if self.known.values().filter(|known| !over(known)).count() >= limits.open_most {
            return Err(RealmRefused::TooMany);
        }
        if self.chunks >= limits.chunks_most {
            return Err(RealmRefused::TooMuchLand);
        }
        let known = Known {
            asked: now,
            stage: Stage::Wanted,
            told: None,
        };
        self.known.insert(of.clone(), known);
        Ok(RealmState::Opening)
    }

    /// The realms that are open, with their names.
    pub fn open(&self) -> impl Iterator<Item = (RealmId, &RealmName)> {
        self.known
            .iter()
            .filter_map(|(name, known)| match &known.stage {
                Stage::Open(open) => Some((open.number, name)),
                _ => None,
            })
    }

    /// By which the realm `number` is asked for, while it is open.
    pub(crate) fn name_of(&self, number: RealmId) -> Option<&RealmName> {
        let mut open = self.open();
        open.find_map(|(other, name)| (other == number).then_some(name))
    }

    /// Those the packs describe.
    pub(crate) const fn packs(&self) -> &PackRealms {
        &self.packs
    }

    /// How the first realm of the file `name` is that somebody asked for; `None` if nobody did, or not of late.
    pub(crate) fn state_of(&self, name: &str) -> Option<Result<RealmState, RealmRefused>> {
        if let Some(why) = self
            .described
            .get(name)
            .and_then(|of| self.is_guarded(of).err())
        {
            return Some(Err(why));
        }
        let mut known = self.known.iter();
        let (_, known) = known.find(|(known, _)| known.name == name)?;
        Some(known.stage.said().map_err(Clone::clone))
    }

    fn open_mut(&mut self, number: RealmId) -> Option<&mut Open> {
        (self.known.values_mut()).find_map(|known| match &mut known.stage {
            Stage::Open(open) if open.number == number => Some(open),
            _ => None,
        })
    }

    /// Takes `reply` if it answers the request of a realm's row.
    pub(crate) fn on_reply(&mut self, reply: &Reply) -> bool {
        let asked = |known: &&mut Known| matches!(known.stage, Stage::Asked(id) if id == reply.id);
        let Some(known) = self.known.values_mut().find(asked) else {
            return false;
        };
        known.stage = match &reply.result {
            Ok(Outcome::RealmOpened { realm, .. }) => Stage::Found(Box::new(realm.clone())),
            Ok(other) => Stage::refused(RealmRefused::Broken(format!(
                "the world's database answered {other:?} to a realm asked for"
            ))),
            Err(error) => Stage::refused(error.into()),
        };
        true
    }
}

/// Asks for each realm that is wanted by who cannot ask here, and says what becomes of it.
pub(crate) fn answer_wanted(
    mut wanted: ResMut<'_, WantedRealms>,
    mut realms: Option<ResMut<'_, WorldRealms>>,
    (limits, tick): (Res<'_, RealmLimits>, Res<'_, Tick>),
) {
    if wanted.is_empty() {
        return;
    }
    wanted.answer(|of| {
        let Some(realms) = &mut realms else {
            return Wanted::Never;
        };
        match realms.ask(of, &limits, *tick) {
            Ok(RealmState::Opening) => Wanted::Opens,
            Ok(RealmState::Open(number)) => Wanted::Open(number),
            Err(why) if why.passes() => Wanted::Opens,
            Err(_) => Wanted::Never,
        }
    });
}

/// What a realm is made with, beside what the packs say.
type Sources<'w> = (
    Option<ResMut<'w, WorldDatabase>>,
    Option<Res<'w, WorldLoads>>,
    ResMut<'w, ChunkGeneration>,
    Res<'w, WorkPlaces>,
);

/// Moves each realm that somebody asked for one step on, a few at once.
fn open_realms(
    realms: Option<ResMut<'_, WorldRealms>>,
    (database, loads, mut generation, places): Sources<'_>,
    (limits, world): (Res<'_, RealmLimits>, Res<'_, WorldLimits>),
    (tick, clock): (Res<'_, Tick>, Option<Res<'_, WorldClock>>),
    (saves, lands): (Res<'_, ChunkSaves>, Realms<'_, '_, &'static RealmBlocks>),
    mut commands: Commands<'_, '_>,
) {
    let Some(mut realms) = realms.filter(|realms| !realms.known.is_empty()) else {
        return;
    };
    // A realm is in the world's database before anything else.
    let (Some(mut database), Some(loads), Some(clock)) = (database, loads, clock) else {
        return;
    };
    let WorldRealms {
        described,
        seed,
        maker,
        known,
        chunks,
        ..
    } = &mut *realms;
    let open = lands.numbers();
    *chunks = (open.iter().filter(|number| !number.is_main()))
        .filter_map(|&number| lands.get(number))
        .map(|blocks| blocks.len())
        .sum();
    // One that could not open, and that nobody asks for any more: the next to ask has it tried again.
    known.retain(|_, known| {
        let waits = matches!(known.stage, Stage::Wanted | Stage::Refused { .. });
        !waits || ticks_since(*tick, known.asked) < limits.idle_ticks
    });
    let on_their_way = known.values().filter(|known| known.stage.is_on_its_way());
    let at_once = limits.opening_on(world.generation_threads());
    let mut room = at_once.saturating_sub(on_their_way.count());
    for (name, known) in known {
        let describes = described.get(&name.name);
        let stage = match &mut known.stage {
            // What would be done there would be lost.
            Stage::Wanted if saves.halted() => Stage::refused(RealmRefused::Unsaved),
            Stage::Wanted if room > 0 => {
                let Some(describes) = describes else {
                    continue;
                };
                let asked = Request::OpenRealm(NewRealm {
                    name: name.name.clone(),
                    key: name.key.clone(),
                    seed: realm_seed(*seed, &name.name, &name.key),
                    land: StoredLand {
                        format: KEPT_GENERATION_FORMAT,
                        data: Arc::clone(&describes.land),
                    },
                    generator: GENERATOR_VERSION,
                    made: clock.ticks(),
                });
                match database.0.try_send(asked) {
                    Ok(id) => {
                        room -= 1;
                        Stage::Asked(id)
                    }
                    // The writer is behind: at the next tick.
                    Err(SendError::Full(_)) => return,
                    Err(SendError::Closed(_)) => Stage::refused(RealmRefused::Unsaved),
                }
            }
            Stage::Found(stored) => {
                let said = describes.map(|describes| describes.said.clone());
                let work = prepare(
                    loads.0.clone(),
                    Arc::clone(maker),
                    (**stored).clone(),
                    said.unwrap_or_default(),
                );
                let pool = generation.pool(world.generation_threads());
                let work = places.0.run(Kind::Chunks, pool.thread_num(), work);
                Stage::Preparing(stored.id, pool.spawn(work))
            }
            Stage::Preparing(number, task) => {
                let number = *number;
                // Polled once; a finished task must not be polled again: this stage is over.
                match check_ready(task) {
                    None => continue,
                    Some(Ok(prepared)) => {
                        let (name, now) = (name.clone(), *tick);
                        let rules = describes.map(|describes| describes.rules.clone());
                        commands.queue(move |world: &mut World| {
                            make(
                                world,
                                &name,
                                (number, now),
                                prepared,
                                rules.unwrap_or_default(),
                            );
                        });
                        Stage::Made
                    }
                    Some(Err(why)) => Stage::refused(why),
                }
            }
            Stage::Refused {
                wait: Some(wait), ..
            } => {
                *wait = wait.saturating_sub(1);
                if *wait > 0 {
                    continue;
                }
                Stage::Wanted
            }
            Stage::Wanted
            | Stage::Asked(_)
            | Stage::Made
            | Stage::Open(_)
            | Stage::Refused { wait: None, .. } => continue,
        };
        if let Stage::Refused { why, .. } = &stage
            && known.told.as_ref() != Some(why)
        {
            warn!(realm = name.name, key = name.key, %why, "a realm does not open");
            known.told = Some(why.clone());
        }
        known.stage = stage;
    }
}

/// Reads what the realm `stored` has beside its chunks, and makes what makes its land, by what its file says now.
async fn prepare(
    loads: ChunkLoads,
    maker: Arc<LandMaker>,
    stored: StoredRealm,
    said: Said,
) -> Result<Prepared, RealmRefused> {
    let rows = (loads.load_realm(stored.id).await).map_err(|error| RealmRefused::from(&error))?;
    // A panic fails this realm, not the server.
    let made = catch_unwind(AssertUnwindSafe(|| maker.make(&stored, &said)));
    let land = made
        .unwrap_or_else(|_| Err("the generator of its land panicked".to_owned()))
        .map_err(RealmRefused::Broken)?;
    let RealmRows {
        lying,
        owed,
        creatures,
        meta,
    } = rows;
    Ok(Prepared {
        seed: stored.seed,
        lying: lying.into_iter().map(ChunkKey::pos).collect(),
        owed: OwedGives::stored_in(owed, &maker.items),
        creatures: creatures.into(),
        kept: meta,
        land,
    })
}

/// Makes the entity of a realm with all it has and its own `rules`, at the tick `now`.
fn make(
    world: &mut World,
    name: &RealmName,
    (number, now): (RealmId, Tick),
    prepared: Prepared,
    rules: RealmRules,
) {
    let Prepared {
        seed,
        lying,
        owed,
        creatures,
        kept,
        land,
    } = prepared;
    let clock = world.get_resource::<WorldClock>().copied();
    let entity = open_land(world, number, land);
    let mut realm = world.entity_mut(entity);
    realm.insert((owed, RealmFile(Some(name.name.as_str().into()))));
    rules.give(&mut realm, seed);
    rules.give_kept(&mut realm, kept, clock.unwrap_or_default());
    // Filled, never replaced: their numbers are one count with those of the other realms.
    if let Some(mut there) = world.get_mut::<Lying>(entity) {
        there.stored(lying);
    }
    if let (Some(mut there), Some(clock)) = (world.get_mut::<Creatures>(entity), clock) {
        there.stored(creatures, clock);
    }
    if let Some(mut realms) = world.get_resource_mut::<WorldRealms>()
        && let Some(known) = realms.known.get_mut(name)
    {
        known.stage = Stage::Open(Open {
            number,
            used: now,
            mark: None,
        });
    }
    info!(
        realm = name.name,
        key = name.key,
        number = number.get(),
        "a realm opens"
    );
}
