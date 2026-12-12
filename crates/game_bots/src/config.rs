//! `bots.ron`, the configuration of a load test's bots (ADR 0030 step LT-5, layered as ADR
//! 0020 asks, INV-22): code default < the file named by `--config` < command-line flags. No
//! environment variable. Every value is checked on the merged result and every error is listed
//! at once. `config/bots.ron.example` is [`BotsConfig::template`] (a test keeps them equal).

#[cfg(test)]
mod tests;

use std::net::SocketAddr;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, Sourced, Template, check_range, parse_layer,
};
use game_sim::EDIT_COOLDOWN_TICKS;
use serde::{Deserialize, Serialize};

use crate::behaviour::{BotRng, Profile};
use crate::bot::is_local_address;

/// Version of the `bots.ron` format.
pub const CONFIG_VERSION: u32 = 1;
/// Bots in one run, at most: past the `load_test` server's ceiling (1,024) to find its knee.
pub const BOTS_RANGE: RangeInclusive<u32> = 1..=2_048;
pub const THREADS_RANGE: RangeInclusive<u32> = 1..=64;
pub const EDIT_INTERVAL_TICKS_RANGE: RangeInclusive<u32> = EDIT_COOLDOWN_TICKS..=3_600;
pub const JOINS_PER_SECOND_RANGE: RangeInclusive<u32> = 1..=1_000;
pub const DURATION_SECS_RANGE: RangeInclusive<u32> = 1..=86_400;
/// Each weight of the mix, at most.
pub const MIX_WEIGHT_MAX: u32 = 1_000;

const DEFAULT_SERVER: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 5000);
/// High enough not to take the ids of developers' own clients.
const DEFAULT_FIRST_ID: u64 = 1_000_000;
const DEFAULT_BOTS: u32 = 10;
const DEFAULT_THREADS: u32 = 4;
const DEFAULT_SEED: u64 = 0x424F_5453_0000_0001;
const DEFAULT_EDIT_INTERVAL_TICKS: u32 = 30;
const DEFAULT_JOINS_PER_SECOND: u32 = 20;
const DEFAULT_DURATION_SECS: u32 = 600;

/// How many bots of a run play each profile: relative weights, drawn per bot from the run's
/// seed (so the same seed gives every bot the same profile).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mix {
    pub idle: u32,
    pub crowd: u32,
    pub spread: u32,
    pub builder: u32,
}

impl Default for Mix {
    fn default() -> Self {
        Self {
            idle: 10,
            crowd: 50,
            spread: 30,
            builder: 10,
        }
    }
}

impl Mix {
    fn weights(self) -> [(Profile, u32); 4] {
        [
            (Profile::Idle, self.idle),
            (Profile::Crowd, self.crowd),
            (Profile::Spread, self.spread),
            (Profile::Builder, self.builder),
        ]
    }

    fn total(self) -> u64 {
        self.weights().iter().map(|&(_, w)| u64::from(w)).sum()
    }

    /// The profile of the bot drawing from `rng` (a valid mix: some weight above zero).
    pub fn pick(self, rng: &mut BotRng) -> Profile {
        let mut left = rng.below(self.total());
        for (profile, weight) in self.weights() {
            let weight = u64::from(weight);
            if left < weight {
                return profile;
            }
            left -= weight;
        }
        Profile::Idle
    }
}

/// One `bots.ron` file: every field optional, unknown keys refused with their position.
#[derive(Default, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct BotsLayer {
    version: Option<u32>,
    server: Option<SocketAddr>,
    first_id: Option<u64>,
    bots: Option<u32>,
    threads: Option<u32>,
    seed: Option<u64>,
    mix: Option<Mix>,
    edit_interval_ticks: Option<u32>,
    joins_per_second: Option<u32>,
    duration_secs: Option<u32>,
    stats_file: Option<String>,
}

/// The flags of `game_bots` that override the file.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    pub config: Option<PathBuf>,
    pub server: Option<SocketAddr>,
    pub bots: Option<u32>,
    pub threads: Option<u32>,
    pub seed: Option<u64>,
    pub seconds: Option<u32>,
    pub stats_file: Option<String>,
}

