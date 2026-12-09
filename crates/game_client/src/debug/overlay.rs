//! F3 debug overlay, like Minecraft's: a text panel in the top-left corner with performance,
//! player, target and world state. Hidden by default; while hidden, only the check for its
//! [`DebugAction`]s runs. Tapping F3 toggles it, F3+H adds the list of chords, F3+C logs the
//! player position as a `/tp` command.
//!
//! Facing convention (same as Minecraft): north is -Z, east is +X, south is +Z, west is -X.
//! The camera yaw (`MoveInput` convention, 0 looks towards -Z) grows counterclockwise seen
//! from above: N, W, S, E.

use bevy::{
    camera_controller::free_camera::FreeCameraState,
    diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    prelude::*,
};
use game_protocol::PROTOCOL_VERSION;
use game_sim::{Blocks, MoveState, SimPos, SimVel, TICK_HZ, Tick, VoxelWorld};
use game_voxel::{Face, RayHit, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, Connecting, PingManager};

use super::chord::key_label;
use super::{DebugAction, DebugSettings};
use crate::debug::free_camera;
use crate::player::aim::TargetedBlock;
use crate::player::camera::OrbitCamera;
use crate::player::control::LocalPlayer;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::meshing::MeshQueue;

const FONT_SIZE: f32 = 14.0;
const BACKGROUND: Color = Color::srgba(0.0, 0.0, 0.0, 0.55);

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
                .chain(),
        );
}

