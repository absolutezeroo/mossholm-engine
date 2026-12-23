//! F3 debug overlay, like Minecraft's: a text panel in the top-left corner with performance,
//! player, target and world state. Hidden by default; while hidden, only the check for its
//! [`DebugAction`]s runs. Tapping F3 toggles it, F3+H adds the list of chords, F3+C logs the
//! player position as a `/tp` command.
//!
//! Facing convention (same as Minecraft): north is -Z, east is +X, south is +Z, west is -X.
//! The camera yaw (`MoveInput` convention, 0 looks towards -Z) grows counterclockwise seen
//! from above: N, W, S, E.

use bevy::prelude::*;
use game_protocol::PROTOCOL_VERSION;
use game_sim::{FLY_ACCEL, FLY_MOMENTUM, MoveState, SimPos, fly_speed_factor};
use game_voxel::{Face, RayHit, SubBlockPos};

use super::chord::key_label;
use super::server_metrics::ServerMetricsSample;
pub use super::status::ConnectionState;
use super::status::{DebugStatus, FarViewStatus, PlayerStatus, StatusSource, ViewDistanceStatus};
use super::{DebugAction, DebugSettings};
use crate::debug::free_camera;
use crate::player::control::LocalPlayer;
use crate::units::{blocks_per_second, to_blocks, top_speed};

/// Whether the overlay is shown (F3 tap), and with the chord help (F3+H).
#[derive(Resource, Default, PartialEq, Debug)]
pub struct OverlayState {
    pub shown: bool,
    pub help: bool,
}

/// The overlay's text node.
#[derive(Component)]
struct OverlayPanel;

