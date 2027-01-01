//! What the client knows about itself, gathered in one place: the F3 overlay formats it as
//! text (`overlay.rs`), the agent channel's `game/status` serializes it (`remote/status.rs`,
//! feature `debug_remote`), and its telemetry samples it. One gathering function, so the two
//! never drift apart.

use std::time::Duration;

use bevy::{
    camera_controller::free_camera::FreeCameraState,
    diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    ecs::system::SystemParam,
    prelude::*,
    render::renderer::RenderAdapterInfo,
};
use game_sim::{
    Blocks, Bodies, BodyState, Items, MoveAbilities, MoveState, SimPos, SimVel, Skies, Tick,
    VoxelWorld, fly_speed_level,
};
use game_voxel::{SubBlockPos, raycast::RayHit};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, Connecting, PingManager};

use super::block_reports::BlockReports;
use super::inspector::InspectorStatus;
use super::overlay::lines::fly_top_speed;
use super::server_metrics::{LatestServerMetrics, ServerMetricsSample};
use super::triangles::{Triangles, report::TriangleReport};
use crate::local_player::LocalPlayer;
use crate::net::edit_trace::EditTrace;
use crate::net::inventory::InventoryMirror;
use crate::net::view_distance::{GrantedViewDistance, effective_view_distance};
use crate::player::aim::TargetedBlock;
use crate::player::camera::OrbitCamera;
use crate::player::control::FlySpeed;
use crate::player::control::{Hotbar, SelectedBlock};
use crate::skies::hour::Moment;
use crate::skies::{SkyTime, SkyWeather};
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::far::GrantedFarView;
use crate::terrain::far::{FarTiles, FarViewSettings};
use crate::terrain::meshing::MeshQueue;
use crate::video_options::view_distance::ViewDistance;

/// A snapshot of the client's debug state, in the game's own types (fixed-point positions,
/// raw yaw). Conversions to display units happen in the consumers.
#[derive(Clone, Debug, PartialEq)]
pub struct DebugStatus {
    /// Smoothed frames per second and frame time (`FrameTimeDiagnosticsPlugin`), if measured.
    pub fps: Option<f64>,
    pub frame_time_ms: Option<f64>,
    /// The graphics API in use and the card (`Vulkan, <card>`); `None` without a renderer.
    pub renderer: Option<String>,
    /// The local player, once spawned.
    pub player: Option<PlayerStatus>,
    /// Yaw the orbit camera makes the player move towards (`MoveInput` convention).
    pub facing_yaw: Option<u16>,
    /// The free camera (F4), when it is on.
    pub free_camera: Option<FreeCameraStatus>,
    pub target: Option<RayHit>,
    /// Registry name of the targeted block, if known.
    pub target_name: Option<String>,
    /// Registry name of the block a right click places (the block bar's selection), if any.
    pub holding: Option<String>,
    /// The inventory as the server told it (`net::inventory`).
    pub inventory: InventoryStatus,
    pub chunks_loaded: usize,
    /// Chunks with a mesh entity (a chunk with no visible face has none).
    pub chunks_meshed: usize,
    pub view_distance: ViewDistanceStatus,
    /// The far view (ADR 0046): asked, granted, and the tiles held and drawn.
    pub far_view: FarViewStatus,
    pub mesh_queue: MeshQueueStatus,
    pub tick: u32,
    /// The hour here; `None` until the server tells it.
    pub sky: Option<Moment>,
    /// The weather here, by its name; `None` where there is none, or until the server tells it.
    pub weather: Option<String>,
    pub connection: ConnectionState,
    /// Round-trip time and jitter of lightyear's pings, while connected.
    pub rtt: Option<Duration>,
    pub jitter: Option<Duration>,
    /// The integrated server's last metrics (single player only, `server_metrics`); `None`
    /// against a remote server or before the first sample.
    pub server: Option<ServerMetricsSample>,
    /// The block inspector: the block under the crosshair and the local
    /// player's last edits.
    pub inspector: InspectorStatus,
    /// Where the triangles go, while their panel is shown and once a report is made.
    pub triangles: Option<TriangleReport>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerStatus {
    pub position: SubBlockPos,
    /// In 1/4096 block per tick.
    pub velocity: SubBlockPos,
    pub movement: MoveState,
    /// The last simulated tick flew (`MoveState::flying`, ADR 0026).
    pub flying: bool,
    /// The server lets this player fly (replicated `MoveAbilities`; none = no).
    pub can_fly: bool,
    /// The last simulated tick noclipped (`MoveState::noclipping`, ADR 0031).
    pub noclipping: bool,
    /// The server lets this player noclip (replicated `MoveAbilities::noclip`).
    pub can_noclip: bool,
    /// The fly speed level the next flying tick uses: the requested one capped by the grant
    /// (`game_sim::fly_speed_level`, ADR 0026 amendment).
    pub fly_speed: i8,
    /// The level this client requests (mouse wheel while flying, `control::FlySpeed`).
    pub fly_speed_requested: i8,
    /// The fastest level the server grants (replicated `MoveAbilities::max_fly_speed`).
    pub max_fly_speed: i8,
    /// Its body's horizontal top speed at `fly_speed` without sprint, blocks per second.
    pub fly_top_speed: f64,
}

/// What the server last told of the player's inventory.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct InventoryStatus {
    /// `None` until the server has sent it.
    pub revision: Option<u32>,
    /// Every stack, in slot order.
    pub stacks: Vec<StackStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackStatus {
    pub slot: u16,
    /// Its type's registry name, `None` for a type the client does not know.
    pub name: Option<String>,
    pub count: u16,
    pub wear: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreeCameraStatus {
    pub position: Vec3,
    /// Radians, Bevy's free camera convention (yaw 0 looks towards -Z, grows counterclockwise
    /// seen from above; pitch > 0 looks up).
    pub yaw: f32,
    pub pitch: f32,
}

/// The view distance (ADR 0014, amendment of 2026-12-10), in chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewDistanceStatus {
    /// What this client asks for (`ViewDistance`, clamped to the protocol's range as sent).
    pub requested: u8,
    /// The server's last answer: the radius it streams (at most its cap). None until then.
    pub granted: Option<u8>,
    /// What the fog follows: the answer, else the request (`effective_view_distance`).
    pub effective: u8,
}

/// The far view (ADR 0046): the radius asked and granted, in chunks, and its tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FarViewStatus {
    /// What this client asks for (`FarViewSettings::chunks` as sent; 0: none).
    pub requested: u8,
    /// The server's last answer (0: none); `None` until it answers.
    pub granted: Option<u8>,
    /// Tiles held, tiles whose mesh is in the scene, their slice entities and vertices.
    pub tiles: usize,
    pub meshed: usize,
    pub entities: usize,
    pub vertices: u64,
    /// Tiles refused since the session started (a bad payload, an unknown block).
    pub dropped: u64,
}

