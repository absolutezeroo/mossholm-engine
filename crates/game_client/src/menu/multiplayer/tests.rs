//! The Multiplayer screen headless. Tests build without the `dev` feature: a Join without a
//! code says it needs one and starts nothing; a Join with a code asks a real token service
//! (`game_server`'s, on loopback) and connects with its token.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use game_server::{TokenLimits, TokenListener, TokenService, TokenServiceConfig};

use super::super::title::tests::{button, menu_app, press, screen, texts};
use super::*;
use crate::ui::test_support::{add_layout, bounds};

const CODE: u32 = 314_159;

fn multiplayer_app(device_folder: Option<PathBuf>) -> App {
    let mut app = menu_app(true, None);
    open(&mut app, device_folder);
    app
}

/// From the title to the Multiplayer screen.
fn open(app: &mut App, device_folder: Option<PathBuf>) {
    app.insert_resource(JoinDefaults {
        address: "127.0.0.1:5000".parse().unwrap(),
        client_id: None,
        device_folder,
        discovery_port: 0,
    });
    press(app, "multiplayer");
    app.update();
    assert_eq!(screen(app), MenuScreen::Multiplayer);
}

/// A fresh folder under the system temp folder, removed first.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn service() -> TokenService {
    let listener = TokenListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let udp_address = listener.address();
    TokenService::start(
        listener,
        TokenServiceConfig {
            udp_address,
            key: [6; 32],
            protocol_id: game_net::PROTOCOL_ID,
            access_code: CODE,
            limits: TokenLimits::default(),
        },
    )
    .unwrap()
}

fn type_in(app: &mut App, name: &str, text: &str) {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &UiField)>()
        .iter(world)
        .find(|(_, field)| field.name == name)
        .map(|(entity, _)| entity)
        .unwrap_or_else(|| panic!("no field `{name}`"));
    world
        .get_mut::<EditableText>(entity)
        .unwrap()
        .editor
        .set_text(text);
}

/// Activates the button `name` as a click would, without running a frame: the observer's
/// commands are applied by the flush, before any system could read the task's answer.
fn activate(app: &mut App, name: &str) {
    let entity = button(app, name).unwrap_or_else(|| panic!("no button `{name}`"));
    let world = app.world_mut();
    world.trigger(bevy::ui_widgets::Activate { entity });
    world.flush();
}

fn app_state(app: &App) -> AppState {
    *app.world().resource::<State<AppState>>().get()
}

/// Updates until the LAN host answered (no request pending), within a few seconds.
fn until_answered(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.world().contains_resource::<PendingInvitation>() {
        assert!(Instant::now() < deadline, "the host never answered");
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    app.update();
}

#[test]
fn addresses_are_an_ip_and_a_port() {
    let parsed = |text: &str| parse_address(text).ok();
    assert_eq!(
        parsed(" 192.168.1.20:5000 "),
        Some(SocketAddr::from(([192, 168, 1, 20], 5000)))
    );
    assert_eq!(parsed("[::1]:5000"), "[::1]:5000".parse().ok());
    assert_eq!(
        parsed("localhost:5000"),
        Some(SocketAddr::from(([127, 0, 0, 1], 5000)))
    );
    for invalid in [
        "",
        "192.168.1.20",
        "server.example:5000",
        "localhost:99999",
        "1.2.3.4:",
    ] {
        assert!(parse_address(invalid).is_err(), "{invalid:?}");
    }
}

#[test]
fn codes_are_empty_or_six_digits() {
    assert_eq!(parse_code(""), Ok(None));
    assert_eq!(parse_code(" 004321 "), Ok(Some(4_321)));
    assert_eq!(parse_code("999999"), Ok(Some(999_999)));
    for invalid in ["12345", "1234567", "12a456", "-12345"] {
        assert!(parse_code(invalid).is_err(), "{invalid:?}");
    }
}

/// Without `dev` and without a code, Join asks for a code and starts nothing; the address is
/// prefilled from `client.ron`.
#[test]
fn without_a_dev_build_a_join_without_code_asks_for_one() {
    let mut app = multiplayer_app(None);
    let world = app.world_mut();
    let typed: Vec<String> = world
        .query::<(&UiField, &EditableText)>()
        .iter(world)
        .filter(|(field, _)| field.name == "server-address")
        .map(|(_, text)| text.value().to_string())
        .collect();
    assert_eq!(typed, ["127.0.0.1:5000"], "prefilled from client.ron");
    press(&mut app, "join");
    app.update();
    assert_eq!(app_state(&app), AppState::Title);
    assert!(!app.world().contains_resource::<ServerConnection>());
    assert!(texts(&mut app).iter().any(|t| t.contains("access code")));
}

/// The address and code a host shows get a token from its service (this device's
/// id made in the data folder), and the session starts with it over UDP.
#[test]
fn a_join_with_the_hosts_code_connects_with_its_token() {
    let service = service();
    let folder = temp_dir("join_with_code");
    let mut app = multiplayer_app(Some(folder.clone()));
    type_in(&mut app, "server-address", &service.address().to_string());
    type_in(&mut app, "access-code", &format!("{CODE:06}"));
    activate(&mut app, "join");
    assert!(app.world().contains_resource::<PendingInvitation>());
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t.contains("Asking the host"))
    );
    until_answered(&mut app);
    assert_eq!(app_state(&app), AppState::Session);
    let connection = app.world().resource::<ServerConnection>();
    assert!(matches!(connection.auth, Authentication::Token(_)));
    assert!(
        matches!(connection.transport, Transport::Udp(address) if address == service.address())
    );
    assert!(folder.join(crate::net::invitation::DEVICE_FILE).is_file());
    let _ = std::fs::remove_dir_all(&folder);
}

