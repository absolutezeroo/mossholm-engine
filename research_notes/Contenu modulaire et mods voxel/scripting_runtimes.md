# Scripting/mod runtimes for a Rust/Bevy 0.20 voxel MMO (state as of 2026-12-07)

Scope: how mods add *behaviour* (block-break hooks, item use logic, commands, worldgen features, mob AI). Data formats and content registry are out of scope (other researcher).

Crate versions below were read from the crates.io API on 2026-12-07 (`max_stable_version`, last update date):

| Crate | Latest | Last update | Notes |
|---|---|---|---|
| wasmtime | 51.0.1 | 2026-12-05 | monthly major releases |
| wasmer | 7.6.0 | 2026-12-04 | |
| wasmi | 2.0.5 | 2026-12-02 | interpreter |
| extism | 1.41.0 | 2026-10-09 | depends on `wasmtime ^49` |
| mlua | 0.12.3 | 2026-11-22 | |
| piccolo | 0.3.3 | 2024-06-16 | no release in 2.5 years |
| rhai | 1.27.0 | 2026-10-21 | |
| rune | 0.14.2 | 2026-05-22 | |
| koto | 0.16.1 | 2026-01-05 | |
| boa_engine | 0.22.0 | 2026-08-28 | |
| deno_core | 0.414.0 | 2026-12-07 | V8 based |
| abi_stable | 0.11.3 | 2023-10-12 | |
| stabby | 72.1.16 | 2026-07-20 | |
| bevy_mod_scripting | 0.24.0 | 2026-11-12 | depends on `bevy ^0.20` |
| wasvy | 0.0.11 | 2026-11-05 | `bevy_ecs ^0.20`, `wasmtime ^50.0.1` |
| oxeon | 0.0.14 | 2026-12-06 | `bevy ^0.20` |

