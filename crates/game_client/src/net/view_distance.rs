//! The view distance request (ADR 0014, amendment of 2026-12-10): the client asks for the
//! radius of [`ViewDistance`] once connected and whenever the setting changes
//! (`ClientIntent::SetViewDistance`); the server answers with the radius it grants
//! (`WorldToClient::ViewDistance`, read by `world_sync`), at most its own cap. The client
//! never names a chunk (INV-18): it only states a radius around the position the server
//! validates. It asks for less than the setting once the graphics card fills up ([`ViewLimit`]).

use std::time::Duration;

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
use game_voxel::{CHUNK_SIZE, WORLD_MAX_Y, WORLD_MIN_Y};
use lightyear::prelude::{Connected, MessageSender};

use crate::video_options::view_distance::ViewDistance;

pub fn plugin(app: &mut App) {
    app.init_resource::<ViewDistance>()
        .init_resource::<GrantedViewDistance>()
        .init_resource::<ViewLimit>()
        .add_systems(
            Update,
            send_view_distance.in_set(crate::schedule::ClientSet::Send),
        );
}

/// The view distance the server last granted this client, in chunks; `None` until it answers.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GrantedViewDistance(pub Option<u8>);

/// A view distance smaller than the player's setting, asked for because the graphics card fills up
/// (`video::memory`), until the session ends. The setting itself is not touched, and one the player
/// changes meanwhile is asked for as it is.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ViewLimit(Option<Lowered>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Lowered {
    /// The setting it stands for.
    setting: ViewDistance,
    chunks: u8,
    /// When, on the game's clock (`Time`).
    at: Duration,
}

impl ViewLimit {
    pub(crate) fn lower(&mut self, setting: ViewDistance, chunks: u8, at: Duration) {
        self.0 = Some(Lowered {
            setting,
            chunks,
            at,
        });
    }

    fn of(&self, setting: ViewDistance) -> Option<Lowered> {
        self.0.filter(|lowered| lowered.setting == setting)
    }

    /// What is asked for instead of `setting`, if anything.
    pub(crate) fn lowered(&self, setting: ViewDistance) -> Option<u8> {
        self.of(setting).map(|lowered| lowered.chunks)
    }

    /// The same, while it was done less than `notice` before `now`.
    pub(crate) fn just_lowered(
        &self,
        setting: ViewDistance,
        now: Duration,
        notice: Duration,
    ) -> Option<u8> {
        self.of(setting)
            .filter(|lowered| now.saturating_sub(lowered.at) < notice)
            .map(|lowered| lowered.chunks)
    }

    /// The view distance to ask the server for.
    pub(crate) fn asked(&self, setting: ViewDistance) -> u8 {
        self.lowered(setting).unwrap_or(setting.clamped())
    }
}

/// The radius the client can count on now: the server's answer, or the request until the
/// answer arrives (the server never grants more than asked), within the protocol's range.
pub fn effective_view_distance(requested: ViewDistance, granted: GrantedViewDistance) -> u8 {
    granted
        .0
        .unwrap_or(requested.clamped())
        .clamp(VIEW_DISTANCE_MIN, VIEW_DISTANCE_MAX)
}

/// How far past the view distance the server leaves a chunk with the client, in chunks: its
/// hysteresis (ADR 0014: loaded within `R`, unloaded past `R + 2`).
const KEPT_BEYOND_VIEW: usize = 2;

/// The most chunks a server keeping to its answer leaves with this client at once: every column
/// within the granted radius and its hysteresis, the whole world high.
/// The farthest radius there is until the first answer, as the server streams its own default
/// meanwhile. Exact whatever the player does (fast, sent far away, another view distance): on
/// the one ordered channel the unloads of what is left behind, then the answer to a request,
/// come before any chunk of the new place, so this holds at every chunk that arrives, the
/// unloads received counted as done.
pub(super) fn most_chunks_held(granted: GrantedViewDistance) -> usize {
    let view = granted.0.unwrap_or(VIEW_DISTANCE_MAX);
    let layers = (WORLD_MAX_Y - WORLD_MIN_Y) / CHUNK_SIZE;
    columns_held(view) * usize::try_from(layers).unwrap_or(0)
}

/// The chunk columns a server leaves with this client at the view distance `view`: those within
/// it and the server's hysteresis.
pub(crate) fn columns_held(view: u8) -> usize {
    let radius = usize::from(view.min(VIEW_DISTANCE_MAX)) + KEPT_BEYOND_VIEW;
    // One row of columns for each distance along x, on both sides of the middle one.
    let row = |x: usize| 2 * (radius * radius - x * x).isqrt() + 1;
    row(0) + 2 * (1..=radius).map(row).sum::<usize>()
}

/// Sends the request when the connection is established (each time: a reconnection starts
/// with the server's default, so the previous session's answer is forgotten until the new
/// one arrives) and when [`ViewDistance`] or its [`ViewLimit`] changes. One message per
/// change: the server applies at most one per cooldown, the latest one, so a player stepping
/// through the setting is never refused.
pub(super) fn send_view_distance(
    view: Res<'_, ViewDistance>,
    limit: Res<'_, ViewLimit>,
    mut granted: ResMut<'_, GrantedViewDistance>,
    mut clients: Query<'_, '_, (&mut MessageSender<ClientIntent>, Ref<'_, Connected>)>,
) {
    for (mut sender, connected) in &mut clients {
        if connected.is_added() {
            granted.set_if_neq(GrantedViewDistance(None));
        }
        if connected.is_added() || view.is_changed() || limit.is_changed() {
            let chunks = limit.asked(*view);
            sender.send::<IntentChannel>(ClientIntent::SetViewDistance { chunks });
            debug!(chunks, "view distance requested");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_wins_over_the_request_once_it_arrives() {
        let asked = ViewDistance::from_clamped(24);
        assert_eq!(
            effective_view_distance(asked, GrantedViewDistance(None)),
            24
        );
        assert_eq!(
            effective_view_distance(asked, GrantedViewDistance(Some(12))),
            12
        );
        // Out of range either way (a broken server or setting): within the protocol's range.
        assert_eq!(
            effective_view_distance(ViewDistance::from_clamped(99), GrantedViewDistance(None)),
            VIEW_DISTANCE_MAX
        );
        assert_eq!(
            effective_view_distance(asked, GrantedViewDistance(Some(0))),
            VIEW_DISTANCE_MIN
        );
    }

    #[test]
    fn a_limit_stands_for_the_setting_it_was_made_for_and_is_told_for_a_while() {
        let (setting, other) = (
            ViewDistance::from_clamped(32),
            ViewDistance::from_clamped(30),
        );
        let mut limit = ViewLimit::default();
        assert_eq!(limit.asked(setting), 32);
        let second = Duration::from_secs(1);
        limit.lower(setting, 22, second * 10);
        assert_eq!((limit.asked(setting), limit.asked(other)), (22, 30));
        let told = |setting, now| limit.just_lowered(setting, second * now, second * 5);
        assert_eq!(told(setting, 14), Some(22));
        assert_eq!(told(setting, 15), None);
        assert_eq!(told(other, 14), None);
    }
}
