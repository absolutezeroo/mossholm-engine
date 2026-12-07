//! The shared protocol: channels, messages, replicated components and the input type,
//! registered in a fixed order on both sides.

use bevy::prelude::*;
use game_protocol::{PROTOCOL_VERSION, WorldToClient};
use game_sim::{MoveState, SimPos, SimVel};
use lightyear::prelude::input::native::InputPlugin;
use lightyear::prelude::server::input::{InputValidationAppExt, authorize_controlled_targets};
use lightyear::prelude::{
    AppChannelExt, AppComponentExt, AppMessageExt, ChannelMode, ChannelSettings, NetworkDirection,
    PredictionBuilderExt, ReliableSettings,
};

use crate::input::{self, MoveAction, MoveInputSequence};
use crate::tick;

/// "VOXM" in the high 32 bits, so a server of another netcode.io game never accepts us.
const PROTOCOL_ID_TAG: u64 = 0x564F_584D;

/// netcode.io `protocol_id` for a given [`PROTOCOL_VERSION`]: the server refuses a connect
/// token whose id differs, before any game packet is decoded (ADR 0012 amended, first stage of
/// the handshake).
pub const fn protocol_id(version: u32) -> u64 {
    (PROTOCOL_ID_TAG << 32) | version as u64
}

/// The `protocol_id` of this build: pass it to `NetcodeServer`'s config and to the client's
/// authentication (connect token or, in dev, `Authentication::Manual`).
pub const PROTOCOL_ID: u64 = protocol_id(PROTOCOL_VERSION);

/// UDP port the server listens on and the dev client connects to by default.
pub const DEFAULT_SERVER_PORT: u16 = 5000;

/// netcode private key for local development only: the server's default, and the key the
/// client's `dev` feature hands to `Authentication::Manual`. Not a secret (both binaries know
/// it): a server reachable beyond the machine or the LAN (barrier X1, INV-20) must use connect
/// tokens signed with a real key instead.
pub const DEV_PRIVATE_KEY: [u8; 32] = [0; 32];

/// Server -> client, reliable ordered: `WorldToClient` only (chunks, unloads; later block
/// changes and edit acks, ADR 0014). Send with `MessageSender<WorldToClient>::send::<WorldChannel>`.
pub struct WorldChannel;

/// Priority of [`WorldChannel`] relative to lightyear's default of 1.0 (replication, inputs):
/// under a bandwidth cap, chunk bulk yields to movement (ADR 0003 amended). Only ratios matter.
pub const WORLD_CHANNEL_PRIORITY: f32 = 0.5;

/// Registers everything both peers must agree on. lightyear numbers channels, messages and
/// components in registration order: **append only**, never reorder (INV-06). Must be added
/// after lightyear's `ClientPlugins` / `ServerPlugins`.
pub(crate) struct ProtocolPlugin;

impl Plugin for ProtocolPlugin {
    fn build(&self, app: &mut App) {
        // 1. Channels.
        app.add_channel::<WorldChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            priority: WORLD_CHANNEL_PRIORITY,
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);

        // 2. Messages: one enum per (channel, direction).
        app.register_message::<WorldToClient>()
            .add_direction(NetworkDirection::ServerToClient);

        // 3. Replicated + predicted components. A misprediction is detected by the default
        //    `PartialEq::ne`: exact on these integer types (ADR 0007). `PrevSimPos` is not
        //    replicated: `save_prev_pos` recomputes it at the start of every tick.
        app.component::<SimPos>().replicate().predict();
        app.component::<SimVel>().replicate().predict();
        app.component::<MoveState>().replicate().predict();

        // 4. Inputs: lightyear's own unreliable channel, each send repeats the last 5.
        app.add_plugins(InputPlugin::<MoveAction>::default());
        // lightyear 0.31.0 lets a client send inputs for ANY entity unless this validator is
        // registered (ADR 0003 amended). Runs only on the server (`is_server` run condition).
        app.add_input_validator(authorize_controlled_targets::<MoveInputSequence>)
            .add_input_validator(
                input::validate_inputs.before(authorize_controlled_targets::<MoveInputSequence>),
            );

        app.add_plugins((tick::plugin, input::plugin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_id_carries_the_version() {
        assert_eq!(PROTOCOL_ID as u32, PROTOCOL_VERSION);
        assert_ne!(protocol_id(1), protocol_id(2));
        assert_eq!(PROTOCOL_ID >> 32, PROTOCOL_ID_TAG);
    }
}
