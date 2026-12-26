//! What both choices run: the calls, the scripts and what an instance of a mod offers.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

/// One call of a hook.
#[derive(Clone, Copy)]
pub enum Call {
    Broken { player: u64, x: i32, block: u32 },
    Used { player: u64, x: i32 },
    Opened { player: u64, screen: u32 },
}

impl Call {
    /// The `index`th call of a tick: the three hooks in turn.
    pub fn sample(index: u64) -> Self {
        let player = index % 100;
        let x = i32::try_from(index % 4096).unwrap_or(0);
        let number = u32::try_from(index % 1024).unwrap_or(0);
        match index % 3 {
            0 => Self::Broken {
                player,
                x,
                block: number,
            },
            1 => Self::Used { player, x },
            _ => Self::Opened {
                player,
                screen: number,
            },
        }
    }
}

/// What one instance may use. `None` is no limit.
#[derive(Clone, Copy, Default)]
pub struct Limits {
    /// Ticks of the 1 ms clock a call may last.
    pub time_ms: Option<u64>,
    /// Bytes of memory of the instance.
    pub memory: Option<usize>,
    /// The deterministic budget of a call: fuel in (a), interrupts in (b).
    pub steps: Option<u64>,
}

/// One loaded mod.
pub trait Instance {
    /// How many commands or values the hook returned, or why it was stopped.
    fn call(&mut self, call: Call) -> Result<usize, String>;
    /// Bytes of memory the instance holds.
    fn memory(&self) -> usize;
    /// How often the script asked the host for a block.
    fn blocks_read(&self) -> u64;
}

/// One way to run Luau.
pub trait Runtime {
    fn start(&self, source: &str, limits: Limits) -> anyhow::Result<Box<dyn Instance>>;
}

/// A counter that rises every millisecond: the backstop both choices check.
pub fn clock() -> Arc<AtomicU64> {
    let clock = Arc::new(AtomicU64::new(0));
    let ticking = Arc::clone(&clock);
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(1));
            ticking.fetch_add(1, Ordering::Relaxed);
        }
    });
    clock
}

/// The block the host answers for a position.
pub fn block_at(x: i32, y: i32, z: i32) -> u32 {
    x.wrapping_add(y).wrapping_add(z).unsigned_abs() % 3
}

/// The three hooks of the measure.
pub const HOOKS: &str = r#"
local SIDES = { {1,0,0}, {-1,0,0}, {0,1,0}, {0,-1,0}, {0,0,1}, {0,0,-1} }

function block_broken(event)
    if event.block % 4 == 0 then
        return { { kind = "give", player = event.player, item = "spike:item", count = 1 } }
    end
    return {}
end

function block_used(event)
    local full = 0
    for _, side in SIDES do
        if get_block(event.x + side[1], event.y + side[2], event.z + side[3]) ~= 0 then
            full += 1
        end
    end
    return { { kind = "set", x = event.x, y = event.y, z = event.z, block = full } }
end

function screen_opened(event)
    local values = {}
    for i = 1, 16 do
        values[i] = { name = "value_" .. i, value = event.screen + i }
    end
    return values
end
"#;

/// Extra to the spec: how fast the interpreter itself is, away from the boundary.
pub const COMPUTE: &str = r#"
function block_broken(event)
    local sum = 0
    for i = 1, 10000 do
        sum += i % 7
    end
    return {}
end
"#;

/// M7: a script that never ends and counts, through the host, how far it got.
pub const COUNTING: &str = r#"
function block_broken(event)
    local i = 0
    while true do
        i += 1
        get_block(i, 0, 0)
    end
end
"#;

/// M6: what a hostile mod may try, as the body of `block_broken`.
pub const HOSTILE: [(&str, &str); 6] = [
    ("endless loop", "while true do end"),
    (
        "endless loop catching its errors",
        "while true do pcall(function() while true do end end) end",
    ),
    (
        "memory bomb",
        "local t = {} while true do t[#t + 1] = string.rep('x', 1000000) .. #t end",
    ),
    (
        "one long built-in call",
        "string.find(string.rep('a', 400), '.-.-.-.-b$') return {}",
    ),
    (
        "endless recursion",
        "local function f() return 1 + f() end f()",
    ),
    (
        "huge result",
        "local t = {} for i = 1, 100000 do t[i] = { kind = 'give', item = 'x' } end return t",
    ),
];

/// Those of `HOSTILE` that end by filling the memory when given the time.
pub const FILLING: [&str; 2] = ["memory bomb", "huge result"];

pub fn hostile(body: &str) -> String {
    format!("function block_broken(event)\n{body}\nend\n")
}

/// M8: a large mod.
pub fn large(functions: usize) -> String {
    let mut source = String::from(HOOKS);
    for i in 0..functions {
        source.push_str(&format!(
            "function helper_{i}(a, b) local c = a + b * {i} if c > 10 then return c - 1 end return c end\n"
        ));
    }
    source
}
