//! `bots.ron`, the configuration of a load test's bots (ADR 0030 step LT-5, layered as ADR
//! 0020 asks, INV-22): code default < the file named by `--config` < command-line flags. No
//! environment variable. Every value is checked on the merged result and every error is listed
//! at once. `config/bots.ron.example` is [`BotsConfig::template`] (a test keeps them equal).

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, Sourced, Template, check_range, parse_layer,
};
use game_content::pack::is_valid_pack_id;
use game_voxel::registry::is_valid_name;
use serde::Deserialize;

pub use crate::behaviour::Mix;
use crate::behaviour::{BehaviourParams, BotRng, Check, Params as _, Profile};
use crate::bot::is_local_address;
use crate::requires::{self, Requires};
use crate::session::SessionParams;

/// Version of the `bots.ron` format.
pub const CONFIG_VERSION: u32 = 1;
/// Bots in one run, at most: past the `load_test` server's ceiling (1,024) to find its knee.
pub const BOTS_RANGE: RangeInclusive<u32> = 1..=2_048;
pub const THREADS_RANGE: RangeInclusive<u32> = 1..=64;
pub const JOINS_PER_SECOND_RANGE: RangeInclusive<u32> = 1..=1_000;
pub const DURATION_SECS_RANGE: RangeInclusive<u32> = 1..=86_400;
/// The numbers that `cargo xtask load-test` writes in the server's settings itself.
const OF_THE_HARNESS: [&str; 6] = [
    "version",
    "max_players",
    "seed",
    "db_queue_capacity",
    "metrics_interval_ms",
    "mining_tolerance_ticks",
];
/// Each weight of the mix, at most.
pub const MIX_WEIGHT_MAX: u32 = 1_000;

const DEFAULT_SERVER: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 5000);
/// High enough not to take the ids of developers' own clients.
const DEFAULT_FIRST_ID: u64 = 1_000_000;
const DEFAULT_BOTS: u32 = 10;
const DEFAULT_THREADS: u32 = 4;
const DEFAULT_SEED: u64 = 0x424F_5453_0000_0001;
const DEFAULT_JOINS_PER_SECOND: u32 = 20;
const DEFAULT_DURATION_SECS: u32 = 600;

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
    behaviours: Option<BehaviourParams>,
    /// The first name of `behaviours.builder.interval_ticks`, still read.
    edit_interval_ticks: Option<u32>,
    session: Option<SessionParams>,
    mode: Option<String>,
    packs: Option<Vec<String>>,
    settings: Option<BTreeMap<String, u32>>,
    requires: Option<Requires>,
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
    /// Print what the bots would play ([`crate::scenario`]) and stop.
    pub describe: bool,
}

