//! A process killed at an exact moment, for the kill tests of this crate and of the server
//! (features `failpoints` and `test-support`, dev-dependencies only): the test binary runs itself
//! again as a child, one ignored test of it. The child reads its parameters on its standard input,
//! parks where they say and tells it on its standard output; the parent kills it there, then
//! opens what it left as a restarted program would. No environment variable, and no chosen wait:
//! the moment is the child's.
//!
//! `tests/kill.rs` and `tests/kill_rewrite.rs` have their own, older, copy: they also read what
//! their child acknowledged.

use std::io::{self, BufRead as _, BufReader, IsTerminal as _, Read as _, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use crate::failpoints;

/// The line a parked child writes.
const PARKED: &str = "parked: waiting to be killed";
/// The longest a child may take to park or to end.
const DEADLINE: Duration = Duration::from_secs(60);

/// How a child ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChildEnd {
    /// It parked, and was killed there.
    Killed,
    /// It never came to park: its test passed.
    Finished,
}

/// In the child: what its parent wrote to it. `None` when no parent did (a person running the
/// ignored tests): the child's test then returns at once.
pub fn child_parameters() -> Option<String> {
    let mut input = io::stdin();
    if input.is_terminal() {
        return None;
    }
    let mut parameters = String::new();
    input.read_to_string(&mut parameters).ok()?;
    (!parameters.is_empty()).then_some(parameters)
}

/// In the child: tells the parent, and stops this thread for good.
pub fn park() -> ! {
    let mut output = io::stdout();
    // On a line of its own: the test runner has not ended the one with the test's name. A parent
    // that is gone reads nothing: nothing to do about it.
    let told = writeln!(output, "\n{PARKED}");
    let _ = told.and_then(|()| output.flush());
    loop {
        std::thread::park();
    }
}

/// In the child: [`park`]s at the `pass`-th pass (from 1) of kill point `point`. `false` when a
/// hook was installed already.
pub fn park_at(point: String, pass: u32) -> bool {
    let passes = AtomicU32::new(0);
    failpoints::set_hook(move |name| {
        if name == point && passes.fetch_add(1, Ordering::SeqCst) + 1 == pass {
            park();
        }
    })
}

/// In the parent: runs `child_test` (its full name in this test binary) with `parameters` until
/// it parks, and kills it, or until it ends. An error when it fails, or does neither in time.
/// A name no test has runs nothing and ends well: check that at least one child was killed.
pub fn run_and_kill(child_test: &str, parameters: &str) -> io::Result<ChildEnd> {
    let mut child = Reaped(
        Command::new(std::env::current_exe()?)
            .args([
                child_test,
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    if let Some(mut input) = child.0.stdin.take() {
        input.write_all(parameters.as_bytes())?;
    }
    let output = child
        .0
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("the child has no standard output"))?;
    let (sender, parked) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if line == PARKED {
                let _ = sender.send(());
            }
        }
    });
    let end = match parked.recv_timeout(DEADLINE) {
        Ok(()) => {
            child.0.kill()?;
            ChildEnd::Killed
        }
        // Its output closed: it ended.
        Err(RecvTimeoutError::Disconnected) => ChildEnd::Finished,
        Err(RecvTimeoutError::Timeout) => {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{child_test} neither parked nor ended"),
            ));
        }
    };
    let status = child.0.wait()?;
    let _ = reader.join();
    if end == ChildEnd::Finished && !status.success() {
        return Err(io::Error::other(format!("{child_test} failed: {status}")));
    }
    Ok(end)
}

/// A child that never outlives the test, whatever ends it.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
