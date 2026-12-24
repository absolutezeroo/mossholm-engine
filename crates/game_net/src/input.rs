//! Movement input: lightyear's `ActionState` on the wire, `game_sim::PlayerInput` in the
//! simulation.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use game_protocol::MoveInput;
use game_sim::PlayerInput;
use lightyear::input::input_message::{ActionStateSequence, InputMessage, InputTarget};
use lightyear::prelude::client::input::InputSystems as ClientInputSystems;
use lightyear::prelude::input::native::{
    ActionState, InputMarker, NativeBuffer, NativeStateSequence,
};
use lightyear::prelude::server::input::InputSystems as ServerInputSystems;
use lightyear::prelude::{
    Client, Controlled, ControlledBy, Lifetime, MessageReceiver, NetworkTarget, PeerId, Predicted,
    PredictionTarget, Replicate, ReplicationSystems,
};
use serde::{Deserialize, Serialize};

/// [`MoveInput`] as a lightyear input. Not a new wire type: `serde(transparent)` keeps the
/// bytes of `MoveInput`. It exists because lightyear's `InputPlugin` requires Bevy traits
/// (`MapEntities`, `Reflect`) that `game_protocol` (no Bevy) cannot implement, and the orphan
/// rule forbids implementing them here on `MoveInput` itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize, Reflect)]
#[serde(transparent)]
#[reflect(opaque)]
pub struct MoveAction(pub MoveInput);

impl MapEntities for MoveAction {
    /// No entity inside: nothing to map.
    fn map_entities<E: EntityMapper>(&mut self, _entity_mapper: &mut E) {}
}

/// The input component lightyear networks. On the client, write this tick's input into the
/// local player's one (filter `With<LocalInputMarker>`) in [`WriteMoveInput`]; on the server,
/// lightyear fills it with the input the client sent for the tick being simulated.
pub type MoveActionState = ActionState<MoveAction>;

/// Marks the entity whose [`MoveActionState`] this client sends. Inserted automatically on
/// the predicted entity the server gave this client control of ([`replicated_player`]).
pub type LocalInputMarker = InputMarker<MoveAction>;

/// lightyear's input message payload for [`MoveAction`] (input validators are generic over it).
pub type MoveInputSequence = NativeStateSequence<MoveAction>;

/// Client, `FixedPreUpdate`: write this tick's [`MoveInput`] into the local player's
/// [`MoveActionState`] here. Runs before lightyear buffers it for sending and before the copy
/// into `PlayerInput`. During a rollback, lightyear replaces it with the recorded input.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WriteMoveInput;

/// Server: the input a player entity holds from its spawn at `now` until its client's inputs
/// cover the ticks being simulated (step S4c-8: a player restored flying keeps the fly bit).
/// It prefills lightyear's input buffer at `now`: on the client's first input message,
/// lightyear then keeps this buffer instead of inserting a default action state, and fills the
/// ticks between `now` and the client's first tick (the client runs ahead) with this input
/// (hold-last), so the server never simulates a default input in between. Insert it after the
/// player's bundle.
pub fn held_input(now: game_sim::Tick, input: MoveInput) -> impl Bundle {
    let action = ActionState(MoveAction(input));
    let mut buffer = NativeBuffer::<MoveAction>::default();
    buffer.set(
        lightyear::prelude::Tick(now.0),
        ActionState(MoveAction(input)),
    );
    (buffer, action, PlayerInput(input))
}

/// Server: the replication components of a player entity driven by the client at
/// `owner_link` (its `ClientOf` link entity). `owner` must be that link's `RemoteId`, or one
/// client predicts what another controls. Insert it with the `game_sim::player_bundle`.
///
/// **Required for input authorization**: the server drops every input whose target is not in
/// the sender's `ControlledBy` set (`authorize_controlled_targets`, registered by
/// `NetServerPlugin`). Without it, the owner's own inputs are dropped too.
///
/// The entity is replicated to every client (others see it, without prediction) and
/// predicted by its owner only. Despawned when the owner disconnects.
pub fn replicated_player(owner_link: Entity, owner: PeerId) -> impl Bundle {
    (
        Replicate::to_clients(NetworkTarget::All),
        PredictionTarget::to_clients(NetworkTarget::Single(owner)),
        ControlledBy {
            owner: owner_link,
            lifetime: Lifetime::SessionBased,
        },
    )
}

/// Server: most input messages accepted from one client per server frame; the excess (the
/// oldest) is dropped and counted in [`RejectedInputs`]. An honest client sends one message
/// per client frame, each repeating its last 5 ticks, so dropping old ones loses nothing: 16
/// covers a client rendering up to 16 frames per server frame (480 fps against 30 Hz).
///
/// The default of [`InputLimits`] and its code ceiling: the server configuration may lower
/// it, never raise it (ADR 0020).
pub const MAX_INPUT_MESSAGES_PER_FRAME: usize = 16;

/// Server: ticks one input message may cover; a longer one is not from an honest client, which
/// repeats its last 5 ticks (lightyear's `InputConfig::packet_redundancy`, sent every frame).
/// lightyear walks every tick of a message several times, whatever its length.
pub const MAX_INPUT_TICKS_PER_MESSAGE: usize = 8;

