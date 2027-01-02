//! Every check on the merged values, their errors reported at once: names, bounds, the checks
//! across settings and the exposure (INV-20).

use std::fmt::Display;

use bevy::log::tracing_subscriber::EnvFilter;
use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, Sourced, check_ceiling, check_range,
};

use super::{MAX_PLAYERS, ServerConfig};
use crate::config::env;
use crate::exposure::{Exposure, check_exposure};
use crate::rights::MAX_INITIAL_ADMINS;
use crate::shutdown::MIN_SHUTDOWN_DRAIN_MS;
use crate::world::{MAX_SPAWN_PREGEN_RADIUS, validate_world_name};

impl ServerConfig {
    /// Every check on the merged values, adding to the errors of the sources; the exposure
    /// if nothing failed.
    pub(super) fn validate(&self, mut errors: ConfigErrors) -> Result<Exposure, ConfigErrors> {
        // Named after the source's key: an old file's `world_radius: 12` must be findable.
        let deprecated = match &self.spawn_pregen_radius.origin {
            ConfigOrigin::Env { name } => *name == env::WORLD_RADIUS,
            ConfigOrigin::File { .. } => self.pregen_from_world_radius,
            _ => false,
        };
        floor_and_ceiling(
            if deprecated {
                "world_radius (deprecated name of spawn_pregen_radius)"
            } else {
                "spawn_pregen_radius"
            },
            &self.spawn_pregen_radius,
            0,
            MAX_SPAWN_PREGEN_RADIUS,
            &mut errors,
        );
        floor_and_ceiling(
            "max_players",
            &self.max_players,
            1,
            MAX_PLAYERS,
            &mut errors,
        );
        if let Err(message) = validate_world_name(&self.world_name.value) {
            errors.push(ConfigError {
                field: "world_name".to_owned(),
                origin: self.world_name.origin.clone(),
                message,
            });
        }
        if !self.game_pack.value.is_empty()
            && !game_content::pack::is_valid_pack_id(&self.game_pack.value)
        {
            errors.push(ConfigError {
                field: "game_pack".to_owned(),
                origin: self.game_pack.origin.clone(),
                message: "a pack id: `[a-z0-9_]+`, or empty for the only game pack".to_owned(),
            });
        }
        for id in &self.packs.value {
            if !game_content::pack::is_valid_pack_id(id) {
                errors.push(ConfigError {
                    field: "packs".to_owned(),
                    origin: self.packs.origin.clone(),
                    message: format!("`{id}` is not a pack id: `[a-z0-9_]+`"),
                });
            }
        }
        if self.worlds_dir.value.as_os_str().is_empty() {
            errors.push(ConfigError {
                field: "worlds_dir".to_owned(),
                origin: self.worlds_dir.origin.clone(),
                message: "must not be empty (\".\" is the working directory)".to_owned(),
            });
        }
        self.check_file_settings(&mut errors);
        // INV-20 on the merged values: whichever source set them.
        let exposure = check_exposure(self.bind_addr.value.ip(), self.allow_lan.value)
            .unwrap_or_else(|e| {
                errors.push(ConfigError {
                    field: "bind_addr".to_owned(),
                    origin: self.bind_addr.origin.clone(),
                    message: e.to_string(),
                });
                Exposure::Loopback
            });
        errors.into_result(exposure)
    }

    /// `then` check of `streaming_burst_bytes`. The burst caps the budget: below the per-tick
    /// refill, it would silently lower it.
    pub(super) fn check_burst_covers_refill(&self, errors: &mut ConfigErrors) {
        if self.streaming_burst_bytes.value < self.streaming_bytes_per_tick.value {
            errors.push(ConfigError {
                field: "streaming_burst_bytes".to_owned(),
                origin: self.streaming_burst_bytes.origin.clone(),
                message: format!(
                    "{} is below streaming_bytes_per_tick ({}): it must be at least that",
                    self.streaming_burst_bytes.value, self.streaming_bytes_per_tick.value
                ),
            });
        }
    }

    /// The drawn radius of `streaming_radius` (`R - 2`, at least 1): what bounds the player
    /// interest radius (ADR 0032).
    pub(super) fn drawn_radius(&self) -> u32 {
        u32::try_from(self.streaming_radius.value.saturating_sub(2))
            .unwrap_or(0)
            .max(1)
    }

    /// `then` check of `entity_interest_radius` (ADR 0032): the radius stays within the terrain
    /// its observers draw along the axes. A radius set past it is refused; the default one is
    /// lowered to it (`interest_limits`), so lowering `streaming_radius` alone still works.
    /// The bound is approximate on purpose: interest is a square of columns and the drawn
    /// terrain a disc, so in the corners and in the hysteresis band a player may stay
    /// visible up to about `(R + h + 1) * sqrt(2)` chunks, past the drawn edge (the fog,
    /// opaque at `(streaming_radius - 2) * 32` blocks, hides it there).
    pub(super) fn check_interest_within_drawn(&self, errors: &mut ConfigErrors) {
        let drawn = self.drawn_radius();
        if self.entity_interest_radius.origin != ConfigOrigin::Default
            && self.entity_interest_radius.value > drawn
        {
            errors.push(ConfigError {
                field: "entity_interest_radius".to_owned(),
                origin: self.entity_interest_radius.origin.clone(),
                message: format!(
                    "{} is above the drawn radius ({drawn}, streaming_radius - 2): players \
                     would be shown standing beyond the terrain their observers draw",
                    self.entity_interest_radius.value
                ),
            });
        }
    }