/// Chunks in the mesh pipeline (`MeshQueue::counts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MeshQueueStatus {
    /// Waiting for a neighbour (the edge of the loaded area always is).
    pub waiting: usize,
    pub pending: usize,
    pub in_flight: usize,
    /// Meshed, waiting for upload.
    pub finished: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Disconnected,
}

/// The client entity's connection state.
type ConnectionQuery<'w, 's> = Query<
    'w,
    's,
    (
        Has<Connected>,
        Has<Connecting>,
        Option<&'static PingManager>,
    ),
    With<Client>,
>;

/// Everything [`DebugStatus`] is gathered from. A system that needs the status takes this
/// parameter and calls [`StatusSource::gather`].
#[derive(SystemParam)]
pub struct StatusSource<'w, 's> {
    diagnostics: Res<'w, DiagnosticsStore>,
    players: Query<
        'w,
        's,
        (
            &'static SimPos,
            &'static SimVel,
            &'static MoveState,
            Option<&'static MoveAbilities>,
            Option<&'static BodyState>,
        ),
        With<LocalPlayer>,
    >,
    cameras: Query<'w, 's, &'static OrbitCamera>,
    free_cameras: Query<'w, 's, (&'static Transform, &'static FreeCameraState)>,
    /// The players' bodies, and the fly speed level asked.
    flight: (Res<'w, Bodies>, Res<'w, FlySpeed>),
    targeted: Res<'w, TargetedBlock>,
    /// The slot in hand (absent in apps without the player's controls) and the items (absent
    /// before the handshake).
    hand: (
        Option<Res<'w, SelectedBlock>>,
        Option<Res<'w, Hotbar>>,
        Option<Res<'w, Items>>,
    ),
    /// Absent before the handshake installs the registry.
    blocks: Option<Res<'w, Blocks>>,
    world: Res<'w, VoxelWorld>,
    chunk_entities: Res<'w, ChunkEntities>,
    view: Res<'w, ViewDistance>,
    granted: Res<'w, GrantedViewDistance>,
    queue: Res<'w, MeshQueue>,
    tick: Res<'w, Tick>,
    connections: ConnectionQuery<'w, 's>,
    /// The integrated server's metrics (present only in single player) and the block
    /// inspector's edits (one field: a `SystemParam` holds at most 16).
    extras: (
        Option<Res<'w, LatestServerMetrics>>,
        Option<Res<'w, EditTrace>>,
        Option<Res<'w, FarTiles>>,
        Option<Res<'w, GrantedFarView>>,
        Option<Res<'w, FarViewSettings>>,
        Option<Res<'w, RenderAdapterInfo>>,
        Option<Res<'w, InventoryMirror>>,
        Option<Res<'w, SkyTime>>,
        (
            Option<Res<'w, SkyWeather>>,
            Option<Res<'w, Skies>>,
            Option<Res<'w, Triangles>>,
            Option<Res<'w, BlockReports>>,
        ),
    ),
}

