//! The real server binary with a log that nobody reads: it must go on ticking (INV-09,
//! `src/log_writer.rs`). Its standard error is a pipe, which the operating system fills with a
//! few lines; a server that writes its log in the tick then stops at its next line. The metrics
//! file, written by a thread of its own, tells how many ticks ran.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed step fails the test (clippy.toml only covers #[test] functions)"
)]

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use game_server::env;

/// Long enough for a debug build on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(90);

/// More than a pipe holds: 4 KiB on Windows, 64 KiB on Linux.
const PIPE_BYTES: usize = 64 * 1024;

/// Every event, so that the first ticks alone log more than [`PIPE_BYTES`].
const SETTINGS: &str = r#"(
    version: 1,
    bind_addr: "127.0.0.1:0",
    worlds_dir: "worlds",
    world_name: "unread-log",
    seed: 7,
    log_filter: "trace",
    metrics_file: "metrics.jsonl",
    metrics_interval_ms: 100,
)"#;

/// The server and its folder, both gone when the test ends, whatever its outcome.
struct Server {
    process: Child,
    folder: PathBuf,
}

impl Server {
    fn start() -> Self {
        let folder = std::env::temp_dir().join(format!("voxel-unread-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("server.ron"), SETTINGS).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_game_server"));
        // The developer's own settings would replace the ones above.
        for name in [
            env::SERVER_CONFIG,
            env::BIND_ADDR,
            env::SERVER_ADDR,
            env::ALLOW_LAN,
            env::WORLD,
            env::WORLDS_DIR,
            env::SEED,
            env::SPAWN_PREGEN_RADIUS,
            env::WORLD_RADIUS,
            env::NETCODE_KEY,
            env::NETCODE_KEY_FILE,
            "RUST_LOG",
        ] {
            command.env_remove(name);
        }
        let process = command
            .current_dir(&folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Self { process, folder }
    }

    /// Waits until the server has run `ticks` ticks.
    fn wait_for_ticks(&mut self, ticks: u64) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let ran = ticks_written(&self.folder.join("metrics.jsonl"));
            if ran >= ticks {
                return;
            }
            let ended = self.process.try_wait().unwrap();
            assert!(
                ended.is_none() && Instant::now() < deadline,
                "{ran} ticks out of {ticks}; the server ended: {ended:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The server's tick count in the last whole row of its metrics file, 0 before the first.
fn ticks_written(metrics: &Path) -> u64 {
    let text = fs::read_to_string(metrics).unwrap_or_default();
    text.split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|row| row.get("ticks")?.as_u64())
        .max()
        .unwrap_or(0)
}

#[test]
fn a_log_nobody_reads_does_not_stop_the_server() {
    let mut server = Server::start();
    server.wait_for_ticks(60);
    // The log was long enough to fill the pipe: what waited for a reader is still there.
    let mut log = server.process.stderr.take().unwrap();
    let mut start = vec![0; PIPE_BYTES + 1];
    log.read_exact(&mut start).unwrap();
    // Read again or not, it goes on.
    server.wait_for_ticks(90);
}
