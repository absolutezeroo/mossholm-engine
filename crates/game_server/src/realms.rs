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
mod ending;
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
    Brought, ChunkKey, ChunkLoads, DbError, MetaKey, NewRealm, Outcome, RealmEnds, RealmId,
    RealmRows, Reply, Request, RequestId, SendError, StoredLand, StoredRealm,
};
use game_protocol::PlayerId;
use game_sim::Tick;
use game_voxel::ChunkPos;
use game_work::Kind;
use game_worldgen::GENERATOR_VERSION;

use crate::creatures::{Creatures, StoredIndex};
use crate::inventory::OwedGives;
use crate::lying::Lying;
pub use crate::realm::RealmName;
use crate::realm::{
    MainState as _, RealmBlocks, RealmFile, RealmKey, Realms, Wanted, WantedRealms, entity_of,
};
use crate::schedule::{ServerSet, running};
use crate::world::{
    ChunkGeneration, ChunkSaves, SaveMark, WorkPlaces, WorldClock, WorldDatabase, WorldLimits,
    WorldLoads, ticks_since,
};

use ending::Endings;
pub(crate) use ending::RealmEnded;
use land::Said;
pub(crate) use land::biome_numbers;
pub use land::{LandColumns, LandMaker, RealmLand, open_land};
pub(crate) use limits::{
    DEFAULT_PACK_REALMS_MADE_PER_HOUR, DEFAULT_PLAYER_REALMS_MADE_PER_HOUR,
    DEFAULT_REALM_IDLE_SECS, DEFAULT_REALM_MEMORY_MIB, DEFAULT_REALM_PASSAGE_COOLDOWN_MS,
    DEFAULT_REALMS_MADE_PER_HOUR, DEFAULT_REALMS_OPEN_MOST, DEFAULT_REALMS_OPENING_AT_ONCE,
    REALM_IDLE_SECS_RANGE, REALM_MEMORY_MIB_RANGE, REALM_PASSAGE_COOLDOWN_MS_RANGE,
    REALMS_MADE_PER_HOUR_RANGE, REALMS_OPEN_MOST_RANGE, REALMS_OPENING_AT_ONCE_RANGE,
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
                ending::end_realms
                    .in_set(ServerSet::Arrive)
                    .after(open_realms)
                    .before(crate::world::collect_generated),
                closing::close_empty_realms.in_set(ServerSet::Unload),
            )
                .run_if(running),
        );
}

/// A realm is open from now on.
#[derive(Event, Clone, Debug)]
pub(crate) struct RealmOpened {
    pub name: RealmName,
    pub number: RealmId,
    /// It was not there before.
    pub made: bool,
}

/// A realm that somebody asked for does not open. Told once for each reason, however often it is tried again.
#[derive(Event, Clone, Debug)]
pub(crate) struct RealmNotOpened {
    pub name: RealmName,
    pub why: RealmRefused,
}

/// The last player of a realm that is open left it.
#[derive(Event, Clone, Debug)]
pub(crate) struct RealmEmptied {
    pub name: RealmName,
    pub number: RealmId,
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
    #[error("it is made on demand: a script opens it, by a key")]
    OnDemand,
    #[error("there is one of it for the world: it opens without a key")]
    HasNoKey,
    /// Until it closes: another may have its key then.
    #[error("it ends as soon as nobody is in it")]
    Ending,
    #[error("as many realms were made within the hour as may be")]
    TooManyMade,
    /// Who goes back to one, or is found in it, has none made.
    #[error("there is none by that key: a script of its pack makes one")]
    Gone,
    #[error(
        "it was made to give back what players leave there, and its file lends them slots since: what is there is theirs as it ends"
    )]
    LendsSlots,
    #[error(
        "it destroys what players bring there, which this server does not let (`realm_may_destroy_items`)"
    )]
    Destroys,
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
        matches!(
            self,
            Self::Unread(_) | Self::TooMany | Self::TooMuchLand | Self::Ending | Self::TooManyMade
        )
    }
}

