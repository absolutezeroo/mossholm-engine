//! What players have of the packs' gauges (ADR 0086): each player's go by the world's clock while it is
//! in the world ([`PlayerGauges`]), their rates worked out again when what the player does changes
//! ([`step`]). Its client is told when a rate or a value changed ([`tell`]), never as time passes: it
//! computes the rest. Saved with the player (`joining/saves.rs`), so a player who is away keeps what
//! it had.
//!
//! What lasts on a player is in [`status`], what its items give it in [`given`], what harms it in [`harm`],
//! what an item it consumes does in [`consumed`], what creatures do to it in [`by_creatures`], what becomes of one whose gauge that kills is empty in
//! [`death`], and what had harmed it until then in [`past`]. What became of each player is told once a tick ([`Became`],
//! [`news`]), for who listens: the scripts.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::blocks::BodyDeed;
use game_net::{PlayerHurt, WorldChannel};
use game_persistence::{StoredGauge, StoredStatus};
use game_protocol::{BoundedList, GaugeNow, GaugesNow, PlayerId, WorldToClient};
use game_sim::{
    Blocks, Bodies, BodyChange, BodyState, Doing, GaugeNames, Gauges, GaugesHeld, MoveAbilities,
    MoveState, PlayModes, PlayerMode, PrevSimPos, SimPos, Statuses, Tick, doing,
};
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::mechanisms::BodiesStruck;
use crate::protected::SafePlaces;
use crate::realm::{InRealm, RealmBlocks, Realms};
use crate::schedule::{ServerSet, Step};
use crate::session::{Placing, SessionPlayer};
use crate::streaming::ChunkStream;
use crate::world::WorldClock;

mod by_creatures;
mod consumed;
pub(crate) mod death;
mod explain;
mod given;
mod harm;
mod news;
mod past;
mod status;
#[cfg(test)]
mod tests;

use by_creatures::struck_by_creatures;
pub(crate) use by_creatures::{StruckPlayer, StruckPlayers, push_player};
pub(crate) use consumed::ConsumedKind;
use death::DeathLines;
pub(crate) use death::{
    DEATH_LINES_S_RANGE, DEFAULT_DEATH_LINES_S, Dead, DeathRecap, boxes_of_living,
};
pub(crate) use explain::{Explains, shown};
pub(crate) use given::{GivenKinds, ItemsGive, RealmGives, with_given};
pub(crate) use harm::{BodyRules, HarmWaits, Where, WorldHarm, harms_landing, harms_there};
use harm::{Harmed, Hit, Killer};
use news::Ends;
pub(crate) use news::{Became, News, Source, Struck, Why};
pub(crate) use status::{
    Fights, Lasting, Moment, StatusKind, StatusKinds, entering as statuses_entering,
};

/// The rules of the packs' gauges, on the numbers of [`GaugeNames`].
#[derive(Resource, Deref, Debug, Default)]
pub(crate) struct GaugeRules(pub Gauges);

/// On a player: what it has of each gauge. The harm that strikes it is told to all who see it.
#[derive(Component, Debug, Default)]
#[require(PlayerHurt)]
pub(crate) struct PlayerGauges {
    held: GaugesHeld,
    harmed: Harmed,
    /// What its statuses do to blows.
    fights: Fights,
    /// Its client knows the values and the rates.
    told: bool,
    /// What the database was last given, by number.
    saved: Vec<i32>,
    /// Its statuses of packs that are not here, saved again with the others.
    strangers: Vec<StoredStatus>,
    /// When it entered, until its first tick in the world: its statuses wait for it.
    entered: Option<Moment>,
    /// The statuses the database holds of it; `None` when that is not known.
    statuses_saved: Option<Vec<StoredStatus>>,
    /// Which gauges were at an end when last looked; `None` until then.
    ends: Option<Ends>,
    /// Those whose highest value came down since, a bit a number.
    lowered: u64,
    /// It entered with a gauge that kills empty: the death that follows is not a new one.
    was_dead: bool,
}

impl PlayerGauges {
    /// What a player whose rows are `stored` enters the world with at `now`; one without rows has what
    /// each gauge starts at.
    pub fn entering(rules: &Gauges, names: &GaugeNames, stored: &[StoredGauge], now: u64) -> Self {
        let held = rules.held(now, |number| {
            let (name, _) = names.get(number)?;
            let row = stored.iter().find(|row| row.gauge == name)?;
            Some(row.value)
        });
        Self {
            was_dead: rules.emptied(&held, now),
            held,
            ..Self::default()
        }
    }

