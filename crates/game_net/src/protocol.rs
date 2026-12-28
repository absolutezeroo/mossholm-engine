//! The shared protocol: channels, messages, replicated components and the input type,
//! registered in a fixed order on both sides.

use bevy::prelude::*;
use std::time::Duration;

use game_protocol::{
    ClientIntent, CreaturesToClient, FarToClient, PROTOCOL_VERSION, PreGameToClient,
    PreGameToServer, UiToClient, WorldToClient,
};
use game_sim::{BodyState, MoveAbilities, MoveState, PlayerMode, SimPos, SimVel, Statuses};
use lightyear::prelude::input::native::InputPlugin;
use lightyear::prelude::server::input::{InputValidationAppExt, authorize_controlled_targets};
use lightyear::prelude::{
    AppChannelExt, AppComponentExt, AppMessageExt, ChannelMode, ChannelSettings, NetworkDirection,
    PredictionBuilderExt, ReliableSettings,
};

use crate::input::{self, MoveAction, MoveInputSequence};
use crate::seen::{PlayerAction, PlayerEmote, PlayerGaze, PlayerHand, PlayerHurt, PlayerWorn};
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

/// Server -> client, reliable ordered: `WorldToClient` only (chunks, unloads, block changes,
/// edit acks, the applied `ViewDistance`; ADR 0014). Send with
/// `MessageSender<WorldToClient>::send::<WorldChannel>`.
pub struct WorldChannel;

/// Client -> server, reliable ordered: `ClientIntent` only (edit requests, `ChunkAck`,
/// `SetViewDistance`; later the other player intents, ADR 0003 amended). Default priority.
/// Send with
/// `MessageSender<ClientIntent>::send::<IntentChannel>` on the `Client` entity.
pub struct IntentChannel;

/// Both directions, reliable ordered: the pre-game handshake (ADR 0012, amendment of
/// 2026-12-12; protocol v9), `PreGameToClient` from the server and `PreGameToServer` from the
/// client, before the player exists. Send with `MessageSender<PreGameToClient>` (server, on the
/// link) or `MessageSender<PreGameToServer>` (client, on the `Client` entity)
/// `::send::<PreGameChannel>`.
pub struct PreGameChannel;

/// Server -> client, reliable ordered: `FarToClient` only, the far view's surface tiles
/// (ADR 0046). Below [`WorldChannel`]'s priority: the full chunks around the player come
/// first under a bandwidth cap. Send with `MessageSender<FarToClient>::send::<FarChannel>`.
pub struct FarChannel;

/// Priority of [`FarChannel`]: half the world channel's.
pub const FAR_CHANNEL_PRIORITY: f32 = 0.25;

/// Server -> client, reliable ordered: `UiToClient` only, inventories and screens (ADR 0025).
/// Default priority: above the chunks', so that a screen answers while they stream. Send with
/// `MessageSender<UiToClient>::send::<UiChannel>`.
pub struct UiChannel;

/// Server -> client, reliable ordered: `CreaturesToClient` only, the creatures near the player (ADR 0096).
/// Apart from [`WorldChannel`], so that a flow of chunks does not hold them back, and above it. Send with
/// `MessageSender<CreaturesToClient>::send::<CreatureChannel>`.
pub struct CreatureChannel;

/// Priority of [`CreatureChannel`]: between the players' movement (1.0) and the chunks'.
pub const CREATURE_CHANNEL_PRIORITY: f32 = 0.75;

/// Shortest wait before [`PreGameChannel`] resends an unacknowledged message. lightyear 0.31.0
/// resends a reliable message only when its resend delay (`rtt × factor`, at least this) is
/// not zero (`send_reliable.rs`): with the default zero minimum, a message lost before the
/// first pong sets the RTT is not resent until then, and the handshake happens exactly then.
/// On a LAN it also keeps a tiny `1.5 × rtt` from resending every frame.
pub const PRE_GAME_RESEND_MIN_DELAY: Duration = Duration::from_millis(100);