impl CommandLine {
    /// The flags `args` holds (the program name left out), each with a value.
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut line = Self::default();
        while let Some(flag) = args.next() {
            let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
            let bad = |e: &dyn std::fmt::Display| format!("{flag} {value}: {e}");
            match flag.as_str() {
                "--config" => line.config = Some(PathBuf::from(&value)),
                "--server" => line.server = Some(value.parse().map_err(|e| bad(&e))?),
                "--bots" => line.bots = Some(value.parse().map_err(|e| bad(&e))?),
                "--threads" => line.threads = Some(value.parse().map_err(|e| bad(&e))?),
                "--seed" => line.seed = Some(value.parse().map_err(|e| bad(&e))?),
                "--seconds" => line.seconds = Some(value.parse().map_err(|e| bad(&e))?),
                "--stats-file" => line.stats_file = Some(value),
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(line)
    }
}

/// A load test's bots, validated: each value with its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotsConfig {
    /// The server, on this machine or a private network only (INV-20).
    pub server: Sourced<SocketAddr>,
    /// The netcode id of the first bot; bot `i` is `first_id + i` (its player is
    /// `dev_client(first_id + i)`).
    pub first_id: Sourced<u64>,
    pub bots: Sourced<u32>,
    /// OS threads stepping the bots' apps.
    pub threads: Sourced<u32>,
    pub seed: Sourced<u64>,
    pub mix: Sourced<Mix>,
    pub edit_interval_ticks: Sourced<u32>,
    /// Bots started per second (the join ramp).
    pub joins_per_second: Sourced<u32>,
    pub duration_secs: Sourced<u32>,
    /// The bots' JSON Lines statistics (step LT-6); empty: none.
    pub stats_file: Sourced<String>,
}

impl BotsConfig {
    /// The configuration from the defaults, the file `file` (`(path, text)`, read by the
    /// caller) and the command line.
    pub fn load(file: Option<(&str, &str)>, line: &CommandLine) -> Result<Self, ConfigErrors> {
        let mut errors = ConfigErrors::default();
        let (layer, origin) = match file {
            Some((path, text)) => match parse_layer::<BotsLayer>(text, path) {
                Ok(layer) => (layer, ConfigOrigin::file(path)),
                Err(error) => {
                    errors.push(error);
                    return Err(errors);
                }
            },
            None => (BotsLayer::default(), ConfigOrigin::Default),
        };
        if let Some(version) = layer.version
            && version != CONFIG_VERSION
        {
            errors.push(ConfigError {
                field: "version".to_owned(),
                origin: origin.clone(),
                message: format!("version {version}; this build reads version {CONFIG_VERSION}"),
            });
        }
        let cli = |flag: &'static str| ConfigOrigin::Cli { flag };
        let config = Self {
            server: Sourced::resolve(
                DEFAULT_SERVER,
                [
                    origin.attach(layer.server),
                    cli("--server").attach(line.server),
                ],
            ),
            first_id: Sourced::resolve(DEFAULT_FIRST_ID, [origin.attach(layer.first_id)]),
            bots: Sourced::resolve(
                DEFAULT_BOTS,
                [origin.attach(layer.bots), cli("--bots").attach(line.bots)],
            ),
            threads: Sourced::resolve(
                DEFAULT_THREADS,
                [
                    origin.attach(layer.threads),
                    cli("--threads").attach(line.threads),
                ],
            ),
            seed: Sourced::resolve(
                DEFAULT_SEED,
                [origin.attach(layer.seed), cli("--seed").attach(line.seed)],
            ),
            mix: Sourced::resolve(Mix::default(), [origin.attach(layer.mix)]),
            edit_interval_ticks: Sourced::resolve(
                DEFAULT_EDIT_INTERVAL_TICKS,
                [origin.attach(layer.edit_interval_ticks)],
            ),
            joins_per_second: Sourced::resolve(
                DEFAULT_JOINS_PER_SECOND,
                [origin.attach(layer.joins_per_second)],
            ),
            duration_secs: Sourced::resolve(
                DEFAULT_DURATION_SECS,
                [
                    origin.attach(layer.duration_secs),
                    cli("--seconds").attach(line.seconds),
                ],
            ),
            stats_file: Sourced::resolve(
                String::new(),
                [
                    origin.attach(layer.stats_file),
                    cli("--stats-file").attach(line.stats_file.clone()),
                ],
            ),
        };
        config.check(&mut errors);
        errors.into_result(config)
    }

