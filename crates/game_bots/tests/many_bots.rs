//! The runner (ADR 0030, step LT-6) against the real server on its own thread, in real time
//! (its own loop, `game_server::run`), over loopback UDP: every bot joins and plays, and the
//! stats rows come out in order.

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

#[path = "support/server.rs"]
mod support;

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bevy::platform::time::Instant;
use game_bots::config::{BotsConfig, CommandLine};
use game_bots::runner;
use game_server::{JoinLimits, ShutdownSettings};
use serde_json::Value;

/// The rows the runner wrote, shared with the test.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn ten_bots_on_two_threads_join_play_and_report_in_order() {
    let (address_tx, address_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = Arc::clone(&stop);
    // An `App` is not `Send`: the server is built on its own thread.
    let server = std::thread::spawn(move || {
        let (app, address) = support::server(Instant::now(), JoinLimits::default());
        address_tx.send(address).unwrap();
        game_server::run(app, &server_stop, ShutdownSettings::default())
    });
    let address = address_rx.recv().unwrap();
    let line = CommandLine {
        server: Some(address),
        bots: Some(10),
        threads: Some(2),
        seconds: Some(6),
        ..CommandLine::default()
    };
    let config = BotsConfig::load(
        Some((
            "bots.ron",
            "(mix: (idle: 1, crowd: 1, spread: 1, builder: 1))",
        )),
        &line,
    )
    .unwrap();
    let out = Shared::default();
    let report = runner::run(
        &config,
        &AtomicBool::new(false),
        Some(Box::new(out.clone())),
    );
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();

    let total = &report.total;
    assert_eq!(
        (total.started, total.joined, total.refused, total.failed),
        (10, 10, 0, 0),
        "{report:?}"
    );
    assert_eq!(report.thread_failures, 0);
    // Whether two threads keep ten bots on time depends on the build (a debug bot's update
    // costs a large share of a tick) and the machine: measured in release by the load test
    // itself (`saturated` in its rows); the rule is unit-tested in `runner::tests`.
    assert!(total.chunks_received > 0);
    assert_eq!(total.join_ms.len(), 10, "one join latency per bot");

    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    let rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let kinds: Vec<&str> = rows
        .iter()
        .map(|row| row["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.first(), Some(&"header"));
    assert_eq!(kinds.last(), Some(&"end"));
    assert!(
        kinds.iter().filter(|k| **k == "interval").count() >= 4,
        "{kinds:?}"
    );
    let end = rows.last().unwrap();
    assert_eq!(end["joined"], 10);
    assert_eq!(end["saturated"], report.saturated);
    let joins: u64 = end["join_ms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| pair[1].as_u64().unwrap())
        .sum();
    assert_eq!(joins, 10);
}

/// A bot that starts late on the ramp joins too: its app waited since it was prepared, and
/// that wait must not reach its netcode client as one jump of time (it timed out its own
/// connection request at once: in a 100-bot run, every bot started after 3 s never joined).
#[test]
fn bots_that_start_seconds_into_the_ramp_join_too() {
    let (address_tx, address_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = Arc::clone(&stop);
    let server = std::thread::spawn(move || {
        let (app, address) = support::server(Instant::now(), JoinLimits::default());
        address_tx.send(address).unwrap();
        game_server::run(app, &server_stop, ShutdownSettings::default())
    });
    let address = address_rx.recv().unwrap();
    // One bot a second: the last starts four seconds in, past netcode's connection timeout.
    let line = CommandLine {
        server: Some(address),
        bots: Some(5),
        threads: Some(1),
        seconds: Some(9),
        ..CommandLine::default()
    };
    let config = BotsConfig::load(Some(("bots.ron", "(joins_per_second: 1)")), &line).unwrap();
    let report = runner::run(&config, &AtomicBool::new(false), None);
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    let total = &report.total;
    assert_eq!((total.started, total.joined), (5, 5), "{report:?}");
}
