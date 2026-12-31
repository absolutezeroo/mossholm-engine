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
    /// What the commands of one pack count for in a tick, past which its next event waits. What the scripts ask as
    /// actions are decided has as much again, past which their actions are refused, those on creatures apart from the
    /// others; and what they ask as blocks give, past which they are not asked.
    pub pack_tick_commands: usize,
    /// The same for all packs together. Past it, a pack asked about an action may still ask for less than an equal share
    /// of it, and each then pays back that share a tick.
    pub tick_commands: usize,
    /// Questions about the world in one event.
    pub reads: u32,
    /// Bytes one answer of a script may make the host allocate.
    pub answer_bytes: usize,
    /// Events waiting for one script, past which its newest are dropped and counted.
    pub waiting: usize,
    /// Bytes of the keys and values one pack keeps.
    pub storage_bytes: usize,
    /// Keys one pack keeps.
    pub storage_keys: usize,
    /// Bytes one pack may set in a tick: what the server writes to disk for it.
    pub storage_tick_bytes: usize,
    /// Timers one script has at once.
    pub timers: usize,
    /// Seconds in which a script may fail, among the last `failure_seconds` of the world, before it is stopped: 1
    /// for the first failure, whatever it is. Past 1, its own errors as it decides do not count.
    pub failures: u32,
    pub failure_seconds: u32,
}

impl Limits {
    /// What a server gives its scripts unless its settings say otherwise.
    pub const DEFAULT: Self = Self {
        memory_bytes: 16 * 1024 * 1024,
        load_steps: 200_000_000,
        event_steps: 2_000_000,
        tick_steps: 10_000_000,
        call_ms: 250,
        pack_tick_commands: 512,
        tick_commands: 1024,
        reads: 256,
        answer_bytes: 64 * 1024,
        waiting: 4096,
        storage_bytes: 1024 * 1024,
        storage_keys: 4096,
        storage_tick_bytes: 64 * 1024,
        timers: 1024,
        failures: 10,
        failure_seconds: 60,
    };
}

impl Limits {
    /// What a pack's upgrade of its data is held to: the steps of a script's loading, ten
    /// times a call's time, and room to go over all the pack may keep a few times. Bounded
    /// all the same: the host holds what each write replaced until the call ends.
    pub(crate) fn upgrading(self) -> Self {
        let questions = self.storage_keys.saturating_mul(16);
        Self {
            event_steps: self.load_steps,
            call_ms: self.call_ms.saturating_mul(10),
            reads: u32::try_from(questions).unwrap_or(u32::MAX),
            storage_tick_bytes: self.storage_bytes.saturating_mul(4),
            ..self
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The stacks that scripts bring what one block gives to, all its items together, at most: as many as `ground.drop`
/// makes. A chunk holds a few hundred, and a new one takes the place of another there.
pub(crate) const MOST_STACKS: u32 = 16;

/// How often the engine's clock moves, in milliseconds: what `call_ms` is counted in.
pub(crate) const CLOCK_MS: u64 = 5;

/// What one question about the world, or call of the storage, costs of a tick's steps.
pub(crate) const READ_STEPS: u64 = 1000;
