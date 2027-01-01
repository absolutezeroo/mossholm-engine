//! The queue on outputs that block, fail or are slow, through the `fmt` layer the server uses.
//! The binary itself is checked by `tests/unread_log.rs`.

use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::log::tracing::subscriber;
use bevy::log::tracing_subscriber::layer::SubscriberExt as _;
use bevy::log::tracing_subscriber::{EnvFilter, Registry, fmt};
use bevy::log::{error, info, trace, warn};

use super::repeated::{LINES, PERIOD, Repeated};
use super::{Bounded, FAILURES_FULL, Kind, LINES_FULL, LogQueue, Room, filter, panic_text};

/// Long enough for any machine; a test that reaches it fails instead of hanging.
const PATIENCE: Duration = Duration::from_secs(20);

/// Everything written, shared with the test.
#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Written {
    fn lines(&self) -> Vec<String> {
        let bytes = self.0.lock().unwrap().clone();
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn wait_for(&self, lines: usize) {
        let deadline = Instant::now() + PATIENCE;
        while self.lines().len() < lines {
            assert!(Instant::now() < deadline, "only {:?}", self.lines());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Blocks in its first write until the test drops `open`; says so on `entered`.
struct Blocked {
    entered: Sender<()>,
    gate: Receiver<()>,
    out: Written,
}

impl Blocked {
    /// The output, what tells that a write is blocked, what opens it, and what was written.
    fn new() -> (Self, Receiver<()>, Sender<()>, Written) {
        let (entered, blocked) = mpsc::channel();
        let (open, gate) = mpsc::channel();
        let out = Written::default();
        let written = out.clone();
        (Self { entered, gate, out }, blocked, open, written)
    }
}

impl Write for Blocked {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let _ = self.entered.send(());
        // Returns once the sender is dropped, and at once from then on.
        let _ = self.gate.recv();
        self.out.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs `work` with `info!` going to `queue`, on another thread: a line that waits for the
/// output fails the test instead of hanging it.
fn logging(queue: &LogQueue, work: impl FnOnce() + Send + 'static) {
    let layer = fmt::Layer::default()
        .with_ansi(false)
        .without_time()
        .with_target(false)
        .with_level(false)
        .with_writer(queue.clone());
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        subscriber::with_default(Registry::default().with(layer), work);
        let _ = done.send(());
    });
    finished
        .recv_timeout(PATIENCE)
        .expect("a log line waited for the output");
}

/// Failed before: only the UDP endpoint's lines were filtered, so a client whose input messages
/// corrected simulated ticks, or who sent pongs nobody waits for, wrote an `error` for each, and
/// netcode wrote the identity of everyone who connected.
#[test]
fn what_a_peer_makes_the_network_library_log_is_not_written_unless_asked_for() {
    let written = |configured: &str| {
        let out = Written::default();
        let queue = LogQueue::start(out.clone(), 16, Room::UNLIMITED).unwrap();
        let layer = fmt::Layer::default()
            .with_ansi(false)
            .without_time()
            .with_target(false)
            .with_level(false)
            .with_writer(queue.clone());
        let filter = EnvFilter::builder().parse_lossy(filter(configured));
        subscriber::with_default(Registry::default().with(filter).with(layer), || {
            error!(target: "lightyear_debug::input", "an input correction");
            error!(target: "lightyear_sync::ping::manager", "a pong");
            info!(target: "lightyear_udp::endpoint", "an address");
            info!(target: "lightyear_netcode::server_plugin", "an identity");
            warn!(target: "lightyear_udp::endpoint", "a failed bind");
            warn!(target: "lightyear_netcode::error", "Netcode error: ClientIdInUse(an identity)");
            error!(target: "lightyear_transport::plugin", "a packet nobody can read");
            info!(target: "game_server::session", "ours");
        });
        assert!(queue.flush(PATIENCE));
        out.lines()
    };
    // A plain level never lifts them.
    for configured in ["info", "debug", "info,game_server=debug"] {
        assert_eq!(
            written(configured),
            ["a failed bind", "a packet nobody can read", "ours"],
            "{configured}"
        );
    }
    assert_eq!(
        written("info,lightyear_debug::input=error"),
        [
            "an input correction",
            "a failed bind",
            "a packet nobody can read",
            "ours"
        ]
    );
}

/// Failed before: with `trace`, what compiles the scripts wrote gigabytes before the first tick, and the server never began.
#[test]
fn what_compiles_the_scripts_is_not_written_unless_asked_for() {
    let written = |configured: &str| {
        let out = Written::default();
        let queue = LogQueue::start(out.clone(), 16, Room::UNLIMITED).unwrap();
        let layer = fmt::Layer::default()
            .with_ansi(false)
            .without_time()
            .with_target(false)
            .with_level(false)
            .with_writer(queue.clone());
        let filter = EnvFilter::builder().parse_lossy(filter(configured));
        subscriber::with_default(Registry::default().with(filter).with(layer), || {
            trace!(target: "cranelift_codegen::egraph", "an instruction");
            trace!(target: "wasmtime_environ::compile", "a type");
            warn!(target: "wasmtime::runtime", "what went wrong");
            trace!(target: "game_server::session", "ours");
        });
        assert!(queue.flush(PATIENCE));
        out.lines()
    };
    assert_eq!(written("trace"), ["what went wrong", "ours"]);
    assert_eq!(
        written("trace,cranelift=trace"),
        ["an instruction", "what went wrong", "ours"]
    );
}

/// Failed before: a connected client that sends packets nobody can read had an `error` written for
/// each, without an end.
#[test]
fn a_line_a_peer_repeats_is_written_a_few_times_then_counted() {
    let out = Written::default();
    let queue = LogQueue::start(out.clone(), 4_096, Room::UNLIMITED).unwrap();
    logging(&queue, || {
        for packet in 0..1_000 {
            error!(target: "lightyear_transport::plugin", "packet {packet}");
            info!(target: "game_server::session", "ours {packet}");
        }
        // Another place of the same library has its own lines.
        error!(target: "lightyear_messages::receive", "another");
    });
    assert!(queue.flush(PATIENCE));
    let lines = out.lines();
    let of = |start: &str| lines.iter().filter(|line| line.starts_with(start)).count();
    assert_eq!(
        (of("packet"), of("ours"), of("another")),
        (LINES as usize, 1_000, 1)
    );
}

/// The next line written after the period says how many were left out.
#[test]
fn the_lines_left_out_are_told_once_the_period_is_over() {
    struct Seen(Repeated, Arc<Mutex<Vec<Option<u64>>>>, Instant);
    impl<S: bevy::log::tracing::Subscriber> bevy::log::tracing_subscriber::Layer<S> for Seen {
        fn on_event(
            &self,
            event: &bevy::log::tracing::Event<'_>,
            _: bevy::log::tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut seen = self.1.lock().unwrap();
            // The first `LINES + 3` lines at once, the next one a period later.
            let later = seen.len() >= LINES as usize + 3;
            let now = self.2 + if later { PERIOD } else { Duration::ZERO };
            seen.push(self.0.admit(event.metadata(), now));
        }
    }
    let answers = Arc::default();
    let layer = Seen(Repeated::default(), Arc::clone(&answers), Instant::now());
    subscriber::with_default(Registry::default().with(layer), || {
        for _ in 0..LINES + 5 {
            warn!(target: "game_server::lan", "refused");
        }
    });
    let mut expected = vec![Some(0); LINES as usize];
    expected.extend([None, None, None, Some(3), Some(0)]);
    assert_eq!(*answers.lock().unwrap(), expected);
}

#[test]
fn a_blocked_output_never_holds_the_one_who_logs_and_the_lost_lines_are_counted() {
    let (output, blocked, open, written) = Blocked::new();
    let queue = LogQueue::start(output, 4, Room::UNLIMITED).unwrap();
    logging(&queue, || info!("first"));
    // The thread holds `first`: the queue is empty, so exactly 4 of the next 10 fit.
    blocked.recv_timeout(PATIENCE).unwrap();
    logging(&queue, || {
        for line in 0..10 {
            info!("line {line}");
        }
    });
    drop(open);
    written.wait_for(5);
    logging(&queue, || info!("after"));
    assert!(queue.flush(PATIENCE));
    assert_eq!(
        written.lines(),
        [
            "first",
            "line 0",
            "line 1",
            "line 2",
            "line 3",
            "(6 log line(s) lost here: the log's output did not keep up)",
            "after",
        ]
    );
}

#[test]
fn flush_waits_for_every_line_in_order_and_reports_the_last_lost_ones() {
    let (output, blocked, open, written) = Blocked::new();
    let queue = LogQueue::start(output, 3, Room::UNLIMITED).unwrap();
    logging(&queue, || info!("first"));
    blocked.recv_timeout(PATIENCE).unwrap();
    logging(&queue, || {
        for line in 0..5 {
            info!("line {line}");
        }
    });
    // The queue is still full when the flush starts.
    let opener = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        drop(open);
    });
    assert!(queue.flush(PATIENCE));
    opener.join().unwrap();
    assert_eq!(
        written.lines(),
        [
            "first",
            "line 0",
            "line 1",
            "line 2",
            "(2 log line(s) lost here: the log's output did not keep up)",
        ]
    );
}