/// A wrong code is said as the host said it, starts nothing, and Join works again.
#[test]
fn a_wrong_code_says_so_and_join_works_again() {
    let service = service();
    let folder = temp_dir("join_wrong_code");
    let mut app = multiplayer_app(Some(folder.clone()));
    type_in(&mut app, "server-address", &service.address().to_string());
    type_in(&mut app, "access-code", "000001");
    press(&mut app, "join");
    until_answered(&mut app);
    assert_eq!(app_state(&app), AppState::Title);
    assert!(!app.world().contains_resource::<ServerConnection>());
    assert!(texts(&mut app).iter().any(|t| t == "wrong access code"));
    type_in(&mut app, "access-code", &format!("{CODE:06}"));
    press(&mut app, "join");
    until_answered(&mut app);
    assert_eq!(app_state(&app), AppState::Session);
    let _ = std::fs::remove_dir_all(&folder);
}

/// A malformed code is refused before any request.
#[test]
fn a_malformed_code_is_refused_before_asking() {
    let mut app = multiplayer_app(Some(temp_dir("join_malformed")));
    type_in(&mut app, "access-code", "123");
    press(&mut app, "join");
    app.update();
    assert!(!app.world().contains_resource::<PendingInvitation>());
    assert!(texts(&mut app).iter().any(|t| t.contains("six digits")));
}

#[test]
fn back_returns_to_the_main_screen() {
    let mut app = multiplayer_app(None);
    assert!(button(&mut app, "join").is_some());
    press(&mut app, "back");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Main);
}

/// A host that accepts and never answers, until the sender is dropped: it then hangs up. The
/// receiver hears when it accepted.
fn silent_host() -> (
    SocketAddr,
    std::sync::mpsc::Receiver<()>,
    std::sync::mpsc::Sender<()>,
) {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let (accepted, asked) = std::sync::mpsc::channel();
    let (hang_up, held) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if let Ok((_stream, _)) = listener.accept() {
            let _ = accepted.send(());
            let _ = held.recv();
        }
    });
    (address, asked, hang_up)
}

/// Leaving the screen while a host is asked gives the request up (its
/// late answer starts nothing), and a request still running blocks a second one, whatever the
/// visit, so Join, Back, Join... never piles blocking requests up on the `IoTaskPool`. Failed
/// without `forget_invitation` (the late answer entered a session from the main screen) and
/// without the in-flight flag.
#[test]
fn leaving_while_asking_starts_nothing_and_one_request_runs_at_a_time() {
    let folder = temp_dir("join_leave_asking");
    let mut app = multiplayer_app(Some(folder.clone()));
    app.insert_resource(ConnectionSettings {
        // Never reached: the host ends the request, when the test says.
        invitation_timeout_ms: 60_000,
        ..ConnectionSettings::default()
    });
    let (host, asked, hang_up) = silent_host();
    type_in(&mut app, "server-address", &host.to_string());
    type_in(&mut app, "access-code", &format!("{CODE:06}"));
    activate(&mut app, "join");
    assert!(app.world().contains_resource::<PendingInvitation>());
    // Left only once the request runs: given up before its task started, it is cancelled, and
    // the next one rightly does not wait (seen on a busy CI machine).
    asked
        .recv_timeout(Duration::from_secs(60))
        .expect("the host is asked");
    press(&mut app, "back");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Main);
    assert!(!app.world().contains_resource::<PendingInvitation>());

    // Back on the screen while the first request still runs: a second one waits.
    press(&mut app, "multiplayer");
    app.update();
    type_in(&mut app, "access-code", &format!("{CODE:06}"));
    activate(&mut app, "join");
    assert!(!app.world().contains_resource::<PendingInvitation>());
    assert!(texts(&mut app).iter().any(|t| t.contains("Still waiting")));

    // Once it ended, nothing happened and Join works again.
    drop(hang_up);
    let deadline = Instant::now() + Duration::from_secs(60);
    while app
        .world()
        .resource::<InvitationInFlight>()
        .0
        .load(Ordering::Acquire)
    {
        assert!(Instant::now() < deadline, "the first request never ended");
        app.update();
        std::thread::sleep(Duration::from_millis(10));
    }
    app.update();
    assert_eq!(app_state(&app), AppState::Title);
    assert!(!app.world().contains_resource::<ServerConnection>());
    activate(&mut app, "join");
    assert!(app.world().contains_resource::<PendingInvitation>());
    let _ = std::fs::remove_dir_all(&folder);
}

