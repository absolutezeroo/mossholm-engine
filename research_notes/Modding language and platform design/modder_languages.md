# Modder-facing scripting language for Mossholm server mods (state as of 2026-12-22)

Scope: which language a modder writes server-side mod logic in, judged from the modder's side (accessibility, tooling, maturity), for a Rust host (Bevy 0.20 headless server, wasmtime per ADR 0013 "Proposed"). Candidates: Wasm component guests (Rust, C#, JS/TS, Python, Go, MoonBit, AssemblyScript), Luau via mlua, Lua 5.x/LuaJIT via mlua, Rhai, Rune, hybrids.

Source-quality note: the web search tool returns AI summaries; facts below were taken from primary pages (crates.io API, GitHub READMEs, luau.org, bytecodealliance.org, hytale.com, Factorio/Luanti docs) wherever possible. Items backed only by secondary blogs or by small third-party repos are flagged.

## 1. Version, cadence, maintenance and breaking changes ahead (per candidate)

### Takeaway
The host side is healthy everywhere (wasmtime 52, wit-bindgen 0.64, mlua 0.12.3, Rhai 1.27). The guest side splits sharply: Rust guests are mature, but componentize-js, componentize-dotnet and componentize-py still call themselves experimental, and WASI 0.3 / component-model async (ratified June 2026) is still landing in the non-Rust guest toolchains. Luau ships continuously from Roblox; Rune is slow (one release in 2026); AssemblyScript has no component model support.

