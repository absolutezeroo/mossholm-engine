//! Flying and passing through blocks: their toggles, and the speed level the wheel sets.

use std::time::Duration;

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::prelude::*;
use game_protocol::CommandOutcome;
use game_sim::{MoveAbilities, MoveState, Statuses, Tick, fly_speed_level};

use crate::input::{Actions, action};
use crate::local_player::LocalPlayer;
use crate::net::command_answers::CommandReplied;

/// The local "wants to fly" toggle (ADR 0026), sent as `MoveInput::FLY` at every tick while
/// on. Only a wish: the simulation flies only where [`may_fly`], so the toggle works only then, and is
/// cleared when it does not.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct FlyToggle {
    wanted: bool,
    /// Real time of the last Space press not yet part of a double tap.
    last_tap: Option<Duration>,
}

impl FlyToggle {
    /// A Space press at real time `now`: a second press within `window` of the first is a
    /// double tap, which toggles flight if `allowed`. Returns whether it toggled. A third press
    /// starts a new double tap (it never toggles back at once).
    pub fn tap(&mut self, now: Duration, window: Duration, allowed: bool) -> bool {
        match self.last_tap.take() {
            Some(first) if now.saturating_sub(first) <= window => {
                self.wanted = allowed && !self.wanted;
                allowed
            }
            _ => {
                self.last_tap = Some(now);
                false
            }
        }
    }

    /// The local player appeared already flying (it was saved flying and the
    /// server restored it): the toggle starts on, so the client keeps sending the fly bit
    /// instead of dropping it, and the player does not fall.
    pub fn seed(&mut self, flying: bool) {
        self.wanted = flying;
        self.last_tap = None;
    }

    /// Whether `MoveInput::FLY` is sent, once the ability is known: without it the toggle
    /// turns off (a revoked ability does not come back on by itself).
    pub fn wanted(&mut self, allowed: bool) -> bool {
        self.wanted &= allowed;
        self.wanted
    }
}

/// The local "wants to noclip" toggle (ADR 0031), sent as `MoveInput::NOCLIP` in
/// `MoveInput::modes` at every tick while on. Set by the server's answer to this client's
/// `/noclip` (`mossholm.noclip.on` or `mossholm.noclip.off`, [`follow_noclip_replies`]): no key yet (a
/// later decision, the keys near the movement ones are taken). Only a wish, like the fly
/// toggle: the simulation noclips only while flying and with the server-granted
/// `MoveAbilities::noclip`, and the toggle turns off when the ability is missing.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct NoclipToggle {
    wanted: bool,
}

impl NoclipToggle {
    /// The server said which way to turn (or the local player appeared noclipping).
    pub fn set(&mut self, on: bool) {
        self.wanted = on;
    }

    /// The wish as set, before the ability is checked (the debug channel's answer).
    #[cfg(feature = "debug_remote")]
    pub fn is_wanted(&self) -> bool {
        self.wanted
    }

    /// Whether `MoveInput::NOCLIP` is sent, once the ability is known: without it the toggle
    /// turns off (a revoked ability does not come back on by itself).
    pub fn wanted(&mut self, allowed: bool) -> bool {
        self.wanted &= allowed;
        self.wanted
    }
}

/// Fly controls. `Default` is the code default; the `fly` section of the client's `client.ron`
/// (`crate::settings`) overrides it.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct FlyControls {
    /// Longest gap between the two Space presses of a double tap (Minecraft: 7 ticks at
    /// 20 Hz, 350 ms).
    pub double_tap_window: Duration,
}

impl Default for FlyControls {
    fn default() -> Self {
        Self {
            double_tap_window: Duration::from_millis(300),
        }
    }
}

/// The fly speed level this client requests (`MoveInput::fly_speed`, ADR 0026 amendment):
/// the mouse wheel changes it while the local player flies ([`scroll_fly_speed`]). Only a
/// wish, sent at every tick: the simulation caps it at the server-granted
/// `MoveAbilities::max_fly_speed`, so the client never decides its speed. Starts at 0, the
/// base fly speed, so nothing changes until the wheel is used, and again in each session.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct FlySpeed {
    level: i8,
    /// Fraction of a wheel line not turned into a level yet (pixel scrolling, touchpads).
    pending_lines: f32,
}

impl FlySpeed {
    /// The requested level, within `game_sim::FLY_SPEED_MIN..=` the last grant it was
    /// scrolled against.
    pub fn level(&self) -> i8 {
        self.level
    }

    /// Scrolls by `lines` wheel lines (up is positive: faster), one level per whole line,
    /// within the table and the granted maximum `max` (`game_sim::fly_speed_level`), so
    /// scrolling past the grant is not stored to surprise later. Returns whether the level
    /// changed.
    pub fn scroll(&mut self, lines: f32, max: i8) -> bool {
        // NaN or infinity would make the cast below meaningless: drop it.
        if !lines.is_finite() {
            return false;
        }
        self.pending_lines += lines;
        let steps = self.pending_lines.trunc();
        self.pending_lines -= steps;
        // `as` saturates; a frame never scrolls 127 lines.
        let stepped = self.level.saturating_add(steps as i8);
        let level = fly_speed_level(stepped, max);
        let changed = level != self.level;
        self.level = level;
        changed
    }