impl StatusSource<'_, '_> {
    pub fn gather(&self) -> DebugStatus {
        let smoothed = |path| self.diagnostics.get(path).and_then(|d| d.smoothed());
        let player = self
            .players
            .single()
            .ok()
            .map(|(pos, vel, movement, abilities, body)| {
                let abilities = abilities.copied().unwrap_or_default();
                let requested = self.flight.1.level();
                let level = fly_speed_level(requested, abilities.max_fly_speed);
                PlayerStatus {
                    position: pos.0,
                    velocity: vel.0,
                    movement: *movement,
                    flying: movement.flying(),
                    can_fly: abilities.fly,
                    noclipping: movement.noclipping(),
                    can_noclip: abilities.noclip,
                    fly_speed: level,
                    fly_speed_requested: requested,
                    max_fly_speed: abilities.max_fly_speed,
                    fly_top_speed: fly_top_speed(&self.flight.0.of(body).fly, level),
                }
            });
        let free_camera = self
            .free_cameras
            .iter()
            .find(|(_, state)| state.enabled)
            .map(|(transform, state)| FreeCameraStatus {
                position: transform.translation,
                yaw: state.yaw,
                pitch: state.pitch,
            });
        let target = self.targeted.0;
        let target_name = target
            .and_then(|hit| self.world.block(hit.block))
            .and_then(|id| self.blocks.as_ref()?.name(id))
            .map(str::to_owned);
        let holding = self.blocks.as_ref().and_then(|blocks| {
            let (selected, hotbar, items) = &self.hand;
            let picked = hotbar.as_ref()?.get(selected.as_ref()?.0);
            if let Some(block) = picked.block {
                return blocks.name(block).map(str::to_owned);
            }
            Some(items.as_ref()?.get(picked.item?)?.name.clone())
        });
        let (pending, in_flight, finished) = self.queue.counts();
        let (far_tiles, far_granted, far_settings) =
            (&self.extras.2, &self.extras.3, &self.extras.4);
        let far_view = FarViewStatus {
            requested: far_settings
                .as_ref()
                .map_or(0, |settings| settings.requested()),
            granted: far_granted.as_ref().and_then(|granted| granted.0),
            tiles: far_tiles.as_ref().map_or(0, |tiles| tiles.len()),
            meshed: far_tiles.as_ref().map_or(0, |tiles| tiles.meshed()),
            entities: far_tiles.as_ref().map_or(0, |tiles| tiles.entities()),
            vertices: far_tiles
                .as_ref()
                .map_or(0, |tiles| tiles.totals().vertices),
            dropped: far_tiles.as_ref().map_or(0, |tiles| tiles.dropped()),
        };
        let (connection, ping) = match self.connections.single() {
            Ok((true, _, ping)) => (ConnectionState::Connected, ping),
            Ok((false, true, _)) => (ConnectionState::Connecting, None),
            _ => (ConnectionState::Disconnected, None),
        };
        let inventory = self
            .extras
            .6
            .as_ref()
            .map_or_else(InventoryStatus::default, |mirror| InventoryStatus {
                revision: mirror.revision(),
                stacks: mirror
                    .iter()
                    .map(|(slot, stack)| StackStatus {
                        slot,
                        name: self
                            .hand
                            .2
                            .as_deref()
                            .and_then(|items| items.get(stack.kind))
                            .map(|item| item.name.clone()),
                        count: stack.count.get(),
                        wear: stack.wear,
                    })
                    .collect(),
            });
        let sky = self.extras.7.as_ref().and_then(|time| time.moment());
        let (weather, skies, triangles, reports) = &self.extras.8;
        let weather = sky.and_then(|moment| {
            let present = weather.as_ref()?.at(&moment)?.present;
            let (_, rules) = skies.as_ref()?.world()?;
            let (name, _) = rules.weathers.get(usize::from(present))?;
            Some(name.clone())
        });
        DebugStatus {
            fps: smoothed(&FrameTimeDiagnosticsPlugin::FPS),
            frame_time_ms: smoothed(&FrameTimeDiagnosticsPlugin::FRAME_TIME),
            renderer: self.extras.5.as_ref().map(|adapter| {
                let api = match adapter.backend {
                    wgpu::Backend::Vulkan => "Vulkan",
                    wgpu::Backend::Dx12 => "DirectX 12",
                    other => other.to_str(),
                };
                format!("{api}, {}", adapter.name)
            }),
            player,
            facing_yaw: self.cameras.single().ok().map(OrbitCamera::move_yaw),
            free_camera,
            target,
            target_name,
            holding,
            inventory,
            chunks_loaded: self.world.len(),
            chunks_meshed: self.chunk_entities.len(),
            view_distance: ViewDistanceStatus {
                requested: self.view.clamped(),
                granted: self.granted.0,
                effective: effective_view_distance(*self.view, *self.granted),
            },
            far_view,
            mesh_queue: MeshQueueStatus {
                waiting: self.queue.waiting_len(),
                pending,
                in_flight,
                finished,
            },
            tick: self.tick.0,
            sky,
            weather,
            connection,
            rtt: ping.map(PingManager::rtt),
            jitter: ping.map(PingManager::jitter),
            server: self.extras.0.as_ref().and_then(|latest| latest.0.clone()),
            inspector: self
                .blocks
                .as_ref()
                .map_or_else(InspectorStatus::default, |blocks| {
                    InspectorStatus::gather(
                        &self.world,
                        blocks,
                        target.as_ref(),
                        self.extras.1.as_deref(),
                        reports.as_deref(),
                    )
                }),
            triangles: triangles.as_ref().and_then(|t| t.report().cloned()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::diagnostic::DiagnosticsPlugin;
    use game_sim::BodyMotion;

    use crate::player::control::{HotbarSlot, placeable_blocks};

    use super::*;

    #[derive(Resource, Default)]
    struct Gathered(Option<DebugStatus>);

    /// A headless app with every resource [`StatusSource`] reads, and nothing else.
    pub(crate) fn status_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            DiagnosticsPlugin,
            FrameTimeDiagnosticsPlugin::default(),
        ))
        .init_resource::<TargetedBlock>()
        .init_resource::<FlySpeed>()
        .init_resource::<Bodies>()
        .insert_resource(Blocks(
            crate::content::load_shipped_registry().expect("shipped content loads"),
        ))
        .init_resource::<VoxelWorld>()
        .init_resource::<ChunkEntities>()
        .init_resource::<ViewDistance>()
        .init_resource::<GrantedViewDistance>()
        .init_resource::<MeshQueue>()
        .init_resource::<Tick>();
        app
    }

