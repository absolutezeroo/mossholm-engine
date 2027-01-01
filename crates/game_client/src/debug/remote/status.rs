//! `game/status`: the F3 overlay's data ([`DebugStatus`]) as JSON, in display units (blocks,
//! blocks per second, degrees, milliseconds), with the raw fixed-point values where they
//! matter for a bug report. No parameters.

use bevy::prelude::*;
use bevy_remote::BrpResult;
use game_content::describe::StateDescription;
use game_protocol::PROTOCOL_VERSION;
use serde::Serialize;
use serde_json::Value;

use super::{add_method, to_result};
use crate::debug::inspector::InspectorStatus;
use crate::debug::overlay::lines::{cardinal, face_name, fly_speed_scale, yaw_degrees};
use crate::debug::server_metrics::ServerMetricsSample;
use crate::debug::status::{ConnectionState, DebugStatus, InventoryStatus, StatusSource};
use crate::debug::triangles::report::TriangleReport;
use crate::units::{blocks_per_second, to_blocks};

pub const METHOD: &str = "game/status";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, status);
}

fn status(In(_): In<Option<Value>>, source: StatusSource<'_, '_>) -> BrpResult {
    to_result(&StatusJson::from(&source.gather()))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct StatusJson {
    pub protocol_version: u32,
    pub fps: Option<f64>,
    pub frame_time_ms: Option<f64>,
    /// The graphics API in use and the card.
    pub renderer: Option<String>,
    pub tick: u32,
    /// The hour of the sky (0 to under 24), the hours passed since its first day began, and the
    /// world's clock in ticks; `null` until the server tells it.
    pub sky: Option<SkyJson>,
    /// The weather, by its name in the packs; `null` where there is none.
    pub weather: Option<String>,
    /// `connecting`, `connected` or `disconnected`.
    pub connection: &'static str,
    pub rtt_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub player: Option<PlayerJson>,
    pub facing: Option<FacingJson>,
    pub free_camera: FreeCameraJson,
    pub target: Option<TargetJson>,
    /// The block a right click places (the block bar's selection).
    pub holding: Option<String>,
    /// The inventory as the server told it.
    pub inventory: InventoryJson,
    pub chunks: ChunksJson,
    pub view_distance: ViewDistanceJson,
    /// The far view (ADR 0046): radius asked and granted, tiles held and drawn.
    pub far_view: FarViewJson,
    pub mesh_queue: MeshQueueJson,
    /// The integrated server (single player only): absent against a remote server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerJson>,
    /// The block inspector: the block under the crosshair and the local
    /// player's last edits, newest first.
    pub inspector: InspectorJson,
    /// Where the triangles go: absent until their panel is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<TriangleReport>,
}

/// The moment of the sky (`skies::hour::Moment`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct SkyJson {
    pub hour: f32,
    pub lived: f64,
    pub clock: u64,
}

/// The player's inventory: the revision of what the server told (`null` before it told
/// anything) and each stack.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct InventoryJson {
    pub revision: Option<u32>,
    pub stacks: Vec<StackJson>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct StackJson {
    pub slot: u16,
    pub name: Option<String>,
    pub count: u16,
    pub wear: u16,
}

impl From<&InventoryStatus> for InventoryJson {
    fn from(inventory: &InventoryStatus) -> Self {
        Self {
            revision: inventory.revision,
            stacks: inventory
                .stacks
                .iter()
                .map(|stack| StackJson {
                    slot: stack.slot,
                    name: stack.name.clone(),
                    count: stack.count,
                    wear: stack.wear,
                })
                .collect(),
        }
    }
}

/// The block inspector (`debug::inspector`).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct InspectorJson {
    pub target: Option<InspectedBlockJson>,
    /// What the integrated server says of that block, a sentence each, while the overlay is shown.
    pub decided: Vec<String>,
    pub edits: Vec<InspectedEditJson>,
}

/// One block state as the registry describes it (`game_content::describe::describe_state`).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct StateJson {
    pub id: u16,
    /// Its canonical key, properties included.
    pub key: String,
    /// The id of its state (another one for an alias row).
    pub canonical: u16,
    pub flags: Vec<&'static str>,
    /// The support each face offers, in `west, east, down, up, north, south` order.
    pub support: [&'static str; 6],
    /// Red, green and blue light emitted.
    pub emission: [u8; 3],
    /// The levels taken from the red, green and blue light entering it.
    pub dampens: [u8; 3],
}