impl From<&DbError> for RealmRefused {
    fn from(error: &DbError) -> Self {
        match error {
            DbError::JournalHalted | DbError::Closed => Self::Unsaved,
            DbError::NoRealm => Self::Gone,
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
    /// How each of it ends; `None` for the one there is.
    ends: Option<RealmEnds>,
    /// What players hold there is not their own.
    lends_slots: bool,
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
    endings: Endings,
    /// The tick that runs.
    now: Tick,
}

/// Who has a realm made on demand made, if there is none.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum MadeFor {
    /// It is only found.
    #[default]
    Nobody,
    /// A script of its pack.
    Pack,
    /// A player, by a block of its pack: for itself `alone`, or for whoever comes.
    Player { player: PlayerId, alone: bool },
}

impl MadeFor {
    /// Of who asked before and who asks now: a script, whom no player's bound holds back, else the last who has it made.
    const fn and(self, now: Self) -> Self {
        match (self, now) {
            (_, Self::Nobody) | (Self::Pack, _) => self,
            _ => now,
        }
    }

    const fn player(self) -> Option<PlayerId> {
        match self {
            Self::Player { player, .. } => Some(player),
            Self::Nobody | Self::Pack => None,
        }
    }

    /// Whom it is for alone.
    const fn owner(self) -> Option<PlayerId> {
        match self {
            Self::Player {
                player,
                alone: true,
            } => Some(player),
            _ => None,
        }
    }
}

/// One that somebody asked for.
struct Known {
    /// When somebody did last.
    asked: Tick,
    stage: Stage,
    /// Why it does not open, as the log has it: said once, however often it is tried again.
    told: Option<RealmRefused>,
    /// Who may enter it from now on, as a script said and the database has not confirmed.
    members: Option<Vec<PlayerId>>,
    /// Who has it made if there is none.
    makes: MadeFor,
    /// It ends as soon as nobody is in it.
    ending: bool,
    /// Its row was made since it was asked for.
    made: bool,
}

impl Known {
    fn new(asked: Tick, stage: Stage) -> Self {
        Self {
            asked,
            stage,
            told: None,
            members: None,
            makes: MadeFor::Nobody,
            ending: false,
            made: false,
        }
    }
}

enum Stage {
    /// Its row is to be asked for, once few enough others are on their way.
    Wanted,
    Asked {
        id: RequestId,
        /// [`Known::makes`] and [`Known::members`] as they were.
        makes: MadeFor,
        members: Option<Vec<PlayerId>>,
    },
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
    /// Who may enter it: anyone if there is none.
    members: Vec<PlayerId>,
    /// Whether somebody was in it in the last tick.
    peopled: bool,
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
    members: Vec<PlayerId>,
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
            Self::Asked { .. } | Self::Found(_) | Self::Preparing(..) | Self::Made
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
                            Generation::Flat { .. } | Generation::Plan(_) | Generation::Empty => {
                                None
                            }
                        },
                    },
                    rules,
                    guards: realm.guards.clone(),
                    ends: realm.ends.map(ending::kept_end),
                    lends_slots: realm.lends_slots,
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
            endings: Endings::default(),
            now: Tick::default(),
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
    /// asks at each tick, and one that stops asking keeps nothing open. One made on demand is found, never made.
    pub fn ask(
        &mut self,
        of: &RealmName,
        limits: &RealmLimits,
        now: Tick,
    ) -> Result<RealmState, RealmRefused> {
        self.wants((of, MadeFor::Nobody), limits, now)
    }

    /// [`Self::ask`], for who `makes` the realm if it is one made on demand and there is none.
    pub(crate) fn wants(
        &mut self,
        (of, makes): (&RealmName, MadeFor),
        limits: &RealmLimits,
        now: Tick,
    ) -> Result<RealmState, RealmRefused> {
        // Even one that is open: who is in it stays, and nobody comes.
        if let Some(described) = self.described.get(&of.name) {
            match (&described.ends, of.key.is_empty()) {
                (Some(_), true) => return Err(RealmRefused::OnDemand),
                (None, false) => return Err(RealmRefused::HasNoKey),
                _ => {}
            }
            self.is_guarded(described)?;
        }
        if let Some(known) = self.known.get_mut(of) {
            if known.ending {
                return Err(RealmRefused::Ending);
            }
            known.asked = now;
            known.makes = known.makes.and(makes);
            if makes != MadeFor::Nobody
                && matches!(&known.stage, Stage::Refused { why, .. } if *why == RealmRefused::Gone)
            {
                known.stage = Stage::Wanted;
            }
            return known.stage.said().map_err(Clone::clone);
        }
        let Some(described) = self.described.get(&of.name) else {
            return Err(RealmRefused::Unknown(of.name.clone()));
        };
        let lent = described.rules.changes.first_shared(limits.modes_never);
        let destroys = (described.ends)
            .is_some_and(|ends| ends.brought == Brought::Destroyed && !limits.may_destroy)
            // What is there is not theirs.
            && !described.lends_slots;
        let never = (lent.map(RealmRefused::NeverLent))
            .or_else(|| destroys.then_some(RealmRefused::Destroys));
        if let Some(why) = never {
            // Kept for who asks how it is, and told once while somebody asks for it.
            warn!(realm = of.name, %why, "a realm does not open");
            let known = Known {
                told: Some(why.clone()),
                ..Known::new(now, Stage::refused(why.clone()))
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
            makes,
            ..Known::new(now, Stage::Wanted)
        };
        self.known.insert(of.clone(), known);
        Ok(RealmState::Opening)
    }

    /// Whether `of` is open, or asked for of late.
    pub(crate) fn knows(&self, of: &RealmName) -> bool {
        self.known.contains_key(of)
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
        if self.on_ending(reply) {
            return true;
        }
        if let Ok(Outcome::RealmOpened { realm, made: true }) = &reply.result
            && realm.ends.is_some()
        {
            let by = self.known.values().find_map(|known| match known.stage {
                Stage::Asked { id, makes, .. } if id == reply.id => Some(makes),
                _ => None,
            });
            self.is_made(&realm.name, by.unwrap_or_default());
        }
        let asked =
            |known: &&mut Known| matches!(known.stage, Stage::Asked { id, .. } if id == reply.id);
        let Some(known) = self.known.values_mut().find(asked) else {
            return false;
        };
        let (made_if_none, members) = match std::mem::replace(&mut known.stage, Stage::Wanted) {
            Stage::Asked { makes, members, .. } => (makes, members),
            _ => (MadeFor::Nobody, None),
        };
        if reply.result.is_ok() && known.members == members {
            known.members = None;
        }
        known.made |= matches!(&reply.result, Ok(Outcome::RealmOpened { made: true, .. }));
        known.stage = match &reply.result {
            Ok(Outcome::RealmOpened { realm, .. }) => Stage::Found(Box::new(realm.clone())),
            Ok(other) => Stage::refused(RealmRefused::Broken(format!(
                "the world's database answered {other:?} to a realm asked for"
            ))),
            // Asked for by who makes it since.
            Err(DbError::NoRealm)
                if known.makes != MadeFor::Nobody && made_if_none == MadeFor::Nobody =>
            {
                Stage::Wanted
            }
            Err(DbError::NoRealm) if known.makes != MadeFor::Nobody => {
                Stage::refused(RealmRefused::TooManyMade)
            }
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
    // A realm is in the world's database before anything else.
    let (Some(mut realms), Some(mut database), Some(loads), Some(clock)) =
        (realms, database, loads, clock)
    else {
        return;
    };
    realms.now = *tick;
    if !realms.endings.tell(&mut database, clock.ticks()) || realms.known.is_empty() {
        return;
    }
    let WorldRealms {
        described,
        seed,
        maker,
        known,
        chunks,
        endings,
        ..
    } = &mut *realms;
    let open = lands.numbers();
    *chunks = (open.iter().filter(|number| !number.is_main()))
        .filter_map(|&number| lands.get(number))
        .map(|blocks| blocks.len())
        .sum();
    // One that could not open, and that nobody asks for any more: the next to ask has it tried again.
    known.retain(|of, known| {
        let waits = matches!(known.stage, Stage::Wanted | Stage::Refused { .. });
        if waits && known.ending {
            endings.ends(of);
            return false;
        }
        !waits || ticks_since(*tick, known.asked) < limits.idle_ticks
    });
    let on_their_way = known.values().filter(|known| known.stage.is_on_its_way());
    let at_once = limits.opening_on(world.generation_threads());
    let mut room = at_once.saturating_sub(on_their_way.count());
    for (name, known) in known {
        // What the database answered.
        tell_refused(name, known, &mut commands);
        let describes = described.get(&name.name);
        if let Stage::Open(open) = &mut known.stage
            && let Some(players) = known.members.take()
        {
            let let_in = Request::LetIn {
                realm: open.number,
                players: players.clone(),
            };
            if matches!(database.0.try_send(let_in), Err(SendError::Full(_))) {
                known.members = Some(players);
                return;
            }
            open.members = players;
        }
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
                    ends: describes.ends,
                    members: known.members.clone(),
                    belongs_to: known.makes.owner(),
                    may_make: describes.ends.is_none()
                        || (known.makes != MadeFor::Nobody
                            && endings.lets_make(name, known.makes, &limits, *tick)),
                });
                match database.0.try_send(asked) {
                    Ok(id) => {
                        room -= 1;
                        Stage::Asked {
                            id,
                            makes: known.makes,
                            members: known.members.clone(),
                        }
                    }
                    // The writer is behind: at the next tick.
                    Err(SendError::Full(_)) => return,
                    Err(SendError::Closed(_)) => Stage::refused(RealmRefused::Unsaved),
                }
            }
            // They would take out of there what is given for nothing in the slots it lends.
            Stage::Found(stored)
                if describes.is_some_and(|describes| describes.lends_slots)
                    && (stored.ends).is_some_and(|ends| ends.brought != Brought::Destroyed) =>
            {
                endings.is_left(stored.id, known.ending);
                Stage::refused(RealmRefused::LendsSlots)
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
                    // Its row has no end since it was found.
                    Some(Err(why)) => {
                        endings.is_left(number, known.ending);
                        Stage::refused(why)
                    }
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
            | Stage::Asked { .. }
            | Stage::Made
            | Stage::Open(_)
            | Stage::Refused { wait: None, .. } => continue,
        };
        known.stage = stage;
        tell_refused(name, known, &mut commands);
    }
}