/// Needs `FrameTimeDiagnosticsPlugin` (added by `debug::plugin`).
pub fn plugin(app: &mut App) {
    app.init_resource::<OverlayState>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            // Chained: the text is filled in the very frame the panel appears.
            (
                (toggle, copy_position),
                update_text.run_if(|state: Res<'_, OverlayState>| state.shown),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                // It shows this frame's measures; the graphs write their own texts.
                .after(crate::debug::diagnostics::measure)
                .after(crate::debug::graph::update_graphs),
        );
}

fn spawn_panel(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    commands.spawn((
        OverlayPanel,
        // Bevy's default font is a FiraMono subset: monospace, ASCII only.
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(settings.overlay_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(settings.overlay_background),
        Node {
            position_type: PositionType::Absolute,
            top: px(4),
            left: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

fn toggle(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut state: ResMut<'_, OverlayState>,
    mut panels: Query<'_, '_, &mut Visibility, With<OverlayPanel>>,
) {
    let was_shown = state.shown;
    for action in actions.read() {
        match action {
            DebugAction::Overlay => state.shown = !state.shown,
            // Asking for help also opens the overlay that shows it.
            DebugAction::Help => {
                state.help = !state.help;
                state.shown |= state.help;
            }
            _ => {}
        }
    }
    if state.shown == was_shown {
        return;
    }
    for mut visibility in &mut panels {
        *visibility = if state.shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

fn update_text(
    source: StatusSource<'_, '_>,
    (state, settings): (Res<'_, OverlayState>, Res<'_, DebugSettings>),
    mut panels: Query<'_, '_, &mut Text, With<OverlayPanel>>,
) {
    let mut lines = status_lines(&source.gather());
    if state.help {
        lines.push(String::new());
        lines.extend(help_lines(&settings));
    }

    let text = lines.join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}

/// The overlay text for `status`, one entry per line (blank entries separate the groups).
pub fn status_lines(status: &DebugStatus) -> Vec<String> {
    let mut lines = vec![fps_line(status.fps, status.frame_time_ms)];
    if let Some(renderer) = &status.renderer {
        lines.push(format!("Renderer: {renderer}"));
    }
    lines.push(String::new());

    match &status.player {
        Some(player) => {
            lines.extend(position_lines(player.position));
            lines.push(velocity_line(player.velocity));
            lines.push(movement_line(&player.movement, player.flying));
            if player.can_fly {
                lines.push(fly_speed_line(player));
            }
        }
        None => lines.push("Player: none".to_owned()),
    }
    if let Some(yaw) = status.facing_yaw {
        lines.push(facing_line(yaw));
    }
    if let Some(camera) = &status.free_camera {
        lines.push(free_camera::overlay_line(camera.position));
    }

    lines.push(target_line(status.target, status.target_name.as_deref()));
    lines.push(format!(
        "Block: {}",
        status.holding.as_deref().unwrap_or("none")
    ));
    // The block inspector (audit D12 O02): the block aimed at, the last edits.
    lines.extend(super::inspector::overlay_lines(&status.inspector));
    lines.push(String::new());

    let queue = status.mesh_queue;
    lines.push(format!(
        "Chunks: {} loaded, {} meshed",
        status.chunks_loaded, status.chunks_meshed
    ));
    lines.push(view_distance_line(status.view_distance));
    lines.push(far_view_line(status.far_view));
    lines.push(format!(
        "Mesh queue: {} pending, {} in flight, {} finished",
        queue.pending, queue.in_flight, queue.finished
    ));
    lines.push(format!(
        "Tick: {}  Protocol: v{PROTOCOL_VERSION}",
        status.tick
    ));
    lines.push(connection_line(status.connection, status.rtt));
    if let Some(server) = &status.server {
        lines.extend(server_lines(server));
        if let Some(biome) = &server.biome {
            lines.push(format!("Biome: {biome}"));
        }
        if let Some(biome) = &server.cave_biome {
            lines.push(format!("Cave biome: {biome}"));
        }
    }
    lines
}

/// The integrated server's tick (the slowest since the previous sample, with its phases) and
/// counters, single player only.
pub fn server_lines(server: &ServerMetricsSample) -> [String; 2] {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let tick = server.slowest;
    let of = if server.ticks > 1 {
        format!(" (slowest of {})", server.ticks)
    } else {
        String::new()
    };
    [
        format!(
            "Server tick: {:.1} ms{of}  recv {:.1}  sim {:.1}  update {:.1}  send {:.1}  steps {}  slow {}",
            ms(tick.total),
            ms(tick.receive),
            ms(tick.simulation),
            ms(tick.update),
            ms(tick.send),
            tick.fixed_steps,
            server.slow_ticks
        ),
        format!(
            "Server chunks: {} loaded, {} generating, {} generated, {} read, {} in flight  Clients: {}",
            server.chunks_loaded,
            server.chunks_generating,
            server.chunks_generated,
            server.chunks_read,
            server.chunks_in_flight,
            server.clients
        ),
    ]
}

/// F3+C: the local player's position as a `/tp` command, for bug reports.
// ponytail: logged, not copied. Bevy's `Clipboard` reaches the OS clipboard only with the
// `bevy/system_clipboard` feature, which builds a new crate (arboard, already in Cargo.lock).
fn copy_position(
    mut actions: MessageReader<'_, '_, DebugAction>,
    players: Query<'_, '_, &SimPos, With<LocalPlayer>>,
) {
    if !actions.read().any(|&a| a == DebugAction::CopyPosition) {
        return;
    }
    match players.single() {
        Ok(pos) => info!("Position: {}", tp_command(pos.0)),
        Err(_) => info!("Position: no local player"),
    }
}

/// `/tp x y z` in blocks, precise enough to land on the same spot.
pub fn tp_command(pos: SubBlockPos) -> String {
    format!(
        "/tp {:.3} {:.3} {:.3}",
        to_blocks(pos.x),
        to_blocks(pos.y),
        to_blocks(pos.z)
    )
}

/// F3+H: the tap, each chord with what it does, then the free camera key and the fly toggle
/// (not chords).
pub fn help_lines(settings: &DebugSettings) -> Vec<String> {
    let modifier = key_label(settings.modifier);
    let tap = format!("{modifier} (tap): {}", DebugAction::Overlay.describe());
    let free_camera = format!("{}: free camera", key_label(free_camera::TOGGLE));
    let fly =
        "Space (double tap): fly, if the server allows it; wheel while flying: speed".to_owned();
    std::iter::once(tap)
        .chain(
            settings.chords.iter().map(|&(key, action)| {
                format!("{modifier}+{}: {}", key_label(key), action.describe())
            }),
        )
        .chain([free_camera, fly])
        .collect()
}

/// Connection state, with the round-trip time lightyear's clock sync measures (pings).
pub fn connection_line(state: ConnectionState, rtt: Option<std::time::Duration>) -> String {
    match (state, rtt) {
        (ConnectionState::Connected, Some(rtt)) => {
            format!("Server: connected  RTT: {} ms", rtt.as_millis())
        }
        (ConnectionState::Connected, None) => "Server: connected".to_owned(),
        (ConnectionState::Connecting, _) => "Server: connecting".to_owned(),
        (ConnectionState::Disconnected, _) => "Server: disconnected".to_owned(),
    }
}

/// Cardinal direction faced at `yaw` (`MoveInput` convention): each covers ±45 degrees.
pub fn cardinal(yaw: u16) -> &'static str {
    // Shifted by an eighth of a turn so that each quadrant is centred on its direction.
    match (u32::from(yaw) + 8192) / 16384 % 4 {
        0 => "N",
        1 => "W",
        2 => "S",
        _ => "E",
    }
}

/// Yaw in degrees, counterclockwise from north seen from above.
pub fn yaw_degrees(yaw: u16) -> f64 {
    f64::from(yaw) * 360.0 / 65_536.0
}

/// Face name with its axis, following the facing convention of this module.
pub fn face_name(face: Face) -> &'static str {
    match face {
        Face::NegX => "west (-X)",
        Face::PosX => "east (+X)",
        Face::NegY => "down (-Y)",
        Face::PosY => "up (+Y)",
        Face::NegZ => "north (-Z)",
        Face::PosZ => "south (+Z)",
    }
}

pub fn fps_line(fps: Option<f64>, frame_ms: Option<f64>) -> String {
    let fps = fps.map_or_else(|| "?".to_owned(), |v| format!("{v:.0}"));
    let ms = frame_ms.map_or_else(|| "?".to_owned(), |v| format!("{v:.2}"));
    format!("FPS: {fps} ({ms} ms)")
}

/// Exact position, then the block, chunk and position inside the chunk.
pub fn position_lines(pos: SubBlockPos) -> [String; 2] {
    let block = pos.block();
    let (chunk, local) = block.split();
    [
        format!(
            "XYZ: {:.2} / {:.2} / {:.2}",
            to_blocks(pos.x),
            to_blocks(pos.y),
            to_blocks(pos.z)
        ),
        format!(
            "Block: {} {} {}  Chunk: {} {} {}  Local: {} {} {}",
            block.x,
            block.y,
            block.z,
            chunk.x,
            chunk.y,
            chunk.z,
            local.x(),
            local.y(),
            local.z()
        ),
    ]
}

pub fn velocity_line(vel: SubBlockPos) -> String {
    format!(
        "Velocity: {:.2} / {:.2} / {:.2} blocks/s",
        blocks_per_second(vel.x),
        blocks_per_second(vel.y),
        blocks_per_second(vel.z)
    )
}

/// Ends with `FLY` while the last simulated tick flew (`PlayerStatus::flying`, ADR 0026), and
/// `NOCLIP` while it noclipped (`MoveState::noclipping`, ADR 0031).
pub fn movement_line(movement: &MoveState, flying: bool) -> String {
    format!(
        "On ground: {}  Coyote: {}  Jump buffer: {}{}{}",
        if movement.on_ground { "yes" } else { "no" },
        movement.coyote_ticks,
        movement.jump_buffer_ticks,
        if flying { "  FLY" } else { "" },
        if movement.noclipping() {
            "  NOCLIP"
        } else {
            ""
        }
    )
}

/// The fly speed level (ADR 0026 amendment), shown while the server lets the player fly:
/// the level the next flying tick uses, the granted maximum, its factor and its horizontal top
/// speed without sprint; the requested level too when the grant caps it.
pub fn fly_speed_line(player: &PlayerStatus) -> String {
    let level = player.fly_speed;
    let capped = if player.fly_speed_requested == level {
        String::new()
    } else {
        format!("  (requested {})", player.fly_speed_requested)
    };
    format!(
        "Fly speed: {level} / {}  x{:.2}  {:.1} blocks/s{capped}",
        player.max_fly_speed,
        fly_speed_scale(level),
        fly_top_speed(level)
    )
}

/// The view distance the server streams, and the request when it differs (capped by the
/// server, or not applied yet) or is not answered yet.
pub fn view_distance_line(view: ViewDistanceStatus) -> String {
    match view.granted {
        Some(granted) if granted == view.requested => format!("View distance: {granted} chunks"),
        Some(granted) => format!(
            "View distance: {granted} chunks  (requested {})",
            view.requested
        ),
        None => format!(
            "View distance: {} chunks requested, no answer yet",
            view.requested
        ),
    }
}

/// The far view (ADR 0046): the radius granted (or asked, until the server answers) and its
/// tiles.
pub fn far_view_line(far: FarViewStatus) -> String {
    let tiles = format!(
        "{} tiles, {} meshed, {} meshes, {} vertices",
        far.tiles, far.meshed, far.entities, far.vertices
    );
    match far.granted {
        Some(0) if far.requested == 0 => "Far view: off".to_owned(),
        Some(0) => format!("Far view: off  (requested {})", far.requested),
        Some(granted) if granted == far.requested => {
            format!("Far view: {granted} chunks  {tiles}")
        }
        Some(granted) => format!(
            "Far view: {granted} chunks  (requested {})  {tiles}",
            far.requested
        ),
        None if far.requested == 0 => "Far view: off".to_owned(),
        None => format!(
            "Far view: {} chunks requested, no answer yet",
            far.requested
        ),
    }
}

/// The speed factor of a fly speed level (`game_sim::FLY_SPEED_FACTORS`), as a multiplier.
pub fn fly_speed_scale(level: i8) -> f64 {
    f64::from(fly_speed_factor(level)) / 65_536.0
}

/// Horizontal top speed of a fly speed level without sprint, in blocks per second: the
/// scaled acceleration over the fly drag ([`top_speed`] with the `game_sim` fly constants).
/// Display only: the simulation's integer steps land a few units below it.
pub fn fly_top_speed(level: i8) -> f64 {
    top_speed(f64::from(FLY_ACCEL) * fly_speed_scale(level), FLY_MOMENTUM)
}

pub fn facing_line(yaw: u16) -> String {
    format!(
        "Facing: {} (yaw {yaw}, {:.1} deg)",
        cardinal(yaw),
        yaw_degrees(yaw)
    )
}

/// `name`: the targeted block's registry name, if known.
pub fn target_line(hit: Option<RayHit>, name: Option<&str>) -> String {
    let Some(hit) = hit else {
        return "Target: none".to_owned();
    };
    let face = hit.face.map_or("inside", face_name);
    let b = hit.block;
    format!(
        "Target: {} {} {}  Face: {face}  {}",
        b.x,
        b.y,
        b.z,
        name.unwrap_or("?")
    )
}

#[cfg(test)]
mod tests {
    use game_voxel::BlockPos;

    use super::*;

    #[test]
    fn cardinal_follows_minus_z_is_north() {
        assert_eq!(cardinal(0), "N");
        assert_eq!(cardinal(16_384), "W"); // looks towards -X
        assert_eq!(cardinal(32_768), "S"); // +Z
        assert_eq!(cardinal(49_152), "E"); // +X
        // Boundaries: 45 degrees either side of north.
        assert_eq!(cardinal(8191), "N");
        assert_eq!(cardinal(8192), "W");
        assert_eq!(cardinal(57_344), "N");
        assert_eq!(cardinal(57_343), "E");
        assert_eq!(cardinal(u16::MAX), "N");
    }

    #[test]
    fn yaw_degrees_spans_a_turn() {
        assert_eq!(yaw_degrees(0), 0.0);
        assert_eq!(yaw_degrees(16_384), 90.0);
        assert_eq!(yaw_degrees(32_768), 180.0);
    }

    #[test]
    fn position_lines_split_negative_coordinates() {
        // x = -0.5 is in block -1, chunk -1, local 31.
        let [xyz, block] = position_lines(SubBlockPos::new(-2048, 65 * 4096, 40 * 4096 + 1024));
        assert_eq!(xyz, "XYZ: -0.50 / 65.00 / 40.25");
        assert_eq!(block, "Block: -1 65 40  Chunk: -1 2 1  Local: 31 1 8");
    }

    #[test]
    fn lines_are_formatted() {
        assert_eq!(fps_line(Some(143.7), Some(6.958)), "FPS: 144 (6.96 ms)");
        assert_eq!(fps_line(None, None), "FPS: ? (? ms)");
        assert_eq!(
            velocity_line(SubBlockPos::new(4096, 0, -2048)),
            "Velocity: 30.00 / 0.00 / -15.00 blocks/s"
        );
        assert_eq!(
            movement_line(
                &MoveState {
                    on_ground: true,
                    coyote_ticks: 3,
                    ..MoveState::default()
                },
                false
            ),
            "On ground: yes  Coyote: 3  Jump buffer: 0"
        );
        assert_eq!(
            movement_line(&MoveState::default(), true),
            "On ground: no  Coyote: 0  Jump buffer: 0  FLY"
        );
        assert_eq!(facing_line(16_384), "Facing: W (yaw 16384, 90.0 deg)");
        let player = PlayerStatus {
            position: SubBlockPos::new(0, 0, 0),
            velocity: SubBlockPos::new(0, 0, 0),
            movement: MoveState::default(),
            flying: true,
            can_fly: true,
            fly_speed: 0,
            fly_speed_requested: 0,
            max_fly_speed: 2,
            can_noclip: false,
            noclipping: false,
        };
        assert_eq!(
            fly_speed_line(&player),
            "Fly speed: 0 / 2  x1.00  10.9 blocks/s"
        );
        let capped = PlayerStatus {
            fly_speed: 2,
            fly_speed_requested: 5,
            ..player
        };
        assert_eq!(
            fly_speed_line(&capped),
            "Fly speed: 2 / 2  x2.00  21.8 blocks/s  (requested 5)"
        );
        assert_eq!(format!("{:.1}", fly_top_speed(6)), "87.3");
        assert_eq!(format!("{:.2}", fly_speed_scale(-4)), "0.25");
        assert_eq!(
            connection_line(
                ConnectionState::Connected,
                Some(std::time::Duration::from_micros(12_700))
            ),
            "Server: connected  RTT: 12 ms"
        );
        assert_eq!(
            connection_line(ConnectionState::Connecting, None),
            "Server: connecting"
        );
    }

    #[test]
    fn target_line_shows_block_face_and_name() {
        let hit = RayHit {
            block: BlockPos::new(3, 64, -7),
            face: Some(Face::PosY),
            distance: 2.0,
            point: [0.0; 3],
        };
        assert_eq!(
            target_line(Some(hit), Some("mossholm:grass")),
            "Target: 3 64 -7  Face: up (+Y)  mossholm:grass"
        );
        let inside = RayHit { face: None, ..hit };
        assert_eq!(
            target_line(Some(inside), None),
            "Target: 3 64 -7  Face: inside  ?"
        );
        assert_eq!(target_line(None, None), "Target: none");
    }

    #[test]
    fn view_distance_line_shows_the_grant_and_a_differing_request() {
        let view = |requested: u8, granted: Option<u8>| ViewDistanceStatus {
            requested,
            granted,
            effective: granted.unwrap_or(requested),
        };
        assert_eq!(
            view_distance_line(view(8, Some(8))),
            "View distance: 8 chunks"
        );
        assert_eq!(
            view_distance_line(view(24, Some(12))),
            "View distance: 12 chunks  (requested 24)"
        );
        assert_eq!(
            view_distance_line(view(10, None)),
            "View distance: 10 chunks requested, no answer yet"
        );
    }

    #[test]
    fn far_view_line_shows_the_grant_and_the_tiles() {
        let far = |requested: u8, granted: Option<u8>| FarViewStatus {
            requested,
            granted,
            tiles: 3,
            meshed: 2,
            entities: 4,
            vertices: 100,
            dropped: 0,
        };
        assert_eq!(far_view_line(far(0, None)), "Far view: off");
        assert_eq!(far_view_line(far(0, Some(0))), "Far view: off");
        assert_eq!(
            far_view_line(far(64, Some(0))),
            "Far view: off  (requested 64)"
        );
        assert_eq!(
            far_view_line(far(64, None)),
            "Far view: 64 chunks requested, no answer yet"
        );
        assert_eq!(
            far_view_line(far(64, Some(64))),
            "Far view: 64 chunks  3 tiles, 2 meshed, 4 meshes, 100 vertices"
        );
    }

    #[test]
    fn tp_command_and_help_are_formatted() {
        assert_eq!(
            tp_command(SubBlockPos::new(-2048, 65 * 4096, 40 * 4096 + 1)),
            "/tp -0.500 65.000 40.000"
        );
        let help = help_lines(&DebugSettings::default());
        assert_eq!(help[0], "F3 (tap): text overlay");
        assert!(help.contains(&"F3+1: frame-time graph".to_owned()));
        assert!(help.contains(&"F3+2: server tick graph (single player)".to_owned()));
        assert!(help.contains(&"F3+G: chunk borders".to_owned()));
        assert!(
            !help.iter().any(|line| line.starts_with("F3+T")),
            "no toon preset chord"
        );
        assert!(
            !help.iter().any(|line| line.starts_with("F3+O")),
            "no outline chord (ADR 0044)"
        );
        assert!(help.contains(&"F3+F: view distance +1 chunk".to_owned()));
        assert!(help.contains(&"F3+N: view distance -1 chunk".to_owned()));
        assert!(help.contains(&"F4: free camera".to_owned()));
        assert_eq!(
            help.last().map(String::as_str),
            Some("Space (double tap): fly, if the server allows it; wheel while flying: speed")
        );
    }

    #[test]
    fn status_lines_follow_the_overlay_layout() {
        use crate::debug::status::MeshQueueStatus;

        let status = DebugStatus {
            fps: Some(60.0),
            frame_time_ms: Some(16.67),
            renderer: Some("Vulkan, a card".to_owned()),
            player: None,
            facing_yaw: Some(0),
            free_camera: None,
            target: None,
            target_name: None,
            holding: None,
            chunks_loaded: 12,
            chunks_meshed: 5,
            view_distance: ViewDistanceStatus {
                requested: 24,
                granted: Some(12),
                effective: 12,
            },
            far_view: FarViewStatus {
                requested: 128,
                granted: Some(64),
                tiles: 40,
                meshed: 38,
                entities: 41,
                vertices: 9000,
                dropped: 0,
            },
            mesh_queue: MeshQueueStatus {
                pending: 1,
                in_flight: 2,
                finished: 3,
            },
            tick: 77,
            connection: ConnectionState::Connecting,
            rtt: None,
            jitter: None,
            server: None,
            inspector: crate::debug::inspector::InspectorStatus::default(),
        };
        assert_eq!(
            status_lines(&status),
            [
                "FPS: 60 (16.67 ms)".to_owned(),
                "Renderer: Vulkan, a card".to_owned(),
                String::new(),
                "Player: none".to_owned(),
                "Facing: N (yaw 0, 0.0 deg)".to_owned(),
                "Target: none".to_owned(),
                "Block: none".to_owned(),
                String::new(),
                "Chunks: 12 loaded, 5 meshed".to_owned(),
                "View distance: 12 chunks  (requested 24)".to_owned(),
                "Far view: 64 chunks  (requested 128)  40 tiles, 38 meshed, 41 meshes, 9000 vertices"
                    .to_owned(),
                "Mesh queue: 1 pending, 2 in flight, 3 finished".to_owned(),
                format!("Tick: 77  Protocol: v{PROTOCOL_VERSION}"),
                "Server: connecting".to_owned(),
            ]
        );
        // Single player: the integrated server's lines, then the host's biome when known.
        let mut status = status;
        status.server = Some(ServerMetricsSample::default());
        let lines = status_lines(&status);
        assert!(
            lines
                .last()
                .is_some_and(|l| l.starts_with("Server chunks:"))
        );
        status.server = Some(ServerMetricsSample {
            biome: Some("ns:biome".to_owned()),
            ..ServerMetricsSample::default()
        });
        let with_biome = status_lines(&status);
        assert_eq!(with_biome.len(), lines.len() + 1);
        assert_eq!(
            with_biome.last().map(String::as_str),
            Some("Biome: ns:biome")
        );
        // Under the ground, the cave's own line comes after it.
        if let Some(server) = &mut status.server {
            server.cave_biome = Some("ns:cave".to_owned());
        }
        let in_a_cave = status_lines(&status);
        assert_eq!(
            in_a_cave.strip_prefix(with_biome.as_slice()),
            Some(["Cave biome: ns:cave".to_owned()].as_slice())
        );
    }

    #[test]
    fn server_lines_show_the_slowest_tick_and_the_counters() {
        use crate::debug::server_metrics::ServerTickTimes;
        use std::time::Duration;

        let ms = Duration::from_micros;
        let server = ServerMetricsSample {
            tick: 300,
            slowest: ServerTickTimes {
                total: ms(12_340),
                period: ms(33_333),
                receive: ms(100),
                simulation: ms(1_200),
                update: ms(10_000),
                send: ms(1_040),
                fixed_steps: 1,
            },
            ticks: 2,
            slow_ticks: 3,
            clients: 1,
            chunks_loaded: 1773,
            chunks_generating: 12,
            chunks_generated: 4000,
            chunks_read: 250,
            chunks_in_flight: 64,
            ..ServerMetricsSample::default()
        };
        assert_eq!(
            server_lines(&server),
            [
                "Server tick: 12.3 ms (slowest of 2)  recv 0.1  sim 1.2  update 10.0  send 1.0  steps 1  slow 3",
                "Server chunks: 1773 loaded, 12 generating, 4000 generated, 250 read, 64 in flight  Clients: 1",
            ]
        );
        let one = ServerMetricsSample { ticks: 1, ..server };
        assert!(server_lines(&one)[0].starts_with("Server tick: 12.3 ms  recv"));
    }

    #[test]
    fn overlay_and_help_actions_toggle_the_panel() {
        let mut app = App::new();
        app.add_message::<DebugAction>()
            .init_resource::<OverlayState>()
            .init_resource::<DebugSettings>()
            .add_systems(Startup, spawn_panel)
            .add_systems(Update, toggle);
        app.update();
        let visibility = |app: &mut App| {
            *app.world_mut()
                .query_filtered::<&Visibility, With<OverlayPanel>>()
                .single(app.world())
                .unwrap()
        };
        assert_eq!(visibility(&mut app), Visibility::Hidden);

        for (action, expected) in [
            (DebugAction::Overlay, Visibility::Inherited),
            (DebugAction::Overlay, Visibility::Hidden),
            // Help opens the overlay with it.
            (DebugAction::Help, Visibility::Inherited),
        ] {
            app.world_mut().write_message(action);
            app.update();
            assert_eq!(visibility(&mut app), expected);
        }
        let state = app.world().resource::<OverlayState>();
        assert!(state.shown && state.help);
    }
}