    /// `then` check of `max_modified_chunks_per_client`. A quota above the global cap would
    /// never apply: say so rather than clamp.
    pub(super) fn check_quota_within_cap(&self, errors: &mut ConfigErrors) {
        if self.max_modified_chunks_per_client.value > self.max_modified_chunks.value {
            errors.push(ConfigError {
                field: "max_modified_chunks_per_client".to_owned(),
                origin: self.max_modified_chunks_per_client.origin.clone(),
                message: format!(
                    "{} is above max_modified_chunks ({}): it must be at most that",
                    self.max_modified_chunks_per_client.value, self.max_modified_chunks.value
                ),
            });
        }
    }

    /// `then` check of `shutdown_close_reserve_ms`: the reserve leaves the stopping frames and
    /// the drain at least `MIN_SHUTDOWN_DRAIN_MS` of the timeout.
    pub(super) fn check_close_reserve_fits(&self, errors: &mut ConfigErrors) {
        if self.shutdown_save_timeout_ms.value
            < self
                .shutdown_close_reserve_ms
                .value
                .saturating_add(MIN_SHUTDOWN_DRAIN_MS)
        {
            errors.push(ConfigError {
                field: "shutdown_close_reserve_ms".to_owned(),
                origin: self.shutdown_close_reserve_ms.origin.clone(),
                message: format!(
                    "must leave at least {MIN_SHUTDOWN_DRAIN_MS} ms of shutdown_save_timeout_ms \
                     ({}) for stopping and saving",
                    self.shutdown_save_timeout_ms.value
                ),
            });
        }
    }

    /// `then` check of `db_queue_capacity`. The load queue has this capacity too: every
    /// acquire in flight must find room in it, or its load waits for one
    /// (`reports/Chunk existence index.md`, settings table), and so must every join's player
    /// load (review of S4c-3): with the chunk acquires alone filling it, a join
    /// would find it full tick after tick until its timeout.
    pub(super) fn check_queue_holds_acquires(&self, errors: &mut ConfigErrors) {
        // The far view's builds and stored row reads queue loads too (ADR 0046), each at most
        // `far_max_build_tasks` in flight.
        let far = self.far_max_build_tasks.value.saturating_mul(2);
        let needed = self
            .generation_max_tasks
            .value
            .saturating_add(self.max_players.value)
            .saturating_add(far);
        if self.db_queue_capacity.value < needed {
            errors.push(ConfigError {
                field: "db_queue_capacity".to_owned(),
                origin: self.db_queue_capacity.origin.clone(),
                message: format!(
                    "must be at least generation_max_tasks + max_players + 2 x \
                     far_max_build_tasks ({} + {} + {far}): each chunk acquire in flight, \
                     each joining player, each far view build and stored row read may queue a \
                     load",
                    self.generation_max_tasks.value, self.max_players.value
                ),
            });
        }
    }

    /// `admins`: at most [`MAX_INITIAL_ADMINS`], each a player number (not 0), once.
    pub(super) fn check_admins(&self, errors: &mut ConfigErrors) {
        let admins = &self.admins.value.0;
        let mut message = None;
        if admins.len() > MAX_INITIAL_ADMINS {
            message = Some(format!("at most {MAX_INITIAL_ADMINS} players"));
        } else if admins.contains(&0) {
            message = Some("0 is no player number".to_owned());
        } else {
            let mut seen = std::collections::BTreeSet::new();
            if let Some(twice) = admins.iter().find(|player| !seen.insert(**player)) {
                message = Some(format!("player {twice} is listed twice"));
            }
        }
        if let Some(message) = message {
            errors.push(ConfigError {
                field: "admins".to_owned(),
                origin: self.admins.origin.clone(),
                message,
            });
        }
    }

    /// `then` check of `realm_modes_never`: rules there are.
    pub(super) fn check_modes_never(&self, errors: &mut ConfigErrors) {
        if let Err(name) = self.realm_modes_never.value.rules() {
            errors.push(ConfigError {
                field: "realm_modes_never".to_owned(),
                origin: self.realm_modes_never.origin.clone(),
                message: format!("no rule of a mode is called {name:?}"),
            });
        }
    }

    /// `then` check of `realm_guards`: ids a pack may have.
    pub(super) fn check_realm_guards(&self, errors: &mut ConfigErrors) {
        if let Some(id) = self.realm_guards.value.wrong() {
            errors.push(ConfigError {
                field: "realm_guards".to_owned(),
                origin: self.realm_guards.origin.clone(),
                message: format!("{id:?} is no id of a pack"),
            });
        }
    }

    /// `then` check of `log_filter`: a filter `tracing` can read.
    pub(super) fn check_log_filter(&self, errors: &mut ConfigErrors) {
        if let Err(e) = EnvFilter::builder().parse(&self.log_filter.value) {
            errors.push(ConfigError {
                field: "log_filter".to_owned(),
                origin: self.log_filter.origin.clone(),
                message: format!("invalid tracing filter: {e}"),
            });
        }
    }
}

/// `min <= value <= ceiling`; above the ceiling, the "never raise it" error.
pub(super) fn floor_and_ceiling<T: PartialOrd + Display + Copy>(
    field: &str,
    value: &Sourced<T>,
    min: T,
    ceiling: T,
    errors: &mut ConfigErrors,
) {
    if value.value < min {
        check_range(field, value, min..=ceiling, errors);
    } else {
        check_ceiling(field, value, ceiling, errors);
    }
}