fn spawn_panel(mut commands: Commands<'_, '_>) {
    commands.spawn((
        OverlayPanel,
        // Bevy's default font is a FiraMono subset: monospace, ASCII only.
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(FONT_SIZE),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(BACKGROUND),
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

/// The client entity's connection state, for [`connection_line`].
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

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it reads"
)]
fn update_text(
    diagnostics: Res<'_, DiagnosticsStore>,
    players: Query<'_, '_, (&SimPos, &SimVel, &MoveState), With<LocalPlayer>>,
    cameras: Query<'_, '_, &OrbitCamera>,
    free_cameras: Query<'_, '_, (&Transform, &FreeCameraState)>,
    targeted: Res<'_, TargetedBlock>,
    blocks: Res<'_, Blocks>,
    world: Res<'_, VoxelWorld>,
    chunk_entities: Res<'_, ChunkEntities>,
    queue: Res<'_, MeshQueue>,
    tick: Res<'_, Tick>,
    connections: ConnectionQuery<'_, '_>,
    (state, settings): (Res<'_, OverlayState>, Res<'_, DebugSettings>),
    mut panels: Query<'_, '_, &mut Text, With<OverlayPanel>>,
) {
    let smoothed = |path| diagnostics.get(path).and_then(|d| d.smoothed());
    let mut lines = vec![
        fps_line(
            smoothed(&FrameTimeDiagnosticsPlugin::FPS),
            smoothed(&FrameTimeDiagnosticsPlugin::FRAME_TIME),
        ),
        String::new(),
    ];

    match players.single() {
        Ok((pos, vel, movement)) => {
            lines.extend(position_lines(pos.0));
            lines.push(velocity_line(vel.0));
            lines.push(movement_line(movement));
        }
        Err(_) => lines.push("Player: none".to_owned()),
    }
    if let Ok(orbit) = cameras.single() {
        lines.push(facing_line(orbit.move_yaw()));
    }
    if let Some((camera, _)) = free_cameras.iter().find(|(_, state)| state.enabled) {
        lines.push(free_camera::overlay_line(camera.translation));
    }

    let name = targeted
        .0
        .and_then(|hit| world.block(hit.block))
        .and_then(|id| blocks.name(id));
    lines.push(target_line(targeted.0, name));
    lines.push(String::new());

    let (pending, in_flight, finished) = queue.counts();
    // ponytail: walks every loaded chunk each frame; fine at debug time, keep a count in
    // `VoxelWorld` if chunk streaming makes the world large.
    lines.push(format!(
        "Chunks: {} loaded, {} meshed",
        world.chunk_positions().count(),
        chunk_entities.len()
    ));
    lines.push(format!(
        "Mesh queue: {pending} pending, {in_flight} in flight, {finished} finished"
    ));
    lines.push(format!("Tick: {}  Protocol: v{PROTOCOL_VERSION}", tick.0));
    lines.push(match connections.single() {
        Ok((true, _, ping)) => {
            connection_line(ConnectionState::Connected, ping.map(PingManager::rtt))
        }
        Ok((false, true, _)) => connection_line(ConnectionState::Connecting, None),
        _ => connection_line(ConnectionState::Disconnected, None),
    });
    if state.help {
        lines.push(String::new());
        lines.extend(help_lines(&settings));
    }

    let text = lines.join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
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
    let fly = "Space (double tap): fly, if the server allows it".to_owned();
    std::iter::once(tap)
        .chain(
            settings.chords.iter().map(|&(key, action)| {
                format!("{modifier}+{}: {}", key_label(key), action.describe())
            }),
        )
        .chain([free_camera, fly])
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Disconnected,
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

/// Fixed-point coordinate (1/4096 block) to blocks.
pub fn to_blocks(units: i32) -> f64 {
    f64::from(units) / f64::from(SUB_BLOCK_UNITS)
}

/// Velocity in 1/4096 block per tick to blocks per second.
pub fn blocks_per_second(units_per_tick: i32) -> f64 {
    to_blocks(units_per_tick) * f64::from(TICK_HZ)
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

/// Ends with `FLY` while the last simulated tick flew (ADR 0026).
pub fn movement_line(movement: &MoveState) -> String {
    format!(
        "On ground: {}  Coyote: {}  Jump buffer: {}{}",
        if movement.on_ground { "yes" } else { "no" },
        movement.coyote_ticks,
        movement.jump_buffer_ticks,
        if movement.flying() { "  FLY" } else { "" }
    )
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
    use game_protocol::MoveInput;
    use game_voxel::BlockPos;

    use super::*;

    #[test]
    fn fixed_point_to_blocks_handles_negatives() {
        assert_eq!(to_blocks(4096), 1.0);
        assert_eq!(to_blocks(-2048), -0.5);
        assert_eq!(to_blocks(-1), -1.0 / 4096.0);
    }

    #[test]
    fn velocity_is_converted_to_blocks_per_second() {
        // 4096/30 units per tick = 1 block per second at 30 Hz.
        assert_eq!(blocks_per_second(4096), 30.0);
        assert_eq!(blocks_per_second(-2048), -15.0);
    }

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
            movement_line(&MoveState {
                on_ground: true,
                coyote_ticks: 3,
                ..MoveState::default()
            }),
            "On ground: yes  Coyote: 3  Jump buffer: 0"
        );
        assert_eq!(
            movement_line(&MoveState {
                prev_buttons: MoveInput::FLY,
                ..MoveState::default()
            }),
            "On ground: no  Coyote: 0  Jump buffer: 0  FLY"
        );
        assert_eq!(facing_line(16_384), "Facing: W (yaw 16384, 90.0 deg)");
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
        };
        assert_eq!(
            target_line(Some(hit), Some("core:grass")),
            "Target: 3 64 -7  Face: up (+Y)  core:grass"
        );
        let inside = RayHit { face: None, ..hit };
        assert_eq!(
            target_line(Some(inside), None),
            "Target: 3 64 -7  Face: inside  ?"
        );
        assert_eq!(target_line(None, None), "Target: none");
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
        assert!(help.contains(&"F3+G: chunk borders".to_owned()));
        assert!(help.contains(&"F4: free camera".to_owned()));
        assert_eq!(
            help.last().map(String::as_str),
            Some("Space (double tap): fly, if the server allows it")
        );
    }

    #[test]
    fn overlay_and_help_actions_toggle_the_panel() {
        let mut app = App::new();
        app.add_message::<DebugAction>()
            .init_resource::<OverlayState>()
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
