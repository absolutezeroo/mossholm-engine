//! What the file of a realm says of it, beside its land: its sky, its hour, how dangerous it is, whether players harm one
//! another there, what the dead leave and where they come back, and what it lends whoever is in it. What it does not say is the world's, and follows it (`realm::begins_as_main`).

use bevy::prelude::{Component, EntityWorldMut, warn};
use game_content::modes::RuleSet;
use game_content::pack::OnDeath;
use game_content::realms::{ComesBack, RealmDef};
use game_content::skies::PackSkies;
use game_persistence::MetaKey;
use game_sim::{GameModes, HOURS_PER_THOUSANDTH, Skies};

use crate::between_players::PlayersHarmPlayers;
use crate::danger::WorldDanger;
use crate::gauges::{BodyRules, RealmGives};
use crate::inventory::DropsOnDeath;
use crate::joining::Lent;
use crate::realm::{MainState as _, differs, follows};
use crate::skies::{RealmSky, WorldDay, WorldWeather};
use crate::world::WorldClock;

/// On a realm: where who died in it comes back. In the main one, where one comes in it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct ComesBackTo(pub ComesBack);

/// What a realm has of its own.
#[derive(Clone, Default, Debug)]
pub(super) struct RealmRules {
    pub sky: RealmSky,
    /// In thousandths of an hour.
    hour: Option<u16>,
    danger: Option<String>,
    players_harm: Option<bool>,
    on_death: Option<OnDeath>,
    comes_back: ComesBack,
    /// By name: a mode, a set of slots, statuses.
    mode: Option<String>,
    set: Option<String>,
    statuses: Vec<String>,
    /// What those change of what a player may do.
    pub changes: RuleSet,
}

impl RealmRules {
    /// What `def` says, `skies` being those of its packs.
    pub(super) fn of(def: &RealmDef, skies: &PackSkies) -> Self {
        Self {
            sky: RealmSky(def.sky.as_deref().and_then(|name| skies.place_of(name))),
            hour: def.hour,
            danger: def.danger.clone(),
            players_harm: def.players_harm,
            on_death: def.on_death,
            comes_back: def.comes_back,
            mode: def.mode.clone(),
            set: def.inventory.clone(),
            statuses: def.statuses.clone(),
            changes: def.changes,
        }
    }

    /// Gives them to `realm`, of seed `seed`, which just opened with what the world has.
    pub(super) fn give(&self, realm: &mut EntityWorldMut<'_>, seed: u64) {
        // The packs have them all: `game_content::realms` checked it.
        let world = realm.world();
        let modes = world.get_resource::<GameModes>();
        let lent = Lent {
            mode: (self.mode.as_ref()).and_then(|name| modes?.0.number(name)),
            set: self.set.clone(),
        };
        let bodies = world.get_resource::<BodyRules>();
        let statuses = self.statuses.iter();
        let gives = statuses.filter_map(|name| bodies?.statuses.number(name));
        let gives = RealmGives(gives.collect());
        realm.insert((self.sky, ComesBackTo(self.comes_back), lent, gives));
        for key in MetaKey::OF_REALMS {
            self.give_own(realm, seed, key);
        }
        if let Some(said) = self.on_death {
            differs(realm, DropsOnDeath::of(said));
        }
    }

    /// What they say of `key`, one of [`MetaKey::OF_REALMS`], if they do.
    fn give_own(&self, realm: &mut EntityWorldMut<'_>, seed: u64, key: MetaKey) {
        match key {
            MetaKey::Weather if self.sky != RealmSky::default() => {
                let world = realm.world();
                let skies = world.get_resource::<Skies>();
                let rules = skies.and_then(|skies| self.sky.rules(skies));
                let of_the_world = world.main_state::<WorldWeather>();
                let weather = (of_the_world.zip(rules))
                    .map_or_else(WorldWeather::default, |(weather, (_, rules))| {
                        weather.beside(rules, seed)
                    });
                differs(realm, weather);
            }
            MetaKey::DayAnchor => {
                if let Some(hour) = self.hour {
                    let hour = u32::from(hour) * HOURS_PER_THOUSANDTH;
                    differs(realm, WorldDay::still(hour));
                }
            }
            MetaKey::Danger => {
                let of_the_world = realm.world().main_state::<WorldDanger>();
                if let Some((name, danger)) = self.danger.clone().zip(of_the_world) {
                    let danger = danger.named(name);
                    differs(realm, danger);
                }
            }
            MetaKey::PlayersHarmPlayers => {
                if let Some(harm) = self.players_harm {
                    differs(realm, PlayersHarmPlayers(harm));
                }
            }
            // Of no realm, or as in the world.
            _ => {}
        }
    }

    /// Undoes what commands changed in `realm` of `key`, one of [`MetaKey::OF_REALMS`]: it is as its file and the world say again.
    pub(super) fn give_again(&self, realm: &mut EntityWorldMut<'_>, seed: u64, key: MetaKey) {
        match key {
            MetaKey::Weather => follows::<WorldWeather>(realm),
            MetaKey::DayAnchor => follows::<WorldDay>(realm),
            MetaKey::Danger => follows::<WorldDanger>(realm),
            MetaKey::PlayersHarmPlayers => follows::<PlayersHarmPlayers>(realm),
            // The world's alone. One more of a realm has its arm here and in `give_own`.
            MetaKey::ContentHash
            | MetaKey::CheatsUsed
            | MetaKey::ContentRemoval
            | MetaKey::RemovedBlocks
            | MetaKey::WorldClock
            | MetaKey::ChunkRepairs
            | MetaKey::CreationContentHash
            | MetaKey::FluidRestHash
            | MetaKey::LandVersion => return,
        }
        self.give_own(realm, seed, key);
    }

    /// Gives `realm` what commands changed in it, which it `kept`, over what its file and the world say.
    pub(super) fn give_kept(
        &self,
        realm: &mut EntityWorldMut<'_>,
        kept: Vec<(MetaKey, String)>,
        clock: WorldClock,
    ) {
        for (key, text) in kept {
            let unread = match key {
                // One whose file says the hour has no other.
                MetaKey::DayAnchor if self.hour.is_some() => None,
                MetaKey::DayAnchor => {
                    let skies = realm.world().get_resource::<Skies>();
                    let rules = skies
                        .and_then(|skies| skies.world())
                        .map(|(_, rules)| rules);
                    let (day, unread) = WorldDay::opened(Some(&text), rules, clock.ticks());
                    if unread.is_none() {
                        differs(realm, day);
                    }
                    unread
                }
                MetaKey::Weather => {
                    let now = realm.get::<WorldWeather>().cloned().unwrap_or_default();
                    match now.with_kept(&text) {
                        Ok(weather) => {
                            differs(realm, weather);
                            None
                        }
                        Err(why) => Some(why),
                    }
                }
                MetaKey::PlayersHarmPlayers => {
                    let (harm, unread) = PlayersHarmPlayers::opened(Some(&text));
                    if unread.is_none() {
                        differs(realm, harm);
                    }
                    unread
                }
                MetaKey::Danger => {
                    let now = realm.get::<WorldDanger>().map(|danger| danger.named(text));
                    // One that no pack has any more waits for its pack.
                    let gone = now.as_ref().and_then(WorldDanger::gone).map(str::to_owned);
                    if let (Some(danger), None) = (now, &gone) {
                        differs(realm, danger);
                    }
                    gone.map(|name| format!("no pack has the danger `{name}`"))
                }
                _ => None,
            };
            if let Some(why) = unread {
                let key = key.as_str();
                warn!(key, why, "what was changed in a realm is as its file says");
            }
        }
    }
}