#[test]
fn flush_gives_up_on_a_blocked_output() {
    // Once with room in the queue (the answer never comes), once without.
    for lines in [1, 8] {
        let (output, blocked, open, _written) = Blocked::new();
        let queue = LogQueue::start(output, 4, Room::UNLIMITED).unwrap();
        logging(&queue, || info!("first"));
        blocked.recv_timeout(PATIENCE).unwrap();
        logging(&queue, move || {
            for line in 0..lines {
                info!("line {line}");
            }
        });
        let started = Instant::now();
        assert!(!queue.flush(Duration::from_millis(50)));
        assert!(started.elapsed() < PATIENCE);
        drop(open);
    }
}

#[test]
fn a_refused_write_does_not_end_the_log() {
    /// Refuses its first write, as a console being closed does.
    struct RefusesOnce(bool, Written);
    impl Write for RefusesOnce {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if std::mem::take(&mut self.0) {
                return Err(io::Error::other("refused"));
            }
            self.1.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let written = Written::default();
    let queue = LogQueue::start(RefusesOnce(true, written.clone()), 4, Room::UNLIMITED).unwrap();
    logging(&queue, || {
        info!("refused");
        info!("next");
    });
    assert!(queue.flush(PATIENCE));
    assert_eq!(written.lines(), ["next"]);
}

#[test]
fn a_panic_is_written_after_the_lines_before_it() {
    let written = Written::default();
    let queue = LogQueue::start(written.clone(), 16, Room::UNLIMITED).unwrap();
    logging(&queue, || info!("before"));
    let earlier = std::panic::take_hook();
    let hooked = queue.clone();
    std::panic::set_hook(Box::new(move |panic| {
        hooked.push(Kind::Failure, &panic_text(panic));
    }));
    let caught = std::thread::Builder::new()
        .name("the-tick".to_owned())
        .spawn(|| panic!("went wrong"))
        .unwrap()
        .join();
    std::panic::set_hook(earlier);
    assert!(caught.is_err());
    assert!(queue.flush(PATIENCE));
    let lines = written.lines();
    assert_eq!(lines[0], "before");
    assert!(
        lines[1].starts_with("thread 'the-tick' panicked at ") && lines[1].contains("tests.rs"),
        "{lines:?}"
    );
    assert_eq!(lines[2], "went wrong");
}

/// A line repeated every frame fills the log; the panic that follows it is what somebody will
/// look for in the file.
#[test]
fn a_full_log_says_so_once_and_still_takes_the_failures() {
    // The second line does not fit in 10 bytes; it fills 12 to the last one, and the third is the
    // one that says so.
    for (lines, kept) in [(10, "12345\n"), (12, "12345\n67890\n")] {
        let mut out: Vec<u8> = Vec::new();
        let room = Room {
            lines,
            failures: 13,
        };
        let mut log = Bounded::new(&mut out, room);
        for line in ["12345\n", "67890\n", "1\n", "2\n"] {
            log.write(Kind::Line, line.as_bytes()).unwrap();
        }
        for failure in ["panic 1\n", "end\n", "panic 2\n", "panic 3\n"] {
            log.write(Kind::Failure, failure.as_bytes()).unwrap();
        }
        let expected = [kept, LINES_FULL, "panic 1\nend\n", FAILURES_FULL].concat();
        assert_eq!(String::from_utf8(out).unwrap(), expected, "{lines} bytes");
    }
}
