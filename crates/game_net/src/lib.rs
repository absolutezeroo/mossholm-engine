//! Networking glue shared by client and server: channels, messages, replicated components, inputs.
//!
//! The only crate that knows the networking library (lightyear 0.31.0, ADR 0003); switching
//! libraries must only touch this crate and the client/server plugin wiring.
//!
//! Wiring an app (order matters, lightyear builds the protocol after its own plugins):
//! - client: `MinimalPlugins` (or `DefaultPlugins`), [`NetClientPlugin`], then
//!   `SimPlugin.build().disable::<LocalTickPlugin>()`;
//! - server: `MinimalPlugins`, [`NetServerPlugin`], then the same `SimPlugin` group.
//!
//! lightyear owns the tick (ADR 0002 amended): this crate copies its `LocalTimeline` into
//! [`game_sim::Tick`], so `game_sim`'s own [`LocalTickPlugin`] must be disabled.

#![warn(clippy::too_many_arguments)]

mod connection;
mod faults;
mod input;
mod protocol;
mod replication;
mod seen;
mod tick;
mod unconfirmed;

pub use connection::{
    DEFAULT_SERVER_PORT, DEV_PRIVATE_KEY, LIGHTYEAR_LOG_FILTER, calibrate_transport_clock,
};
pub use faults::LinkFaults;
pub use input::{
    InputLimits, LocalInputMarker, MAX_INPUT_MESSAGES_PER_FRAME, MAX_INPUT_TICKS_PER_MESSAGE,
    MoveAction, MoveActionState, MoveInputSequence, RejectedInputs, WriteMoveInput, held_input,
    replicated_player,
};
pub use protocol::{
    CREATURE_CHANNEL_PRIORITY, CreatureChannel, FAR_CHANNEL_PRIORITY, FarChannel, IntentChannel,
    PRE_GAME_RESEND_MIN_DELAY, PROTOCOL_ID, PlayerAppearance, PreGameChannel, UiChannel,
    WORLD_CHANNEL_PRIORITY, WorldChannel, protocol_id,
};
pub use seen::{
    Act, EmotePlayed, PlayerAction, PlayerEmote, PlayerGaze, PlayerHand, PlayerHurt, PlayerWorn,
    asks_to_move,
};
pub use unconfirmed::{MAX_UNCONFIRMED_SPAN, MAX_UNCONFIRMED_UPDATES, UnconfirmedBytes};

use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use game_sim::{LocalTickPlugin, TICK_DURATION};
use lightyear::prelude::PredictionManager;
use lightyear::prelude::client::ClientPlugins;
use lightyear::prelude::server::ServerPlugins;

/// Client side: lightyear's client plugins at [`TICK_DURATION`], the shared protocol, the tick
/// and input bridges, and client-side prediction.
pub struct NetClientPlugin;

impl Plugin for NetClientPlugin {
    fn build(&self, app: &mut App) {
        add_states(app);
        app.add_plugins(ClientPlugins {
            tick_duration: TICK_DURATION,
        })
        .add_plugins(protocol::ProtocolPlugin)
        // Prediction and rollback only run when this resource exists (lightyear 0.31.0,
        // `PredictionManager` docs). Defaults: rollback checked per component with
        // `PartialEq`, at most 20 ticks (667 ms at 30 Hz).
        .insert_resource(PredictionManager::default());
    }

    fn finish(&self, app: &mut App) {
        check_tick_owner(app);
    }
}

/// Server side: lightyear's server plugins at [`TICK_DURATION`], the shared protocol, the tick
/// and input bridges, the input-target authorization (a client only drives the entities
/// it controls, see [`replicated_player`]), the count of what each link has not confirmed
/// ([`UnconfirmedBytes`]), and the count of what no honest client sends ([`LinkFaults`]).
pub struct NetServerPlugin;

impl Plugin for NetServerPlugin {
    fn build(&self, app: &mut App) {
        add_states(app);
        app.add_plugins(ServerPlugins {
            tick_duration: TICK_DURATION,
        })
        .add_plugins((
            protocol::ProtocolPlugin,
            add_replication_channels,
            unconfirmed::plugin,
            faults::plugin,
        ));
    }

    fn finish(&self, app: &mut App) {
        check_tick_owner(app);
    }
}

/// The channels lightyear replicates on, which its server plugins registered.
#[expect(
    clippy::panic,
    reason = "app wiring error caught at startup, never reachable from network input"
)]
fn add_replication_channels(app: &mut App) {
    let channels = app
        .world()
        .get_resource()
        .and_then(replication::ReplicationChannels::find);
    let Some(channels) = channels else {
        panic!("lightyear registers no replication channel of the names game_net knows");
    };
    app.insert_resource(channels);
}

/// lightyear 0.31.0 registers states (`init_state`): `DefaultPlugins` has `StatesPlugin`,
/// `MinimalPlugins` (headless server, tests) does not.
fn add_states(app: &mut App) {
    if !app.is_plugin_added::<StatesPlugin>() {
        app.add_plugins(StatesPlugin);
    }
}

/// Two clocks would drift apart at the first rollback or resync (ADR 0002 amended): refuse to
/// start rather than simulate with a wrong `Tick`.
#[expect(
    clippy::panic,
    reason = "app wiring error caught at startup, never reachable from network input"
)]
fn check_tick_owner(app: &App) {
    if app.is_plugin_added::<LocalTickPlugin>() {
        panic!(
            "game_net owns game_sim::Tick: add `SimPlugin.build().disable::<LocalTickPlugin>()`, \
             not `SimPlugin`"
        );
    }
}