    /// Its statuses are those the rows `stored` gave at `at`, but for the rows `strangers`.
    pub fn with_statuses(
        mut self,
        stored: Vec<StoredStatus>,
        strangers: Vec<StoredStatus>,
        at: Moment,
    ) -> Self {
        self.strangers = strangers;
        self.entered = Some(at);
        self.statuses_saved = Some(stored);
        self
    }

    /// What its statuses do to the blows it strikes, and to those that strike it.
    pub fn fights(&self) -> Fights {
        self.fights
    }

    pub fn value(&self, rules: &Gauges, number: usize, now: u64) -> Option<i32> {
        rules.value(&self.held, number, now)
    }

    /// The highest value the gauge `number` may have now, what its statuses move counted.
    pub fn max(&self, number: usize) -> Option<i32> {
        self.held.bounds(number).map(|bounds| bounds.max)
    }

    /// Sets a gauge: what it holds then, brought within its bounds.
    pub fn set(&mut self, rules: &Gauges, number: usize, value: i32, now: u64) -> Option<i32> {
        self.told = false;
        rules.set(&mut self.held, number, value, now)
    }

    /// Takes `amount` thousandths by the harm `kind`, from one whose mode spares it too: it is asked for.
    /// Whether it took any.
    pub fn harm(
        &mut self,
        (bodies, rules): (&BodyRules, &Gauges),
        kind: u16,
        amount: i32,
        now: u64,
    ) -> bool {
        let hit = Hit {
            kind,
            amount,
            every: 0,
            source: Source::Command,
        };
        let took = (self.harmed).take(bodies, rules, &mut self.held, hit, now, true);
        self.told &= !took;
        took
    }

    /// The fall that begins ends without harm: its player flew, and may not any more.
    pub(crate) fn spare_fall(&mut self) {
        self.harmed.spare_fall();
    }

    /// Whether a gauge that kills is empty at `now`: its player is dead, or about to be.
    pub fn emptied(&self, rules: &Gauges, now: u64) -> bool {
        rules.emptied(&self.held, now)
    }

    /// Whether its player dies at `now`, and what it dies of.
    fn dies(&mut self, bodies: &BodyRules, rules: &Gauges, now: u64) -> Option<Killer> {
        let killer = self.harmed.killer.take();
        if !rules.emptied(&self.held, now) {
            return None;
        }
        Some(killer.unwrap_or_else(|| Killer {
            harm: (rules.killed_by(&self.held, now)).and_then(|harm| bodies.touch.kind(harm)),
            by: None,
        }))
    }

    /// Has its gauges go for `doing` at `now`, and keeps what harms took meanwhile. `true` when a rate changed.
    fn go(&mut self, bodies: &BodyRules, rules: &Gauges, doing: Doing, now: u64) -> bool {
        let before = self.held.worked_out();
        let changed = rules.step(&mut self.held, doing, now);
        if self.held.worked_out() != before {
            (self.harmed.past).goes_on(bodies, &rules.drains(&self.held, now), now);
        }
        changed
    }

    /// Stops every gauge: its player is dead.
    fn stop(&mut self, rules: &Gauges, now: u64) {
        rules.stop(&mut self.held, now);
        self.harmed.forget();
        self.told = false;
    }

    /// What a player comes back from death with.
    fn come_back(&mut self, rules: &Gauges, now: u64) {
        rules.come_back(&mut self.held, now);
        self.harmed.forget();
        self.harmed.note(News::Respawned);
        self.ends = None;
        // One who entered dead was not only being placed.
        self.entered = None;
        self.told = false;
    }

    /// What is to be saved at `now`, unless the database was given the same; it is then taken for
    /// given.
    pub fn gauges_to_save(
        &mut self,
        rules: &Gauges,
        names: &GaugeNames,
        now: u64,
    ) -> Option<Vec<StoredGauge>> {
        let values: Vec<i32> = (0..names.iter().len())
            .map_while(|number| rules.value(&self.held, number, now))
            .collect();
        if values == self.saved {
            return None;
        }
        let rows = names
            .iter()
            .zip(&values)
            .map(|((name, _), &value)| StoredGauge {
                gauge: name.to_owned(),
                value,
            })
            .collect();
        self.saved = values;
        Some(rows)
    }

