//! What the file of a realm says of it, beside its land: its sky, its hour, how dangerous it is, whether players harm one
//! another there and what the dead leave. What it does not say is the world's, and follows it (`realm::begins_as_main`).

use bevy::prelude::EntityWorldMut;
use game_content::pack::OnDeath;
use game_content::realms::RealmDef;
use game_content::skies::PackSkies;
use game_sim::{HOURS_PER_THOUSANDTH, Skies};

use crate::between_players::PlayersHarmPlayers;
use crate::danger::WorldDanger;
use crate::inventory::DropsOnDeath;
use crate::realm::{MainState as _, differs};
use crate::skies::{RealmSky, WorldDay, WorldWeather};

/// What a realm has of its own.
#[derive(Clone, Default, Debug)]
pub(super) struct RealmRules {
    pub sky: RealmSky,
    /// In thousandths of an hour.
    hour: Option<u16>,
    danger: Option<String>,
    players_harm: Option<bool>,
    on_death: Option<OnDeath>,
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
        }
    }

    /// Gives them to `realm`, of seed `seed`, which just opened with what the world has.
    pub(super) fn give(self, realm: &mut EntityWorldMut<'_>, seed: u64) {
        realm.insert(self.sky);
        if self.sky != RealmSky::default() {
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
        if let Some(hour) = self.hour {
            let hour = u32::from(hour) * HOURS_PER_THOUSANDTH;
            differs(realm, WorldDay::still(hour));
        }
        if let Some(name) = self.danger {
            let of_the_world = realm.world().main_state::<WorldDanger>();
            if let Some(danger) = of_the_world.map(|danger| danger.named(name)) {
                differs(realm, danger);
            }
        }
        if let Some(harm) = self.players_harm {
            differs(realm, PlayersHarmPlayers(harm));
        }
        if let Some(said) = self.on_death {
            differs(realm, DropsOnDeath::of(said));
        }
    }
}