    fn gather(app: &mut App) -> DebugStatus {
        app.init_resource::<Gathered>().add_systems(
            Update,
            |source: StatusSource<'_, '_>, mut out: ResMut<'_, Gathered>| {
                out.0 = Some(source.gather());
            },
        );
        app.update();
        app.world_mut()
            .resource_mut::<Gathered>()
            .0
            .take()
            .expect("the gathering system ran")
    }

    #[test]
    fn an_empty_client_reports_no_player_and_no_connection() {
        let mut app = status_app();
        let status = gather(&mut app);
        assert_eq!(status.player, None);
        assert_eq!(status.free_camera, None);
        assert_eq!(status.target, None);
        assert_eq!(status.connection, ConnectionState::Disconnected);
        assert_eq!(status.rtt, None);
        assert_eq!(status.chunks_loaded, 0);
        assert_eq!(status.mesh_queue, MeshQueueStatus::default());
        assert_eq!(status.server, None, "no integrated server");
        assert_eq!(
            status.view_distance,
            ViewDistanceStatus {
                requested: 8,
                granted: None,
                effective: 8,
            }
        );
    }

    /// The block a right click places: none without the block bar, else the placeable block
    /// of its slot, none past the last one.
    #[test]
    fn the_held_block_is_the_block_bars_slot() {
        let mut app = status_app();
        assert_eq!(gather(&mut app).holding, None, "no block bar");
        let (slots, names): (Vec<HotbarSlot>, Vec<String>) = {
            let blocks = &app.world().resource::<Blocks>().0;
            placeable_blocks(blocks)
                .filter_map(|block| {
                    let slot = HotbarSlot {
                        block: Some(block),
                        ..HotbarSlot::default()
                    };
                    Some((slot, blocks.name(block)?.to_owned()))
                })
                .unzip()
        };
        app.insert_resource(Hotbar {
            slots,
            free_items: false,
        });
        app.insert_resource(SelectedBlock(1));
        assert_eq!(gather(&mut app).holding.as_ref(), names.get(1));
        app.insert_resource(SelectedBlock(names.len()));
        assert_eq!(gather(&mut app).holding, None, "past the last one");
        // The shipped slab and stairs are on the bar.
        for shaped in [
            "mossholm_survival:cobblestone_slab",
            "mossholm_survival:cobblestone_stairs",
        ] {
            assert!(
                names.iter().any(|name| name.starts_with(shaped)),
                "{shaped} in {names:?}"
            );
        }
    }

    #[test]
    fn the_integrated_server_metrics_are_gathered() {
        let mut app = status_app();
        app.init_resource::<LatestServerMetrics>();
        assert_eq!(gather(&mut app).server, None, "no sample yet");
        let sample = ServerMetricsSample {
            tick: 9,
            clients: 1,
            ..ServerMetricsSample::default()
        };
        app.insert_resource(LatestServerMetrics(Some(sample.clone())));
        assert_eq!(gather(&mut app).server, Some(sample));
    }

    #[test]
    fn the_far_view_request_answer_and_tiles_are_gathered() {
        let mut app = status_app();
        assert_eq!(
            gather(&mut app).far_view,
            FarViewStatus::default(),
            "no far view in this app"
        );
        app.insert_resource(FarViewSettings {
            chunks: 96,
            ..FarViewSettings::default()
        })
        .insert_resource(GrantedFarView(Some(64)))
        .init_resource::<FarTiles>();
        let far = gather(&mut app).far_view;
        assert_eq!((far.requested, far.granted, far.tiles), (96, Some(64), 0));
    }

    #[test]
    fn the_view_distance_request_and_answer_are_gathered() {
        let mut app = status_app();
        app.insert_resource(ViewDistance::from_clamped(24))
            .insert_resource(GrantedViewDistance(Some(12)));
        assert_eq!(
            gather(&mut app).view_distance,
            ViewDistanceStatus {
                requested: 24,
                granted: Some(12),
                effective: 12,
            }
        );
    }

    #[test]
    fn the_local_player_tick_and_free_camera_are_gathered() {
        let mut app = status_app();
        app.insert_resource(Tick(42));
        let movement = MoveState {
            on_ground: true,
            coyote_ticks: 2,
            prev_buttons: game_protocol::MoveInput::FLY,
            ..MoveState::default()
        };
        app.world_mut().spawn((
            LocalPlayer,
            SimPos(SubBlockPos::new(4096, 65 * 4096, -2048)),
            SimVel(SubBlockPos::new(0, -100, 0)),
            movement,
            MoveAbilities {
                fly: true,
                max_fly_speed: 2,
                noclip: false,
                inert: false,
                aloft: false,
            },
        ));
        // Requests more than the grant (scrolled before a lower grant): reported capped.
        app.world_mut().resource_mut::<FlySpeed>().scroll(4.0, 6);
        // Another player is not the local one.
        app.world_mut().spawn((
            SimPos(SubBlockPos::new(0, 0, 0)),
            SimVel(SubBlockPos::new(0, 0, 0)),
            MoveState::default(),
        ));
        let mut free = FreeCameraState::default();
        free.yaw = 0.5;
        free.pitch = -0.25;
        app.world_mut()
            .spawn((Transform::from_xyz(1.0, 2.0, 3.0), free));

        // The top speed is its own body's.
        app.insert_resource(crate::units::tall_body());
        let status = gather(&mut app);
        assert_eq!(status.tick, 42);
        assert_eq!(
            status.player,
            Some(PlayerStatus {
                position: SubBlockPos::new(4096, 65 * 4096, -2048),
                velocity: SubBlockPos::new(0, -100, 0),
                movement,
                flying: true,
                can_fly: true,
                noclipping: false,
                can_noclip: false,
                fly_speed: 2,
                fly_speed_requested: 4,
                max_fly_speed: 2,
                fly_top_speed: 2.0 * fly_top_speed(&BodyMotion::DEFAULT.fly, 2),
            })
        );
        assert_eq!(
            status.free_camera,
            Some(FreeCameraStatus {
                position: Vec3::new(1.0, 2.0, 3.0),
                yaw: 0.5,
                pitch: -0.25,
            })
        );
    }
}