/// Server resource: the input rate limit [`validate_inputs`] applies. Initialized to the
/// defaults by the protocol plugin; the server overwrites it from its configuration.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct InputLimits {
    /// Input messages accepted per client and server frame, capped by
    /// [`MAX_INPUT_MESSAGES_PER_FRAME`] whatever this says.
    pub max_messages_per_frame: usize,
}

impl Default for InputLimits {
    fn default() -> Self {
        Self {
            max_messages_per_frame: MAX_INPUT_MESSAGES_PER_FRAME,
        }
    }
}

/// Server, on a client's link entity: input messages dropped by the rate limit, or whose content
/// no honest client sends ([`bound_input_content`]), since it connected. Inserted on the first
/// rejection.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RejectedInputs(pub u32);

/// Server input validator (INV-02), before lightyear's `authorize_controlled_targets`:
/// - bounds the work per client and frame ([`InputLimits`], at most
///   [`MAX_INPUT_MESSAGES_PER_FRAME`]);
/// - drops `InputTarget::PreSpawned` targets: lightyear's check lets them all through, and
///   no entity we spawn is pre-spawned.
pub(crate) fn validate_inputs(
    limits: Res<'_, InputLimits>,
    mut commands: Commands<'_, '_>,
    mut links: InputLinks<'_, '_>,
) {
    let max = limits
        .max_messages_per_frame
        .min(MAX_INPUT_MESSAGES_PER_FRAME);
    for (link, mut receiver) in &mut links {
        let mut excess = receiver.num_messages().saturating_sub(max);
        let dropped = u32::try_from(excess).unwrap_or(u32::MAX);
        receiver.retain_messages(|message| {
            message
                .inputs
                .retain(|data| matches!(data.target, InputTarget::Entity(_)));
            if excess > 0 {
                excess -= 1;
                return false;
            }
            true
        });
        count_rejected(&mut commands, link, dropped);
    }
}

/// Server input validator (INV-02), after lightyear's `authorize_controlled_targets`: what is
/// left of a message is what an honest client can send, its one player over a few ticks
/// ([`MAX_INPUT_TICKS_PER_MESSAGE`]). lightyear applies each target of a message in turn and
/// logs an `error` for each that corrects a simulated tick: a message naming the same player
/// hundreds of times made as many log lines.
///
/// The message itself is kept, as lightyear's own validator keeps one it emptied.
pub(crate) fn bound_input_content(mut commands: Commands<'_, '_>, mut links: InputLinks<'_, '_>) {
    for (link, mut receiver) in &mut links {
        let mut bounded = 0_u32;
        receiver.retain_messages(|message| {
            let sent = message.inputs.len();
            message
                .inputs
                .retain(|data| data.states.len() <= MAX_INPUT_TICKS_PER_MESSAGE);
            message.inputs.truncate(1);
            if message.inputs.len() < sent {
                bounded = bounded.saturating_add(1);
            }
            true
        });
        count_rejected(&mut commands, link, bounded);
    }
}

/// The input messages of the server's links. A client-side link (`Client`) belongs to
/// lightyear's client input systems, and this filter lets Bevy see the two never share an entity.
type InputLinks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut MessageReceiver<InputMessage<MoveInputSequence>>,
    ),
    Without<Client>,
>;

/// Adds to the link's [`RejectedInputs`], through the entity's entry so that two validators of
/// one frame add up whenever their commands are applied.
fn count_rejected(commands: &mut Commands<'_, '_>, link: Entity, messages: u32) {
    if messages == 0 {
        return;
    }
    commands
        .entity(link)
        .entry::<RejectedInputs>()
        .or_default()
        .and_modify(move |mut rejected| rejected.0 = rejected.0.saturating_add(messages));
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<InputLimits>().configure_sets(
        FixedPreUpdate,
        WriteMoveInput.in_set(ClientInputSystems::WriteClientInputs),
    )
    .add_systems(
        PreUpdate,
        mark_local_input.after(ReplicationSystems::Receive),
    )
    // FixedPreUpdate runs before FixedUpdate, hence before `SimSet::Input`.
    .add_systems(
        FixedPreUpdate,
        copy_action_to_player_input
            .after(ClientInputSystems::BufferClientInputs)
            .after(ServerInputSystems::UpdateActionState),
    );
}

/// Client: the entity this client controls and predicts sends its input. On the server,
/// nothing matches (`Controlled` and `Predicted` only exist on receivers).
fn mark_local_input(
    mut commands: Commands<'_, '_>,
    new_players: Query<
        '_,
        '_,
        Entity,
        (With<Controlled>, With<Predicted>, Without<LocalInputMarker>),
    >,
) {
    for entity in &new_players {
        commands.entity(entity).insert(LocalInputMarker::default());
    }
}

/// The tick's input, as lightyear resolved it (client: sampled, or recorded during a
/// rollback; server: received for this tick, or the last one repeated if missing), becomes
/// the simulation's input.
fn copy_action_to_player_input(mut players: Query<'_, '_, (&MoveActionState, &mut PlayerInput)>) {
    for (action, mut input) in &mut players {
        input.set_if_neq(PlayerInput(action.0.0));
    }
}