    /// [`Self::gauges_to_save`] was refused: nothing was given.
    pub fn not_saved(&mut self) {
        self.saved.clear();
    }

    /// The same as [`Self::gauges_to_save`] of its statuses `held`, all but those its gauges give and those
    /// that are its items' to give: saved, one would stay for good once nothing gives it any more.
    pub fn statuses_to_save(
        &mut self,
        (rules, bodies): (Option<&Gauges>, Option<&BodyRules>),
        held: &Statuses,
        at: Moment,
    ) -> Option<Vec<StoredStatus>> {
        let mut rows = status::rows(held, &self.strangers, at);
        if let Some(rules) = rules {
            rows.retain(|row| !(rules.given(&self.held)).any(|(name, _)| name == row.status));
        }
        if let Some(bodies) = bodies {
            rows.retain(|row| {
                let kind = bodies.statuses.number(&row.status);
                !kind.is_some_and(|kind| bodies.given.decides(kind))
            });
        }
        let known = self.statuses_saved.as_ref();
        if known.is_some_and(|known| *known == rows) {
            return None;
        }
        self.statuses_saved = Some(rows.clone());
        Some(rows)
    }

    /// [`Self::statuses_to_save`] was refused: what the database holds is no longer known.
    pub fn statuses_not_saved(&mut self) {
        self.statuses_saved = None;
    }
}

/// What a tick does to the players' gauges, once it is simulated: what else changes them then goes
/// between the two.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum GaugeStep {
    /// They go by what each player does, and what is over ends.
    Goes,
    /// What became of each player is told.
    Told,
}

pub(crate) fn plugin(app: &mut App) {
    // After the tick's movement, every tick, those simulated together in a late frame included.
    app.configure_sets(FixedPostUpdate, (GaugeStep::Goes, GaugeStep::Told).chain())
        .add_systems(
            FixedPostUpdate,
            (
                (step, struck_by_blocks, struck_by_creatures)
                    .chain()
                    .in_set(GaugeStep::Goes),
                news::tell.in_set(GaugeStep::Told),
            ),
        )
        .add_systems(
            Update,
            tell.in_set(ServerSet::Send)
            // One after the other with the senders of this channel.
            .after(Step::TellPlayersHarm)
            .before(crate::effects::tell::<game_protocol::ParticlesStarted>)
            .run_if(crate::schedule::running),
        );
    app.init_resource::<BodyRules>()
        .init_resource::<BodiesStruck>()
        .init_resource::<StruckPlayers>()
        .init_resource::<DeathRecap>()
        .add_observer(death::leave_all)
        .add_observer(settle_entering);
}

/// Works out what a player's statuses do as it enters: nothing did yet.
fn settle_entering(
    added: On<'_, '_, Add<Statuses>>,
    (rules, bodies): (Option<Res<'_, GaugeRules>>, Res<'_, BodyRules>),
    (clock, tick): (Option<Res<'_, WorldClock>>, Option<Res<'_, Tick>>),
    mut players: Query<'_, '_, (&mut PlayerGauges, &mut Statuses)>,
) {
    let (Some(rules), Some(clock), Some(tick)) = (rules, clock, tick) else {
        return;
    };
    let Ok((mut gauges, mut statuses)) = players.get_mut(added.entity) else {
        return;
    };
    Lasting {
        bodies: &bodies,
        rules: &rules,
        gauges: &mut gauges,
        statuses: &mut statuses,
        at: Moment::after(*tick, *clock),
    }
    .settle();
}

