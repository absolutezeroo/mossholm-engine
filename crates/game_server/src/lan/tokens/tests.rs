//! The token service over real TCP on loopback, one test per failure mode of its design and of
//! its review (`docs/PITFALLS.md` section 1): the right code, a wrong one, the per-source and
//! overall limits, the connection budget, another version, an invalid device, hostile frames,
//! a silent client and a client sending a byte at a time, the stop, the exposure check.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use game_protocol::{
    DeviceId, MAX_REPLY_LEN, TokenRefusal, TokenReply, TokenRequest, decode_reply, encode_request,
};
use lightyear::netcode::ConnectToken;

use super::*;

const CODE: u32 = 424_242;
const DEVICE: DeviceId = DeviceId([3; 16]);

fn service(limits: TokenLimits) -> TokenService {
    let listener = TokenListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let udp_address = listener.address();
    TokenService::start(
        listener,
        TokenServiceConfig {
            udp_address,
            key: [9; 32],
            protocol_id: 7,
            access_code: CODE,
            limits,
        },
    )
    .unwrap()
}

/// Sends `request`'s frame and reads the reply, `None` when the service closed without one.
fn ask(service: &TokenService, request: &TokenRequest) -> Option<TokenReply> {
    send_raw(service, &encode_request(request).unwrap())
}

/// One write of the whole frame (two writes could meet a reset between them); any error of the
/// connection is "no reply".
fn send_raw(service: &TokenService, payload: &[u8]) -> Option<TokenReply> {
    let mut stream = TcpStream::connect(service.address()).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut frame = u16::try_from(payload.len()).unwrap().to_be_bytes().to_vec();
    frame.extend_from_slice(payload);
    stream.write_all(&frame).ok()?;
    read_reply(&mut stream)
}

fn read_reply(stream: &mut TcpStream) -> Option<TokenReply> {
    let mut length = [0; 2];
    stream.read_exact(&mut length).ok()?;
    let length = usize::from(u16::from_be_bytes(length));
    assert!(length <= MAX_REPLY_LEN);
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).ok()?;
    Some(decode_reply(&bytes).unwrap())
}

fn is_token(reply: Option<TokenReply>) -> bool {
    matches!(reply, Some(TokenReply::Token(_)))
}

/// A thread that connects, announces the longest frame and sends one byte every `every`, for
/// `during`, then gives up.
fn trickle(address: SocketAddr, every: Duration, during: Duration) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let Ok(mut stream) = TcpStream::connect(address) else {
            return;
        };
        let started = Instant::now();
        let mut bytes = vec![0, 64];
        while started.elapsed() < during {
            if stream.write_all(&bytes).is_err() {
                return;
            }
            bytes = vec![0];
            std::thread::sleep(every);
        }
    })
}

#[test]
fn the_right_code_gets_a_token_that_expires_after_its_lifetime() {
    let service = service(TokenLimits::default());
    let Some(TokenReply::Token(token)) = ask(&service, &TokenRequest::new(CODE, DEVICE)) else {
        panic!("no token");
    };
    let token = ConnectToken::try_from_bytes(token.as_bytes()).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let lifetime = u64::from(DEFAULT_LAN_TOKEN_LIFETIME_SECS);
    let expires_in = token.expire_timestamp().saturating_sub(now);
    assert!(
        (lifetime - 2..=lifetime).contains(&expires_in),
        "{expires_in}"
    );
}

#[test]
fn a_wrong_code_is_refused_and_a_source_is_limited_per_minute() {
    let service = service(TokenLimits {
        attempts_per_source: 3,
        failures_overall: 60,
        ..TokenLimits::default()
    });
    for wrong in [CODE + 1, CODE + 2] {
        assert_eq!(
            ask(&service, &TokenRequest::new(wrong, DEVICE)),
            Some(TokenReply::Refused(TokenRefusal::WrongCode))
        );
    }
    assert!(is_token(ask(&service, &TokenRequest::new(CODE, DEVICE))));
    // The source's fourth request in the minute: refused, even with the right code.
    assert_eq!(
        ask(&service, &TokenRequest::new(CODE, DEVICE)),
        Some(TokenReply::Refused(TokenRefusal::TooManyAttempts))
    );
    assert_eq!(service.lockouts(), 0);
}

/// Wrong codes from everyone together stop every request until the minute passes, and an
/// undecodable request is a wrong code: a guesser gains nothing by sending garbage.
#[test]
fn wrong_codes_and_garbage_from_everyone_are_limited_together() {
    let service = service(TokenLimits {
        attempts_per_source: 60,
        failures_overall: 2,
        ..TokenLimits::default()
    });
    assert_eq!(
        ask(&service, &TokenRequest::new(1, DEVICE)),
        Some(TokenReply::Refused(TokenRefusal::WrongCode))
    );
    assert_eq!(
        send_raw(&service, b"GET / HTTP/1.1"),
        Some(TokenReply::Refused(TokenRefusal::WrongCode))
    );
    assert_eq!(
        ask(&service, &TokenRequest::new(CODE, DEVICE)),
        Some(TokenReply::Refused(TokenRefusal::TooManyAttempts))
    );
    assert_eq!(service.lockouts(), 1);
}