    fn check(&self, errors: &mut ConfigErrors) {
        let mut fail = |field: &str, origin: &ConfigOrigin, message: String| {
            errors.push(ConfigError {
                field: field.to_owned(),
                origin: origin.clone(),
                message,
            });
        };
        if !is_local_address(self.server.value) {
            fail(
                "server",
                &self.server.origin,
                "bots only connect to this machine or a private network (INV-20)".to_owned(),
            );
        }
        if self.first_id.value == 0
            || self
                .first_id
                .value
                .checked_add(u64::from(self.bots.value))
                .is_none()
        {
            fail(
                "first_id",
                &self.first_id.origin,
                "the bots' ids must be 1 or more and fit in a u64".to_owned(),
            );
        }
        let mix = self.mix.value;
        if mix.total() == 0 || mix.weights().iter().any(|&(_, w)| w > MIX_WEIGHT_MAX) {
            fail(
                "mix",
                &self.mix.origin,
                format!("each weight 0 to {MIX_WEIGHT_MAX}, at least one above 0"),
            );
        }
        check_range("bots", &self.bots, BOTS_RANGE, errors);
        check_range("threads", &self.threads, THREADS_RANGE, errors);
        check_range(
            "edit_interval_ticks",
            &self.edit_interval_ticks,
            EDIT_INTERVAL_TICKS_RANGE,
            errors,
        );
        check_range(
            "joins_per_second",
            &self.joins_per_second,
            JOINS_PER_SECOND_RANGE,
            errors,
        );
        check_range(
            "duration_secs",
            &self.duration_secs,
            DURATION_SECS_RANGE,
            errors,
        );
    }

    /// Bot `index`'s netcode id.
    pub fn id_of(&self, index: u32) -> u64 {
        self.first_id.value.saturating_add(u64::from(index))
    }

    /// Bot `index`'s random source and profile, from the run's seed.
    pub fn bot(&self, index: u32) -> (BotRng, Profile) {
        let mut rng = BotRng::for_bot(self.seed.value, u64::from(index));
        let profile = self.mix.value.pick(&mut rng);
        (rng, profile)
    }

    /// The commented default file, `config/bots.ron.example`.
    pub fn template() -> Result<String, ConfigErrors> {
        Template::new(
            "Load-test bots (ADR 0030): `game_bots --config bots.ron`. Flags override the\n\
             file: --server, --bots, --threads, --seed, --seconds, --stats-file.",
        )
        .field("version", "Format version.", &CONFIG_VERSION)
        .field(
            "server",
            "The server's UDP address: this machine or a private network only.",
            &DEFAULT_SERVER,
        )
        .field(
            "first_id",
            "Netcode id of the first bot; bot i is first_id + i (development identities: reuse\n\
             the same range on a fresh copy of the world, each new id is a player row).",
            &DEFAULT_FIRST_ID,
        )
        .field(
            "bots",
            &format!(
                "Bots in the run. Range: {} to {}.",
                BOTS_RANGE.start(),
                BOTS_RANGE.end()
            ),
            &DEFAULT_BOTS,
        )
        .field(
            "threads",
            &format!(
                "OS threads stepping the bots. Range: {} to {}.",
                THREADS_RANGE.start(),
                THREADS_RANGE.end()
            ),
            &DEFAULT_THREADS,
        )
        .field(
            "seed",
            "Seed of the bots' behaviours and profiles: the same seed, the same run.",
            &DEFAULT_SEED,
        )
        .field(
            "mix",
            &format!(
                "Relative weights of the profiles: idle stands still, crowd walks around the\n\
                 spawn, spread walks away, builder digs. Each 0 to {MIX_WEIGHT_MAX}."
            ),
            &Mix::default(),
        )
        .field(
            "edit_interval_ticks",
            &format!(
                "Ticks between two of a builder's edits. Range: {} to {}.",
                EDIT_INTERVAL_TICKS_RANGE.start(),
                EDIT_INTERVAL_TICKS_RANGE.end()
            ),
            &DEFAULT_EDIT_INTERVAL_TICKS,
        )
        .field(
            "joins_per_second",
            &format!(
                "Bots started per second. Range: {} to {}.",
                JOINS_PER_SECOND_RANGE.start(),
                JOINS_PER_SECOND_RANGE.end()
            ),
            &DEFAULT_JOINS_PER_SECOND,
        )
        .field(
            "duration_secs",
            &format!(
                "How long the bots play, from the first join. Range: {} to {}.",
                DURATION_SECS_RANGE.start(),
                DURATION_SECS_RANGE.end()
            ),
            &DEFAULT_DURATION_SECS,
        )
        .field(
            "stats_file",
            "JSON Lines file of the bots' statistics. Empty: none.",
            &String::new(),
        )
        .finish()
    }
}