impl CommandLine {
    /// The flags `args` holds (the program name left out), each with a value but `--describe`.
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut line = Self::default();
        while let Some(flag) = args.next() {
            if flag == "--describe" {
                line.describe = true;
                continue;
            }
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
    pub behaviours: Sourced<BehaviourParams>,
    /// What each bot asks for because it joins ([`crate::session`]).
    pub session: Sourced<SessionParams>,
    /// The mode the run's new world starts in (ADR 0099), by its full name; empty: the one its packs propose. The
    /// bots do nothing with it: whoever starts the server does.
    pub mode: Sourced<String>,
    /// The packs added to the game in the run's new world, by id: likewise.
    pub packs: Sourced<Vec<String>>,
    /// Numbers of the server's settings, by name: likewise.
    pub settings: Sourced<BTreeMap<String, u32>>,
    /// What the run must have exercised ([`crate::requires`]).
    pub requires: Sourced<Requires>,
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
        let mut behaviours = layer.behaviours;
        if let Some(interval) = layer.edit_interval_ticks {
            if behaviours.is_some() {
                errors.push(ConfigError {
                    field: "edit_interval_ticks".to_owned(),
                    origin: origin.clone(),
                    message: "the old name of `behaviours.builder.interval_ticks`: set that one \
                              only"
                        .to_owned(),
                });
            }
            behaviours.get_or_insert_default().builder.interval_ticks = interval;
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
            behaviours: Sourced::resolve(BehaviourParams::default(), [origin.attach(behaviours)]),
            session: Sourced::resolve(SessionParams::default(), [origin.attach(layer.session)]),
            mode: Sourced::resolve(String::new(), [origin.attach(layer.mode)]),
            packs: Sourced::resolve(Vec::new(), [origin.attach(layer.packs)]),
            settings: Sourced::resolve(BTreeMap::new(), [origin.attach(layer.settings)]),
            requires: Sourced::resolve(Requires::new(), [origin.attach(layer.requires)]),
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
        if !self.mode.value.is_empty() && !is_valid_name(&self.mode.value) {
            fail(
                "mode",
                &self.mode.origin,
                "the full name of a mode, `ns:mode`, or nothing".to_owned(),
            );
        }
        if !self.packs.value.iter().all(|id| is_valid_pack_id(id)) {
            fail(
                "packs",
                &self.packs.origin,
                "ids of packs of the content's folder".to_owned(),
            );
        }
        // What the harness says itself is not said twice.
        let is_setting = |name: &String| {
            let word = |byte: u8| byte.is_ascii_lowercase() || byte == b'_';
            !name.is_empty() && name.bytes().all(word) && !OF_THE_HARNESS.contains(&name.as_str())
        };
        if !self.settings.value.keys().all(is_setting) {
            fail(
                "settings",
                &self.settings.origin,
                format!("settings of the server that are numbers, {OF_THE_HARNESS:?} aside"),
            );
        }
        for (name, least) in &self.requires.value {
            let refusal = if *least == 0 {
                Some("at least 1: 0 requires nothing".to_owned())
            } else {
                requires::refusal(name, mix)
            };
            if let Some(refusal) = refusal {
                fail(&format!("requires.{name}"), &self.requires.origin, refusal);
            }
        }
        check_range("bots", &self.bots, BOTS_RANGE, errors);
        check_range("threads", &self.threads, THREADS_RANGE, errors);
        self.behaviours.value.check(&self.behaviours.origin, errors);
        self.session.value.check(&mut Check::new(
            "session".to_owned(),
            &self.session.origin,
            errors,
        ));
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
        let template = Template::new(
            "Load-test bots (ADR 0030): `game_bots --config bots.ron`. Flags override the\n\
             file: --server, --bots, --threads, --seed, --seconds, --stats-file. With\n\
             --describe it only prints what the bots would play.",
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
        .field("mix", &mix_doc(), &Mix::default())
        .section(
            "behaviours",
            "Parameters of the profiles that have some, checked even for one nobody plays.",
        );
        let template = BehaviourParams::default()
            .describe(template)
            .end_section()
            .section(
                "session",
                "What every bot asks for when it joins, as a player's client does. By default\n\
                 nothing, which costs the server less than a player.",
            );
        SessionParams::default()
            .describe(template)
            .end_section()
            .field(
                "mode",
                "The mode the run's new world starts in, by its full name: `cargo xtask load-test`\n\
                 writes it in the server's settings. Empty: the one the packs propose. The bots\n\
                 that place blocks take them from the catalogue: a mode without one gives none.",
                &String::new(),
            )
            .field(
                "packs",
                "The packs added to the game in the run's new world, by id: written there too.",
                &Vec::<String>::new(),
            )
            .field(
                "settings",
                "Numbers of the server's settings for the run, written there too. Ex.\n\
                 {\"realms_open_most\": 128}.",
                &BTreeMap::<String, u32>::new(),
            )
            .field(
                "requires",
                "What a load test must have exercised, or it fails: counters, each with the least\n\
                 it must rise by while every bot plays. \"server.fluid_steps\": 1000 is a number of\n\
                 the server's metrics rows, \"builder.edit_request.accepted\": 50 what the bots of\n\
                 a profile did (sent, accepted or rejected).",
                &Requires::new(),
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

/// The mix's comment in the template: every profile and what it does.
fn mix_doc() -> String {
    let mut doc = format!(
        "Relative weights of the profiles, each 0 to {MIX_WEIGHT_MAX}; one left out is not played:"
    );
    for profile in Profile::ALL {
        doc.push_str(&format!("\n- {}: {}", profile.name(), profile.what()));
    }
    doc
}
