//! The overlay's lines, formatted from a status, and the panel shown and hidden by its actions.

use game_protocol::PROTOCOL_VERSION;
use game_sim::MoveState;
use game_voxel::{BlockPos, Face, SubBlockPos, raycast::RayHit};

use super::lines::*;
use super::*;
use crate::debug::server_metrics::ServerMetricsSample;
use crate::debug::status::{DebugStatus, FarViewStatus, PlayerStatus, ViewDistanceStatus};
use crate::debug_options::shown::Entry;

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
    let top = |level| fly_top_speed(&game_sim::BodyMotion::DEFAULT.fly, level);
    let player = PlayerStatus {
        position: SubBlockPos::new(0, 0, 0),
        velocity: SubBlockPos::new(0, 0, 0),
        movement: MoveState::default(),
        flying: true,
        can_fly: true,
        fly_speed: 0,
        fly_speed_requested: 0,
        max_fly_speed: 2,
        fly_top_speed: top(0),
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
        fly_top_speed: top(2),
        ..player
    };
    assert_eq!(
        fly_speed_line(&capped),
        "Fly speed: 2 / 2  x2.00  21.8 blocks/s  (requested 5)"
    );
    assert_eq!(format!("{:.1}", top(6)), "87.3");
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
fn the_help_lists_every_chord() {
    let settings = DebugSettings::default();
    let help = help_lines(&settings);
    assert_eq!(help[0], "F3 (tap): text overlay");
    assert!(help.contains(&"F3+G: chunk borders".to_owned()));
    let choose = "F3+F6: choose what is shown: lines, graphs, panels and views";
    assert!(help.contains(&choose.to_owned()));
    assert!(help.contains(&"F4: free camera".to_owned()));
    // The tap first, the free camera and the flight last.
    assert_eq!(help.len(), settings.chords.len() + 3);
    assert_eq!(
        help.last().map(String::as_str),
        Some("Space (double tap): fly, if the server allows it; wheel while flying: speed")
    );
}

fn status() -> DebugStatus {
    use crate::debug::status::MeshQueueStatus;

    DebugStatus {
        fps: Some(60.0),
        frame_time_ms: Some(16.67),
        renderer: Some("Vulkan, a card".to_owned()),
        player: None,
        facing_yaw: Some(0),
        free_camera: None,
        target: None,
        target_name: None,
        holding: None,
        inventory: crate::debug::status::InventoryStatus::default(),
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
            waiting: 9,
            pending: 1,
            in_flight: 2,
            finished: 3,
        },
        tick: 77,
        sky: Some(crate::skies::hour::Moment {
            hour: 18.51,
            lived: 61.0,
            first: 6.0,
            between: 0.0,
            clock: 9_000,
        }),
        weather: Some("a:rain".to_owned()),
        connection: ConnectionState::Connecting,
        rtt: None,
        jitter: None,
        server: None,
        inspector: crate::debug::inspector::InspectorStatus::default(),
        triangles: None,
    }
}

#[test]
fn status_lines_follow_the_overlay_layout() {
    let status = status();
    assert_eq!(
        status_lines(&status, &|_| true),
        [
            "FPS: 60 (16.67 ms)".to_owned(),
            "Renderer: Vulkan, a card".to_owned(),
            String::new(),
            "Player: none".to_owned(),
            "Facing: N (yaw 0, 0.0 deg)".to_owned(),
            "Target: none".to_owned(),
            "Block: none".to_owned(),
            "Inventory: not told yet".to_owned(),
            String::new(),
            "Chunks: 12 loaded, 5 meshed".to_owned(),
            "View distance: 12 chunks  (requested 24)".to_owned(),
            "Far view: 64 chunks  (requested 128)  40 tiles, 38 meshed, 41 meshes, 9000 vertices"
                .to_owned(),
            "Mesh queue: 9 waiting for neighbours, 1 pending, 2 in flight, 3 finished".to_owned(),
            format!("Tick: 77  Protocol: v{PROTOCOL_VERSION}"),
            "Hour: 18:30  day 3  (clock 9000)".to_owned(),
            "Weather: a:rain".to_owned(),
            "Server: connecting".to_owned(),
        ]
    );
    // Single player: the integrated server's lines, then the host's biome when known.
    let mut status = status;
    status.server = Some(ServerMetricsSample::default());
    let lines = status_lines(&status, &|_| true);
    assert!(
        lines
            .last()
            .is_some_and(|l| l.starts_with("Server chunks:"))
    );
    status.server = Some(ServerMetricsSample {
        biome: Some("ns:biome".to_owned()),
        ..ServerMetricsSample::default()
    });
    let with_biome = status_lines(&status, &|_| true);
    assert_eq!(with_biome.len(), lines.len() + 1);
    assert_eq!(
        with_biome.last().map(String::as_str),
        Some("Biome: ns:biome")
    );
    // Under the ground, the cave's own line comes after it.
    if let Some(server) = &mut status.server {
        server.cave_biome = Some("ns:cave".to_owned());
    }
    let in_a_cave = status_lines(&status, &|_| true);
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

/// A line asked for alone is alone, and a group without any leaves no blank line.
#[test]
fn only_the_lines_asked_for_are_written() {
    let only = |wanted: &[Entry]| status_lines(&status(), &|entry| wanted.contains(&entry));
    assert_eq!(only(&[]), Vec::<String>::new());
    assert_eq!(only(&[Entry::Weather]), ["Weather: a:rain"]);
    assert_eq!(
        only(&[Entry::Fps, Entry::Tick]),
        [
            "FPS: 60 (16.67 ms)".to_owned(),
            String::new(),
            format!("Tick: 77  Protocol: v{PROTOCOL_VERSION}"),
        ]
    );
}

#[test]
fn a_tap_opens_f3_and_the_help_opens_it_too() {
    let mut app = App::new();
    app.add_message::<DebugAction>()
        .init_resource::<OverlayState>()
        .add_systems(Update, toggle);
    for (action, shown, help) in [
        (DebugAction::Overlay, true, false),
        (DebugAction::Overlay, false, false),
        (DebugAction::Help, true, true),
        (DebugAction::Help, true, false),
    ] {
        app.world_mut().write_message(action);
        app.update();
        let state = app.world().resource::<OverlayState>();
        assert_eq!((state.shown, state.help), (shown, help), "{action:?}");
    }
}

/// What the player always wants is written with F3 closed; else the closed F3 writes nothing.
#[test]
fn the_text_is_there_for_what_is_seen() {
    use crate::debug_options::shown::{Shown, When};

    #[derive(Resource, Default)]
    struct HasText(bool);

    let mut app = App::new();
    app.init_resource::<OverlayState>()
        .init_resource::<Shown>()
        .init_resource::<HasText>()
        .add_systems(Update, |seen: Seen<'_>, mut has: ResMut<'_, HasText>| {
            has.0 = seen.has_text();
        });
    let has_text = |app: &mut App| {
        app.update();
        app.world().resource::<HasText>().0
    };
    assert!(!has_text(&mut app));
    app.world_mut().resource_mut::<OverlayState>().shown = true;
    assert!(has_text(&mut app));
    app.world_mut().resource_mut::<OverlayState>().shown = false;
    app.world_mut().resource_mut::<Shown>().frame_graph = When::Always;
    assert!(!has_text(&mut app), "a graph is no text");
    app.world_mut().resource_mut::<Shown>().fps = When::Always;
    assert!(has_text(&mut app));
}
