//! What a run's bots play, whatever their number and their seed: written by `game_bots
//! --describe` and in the header of the stats, and named by a **key** in the history of load
//! tests (`cargo xtask load-test --record`), so that only runs of the same load are compared.
//!
//! The key comes from the values resolved, not from the file: a comment does not change it, a
//! default changed in the code does. A behaviour that nobody plays is not part of it, so adding
//! one changes no key; nor is the `session` that asks for nothing.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use crate::behaviour::Profile;
use crate::config::BotsConfig;
use crate::requires::Requires;
use crate::session::SessionParams;

/// Version of the description, and of what the key is made from.
pub const SCENARIO_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Scenario {
    pub format: u32,
    pub key: String,
    /// The bots of this run that play each behaviour.
    pub bots: BTreeMap<Profile, u32>,
    /// Every behaviour some bot may play.
    pub behaviours: BTreeMap<Profile, Played>,
    pub joins_per_second: u32,
    pub session: SessionParams,
    /// The mode the server's new world must start in, empty for the one its packs propose.
    pub mode: String,
    /// The packs that world adds to the game, and the numbers its server's settings say.
    pub packs: Vec<String>,
    pub settings: BTreeMap<String, u32>,
    /// Whether some bot needs a right that a player does not have: the server's world must then
    /// allow cheats, and the rights be given (`wants` in the stats' rows).
    pub needs_rights: bool,
    /// The first bot's client id, the others following it: whom to save in the world first
    /// (`cargo xtask load-test --scatter`). Not in the key: it changes nothing that they do.
    pub first_id: u64,
    /// What the run must have exercised. Not in the key: it changes nothing that the bots do.
    pub requires: Requires,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Played {
    pub weight: u32,
    /// `null`: it has none.
    pub params: serde_json::Value,
}

impl Scenario {
    pub fn new(config: &BotsConfig) -> Result<Self, serde_json::Error> {
        let joins_per_second = config.joins_per_second.value;
        let mut behaviours = BTreeMap::new();
        // The key's text, in the list's order. Not from the `Value`: the order of its fields
        // depends on a Cargo feature that another crate may turn on.
        let mut text = format!("{SCENARIO_FORMAT_VERSION}\njoins_per_second {joins_per_second}\n");
        for (profile, weight) in config.mix.value.weights() {
            if weight == 0 {
                continue;
            }
            let params = config.behaviours.value.json(profile)?;
            let _ = writeln!(text, "{} {weight} {params}", profile.name());
            let params = serde_json::from_str(&params)?;
            behaviours.insert(profile, Played { weight, params });
        }
        let session = config.session.value.clone();
        if session != SessionParams::default() {
            let _ = writeln!(text, "session {}", serde_json::to_string(&session)?);
        }
        let mode = config.mode.value.clone();
        if !mode.is_empty() {
            let _ = writeln!(text, "mode {mode}");
        }
        let (packs, settings) = (config.packs.value.clone(), config.settings.value.clone());
        if !packs.is_empty() {
            let _ = writeln!(text, "packs {packs:?}");
        }
        for (name, number) in &settings {
            let _ = writeln!(text, "setting {name} {number}");
        }
        let mut bots = BTreeMap::new();
        for index in 0..config.bots.value {
            *bots.entry(config.bot(index).1).or_default() += 1;
        }
        Ok(Self {
            format: SCENARIO_FORMAT_VERSION,
            key: format!("{:016x}", fnv(&text)),
            bots,
            needs_rights: behaviours
                .keys()
                .any(|&profile| !config.behaviours.value.needs(profile).is_empty()),
            behaviours,
            first_id: config.first_id.value,
            joins_per_second,
            session,
            mode,
            packs,
            settings,
            requires: config.requires.value.clone(),
        })
    }
}

/// FNV-1a, 64 bits, written out: a key recorded today must be the same with every toolchain.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CommandLine;

    fn scenario(text: &str) -> Scenario {
        let config = BotsConfig::load(Some(("bots.ron", text)), &CommandLine::default()).unwrap();
        Scenario::new(&config).unwrap()
    }

    fn key(text: &str) -> String {
        scenario(text).key
    }

    #[test]
    fn the_key_follows_what_the_bots_do_and_nothing_else() {
        let base = key("(mix: (crowd: 5, builder: 5))");
        for same in [
            "// A comment.\n(mix: (builder: 5, crowd: 5), /* another */)",
            "(mix: (idle: 0, crowd: 5, spread: 0, builder: 5))",
            "(mix: (crowd: 5, builder: 5), behaviours: (builder: (interval_ticks: 30)))",
            // The plan names these.
            "(mix: (crowd: 5, builder: 5), bots: 900, seed: 4, threads: 2, duration_secs: 7)",
            "(mix: (crowd: 5, builder: 5), first_id: 77, stats_file: \"a\")",
            "(mix: (crowd: 5, builder: 5), requires: {\"server.edits_accepted\": 9})",
            "(mix: (crowd: 5, builder: 5), session: (view_distance: 0, looks: []))",
            "(mix: (crowd: 5, builder: 5), mode: \"\")",
            "(mix: (crowd: 5, builder: 5), packs: [], settings: {})",
        ] {
            assert_eq!(key(same), base, "{same}");
        }
        for other in [
            "(mix: (crowd: 5, builder: 4))",
            "(mix: (crowd: 5))",
            "(mix: (crowd: 5, spread: 5))",
            "(mix: (crowd: 5, builder: 5), behaviours: (builder: (interval_ticks: 31)))",
            "(mix: (crowd: 5, builder: 5), joins_per_second: 21)",
            "(mix: (crowd: 5, builder: 5), session: (far_view: 1))",
            "(mix: (crowd: 5, builder: 5), mode: \"ns:free\")",
            "(mix: (crowd: 5, builder: 5), packs: [\"ns\"])",
            "(mix: (crowd: 5, builder: 5), settings: {\"some_most\": 1})",
            "(mix: (crowd: 5, builder: 5), settings: {\"some_most\": 2})",
            "(mix: (crowd: 5, builder: 5), session: (looks: [(shape: \"slim\")]))",
        ] {
            assert_ne!(key(other), base, "{other}");
        }
        // Nobody builds: how fast they would does not matter.
        assert_eq!(
            key("(mix: (crowd: 5), behaviours: (builder: (interval_ticks: 31)))"),
            key("(mix: (crowd: 5))")
        );
    }

    /// The keys in the history: a difference means that new load tests no longer compare with
    /// the recorded ones. If that is wanted, say so in the commit.
    #[test]
    fn the_shipped_scenarios_keep_their_keys() {
        let keys = [
            key("()"),
            key(include_str!("../../../config/load-test/crowd.ron")),
            key(include_str!("../../../config/load-test/spread.ron")),
            key(include_str!("../../../config/load-test/flow.ron")),
            key(include_str!("../../../config/load-test/flow-control.ron")),
            key(include_str!("../../../config/load-test/session.ron")),
            key(include_str!("../../../config/load-test/play.ron")),
            key(include_str!("../../../config/load-test/mechanics.ron")),
        ];
        assert_eq!(
            keys,
            [
                "0a7ab052ad7ae1b9",
                "31bb697b2c9e9a77",
                "c9940745f7dd839d",
                "0307e714eeefcbf0",
                "8b7d263e41cc24fa",
                "1b03b090dc6ac497",
                "caeea4a0e92384f7",
                "c12822c991f9cfbf",
            ]
        );
    }

    #[test]
    fn the_description_counts_every_bot_and_shows_the_parameters() {
        let described = scenario("(bots: 300, mix: (crowd: 5, builder: 5))");
        assert_eq!(described.bots.values().sum::<u32>(), 300);
        assert_eq!(
            described.bots.keys().copied().collect::<Vec<_>>(),
            [Profile::Crowd, Profile::Builder]
        );
        let json = serde_json::to_value(&described).unwrap();
        assert_eq!(
            json["behaviours"],
            serde_json::json!({
                "crowd": { "weight": 5, "params": null },
                "builder": { "weight": 5, "params": { "interval_ticks": 30 } },
            })
        );
    }
}
