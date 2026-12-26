//! What a script may spend. Steps are wasmtime's fuel, about one an instruction: the same
//! script stops at the same place on every machine. The clock is only the backstop.

/// What the scripts of a server may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of memory of one script.
    pub memory_bytes: usize,
    /// Steps one script may take as it loads.
    pub load_steps: u64,
    /// Steps one script may take for one event. It does not shrink when a tick is busy.
    pub event_steps: u64,
    /// Steps after which a tick starts no further event: the rest waits, in order.
    pub tick_steps: u64,
    /// Time one call may take, whatever it counts: a fault of the step counting must not hang
    /// the server. It is time of the clock, which a loaded machine also spends on other
    /// programs: wide, so that no sound script is stopped by it.
    pub call_ms: u64,
    /// Questions about the world in one event.
    pub reads: u32,
    /// Bytes one answer of a script may make the host allocate.
    pub answer_bytes: usize,
    /// Events waiting for one script, past which its newest are dropped and counted.
    pub waiting: usize,
}

impl Limits {
    /// What a server gives its scripts unless its settings say otherwise.
    pub const DEFAULT: Self = Self {
        memory_bytes: 16 * 1024 * 1024,
        load_steps: 200_000_000,
        event_steps: 2_000_000,
        tick_steps: 10_000_000,
        call_ms: 250,
        reads: 256,
        answer_bytes: 64 * 1024,
        waiting: 4096,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How often the engine's clock moves, in milliseconds: what `call_ms` is counted in.
pub(crate) const CLOCK_MS: u64 = 5;

/// What one question about the world costs of a tick's steps.
pub(crate) const READ_STEPS: u64 = 1000;
