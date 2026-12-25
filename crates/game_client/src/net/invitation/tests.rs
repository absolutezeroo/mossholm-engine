//! The guest's side of an invitation: the device id made once and kept, a damaged id file
//! refused (never replaced), and token requests against the real token service of
//! `game_server` and against hosts that answer badly or not at all.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use game_server::{TokenLimits, TokenListener, TokenService, TokenServiceConfig};

use super::*;

const CODE: u32 = 7_654;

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
            key: [4; 32],
            protocol_id: game_net::PROTOCOL_ID,
            access_code: CODE,
            limits: TokenLimits::default(),
        },
    )
    .unwrap()
}

/// A host on loopback that answers each connection with `answer` (after reading what it can).
fn fake_host(answer: Vec<u8>) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0; 64];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(&answer);
            // Held open past any wait of the guest, which must not need the end of the stream.
            std::thread::sleep(HELD);
        }
    });
    address
}

const DEVICE: DeviceId = DeviceId([8; 16]);
const TIMEOUT: Duration = Duration::from_secs(3);
/// How long the bad hosts hold a connection: the guest that waited for them would take as long, so
/// one that gives up is told from it whatever the machine's speed ([`SOON`]).
const HELD: Duration = Duration::from_secs(60);
/// Far past any timeout asked for here, far under [`HELD`].
const SOON: Duration = Duration::from_secs(15);

#[test]
fn the_device_id_is_made_once_and_kept() {
    let dir = temp_dir("device_once");
    let first = device_id(&dir).unwrap();
    assert_ne!(first.0, [0; 16]);
    assert_eq!(
        device_id(&dir).unwrap().0,
        first.0,
        "read back, not made again"
    );
    let text = std::fs::read_to_string(dir.join(DEVICE_FILE)).unwrap();
    assert_eq!(text.len(), 32);
    assert!(text.chars().all(|c| c.is_ascii_hexdigit()));
    let others: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert_eq!(others.len(), 1, "no temporary file left");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A damaged file is an error, never replaced: the guest's players in other worlds hang on it.
#[test]
fn a_damaged_device_file_is_refused_and_kept() {
    let dir = temp_dir("device_damaged");
    std::fs::create_dir_all(&dir).unwrap();
    for damaged in [
        "",
        "xyz",
        &"0".repeat(32),
        &"g".repeat(32),
        &"ab".repeat(17),
    ] {
        std::fs::write(dir.join(DEVICE_FILE), damaged).unwrap();
        assert!(
            matches!(device_id(&dir), Err(InvitationError::Device(_))),
            "{damaged:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(DEVICE_FILE)).unwrap(),
            damaged
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_right_code_gets_a_token_and_a_wrong_one_says_so() {
    let service = service();
    assert!(request_token(service.address(), CODE, DEVICE, TIMEOUT).is_ok());
    let refused = request_token(service.address(), CODE + 1, DEVICE, TIMEOUT).err();
    assert!(
        matches!(
            refused,
            Some(InvitationError::Refused(TokenRefusal::WrongCode))
        ),
        "{refused:?}"
    );
    assert_eq!(
        refused
            .map(|error| error.said().word(&crate::texts::Texts::default()))
            .as_deref(),
        Some("wrong access code"),
        "shown as is on the screen"
    );
}

#[test]
fn nobody_listening_is_unreachable() {
    let address = {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.local_addr().unwrap()
    };
    assert!(matches!(
        request_token(address, CODE, DEVICE, TIMEOUT),
        Err(InvitationError::Unreachable(_) | InvitationError::Timeout)
    ));
}

/// What a host on the LAN answers is bounded and decoded strictly: another game's bytes, a
/// length past the bound or a cut answer are `Invalid`; a silent host is a `Timeout` within
/// the timeout, never a hang.
#[test]
fn bad_hosts_are_invalid_or_time_out() {
    for answer in [
        b"HTTP/1.1 200 OK\r\n\r\n".to_vec(),
        vec![0xff, 0xff, 0],
        vec![0, 10, 1, 2],
    ] {
        let host = fake_host(answer.clone());
        assert!(
            matches!(
                request_token(host, CODE, DEVICE, TIMEOUT),
                Err(InvitationError::Invalid | InvitationError::Timeout)
            ),
            "{answer:?}"
        );
    }
    let silent = fake_host(Vec::new());
    let started = Instant::now();
    let timeout = Duration::from_millis(400);
    assert!(matches!(
        request_token(silent, CODE, DEVICE, timeout),
        Err(InvitationError::Timeout)
    ));
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
}

/// A token lightyear builds, as bytes.
fn token_bytes(addresses: &[SocketAddr], expire_seconds: i32, timeout_seconds: i32) -> Vec<u8> {
    ConnectToken::build(addresses, 7, 9, [3; 32])
        .expire_seconds(expire_seconds)
        .timeout_seconds(timeout_seconds)
        .generate()
        .unwrap()
        .try_into_bytes()
        .unwrap()
        .to_vec()
}

/// The token check reads lightyear's own layout (a lightyear upgrade that moves a field fails
/// here), and refuses a token that would send the guest elsewhere than it typed, live too long
/// or never time out (review of step LAN-2c).
#[test]
fn the_token_check_reads_lightyears_layout() {
    let v4 = SocketAddr::from(([192, 168, 1, 20], 51_234));
    let v6: SocketAddr = "[fd00::7]:51234".parse().unwrap();
    for address in [v4, v6] {
        assert!(check_token(&token_bytes(&[address], 30, 15), address).is_ok());
    }
    let elsewhere = SocketAddr::from(([8, 8, 8, 8], 51_234));
    let other_port = SocketAddr::from(([192, 168, 1, 20], 51_235));
    for (bytes, why) in [
        (token_bytes(&[elsewhere], 30, 15), "another address"),
        (token_bytes(&[other_port], 30, 15), "another port"),
        (token_bytes(&[v4, elsewhere], 30, 15), "two addresses"),
        (token_bytes(&[v4], 3_600, 15), "an hour long"),
        (token_bytes(&[v4], 30, -1), "no timeout"),
        (token_bytes(&[v4], 30, 0), "a zero timeout"),
        (token_bytes(&[v4], 30, 3_600), "an hour's timeout"),
        (vec![0; 100], "cut"),
    ] {
        assert!(
            matches!(check_token(&bytes, v4), Err(InvitationError::Invalid)),
            "{why}"
        );
    }
}

/// The deadline is the whole answer's: a host sending a byte at a time, each well within the
/// timeout, is given up at the timeout. A length past the bound is refused before any wait.
#[test]
fn a_slow_or_oversized_answer_is_given_up_at_once_or_at_the_deadline() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let trickling = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0; 64];
            let _ = stream.read(&mut request);
            // A valid length, then a byte every 100 ms.
            let _ = stream.write_all(&[0, 200]);
            let started = Instant::now();
            while started.elapsed() < HELD && stream.write_all(&[0]).is_ok() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
    let started = Instant::now();
    assert!(matches!(
        request_token(trickling, CODE, DEVICE, Duration::from_millis(400)),
        Err(InvitationError::Timeout)
    ));
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());

    let oversized = fake_host(vec![0xff, 0xff]);
    let started = Instant::now();
    assert!(matches!(
        request_token(oversized, CODE, DEVICE, HELD),
        Err(InvitationError::Invalid)
    ));
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
}
