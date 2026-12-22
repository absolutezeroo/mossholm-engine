# Embeddable script runtimes for hostile server-side mods: security, limits, performance, hot reload (as of 2026-12-22)

Scope: wasmtime (Cranelift x86-64, component model, no WASI, fuel, StoreLimits; the ADR 0013 choice) against Luau via mlua, PUC Lua 5.4/5.5 and LuaJIT via mlua, Rhai, Rune, and an interpreter compiled to a Wasm guest. Versions checked on crates.io / GitHub releases on 2026-12-22: wasmtime 52.0.0 (released 2026-12-21; 51.0.2, 50.0.5, 48.0.12 and 36.0.25 released 2026-12-17), mlua 0.12.3 (2026-11-22), rhai 1.27.0 (2026-10-21), rune 0.14.2 (2026-05-22), rquickjs 0.15.0 (2026-11-27) — [crates.io API](https://crates.io/api/v1/crates/wasmtime), [wasmtime releases](https://github.com/bytecodealliance/wasmtime/releases).

## 1. Isolation: escape history, CVEs 2023-2026, sandbox setup

### Takeaway
wasmtime has by far the largest *published* advisory record (94 GHSAs in 2026 alone, 7 rated critical), but almost all are outside the ADR 0013 configuration (WASI, wasi-http, Winch, aarch64, GC proposal, component-model async); the ones that do apply are Cranelift x86-64 codegen bugs, component-model string transcoding, fuel-accounting amplification, and uncharged component handle tables. Luau has a written memory-safety guarantee and no published advisory, but that is absence of a disclosure channel as much as absence of bugs; LuaJIT had a 2026 critical sandbox escape in Luanti; mlua, Rhai and Rune have no RustSec entries at all.

### Cited Findings

**wasmtime advisory record (pulled from the GitHub advisories API on 2026-12-22)**
- 100 most recent published advisories: 2 from 2024, 4 from 2025, 94 from 2026 (Jan 27 to Dec 17). Severity "critical" in 2026: CVE-2026-34971 (aarch64 Cranelift heap access miscompile, sandbox escape), CVE-2026-34987 (Winch sandbox-escaping memory access), CVE-2026-115384 (component async-lifted callback result count unvalidated, native stack buffer overflow), CVE-2026-115889 (Cranelift bit-packing silent overflow/miscompilation, fixed 36.0.19), CVE-2026-115893 (aarch64 large br_table wrong jump target), CVE-2026-147383 (Cranelift spillslot offsets wrap for very large frames), CVE-2026-147386 (Cranelift jump offsets overflow at extreme ranges) — [wasmtime security advisories](https://github.com/bytecodealliance/wasmtime/security/advisories) (API: `api.github.com/repos/bytecodealliance/wasmtime/security-advisories`).
- Pre-2024 history: CVE-2023-26489 (critical, 2023-03-08) "Guest-controlled out-of-bounds read/write on x86_64" (Cranelift lowering bug, fixed 4.0.1/5.0.1/6.0.1); CVE-2023-27477 and CVE-2023-41880 (low, x86_64 SIMD miscompiles); CVE-2023-30624 (low, UB in runtime functions); CVE-2022-39393 (high, data leakage between pooling-allocator instances); CVE-2021-32629 (critical, Cranelift codegen memory access) — [wasmtime security advisories](https://github.com/bytecodealliance/wasmtime/security/advisories).
- Advisories that hit a Cranelift-x86-64 + component-model + no-WASI + fuel configuration (2026): CVE-2026-24116 (medium, Jan) segfault/out-of-sandbox load with `f64.copysign` on x86-64; CVE-2026-34944 (medium, Apr) same class with `f64x2.splat`; CVE-2026-35195 (medium, Apr) "Out-of-bounds write or crash when transcoding component model strings"; CVE-2026-34941 (medium, Apr) heap OOB read in UTF-16 to latin1+utf16 transcoding; CVE-2026-34942/34943 (medium) panics transcoding misaligned UTF-16 / lifting `flags`; CVE-2026-34988 (low) data leakage between pooling-allocator instances; CVE-2026-115390 (medium, Sep) `call_ref` and exception `catch` drop fuel accounting "leading to exponential fuel amplification"; CVE-2026-115389 (low) dynamic record lifting allocates beyond the hostcall fuel limit; CVE-2026-119134 (medium, Oct) "Component-model handle tables are capped only per instance and charged to no limit"; GHSA-6fr9-xmw9-5352 (medium, Oct 29) unchecked memory use transferring borrowed resources between components; GHSA-pv4f-cfmc-gph7 (high, Dec 4) "Fuel amplification: Cranelift LICM can cause execution time superlinear in fuel use"; GHSA-2w65-gj86-pqc2 (high, Dec 4) `memory.copy`/`memory.fill` lack Spectre guards; GHSA-fc7q-w4mv-833p (low, Dec 4) "Lists of zero-sized types consume no hostcall fuel; guest can stall host"; GHSA-m52w-cccm-qw7c (medium, Dec 4) memory corruption when a non-exported module of a component is instantiated; CVE-2026-147383 and CVE-2026-147386 (critical, Dec 4) Cranelift offsets wrap; GHSA-gcf4-4grr-pjg8 (medium, Dec 17) nested Wasm entry on an async fiber gets a fresh stack limit, guest can abort host — [wasmtime security advisories](https://github.com/bytecodealliance/wasmtime/security/advisories).
- Fix lines: 2026 fixes are backported to 24.0.x, 36.0.x, 48.0.x (plus the current two/three majors), e.g. the Dec 4 batch fixed in 36.0.24 / 48.0.11 / 50.0.4 / 51.0.1 — [wasmtime security advisories](https://github.com/bytecodealliance/wasmtime/security/advisories). Some 2026 fixes were *not* backported to 24.x (e.g. CVE-2026-115384, the LICM fuel amplification), and one critical (CVE-2026-115889) lists only 36.0.19 as fixed.
- RustSec mirrors wasmtime advisories (70+ RUSTSEC entries, 50+ of them 2026), so `cargo deny check` will flag them — [rustsec/advisory-db crates/wasmtime](https://github.com/rustsec/advisory-db/tree/main/crates/wasmtime).

**Luau**
- Luau's SECURITY.md: "Luau is designed so scripts cannot escape its sandbox, except through vulnerabilities in custom C functions the host exposes", covering the VM, builtin libraries and native codegen; "Violations of memory safety are considered vulnerabilities"; no termination guarantee ("Some code may exhaust CPU or RAM"); bytecode not from the Luau compiler has no guarantees and should be signed if it crosses a boundary; vulnerabilities are reported by filing an issue — [secondlife/slua security policy (mirrors Luau's)](https://github.com/secondlife/slua/security).
- The Luau repository and Second Life's SLua fork both show zero published GitHub security advisories (checked 2026-12-22) — [GitHub API luau-lang/luau advisories](https://github.com/luau-lang/luau/security), [secondlife/slua security](https://github.com/secondlife/slua/security). A web search found no Luau-specific sandbox escape CVE for 2024-2025 — [search result summary, luau.org/sandbox](https://luau.org/sandbox).
- Sandbox design: `io` and `package` removed; `os` reduced to `clock/date/difftime/time`; `debug` reduced to `traceback/info`; `dofile`/`loadfile`/`string.dump`/bytecode `load` removed; `collectgarbage` only `"count"`; no `__gc`; builtin libraries, string metatable and global table are readonly (blocks `rawset`, `setmetatable`); each script gets its own global table whose `__index` points to the protected builtins. Luau itself concedes the C++ "compiler or the standard library can have exploitable vulnerabilities" and recommends separate VMs for guaranteed trusted/untrusted isolation; `getfenv`/`setfenv` remain because Roblox depends on them — [Luau sandboxing](https://luau.org/sandbox).
- mlua's `Lua::sandbox(true)` (Luau only) "makes libraries, builtin metatables, and globals read-only, and activates safeenv"; writes go to a local table; `sandbox(false)` discards them — [mlua 0.12.3 Lua docs](https://docs.rs/mlua/latest/mlua/struct.Lua.html).

**PUC Lua 5.4 / LuaJIT**
- CVE-2021-44964: use-after-free in the Lua 5.4.0-5.4.3 garbage collector "allows attackers to perform Sandbox Escape via a crafted script file" — [Tenable CVE-2021-44964](https://tenable.com/cve/CVE-2021-44964).
- CVE-2026-40959 (published 2026-04-16, CVSS 3.1 9.3 critical): "Luanti 5 before 5.15.2, when LuaJIT is used, allows a Lua sandbox escape via a crafted mod"; fix in Luanti's `s_security.cpp` (`initializeSecurity`, `copy_safe`, `shallow_copy_table`), CWE-829 — i.e. the escape was in Luanti's own sandbox construction on LuaJIT, not a published LuaJIT VM bug — [OSV CVE-2026-40959](https://osv.dev/vulnerability/CVE-2026-40959), [Red Hat bug 2458864](https://bugzilla.redhat.com/show_bug.cgi?id=2458864).
- CVE-2026-34444 (Lupa, Python-Lua bridge): sandbox escape and RCE through incomplete `attribute_filter` enforcement — [OSV CVE-2026-34444](https://osv.dev/vulnerability/CVE-2026-34444).

**mlua (the binding itself)**
- mlua README: goal is a "safe" API "as much as possible", but "This library contains a huge amount of unsafe code. There are almost certainly bugs still lurking in this library!"; UB without `unsafe` or longjmp over Rust frames are bugs; Rust panics in callbacks become Lua errors — [mlua README](https://github.com/mlua-rs/mlua).
- `Lua::new()` loads only the safe stdlib subset; unsafe libraries and C modules cannot be loaded except through `unsafe fn unsafe_new()` — [mlua docs](https://docs.rs/mlua/latest/mlua/struct.Lua.html).
- RustSec has no directory for `mlua`, `rlua`, `rhai`, `rune`, `rquickjs` or `luajit-src` (checked 2026-12-22) — [rustsec/advisory-db](https://github.com/rustsec/advisory-db/tree/main/crates). mlua, Rhai, Rune, LuaJIT GitHub advisory lists are empty as well (GitHub API, 2026-12-22).

**Rhai / Rune**
- Rhai: "Rhai is designed to not bring down the host system, regardless of what a script may do to it"; any panic outside documented panic conditions is a bug; the `unchecked` feature "disables all safety checks (even fatal ones)" — [Rhai book, Safety](https://rhai.rs/book/safety/index.html). Rhai is pure Rust (no C), so memory safety reduces to Rust's plus its own `unsafe` blocks.
- Rune: sandboxing via instruction budget (`rune::runtime::budget::with`) and memory limit (`rune::alloc::limit::with`); both disabled by default — [Rune book, Sandboxing](https://rune-rs.github.io/book/sandboxing.html), [rune budget API](https://rune-rs.github.io/api/rune/runtime/budget/index.html).

### Inferences
- The raw count is not a like-for-like risk measure: wasmtime runs an OSS-Fuzz + in-house fuzzing and disclosure machine and publishes even low-severity host panics, whereas Luau reports through plain issues, and Rhai/Rune have small audiences. "Zero advisories" for Luau/Rhai/Rune means "no disclosure", not "proven safe".
- For ADR 0013's exact configuration (x86-64 Cranelift, component model, no WASI, fuel), the 2026 record still contains two x86-64 out-of-sandbox load bugs, two critical Cranelift offset-wrap bugs, two component-model string transcoding memory-safety bugs, and several fuel/hostcall-fuel accounting bypasses. Pinning an LTS line (36.x or 48.x get the backports) and tracking `cargo deny` is mandatory, and patch releases must be shippable fast (Dec 2026 alone had three advisory batches: Dec 4, Dec 17, and 52.0.0 on Dec 21).
- Fuel-amplification bugs (LICM superlinear, `call_ref`/exceptions dropping accounting, ZST lists, `poll_oneoff`) are exactly the CPU-budget class that matters for a tick budget; disabling unneeded proposals (exceptions, GC, function references, threads, SIMD if possible, component-model async) shrinks the attack surface considerably.
- Hosting a hostile mod in a separate process remains the only defence-in-depth against a JIT or VM memory-safety bug for every candidate; none of the in-process options is equivalent to an OS boundary.

### Gaps
- I did not find the complete pre-2024 Luau/Roblox exploit history (Roblox's bug bounty disclosures are not on GitHub) nor any independent audit of Luau.
- I did not find a list of specific mlua soundness GitHub issues; only the README's self-assessment.
- LuaJIT's own VM-level escape history (JIT bugs) was not established from a primary source in this pass.

## 2. Memory limits

### Takeaway
All candidates can cap memory, but differently: wasmtime caps linear memory/tables per Store (deterministic, enforced by the runtime), mlua's `set_memory_limit` caps the Lua allocator per state with a catchable `MemoryError`, Rhai caps individual container sizes rather than total bytes, Rune caps allocation through `rune-alloc`. Host-side allocations triggered by the guest escape all of them unless explicitly charged (wasmtime 2026 advisories show this happening in the component model).

### Cited Findings
- mlua `set_memory_limit(limit) -> Result<usize>`: an allocation that would exceed it fails with `Error::MemoryError`; returns the previous limit (0 = none); does not work in module mode; `used_memory()` returns bytes in use — [mlua 0.12.3 docs](https://docs.rs/mlua/latest/mlua/struct.Lua.html).
- Luau: "By default, no memory limits are imposed on the running code"; limits are easy for Luau allocations, harder when host APIs allocate — [Luau sandboxing](https://luau.org/sandbox).
- wasmtime deterministic-execution guidance: `memory.grow`/`table.grow` "may non-deterministically succeed or fail" below their maximum; options are a `Store::limiter` rejecting growth, `Config::with_host_memory` pre-allocating the maximum, or validating modules whose max equals min — [wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html).
- wasmtime component-model memory not charged to StoreLimits: handle tables "capped only per instance and charged to no limit" (CVE-2026-119134, fixed 36.0.18/48.0.6/49.0.3); "Unchecked memory usage in transferring borrowed resources between components" (GHSA-6fr9-xmw9-5352, fixed 36.0.20/48.0.8); dynamic record lifting allocating beyond the hostcall fuel limit (CVE-2026-115389) — [wasmtime security advisories](https://github.com/bytecodealliance/wasmtime/security/advisories).
- Rhai lists the memory threats (unbounded strings, arrays, BLOBs, maps, variables, functions) and offers per-kind limits (`max-string-size`, `max-array-size`, `max-map-size`, `max-variables`...) — [Rhai Safety](https://rhai.rs/book/safety/index.html), [Rhai max operations page and neighbours](https://rhai.rs/book/safety/max-operations.html).
- Rune: `limit::with(bytes, callable)` limits VM memory use; `usize::MAX` disables it; combinable as `budget::with(n, limit::with(1024, ...))` — [rune-alloc limit](https://docs.rs/rune/latest/rune/alloc/limit/index.html), [rune budget::with](https://rune-rs.github.io/api/rune/runtime/budget/fn.with.html).

### Inferences
- Rhai's per-container caps do not bound total heap: N arrays each under the cap can still exhaust memory; it is the weakest model for hostile code.
- In every runtime, host functions that build data for the guest (lists of entities, strings) must be bounded by the host API itself, since the guest's limit does not see host allocations.

### Gaps
- mlua docs do not state per-version support of `set_memory_limit` (notably whether it applies to LuaJIT, whose 64-bit allocator historically differs); not confirmed.
- No source on the exact wasmtime behaviour of `StoreLimits` on exceeding (trap vs `memory.grow` returning -1) was fetched in this pass; wasmtime's API docs should be checked (`StoreLimitsBuilder::trap_on_grow_failure`).

## 3. CPU limits and determinism

### Takeaway
Only instruction-count mechanisms give the same trap point on every machine: wasmtime fuel (with `memory_init_cow` disabled), Rhai `max_operations`, Rune `budget`, and PUC Lua/LuaJIT count hooks (mlua `set_hook` with `every_nth_instruction`). Luau's interrupt is a callback at calls/loop back-edges, deterministic only if the host counts deterministically inside it. Epoch interruption is wall-clock and non-deterministic by design. Fuel costs more than epochs; the only published figures are dated.

### Cited Findings
- Fuel: "Fully deterministic", "imposes more overhead on execution ... than epochs do"; caveat: with copy-on-write init (default) instantiation may use different fuel on different platforms — disable `memory_init_cow`. Epoch: wall-clock based, non-deterministic, "has been measured at around a 10% slowdown" — [wasmtime: Interrupting Wasm execution](https://docs.wasmtime.dev/examples-interrupting-wasm.html), [wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html).
- 2022 measurement: epoch interruption gives "roughly 2x faster execution" than fuel on SpiderMonkey.wasm — [Wasmtime 1.0: A Look at Performance, 2022-09-06](https://bytecodealliance.org/articles/wasmtime-10-performance) (dated: 2022).
- Informal (dated, issue #4109, ~2022): fuel metering overhead 15-40% vs non-metered, slack-metering proposal 5-20%; the author warned benchmarking was tricky — [wasmtime issue #4109 (Zulip archive)](https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.234109.20Slacked.20fuel.20metering.html).
- Fuel accounting bypasses fixed in 2026 (see section 1): LICM superlinear (high), `call_ref`/exceptions (medium), ZST lists, `poll_oneoff`, record lifting — [wasmtime advisories](https://github.com/bytecodealliance/wasmtime/security/advisories).
- Luau interrupt: called "at function calls or loop iterations"; "A script can still evade this by calling one long-running C function"; Roblox Studio watchdog 10 s per script — [Luau sandboxing](https://luau.org/sandbox). mlua `set_interrupt` (Luau only) can return an error or `VmState::Yield` at yieldable points, not across metamethod or C-call boundaries — [mlua docs](https://docs.rs/mlua/latest/mlua/struct.Lua.html).
- mlua `set_hook` (not Luau) with `HookTriggers::every_nth_instruction` enforces a limit; applies to the current thread; `set_global_hook` for threads created after — [mlua docs](https://docs.rs/mlua/latest/mlua/struct.Lua.html).
- Rhai `set_max_operations(n)` (0 = unlimited); one operation ≈ an expression node, variable load, operator call, loop iteration or function call; a simple expression ≈ 5-10 operations; a native Rust function counts as one operation whatever its cost; exceeding terminates with an error — [Rhai max operations](https://rhai.rs/book/safety/max-operations.html).
- Rune instruction budget via `budget::with`, disabled by default — [Rune sandboxing](https://rune-rs.github.io/book/sandboxing.html).

### Inferences
- For a per-tick budget with identical behaviour on every server and replay, fuel (wasmtime), Lua count hooks, Rhai operations and Rune budget qualify; Luau qualifies only by counting interrupt callbacks (deterministic per bytecode, but coarse: one tick per call/back-edge, and a native call is free). Determinism across Luau versions is not guaranteed since optimizations "may change without notice" (see section 6).
- Host functions must charge fuel/operations themselves (wasmtime "hostcall fuel" exists for component-model lifting, per the advisory names); otherwise a cheap-looking import is a CPU amplifier in every runtime.
- A practical wasmtime setup is both: fuel for the deterministic per-call budget, plus epoch as a wall-clock backstop against fuel-amplification bugs — at the price of both overheads.

### Gaps
- No current (2025-2026) measured fuel overhead percentage was found; the 15-40% and 2x figures are from 2022.
- No measured overhead for Luau interrupt callbacks or Lua count hooks was found.

## 4. Per-call overhead and interpretation speed; cost at 5,000-20,000 hook calls/s

### Takeaway
Raw call overhead is small in every candidate relative to the load: a core-Wasm typed call costs tens of ns (dated figures), so 20,000 calls/s is ~1 ms of CPU per second even at 50 ns. The latest script-bench-rs (2026-10-03, Apple M5 Max) ranks wasmtime 2.71 ms, wasmi 7.04, mlua Luau 11.82, roto 12.04, mlua Lua 5.5 15.47, rquickjs 36.38, koto 49.33, boa 79.99, Rhai 112.02 on its "Sort Rust objects" interop benchmark. Component-model lifting/lowering cost has no published per-call number.

### Cited Findings
- script-bench-rs "Sort Rust objects" (lower is better, ms): wasmtime 2.71, wasmi 7.04, mlua_luau 11.82, roto 12.04, mlua_lua55 15.47, rquickjs 36.38, koto 49.33, boa 79.99, rhai 112.02. Environment: macOS 27.0, Apple M5 Max, rustc 1.99.0, mlua 0.12.2, rhai 1.26.1, wasmtime 49.0.2, rquickjs 0.14.0, wasmi 2.0.0, boa 0.22.0; last commit 2026-10-03 "Update dependencies and refresh results". The benchmark covers "performance of code evaluation but interoperability with Rust too"; LuaJIT, Lua 5.4 and Rune are not in the current set — [script-bench-rs](https://github.com/khvzak/script-bench-rs) (results image `Sort Rust objects.png`, read 2026-12-22).
- Core-Wasm call overhead (dated): typed calls ≈ 43 ns vs untyped ≈ 62 ns for the `i64` case; "roughly 20ns of call-time overhead" for typed combinations — [wasmtime issue #3319 (Zulip archive)](https://bytecodealliance.github.io/zulip-archive/stream/225357-git-wasmtime/topic/wasmtime.20.2F.20issue.20.233319.20Optimize.20.60Func.3A.3Acall.60.20and.20its.20C.20API.html); a third-party C embedding measured ≈ 48 ns per call without a host call — [fwsgonzo, Using C as a scripting language part 10 (via search snippet; page returned 403)](https://fwsgonzo.medium.com/using-c-as-a-scripting-language-part-10-ad7dd7e4325d).
- `component::TypedFunc` is described as the most optimized way to call a component — [wasmtime component TypedFunc docs](https://docs.wasmtime.dev/api/wasmtime/component/struct.TypedFunc.html).
- Luau: interpreter "noticeably faster than Lua 5.x", can match the LuaJIT interpreter on some workloads; builtin "fastcall" path skips stack-frame setup; core loop ≈ 16 KB on x64; optional native codegen x64/arm64 only for explicitly marked functions; compiler 950K lines/s on one Ryzen 5900X core — [Luau performance](https://luau.org/performance).
- Rhai: checks cost something ("unchecked ... increases script evaluation performance somewhat") — [Rhai Safety](https://rhai.rs/book/safety/index.html).

### Inferences
- Load arithmetic (my estimate, not measured): 20,000 hook calls/s × 50 ns ≈ 1 ms CPU/s (0.1% of a core) for core-Wasm entry; even at an assumed 1 µs per component-model call with a small list of commands, ≈ 20 ms/s (2% of one core). The dominant costs will be the hook bodies and the host functions they call, not the boundary.
- On script-bench, an interpreter-in-Wasm (QuickJS in a Wasm guest) would land at or below rquickjs's native 36 ms, i.e. ~13x slower than compiled Rust-to-Wasm and ~3x slower than Luau; a Luau-in-Wasm guest would be slower than native mlua Luau (no native codegen inside Wasm, plus fuel).
- Rhai is ~10x slower than Luau and ~40x slower than wasmtime on this benchmark; acceptable for light hooks, risky for mods doing real work per event at 1000 players.

### Gaps
- No published per-call figure for wasmtime component-model calls with strings/lists (canonical ABI lifting/lowering) or for mlua function call overhead was found; both should be measured locally (wasmtime's own `benches/call.rs` exists).
- script-bench-rs's workload size (number of objects sorted) was not stated on the README; numbers are on Apple silicon, not x86-64 Windows/Linux.

## 5. Memory per instance, instantiation time, pooling

### Takeaway
Instantiation of a wasmtime module with copy-on-write init can be microseconds (5 µs for SpiderMonkey.wasm in 2022), which makes "fresh instance per hook call" feasible; per-instance memory is dominated by the guest's linear memory (an embedded interpreter brings its own heap). No current measured per-VM figure was found for Luau.

### Cited Findings
- SpiderMonkey.wasm instantiation went from ~2 ms to ~5 µs ("400 times faster") via copy-on-write and lazy init; heap initialization fell from tens of MB written to a few KB per instantiation — [Wasmtime 1.0: A Look at Performance, 2022-09-06](https://bytecodealliance.org/articles/wasmtime-10-performance) (dated 2022).
- Pooling allocator data leakage between instances was a 2022 high (CVE-2022-39393) and a 2026 low (CVE-2026-34988) — [wasmtime advisories](https://github.com/bytecodealliance/wasmtime/security/advisories).
- Luau values are 16 bytes (no NaN tagging); paged sweeper saves 16 bytes per object; incremental GC never stops the world, PID-paced — [Luau performance](https://luau.org/performance).

### Inferences
- For dozens of mods, one Luau VM per mod (separate VMs, as Luau recommends for isolation) and one wasmtime Store per mod are both cheap compared to the server's chunk memory; the interpreter-in-Wasm option multiplies per-mod memory by the interpreter's heap and image.

### Gaps
- No 2025-2026 measurement of a wasmtime Store+instance's resident memory, of the pooling allocator's instantiation time on x86-64, or of a fresh Luau `lua_State`'s footprint was found.

## 6. Hot reload

### Takeaway
All runtimes can load new code at runtime (new wasmtime Module/Component + new Store; new Lua chunk or VM; new Rhai AST); the hard part is state. Factorio's model (never serialize code, only a `global` table; code reloaded fresh on load) is the reference for mod state that survives reload.

### Cited Findings
- Factorio: built on Lua 5.2.1 with deterministic `pairs()` and `math.random()`, custom trig/log for cross-platform determinism; `loadfile`, `dofile`, `coroutine`, `io`, `os` not accessible; "Factorio will never try to serialize functions or code"; only the `global` table persists, code is loaded afresh on load, locals and upvalues are lost — [Factorio Lua API libraries](https://lua-api.factorio.com/latest/auxiliary/libraries.html), [Factorio Desynchronization wiki](https://wiki.factorio.com/Desynchronization).
- wasmtime module compile cost: regalloc2 and backend work shortened compile times by 6-42% depending on module and parallelism (2022) — [Wasmtime 1.0 performance](https://bytecodealliance.org/articles/wasmtime-10-performance).

### Inferences
- A host-owned, schema'd mod state store (like Factorio's `global`, persisted by the server) makes hot reload a matter of dropping the old instance/VM and instantiating the new one between ticks; Wasm makes this boundary explicit (linear memory is lost unless exported), Lua makes it easy to accidentally keep state in upvalues.
- wasmtime supports precompiling to a cache (`Engine::precompile_component` / serialized modules) so reload does not recompile in the tick — to be confirmed in API docs.

### Gaps
- No primary sources were gathered for Roblox, Luanti or Garry's Mod hot-reload behaviour, nor current wasmtime compile-time numbers per MB of Wasm.

## 7. Determinism options and client prediction

### Takeaway
wasmtime can be made deterministic via `cranelift_nan_canonicalization`, `relaxed_simd_deterministic` (or disabling relaxed SIMD), fixed-size memories, fuel, and `memory_init_cow` off. Luau publishes no float-determinism guarantee; Factorio shows that Lua determinism requires a patched VM.

### Cited Findings
- wasmtime: NaN bit patterns are nondeterministic in Wasm — use `Config::cranelift_nan_canonicalization` (FP performance cost); relaxed SIMD differs across architectures — `Config::relaxed_simd_deterministic` or `Config::wasm_relaxed_simd(false)`; memory/table growth may nondeterministically fail — limiter/host memory/validator; epochs nondeterministic — use `Config::consume_fuel`; `memory_init_cow` affects fuel at instantiation; virtualise non-deterministic imports (e.g. `wasi-virt`) — [wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html).
- Luau's performance page does not discuss float determinism; optimizations "may change without notice because they don't affect the semantics of valid code", and closure caching can change function identity — [Luau performance](https://luau.org/performance).
- Factorio replaced `pairs()` iteration order, `math.random`, trig and log functions to keep lockstep — [Factorio libraries](https://lua-api.factorio.com/latest/auxiliary/libraries.html).

### Inferences
- If mod code is ever shared with client prediction (ADR 0007 integer simulation), Wasm with integer-only guest code plus NaN canonicalization is the only candidate with documented cross-platform determinism knobs; Lua-family runtimes would need pinned VM versions and banned float/table-iteration features.

### Gaps
- Luau's float semantics across x64/arm64 and native codegen vs interpreter were not documented in any source found.

## 8. Windows x86-64 / Linux x86-64 support and build complexity

### Takeaway
All candidates support both targets; mlua with Luau or Lua requires a C/C++ toolchain (vendored builds), wasmtime is pure Rust but large to compile.

### Cited Findings
- mlua supports Lua 5.1-5.5, LuaJIT, Luau; `vendored` builds Lua/LuaJIT from source via `lua-src`/`luajit-src`; the `luau` feature enables "auto vendored mode"; `module` mode on Windows links `lua5x.dll` — [mlua README](https://github.com/mlua-rs/mlua).
- Luau's interpreter builds with Clang and "latest versions of MSVC"; native codegen x64/arm64 — [Luau performance](https://luau.org/performance).
- wasmtime had a Windows-specific WASI sandbox escape (GHSA-f2pq-268w-886c, high, 2026-11-19: drive-prefixed path component) and Windows device-filename issue (CVE-2024-51745) — irrelevant without WASI — [wasmtime advisories](https://github.com/bytecodealliance/wasmtime/security/advisories).

### Inferences
- Under the workspace's `unsafe_code = "forbid"`, all candidates are acceptable as dependencies (the rule is for the project's own crates), but mlua/LuaJIT/Luau add C/C++ code outside Rust's safety and outside `cargo deny`'s RustSec coverage.

### Gaps
- No measured wasmtime compile time or binary-size contribution (Cranelift + component model) and no measured MSVC build time of vendored Luau were found in this pass.