/// A player's look as the server resolved it (ADR 0043 amendment of 2026-12-21): set by the
/// server only, from the player's `ClientIntent::SetAppearance` until accounts provide it, and
/// replicated to the clients that see the player. Not predicted: it is cosmetic and changes
/// rarely. Each client resolves it again against its own pack before drawing it.
#[derive(Component, Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct PlayerAppearance(pub game_protocol::Appearance);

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
            )
            .add_input_validator(
                input::bound_input_content.after(authorize_controlled_targets::<MoveInputSequence>),
            );

        // 5. Client intents (protocol v3), appended after everything above so no existing id
        //    moves.
        app.add_channel::<IntentChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ClientToServer);
        app.register_message::<ClientIntent>()
            .add_direction(NetworkDirection::ClientToServer);

        // 6. Movement abilities (protocol v5, ADR 0026; `max_fly_speed` since v6): set by the
        //    server only, replicated and predicted like the movement state, so a rollback
        //    replays with the value the server had at that tick. Appended last so no existing
        //    id moves.
        app.component::<MoveAbilities>().replicate().predict();

        // 7. The pre-game handshake (protocol v9, ADR 0012 amendment of 2026-12-12): one
        //    bidirectional channel and one message enum per direction, appended last.
        app.add_channel::<PreGameChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings {
                rtt_resend_min_delay: PRE_GAME_RESEND_MIN_DELAY,
                ..default()
            }),
            ..default()
        })
        .add_direction(NetworkDirection::Bidirectional);
        app.register_message::<PreGameToClient>()
            .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<PreGameToServer>()
            .add_direction(NetworkDirection::ClientToServer);

        // 8. The players' looks (ADR 0043 amendment of 2026-12-21): set by the server only,
        //    replicated, not predicted. Appended last so no existing id moves.
        app.component::<PlayerAppearance>().replicate();

        // 9. The far view (ADR 0046): one server-to-client channel and its message enum,
        //    appended last so no existing id moves.
        app.add_channel::<FarChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            priority: FAR_CHANNEL_PRIORITY,
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<FarToClient>()
            .add_direction(NetworkDirection::ServerToClient);

        // 10. Which body a player has (protocol v20, ADR 0055): set by the server, replicated to
        //     everyone and predicted by its owner, like the abilities. Appended last so no existing
        //     id moves.
        app.component::<BodyState>().replicate().predict();

        // 11. Inventories and screens (protocol v22, ADR 0025): one server-to-client channel
        //     and its message enum, appended last so no existing id moves. What the client asks
        //     for goes on `IntentChannel`, in order with its edits.
        app.add_channel::<UiChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<UiToClient>()
            .add_direction(NetworkDirection::ServerToClient);

        // 12. Where a player looks and what it does (protocol v23, ADR 0074): set by the server,
        //     for the others to draw, not predicted. Appended last so no existing id moves.
        app.component::<PlayerGaze>().replicate();
        app.component::<PlayerAction>().replicate();

        // 13. What a player holds (protocol v25, ADR 0074), as 12. Appended last so no existing id
        //     moves.
        app.component::<PlayerHand>().replicate();

        // 14. The emote a player plays (protocol v27, ADR 0074), as 12. Appended last so no existing
        //     id moves.
        app.component::<PlayerEmote>().replicate();

        // 15. Gone (protocol v61, ADR 0099): whether a player paid for its blocks, which its mode says.

        // 16. What lasts on a player's body (protocol v45, ADR 0086): set by the server, replicated to
        //     everyone and predicted by its owner, like the abilities. Appended last so no existing id
        //     moves.
        app.component::<Statuses>().replicate().predict();

        // 17. The harm that struck a player (protocol v47, ADR 0086), as 12. Appended last so no
        //     existing id moves.
        app.component::<PlayerHurt>().replicate();

        // 18. The creatures near a player (protocol v55, ADR 0096): one server-to-client channel and
        //     its message enum, appended last so no existing id moves.
        app.add_channel::<CreatureChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            priority: CREATURE_CHANNEL_PRIORITY,
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<CreaturesToClient>()
            .add_direction(NetworkDirection::ServerToClient);

        // 19. The mode a player is in (protocol v61, ADR 0099), as 16. Appended last.
        app.component::<PlayerMode>().replicate().predict();

        // 20. What a player wears (protocol v64, ADR 0100), as 13. Appended last.
        app.component::<PlayerWorn>().replicate();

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
