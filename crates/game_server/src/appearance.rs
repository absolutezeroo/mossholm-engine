//! Players' looks (ADR 0043 and its amendment of 2026-12-21): a client declares its look by
//! names (`ClientIntent::SetAppearance`), the server resolves it against its own player
//! character (`game_content::skins::resolve_look`: never refused, unknown names fall back to the
//! defaults) and replicates the result as `game_net::PlayerAppearance` on the player. The look
//! is a profile property: nothing is persisted, the client sends it at every connection (the
//! account service will be the source later, replacing only where the declaration comes from).
//!
//! Bounds (INV-02): a request costs constant work where it is read (`intents::read_intents`
//! keeps the latest one on the player, [`AppearanceRequest`]), and is applied at most once per
//! [`AppearanceLimits::cooldown_ticks`] per player ([`apply_appearances`]); a resolution is
//! bounded by the protocol's caps (8 layers, 16 colours, 6 parts, names of 32 bytes).

use bevy::prelude::*;
use game_content::skins::SkinsDef;
use game_net::PlayerAppearance;
use game_protocol::Appearance;
use game_sim::Tick;

use crate::schedule::{ServerSet, Step};

/// Default server ticks between two looks applied to one player (1 s at 30 Hz).
pub const DEFAULT_APPEARANCE_COOLDOWN_TICKS: u32 = 30;
/// Code ceiling of [`AppearanceLimits::cooldown_ticks`] (one minute).
pub const MAX_APPEARANCE_COOLDOWN_TICKS: u32 = 1_800;

/// The game's player character, the looks are resolved against (the game pack's
/// `player_character`, ADR 0039 amendment). Without it (a game without a blocky character, or a
/// test server) players get no appearance and requests are dropped.
#[derive(Resource, Clone, Debug)]
pub struct PlayerLooks(pub SkinsDef);

/// How often a player's look may change (`server.ron`'s `appearance_cooldown_ticks`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct AppearanceLimits {
    pub cooldown_ticks: u32,
}

impl Default for AppearanceLimits {
    fn default() -> Self {
        Self {
            cooldown_ticks: DEFAULT_APPEARANCE_COOLDOWN_TICKS,
        }
    }
}

/// On each player: the latest look its client declared and not applied yet (a newer one
/// replaces it), and when the last one was applied.
// ponytail: the cooldown starts again with each connection (the request lives on the player
// entity, not per `PlayerId` as INV-20 wants for quotas); a reconnection is far costlier than a
// look, so it only lets a client skip one cooldown per join. Keep it per `PlayerId` in
// `Sessions` if looks ever cost more.
#[derive(Component, Clone, Default, Debug)]
pub struct AppearanceRequest {
    pending: Option<Appearance>,
    last_applied: Option<Tick>,
    /// Requests replaced before they were applied (a client changing its look faster than
    /// the cooldown, or flooding).
    pub superseded: u32,
}

impl AppearanceRequest {
    /// Records `look` as the one to apply next. Constant work.
    pub fn request(&mut self, look: Appearance) {
        if self.pending.replace(look).is_some() {
            self.superseded = self.superseded.saturating_add(1);
        }
    }

    /// The pending look, if the cooldown since the last one applied has passed at `now`.
    fn take_due(&mut self, now: Tick, cooldown_ticks: u32) -> Option<Appearance> {
        let due = self
            .last_applied
            .is_none_or(|last| now.0.wrapping_sub(last.0) >= cooldown_ticks);
        if !due {
            return None;
        }
        let look = self.pending.take()?;
        self.last_applied = Some(now);
        Some(look)
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<AppearanceLimits>().add_systems(
        Update,
        apply_appearances
            .in_set(ServerSet::Commands)
            // A command may despawn or change players: the looks after it, in the same frame.
            .after(Step::RunCommands)
            .run_if(crate::schedule::running),
    );
}

/// Applies each player's pending look once its cooldown has passed: resolved against
/// [`PlayerLooks`] and written only when it changes (replicated with the tick). Without
/// `PlayerLooks` the requests are dropped. A pass over the players with a branch each; the
/// resolutions are bounded by the cooldown.
pub(crate) fn apply_appearances(
    mut commands: Commands<'_, '_>,
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &mut AppearanceRequest,
            Option<&mut PlayerAppearance>,
        ),
    >,
    looks: Option<Res<'_, PlayerLooks>>,
    limits: Res<'_, AppearanceLimits>,
    tick: Res<'_, Tick>,
) {
    for (entity, mut request, current) in &mut players {
        if request.pending.is_none() {
            continue;
        }
        let Some(looks) = looks.as_deref() else {
            request.pending = None;
            continue;
        };
        let Some(declared) = request.take_due(*tick, limits.cooldown_ticks) else {
            continue;
        };
        let Some(resolved) = resolve(&looks.0, &declared) else {
            // Never: `validate_skins` keeps every name a look carries within the wire's rule.
            error!("a resolved look does not fit the wire: ignored");
            continue;
        };
        match current {
            Some(mut current) => {
                current.set_if_neq(PlayerAppearance(resolved));
            }
            None => {
                commands.entity(entity).insert(PlayerAppearance(resolved));
            }
        }
    }
}

/// The look `declared` resolves to on `def` (`game_sim::resolve_appearance`).
pub fn resolve(def: &SkinsDef, declared: &Appearance) -> Option<Appearance> {
    game_sim::resolve_appearance(def, declared)
}

/// The default look of `def`, by names (what a player wears until its client declares one).
pub fn default_appearance(def: &SkinsDef) -> Option<Appearance> {
    game_sim::appearance_of(&game_content::skins::resolve_look(def, &def.defaults))
}

#[cfg(test)]
mod tests;