/// Undoes what commands changed of `key` in the realm `number`: it is as its file says, or as in the main one, from now on.
pub(crate) fn follows_again(world: &mut World, number: RealmId, key: MetaKey) {
    let said = world.get_resource::<WorldRealms>().and_then(|realms| {
        let of = realms.name_of(number)?;
        let rules = realms.described.get(&of.name)?.rules.clone();
        Some((rules, realm_seed(realms.seed, &of.name, &of.key)))
    });
    let (rules, seed) = said.unwrap_or_default();
    if let Some(realm) = entity_of(world, number) {
        rules.give_again(&mut world.entity_mut(realm), seed, key);
    }
}

/// Says why the realm `name` does not open, if it does not, once for each reason.
fn tell_refused(name: &RealmName, known: &mut Known, commands: &mut Commands<'_, '_>) {
    let Stage::Refused { why, .. } = &known.stage else {
        return;
    };
    // One that ended, and that somebody would go back to, is no news.
    if known.told.as_ref() == Some(why) || *why == RealmRefused::Gone {
        return;
    }
    warn!(realm = name.name, key = name.key, %why, "a realm does not open");
    known.told = Some(why.clone());
    let (name, why) = (name.clone(), why.clone());
    commands.trigger(RealmNotOpened { name, why });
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
        members: stored.members,
    })
}

