//! The game process of a bench: started with its output in a log, watched, and killed when
//! dropped.

use std::fs;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::Options;
use super::ready::bench_worlds;
use crate::Result;

pub(crate) const LISTENING: &str = "debug remote listening on";
const CANNOT_LISTEN: &str = "debug remote: cannot listen";

/// The client's settings for a flight: the defaults, whatever the player's own say, and nothing
/// that makes a frame wait (no VSync, no limit, the loop without a window at its fastest). `video`:
/// the fields of that section this flight changes; `more`: the other sections it does.
pub(super) fn client_ron(offscreen: bool, video: Option<&str>, more: Option<&str>) -> String {
    format!(
        "(version: 1, video: (vsync: false, frame_cap: \"off\", {}), \
         remote: (offscreen: {offscreen}, offscreen_fps: 1000), {})\n",
        video.unwrap_or_default(),
        more.unwrap_or_default()
    )
}

/// The server's: the defaults, whatever the repository's `server.ron` says, but for the `fields` this
/// flight changes.
pub(super) fn server_ron(fields: Option<&str>) -> String {
    format!("({})\n", fields.unwrap_or_default())
}

/// The game process, killed when dropped (also on every error path).
pub(crate) struct Game {
    pub(crate) child: Child,
    log: PathBuf,
}

impl Game {
    /// Starts the game on the bench's own worlds folder.
    pub(super) fn start(options: &Options, root: &Path, log: PathBuf) -> Result<Self> {
        let server = root.join("target").join("fly-bench").join("server.ron");
        fs::write(&server, server_ron(options.server.as_deref()))
            .map_err(|e| format!("writing {}: {e}", server.display()))?;
        let client = root.join("target").join("fly-bench").join("client.ron");
        fs::write(
            &client,
            client_ron(
                options.offscreen,
                options.video.as_deref(),
                options.client.as_deref(),
            ),
        )
        .map_err(|e| format!("writing {}: {e}", client.display()))?;
        let mut env = vec![
            ("VOXEL_WORLDS_DIR", bench_worlds(root).display().to_string()),
            ("VOXEL_SERVER_CONFIG", server.display().to_string()),
            ("VOXEL_CLIENT_CONFIG", client.display().to_string()),
        ];
        if let Some(chunks) = options.view_distance {
            env.push(("VOXEL_VIEW_DISTANCE", chunks.to_string()));
        }
        Self::spawn(&options.exe, &[], root, log, &env, Stdio::null())
    }

    /// Starts `exe` with `args` in `root` with `env` added, its output in `log`.
    pub(crate) fn spawn(
        exe: &Path,
        args: &[String],
        root: &Path,
        log: PathBuf,
        env: &[(&str, String)],
        stdin: Stdio,
    ) -> Result<Self> {
        let out = File::create(&log).map_err(|e| format!("creating {}: {e}", log.display()))?;
        let err = out
            .try_clone()
            .map_err(|e| format!("opening {}: {e}", log.display()))?;
        let mut command = Command::new(exe);
        command
            .args(args)
            .current_dir(root)
            .stdin(stdin)
            .stdout(out)
            .stderr(err)
            .envs(env.iter().map(|(name, value)| (*name, value)));
        let child = command
            .spawn()
            .map_err(|e| format!("starting {}: {e}", exe.display()))?;
        Ok(Self { child, log })
    }

    /// A process already started by the caller (with its own arguments), its output in `log`;
    /// killed when dropped, like the others.
    pub(crate) fn from_child(child: Child, log: PathBuf) -> Self {
        Self { child, log }
    }

    /// The process' number.
    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    /// The whole log so far.
    pub(crate) fn log_text(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The last lines of the log, for an error message.
    pub(crate) fn log_tail(&self) -> String {
        let text = fs::read_to_string(&self.log).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(15)..].join("\n")
    }

    /// Fails if the game has exited.
    pub(crate) fn check_alive(&mut self) -> Result<()> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!(
                "the game exited ({status}); last log lines:\n{}",
                self.log_tail()
            )),
            Err(e) => Err(format!("cannot watch the game process: {e}")),
        }
    }

    /// Waits for the debug channel's listening line.
    pub(crate) fn wait_listening(&mut self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            self.check_alive()?;
            let log = fs::read_to_string(&self.log).unwrap_or_default();
            if log.contains(LISTENING) {
                return Ok(());
            }
            if log.contains(CANNOT_LISTEN) {
                return Err(format!(
                    "the game could not open its debug channel (another game running?):\n{}",
                    self.log_tail()
                ));
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "no `{LISTENING}` line after {timeout:?}: is the game built with \
                     `--features debug_remote`? Last log lines:\n{}",
                    self.log_tail()
                ));
            }
            sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        // Already exited is fine; there is nothing more to do on failure.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