    /// Sets the requested level directly (the debug channel's `game/fly`), within the table;
    /// the simulation still caps it at the server's grant, as for the wheel.
    #[cfg(feature = "debug_remote")]
    pub fn set_level(&mut self, level: i8) {
        self.level = level.clamp(game_sim::FLY_SPEED_MIN, game_sim::FLY_SPEED_MAX);
        self.pending_lines = 0.0;
    }

    /// Forgets a partial line, when the wheel goes back to the orbit camera zoom.
    fn reset_pending(&mut self) {
        self.pending_lines = 0.0;
    }
}

/// Whether the mouse wheel sets the fly speed rather than the orbit camera zoom: the local
/// player's last simulated tick flew (`MoveState::flying`, which `game_sim` sets only with the
/// server's ability). Read by [`scroll_fly_speed`] and by `camera::mouse_look`, so exactly one
/// of them uses each wheel line.
pub(crate) fn wheel_sets_fly_speed(players: &Query<'_, '_, &MoveState, With<LocalPlayer>>) -> bool {
    players.single().is_ok_and(MoveState::flying)
}

/// Whether the local player may fly in the tick `now`: by the server's grant, or by a status it has (ADR
/// 0086), up to the tick it ends.
pub(super) fn may_fly(
    abilities: Option<&MoveAbilities>,
    statuses: Option<&Statuses>,
    now: Option<&Tick>,
) -> bool {
    let lent = || {
        let (statuses, now) = statuses.zip(now)?;
        Some(statuses.lend_flight(*now))
    };
    abilities.is_some_and(|abilities| abilities.fly) || lent().unwrap_or(false)
}

/// What says whether a player may fly.
pub(super) type MayFly = (Option<&'static MoveAbilities>, Option<&'static Statuses>);

/// A double tap of Space toggles flight, while the local player may fly (ADR 0026). Under
/// `player_controls_active`: the free camera owns Space.
pub(super) fn toggle_fly(
    actions: Actions<'_, '_>,
    time: Res<'_, Time<Real>>,
    controls: Res<'_, FlyControls>,
    players: Query<'_, '_, MayFly, With<LocalPlayer>>,
    tick: Option<Res<'_, Tick>>,
    mut fly: ResMut<'_, FlyToggle>,
) {
    if actions.just_pressed(action::JUMP) {
        let allowed = (players.single())
            .is_ok_and(|(abilities, statuses)| may_fly(abilities, statuses, tick.as_deref()));
        if fly.tap(time.elapsed(), controls.double_tap_window, allowed) {
            info!(flying = fly.wanted, "fly mode toggled");
        }
    }
}

/// When the local player appears, the fly toggle takes its replicated flying mode: a player the
/// server restored flying keeps flying, one that was not starts with the
/// toggle off (also after a reconnection that ended a flight).
pub(super) fn seed_fly_toggle(
    players: Query<'_, '_, &MoveState, Added<LocalPlayer>>,
    mut fly: ResMut<'_, FlyToggle>,
    mut noclip: ResMut<'_, NoclipToggle>,
) {
    if let Ok(state) = players.single() {
        fly.seed(state.flying());
        noclip.set(state.noclipping());
    }
}

/// The server's answer to this client's `/noclip` turns the noclip toggle (ADR 0031):
/// `mossholm.noclip.on` also turns flight on (noclip works only while flying),
/// `mossholm.noclip.off` leaves flight as it is. Only a `Done` answer counts (a refusal changes
/// nothing); replies only ever answer this client's own commands.
pub(crate) fn follow_noclip_replies(
    mut replies: MessageReader<'_, '_, CommandReplied>,
    mut fly: ResMut<'_, FlyToggle>,
    mut noclip: ResMut<'_, NoclipToggle>,
) {
    for reply in replies.read() {
        let CommandOutcome::Done(text) = &reply.outcome else {
            continue;
        };
        match text.key.as_str() {
            "mossholm.noclip.on" => {
                noclip.set(true);
                fly.seed(true);
                info!("noclip on");
            }
            "mossholm.noclip.off" => {
                noclip.set(false);
                info!("noclip off");
            }
            _ => {}
        }
    }
}

/// While the local player flies, the mouse wheel changes the requested fly speed level
/// instead of zooming the orbit camera (ADR 0026 amendment). Under `player_controls_active`:
/// the F4 free camera uses the wheel for its own speed.
pub(crate) fn scroll_fly_speed(
    scroll: Res<'_, AccumulatedMouseScroll>,
    pixels_per_line: Res<'_, MouseScrollPixelsPerLine>,
    players: Query<'_, '_, &MoveState, With<LocalPlayer>>,
    abilities: Query<'_, '_, &MoveAbilities, With<LocalPlayer>>,
    mut fly_speed: ResMut<'_, FlySpeed>,
) {
    if !wheel_sets_fly_speed(&players) {
        if fly_speed.pending_lines != 0.0 {
            fly_speed.reset_pending();
        }
        return;
    }
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    if lines == 0.0 {
        return;
    }
    let max = abilities
        .single()
        .map_or(0, |abilities| abilities.max_fly_speed);
    if fly_speed.scroll(lines, max) {
        info!(
            level = fly_speed.level(),
            max_level = max,
            "fly speed level changed"
        );
    }
}