Source for the whole table: crates.io API (`https://crates.io/api/v1/crates/<name>` and `/<name>/<version>/dependencies`), queried 2026-12-07 — e.g. [wasmtime](https://crates.io/crates/wasmtime), [bevy_mod_scripting](https://crates.io/crates/bevy_mod_scripting), [wasvy](https://crates.io/crates/wasvy), [extism](https://crates.io/crates/extism).

---

## 1. WASM runtimes in Rust (wasmtime, wasmer, wasmi, extism)

### Takeaway
wasmtime (51.x, Bytecode Alliance) is the most complete and best-documented option: deterministic fuel metering, wall-clock epoch interruption (~10 % overhead), per-store memory limits, explicit determinism knobs (NaN canonicalization, deterministic relaxed SIMD), Tier 1 component model and Tier 1 Windows x86_64 MSVC. wasmi 2.x is the conservative alternative: a pure interpreter with built-in fuel, a "deterministic execution" claim and two external audits, but no component model and slower than a JIT. Extism is a convenience layer over wasmtime that lags a few wasmtime majors behind.

### Cited Findings

**wasmtime: releases, platforms, tiers**
- The latest crate is wasmtime 51.0.1 ([docs.rs Config](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html); crates.io).
- A new major version ships on the 20th of each month and the release branch is cut on the 5th. Versions divisible by 12 are LTS releases supported for 24 months; other versions get 2 months. Security fixes are backported to every supported release ([wasmtime release policy](https://docs.wasmtime.dev/stability-release.html)).
- Tier 1 targets: `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu`. `aarch64-unknown-linux-gnu` and `aarch64-apple-darwin` are Tier 2 ("Continuous fuzzing" missing), and `aarch64-pc-windows-msvc` is Tier 3 ([wasmtime tiers](https://docs.wasmtime.dev/stability-tiers.html)).
- The `component-model` and `component-model-async` proposals are Tier 1. The Winch compiler is Tier 1 but lacks some features. The Pulley interpreter backend is Tier 2 ([wasmtime tiers](https://docs.wasmtime.dev/stability-tiers.html)).

**wasmtime: interruption and limits**
- Fuel-based interruption is "completely deterministic", but it has more overhead than epochs. Epoch interruption is based on wall time, is non-deterministic, and "has been measured at around a 10% slowdown". Either one can trap or async-yield ([wasmtime: interrupting Wasm](https://docs.wasmtime.dev/examples-interrupting-wasm.html)).
- The Config docs say "Epochs are designed to handle malicious WebAssembly guests – the deadline check cannot be avoided by WebAssembly code". `consume_fuel` defaults to `false`. They recommend bounding linear memory and the GC heap with a `ResourceLimiter`. On 64-bit hosts the default `memory_reservation` is 4 GiB of address space ([docs.rs Config](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html)).
- `StoreLimitsBuilder` provides per-memory `memory_size` (unlimited by default), `table_elements`, `instances`/`tables`/`memories` (10,000 each by default) and `trap_on_grow_failure` ([docs.rs StoreLimitsBuilder](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html)).

**wasmtime: determinism options**
- Wasm is "_mostly_ deterministic". The remaining sources of non-determinism are:
  - non-deterministic host imports; for WASI, virtualize clocks and the filesystem with `wasi-virt`;
  - NaN bit patterns; `cranelift_nan_canonicalization` fixes them at some float-performance cost;
  - relaxed SIMD; run it deterministically or disable the proposal;
  - memory/table growth, which can succeed or fail depending on the host; use a limiter, reserve the maximum up front, or reject growable memories;
  - interruption; use fuel, not epochs.
  Fuel use can also differ across hosts during instantiation unless `memory_init_cow` is disabled ([wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html)).
- `cranelift_nan_canonicalization` "is useful for users requiring entirely deterministic WebAssembly computation" (default `false`). `relaxed_simd_deterministic` defaults to `false`; by default relaxed SIMD is lowered "to the fastest lowering for the platform" ([docs.rs Config](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html)).

**Guest languages (component model / WIT)**
- wit-bindgen supports Rust (target `wasm32-wasip2`, Rust ≥ 1.82), C/C++ (via WASI SDK), C# (native AOT), Go and MoonBit. The separate TinyGo generator is unmaintained (the repo says to migrate to Go), and Java support was removed. JavaScript uses componentize-js and Python uses componentize-py ([wit-bindgen README](https://github.com/bytecodealliance/wit-bindgen)).

**Extism**
- Extism is a "framework for building with WebAssembly" whose main use case is plugin systems ([extism README](https://github.com/extism/extism)):
  - Host SDKs include Rust, JS, Go, .NET, Python, Zig, C/C++ and more.
  - Guest PDKs: Rust, JavaScript, Python, Go, Haskell, AssemblyScript, .NET, C, C++ and Zig.
  - It advertises "runtime limiters & timers" and host functions.
  - BSD-3-Clause, backed by Dylibso.
- extism 1.41.0 (crates.io) depends on `wasmtime ^49`. The main branch `runtime/Cargo.toml` pins `wasmtime = "50.0.4"` ([extism runtime Cargo.toml](https://github.com/extism/extism/blob/main/runtime/Cargo.toml)). Either way it trails wasmtime 51.

**wasmi**
- wasmi is "an efficient and lightweight WebAssembly interpreter". The README claims "Simple, correct and deterministic execution of WebAssembly", built-in fuel metering, `no_std` support and "Compiler/JIT bomb resisting translation" ([wasmi README](https://github.com/wasmi-labs/wasmi)).
- Supported proposals: multi-memory, memory64, tail-calls, extended-const, SIMD and relaxed-simd. GC, threads and exceptions are only tracked, and the component model is not mentioned ([wasmi README](https://github.com/wasmi-labs/wasmi)).
- Audits: SRLabs (v0.31.0, 2023-12-20) and Runtime Verification Inc. (v0.36–0.38, 2024-11-27). The README says wasmi "is suitable for safety critical use cases" ([wasmi README](https://github.com/wasmi-labs/wasmi)).
- Wasmi 2.0 reportedly runs about 2.2× faster than 1.x and leads Wasm3, WAMR and wasmtime Pulley among interpreters. **This comes only from a secondary aggregator** ([zeli.app summary](https://zeli.app/story/49521031)); the official blog post was not retrieved.

**wasmer**
- wasmer 7.6.0 is MIT-licensed. Its README now presents it as a sandbox product and lists Windows install instructions; backends and metering were not described on the page fetched ([wasmer README](https://github.com/wasmerio/wasmer)).

### Inferences
- **Default choice:** wasmtime with Cranelift on x86_64.
  - For server CPU budgets, epochs give a cheap wall-clock guard. Fuel is only needed where reproducible cut-off points matter, such as predicted mod code (see section 5).
  - Track an LTS line (e.g. a version divisible by 12) to get 24 months of security backports while still bumping on advisories.
- **When to prefer wasmi:** if the same mod code must also run on clients for prediction.
  - An interpreter gives the same semantics on every client CPU, with no JIT codegen bugs that differ between architectures.
  - Its fuel is built in.
  - Cost: slower execution and no WIT/component model, so you would hand-roll a core-Wasm ABI. One option is wasmtime on the server with wasmi on the client, sharing the same core-Wasm ABI. That works only if the ABI avoids components.
- **Guest languages:** Rust and C/C++ are first-class for components. Go is now supported; AssemblyScript is reachable only through Extism's PDK, not wit-bindgen.
- **Extism:** it adds convenience (manifest, PDKs) but sits a version or two behind wasmtime. That matters given the monthly security cadence.

### Gaps
- No primary benchmark numbers were found for instantiation latency (pooling allocator), call-boundary cost, wasmtime vs wasmi throughput, or Windows-specific behaviour.
- Hot reload for wasmtime/wasmi was not documented in the sources read. It is presumably "drop the instance, re-instantiate a new module", but this is unverified.
- Wasmer backends (Cranelift/LLVM/Singlepass) and metering middleware were not verified for v7.
- The official date and notes for the Wasmi 2.0 release were not retrieved.

---

## 2. Lua in Rust (mlua, piccolo) and Lua precedents (Luanti, Roblox/Luau)

### Takeaway
mlua 0.12.3 is the mature binding (Lua 5.1–5.5, LuaJIT, Luau). It wraps C/C++ VMs with "a huge amount of unsafe code", which our `forbid(unsafe_code)` rule tolerates in a dependency. Among its backends, only Luau has a designed sandbox (read-only globals, no bytecode loading, interrupts). piccolo is pure Rust and has the right design (fuel, gc-arena memory tracking), but its README calls it "very experimental" and it has had no release since 2024. PUC Lua and LuaJIT sandboxes have a long history of bytecode-based escapes.

### Cited Findings

**mlua**
- Backends and features ([mlua README](https://github.com/mlua-rs/mlua)):
  - mlua supports Lua 5.5/5.4/5.3/5.2/5.1, LuaJIT (`luajit`, `luajit52`), Luau (`luau`) and Luau with JIT (`luau-jit`).
  - `send` makes `Lua` `Send + Sync`, requires `Send` on functions and `Send + Sync` on UserData.
  - `vendored` builds Lua from source.
- Safety claims: the README says the library "contains a huge amount of unsafe code" and that "If you can cause UB with mlua without typing the word 'unsafe', this is a bug" ([mlua README](https://github.com/mlua-rs/mlua)).
- Sandbox and execution-limit API ([docs.rs mlua Lua](https://docs.rs/mlua/latest/mlua/struct.Lua.html), v0.12.3):
  - `Lua::sandbox(true)` is Luau-only. It makes libraries, builtin metatables and globals read-only, and writes go to a local environment.
  - `set_memory_limit` returns `Error::MemoryError` once the limit would be exceeded. It does not work in module mode.
  - `set_interrupt` is Luau-only and can error or yield.
  - `set_hook` (non-Luau) with `every_nth_instruction` can enforce an instruction budget.
  - `unsafe_new()` loads all standard libraries, including C module loading, with no safety guarantees. `new()` is the safe variant.

**piccolo**
- piccolo is "An experimental stackless Lua VM implemented in pure Rust". Its README warns "Expect _frequent_ pre-1.0 API breakage, this crate is still very experimental" ([piccolo README](https://github.com/kyren/piccolo)).
- Design: `Executor::step` takes fuel, and memory is tracked by gc-arena, so CPU and RAM per call can be bounded. The authors say that sandboxing "is ongoing work" ([piccolo README](https://github.com/kyren/piccolo)).
- Standard library gaps: `io`, `os`, `string`, `table` and `utf8` are sparse, `debug` is unimplemented, and `__gc` has no effect. Unsafe code is confined to a few areas ([piccolo README](https://github.com/kyren/piccolo)).
- The last crates.io release is 0.3.3 (2024-06-16) (crates.io).

**Luau sandbox (Roblox)**
- Removed or restricted APIs ([Luau sandboxing](https://luau.org/sandbox)):
  - `io` and `package` are removed.
  - `os` is limited to `clock`/`date`/`difftime`/`time`.
  - `debug` is limited to `traceback`/`info`.
  - `dofile`/`loadfile` are removed.
  - Bytecode input is rejected: `string.dump` and `load` are removed, and `loadstring` refuses bytecode.
- Isolation and interrupts ([Luau sandboxing](https://luau.org/sandbox)):
  - Libraries, the string metatable and globals are read-only, and each script gets its own globals table.
  - An interrupt handler is checked at calls and loop iterations; Roblox's watchdog stops Studio scripts at 10 s.
- Caveats from the same page ([Luau sandboxing](https://luau.org/sandbox)):
  - The sandbox is "not formally proven".
  - `getfenv`/`setfenv` can inject globals.
  - In-VM isolation is not guaranteed, so use separate VMs for trusted and untrusted code.
  - **Memory is not limited by default**, and exhausting it can kill the host.
  - A long-running C function can delay interrupts.

**PUC Lua / LuaJIT bytecode escapes**
- Lua 5.4's `load` takes a mode (`"b"`, `"t"`, `"bt"`, default `"bt"`). Lua "does not check the consistency of code inside binary chunks", so "running maliciously crafted bytecode can crash the interpreter" ([Lua 5.4 manual](https://www.lua.org/manual/5.4/manual.html)).
- Peter Cawley (2015) built a full escape from a LuaJIT sandbox via malicious bytecode. He concluded that "Lua should be sandboxed at the operating-system-process level, as opposed to at the Lua level" ([corsix.org](http://www.corsix.org/content/malicious-luajit-bytecode)). He also wrote a catalogue of defences ([Lua Workshop 2011 slides](https://www.lua.org/wshop11/Cawley.pdf)) and there is further work on Lua 5.x `load`-based exploits ([saelo](https://saelo.github.io/posts/pwning-lua-through-load.html)).

**Luanti precedent**
- Luanti lets mods request an unsandboxed "insecure environment". The Modding Book's rule is "Always store it in a local and never pass it into a function", because other mods can override shared globals like `string.format` and inject into `os.execute` ([Luanti Modding Book – Security](https://rubenwardy.com/minetest_modding_book/en/quality/security.html)).
- Mods using `request_insecure_environment`/`require` must be listed in `secure.trusted_mods`. Community posts warn that an earlier-loaded insecure mod can intercept the request, and that a trusted mod calling into an untrusted one is "quite a pitfall" ([ShadowNinja gist](https://gist.github.com/ShadowNinja/4cbd51890b46ff40a94739dfb6cfe6a5); [Luanti forum](https://forums.minetest.org/viewtopic.php?p=189655)). These are older, community sources.
- The Modding Book applies "never trust the user" to formspec submissions and flags TOCTOU problems: check permissions again in the handler ([Modding Book](https://rubenwardy.com/minetest_modding_book/en/quality/security.html)).

**Lua number determinism**
- Lua 5.4 numbers have "two subtypes: integer and float"; standard Lua uses 64-bit integers and double floats ([Lua 5.4 manual](https://www.lua.org/manual/5.4/manual.html)).
- Roblox documents Luau numbers as double-precision (64-bit) floats; an older doc variant says single-precision ([Roblox Luau numbers](https://create.roblox.com/docs/luau/numbers)).
- No official Roblox guidance on cross-platform script determinism was found. A DevForum thread says real determinism is not achievable ([DevForum](https://devforum.roblox.com/t/making-robloxs-engine-deterministic-somehow/3136010)).

### Inferences
- **If Lua is chosen,** use mlua + Luau + `sandbox(true)` + `set_interrupt` + `set_memory_limit`, one VM per mod or per trust level, and never load binary chunks.
  - Luau is the only Lua dialect with a sandbox designed for hostile code.
  - PUC Lua and LuaJIT need hand-built sandboxes and have known bytecode escapes.
- **Determinism:** Luau has no integer subtype, since all numbers are doubles. Fixed-point i32 arithmetic would have to be emulated through doubles, which is exact up to 2^53 for integer ops but needs care with division. Lua 5.4 integers fit fixed-point better but lack Luau's sandbox.
- **piccolo** fits our pure-Rust and determinism ideals best, but it is unmaintained-looking and incomplete. Not a 2026 production choice.

### Gaps
- No up-to-date list of Luau sandbox CVEs was found.
- Luanti's current official `request_insecure_environment` text and its Lua version (LuaJIT vs 5.1) were not retrieved: the lua_api.md fetch was truncated and docs.luanti.org returned no content.
- No benchmark of mlua/Luau call overhead vs wasmtime was found.

---

## 3. Other options: Rhai, Rune, Koto, JavaScript, dynamic Rust libraries

### Takeaway
Rhai (1.27.0) and Rune (0.14.2) are pure-Rust embeddable languages with operation budgets and a no-panic or sandbox focus. Rhai has determinism-relevant features (`no_float`, `only_i32`, `decimal`). Rune now replaces Rhai in bevy_mod_scripting. JS engines are either heavy (deno_core/V8) or immature (boa 0.22). Dynamic Rust libraries give no sandbox at all: `abi_stable` explicitly assumes libraries "come from a benign source" and cannot unload them.

### Cited Findings

**Rhai**
- rhai 1.27.0 has these features ([docs.rs rhai](https://docs.rs/rhai/latest/rhai/)):
  - `sync` (`Send + Sync`)
  - `no_float`, `f32_float`, `only_i32` and `decimal` (Decimal as the float type under `no_float`)
  - `unchecked`, which disables all safety checks
  - `no_std`, nightly only
- Safety model ([Rhai book – Safety](https://rhai.rs/book/safety/index.html)):
  - Untrusted scripts should be limited in memory, CPU, time and stack. The DoS vectors listed are unbounded strings, arrays and maps, infinite loops, deep recursion and numeric overflow.
  - "Don't Panic" guarantee: any panic outside documented APIs is a bug.
  - `unchecked` makes host crashes easy, and `internals` opens attack vectors.

**Rune**
- Rune is "An embeddable dynamic programming language for Rust" with async/await, generators, "Host-controlled instruction budgets and memory limits", hot reloading and a stack-based bytecode VM. No benchmarks are given ([rune README](https://github.com/rune-rs/rune)).
- The latest crate is 0.14.2, from 2026-05-22 (crates.io).

**Koto, boa, deno_core**
- koto 0.16.1 (2026-01-05), boa_engine 0.22.0 (2026-08-28) and deno_core 0.414.0 (2026-12-07) are on crates.io. None of their docs were read, so there are no verified claims on their sandboxing or limits.

**Dynamic Rust libraries (`abi_stable`)**
- Rust's default ABI is unstable, so separately compiled libraries need an explicit stable layout. `abi_stable` checks layouts at load time ([abi_stable README](https://github.com/rodrimati1992/abi_stable_crates)).
- Limitations ([abi_stable README](https://github.com/rodrimati1992/abi_stable_crates)):
  - Unloading is unsupported and "extremely unlikely" to be added, so there is no hot reload.
  - Each `0.y.0` release has its own incompatible ABI.
  - The checks catch programming errors, not malicious code: the library assumes a benign source.
- The latest abi_stable release, 0.11.3, dates from 2023-10-12 (crates.io).

### Inferences
- A native dylib is equivalent to running arbitrary native code at full privilege. That is incompatible with "server exposed to the Internet, mods possibly sent to clients", and it gives no hot reload. Reject it, as Hytale and Minecraft effectively do by restricting code mods to trusted operators.
- Rhai with `only_i32` + `no_float` is the cheapest path to a deterministic, integer-only scripting language. It loses first-class Bevy integration, though: bevy_mod_scripting dropped Rhai in 0.24 (see section 4).
- JavaScript via V8 brings a large native dependency and JIT. Boa is pure Rust but has had no verified review here.

### Gaps
- The Rhai sandboxing chapter was not fetched, so the exact names of `set_max_operations`, `on_progress` and the size limits were not verified there; the safety overview only lists the categories.
- No independent performance comparison of Rhai, Rune, Koto, Luau and wasmi was found.
- `stabby` (72.1.16) was not investigated.

---

## 4. Bevy 0.20 integration (bevy_mod_scripting, Bevy/WASM crates, ECS access)

### Takeaway
bevy_mod_scripting 0.22.0 was the first release on Bevy 0.20; 0.24.0 (2026-11-12, `bevy ^0.20`) ships Lua (all mlua variants, including Luau) and Rune, and removed Rhai. Scripts reach the ECS through Bevy reflection: script systems, queries, observers, events and callbacks. For WASM, wasvy (0.0.11, Bevy 0.20, wasmtime 50) and oxeon (0.0.14, Bevy 0.20) exist but are pre-1.0, experimental crates.

### Cited Findings

**bevy_mod_scripting versions**
- Releases ([BMS releases](https://github.com/makspll/bevy_mod_scripting/releases)):
  - v0.22.0 upgraded to Bevy 0.20.
  - v0.23.0 added script observers, script-defined events and `run_script_callback`/`queue_script_callback`.
  - v0.24.0 upgraded mlua to 0.12, **removed the Rhai backend and added a Rune backend**, and added optional components, added/changed filters and disjoint queries.
  - Bevy 0.19 was v0.21.0 and Bevy 0.18 was v0.19.0.
- Dependencies and features from crates.io:
  - bevy_mod_scripting 0.24.0 depends on `bevy_app ^0.20` and optionally `bevy ^0.20`, `bevy_mod_scripting_lua` and `bevy_mod_scripting_rune`. 0.22.0 still had `bevy_mod_scripting_rhai`.
  - 0.24.0 features include `lua51`…`lua54`, `luajit`, `luajit52`, `luau`, `rune`, `unsafe_lua_modules`, `mlua_async` and per-Bevy-crate binding features such as `bevy_ecs_bindings` and `bevy_render_bindings`.

**How scripts reach the ECS**
- Scripts reach the world via reflection, so any `Reflect` type works without glue ([BMS book](https://makspll.github.io/bevy_mod_scripting/)).
- Scripts can define systems, components and events, and they run via script systems, observers or `RunScriptCallback`. Core callbacks are `on_script_loaded`, `on_script_reloaded` and `on_script_unloaded`, and scripts sharing a context share globals. The book also covers generated LuaLS definitions ([BMS book](https://makspll.github.io/bevy_mod_scripting/)).

**Pipeline and determinism**
- The loading pipeline processes attachments in order, and `tick_budget` counts steps, not time: "The budget counts steps, not time", so one slow callback can stall a frame ([BMS pipeline](https://makspll.github.io/bevy_mod_scripting/ScriptPipeline/pipeline.html)).
- Load and callback order are deterministic because the pipeline uses insertion-ordered maps ([BMS pipeline](https://makspll.github.io/bevy_mod_scripting/ScriptPipeline/pipeline.html)).
- Not deterministic: the frame in which an async asset load finishes, and Lua `pairs` order over string keys. BMS seeds `math.random` with 0 ([BMS pipeline](https://makspll.github.io/bevy_mod_scripting/ScriptPipeline/pipeline.html)).

**Bevy/WASM crates**
- wasvy is an "experimental modding engine" running sandboxed WASI components on wasmtime with hot reload. Version 0.0.11 depends on `bevy_ecs ^0.20` and `wasmtime ^50.0.1` ([wasvy docs.rs](https://docs.rs/crate/wasvy/latest); crates.io).
- oxeon is a Rust-like language compiled to Wasm and run in wasmtime; "the game controls which components they can see". Version 0.0.14 depends on `bevy ^0.20` ([oxeon docs.rs](https://docs.rs/oxeon); crates.io).
- The older bevy_wasm targets Bevy 0.10 (2023), is stale, and used a host/mod protocol with message passing ([bevy_wasm docs.rs](https://docs.rs/crate/bevy_wasm/latest)).

### Inferences
- BMS gives scripts reflective access to *any* `Reflect` component and resource, including render bindings. For an Internet-facing authoritative server that is the opposite of capability-based design: you would have to curate the bindings or disable the default binding features.
- A narrow, event/callback-shaped host API is easier to audit and to keep deterministic. Example: `on_block_broken(BlockPos, BlockId, PlayerId) -> Vec<Command>`, applied by our own Rust systems after validation. This fits the project's "client sends intents, server validates" invariants.
- BMS's Rhai removal is a supply-chain signal: a backend can disappear between minor versions, so pinning the scripting language to BMS couples you to its roadmap.
- WASM + Bevy crates (wasvy, oxeon) are 0.0.x and should not be depended on in 2026. A thin custom host layer over wasmtime is likely less risk.

### Gaps
- BMS gives no measured per-call boundary cost: neither reflection overhead nor the cost of a query through a script.
- BMS docs say nothing about sandboxing or limits for untrusted scripts.
- wasvy and oxeon maintenance, user base and security posture were not evaluated.

---

## 5. Determinism and prediction: predicted mod code vs server-only; what other games do

### Takeaway
Every precedent checked keeps mod *logic* authoritative on the server:
- Hytale: server-side Java plugins, explicitly "no client mods", and a planned sandboxed visual scripting layer.
- Minecraft: Paper plugins are server-only; Fabric mods usually need client installs.
- Roblox: client scripts render and send input; the server validates.
- Vintage Story is the exception: C# code mods run on both client and server, but they are trusted native code.

Running mod code inside the predicted simulation is technically possible with deterministic Wasm (fuel + NaN canonicalization + no relaxed SIMD + fixed memory), but nothing in the sources shows a game doing it.

### Cited Findings

**Hytale**
- Hytale's modding strategy post (Slikey, 2025-11-20) ([Hytale modding strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)):
  - Java server plugins "require programming skills and come with safety concerns".
  - "we don't intend to support any client mods".
  - The goal is to join a modded server "without downloading external mods or juggling client packs".
  - JSON data assets define blocks, items, NPCs, worldgen and loot.
  - Text scripting like Lua is ruled out in favour of visual scripting as a "sandboxed, safe environment for sharing logic".
  - Singleplayer runs a local server.
- CurseForge reports that Hytale Update 3 added server-side version checks for plugins and asset packs ([CurseForge](https://blog.curseforge.com/can-i-add-mods-to-a-hytale-server/)). This is secondary.

**Minecraft**
- Paper plugins run only on the server with an unmodified client. Fabric/Forge mods "usually have to be installed on the client too" ([techbloat explainer](https://www.techbloat.com/minecraft-server-mods-vs-plugins-explained.html), secondary).
- Fabric defines server-side mods as ones that run "exclusively on the server, without the need for a mod on the client" ([Fabric wiki](https://wiki.fabricmc.net/serverside-mods)).

**Vintage Story**
- One ModSystem instance exists on the server and one per client, and "any code that you put in `ModSystem.Start` will be run two or more times". The page was last verified for VS 1.19.8 ([VS wiki](https://wiki.vintagestory.at/index.php/Modding:Server-Client_Considerations)).
- Blocks, items and entities load server-side and are sent to clients ([VS wiki – engine](https://wiki.vintagestory.at/index.php/Modding:Understanding_the_VS_Engine)).
- Since 1.16, clients joining a modded server are prompted to download the required mods ([hosting/community pages](https://shockbyte.com/billing/knowledgebase/1086/)). This is secondary, and whether this covers C# DLLs was not confirmed.

**Roblox**
- "The client's role is to render the world and send user input to the server". "Never trust the client". In the server-authority model a client "can never report its own position or state". Clients predict and the server corrects ([Roblox security tactics](https://create.roblox.com/docs/scripting/security/security-tactics)).
- Replicated LocalScripts can be decompiled ([Roblox security tactics](https://create.roblox.com/docs/scripting/security/security-tactics)).

**Deterministic Wasm requirements**
- Making Wasm deterministic requires: no non-deterministic imports, NaN canonicalization, deterministic or disabled relaxed SIMD, deterministic growth, and fuel rather than epochs ([wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html)).
- wasmi claims deterministic execution ([wasmi README](https://github.com/wasmi-labs/wasmi)).

### Inferences
**Recommended split for this project.** Treat these as hypotheses for the ADR.
1. **Server-only behaviour mods (default).**
   - Mod hooks run in `game_server` and emit *commands* (set block, spawn entity, give item via the transactional path).
   - Results replicate like any other server state.
   - The client mispredicts briefly on, e.g., a block-break side effect and gets corrected. This is what Roblox, Hytale and Paper do.
2. **Shared/predicted mod code (later, only if needed).**
   - Mods would run inside `game_sim` on both sides.
   - This requires byte-identical modules on client and server, a deterministic runtime config (wasmi, or wasmtime with fuel + `cranelift_nan_canonicalization` + `relaxed_simd_deterministic` or relaxed SIMD off + no growable memory or a fixed reservation + `memory_init_cow` off), and an integer-only host ABI that mirrors the i32 fixed-point rule.
   - Fuel exhaustion would itself have to be part of the deterministic outcome: same fuel budget, same trap point.
   - Lua/Luau is a poor fit here because all its numbers are doubles and BMS documents `pairs` order as non-deterministic.
3. Client-side mods limited to data and cosmetics (UI, particles), never authority.

### Gaps
- No public source was found describing a shipped game that runs third-party mod code inside client-side prediction.
- Vintage Story's handling of code DLLs in auto-download, and any client-side sandboxing, were not confirmed.
- Roblox's internal determinism stance is undocumented officially.

---

## 6. Security: sandbox escapes, resource exhaustion, capability APIs, client-downloaded mods

### Takeaway
Wasm runtimes are not immune. wasmtime published 12 advisories on 2026-04-09, two of them critical sandbox escapes (Winch backend, and Cranelift on aarch64), and more ARM64 Cranelift escapes were reported in October 2026. Cranelift on x86-64 was unaffected by the April critical issues. Lua-level sandboxes have well-known bytecode escapes. DoS protection needs CPU limits (fuel/epoch/interrupt/instruction hooks) and memory limits, which Luau lacks by default. Trust models in precedents rely on operator-curated "trusted" lists (Luanti) or forbid client code entirely (Hytale).

### Cited Findings

**wasmtime advisories, 2026-04-09** ([Bytecode Alliance, 2026-04-09](https://bytecodealliance.org/articles/wasmtime-security-advisories))
- There were 12 advisories, fixed in 43.0.1, 42.0.2, 36.0.7 and 24.0.7.
- Critical sandbox escapes:
  - CVE-2026-34987 (Winch, 9.0)
  - CVE-2026-34971 (Cranelift aarch64 miscompiled heap access, 9.0)
- "Users of Cranelift on x86-64 were not affected by either".
- Other issues hit component-model string transcoding (OOB read/write, panics), Winch (`table.grow` masking, `table.fill` panic) and Cranelift x86-64 (`f64x2.splat` segfault or out-of-sandbox load, 4.1), plus pooling-allocator data leakage.
- 11 of the 12 were found with LLM-based tools. OSS-Fuzz has no aarch64 runners, so aarch64 is not continuously fuzzed.
- One Julia security mirror notes Spectre mitigations (on by default) reportedly block CVE-2026-34971 from affecting hosts ([JLSEC-2026-1360](https://security.julialang.org/advisories/JLSEC-2026-1360/)). This conflicts in emphasis with the critical rating; treat it as unverified.

**October 2026 ARM64 Cranelift reports (secondary)**
- News reports describe two more critical Cranelift sandbox escapes on ARM64 hosts, CVE-2026-115889 and CVE-2026-115893. One reportedly affects hosts already on 36.0.7, 42.0.2 or 43.0.1, and no exploitation was observed ([SOCRadar](https://socradar.io/blog/wasmtime-sandbox-escape-cranelift/), [SecNews](https://www.secnews.gr/en/743446/wasmtime-eypatheies-sandbox-escape/)).
- **These are secondary sources.** The Hacker News article returned 403 and the primary GHSAs were not read, so the CVE IDs and fixed versions should be verified on the GitHub advisories.

**Earlier wasmtime advisories**
- 2025 advisories were not escapes: CVE-2025-53901 is a host panic in WASI `fd_renumber` ([GitLab advisory](https://advisories.gitlab.com/cargo/wasmtime/CVE-2025-53901/)), and CVE-2025-62711 is a segfault with component resources that is "unlikely" to affect embeddings ([GitLab advisory](https://advisories.gitlab.com/cargo/wasmtime/CVE-2025-62711/)).
- wasmtime backports security fixes to all supported releases, including LTS releases for 24 months ([release policy](https://docs.wasmtime.dev/stability-release.html)).

**Lua sandboxes**
- Lua/LuaJIT bytecode escapes and the "sandbox at OS-process level" conclusion are covered in section 2 ([corsix](http://www.corsix.org/content/malicious-luajit-bytecode); [Lua manual](https://www.lua.org/manual/5.4/manual.html)).
- Luau rejects bytecode, but memory is unlimited by default and in-VM isolation is not guaranteed ([Luau sandbox](https://luau.org/sandbox)).
- Luanti trusted mods run "un-sandboxed at the same privileges as Luanti" ([Luanti docs – installing mods](https://docs.luanti.org/for-players/installing-mods/), via search snippet).

**Resource exhaustion controls**
- wasmtime: fuel, epochs and `StoreLimits` ([interrupting](https://docs.wasmtime.dev/examples-interrupting-wasm.html), [StoreLimitsBuilder](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html)).
- mlua: `set_memory_limit`, `set_interrupt` (Luau) and `set_hook` instruction counting ([mlua docs](https://docs.rs/mlua/latest/mlua/struct.Lua.html)).
- Rhai: operation, size and depth limits ([Rhai safety](https://rhai.rs/book/safety/index.html)).
- Rune: instruction budgets and memory limits ([rune README](https://github.com/rune-rs/rune)).
- piccolo: fuel plus gc-arena tracking ([piccolo README](https://github.com/kyren/piccolo)).

**Trust model for client-downloaded code**
- Hytale ships no client mods ([Hytale](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)).
- Roblox client scripts are visible and decompilable, and the server must validate everything; Device Trust does not fix weak server validation ([Roblox](https://create.roblox.com/docs/scripting/security/security-tactics)).
- Luau advises hosts to sign or encrypt bytecode to prevent tampering ([Luau sandbox](https://luau.org/sandbox)).

### Inferences
**Runtime configuration**
- Keep Cranelift on x86-64 in production and avoid Winch.
- Use the core-Wasm ABI or minimize component-model string transcoding: these were the 2026 hot spots.
- Pin a supported release line and subscribe to the GHSA feed. ARM64 servers or clients (Apple Silicon players) carry more wasmtime risk, and for client-side Wasm an interpreter (wasmi or Pulley) reduces the JIT miscompile surface.

**Defence in depth**
- Use a per-mod `Store` with `StoreLimits`, plus epoch deadlines on the server tick (wall clock) or fuel (deterministic).
- Give mods no WASI by default and capabilities only through explicit host functions.
- Run hooks off the tick thread or with a hard budget, which aligns with invariant 8 (nothing blocking in the tick).
- For Internet-exposed servers running third-party mods, consider out-of-process isolation as the Lua/LuaJIT literature recommends.

**Client trust model**
- If clients ever download mod code from servers, it must run in the same capability-less sandbox with no file or network access. Sign packages, and show the player a prompt as Vintage Story does.

### Gaps
- Primary GHSA text for the October 2026 CVEs was not retrieved.
- No wasmi CVE history was searched.
- No Luau, mlua or rhai RustSec advisory search was done.
- No data was found on Wasm Spectre-class risks for a game server specifically.

---

## 7. Mod packaging: manifest, versioning, dependencies, load order, namespacing, protocol compatibility

### Takeaway
Luanti's precedent is a small `mod.conf` with `name`, `depends` and `optional_depends`, plus mandatory `modname:thing` registration names enforced by the loader. Hytale reportedly added server-side version checks for plugins and asset packs. For native Rust plugins, ABI versioning is per release (`abi_stable`). Evidence on protocol-version compatibility schemes was thin in the sources read.

### Cited Findings
- Luanti `mod.conf` keys ([Luanti lua_api.md, raw](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)):
  - `name`
  - `title`/`description`
  - `depends`: "A comma separated list of dependencies", which must load first
  - `optional_depends`
  - `author`, `release` (ContentDB ID) and `textdomain`
- Luanti names must be `modname:<whatever>` with letters, digits and underscores, "to prevent conflicting names from corrupting maps", enforced by the mod loader. A leading `:` overrides another mod's item, and the overriding mod must depend on it ([Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)).
- Luanti load-order risk: trusted mods must load before untrusted ones, or the latter may intercept `request_insecure_environment` ([Luanti forum](https://forums.minetest.org/viewtopic.php?p=189655), older).
- Hytale has plugin categories "Packs, Plugins, Early Plugins", where early plugins run before the server starts. Update 3 added server-side version checks ([CurseForge Hytale FAQ](https://support.curseforge.com/support/solutions/articles/9000273178-hytale-modding), secondary).
- Extism has a manifest concept (an `extism-manifest` crate dependency) and an "XTP Bindgen schema tool" for plugin bindings ([extism README](https://github.com/extism/extism); crates.io deps).
- With the component model, WIT interfaces are the versionable contract between host and guest; WIT packages carry versions ([wit-bindgen README](https://github.com/bytecodealliance/wit-bindgen)). The detail on package versioning semantics was not verified.
- `abi_stable`: "each `0.y.0` and `x.0.0` release defines its own ABI" ([abi_stable](https://github.com/rodrimati1992/abi_stable_crates)).

### Inferences
- A manifest could carry `id` (namespace for `modid:thing`), semver `version`, `depends`/`optional_depends` with version ranges, `side` (server | client | both), `api_version` (the host ABI/WIT world version, distinct from the network `PROTOCOL_VERSION`), a content hash and a signature.
- Load order should be a topological sort of dependencies with a stable tie-break, such as sorting by id. This keeps load order deterministic, consistent with the no-HashMap-iteration invariant.
- Keep `PROTOCOL_VERSION` (wire format) separate from the mod host API version. Mods must never add network message variants; they ride on generic, versioned "mod event" payloads, if any. This is to be decided in an ADR.

### Gaps
- Not researched:
  - Vintage Story `modinfo.json` fields (side declaration and dependency syntax); the official page section is "TBA".
  - Hytale's plugin manifest format.
  - Fabric `fabric.mod.json` and NeoForge `mods.toml` as other precedents.
  - Any game that ties a mod API version to a protocol version.
- The content registry and data formats are explicitly out of scope; the other researcher covers them.
