---
status: Superseded by ADR-0050
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Modular content and voxel mods.md`)
---

# ADR-0013: Server-side Wasm mod scripts, on wasmtime, with a WIT contract (component model)

> Superseded by ADR 0050 on 2026-12-22: Luau is the one supported modder language behind this ADR's WIT contract, the runtime is chosen by a measured spike, and an epoch backstop joins fuel.

> Direction approved by the owner on 2026-12-07. The choice of the component model / WIT rather than a "core" ABI + postcard is **the owner's decision** of the same day. Status left at "Proposed": to be moved to "Accepted" after review.

## Context and problem statement

Data (ADR 0009 to 0012) is not enough for some mods: a block that explodes when broken, an item with a special use, a command. We need a runtime for **third-party code** on a server exposed to the Internet: isolated, bounded in CPU and memory, that breaks neither server authority (INV-01, INV-02) nor the tick (INV-09). We also need to choose the shape of the host ↔ mod contract, which will be a versioned public contract for mod authors.

## Decision drivers

- Isolation of hostile code and reliable CPU and memory limits.
- Determinism of the limits (a mod that exceeds its budget exceeds it at the same place in tests and in production).
- Languages accessible to mod authors, including C# for a developer coming from .NET.
- Typed and versioned host ↔ mod contract.
- Windows (development) and Linux (production) support, tracking of security fixes.

## Considered options

1. **wasmtime, contract in WIT (component model).**
2. wasmtime, hand-written "core" Wasm ABI, events and commands in postcard in linear memory.
3. wasmi (interpreter), "core" ABI.
4. mlua + Luau.
5. Rhai or Rune.
6. bevy_mod_scripting, extism, or dynamic Rust libraries (`abi_stable`).

## Decision

Chosen option: **1**.

- **Server side only.** Scripts run in `game_server` (`mods` module, extracted into a crate only if compile time requires it). Neither `game_client` nor `game_sim` depends on wasmtime. Mod code stays **out of client prediction**: a mod influences prediction only through declarative data (flags, later fixed-point properties) read by Rust systems of `game_sim`. An unpredicted scripted effect is corrected by replication after a round trip.
- **wasmtime, pinned LTS version.** The official policy: a major version on the 20th of each month, versions that are multiples of 12 are LTS supported for 24 months, the others for 2 months, security fixes backported to all supported versions. The targeted line is **48.x** (48.0.0 released on 2026-08-20). The table of current versions could not be read: 48 as LTS is **deduced** from the rule and from the fact that 48.0.11 and 36.0.24 were released on 2026-12-04 along with 50.0.4 and 51.0.1, while 49 no longer received a fix. To be confirmed in the release notes before adding it to `[workspace.dependencies]`. Deduced end of support: around August 2028; next expected LTS: 60.
- **Cranelift on x86-64, never Winch.** Cranelift and `x86_64-pc-windows-msvc` / `x86_64-unknown-linux-gnu` are Tier 1. The two critical escapes of 2026-04-09 targeted Winch and Cranelift aarch64; "not affected by either" for Cranelift x86-64. An aarch64 server (Tier 2, not continuously fuzzed) does not run mods without a new review.
- **Host ↔ mod contract in WIT (component model).** A versioned WIT package, in the repository (`wit/`, package name to be set), defines the mods' *world*: the mod's **exports** are hooks (for example `on-block-broken(pos, block, player) -> list<command>`), the **imports** are read-only host functions (`get-block`, `block-name`). The host generates its bindings with `wasmtime::component::bindgen!`, mods with wit-bindgen or a `componentize` tool. The WIT package version is the manifest's `api_version` (ADR 0011).
  - The WIT world uses **only integers** for simulation quantities (`s32` positions in 1/4096 of a block, ADR 0007): no `f32`/`f64`, to keep the door open to predicted Wasm.
  - The host ↔ mod contract does not use postcard: serialisation there is the component model's canonical ABI. ADR 0004 remains the rule on the network wire.
- **No real WASI.** No capability (files, network, wall clock, system randomness) is provided. `WasiCtxBuilder::new()` from `wasmtime-wasi` is **not** used as is: by default it gives the host's clocks and unseeded randomness. Yet the toolchains of several languages produce components that import WASI 0.2 (componentize-dotnet for example adds `wasi:cli/environment`). The host can therefore provide **stubs** for a short list of interfaces set at step D2: empty environment, outputs redirected to the log with a cap, clock derived from the `Tick`, seeded randomness. Any other import makes instantiation fail: the mod is disabled and the error logged.
- **Limits**:
  - one `Store` per mod, with explicit `StoreLimits` (`memory_size` is unlimited by default; 64 MiB proposed), and `trap_on_grow_failure`;
  - **fuel** per hook call (`consume_fuel`, disabled by default): deterministic, without a timer thread; no epochs (based on real time);
  - a **total budget per tick**; beyond it, the remaining calls are deferred to the next tick;
  - a maximum number of commands per call.
- **"Events in, validated commands out" API.** A mod never modifies the state directly: it returns commands (`set-block`, later `spawn-entity`, `give-item`). Server Rust systems validate them like client intents (world bounds, block name existing in the registry, caps) then apply them through the existing paths; items go through the transactional path (INV-08).
- **A trap never makes the server panic.** Fuel exhausted, memory exceeded, unreadable value or rejected import: the mod is disabled and the incident logged (INV-03).
- **Precision of INV-09**: a fuel-bounded hook call is pure computation, without I/O; it is allowed in the tick under the per-tick budget. Heavy work (worldgen) goes outside the tick. Modules are compiled at startup, never in the tick.
- **Later, if needed**: mod code shared and executed in prediction (`game_sim`) requires **its own ADR** (exception to INV-17, byte-identical modules included in the content hash, deterministic runtime, integer ABI, identical fuel trap point).

> Summary: in the context of an authoritative server exposed to the Internet that must run third-party mod code, facing the risks of escape, denial of service and bypassing authority, we choose server-side wasmtime (Cranelift x86-64, pinned LTS, no real WASI, fuel and `StoreLimits` per mod) with a WIT "events in, validated commands out" contract, to get a typed and versioned contract open to several languages, accepting still-young guest tooling, the attack surface of the component model's transcoding and closing off the wasmi path for possible prediction.

### Consequences

- Positive: typed contract versioned by WIT, bindings generated on both sides instead of a hand-written ABI.
- Positive: mods writable in Rust, C/C++, C# (native AOT), Go and MoonBit via wit-bindgen, in JavaScript via componentize-js and in Python via componentize-py.
- Positive: mods stay within the authority model already checked by the `server-authority-review` skill.
- Negative: young and uneven guest tooling:
  - componentize-dotnet describes itself as "under heavy development", depends on prerelease packages and the .NET 10+ SDK, and produces WASI 0.2 components;
  - MoonBit "is still evolving"; the TinyGo generator is no longer maintained (migrate to Go); Java support has been removed;
  - Python and JavaScript components embed an interpreter (size and cost not measured);
  - wit-bindgen is at 0.x (0.64.0), hence subject to breaking changes.
- Negative: attack surface specific to the component model. On 2026-04-09, four moderate advisories targeted it (string transcoding: CVE-2026-34941, CVE-2026-35195, CVE-2026-34942; lifting a `flags` value: CVE-2026-34943). Hence pinning an LTS and tracking GHSA advisories.
- Negative: wasmi, the natural fallback for predicted Wasm, does not mention the component model in its README. Predicting mod code would therefore go through wasmtime in deterministic mode on the client, or through a separate "core" ABI: to be decided in the dedicated ADR.
- Negative: fuel overhead and the cost of a host ↔ mod call not quantified in the sources: to be measured.
- Code and agents:
  - new dependency `wasmtime` (and possibly `wasmtime-wasi` for the stubs) in `[workspace.dependencies]`, `cargo deny check`, at step D1;
  - new invariant INV-17 (mod code on the server side only, never code to the client, validated mod commands) and precision of INV-09 in `docs/INVARIANTS.md`;
  - terms "component model", "WIT", "WASI", "fuel", "hook", "mod command" in `docs/GLOSSARY.md`;
  - Rust target for guests (`wasm32-wasip2`, Rust ≥ 1.82 according to wit-bindgen) to be validated before adding it to `rust-toolchain.toml` (step D4).

### Confirmation

- Test guests (step D2): infinite loop → fuel exhausted; memory bomb → limit; disallowed WASI import → instantiation rejected; invalid value → rejection; the server never panics.
- Headless app (step D3): an "explosive block" mod modifies the world; command outside the world rejected; per-tick budget exceeded → calls deferred; `reviewer` review.
- `cargo xtask deps-check` (to be extended): neither `wasmtime` nor `wasmi` in `game_client` or `game_sim`.
- `cargo deny check` on the pinned version; upgrade on every wasmtime GHSA advisory.
- To be called into question if a targeted guest language cannot produce a component without real WASI imports, if the C# tooling stays unusable, or if the per-call cost makes the per-tick budget untenable.

## Pros and cons of the options

### 1. wasmtime + WIT
- Pro: Tier 1 component model in wasmtime; typed and versioned contract; multi-language; Windows Tier 1; LTS policy.
- Con: young guest tooling; string transcoding, the hot spot of the 2026 advisories; no wasmi.

### 2. wasmtime + "core" ABI + postcard
- Pro: consistent with ADR 0004; avoids the component model's transcoding; keeps the wasmi door open.
- Con: ABI and serialisation to write and version by hand; an SDK to provide for each guest language, so in practice Rust only.

### 3. wasmi
- Pro: deterministic interpreter, two external audits, built-in fuel.
- Con: slower than a JIT, no component model mentioned: we fall back on option 2.

### 4. mlua + Luau
- Pro: the only Lua dialect whose sandbox targets hostile code, a language known to modders.
- Con: sandbox "not formally proven", unlimited memory by default, isolation within a single VM not guaranteed, numbers as `f64`; depends on C/C++ code.

### 5. Rhai / Rune
- Pro: pure Rust, operation budgets, Rhai `only_i32` + `no_float`.
- Con: a single scripting language, no multi-language tooling; Rhai removed from bevy_mod_scripting in 0.24.

### 6. bevy_mod_scripting, extism, dylibs
- bevy_mod_scripting: reflective access to any `Reflect` component, the opposite of a capability-based API.
- extism 1.41.0: depends on `wasmtime ^49`, behind on security fixes.
- `abi_stable`: no isolation ("a benign source"), no unloading. Rejected.

## Open points and references

- **To verify**: LTS 48 in the "Current Versions" table of the release policy (deduction above).
- **To verify** on a prototype (step D2): fuel and `StoreLimits` apply to component instances as to "core" modules (same `Store`), which the `wasmtime::component` page does not say.
- Exact list of tolerated WASI stubs and behaviour of each toolchain (Rust `wasm32-wasip2`, componentize-dotnet, componentize-py with `--stub-wasi`, componentize-js): to be established at step D2.
- Name and first version number of the WIT package; compatibility policy (a single major version supported at a time at first).
- Cranelift ARM64 escapes of October 2026 (CVE-2026-115889, CVE-2026-115893): secondary sources only, primary GHSAs not read.
- Verified on 2026-12-07: release policy and tiers on docs.wasmtime.dev (*stability-release*, *stability-tiers*); advisories of 2026-04-09 on bytecodealliance.org; crates.io versions (wasmtime 51.0.1, 48.0.11, 36.0.24; wasmtime-wasi 51.0.1; wit-bindgen 0.64.0; wasmi 2.0.5); wit-bindgen README (languages, `wasm32-wasip2`, Rust ≥ 1.82); componentize-dotnet and componentize-py READMEs; docs.rs `wasmtime::component` and `WasiCtxBuilder` (51.0.1).
- Report `reports/Modular content and voxel mods.md` and notes `research_notes/Modular content and voxel mods/scripting_runtimes.md`.