impl From<&StateDescription> for StateJson {
    fn from(state: &StateDescription) -> Self {
        Self {
            id: state.id.0,
            key: state.key.clone(),
            canonical: state.canonical.0,
            flags: state.flag_names(),
            support: state.support_names(),
            emission: state.emission.channels(),
            dampens: state.dampens.channels(),
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct InspectedBlockJson {
    pub block: [i32; 3],
    /// The block hit (a mixed cell's part the hit lands on).
    pub state: StateJson,
    pub block_type: Option<String>,
    /// The namespace of its key: the pack that defines it.
    pub pack: String,
    pub other_part: Option<StateJson>,
    pub selection_boxes: usize,
    pub collision_boxes: usize,
}

/// One traced edit in words: the prediction and the server's answer kept apart.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct InspectedEditJson {
    /// `null`: refused by the client, not sent.
    pub seq: Option<u32>,
    pub tick: u32,
    pub action: String,
    pub prediction: String,
    /// A placement's resolver steps, in order.
    pub steps: Vec<String>,
    pub server: String,
}

impl From<&InspectorStatus> for InspectorJson {
    fn from(inspector: &InspectorStatus) -> Self {
        Self {
            target: inspector.target.as_ref().map(|block| InspectedBlockJson {
                block: [block.pos.x, block.pos.y, block.pos.z],
                state: StateJson::from(&block.state),
                block_type: block.block_type.clone(),
                pack: block.pack.clone(),
                other_part: block.other_part.as_ref().map(StateJson::from),
                selection_boxes: block.selection_boxes,
                collision_boxes: block.collision_boxes,
            }),
            decided: inspector.decided.clone(),
            edits: inspector
                .edits
                .iter()
                .map(|edit| InspectedEditJson {
                    seq: edit.seq,
                    tick: edit.tick,
                    action: edit.action.clone(),
                    prediction: edit.prediction.clone(),
                    steps: edit.steps.clone(),
                    server: edit.server.clone(),
                })
                .collect(),
        }
    }
}

/// The integrated server's last sample (`debug::server_metrics`). Its tick times are those
/// of the slowest server tick since the previous sample the client read (`ticks` of them).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ServerJson {
    /// The simulation tick at the end of the newest server tick.
    pub tick: u32,
    pub ticks: u32,
    /// Wall time of that tick and of its phases, in ms: receive (`First`, `PreUpdate`),
    /// simulation (`FixedMain`), update (edits, streaming, generation), send (`PostUpdate`,
    /// `Last`); period: since the previous tick started.
    pub tick_ms: f64,
    pub period_ms: f64,
    pub receive_ms: f64,
    pub simulation_ms: f64,
    pub update_ms: f64,
    pub send_ms: f64,
    pub fixed_steps: u32,
    /// Ticks slower than the server's `slow_tick_ms` since it started.
    pub slow_ticks: u64,
    pub clients: usize,
    pub chunks: ServerChunksJson,
    pub edits: ServerEditsJson,
    pub acquire: ServerAcquireJson,
    /// The biome under the host's player (single player only).
    pub biome: Option<String>,
    /// The cave biome where that player is, deep enough under the ground.
    pub cave_biome: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerChunksJson {
    pub loaded: usize,
    pub generating: usize,
    /// Since the server started: generated (never saved), read back from the world database,
    /// loads failed for a passing reason (retried), saved chunks found unreadable.
    pub generated: u64,
    pub read: u64,
    pub load_failures: u64,
    pub quarantined: u64,
    /// Sent, not acknowledged yet.
    pub in_flight: usize,
    /// To the connected clients since each connected.
    pub sent: u64,
    pub sent_bytes: u64,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerEditsJson {
    pub accepted: u64,
    pub rejected: u64,
}

/// Chunk acquires (load from the world database, else generate) since the server started.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerAcquireJson {
    /// Lookups by wait: under 1 ms, 1 to 5, 5 to 33 (a tick), 33 and over.
    pub lookup_waits: [u64; 4],
    /// Acquires by server updates from start to integration: 1, 2, 3 and more.
    pub updates: [u64; 3],
}

impl From<&ServerMetricsSample> for ServerJson {
    fn from(server: &ServerMetricsSample) -> Self {
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        let tick = server.slowest;
        ServerJson {
            tick: server.tick,
            ticks: server.ticks,
            tick_ms: ms(tick.total),
            period_ms: ms(tick.period),
            receive_ms: ms(tick.receive),
            simulation_ms: ms(tick.simulation),
            update_ms: ms(tick.update),
            send_ms: ms(tick.send),
            fixed_steps: tick.fixed_steps,
            slow_ticks: server.slow_ticks,
            clients: server.clients,
            chunks: ServerChunksJson {
                loaded: server.chunks_loaded,
                generating: server.chunks_generating,
                generated: server.chunks_generated,
                read: server.chunks_read,
                load_failures: server.chunk_loads_failed,
                quarantined: server.chunks_quarantined,
                in_flight: server.chunks_in_flight,
                sent: server.chunks_sent,
                sent_bytes: server.bytes_sent,
            },
            edits: ServerEditsJson {
                accepted: server.edits_accepted,
                rejected: server.edits_rejected,
            },
            acquire: ServerAcquireJson {
                lookup_waits: server.lookup_waits,
                updates: server.acquire_updates,
            },
            biome: server.biome.clone(),
            cave_biome: server.cave_biome.clone(),
        }
    }
}

/// In chunks (ADR 0014, amendment of 2026-12-10).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewDistanceJson {
    /// What this client asks for.
    pub requested: u8,
    /// The server's last answer (the radius it streams); `null` until it answers.
    pub granted: Option<u8>,
    /// What the fog follows: `granted`, else `requested`.
    pub effective: u8,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PlayerJson {
    /// In blocks.
    pub position: [f64; 3],
    /// Fixed point, 1/4096 block (`SimPos`), exact.
    pub position_units: [i32; 3],
    pub block: [i32; 3],
    pub chunk: [i32; 3],
    /// In blocks per second.
    pub velocity: [f64; 3],
    pub on_ground: bool,
    pub coyote_ticks: u8,
    pub jump_buffer_ticks: u8,
    /// The last simulated tick flew (ADR 0026).
    pub flying: bool,
    /// The server lets this player fly (double tap Space toggles it).
    pub can_fly: bool,
    /// The last simulated tick noclipped (ADR 0031).
    pub noclipping: bool,
    /// The server lets this player noclip (`/noclip` toggles it).
    pub can_noclip: bool,
    /// Fly speed level the next flying tick uses (ADR 0026 amendment): the requested level
    /// capped by the grant.
    pub fly_speed_level: i8,
    /// Level the client requests (mouse wheel while flying).
    pub fly_speed_requested: i8,
    /// Fastest level the server grants.
    pub max_fly_speed: i8,
    /// Speed multiplier of `fly_speed_level` against the base fly speed.
    pub fly_speed_scale: f64,
    /// Horizontal top speed at `fly_speed_level` without sprint, in blocks per second.
    pub fly_top_speed: f64,
}

/// The direction the player moves towards (orbit camera).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FacingJson {
    /// `N`, `W`, `S` or `E` (north is -Z).
    pub cardinal: &'static str,
    /// Counterclockwise from north seen from above.
    pub yaw_deg: f64,
    /// `MoveInput` units (65536 per turn).
    pub yaw_units: u16,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FreeCameraJson {
    pub enabled: bool,
    /// The rest is set only while enabled. Same convention as `game/camera`.
    pub position: Option<[f32; 3]>,
    pub yaw_deg: Option<f32>,
    pub pitch_deg: Option<f32>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct TargetJson {
    pub block: [i32; 3],
    /// `up (+Y)` and so on; `None` when the ray starts inside the block.
    pub face: Option<&'static str>,
    pub name: Option<String>,
    /// In blocks.
    pub distance: f32,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunksJson {
    pub loaded: usize,
    pub meshed: usize,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarViewJson {
    /// Chunks asked (0: none).
    pub requested: u8,
    /// Chunks the server granted; `null` until it answers.
    pub granted: Option<u8>,
    pub tiles: usize,
    /// Tiles whose mesh is in the scene.
    pub meshed: usize,
    /// Slice entities (meshes) in the scene.
    pub entities: usize,
    pub vertices: u64,
    /// Tiles refused since the session started.
    pub dropped: u64,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshQueueJson {
    pub waiting: usize,
    pub pending: usize,
    pub in_flight: usize,
    pub finished: usize,
}

impl From<&DebugStatus> for StatusJson {
    fn from(status: &DebugStatus) -> Self {
        let player = status.player.map(|player| {
            let pos = player.position;
            let vel = player.velocity;
            let block = pos.block();
            let (chunk, _) = block.split();
            PlayerJson {
                position: [to_blocks(pos.x), to_blocks(pos.y), to_blocks(pos.z)],
                position_units: [pos.x, pos.y, pos.z],
                block: [block.x, block.y, block.z],
                chunk: [chunk.x, chunk.y, chunk.z],
                velocity: [
                    blocks_per_second(vel.x),
                    blocks_per_second(vel.y),
                    blocks_per_second(vel.z),
                ],
                on_ground: player.movement.on_ground,
                coyote_ticks: player.movement.coyote_ticks,
                jump_buffer_ticks: player.movement.jump_buffer_ticks,
                flying: player.flying,
                can_fly: player.can_fly,
                noclipping: player.noclipping,
                can_noclip: player.can_noclip,
                fly_speed_level: player.fly_speed,
                fly_speed_requested: player.fly_speed_requested,
                max_fly_speed: player.max_fly_speed,
                fly_speed_scale: fly_speed_scale(player.fly_speed),
                fly_top_speed: player.fly_top_speed,
            }
        });
        let camera = status.free_camera;
        StatusJson {
            protocol_version: PROTOCOL_VERSION,
            fps: status.fps,
            frame_time_ms: status.frame_time_ms,
            renderer: status.renderer.clone(),
            tick: status.tick,
            sky: status.sky.map(|sky| SkyJson {
                hour: sky.hour,
                lived: sky.lived,
                clock: sky.clock,
            }),
            weather: status.weather.clone(),
            connection: match status.connection {
                ConnectionState::Connecting => "connecting",
                ConnectionState::Connected => "connected",
                ConnectionState::Disconnected => "disconnected",
            },
            rtt_ms: status.rtt.map(|d| d.as_secs_f64() * 1000.0),
            jitter_ms: status.jitter.map(|d| d.as_secs_f64() * 1000.0),
            player,
            facing: status.facing_yaw.map(|yaw| FacingJson {
                cardinal: cardinal(yaw),
                yaw_deg: yaw_degrees(yaw),
                yaw_units: yaw,
            }),
            free_camera: FreeCameraJson {
                enabled: camera.is_some(),
                position: camera.map(|c| c.position.to_array()),
                yaw_deg: camera.map(|c| c.yaw.to_degrees()),
                pitch_deg: camera.map(|c| c.pitch.to_degrees()),
            },
            target: status.target.map(|hit| TargetJson {
                block: [hit.block.x, hit.block.y, hit.block.z],
                face: hit.face.map(face_name),
                name: status.target_name.clone(),
                distance: hit.distance,
            }),
            holding: status.holding.clone(),
            inventory: InventoryJson::from(&status.inventory),
            chunks: ChunksJson {
                loaded: status.chunks_loaded,
                meshed: status.chunks_meshed,
            },
            view_distance: ViewDistanceJson {
                requested: status.view_distance.requested,
                granted: status.view_distance.granted,
                effective: status.view_distance.effective,
            },
            far_view: FarViewJson {
                requested: status.far_view.requested,
                granted: status.far_view.granted,
                tiles: status.far_view.tiles,
                meshed: status.far_view.meshed,
                entities: status.far_view.entities,
                vertices: status.far_view.vertices,
                dropped: status.far_view.dropped,
            },
            mesh_queue: MeshQueueJson {
                waiting: status.mesh_queue.waiting,
                pending: status.mesh_queue.pending,
                in_flight: status.mesh_queue.in_flight,
                finished: status.mesh_queue.finished,
            },
            server: status.server.as_ref().map(ServerJson::from),
            inspector: InspectorJson::from(&status.inspector),
            triangles: status.triangles.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use game_sim::{MoveState, Tick};
    use game_voxel::{BlockPos, Face, SubBlockPos, raycast::RayHit};
    use serde_json::json;

    use super::*;
    use crate::debug::server_metrics::ServerTickTimes;
    use crate::debug::status::tests::status_app;
    use crate::debug::status::{
        FarViewStatus, FreeCameraStatus, MeshQueueStatus, PlayerStatus, StackStatus,
        ViewDistanceStatus,
    };

    fn sample_status() -> DebugStatus {
        DebugStatus {
            fps: Some(60.0),
            frame_time_ms: Some(16.5),
            renderer: Some("Vulkan, a card".to_owned()),
            player: Some(PlayerStatus {
                position: SubBlockPos::new(-2048, 65 * 4096, 40 * 4096 + 1024),
                velocity: SubBlockPos::new(4096, 0, -2048),
                movement: MoveState {
                    on_ground: true,
                    coyote_ticks: 3,
                    ..MoveState::default()
                },
                flying: false,
                can_fly: true,
                fly_speed: 2,
                fly_speed_requested: 2,
                max_fly_speed: 6,
                fly_top_speed: 21.8,
                can_noclip: false,
                noclipping: false,
            }),
            facing_yaw: Some(16_384),
            free_camera: Some(FreeCameraStatus {
                position: Vec3::new(1.0, 2.0, 3.0),
                yaw: std::f32::consts::FRAC_PI_2,
                pitch: 0.0,
            }),
            target: Some(RayHit {
                block: BlockPos::new(3, 64, -7),
                face: Some(Face::PosY),
                point: [3.5, 65.0, -6.5],
                distance: 2.0,
            }),
            target_name: Some("mossholm:grass".to_owned()),
            holding: Some("mossholm:cobblestone_slab".to_owned()),
            inventory: InventoryStatus {
                revision: Some(2),
                stacks: vec![StackStatus {
                    slot: 3,
                    name: Some("ns:item".to_owned()),
                    count: 7,
                    wear: 0,
                }],
            },
            chunks_loaded: 10,
            chunks_meshed: 4,
            view_distance: ViewDistanceStatus {
                requested: 24,
                granted: Some(12),
                effective: 12,
            },
            far_view: FarViewStatus {
                requested: 128,
                granted: Some(64),
                tiles: 7,
                meshed: 6,
                entities: 8,
                vertices: 1234,
                dropped: 1,
            },
            mesh_queue: MeshQueueStatus {
                waiting: 9,
                pending: 1,
                in_flight: 2,
                finished: 3,
            },
            tick: 99,
            sky: Some(crate::skies::hour::Moment {
                hour: 6.5,
                lived: 25.5,
                first: 6.0,
                clock: 1_200,
                between: 0.0,
            }),
            weather: None,
            connection: ConnectionState::Connected,
            rtt: Some(Duration::from_millis(12)),
            jitter: Some(Duration::from_millis(1)),
            server: Some(ServerMetricsSample {
                tick: 98,
                slowest: ServerTickTimes {
                    total: Duration::from_millis(12),
                    update: Duration::from_millis(9),
                    fixed_steps: 1,
                    ..ServerTickTimes::default()
                },
                ticks: 1,
                clients: 1,
                chunks_loaded: 1773,
                chunks_read: 40,
                acquire_updates: [1700, 2, 0],
                bytes_sent: 4096,
                edits_accepted: 2,
                ..ServerMetricsSample::default()
            }),
            inspector: crate::debug::inspector::InspectorStatus::default(),
            triangles: None,
        }
    }

    #[test]
    fn status_is_serialized_in_display_units() {
        let value = serde_json::to_value(StatusJson::from(&sample_status())).unwrap();
        assert_eq!(value["protocol_version"], json!(PROTOCOL_VERSION));
        assert_eq!(value["tick"], json!(99));
        assert_eq!(
            value["sky"],
            json!({"hour": 6.5, "lived": 25.5, "clock": 1_200})
        );
        assert_eq!(value["connection"], json!("connected"));
        assert_eq!(value["rtt_ms"], json!(12.0));
        assert_eq!(value["player"]["position"], json!([-0.5, 65.0, 40.25]));
        assert_eq!(
            value["player"]["position_units"],
            json!([-2048, 65 * 4096, 40 * 4096 + 1024])
        );
        assert_eq!(value["player"]["block"], json!([-1, 65, 40]));
        assert_eq!(value["player"]["chunk"], json!([-1, 2, 1]));
        assert_eq!(value["player"]["velocity"], json!([30.0, 0.0, -15.0]));
        assert_eq!(value["player"]["on_ground"], json!(true));
        assert_eq!(value["player"]["flying"], json!(false));
        assert_eq!(value["player"]["can_fly"], json!(true));
        assert_eq!(value["player"]["fly_speed_level"], json!(2));
        assert_eq!(value["player"]["fly_speed_requested"], json!(2));
        assert_eq!(value["player"]["max_fly_speed"], json!(6));
        assert_eq!(value["player"]["fly_speed_scale"], json!(2.0));
        assert_eq!(value["facing"]["cardinal"], json!("W"));
        assert_eq!(value["facing"]["yaw_deg"], json!(90.0));
        assert_eq!(value["free_camera"]["enabled"], json!(true));
        assert_eq!(value["free_camera"]["position"], json!([1.0, 2.0, 3.0]));
        assert_eq!(value["free_camera"]["yaw_deg"], json!(90.0));
        assert_eq!(value["target"]["face"], json!("up (+Y)"));
        assert_eq!(value["target"]["name"], json!("mossholm:grass"));
        assert_eq!(value["holding"], json!("mossholm:cobblestone_slab"));
        assert_eq!(
            value["inventory"],
            json!({
                "revision": 2,
                "stacks": [{"slot": 3, "name": "ns:item", "count": 7, "wear": 0}]
            })
        );
        assert_eq!(value["chunks"], json!({"loaded": 10, "meshed": 4}));
        assert_eq!(
            value["view_distance"],
            json!({"requested": 24, "granted": 12, "effective": 12})
        );
        assert_eq!(
            value["far_view"],
            json!({
                "requested": 128,
                "granted": 64,
                "tiles": 7,
                "meshed": 6,
                "entities": 8,
                "vertices": 1234,
                "dropped": 1
            })
        );
        assert_eq!(
            value["mesh_queue"],
            json!({"waiting": 9, "pending": 1, "in_flight": 2, "finished": 3})
        );
        let server = &value["server"];
        assert_eq!(server["tick"], json!(98));
        assert_eq!(server["tick_ms"], json!(12.0));
        assert_eq!(server["update_ms"], json!(9.0));
        assert_eq!(server["fixed_steps"], json!(1));
        assert_eq!(server["clients"], json!(1));
        assert_eq!(server["chunks"]["loaded"], json!(1773));
        assert_eq!(server["chunks"]["sent_bytes"], json!(4096));
        assert_eq!(server["chunks"]["read"], json!(40));
        assert_eq!(server["chunks"]["quarantined"], json!(0));
        assert_eq!(server["acquire"]["updates"], json!([1700, 2, 0]));
        assert_eq!(server["acquire"]["lookup_waits"], json!([0, 0, 0, 0]));
        assert_eq!(server["edits"], json!({"accepted": 2, "rejected": 0}));
    }

    #[test]
    fn missing_parts_are_null() {
        let empty = DebugStatus {
            player: None,
            facing_yaw: None,
            free_camera: None,
            target: None,
            rtt: None,
            jitter: None,
            connection: ConnectionState::Disconnected,
            server: None,
            ..sample_status()
        };
        let value = serde_json::to_value(StatusJson::from(&empty)).unwrap();
        assert_eq!(value["player"], Value::Null);
        assert_eq!(value["target"], Value::Null);
        assert_eq!(value["connection"], json!("disconnected"));
        assert!(
            value.get("server").is_none(),
            "no server part against a remote server"
        );
        assert_eq!(
            value["free_camera"],
            json!({"enabled": false, "position": null, "yaw_deg": null, "pitch_deg": null})
        );
    }

    /// The handler, run as bevy_remote runs it (a registered system with the params).
    #[test]
    fn the_method_answers_from_the_world() {
        let mut app = status_app();
        app.insert_resource(Tick(7));
        let id = app.world_mut().register_system(status);
        let value = app.world_mut().run_system_with(id, None).unwrap().unwrap();
        assert_eq!(value["tick"], json!(7));
        assert_eq!(value["player"], Value::Null);
    }
}