/// What each player in the world is doing, how fast its gauges go for it, what harms it, and whether it
/// dies of it. A player still being placed waits, and so do its gauges; a dead one is left alone.
#[expect(
    clippy::type_complexity,
    reason = "what a player does is told by all of these"
)]
fn step(
    worlds: Realms<'_, '_, &'static RealmBlocks>,
    (blocks, bodies): (Option<Res<'_, Blocks>>, Res<'_, Bodies>),
    rules: Option<Res<'_, GaugeRules>>,
    content: Res<'_, BodyRules>,
    (clock, tick, recap): (Res<'_, WorldClock>, Res<'_, Tick>, Res<'_, DeathRecap>),
    (safe_places, modes): (SafePlaces<'_, '_>, PlayModes<'_>),
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            (
                &SimPos,
                &PrevSimPos,
                &MoveState,
                Option<&BodyState>,
                &InRealm,
            ),
            Option<&PlayerMode>,
            &mut PlayerGauges,
            Option<&mut Statuses>,
            Option<&mut MoveAbilities>,
            &mut PlayerHurt,
            Option<&ItemsGive>,
        ),
        (Without<Placing>, Without<Dead>),
    >,
    mut commands: Commands<'_, '_>,
) {
    let (Some(blocks), Some(rules)) = (blocks, rules) else {
        return;
    };
    if rules.is_empty() && content.statuses.is_empty() {
        return;
    }
    let at = Moment::after(*tick, *clock);
    let now = clock.ticks();
    for (entity, body, mode, mut gauges, mut statuses, abilities, mut hurt, gives) in &mut players {
        let (feet, before, movement, state, &InRealm(realm)) = body;
        let Some(world) = worlds.get(realm) else {
            continue;
        };
        let own = bodies.of(state);
        // As it moved in the tick that is over: what a status forbids it did not do.
        let change =
            (statuses.as_ref()).map_or_else(BodyChange::default, |statuses| statuses.body(*tick));
        let body = if change == BodyChange::default() {
            own
        } else {
            change.on(&own)
        };
        let places = (before.0, feet.0);
        let breathable = |fluid| content.breathable(fluid);
        let found = doing(world, &blocks, &body, places, movement, breathable);
        let gauges = gauges.bypass_change_detection();
        if let Some(statuses) = &mut statuses {
            // Through blocks, it touches nothing.
            let contact = (found.and_then(|(_, fluid)| fluid))
                .filter(|_| !movement.noclipping())
                .and_then(|fluid| content.flow.contact(fluid));
            let mut lasting = Lasting {
                bodies: &content,
                rules: &rules,
                gauges,
                statuses,
                at,
            };
            if let Some(entered) = lasting.gauges.entered.take() {
                lasting.placed(entered);
            }
            lasting.step(contact);
        }
        let Some((doing, fluid)) = found else {
            // Next to a cell that is not loaded it goes on as it did, but for what is over. Emptied of what
            // keeps it alive, it waits: its rates would bring it back before its death is seen.
            if !gauges.emptied(&rules, now) {
                let doing = gauges.held.doing();
                gauges.told &= !gauges.go(&content, &rules, doing, now);
            }
            // What it holds is known wherever it is.
            if let Some((statuses, gives)) = statuses.as_mut().zip(gives)
                && !gauges.was_dead
            {
                let mut lasting = Lasting {
                    bodies: &content,
                    rules: &rules,
                    gauges,
                    statuses,
                    at,
                };
                lasting.follow_items(gives);
            }
            continue;
        };
        let safe = safe_places.of(realm).hold(feet.0);
        let of_mode = modes.rules(mode);
        let doing = (doing.with(Doing::UNHARMED, !of_mode.harmed))
            .with(Doing::UNDRAINED, !of_mode.drained)
            .with(Doing::SAFE, safe);
        let changed = gauges.go(&content, &rules, doing, now);
        let PlayerGauges {
            held, harmed, told, ..
        } = gauges;
        let place = Where {
            world,
            registry: &blocks,
            body: &body,
            places,
            movement,
            sneaks: doing.has(Doing::SNEAKING),
            fluid,
        };
        let took = harmed.step(&content, &rules, held, &place, now);
        *told &= !(changed || took);
        // Written only then: each write is sent to all who see the player.
        if let Some(by) = harmed.struck(&content, &rules, held, now) {
            hurt.by = Some(by);
            hurt.times = hurt.times.wrapping_add(1);
        }
        let was_dead = std::mem::take(&mut gauges.was_dead);
        let Some(killer) = gauges.dies(&content, &rules, now) else {
            if let Some(statuses) = &mut statuses {
                let mut lasting = Lasting {
                    bodies: &content,
                    rules: &rules,
                    gauges,
                    statuses,
                    at,
                };
                lasting.follow_gauges();
                if let Some(gives) = gives {
                    lasting.follow_items(gives);
                }
            }
            continue;
        };
        // One who entered dead died before: nothing here says of what.
        let lines = if was_dead {
            DeathLines::default()
        } else {
            gauges.led_to_death(&content, &rules, &killer, (now, *recap))
        };
        gauges.stop(&rules, now);
        if let Some(statuses) = &mut statuses {
            let mut lasting = Lasting {
                bodies: &content,
                rules: &rules,
                gauges,
                statuses,
                at,
            };
            lasting.die();
        }
        if let Some(mut abilities) = abilities {
            abilities.inert = true;
        }
        if !was_dead {
            let Killer { harm, by } = killer;
            gauges.harmed.note(News::Died { harm, by });
        }
        let kind = killer.harm.and_then(|kind| content.kind(kind));
        debug!(
            ?entity,
            harm = kind.map(|kind| kind.name.as_str()),
            "a player died"
        );
        // It may be leaving in this very frame.
        commands
            .entity(entity)
            .try_insert(Dead::by(kind.and_then(|kind| kind.words.as_deref()), lines));
    }
}

/// Does to each player what the blocks' rules asked (ADR 0058): one who left, is dead or is being placed
/// gets none of it.
fn struck_by_blocks(
    mut struck: ResMut<'_, BodiesStruck>,
    rules: Option<Res<'_, GaugeRules>>,
    content: Res<'_, BodyRules>,
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    mut players: Query<
        '_,
        '_,
        (&SessionPlayer, &mut PlayerGauges, &mut Statuses),
        (Without<Placing>, Without<Dead>),
    >,
) {
    if struck.is_empty() {
        return;
    }
    let mut asked: BTreeMap<PlayerId, Vec<BodyDeed>> = BTreeMap::new();
    for (player, does) in struck.take() {
        asked.entry(player).or_default().push(does);
    }
    let Some(rules) = rules else {
        return;
    };
    for (session, mut gauges, mut statuses) in &mut players {
        let Some(asked) = asked.remove(&session.player) else {
            continue;
        };
        let mut lasting = Lasting {
            bodies: &content,
            rules: &rules,
            gauges: gauges.bypass_change_detection(),
            statuses: &mut statuses,
            at: Moment::after(*tick, *clock),
        };
        for does in &asked {
            lasting.struck(does);
        }
    }
}

/// Tells each player whose gauges changed otherwise than by time, and each that died.
fn tell(
    rules: Option<Res<'_, GaugeRules>>,
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    mut players: Query<'_, '_, (&ControlledBy, &mut PlayerGauges, Option<&mut Dead>)>,
    mut links: Query<'_, '_, (&ChunkStream, &mut MessageSender<WorldToClient>)>,
) {
    let Some(rules) = rules.filter(|rules| !rules.is_empty()) else {
        return;
    };
    for (owner, mut gauges, dead) in &mut players {
        let dead = dead.filter(|dead| !dead.told);
        if gauges.told && dead.is_none() {
            continue;
        }
        let Ok((stream, mut sender)) = links.get_mut(owner.owner) else {
            continue;
        };
        if stream.cut_off() {
            continue;
        }
        if !gauges.told {
            if let Some(now) = now(&rules, &gauges.held, *clock, *tick) {
                sender.send::<WorldChannel>(WorldToClient::Gauges(now));
            }
            gauges.told = true;
        }
        if let Some(mut dead) = dead {
            dead.told = true;
            let (words, lines) = (dead.words.clone(), dead.lines.clone());
            sender.send::<WorldChannel>(WorldToClient::Died { words, lines });
        }
    }
}

/// What a player is told of its gauges; `None` when it is told of none.
fn now(rules: &Gauges, held: &GaugesHeld, clock: WorldClock, tick: Tick) -> Option<GaugesNow> {
    let gauges: Vec<GaugeNow> = rules
        .told(held, clock.ticks())
        .filter_map(|(number, value, rate, max)| {
            Some(GaugeNow {
                gauge: u8::try_from(number).ok()?,
                value,
                rate,
                max,
            })
        })
        .collect();
    if gauges.is_empty() {
        return None;
    }
    Some(GaugesNow {
        tick: tick.0,
        gauges: BoundedList::new(gauges)?,
    })
}