/// MadeFor the entity of a realm with all it has and its own `rules`, at the tick `now`.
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
        members,
    } = prepared;
    let clock = world.get_resource::<WorldClock>().copied();
    let entity = open_land(world, number, land);
    let mut realm = world.entity_mut(entity);
    realm.insert((owed, RealmFile(Some(name.name.as_str().into()))));
    if !name.key.is_empty() {
        realm.insert(RealmKey(name.key.as_str().into()));
    }
    rules.give(&mut realm, seed);
    rules.give_kept(&mut realm, kept, clock.unwrap_or_default());
    // Filled, never replaced: their numbers are one count with those of the other realms.
    if let Some(mut there) = world.get_mut::<Lying>(entity) {
        there.stored(lying);
    }
    if let (Some(mut there), Some(clock)) = (world.get_mut::<Creatures>(entity), clock) {
        there.stored(creatures, clock);
    }
    let mut made = false;
    if let Some(mut realms) = world.get_resource_mut::<WorldRealms>()
        && let Some(known) = realms.known.get_mut(name)
    {
        made = std::mem::take(&mut known.made);
        known.stage = Stage::Open(Open {
            number,
            used: now,
            mark: None,
            members,
            peopled: false,
        });
    }
    info!(
        realm = name.name,
        key = name.key,
        number = number.get(),
        "a realm opens"
    );
    world.trigger(RealmOpened {
        name: name.clone(),
        number,
        made,
    });
}