/// Connections are counted when accepted, before anything is read: past the budget a source
/// is closed unread, whatever it would send.
#[test]
fn a_source_past_its_connection_budget_is_closed_unread() {
    let service = service(TokenLimits {
        connections_per_source: 2,
        ..TokenLimits::default()
    });
    assert!(is_token(ask(&service, &TokenRequest::new(CODE, DEVICE))));
    // A silent connection costs its place too.
    drop(TcpStream::connect(service.address()).unwrap());
    assert_eq!(ask(&service, &TokenRequest::new(CODE, DEVICE)), None);
}

#[test]
fn another_version_and_an_invalid_device_are_refused() {
    let service = service(TokenLimits::default());
    let mut other = TokenRequest::new(CODE, DEVICE);
    other.protocol_version += 1;
    assert_eq!(
        ask(&service, &other),
        Some(TokenReply::Refused(TokenRefusal::OtherVersion))
    );
    assert_eq!(
        ask(&service, &TokenRequest::new(CODE, DeviceId([0; 16]))),
        Some(TokenReply::Refused(TokenRefusal::InvalidDevice))
    );
}

/// A later version whose request has more fields: told so, and never counted as a failed code,
/// which would lock every guest out. Failed before: "wrong code", and a lockout.
#[test]
fn a_longer_request_of_another_version_is_no_wrong_code() {
    let service = service(TokenLimits {
        attempts_per_source: 60,
        failures_overall: 2,
        ..TokenLimits::default()
    });
    let mut later = TokenRequest::new(CODE, DEVICE);
    later.protocol_version += 1;
    let mut bytes = encode_request(&later).unwrap();
    bytes.extend_from_slice(&[7; 4]);
    for _ in 0..3 {
        assert_eq!(
            send_raw(&service, &bytes),
            Some(TokenReply::Refused(TokenRefusal::OtherVersion))
        );
    }
    assert!(is_token(ask(&service, &TokenRequest::new(CODE, DEVICE))));
    assert_eq!(service.lockouts(), 0);
}

/// A frame past the request bound gets no reply and never stops the service.
#[test]
fn a_frame_too_long_gets_no_reply_and_the_next_guest_is_served() {
    let service = service(TokenLimits::default());
    assert_eq!(send_raw(&service, &[0; MAX_REQUEST_LEN + 1]), None);
    assert!(is_token(ask(&service, &TokenRequest::new(CODE, DEVICE))));
}

/// A client that connects and sends nothing is cut after the request timeout.
#[test]
fn a_silent_client_is_cut_after_the_timeout() {
    let service = service(TokenLimits {
        request_timeout: Duration::from_millis(300),
        ..TokenLimits::default()
    });
    // Ours: never the one that ends the read below.
    let patience = Duration::from_secs(60);
    let mut silent = TcpStream::connect(service.address()).unwrap();
    silent.set_read_timeout(Some(patience)).unwrap();
    let started = Instant::now();
    let mut byte = [0; 1];
    // Closed by the service: end of stream (or a reset), well before our own timeout.
    assert!(matches!(silent.read(&mut byte), Ok(0) | Err(_)));
    assert!(started.elapsed() < patience / 4, "{:?}", started.elapsed());
}

/// The deadline is the whole request's: a client sending a byte at a time, each well within
/// the timeout, is cut at the timeout, and the guest behind it is served. Failed while the
/// timeout bounded each read (the review of step LAN-2b): the trickle held the service for
/// all the time it lasted.
#[test]
fn a_client_sending_a_byte_at_a_time_is_cut_and_the_next_guest_is_served() {
    let timeout = Duration::from_millis(300);
    let service = service(TokenLimits {
        request_timeout: timeout,
        ..TokenLimits::default()
    });
    let trickler = trickle(service.address(), timeout / 3, Duration::from_secs(60));
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    assert!(is_token(ask(&service, &TokenRequest::new(CODE, DEVICE))));
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    let _ = trickler.join();
}

/// Dropping the service stops it promptly, even while a client holds a read.
#[test]
fn dropping_the_service_stops_it_promptly_even_mid_request() {
    let service = service(TokenLimits {
        request_timeout: Duration::from_secs(60),
        ..TokenLimits::default()
    });
    let address = service.address();
    let trickler = trickle(address, Duration::from_millis(100), Duration::from_secs(60));
    std::thread::sleep(Duration::from_millis(150));
    let started = Instant::now();
    drop(service);
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    let _ = trickler.join();
}

/// The listener is never bound on an address past the local network (INV-20), and the tokens
/// never name port 0.
#[test]
fn the_service_refuses_public_unspecified_and_unbound_addresses() {
    for address in ["0.0.0.0:0", "8.8.8.8:0", "[::]:0"] {
        let address: SocketAddr = address.parse().unwrap();
        assert!(
            matches!(TokenListener::bind(address), Err(LanError::Exposure(_))),
            "{address}"
        );
    }
    let listener = TokenListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let unbound = TokenService::start(
        listener,
        TokenServiceConfig {
            udp_address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            key: [9; 32],
            protocol_id: 7,
            access_code: CODE,
            limits: TokenLimits::default(),
        },
    );
    assert!(matches!(unbound, Err(LanError::UnboundAddress)));
}

#[test]
fn a_guest_never_gets_the_hosts_client_id_nor_zero() {
    for random in [0, 1, 2, 3, u64::MAX] {
        let id = guest_client_id(random);
        assert!(id != 0 && id != HOST_CLIENT_ID, "{random} -> {id}");
    }
}
