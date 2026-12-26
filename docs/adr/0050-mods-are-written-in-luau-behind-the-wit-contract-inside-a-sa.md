---
status: Accepted (2026-12-22)
date: 2026-12-22
decision-makers: project owner
consulted: Claude agent (research `reports/Modding language and platform design.md`, notes `research_notes/Modding language and platform design/`)
---

# ADR-0050: Mods are written in Luau, behind the WIT contract, inside a sandbox with deterministic budgets

> Accepted by the owner on 2026-12-22. Supersedes ADR 0013 (Proposed, never built). What ADR 0013 decided and this one keeps is listed under "Decision"; what changes is the modders' language, the runtime choice (now made by a measured spike), the CPU limit and four rules ADR 0013 left out.

## Context and problem statement

The owner's goal (2026-12-22) is a platform where someone can do almost everything without writing much Rust. ADR 0013 chose wasmtime with a WIT component-model contract, partly because "mods [are] writable in Rust, C/C++, C#, Go, MoonBit, JavaScript and Python". The research of 2026-12-22 found that no shipped game offers modders a choice of languages through Wasm, that the non-Rust guest toolchains still call themselves experimental (ComponentizeJS: "no guarantees ... breaking changes may be made"; componentize-dotnet: "under heavy development"; wit-bindgen 0.x with a breaking minor about once a month), and that a JavaScript mod embeds about 8 MB of engine and a Python hello world was reported at 35 MB. ADR 0013's own exit clause ("if the C# tooling stays unusable") is met. It also found wasmtime advisories in 2026 that hit ADR 0013's exact configuration, including fuel-accounting bypasses. The language and the runtime need deciding before phase 6 (mods) starts.

## Decision drivers

- A modder writes a text file and the server loads it: no toolchain, typed autocomplete, an existing audience.
- Hostile or buggy mod code never crashes, stalls or escapes a server of 1,000 players (INV-02, INV-09, INV-17).
- CPU and memory limits that trip at the same place in a modder's test and on the server.
- One documentation effort for a solo developer, not one per guest toolchain.
- A contract stable across engine updates, so mods survive them.

## Considered options

1. **Keep ADR 0013**: any wit-bindgen or componentize language as a Wasm component.
2. **Luau as the one supported language, behind ADR 0013's WIT contract; the runtime (Luau compiled to Wasm under wasmtime, or native Luau through mlua) chosen by a measured spike.**
3. **Native Luau through mlua only**, no Wasm.
4. **Rhai** (pure Rust, embedded).
5. **TypeScript or JavaScript components** (ComponentizeJS).

Versions checked on crates.io and the projects' release pages by the research of 2026-12-22: wasmtime 52.0.0 (2026-12-21; LTS lines 36.x and 48.x receiving the 2026 backports), wit-bindgen 0.64.1, mlua 0.12.3 (2026-11-22), luau-lsp 1.71.0 (2026-12-13), rhai 1.27.0.

## Decision

Chosen option: **2**.

**Kept from ADR 0013**: mod code runs on the server only, never in `game_client`, never in `game_sim` or prediction (INV-17); one versioned WIT world is the contract, with integers only for simulation quantities (ADR 0007); no real WASI capability; "events in, validated commands out": a hook returns commands that server systems validate like client intents and apply through the existing paths, items through the transactional path (INV-08); a per-hook budget, a per-tick total budget (calls beyond it deferred to the next tick) and a cap on commands per call; a trap disables the mod and is logged, never a server panic (INV-03); modules and scripts are loaded at startup or on a reload between ticks, never compiled in a tick.

**Changed**:

1. **Luau is the one supported modder language.** Rust components on the same WIT world are the power tier (the core team, engine-level mods). Other component languages may work and are unsupported.
2. **The runtime is chosen by spike S0** (roadmap phase 6) and recorded as an amendment of this ADR, between: (a) **the Luau VM compiled to Wasm, packaged by the engine as one component** that exports the mod world and loads each mod's `.luau` sources as data, one Store per mod with `StoreLimits` and fuel (two walls: Luau's sandbox inside wasmtime's); (b) **native Luau through mlua**: `sandbox(true)`, one VM per mod, `set_memory_limit`, interrupt counting on a pinned Luau version, process isolation as planned hardening. (a) is preferred; (b) is chosen if S0 shows (a)'s interpreted cost does not fit the per-tick budget on representative hooks at the hook load of a 1,000-player load test. Either way the WIT world, the definition files, the documentation and the modders' code stay the same.
3. **CPU limit**: fuel for the deterministic budget, **plus an epoch backstop** that only trips when a fuel-accounting bug lets a guest run on; Wasm proposals the mods do not need are disabled (exceptions, GC, function references, threads, relaxed SIMD); host functions are charged by their cost; every host allocation made for a guest is bounded by the API itself (neither `StoreLimits` nor a Luau memory limit sees it). wasmtime stays pinned to LTS 48 and is patched within days of each advisory batch.
4. **One source for the API**: a Rust description of the API generates the WIT package, the Luau definition file for luau-lsp, and the reference documentation. The script API is versioned with semver, separately from the content format (`pack.ron`) and the wire format (`PROTOCOL_VERSION`); experimental modules are refused unless `server.ron` opts in.
5. **State and reload**: each mod has a host-owned, persisted state store (Factorio's `global`); hooks are registered through the host, so a reload clears them all; code is never serialized.
6. **Script parameters** (ADR 0033's open choice for `script(id, params)`): a RON schema file in the pack, validated before blocks load, the same for both tiers.

> Summary: in the context of a moddable platform whose owner wants almost everything doable without much Rust, facing guest toolchains that are still experimental and a sandbox whose budget mechanism had bypasses in 2026, we decided for Luau as the one modder language behind ADR 0013's WIT contract, with the runtime chosen between Luau-in-Wasm and native mlua by a measured spike, to give modders a no-build typed language and the server deterministic, bounded mod execution, accepting interpreted speed for mods and a porting effort for the Wasm packaging.

### Consequences

- Positive: modders save a `.luau` file and get typed completion from a generated definition file; Roblox, Luanti and Factorio scripters already know the language; one language to document and test.
- Positive: the contract, the budgets and the validation of commands are unchanged from ADR 0013, so the authority model and the `server-authority-review` checklist apply as they were.
- Negative: no choice of language for modders; TypeScript users wait for a later TypeScript-to-Luau path (roblox-ts compiles to `.luau`; not evaluated here).
- Negative: interpreted Luau is slower than a compiled component (on the one interop benchmark found, wasmtime ran about 4.4 times faster than native Luau); packaging Luau as a component is undocumented work; native Luau puts a C++ VM inside the server process.
- What changes for agents or the code: INV-17's text and check name ADR 0050 and the Luau runtime (`cargo xtask deps-check` to reject `wasmtime`, `wasmi` and `mlua` in `game_client` and `game_sim`, to add with the runtime); INV-09's mod-hook clause speaks of a budget-bounded hook; `docs/ARCHITECTURE.md` (the `mods` module, `wit/`) and `docs/GLOSSARY.md` ("Mod / script", "Luau") updated; the roadmap's phase 6 starts with S0.

### Confirmation

- S0's measurements, recorded in `perf/budgets.json` and the research note: per-call cost (component call with a realistic event and command list, core call, mlua call), fuel overhead against epochs and no metering on wasmtime 48, Luau-in-Wasm against native Luau on Mossholm hooks, memory and instantiation per mod, the trap point of the same script on Windows and Linux, the hook load in `cargo xtask load-test`, reload latency, build time and binary size of the runtime.
- A hostile-guest suite (infinite loop, memory bomb, fuel-amplification patterns, oversized host results, disallowed imports): each is stopped, the mod disabled, the server never panics.
- `luau-lsp analyze` against the generated definition file passes on the example mod in `cargo xtask ci`.
- Called into question if: S0 shows neither runtime fits the per-tick budget at the 1,000-player hook load, or Luau's trap point differs between Windows and Linux for the same script under the chosen runtime.

## Pros and cons of the options

### 1. Keep ADR 0013 (any component language)
- Pro: compiled speed; typed contract; no interpreter to port.
- Con: every guest path except Rust is experimental and re-pins monthly; megabytes per JS or Python mod; no shipped game chose it; documentation split across toolchains.

### 2. Luau behind the WIT contract, runtime by spike
- Pro: no build step, typed completion, the largest game-scripting audience; keeps the contract and the deterministic budgets; the runtime can change without touching mods.
- Con: a spike before any mod runs; interpreted speed; the Wasm packaging of Luau is new work.

### 3. Native Luau only
- Pro: the fastest Luau; mature host crate; Roblox runs it at scale.
- Con: a C++ VM in the server process with no disclosure flow; the interrupt is coarse and a long native call evades it; trap points reproducible only on one pinned build. Kept as option 2's fallback.

### 4. Rhai
- Pro: pure Rust, deterministic `max_operations`.
- Con: no modder audience; its LSP calls itself experimental; about 41 times slower than wasmtime on the interop benchmark; per-container caps only, no total memory cap.

### 5. TypeScript or JavaScript components
- Pro: the largest general audience and editor ecosystem.
- Con: an experimental toolchain, about 8 MB of engine per mod, no source-level debugger.

## Open points and references

- The owner's open choices: the S0 thresholds (per-tick mod budget in µs, memory per mod); whether a TypeScript-to-Luau path is offered later.
- Data-driven UI for mods (screens as pack layouts on ADR 0025's `Ui` channel) is a separate decision: roadmap step U0, its own ADR.
- Research: `reports/Modding language and platform design.md` (sections "No shipped game lets modders pick any language through Wasm" and "Isolation and deterministic budgets argue for running Luau inside wasmtime"); earlier research `reports/Modular content and voxel mods.md`.

## Amendment (2026-12-26): the Luau VM in Wasm under wasmtime (step S0)

Accepted by the owner on 2026-12-26, on the measures of `docs/specs/scripting.md`.

**Decided.**

- Decision 2: the runtime is (a), the Luau VM compiled to Wasm and run by wasmtime 48.
- Decision 3: the **exception-handling proposal is allowed**. Luau raises its errors as C++
  exceptions, and no build of it for Wasm does without them. wasmtime takes its `gc` and `gc-drc`
  features for it: the collector that frees exceptions, since the one that frees nothing peaked at
  307 MB over ten million errors, against 64 MB. The other proposals listed stay unwanted; the
  spike did not turn them off one by one, so S2 does and checks that the guest still loads. The
  epoch backstop is what covers a new fuel-accounting bug in exceptions (CVE-2026-115390 was one).
- The tick budget is counted on the hooks of the world (blocks first). **Screen hooks have a
  budget of their own**: one that fills sixteen values costs 12 µs, five to ten times a block
  hook, and a game opens far fewer screens than it breaks blocks.

**Known when deciding.** On the mix measured, one call in three opening a screen, 667 calls a
tick cost 3.7 ms in (a) and 4.1 ms in (b), over the 2 ms proposed for both: the condition above
that calls this decision into question was met as written. With the two block hooks only, the
same calls cost about 1.7 ms in (a), computed from the single calls and not measured. (b) reloads
a large mod faster (12 ms against 42) and adds 1.8 MB to the server against 13 MB and a 2.2 MB
guest; (a) keeps the two walls, and calls block hooks faster.

**What follows.** S2 sets the budgets of both kinds of hook and puts their numbers in
`perf/budgets.json`; its guest asks its host for no WASI interface (the spike's asks for 16
through its C library). A mod is loaded and reloaded off the tick. S3 repeats the tick measure in
`cargo xtask load-test`. The stopping point on Windows is still to be measured.

**Called into question if** the load test shows the block hooks of 1,000 players over their
budget, or a flaw of the exception proposal cannot be patched within days.

## Amendment (2026-12-26): the runtime's crate and its committed guest (step S2)

Proposed; the owner approved on 2026-12-26 adding wasmtime and committing the built guest.

**Decided.**

- The runtime is its own crate, `game_script`, server side, without Bevy: it loads sources,
  takes events and gives back commands, so a test or a tool runs scripts without a server.
- The guest is **committed built** (`crates/game_script/guest/mossholm.wasm`), with the hash of
  what it was built of: nobody needs a C++ toolchain to build the game. `cargo xtask
  script-guest` builds it again (`tools/script_guest`, wasi-sdk) and a test fails on a stale one.
  The alternative, building it in a `build.rs`, would have made every clone and the CI install
  wasi-sdk.
- The contract gains `load`'s answer (what the script hears, so that a mod that listens to
  nothing is never called), the modules it may use, and `log`, which `print` writes to.

**Consequences.** The repository carries a binary that changes with each Luau release; its
licences are beside it (`guest/LICENSES`, taken into the game's archive). The guest is trusted
for nothing: the host holds the limits itself.

## Amendment (2026-12-26): what a mod keeps (step S3b)

Proposed.

**Decided.** Point 5's store is one key and value store per pack, held by the runtime, its values
written and read by the guest as bytes that start with a format number. Changes are made at once
and undone if the event fails. They are saved in the tick's batch, in the transaction of the
blocks and items of the same events, in a `mod_data` table read whole at start-up.

**Rejected.** A command judged after the handlers (two events of one tick would read the same
count). The server reading the values (the database would depend on what a mod keeps). A store a
script rather than a pack (renaming a file would lose its data).

**Accepted cost.** All of a world's mod data sits in memory: bounded per pack, but not paged.
A store per player or per place, read on demand, would be another decision.