/// A world announced to the screen's discovery socket is listed; picking it fills
/// the address and moves the keyboard to the code. Leaving the screen closes the socket.
#[test]
fn a_world_heard_on_the_lan_is_listed_and_picking_it_fills_the_address() {
    use bevy::input_focus::InputFocus;
    use game_protocol::{LanAnnouncement, encode_announcement};

    let mut app = multiplayer_app(None);
    app.init_resource::<InputFocus>();
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t.contains("Looking for worlds"))
    );
    let port = app
        .world()
        .resource::<crate::net::discovery::LanWorlds>()
        .port()
        .unwrap();
    let sender = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let announcement = encode_announcement(&LanAnnouncement::new(51_234, "Cozy")).unwrap();
    sender
        .send_to(&announcement, (Ipv4Addr::LOCALHOST, port))
        .unwrap();
    let host = SocketAddr::from((Ipv4Addr::LOCALHOST, 51_234));
    let name = format!("lan-world:{host}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while button(&mut app, &name).is_none() {
        assert!(Instant::now() < deadline, "the world was never listed");
        app.update();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t == &format!("{host}  Cozy"))
    );
    activate(&mut app, &name);
    let world = app.world_mut();
    let fields: Vec<(String, Entity, String)> = world
        .query::<(Entity, &UiField, &EditableText)>()
        .iter(world)
        .map(|(entity, field, text)| (field.name.to_owned(), entity, text.value().to_string()))
        .collect();
    let address = fields
        .iter()
        .find(|(name, ..)| name == "server-address")
        .unwrap();
    assert_eq!(address.2, host.to_string());
    let code = fields
        .iter()
        .find(|(name, ..)| name == "access-code")
        .unwrap();
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(code.1));

    press(&mut app, "back");
    app.update();
    assert!(
        !app.world()
            .contains_resource::<crate::net::discovery::LanWorlds>()
    );
}

/// A click focuses the field it lands on (see `create::tests::clicking_a_field_focuses_it`).
#[test]
fn clicking_a_field_focuses_it() {
    use bevy::input_focus::pointer_focus::PointerFocusPlugin;
    use bevy::input_focus::{AcquireFocus, InputFocus};
    use bevy::window::{PrimaryWindow, Window};

    let mut app = multiplayer_app(None);
    app.add_plugins(PointerFocusPlugin);
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    for name in ["server-address", "access-code"] {
        let target = {
            let world = app.world_mut();
            world
                .query::<(Entity, &UiField)>()
                .iter(world)
                .find(|(_, field)| field.name == name)
                .map(|(entity, _)| entity)
                .unwrap()
        };
        app.world_mut().trigger(AcquireFocus {
            focused_entity: target,
            window,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(target),
            "{name}"
        );
    }
}

/// As many worlds as the network can announce: Join and Back stay on screen, whole.
#[test]
fn the_buttons_stay_on_screen_under_a_long_list() {
    use game_protocol::{LanAnnouncement, encode_announcement};

    let mut app = menu_app(true, None);
    add_layout(&mut app, UVec2::new(1280, 720));
    open(&mut app, None);
    let mut worlds = LanWorlds::default();
    for host in 0..crate::net::discovery::MAX_WORLDS {
        let source = SocketAddr::from(([192, 168, 1, u8::try_from(host).unwrap()], 40_000));
        let announcement = encode_announcement(&LanAnnouncement::new(5_000, "Cozy")).unwrap();
        // Heard long ahead of the app's clock: none expires during the test.
        assert!(worlds.hear(&announcement, source, Duration::from_secs(3_600)));
    }
    app.insert_resource(worlds);
    app.update();
    assert!(button(&mut app, "lan-world:192.168.1.31:5000").is_some());
    let (join, back) = (
        button(&mut app, "join").unwrap(),
        button(&mut app, "back").unwrap(),
    );
    let (join, back) = (bounds(&app, join), bounds(&app, back));
    assert!(join.min.y >= 0.0 && join.max.y <= back.min.y, "{join:?}");
    assert!(back.max.y <= 720.0, "{back:?}");
}

/// The shipped screen in every window, a world heard on the network in its list.
#[test]
fn everything_of_the_shipped_screen_can_be_used() {
    use game_protocol::{LanAnnouncement, encode_announcement};

    use crate::ui::test_support::{
        WINDOWS, add_layout, add_layout_of_menus, assert_reachable, show_in, wear_shipped,
    };

    let mut app = menu_app(true, None);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    open(&mut app, None);
    let mut worlds = LanWorlds::default();
    let source = SocketAddr::from(([192, 168, 1, 7], 40_000));
    let announcement =
        encode_announcement(&LanAnnouncement::new(5_000, "A world of a long name")).unwrap();
    assert!(worlds.hear(&announcement, source, Duration::from_secs(3_600)));
    app.insert_resource(worlds);
    app.update();
    assert!(button(&mut app, "lan-world:192.168.1.7:5000").is_some());
    for size in WINDOWS {
        for factor in [0.5, 1.0, 1.5] {
            show_in(&mut app, size, factor);
            assert_reachable(&mut app, &format!("{size} at {factor}"));
        }
    }
}