### Cited Findings
**Wasm host / Rust guest**
- wasmtime newest is 52.0.0 (2026-12-21); 52.0.0-rc.1 on 2026-12-05, plus patch releases of 51, 50, 48 and 36 on 2026-12-17 (so several LTS-style branches get security patches at once). — [crates.io wasmtime](https://crates.io/api/v1/crates/wasmtime)
- wit-bindgen is still 0.x: 0.64.1 (2026-12-11), 0.64.0 (2026-12-02), 0.63.0 (2026-10-14), 0.62.0 (2026-09-10), 0.61.0 (2026-08-24), 0.60.0 (2026-07-22), 0.59.0 (2026-07-07). That is about one minor (semver-breaking under 0.x) release per month; 435M total downloads. — [crates.io wit-bindgen](https://crates.io/api/v1/crates/wit-bindgen)
- WASI 0.3.0 was ratified on 2026-06-11 and rebases WASI onto component-model async primitives (`stream<T>`, `future<T>`, `async func`), replacing the WASI 0.2 `pollable` pattern. Wasmtime 45 ran the release candidate; Wasmtime 46 ships WASI 0.3.0 with component-model async on by default. The article says programs compiled for 0.3.0 keep working, 0.3.x patch releases are planned every two months, and points to a separate "Road to Component Model 1.0" without dates. — [Bytecode Alliance, WASI 0.3 Launched (2026-06-11)](https://bytecodealliance.org/articles/WASI-0.3)
- Same article: async guest bindings for Python (componentize-py), JavaScript (componentize-js), C# and C are "in progress"; Go has a WASI 0.3 example via componentize-go; Rust (wit-bindgen) has a working async example; MoonBit is not mentioned. — [Bytecode Alliance](https://bytecodealliance.org/articles/WASI-0.3)
- Secondary blogs date "WASI 0.3" to February 2026 / Wasmtime 37; those were previews, not the ratified release. — [progosling digest](https://progosling.com/en/dev-digest/2026-02/wasi-0-3-wasmtime-37-native-async); contradicted by [Bytecode Alliance](https://bytecodealliance.org/articles/WASI-0.3)

**JS / TS guests**
- ComponentizeJS README: "no guarantees are provided for stability or support and breaking changes may be made in future." The engine is SpiderMonkey through StarlingMonkey; the embedding is about 8 MB. Imported functions must be synchronous until component-model async lands; pure components (all features off) trap instead of reporting errors. — [ComponentizeJS GitHub](https://github.com/bytecodealliance/ComponentizeJS)
- componentize-js releases: v0.23.0 (release PR merged 2026-09-21) and v0.24.0 (release PR 2026-11-25). — [PR #354](https://github.com/bytecodealliance/ComponentizeJS/pull/354); [PR #363](https://github.com/bytecodealliance/ComponentizeJS/pull/363)
- A March 2026 wasmCloud community call reported componentize-js "mid-rewrite to Rust with wit-dylib". I could not confirm that the rewrite shipped. — [wasmCloud community meeting 2026-03-18](https://wasmcloud.com/community/2026-03-18-community-meeting/)
- Alternative JS componentizer: componentize-qjs 0.4.0 (crate + CLI + npm, Apache-2.0, GitHub account andreiltd) embeds QuickJS through rquickjs and snapshots the initialized JS state with Wizer, so startup is paid at build time. It has `--opt-size` / `--minify`, a `--sync` mode for hosts without component-model async, and `u64`/`s64` limited to 2^53. — [componentize-qjs README on docs.rs](https://docs.rs/crate/componentize-qjs/0.4.0/source/README.md)

**C# guest**
- componentize-dotnet README: "All the underlying technologies are under heavy development and are missing features." It needs the .NET 10+ SDK and NativeAOT-LLVM from the `dotnet-experimental` NuGet feed, with LLVM packages listed only for linux-x64 and win-x64 (macOS not mentioned). The first build downloads the WASI SDK ("a few minutes"); later builds take seconds. Known errors: "cabi_realloc" (needs `IlcExportUnmanagedEntrypoints`), "imports wrong type" (wasmtime version mismatch; one note pins wasmtime v23.0.2). — [componentize-dotnet GitHub](https://github.com/bytecodealliance/componentize-dotnet)

**Python guest**
- componentize-py latest on PyPI is 0.26.0 ("Tool to package Python applications as WebAssembly components"). I could not read its upload date. — [PyPI JSON](https://pypi.org/pypi/componentize-py/json)

**Go, MoonBit, AssemblyScript**
- The component-model book lists C/C++, C#, Dart, Go, JavaScript (jco), Python (componentize-py), Rust, MoonBit and WAT, and says "The level of support varies across languages." AssemblyScript is not listed. — [Component Model book, language support](https://component-model.bytecodealliance.org/language-support.html)
- AssemblyScript publicly objected to the component model's direction (2022 "Standards objections" page). I found no evidence of WIT or component support. — [AssemblyScript standards objections](https://assemblyscript.org/standards-objections.html); [AssemblyScript status](https://assemblyscript.org/status.html)
- Extism, a non-component Wasm plugin framework, does support AssemblyScript among its 8 PDKs (Rust, JS, Go, Haskell, AssemblyScript, C, Zig, .NET). — [Extism PDK docs](https://extism.org/docs/concepts/pdk)

**Luau / Lua via mlua**
- mlua newest is 0.12.3 (2026-11-22); 0.12.2 (2026-10-03), 0.12.1 (2026-08-29), 0.12.0 (2026-07-05), rc.1 2026-04-21. 10.7M total downloads, 3.8M recent. — [crates.io mlua](https://crates.io/api/v1/crates/mlua)
- mlua release notes: Lua 5.5 behind `lua55` (5.5.1 since 0.12.1). Luau is tracked closely (0.705 → 0.736 → 0.740 → 0.747+ across 2026 releases). 0.12.3 adds `Lua::set_interrupt_oneshot` for Luau and removes Luau integer64 support. 0.12.0 brought `#[derive(UserData)]`, `#[mlua::userdata_impl]`, require-by-string improvements and `Lua::set_jit_options` for the Luau JIT inliner, and requires Rust 2024 edition. Breaking API changes happened in 0.12.0 and 0.12.2. — [mlua releases](https://github.com/mlua-rs/mlua/releases)
- Luau 2026 recap (2026-12-18): the new type solver is now the default in `luau-analyze`. `declare class` is being retired in favour of `declare extern type` (affects host definition files). New in 2026: `if local` / `if const` bindings, `export` with frozen modules and cyclic requires, `coroutine.finally`, read-only indexers, `math.isnan`. Classes are still experimental. Lute 1.0 (standalone runtime with test runner, linter and type checker) shipped 2026-04-16. — [Luau Recap 2026: Language](https://luau.org/news/2026-12-18-luau-recap-language-2026/)
- Roblox moved the new type solver out of Studio Beta on 2026-01-07; the old solver stays available through 2026. — [Roblox DevForum, New Type Solver general release](https://devforum.roblox.com/t/general-release-luau%E2%80%99s-new-type-solver/4084991)
- luau-lsp 1.71.0 (2026-12-13) syncs to Luau 0.750 and flags the new-solver default as breaking (`--flag:LuauSolverV2=false` restores the old one). A nightly release runs every day. — [luau-lsp 1.71.0](https://github.com/JohnnyMorganz/luau-lsp/releases/tag/1.71.0); [luau-lsp README](https://github.com/JohnnyMorganz/luau-lsp)
- Homebrew packaged luau 0.748 (date not verified). — [Homebrew PR](https://github.com/Homebrew/homebrew-core/pull/326966)

**Rhai, Rune**
- Rhai newest is 1.27.0 (2026-10-21); 1.26.1 (2026-09-10), 1.26.0 (2026-08-25), 1.25.1 (2026-05-29), 1.25.0 (2026-05-24), 1.24.0 (2026-01-19). 17.8M total downloads. Stable 1.x. — [crates.io rhai](https://crates.io/api/v1/crates/rhai)
- Rune newest is 0.14.2 (2026-05-22); before that 0.14.1 (2025-09-14), 0.14.0 (2025-04-19). 210K total downloads. Still 0.x and slow-moving. — [crates.io rune](https://crates.io/api/v1/crates/rune)

**Bevy ecosystem**
- bevy_mod_scripting 0.24.0 (2026-11-12), "Multi language scripting in Bevy", 51.5K total downloads. — [crates.io bevy_mod_scripting](https://crates.io/api/v1/crates/bevy_mod_scripting)
- Its docs list Lua 5.1–5.4, LuaJIT and Luau (all through mlua) plus Rhai; Rune is "temporarily on hold" after the crate rewrite; WASM targets are not supported. — [docs.rs bevy_mod_scripting](https://docs.rs/bevy_mod_scripting/latest/bevy_mod_scripting/); [lib.rs](https://lib.rs/crates/bevy_mod_scripting)

### Inferences
- The guest-side Wasm contract still moves under you: wit-bindgen breaks roughly monthly (0.x), WASI 0.3 async bindings are unfinished for JS/Python/C#, and component-model 1.0 has no date. Every mod SDK built on it in 2027 needs regular re-pinning of toolchains that modders install.
- The Luau stack is the opposite: one host crate (mlua) and a language versioned by Roblox with strong backward-compatibility pressure (millions of live Roblox experiences). Breaking changes there touch the Rust host (mlua API) and the definition-file syntax (`declare extern type`), not modders' scripts.
- Rune is not a credible "official language" choice for a platform: low adoption, slow releases, dropped from bevy_mod_scripting.

### Gaps
- The exact componentize-py 0.26.0 release date and componentize-dotnet's current NuGet version (the GitHub page shows no releases).
- Whether the componentize-js Rust/wit-dylib rewrite shipped, and the current StarlingMonkey version.
- MoonBit's component support status in late 2026 (only listed by the book, no maturity statement).
- The componentize-go version and whether it supersedes TinyGo + wit-bindgen-go.

## 2. Guest toolchain friction for a non-Rust modder (install, build, artifact size, compile time, debugging, errors)

### Takeaway
Embedded scripts (Luau, Lua, Rhai) have zero build friction: the modder saves a text file and the server loads it, so hot reload is natural. Every Wasm guest needs a per-language toolchain plus a build step. Interpreted guests (JS, Python) embed a whole interpreter in each component (about 5–8 MB for SpiderMonkey JS, about 17–35 MB for Python), and the debugging story is weak (ComponentizeJS emits no DWARF).

### Cited Findings
- **JS (componentize-js)**: about 8 MB engine embedding per component; another fork cites about 5 MB; a Zulip report gives about 8 MB for a two-number adder. `debugBuild` includes only the names section, not DWARF, "due to lack of support in Node.js for these debugging workflows." Optional weval AOT (`--aot`) or NightMonkey precompilation. — [ComponentizeJS README](https://github.com/bytecodealliance/ComponentizeJS); size reports summarized from [pvlugter fork](https://github.com/pvlugter/ComponentizeJS) and [Zulip ComponentizeJS stream](https://bytecodealliance.github.io/zulip-archive/stream/387620-ComponentizeJS/topic/componentize-js.20backed.20by.20.60quickjs.60.html) (secondary)
- A QuickJS-based variant reached about 750 KB for hello world with size optimizations (Zulip discussion, not the official toolchain). — [Zulip ComponentizeJS stream](https://bytecodealliance.github.io/zulip-archive/stream/387620-ComponentizeJS/topic/componentize-js.20backed.20by.20.60quickjs.60.html)
- **Python (componentize-py)**: a feature request asks whether hello world can go "much smaller than 35MB". Later third-party measurements are 17–18 MB (interpreter + stdlib + trivial app, v0.26.0). — [componentize-py issue #98](https://github.com/bytecodealliance/componentize-py/issues/98); later figures only from small third-party repos (search summary; unverified)
- **C# (componentize-dotnet)**: hello world measured at about 0.7–1.05 MB, about 4 MB in another NativeAOT-LLVM example; one PR notes a .NET guest needs about 52 MiB of memory to start. These come from small third-party repos found by search; treat as unverified. — [cleat-team issue #4077](https://github.com/cleat-team/cleat/issues/4077); [function-wasm PR #115](https://github.com/jonasz-lasut/function-wasm/pull/115)
- C# install and build: `dotnet new install BytecodeAlliance.Componentize.DotNet.Templates`, then `dotnet new componentize.wasi.lib`, then `dotnet build`. It needs the .NET 10 SDK and the experimental NativeAOT-LLVM feed; only Linux and Windows LLVM packages are listed. The first build takes minutes; library components need `OutputType` changes. Error messages are toolchain-level ("cabi_realloc", "imports wrong type"). — [componentize-dotnet README](https://github.com/bytecodealliance/componentize-dotnet)
- **Luau**: the host can stop runaway scripts with an interrupt handler (Roblox's watchdog caps Studio scripts at 10 s). There are no memory limits by default (the host must set allocation limits). The VM assumes bytecode came from the Luau compiler, so the host should compile source itself or sign bytecode. `io`, `package`, `dofile` and `loadfile` are removed, and globals are read-only per script. — [luau.org/sandbox](https://luau.org/sandbox)
- mlua exposes Luau interrupts (`set_interrupt_oneshot` in 0.12.3), memory categories, `heap_dump` and JIT options. — [mlua releases](https://github.com/mlua-rs/mlua/releases)
- Luau compiled to a Wasm module (Emscripten) and run under wasmtime has been demonstrated (Simon Willison, research project, 2026-03-09). No component-model packaging is documented. — [simonwillison.net 2026-03-09](https://simonwillison.net/2026/Mar/9/pluau-wasm-pyodide/)
- Zed's extensions are Wasm components run in wasmtime. Code parts must be written in Rust, and Zed notes that most extensions need no Rust at all (themes, grammars, languages are data). — [Zed docs, developing extensions](https://zed.dev/docs/extensions/developing-extensions); [Zed blog, Life of a Zed Extension](https://zed.dev/blog/zed-decoded-extensions)

### Inferences
- Per-mod memory: at 8 MB (JS) or 17–35 MB (Python) of code per component, and a separate instance or store per mod, a server with 30 JS mods carries hundreds of MB of engine copies, unless the host shares one interpreter component among scripts, which re-creates a Luau-style embedded design inside Wasm. Luau scripts are kilobytes of bytecode in a shared VM process.
- The friction gradient for a first-time modder, lowest to highest: Luau/Lua/Rhai (edit text, `/reload`) < JS via componentize-qjs/js (npm install, one CLI command, MB-sized output) < Go/MoonBit < C# (experimental feed, .NET 10, LLVM package per OS) < Python (huge artifacts) < Rust (rustup, target, cargo-component or wit-bindgen; but best-in-class for the core team).
- Zed's split (data for most extensions, Rust Wasm only for the procedural few) mirrors Mossholm's current split (RON packs for content), which supports keeping a Rust/Wasm tier for power users while giving most modders a script tier.

### Gaps
- No published instantiation-time or per-instance memory benchmarks for StarlingMonkey or componentize-py components under wasmtime; Mossholm would have to measure.
- No official size numbers for componentize-dotnet; the third-party figures are unverified.
- No source on debugger attach for Wasm guests in wasmtime from the modder's side (DWARF via lldb/gdb exists for Rust/C guests, but I found no current primary page; mark as unverified).

## 3. Editor tooling: LSP, autocomplete from a typed API definition, gradual typing, debugger

### Takeaway
The two best "type-checked autocomplete against the host API" experiences are TypeScript (`.d.ts`, which jco can generate from WIT) and Luau (luau-lsp with host-supplied definition files, plus a gradual type checker that became the default in 2026). Rhai's LSP is self-labelled experimental; Rune and plain Lua lag behind.

### Cited Findings
- luau-lsp: "To provide global type definitions for a custom environment, specify `luau-lsp.types.definitionFiles`" (with `documentationFiles` for hover docs). A standalone `luau-lsp analyze` mode gives type and lint warnings in CI. VS Code (Marketplace and OpenVSX) is documented directly; other editors use generic LSP-client setup. — [luau-lsp README](https://github.com/JohnnyMorganz/luau-lsp)
- Luau's type system in 2026: new solver default, read-only indexers, `type:issubtypeof`, fixes for higher-order generics and refinements through loops. Host definition syntax is moving from `declare class` to `declare extern type`. Lute 1.0 bundles a linter, type checker and test runner. — [Luau Recap 2026](https://luau.org/news/2026-12-18-luau-recap-language-2026/)
- Luau's own type checker compiled to WebAssembly provides diagnostics, hover types and completions in the browser, Node or Bun (third-party project), which makes an in-browser mod playground with real types possible. — [luau-web-checker](https://github.com/Braden1996/luau-web-checker)
- roblox-ts (TypeScript to Luau compiler, MIT): v3.0.0 emits `.luau` by default and updates to TypeScript 5.5. A Socket.dev page suggests the last release was about a year ago (unverified). — [roblox-ts GitHub](https://github.com/roblox-ts/roblox-ts); [roblox-ts 3.0.0 changelog](https://unpkg.com/roblox-ts@3.0.0/CHANGELOG.md)
- ComponentizeJS ships a `types.d.ts` for its own API; TypeScript authoring for guests is not described explicitly in the README. — [ComponentizeJS](https://github.com/bytecodealliance/ComponentizeJS)
- Rhai: `rhaiscript/lsp` is labelled "Experimental Rhai LSP Server and IDE". The `vscode-rhai` extension lists the language server as not done; last update seen July 2025. — [rhaiscript/lsp via ecosyste.ms](https://awesome.ecosyste.ms/projects/github.com%2Frhaiscript%2Flsp); [vscode-rhai](https://awesome.ecosyste.ms/projects/github.com%2Frhaiscript%2Fvscode-rhai)
- Factorio documents its Lua API in a machine-readable form on lua-api.factorio.com (version 2.0.76 / auxiliary 2.1.10), which the community uses for typed tooling. — [Factorio API docs](https://lua-api.factorio.com/latest/)

### Inferences
- For Mossholm, the WIT contract can be the single source of truth either way: generate a Luau definition file (`declare extern type` / function declarations) from the same Rust API description that would produce WIT, exactly as Roblox ships definitions to luau-lsp. This gives modders typed autocomplete without any Wasm toolchain.
- TypeScript has the richest editor ecosystem, but on the component path the types describe the WIT boundary while the runtime is an 8 MB engine with no source-level debugger in wasmtime. On the Luau path, the types are checked by the same project that ships the VM.
- Debugging: Luau has `debug.traceback`/`debug.info` in the sandbox, and the host can surface stack traces in server logs. No turnkey step debugger exists for an mlua-embedded Luau (Roblox Studio has one, but it is Roblox-only). This is a gap Mossholm would have to cover with good error messages and a log/trace channel.

### Gaps
- Whether jco's `types` command produces `.d.ts` for guest-side authoring from a world (I did not fetch jco docs in this pass).
- Rune's LSP status in 2026 (not researched; low priority given its adoption).
- A DAP debugger for embedded Luau outside Roblox Studio: none found.

## 4. Size of the potential modder pool

### Takeaway
By raw developer count, JavaScript/TypeScript and Python dominate. By game-modding audience specifically, Lua-family (Roblox Luau, Garry's Mod, WoW, Factorio, Luanti) and Java (Minecraft, now Hytale) are the largest pools, with C# strong through Unity, Vintage Story and s&box. Roblox alone has 35,000+ paid DevEx creators writing Luau, and many young builders who would be Mossholm's natural modders.

### Cited Findings
- Stack Overflow 2025: JavaScript 66% of respondents, HTML/CSS 61.9%, SQL 58.6%, Python 57.9% (up 7 points). Python is the most desired language to learn. — [Stack Overflow Developer Survey 2025](https://survey.stackoverflow.co/2025/technology/) (figures via search summary of the page)
- Roblox: over 35,000 creators in the DevEx program in 2025 (24,500+ the year before). The top 1,000 creators earned $1.3M on average in 2025, and developers earned over $1B as of September 2025. — [Roblox, How Roblox impacts the global economy (2025-12)](https://about.roblox.com/newsroom/2025/12/how-roblox-impacts-the-global-economy); [Roblox annual economic impact report (2025-09)](https://about.roblox.com/newsroom/2025/09/roblox-annual-economic-impact-report)
- Factorio mods: "written in a modified version of Lua 5.2". The changes are for determinism (fixed `pairs()` order, custom trig/exp/log); `loadfile`, `dofile`, `coroutine`, `io` and `os` are unavailable. — [Factorio API docs](https://lua-api.factorio.com/latest/); [Factorio libraries page](https://lua-api.factorio.com/latest/auxiliary/libraries.html)
- Luanti (formerly Minetest, the closest open-source voxel analogue): mods are Lua 5.1, run on LuaJIT by default with a PUC Lua 5.1 fallback; the client Lua API is marked unstable. — [Luanti docs, Lua environment](https://docs.luanti.org/for-creators/api/lua-environment); [LuaJIT differences](https://docs.luanti.org/content-dev/luajit-differences); [api.luanti.org](https://api.luanti.org/)
- Vintage Story: content mods are JSON assets (with a JSON patching system); code mods are C# against the vsapi DLL (.NET 7 since 1.18.8-rc1). — [Vintage Story wiki, Mod types](https://wiki.vintagestory.at/index.php/Modding:Mod_Types); [Code mods](https://wiki.vintagestory.at/index.php/Modding:Code_Mods); [vsmodtemplate](https://github.com/anegostudios/vsmodtemplate)

### Inferences
- The overlap that matters is "people who already script game servers". Lua/Luau has the largest such pool after Java: Roblox, Garry's Mod, WoW addons, Factorio, Luanti. Luau is a superset of Lua 5.1 with types, so Factorio and Luanti modders transfer directly and Roblox developers transfer almost verbatim.
- TypeScript reaches the most general programmers but few of them have modded a game server. Through roblox-ts, part of the Roblox community already writes TypeScript that compiles to Luau, so a Luau runtime can also serve TypeScript users through an existing compiler.
- Java's Minecraft modding pool is large, but embedding a JVM in a Rust server is not on the candidate list and conflicts with the cost and sandboxing goals (not researched further).

### Gaps
- No reliable 2025/2026 counts for Lua or C# usage percentages (the survey table was not read directly), nor counts of active Factorio, Garry's Mod or Luanti modders.

## 5. What recent games and engines chose

### Takeaway
Big sandbox platforms choose one high-level language with a large existing audience and keep content as data: Roblox (Luau), Factorio (deterministic Lua 5.2), Luanti (Lua 5.1/LuaJIT), s&box and Vintage Story (C#), Hytale (Java server plugins plus planned visual scripting, explicitly no text scripting). Wasm component plugins are chosen by tools where the authors are programmers (Zed, Rust-only code extensions) and by Veloren, which is migrating from WASI preview 1 toward components.

### Cited Findings
- **Hytale** (official post by Slikey, Technical Director, 2025-11-20): server plugins are Java `.jar`s, "Extremely powerful and allows deep modifications". "We do not have text-based scripting and we do not intend to add it." Lua-style scripting is called "a false compromise" because designers still need programming concepts and programmers juggle two languages. Visual scripting (Blueprint-inspired, in-world logic like DOOM SnapMap) is the planned no-code path, "a sandboxed, safe environment for sharing logic". Data assets are JSON (blocks, items, NPCs, worldgen, drop tables). "We don't intend to support any client mods." The server source is promised "as soon as we are legally able to". — [Hytale Modding Strategy and Status (2025-11-20)](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Hytale in 2026 (third-party guides): plugins target Java 25 / Gradle 9.2.0 with a Bukkit-like `JavaPlugin` `onEnable`/`onDisable`. Visual scripting status is contradictory across guides (listed as not yet available in Early Access by HytaleDocs). — [HytaleDocs overview](https://hytale-docs.com/docs/modding/overview); [hytalecharts guide](https://hytalecharts.com/guides/hytale-modding-guide-2026-how-mods-work-server-side) (secondary)
- **s&box** (Facepunch): user content in C#. The engine's own code is MIT open source since November 2025 (Source 2 itself stays proprietary). It released on 2026-04-28, went free to play on 2026-12-15, and has native Linux support. — [PC Gamer](https://www.pcgamer.com/gaming-industry/garrys-mod-successor-s-and-box-goes-open-source-and-even-opens-up-the-finances-garry-says-valve-gave-me-my-chance-im-already-rich-i-dont-want-to-f-ck-anyone-over); [sbox.game release 26-04-28](https://sbox.game/news/release-26-04-28); [GamingOnLinux 2026-12](https://www.gamingonlinux.com/2026/12/s-box-from-facepunch-studios-goes-free-to-play-on-december-15/)
- **Roblox**: Luau, with the new type solver generally released in January 2026. — [Roblox DevForum](https://devforum.roblox.com/t/general-release-luau%E2%80%99s-new-type-solver/4084991)
- **Factorio**: modified Lua 5.2, made deterministic for lockstep multiplayer. — [Factorio API docs](https://lua-api.factorio.com/latest/)
- **Luanti**: Lua 5.1 / LuaJIT. — [Luanti docs](https://docs.luanti.org/for-creators/api/lua-environment)
- **Vintage Story**: JSON content mods plus C# code mods. — [Vintage Story wiki](https://wiki.vintagestory.at/index.php/Modding:Mod_Types)
- **Veloren** (Rust voxel RPG, closest technical analogue): the plugin system ran on WASI preview 1, with a WASIp2/component design proposed. Its source docs show a `veloren.wit` (package 0.0.1) with general, animation and server plugin worlds. Merge status not confirmed. — [Bytecode Alliance Zulip](https://bytecodealliance.github.io/zulip-archive/stream/206238-general/topic/Architecture.20for.20Wasip2.20Host.2FPlugin.html); [docs.veloren.net plugin module](https://docs.veloren.net/src/veloren_common_state/plugin/module.rs.html)
- **Zed**: Wasm components in wasmtime, Rust-only for code, chosen for isolation ("could never prevent these kinds of crashes if extensions were loaded directly as shared libraries"). — [Zed blog](https://zed.dev/blog/zed-decoded-extensions); [Zed docs](https://zed.dev/docs/extensions/developing-extensions)
- **Extism** (general Wasm plugin framework): 8 PDK languages including AssemblyScript and .NET. — [Extism PDK](https://extism.org/docs/concepts/pdk)
- **bevy_mod_scripting**: Lua family (including Luau) and Rhai; Rune on hold; no Wasm. — [docs.rs](https://docs.rs/bevy_mod_scripting/latest/bevy_mod_scripting/)

### Inferences
- No shipped game I found offers modders "pick any language via Wasm components". The multi-language promise of ADR 0013 is a platform-tooling pattern (Zed, Fermyon/wasmCloud, Envoy), not a game-modding one. Games pick one language and invest in its docs, types and examples.
- Hytale's argument (text scripting is a "false compromise") was answered with visual scripting plus a full-power language (Java). The analogous answer for Mossholm would be data-first content (already RON) + one scripting language + Rust Wasm for engine-level power users.
- Factorio shows that a Lua dialect can be made deterministic (ordered `pairs`, own math functions), which matches Mossholm's integer/deterministic sim culture. Luau would need the same care if mod code ever touches replayed or predicted state. Under ADR 0013 it does not: mod code is server-only.

### Gaps
- Veloren's current plugin status (GitLab MRs and devblog 228 not read).
- Whether Hytale shipped visual scripting by December 2026 (only contradictory secondary sources).
- Fermyon/Spin and Envoy language choices were not re-verified in this pass.

## 6. Recommendation: one official modder language

### Takeaway
Recommend **Luau, embedded in the server through mlua**, as the single official modder language, with a host-generated Luau definition file (from the same API description as the WIT) so luau-lsp gives typed autocomplete. Keep the wasmtime component path of ADR 0013 as a second, "native" tier for Rust (and optionally other compiled guests) used by the core team and power users. TypeScript users can be served later through roblox-ts → Luau rather than by an 8 MB JS engine per mod.

### Cited Findings (supporting evidence, all cited above)
- Maturity: mlua 0.12.3 is maintained with Luau tracked within weeks ([crates.io](https://crates.io/api/v1/crates/mlua), [releases](https://github.com/mlua-rs/mlua/releases)). Luau is shipped by Roblox with a 2026 type-solver GA and Lute 1.0 ([luau.org recap](https://luau.org/news/2026-12-18-luau-recap-language-2026/)). The non-Rust component guests still self-describe as experimental ([ComponentizeJS](https://github.com/bytecodealliance/ComponentizeJS), [componentize-dotnet](https://github.com/bytecodealliance/componentize-dotnet)) and their WASI 0.3 async bindings were "in progress" in June 2026 ([BA](https://bytecodealliance.org/articles/WASI-0.3)).
- Tooling: luau-lsp custom definition files ([README](https://github.com/JohnnyMorganz/luau-lsp)), the default gradual type checker, and a browser-capable checker ([luau-web-checker](https://github.com/Braden1996/luau-web-checker)).
- Audience: Roblox's 35,000+ DevEx creators ([Roblox](https://about.roblox.com/newsroom/2025/12/how-roblox-impacts-the-global-economy)), plus Lua 5.1/5.2 modders from Luanti and Factorio ([Luanti](https://docs.luanti.org/for-creators/api/lua-environment), [Factorio](https://lua-api.factorio.com/latest/)).
- Sandbox primitives: interrupts, read-only globals, per-script environments, removed `io`/`package`; host-configured memory limits ([luau.org/sandbox](https://luau.org/sandbox)).

### Inferences
- Ranking from the modder's point of view, best first:
  1. **Luau (mlua)**: no build step, kilobyte artifacts, hot reload, gradual types, a good LSP with host definitions, and the largest game-scripting pool. Weak points: no step debugger outside Roblox Studio; floats are doubles (fine for server-only logic, but bounded integer APIs are needed when touching sim state); C++ VM not formally proven ([sandbox caveats](https://luau.org/sandbox)), so it needs process-level hardening, memory caps and interrupt budgets per tick (ADR 0029 cost model).
  2. **TypeScript via a Wasm component (componentize-js or componentize-qjs)**: the best editor experience and the largest general pool. But it is experimental, about 8 MB per component (SpiderMonkey), imports must be sync until async lands, there is no DWARF debugging, and the npm + CLI build step adds friction.
  3. **Rust via wit-bindgen**: best performance, isolation and types. It is the right tier for engine-level mods and for the core team, but too high a barrier for "almost everything without much Rust".
  4. **C# via componentize-dotnet**: a strong audience (Unity, Vintage Story, s&box), but an experimental feed, NativeAOT-LLVM on Linux/Windows only, and minutes on first build. Revisit when it leaves experimental.
  5. **Lua 5.4/LuaJIT**: same embedding cost as Luau but no types or modern LSP, and a weaker sandbox story. Luau dominates it.
  6. **Rhai**: stable and pure Rust (no C++ VM, a security plus), but no modder audience and an experimental LSP.
  7. **Python (componentize-py)**, **Go**, **MoonBit**: large artifacts (Python) or small game-modding audiences. Not an official language.
  8. **Rune**, **AssemblyScript**: not viable (low activity; AssemblyScript has no component model support).
- Hybrid worth prototyping if wasmtime isolation is non-negotiable: run the Luau VM itself as one Wasm component (it compiles to Wasm, [Willison 2026-03](https://simonwillison.net/2026/Mar/9/pluau-wasm-pyodide/)) that hosts all Luau scripts, exposing the same WIT "events in, commands out" contract. Modders still write plain Luau with luau-lsp, and the server keeps wasmtime's memory and fuel limits around the interpreter. This keeps ADR 0013's boundary while changing only the modder-facing language. Cost: Luau's native codegen is unavailable inside Wasm, so it runs interpreted.
- This recommendation changes ADR 0013's "claimed guests in Rust, C/C++, C#, Go, MoonBit, JS, Python" framing. That list is technically possible but, per the sources above, most of those guests are experimental and none is a game-modding norm. The ADR should name one supported language and treat the others as "may work, unsupported".

### Gaps
- No measured numbers for Mossholm-relevant costs: per-script Luau memory with mlua, Luau-in-Wasm interpreter overhead versus native Luau, wasmtime instance memory for a JS or C# component. These should be benchmarked before the ADR is updated (the project's "tools before fixes" rule).
- Whether mlua's Luau sandbox mode and per-VM memory limits are enough under a 1000-player load was not tested; no external postmortem of mlua/Luau at MMO scale was found.
