//! The text of the overlay, one function per line or group of lines: pure formatting of a
//! [`DebugStatus`](crate::debug::status::DebugStatus), without a system.

use bevy::prelude::*;
use game_protocol::PROTOCOL_VERSION;
use game_sim::{FlyMotion, MoveState, fly_speed_factor};
use game_voxel::{Face, SubBlockPos, raycast::RayHit};

use super::ConnectionState;
use crate::debug::free_camera;
use crate::debug::server_metrics::ServerMetricsSample;
use crate::debug::status::{
    DebugStatus, FarViewStatus, InventoryStatus, PlayerStatus, ViewDistanceStatus,
};
use crate::debug_options::chord::key_label;
use crate::debug_options::free_camera::TOGGLE;
use crate::debug_options::shown::Entry;
use crate::debug_options::{DebugAction, DebugSettings};
use crate::skies::hour::Moment;
use crate::units::{blocks_per_second, to_blocks, top_speed};

/// The overlay text for `status`, one entry per line, of the elements `is_seen` (blank lines separate the groups).
pub fn status_lines(status: &DebugStatus, is_seen: &dyn Fn(Entry) -> bool) -> Vec<String> {
    let groups = [
        frame_lines(status, is_seen),
        player_lines(status, is_seen),
        world_lines(status, is_seen),
    ];
    let mut lines = Vec::new();
    for group in groups {
        if !lines.is_empty() && !group.is_empty() {
            lines.push(String::new());
        }
        lines.extend(group);
    }
    lines
}

fn frame_lines(status: &DebugStatus, is_seen: &dyn Fn(Entry) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    if is_seen(Entry::Fps) {
        lines.push(fps_line(status.fps, status.frame_time_ms));
    }
    if let Some(renderer) = status
        .renderer
        .as_ref()
        .filter(|_| is_seen(Entry::Renderer))
    {
        lines.push(format!("Renderer: {renderer}"));
    }
    lines
}

/// The player, what it looks at and what it holds.
fn player_lines(status: &DebugStatus, is_seen: &dyn Fn(Entry) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    match &status.player {
        Some(player) => {
            let [exact, block] = position_lines(player.position);
            if is_seen(Entry::Coordinates) {
                lines.push(exact);
            }
            if is_seen(Entry::BlockAndChunk) {
                lines.push(block);
            }
            if is_seen(Entry::Velocity) {
                lines.push(velocity_line(player.velocity));
            }
            if is_seen(Entry::Movement) {
                lines.push(movement_line(&player.movement, player.flying));
            }
            if player.can_fly && is_seen(Entry::FlySpeed) {
                lines.push(fly_speed_line(player));
            }
        }
        None if is_seen(Entry::Coordinates) => lines.push("Player: none".to_owned()),
        None => {}
    }
    if let Some(yaw) = status.facing_yaw.filter(|_| is_seen(Entry::Facing)) {
        lines.push(facing_line(yaw));
    }
    if let Some(camera) = &status.free_camera
        && is_seen(Entry::Coordinates)
    {
        lines.push(free_camera::overlay_line(camera.position));
    }
    if is_seen(Entry::Target) {
        lines.push(target_line(status.target, status.target_name.as_deref()));
    }
    if is_seen(Entry::Holding) {
        lines.push(format!(
            "Block: {}",
            status.holding.as_deref().unwrap_or("none")
        ));
    }
    if is_seen(Entry::Inventory) {
        lines.extend(inventory_lines(&status.inventory));
    }
    if is_seen(Entry::Inspector) {
        // The block aimed at, the last edits.
        lines.extend(crate::debug::inspector::overlay_lines(&status.inspector));
    }
    lines
}

/// The chunks, the world here, the connection and the server.
fn world_lines(status: &DebugStatus, is_seen: &dyn Fn(Entry) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    if is_seen(Entry::Chunks) {
        lines.push(format!(
            "Chunks: {} loaded, {} meshed",
            status.chunks_loaded, status.chunks_meshed
        ));
    }
    if is_seen(Entry::ViewDistance) {
        lines.push(view_distance_line(status.view_distance));
    }
    if is_seen(Entry::FarView) {
        lines.push(far_view_line(status.far_view));
    }
    if is_seen(Entry::MeshQueue) {
        let queue = status.mesh_queue;
        lines.push(format!(
            "Mesh queue: {} waiting for neighbours, {} pending, {} in flight, {} finished",
            queue.waiting, queue.pending, queue.in_flight, queue.finished
        ));
    }
    if is_seen(Entry::Tick) {
        lines.push(format!(
            "Tick: {}  Protocol: v{PROTOCOL_VERSION}",
            status.tick
        ));
    }
    if let Some(sky) = status.sky.as_ref().filter(|_| is_seen(Entry::Hour)) {
        lines.push(hour_line(sky));
    }
    if let Some(weather) = status.weather.as_ref().filter(|_| is_seen(Entry::Weather)) {
        lines.push(format!("Weather: {weather}"));
    }
    if is_seen(Entry::Connection) {
        lines.push(connection_line(status.connection, status.rtt));
    }
    if let Some(server) = &status.server {
        if is_seen(Entry::Server) {
            lines.extend(server_lines(server));
        }
        if let Some(biome) = server.biome.as_ref().filter(|_| is_seen(Entry::Biome)) {
            lines.push(format!("Biome: {biome}"));
        }
        if let Some(biome) = (server.cave_biome.as_ref()).filter(|_| is_seen(Entry::CaveBiome)) {
            lines.push(format!("Cave biome: {biome}"));
        }
    }
    lines
}

/// The hour and the day, counted from 1 as `/time` says them, and the world's clock.
fn hour_line(sky: &Moment) -> String {
    let minutes = (f64::from(sky.hour) * 60.0) as u32;
    let day = (sky.lived / 24.0).floor() as i64 + 1;
    format!(
        "Hour: {:02}:{:02}  day {day}  (clock {})",
        minutes / 60,
        minutes % 60,
        sky.clock
    )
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

/// F3+H: the tap, each chord with what it does, then the free camera key and the fly toggle
/// (not chords).
pub fn help_lines(settings: &DebugSettings) -> Vec<String> {
    let modifier = key_label(settings.modifier);
    let tap = format!("{modifier} (tap): {}", DebugAction::Overlay.describe());
    let free_camera = format!("{}: free camera", key_label(TOGGLE));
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
        player.fly_top_speed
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
/// scaled acceleration of its body over its fly drag ([`top_speed`]).
/// Display only: the simulation's integer steps land a few units below it.
pub fn fly_top_speed(fly: &FlyMotion, level: i8) -> f64 {
    top_speed(f64::from(fly.accel) * fly_speed_scale(level), fly.momentum)
}

/// Stacks listed in the inventory's lines; the others are only counted.
const INVENTORY_LINES: usize = 12;

/// What the server last told of the inventory: its revision, then its stacks by slot.
fn inventory_lines(inventory: &InventoryStatus) -> Vec<String> {
    let Some(revision) = inventory.revision else {
        return vec!["Inventory: not told yet".to_owned()];
    };
    let mut lines = vec![format!(
        "Inventory: {} stacks (revision {revision})",
        inventory.stacks.len()
    )];
    lines.extend(inventory.stacks.iter().take(INVENTORY_LINES).map(|stack| {
        let name = stack.name.as_deref().unwrap_or("unknown");
        format!("  slot {}: {name} x{}", stack.slot, stack.count)
    }));
    let more = inventory.stacks.len().saturating_sub(INVENTORY_LINES);
    if more > 0 {
        lines.push(format!("  and {more} more"));
    }
    lines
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
