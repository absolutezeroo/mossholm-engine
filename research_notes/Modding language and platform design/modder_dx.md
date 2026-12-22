# Modder developer experience (DX) for a moddable game platform (state as of December 2026)

Scope: what makes iterating, debugging, documenting, scaffolding, versioning, packaging and testing mods pleasant, with concrete examples from Factorio, Luanti, Roblox, Minecraft Bedrock, Vintage Story, Garry's Mod, Hytale, Fabric, plus the Rust/Bevy/Wasm tooling Mossholm would build on. Research done 2026-12-22 with web search and fetches; every fact carries its source. Where a source is a community page or older than 2026 this is noted.

## Iteration loop: what real platforms hot-reload, what needs a restart, how state is kept

### Takeaway
No major platform hot-reloads *everything*. The common, well-liked pattern is: assets (textures, shapes, shaders, UI) reload live by command or file watch; scripts reload by re-executing files on top of live state (with modders writing "refresh-safe" code) or by a `/reload` that resets script state; *registry/prototype data* (block and item definitions) generally needs a world reload or restart. Hytale (early access since 2026-01-13) markets live reload in its Asset Editor but its own guide still tells creators to reload the world or restart the server for many changes.

### Cited Findings
- **Minecraft Bedrock**: `/reload` reloads behavior and resource packs and is listed as a testing command; Microsoft warns that events trigger more times than expected after `/reload`, i.e. reload does not fully reset script state — [Microsoft Learn, troubleshooting add-ons](https://learn.microsoft.com/en-us/minecraft/creator/documents/troubleshootingaddons) (via search snippet).
- **Bedrock** debugging page (updated 2026-10-15) lists a "Content Log" (setting: Creator > Content Log Settings) that can write to a file and show errors in the game UI in real time ("Content Log GUI"), with Verbose/Info/Warn levels; it is the recommended first stop for "JSON errors, pack loading issues" — [Microsoft Learn, Debugging Scripts](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts).
- **Garry's Mod autorefresh**: when a Lua file changes on disk it is re-executed "slapped on top"; nothing is unloaded; the whole file runs again, which can overwrite global tables; locals reset — [Facepunch wiki, Auto Refresh](https://wiki.facepunch.com/gmod/Auto_Refresh).
- GMod: removing a `hook.Add` from a file does not remove the hook on refresh (needs `hook.Remove`); same for `net.Receive`, `concommand.Add` and other callbacks. Recommended idiom: declare dynamic globals as `X = X or {}` so they survive refresh — [Facepunch wiki, Auto Refresh](https://wiki.facepunch.com/gmod/Auto_Refresh).
- GMod: existing entities are not re-initialized on reload; their functions are swapped, so instance state survives while function bodies update — [garry.net, auto-refresh post](https://garry.net/posts/auto-refresh) (older developer blog post; date not checked).
- GMod: manual `lua_refresh_file <path>`; can be disabled with `-disableluarefresh`; does not work on macOS and not reliably with dynamically included files — [Facepunch wiki, Auto Refresh](https://wiki.facepunch.com/gmod/Auto_Refresh).
- **Vintage Story**: launch with `-addOrigin resources/assets` so the game reads assets straight from the mod's source folder, then `.reload textures`, `.reload shapes`, `.reload shaders` in game, without restart — [Vintage Story wiki, Modding Efficiently](https://wiki.vintagestory.at/index.php/Special:MobileDiff/13675...187017); [community gist](https://gist.github.com/bluelightning32/4a46fac80aa0f0793051e86672a69a66). No source found for a JSON block/item definition reload command.
- Vintage Story: Visual Studio's C# Hot Reload works for code changes, but only with the official mod template and a "compiled" mod setup — [Vintage Story wiki, Modding Efficiently](https://wiki.vintagestory.at/index.php/Special:MobileDiff/13675...187017).
- **Hytale**: CurseForge's Hytale page advertises Asset Editor "live preview and hot reload"; CurseForge's own Asset Editor guide says changes likely will not show until the pack is reloaded, so creators may need to reload the world or restart the server — [CurseForge Hytale](https://hytale.curseforge.com/); [CurseForge blog, Asset Editor guide](https://blog.curseforge.com/hytale-asset-editor-guide/). Sources conflict; treat "hot reload" as partial.
- Hytale: world generation V2 node editor described as live-reloading a biome edit into the running world — [FinalBoss](https://finalboss.io/hytale-launches-in-very-early-access-with-sneak) (press article, not primary).
- Hytale: Java plugin hot reload came from the community, not the platform: the `mdevtools` mod (v1.0.5, 2026-01-22) patches `/plugin load` and `/plugin reload`; a DEV guide wires it to a Gradle watch loop and notes UI changes need a "Hard Reload" — [CurseForge mdevtools](https://www.curseforge.com/hytale/mods/mdevtools-development-tools/files/7485068); [DEV Community](https://dev.to/mbround18/hytale-mod-development-hot-reloading-46je).
- **Roblox Studio Script Sync**: two-way sync between Script/LocalScript/ModuleScript/Folder instances and Luau files on disk, so modders edit in VS Code/Cursor and keep scripts in Git; resumes automatically; conflict dialog when disk and Studio differ; limits 10,000 scripts per top-level synced instance and 128 synced roots; the Studio debugger cannot be driven from the external editor; Git tracks scripts only, not models/parts/attributes — [Roblox Creator Docs, Script Sync](https://create.roblox.com/docs/scripting/sync). The community predecessor Rojo does the same via a local server and Studio plugin, and recommends pinning Rojo and plugin versions in `rokit.toml` — [Roblox docs, Rojo](https://create.roblox.com/docs/projects/rojo.md).

### Inferences
- The safe tiers for Mossholm, consistent with the evidence: (1) pure client-visual assets (textures, models, appearance, shader params) can hot-reload freely; (2) "parameter" data that does not change the id table or wire format (worldgen tunables for *new* chunks, tag lists, loot weights) can reload with a validation gate; (3) anything that adds/removes/renames block ids or changes the content hash should require a world reload (that is what Hytale and Bedrock effectively do). The GMod lesson for future scripts: reloading by re-running a module on top of live state is fast but leaks registrations unless the host owns registration (hooks registered through the host, cleared and re-registered per reload).
- The Vintage Story `-addOrigin` trick (point the game at the mod's source folder instead of an installed copy) is a cheap, high-value feature: no copy/package step in the inner loop.

### Gaps
- Luanti: no source found in this pass confirming whether any hot reload exists; it is commonly understood that Lua mods load at world start and need a restart, but this was not verified.
- Factorio: not verified in this pass whether data-stage (prototype) changes need a full restart, nor how `/c` console commands are restricted (achievements, multiplayer). Factorio's docs page "Data Lifecycle" ([lua-api.factorio.com](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)) is the place to check.
- Bedrock: no source found for automatic file-watch script reload; the documented loop is rebuild then `/reload`.

## Bevy specifics: asset hot reload for custom loaders and validated RON content

### Takeaway
Bevy's asset system hot-reloads any custom `AssetLoader` asset when the `file_watcher` feature is on, emitting `AssetEvent::Modified`; the game must decide what a modified asset means. For registry content with stable ids, the loader path is a transport, not the policy: re-run validation on the whole pack set, diff against the live registry, apply only "safe" diffs, and refuse (with an in-game error) any diff that changes ids.

### Cited Findings
- Hot reloading on desktop requires the `bevy` cargo feature `file_watcher` — [docs.rs bevy_asset](https://docs.rs/bevy_asset/).
- Enabling any watcher feature (`file_watcher`, `rust_source_watcher`) turns asset watching on automatically, with no in-code opt-in — [Bevy commit 35073cf](https://github.com/bevyengine/bevy/commit/35073cf7aa9eaf748e167c103921a6764fcedfb1) (version not pinned; verify against Bevy 0.20).
- Only `AssetLoader` must be implemented for a custom asset type; `AssetReader`s are provided; the asset-processing example notes editing source assets or their `.meta` files hot-reloads them — [docs.rs bevy_asset](https://docs.rs/bevy_asset/); [Bevy asset_processing example](https://docs.rs/bevy/latest/src/asset_processing/asset_processing.rs.html).
- Common consumer pattern: listen for `AssetEvent::Modified { id }`, ignore the initial `LoadedWithDependencies`/`Added`, and compare `id` to the handle of interest — [bevy-cache hot_reload.rs](https://docs.rs/crate/bevy-cache/0.2.2/source/src/hot_reload.rs) (third-party crate).
- Spurious `Modified` events have been reported when something else mutates the asset each frame (e.g. an inspector) — [Bevy discussion #13422](https://redirect.github.com/bevyengine/bevy/discussions/13422).
- `file_watcher` does not compile for WASM targets (compile error) — [docs.rs bevy_asset lib.rs](https://docs.rs/bevy_asset/0.18.1/src/bevy_asset/lib.rs.html).
- The Bevy Cheat Book hot-reload page is marked outdated (Bevy 0.9) — [Bevy Cheat Book](https://bevy-cheatbook.github.io/assets/hot-reload.html).

### Inferences
- Mossholm's server is headless and content lives in `game_content` (no Bevy, no I/O). A Bevy asset loader is therefore not the natural reload path for registry data; a small `notify`-style file watcher feeding "pack changed" into the existing validator (server side, off the tick per INV-09) and a "reload content" command matches the architecture better. Bevy `file_watcher` fits client-only assets (textures, models, appearance).
- Keeping ids stable: since world ids are never reused and the content hash is checked, a reload can be classified by comparing the newly validated registry to the live one: same key set and same id table → apply (re-mesh affected chunks on the client, resend definitions); new keys only → could be appended at the end of the id table in a dev world; removed/renamed keys → refuse live and route to the existing world-check/migration flow. This is an inference, not a documented Bevy feature.
- The single-player integrated server makes this simpler: one process, one reload command that reloads server registry and client visuals together.

### Gaps
- No source checked for Bevy 0.20-specific asset API changes (Bevy 0.20 release notes not fetched). Verify `AssetEvent` variant names and `file_watcher` behavior on 0.20 before designing.
- No source found on a production Bevy game that hot-reloads validated registry content with stable ids.

## Error reporting for data files: spans, schemas, editor support, errors in-game

### Takeaway
The best platforms (a) show load errors in-game instead of crashing (Bedrock Content Log GUI), (b) point at file/line/column with a code and a help text, and (c) give editors a schema for autocomplete and live validation (Bedrock via community JSON schemas wired into VS Code). In Rust the rendering is solved (miette); the harder parts for RON are keeping spans through deserialization and getting editor support, since JSON Schema tooling targets JSON, not RON.

### Cited Findings
- Bedrock Content Log GUI displays content errors in the Minecraft UI in real time; the log file is under `%APPDATA%\Minecraft Bedrock\logs\` (GDK, 1.21.120+); `console.warn` always appears, `console.log` only at Verbose/Info — [Microsoft Learn, Debugging Scripts](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts) (updated 2026-10-15).
- Bedrock JSON schemas for editor validation are community-made (Blockception); they map schema URLs to file patterns through VS Code's `json.schemas` setting; the Bedrock Wiki notes none are "official", so they can lag the game — [Bedrock Wiki, Using Schemas](https://wiki.bedrock.dev/meta/using-schemas); [Blockception schemas README](https://unpkg.com/@minecraft/creator-tools@0.9.1/res/latest/schemas/README.md). The schemas are bundled into Microsoft's `@minecraft/creator-tools` npm package (path `res/latest/schemas/` in v0.9.1), suggesting Microsoft adopted them in its tooling — same README URL.
- Blockception's VS Code extension provides validation, completion and hovers for Bedrock JSON — [Blockception VS Code extension](https://github-redirect.dependabot.com/Blockception/VSCode-Bedrock-Development-Extension).
- Microsoft Learn now hosts a "Schema Documentation" reference for Bedrock content — [Microsoft Learn, schemas reference](https://learn.microsoft.com/ja-jp/minecraft/creator/reference/content/schemasreference) (Japanese mirror; content not fetched).
- **miette 7.6.0**: `#[derive(Diagnostic)]` with `code`, `url`, `help`, `severity`; `#[label]` spans (with a primary label), `#[source_code]` + `NamedSource` for file names, `#[related]` to report many errors at once, fancy graphical output (feature `fancy`), a narratable printer for screen readers and non-TTY — [docs.rs miette](https://docs.rs/miette/latest/miette/).
- **ron-schema** (Bradley Hunter, 0.1 → 0.10): schemas in separate `.ronschema` files, validation errors carry source spans, JSON output of structured errors (0.6), schema imports, defaults, warnings (0.10), with a CLI — [docs.rs ron-schema 0.6.0](https://docs.rs/crate/ron-schema/0.6.0); [ron-schema-cli](https://docs.rs/ron-schema-cli/). Small, young crate.
- **ron2**: an alternative RON parser that keeps spans via `Spanned<T>`, ships an LSP that loads schemas from configured dirs or `RON_SCHEMA_DIR`, with Helix and VS Code setup docs; it does not use serde — [lib.rs ron2](https://lib.rs/crates/ron2). Maturity not assessed.
- Factorio publishes machine-readable *prototype* docs JSON (separate format from runtime), used by tools; a Rust crate `factorio-prototypes-json` parses format version 6 — [Factorio prototype JSON docs](https://lua-api.factorio.com/latest/auxiliary/json-docs-prototype.html); [docs.rs factorio-prototypes-json](https://docs.rs/crate/factorio-prototypes-json/latest/source/README.md).

### Inferences
- Highest-impact cheap step for Mossholm: make every pack validation error a miette diagnostic with file path, span, a stable error code (`content::E0xx`), help text and a docs URL, and collect *all* errors of a load (`#[related]`) instead of stopping at the first. Then render the same report in three places: terminal, a log file, and an in-game "content errors" screen (single-player loads a broken pack and shows the list instead of crashing).
- For editor autocomplete, two routes: (1) generate JSON Schema from the Rust content types (schemars) and offer JSON/JSONC as an accepted *authoring* format alongside RON, which unlocks VS Code `json.schemas` immediately; (2) stay RON-only and bet on ron-schema/ron2 LSP, which are young. The Bedrock example shows schemas can be community-built, but drift is the cost: generating them from the same Rust types that validate (and checking them in CI) avoids drift.
- Serde-RON errors carry a position, but semantic validation errors (unknown block key, bad tag reference) need spans that serde discards; a span-preserving parse (ron2 `Spanned<T>`, or a second lookup pass by key path) is needed to point at the offending line.

### Gaps
- ariadne and codespan-reporting were not fetched in this pass; miette is documented above as one sufficient choice.
- schemars docs were not fetched; its JSON Schema draft support and serde-attribute fidelity are unverified here.
- No source confirms whether `ron` 0.10/0.11 (serde RON crate) exposes spans for semantic errors.

## Script debugging, consoles, logging and per-mod profiling

### Takeaway
Mature platforms give modders a real debugger attached from their editor (Bedrock: VS Code extension, breakpoints, port 19144), an in-game log with levels, an in-game profiler producing standard files (Bedrock `.cpuprofile`), per-mod time accounting (Factorio "Script update / mod-XXX" lines), and visual debug drawing in the world (Bedrock `@minecraft/debug-utilities`). For Wasm guests, Wasmtime now has a built-in gdbstub that lets LLDB set breakpoints in guest code on every platform.

### Cited Findings
- **Bedrock VS Code debugger**: install the "Minecraft Bedrock Edition Debugger" extension; `launch.json` type `minecraft-js`, `request: attach`, `mode: connect`, `port: 19144`; press F5 then run `/script debugger connect` in game; on Windows a one-time `CheckNetIsolation LoopbackExempt` is needed — [Microsoft Learn, Debugging Scripts](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts).
- Dedicated servers gate it with `allow-outbound-script-debugging` (default false) — [Mojang minecraft-debugger repo](https://ithub.global.ssl.fastly.net/Mojang/minecraft-debugger) (mirror URL; search snippet).
- **Bedrock profiling**: `/script profiler start|stop` writes a `.cpuprofile` file (Chrome DevTools format); `/script diagnostics startcapture|stopcapture` for a broader capture — [Microsoft Learn, Debugging Scripts](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts).
- **Bedrock visual debugging**: `@minecraft/debug-utilities` exposes `DebugDrawer`, `DebugBox`, `DebugLine` to draw shapes in the world (collision bounds, paths, trigger areas) — same source.
- **Factorio per-mod timing**: F4 debug settings, `show-time-usage`; the "Script update" line is the time spent in mods' Lua, with one `mod-XXX` sub-line per mod (avg/min/max ms per tick). The wiki warns a mod's line is not its full cost since mods also load core systems (trains, electric networks) — [Factorio wiki, Diagnosing performance issues](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues).
- Factorio: no standard way to see `show-time-usage` on a headless server; server operators rely on logs — [Factorio forums](https://forums.factorio.com/viewtopic.php?p=670452) (forum thread).
- **Wasmtime guest-only debugging**: Wasmtime runs a gdbstub debug server on a TCP port (`wasmtime run -g 1234 foo.wasm`); execution waits for the debugger; LLDB ≥ 32 with its Wasm plugin connects (`process connect --plugin wasm connect://0:1234`); wasi-sdk ships a suitable LLDB; it works through code instrumentation, so on every Wasmtime platform including the Pulley interpreter; needs the `gdbstub` cargo feature (off by default; included in published CLI binaries; not with `cargo install`); guest compiled with `-g`; host calls are single-step units — [Wasmtime docs, Guest debugging with LLDB](https://docs.wasmtime.dev/examples-debugging-guest.html). The page does not state the introducing version or stability.
- Wasmtime's older approach (native gdb/lldb on the JIT code with `-D debug-info`, DWARF translation) remains documented; maintainers had said the DWARF translation pass needed rework — [Wasmtime docs, gdb and lldb](https://docs.wasmtime.dev/examples-debugging-native-debugger.html); [Bytecode Alliance Zulip](https://bytecodealliance.github.io/zulip-archive/stream/217126-wasmtime/topic/Debugging.20wasm.20with.20lldb.2Fgdb.html) (older thread).
- **Roblox**: the Luau Language Server (luau-lsp) gives autocomplete, type checking, go-to-definition in VS Code using Roblox definition files; the Studio debugger itself cannot be driven from an external editor — [Roblox Script Sync docs](https://create.roblox.com/docs/scripting/sync); [luau-lsp devforum post](https://devforum.roblox.com/t/luau-language-server-for-external-editors/2185389).

### Inferences
- For a Wasm scripting route, Mossholm could expose the Wasmtime gdbstub behind a dev flag in single-player (local port only, consistent with the "local network only" security rule), giving modders breakpoints in Rust/AssemblyScript/etc. guests from LLDB/VS Code. Whether the embedding API (not just the CLI) exposes the gdbstub needs checking.
- Per-mod accounting is the cheapest high-value profiling feature, and it fits ADR 0029's cost model: wrap every host→mod call with a per-mod timer and fuel/instruction counter, show it in an F3-style overlay and in the server metrics, and log the top offenders. Factorio's caveat applies: attribute indirect costs (queued block updates a mod triggers) too, or the numbers mislead.
- Exporting profiles in an existing format (Bedrock chose Chrome `.cpuprofile`; Mossholm already uses `trace_chrome`/Tracy) lets modders reuse free viewers.

### Gaps
- Luau debugging outside Roblox (standalone Luau VM debugger protocol, DAP adapters) not researched in this pass.
- Roblox Script Profiler / MicroProfiler per-script stats not fetched.
- Not verified whether the Wasmtime gdbstub is usable from an embedding host (library API) or only from the `wasmtime` CLI.

## Documentation, generated API references, and dogfooding

### Takeaway
The platforms modders praise publish the API reference as machine-readable data from the same source that builds the HTML (Factorio runtime and prototype JSON, versioned separately from the game; Roblox definition files for luau-lsp; Bedrock typed npm modules), so editors and community tools stay in sync. They also ship their own content as browsable samples (Mojang `bedrock-samples`).

### Cited Findings
- **Factorio runtime API JSON**: four identifying fields (`application: "factorio"`, game `version`, format `api_version`, `stage: "runtime"`) and six lists (classes, events, concepts, defines, global objects, global functions); `api_version` 6 introduced with Factorio 2.0.7; docs shown for game version 2.1.28; built for "code completion and related functionality" — [Factorio JSON docs, runtime](https://lua-api.factorio.com/latest/auxiliary/json-docs-runtime.html).
- Factorio links inside the JSON use a `runtime:`/`prototype:` prefix shorthand, the two stages being separate namespaces — [Factorio JSON docs, runtime (next)](https://lua-api.factorio.com/next/auxiliary/json-docs-runtime.html) (search snippet).
- Origin: the JSON docs were requested on the forums; staff initially said the docs system emitted HTML directly — [Factorio forums](https://forums.factorio.com/viewtopic.php?p=462746). Lesson: design the doc pipeline to emit data first.
- **Roblox**: type definition files (global types per security level) and an API docs JSON hosted for luau-lsp; luau-lsp can also read a Rojo sourcemap to understand the project tree — [Roblox docs, Script Sync](https://create.roblox.com/docs/scripting/sync); [luau-lsp devforum](https://devforum.roblox.com/t/luau-language-server-for-external-editors/2185389).
- **Bedrock**: the Script API reference is published on Microsoft Learn with the `@minecraft/server` modules distributed on npm with type definitions (e.g. `@minecraft/server-gametest` `index.d.ts` on jsDelivr) — [Microsoft Learn, Script API reference](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/); [jsDelivr d.ts](https://cdn.jsdelivr.net/npm/@minecraft/server-gametest@1.0.0-beta.1.21.60-preview.24/index.d.ts).
- **Mojang `bedrock-samples`**: official repository with `behavior_pack/` (entity, item, block, biome, script definitions) and `resource_pack/` (textures, sounds, models), tagged per release (1.21.90 to 1.26.50 listed) — [GitHub Mojang/bedrock-samples](https://github.com/Mojang/bedrock-samples); [bedrock.dev packs](https://bedrock.dev/packs.md).
- Bedrock docs also ship task-oriented guides (debugging strategies table, checklist "Check the Content Log → Verify Pack Loading → Add Debug Output → Test in Isolation → Use the Debugger") — [Microsoft Learn, Debugging Scripts](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts).
- **Luanti** docs site has a "Modding Tips" page; the engine logs deprecation warnings to console/debug log when a mod uses a deprecated API — [Luanti docs, Modding Tips](https://docs.luanti.org/for-creators/modding-tips/).

### Inferences
- Mossholm already has the dogfooding structure the best platforms have: the engine pack `mossholm` and the game pack `mossholm_survival` are loaded "like any mod" (INV-16/ADR 0039). Making `mossholm_survival` the canonical, tagged, browsable sample (like `bedrock-samples`) costs almost nothing and is the strongest documentation possible, provided nothing in it uses a private path.
- A content schema reference can be generated from the Rust content types (field, type, default, doc comment, valid range) into both HTML/Markdown and a JSON file with its own `format_version`, Factorio-style; the same data drives JSON Schema for editors. For the future WIT contract, the `.wit` files are themselves the machine-readable reference; doc comments in WIT should be treated as the API docs.

### Gaps
- No source fetched on WIT documentation tooling (whether `wit-bindgen`/`wasm-tools` render docs from WIT comments).
- Luanti's `lua_api.md` single-file reference was not fetched; not verified whether a machine-readable form exists.

## Templates and scaffolding

### Takeaway
Every successful platform gives a one-command or one-form start: Fabric's web template generator, Vintage Story's `dotnet new vsmod` (with VS Code launch files), Bedrock's official sample packs. The template carries editor config (debugger launch, schema mapping), not just files.

### Cited Findings
- **Fabric**: official "Template Mod Generator" at fabricmc.net/develop/template produces a customized project (mod name, package, Minecraft version) similar to `fabric-example-mod` (CC0); the docs also cover updating Minecraft/mappings/Loader/Loom versions, queried from the Develop site — [Fabric template generator](https://fabricmc.net/develop/template); [Fabric docs, Creating a Project (26.2)](https://docs.fabricmc.net/develop/getting-started/creating-a-project); [fabric-example-mod](https://github.com/FabricMC/fabric-example-mod).
- **Vintage Story**: `dotnet new install VintageStory.Mod.Templates` then `dotnet new vsmod --IncludeVSCode --AddSolutionFile`; the NuGet package is at 1.22.0 targeting net10.0; templates cover code and content mods — [NuGet VintageStory.Mod.Templates](https://packages.nuget.org/packages/VintageStory.Mod.Templates); [VS mod DB, Dotnet Mod Templates](https://mods.vintagestory.at/dotnetmodtmplts); [anegostudios/vsmodtemplate](https://github.com/anegostudios/vsmodtemplate).
- Vintage Story: C# Hot Reload only works when the mod uses the official template — [Vintage Story wiki, Modding Efficiently](https://wiki.vintagestory.at/index.php/Special:MobileDiff/13675...187017). The template is what enables the fast loop.
- **Bedrock**: Microsoft's Behavior Pack Sample walks through copying a sample into the `com.mojang` development folders — [Microsoft Learn, Behavior Pack Sample](https://learn.microsoft.com/en-us/samples/microsoft/minecraft-samples/behavior-pack-sample).
- Bedrock community templates exist with esbuild + debugger setup (e.g. "system template") — [system-template-docs](https://system-template-docs.readthedocs.io/en/3.15.0/system_template_esbuild/debugging/).

### Inferences
- A `mossholm mod new <namespace>` command (or `cargo xtask mod-new` for now) generating: manifest with namespace and engine version range, one example block + appearance + texture, one worldgen fragment, a `.vscode/settings.json` mapping the generated schemas, a README pointing at the docs, and (later) a scripts folder with the WIT bindings and a debugger launch config. Offering a "content-only" and a "content + script" variant mirrors Vintage Story's code/content split.

### Gaps
- cargo-generate, Regolith and `create-mc-bedrock` were not fetched in this pass.

## API versioning, compatibility, migrations and content renames

### Takeaway
Factorio is the reference: `info.json` declares `factorio_version` as `major.minor` and expressive dependencies (`!` incompatible, `?` optional, `(?)` hidden optional, `+` recommended, `~` no load-order effect, version operators); renames are data (JSON migrations mapping old to new prototype names, applied before Lua migrations, recorded in the save so each runs once). Bedrock pins script module versions in the manifest and labels beta APIs behind an experimental toggle; Luanti warns on deprecated API use in the log.

### Cited Findings
- Factorio `info.json`: `factorio_version` must be `"major.minor"` (e.g. `"2.1"`); a third component makes the mod portal reject the mod; default is `"0.12"` so must be set — [Factorio docs 2.1.28, Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html).
- Factorio `dependencies` default `["base"]`; prefixes `!` (incompatible), `?` (optional), `+` (recommended), `(?)` (hidden optional), `~` (does not affect load order); operators `< <= = >= >`; an optional dependency present but failing its version check disables the mod — same source.
- Factorio zips must be named `{mod-name}_{version}.zip`; `locale/<lang>/*.cfg`; `changelog.txt` with a strict format shown in the in-game mod browser — same source.
- Factorio JSON migrations rename prototypes (map old → new per type, e.g. `entity`, `item`); a renamed entity keeps its `unit_number` and references in saved script state stay valid; all JSON migrations run before Lua migrations; saves record applied migrations so none runs twice — [Factorio docs, Migrations](https://lua-api.factorio.com/latest/auxiliary/migrations.html) (via search snippets).
- Factorio limitation: renames cannot be generated programmatically from Lua; workaround is to log names and paste into a JSON migration — [Factorio forums](https://forums.factorio.com/viewtopic.php?p=702756) (forum, may be dated). Changing a prototype's *type* is not a rename: keep the old one, add a new one, replace entities in a Lua migration — [Factorio forums](https://forums.factorio.com/viewtopic.php?p=651083).
- Bedrock: a pack's manifest declares dependencies on script modules with versions (e.g. `@minecraft/server`, `@minecraft/server-gametest` at `1.0.0-beta`); beta APIs require the world's "Beta APIs" experimental toggle and change frequently — [Microsoft Learn, Building your first GameTest](https://learn.microsoft.com/en-us/minecraft/creator/documents/gametestbuildyourfirstgametest); [DeepWiki summary](https://deepwiki.com/microsoftdocs/minecraft-creator/6.4-gametest-framework) (secondary).
- Luanti: console/debug log shows a warning when a mod uses a deprecated API function — [Luanti docs, Modding Tips](https://docs.luanti.org/for-creators/modding-tips/).
- Factorio's machine-readable API docs carry their own format `api_version` separate from the game version — [Factorio JSON docs](https://lua-api.factorio.com/latest/auxiliary/json-docs-runtime.html).

### Inferences
- Mossholm already treats block ids as "never reused" and has a consent token flow for missing blocks (ADR 0037, world-check). A Factorio-style declarative rename table in the pack (`migrations/*.ron`: `old_key -> new_key`, applied once, recorded in the world database) would turn the most common breaking change, a key rename, into a non-event, and world-check could report "N cells will be renamed" before opening.
- Version the three surfaces separately: content schema version (RON fields), script API version (WIT package version), wire `PROTOCOL_VERSION` (already). A pack manifest declares an engine range on the first two (e.g. `engine: ">=0.3, <0.4"`). Deprecations should warn once per pack in the content report and the in-game error screen, Luanti-style.
- Factorio's dependency prefixes are a well-tested vocabulary worth reusing as-is rather than inventing one.

### Gaps
- Bedrock `min_engine_version` and `format_version` semantics were not verified in this pass.
- Semver policies of WIT packages for game APIs (how wit-bindgen handles additive changes) not researched here.

## Packaging, distribution, dependency resolution and testing mods

### Takeaway
Testing is the weakest area across platforms: Bedrock has an official in-engine test framework (GameTest: register tests against structure files, run with `/gametest`), but it is a beta API; Factorio relies on community frameworks (factorio-test, FUnit, factorio-check with a Docker image for CI). Packaging conventions are simple and strict (Factorio zip naming, manifest, changelog) and the portal enforces them.

### Cited Findings
- **Bedrock GameTest**: the pack depends on `@minecraft/server` and `@minecraft/server-gametest`; tests registered with a class name, test name and function receiving a test object (`register`, `registerAsync`), each bound to a structure file; run with `/gametest`; options like `maxTicks(400)` and `structureName(...)`; Microsoft recommends latest betas as the framework changes often — [Microsoft Learn, Building your first GameTest](https://learn.microsoft.com/en-us/minecraft/creator/documents/gametestbuildyourfirstgametest); [Bedrock Wiki, GameTests](https://wiki.bedrock.dev/scripting/game-tests); [Script API docs v1.21.130](https://jaylydev.github.io/scriptapi-docs/latest/classes/_minecraft_server-gametest.Test.html) (community-hosted); [microsoft/minecraft-gametests samples](https://github.com/microsoft/minecraft-gametests).
- **Factorio testing**: `factorio-test` mod (successor of the deprecated Testorio) runs tests "in real setups in-game" with TypeScriptToLua typings on npm; FUnit for Factorio 2.0–2.1 notes some events are hard to trigger in headless CI and recommends calling stateful code through a remote interface; `factorio-check` provides a Docker image and GitHub Actions example — [factorio-test](https://libraries.io/npm/factorio-test); [Testorio changelog](https://mods.factorio.com/mod/testorio/changelog); [FUnit](https://mods.factorio.com/mod/funit); [factorio-check PyPI](https://pypi.org/project/factorio-check/).
- Factorio packaging: zip `{name}_{version}.zip`, folder name free inside, `changelog.txt` rendered in the in-game mod browser, `factorio_version` validated by the portal — [Factorio docs, Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html).
- Rojo/Roblox: pin toolchain versions (`rokit.toml`) so every collaborator has the same sync tool — [Roblox docs, Rojo](https://create.roblox.com/docs/projects/rojo.md).

### Inferences
- Mossholm already owns the pieces of a mod test runner that Factorio modders have to build themselves: a headless server, deterministic `game_sim`, the `content-report` and `world-check` tools. Exposing `mossholm mod check <pack>` (validate + content report, CI-friendly non-zero exit, JSON diagnostics) and later `mossholm mod test <pack>` (headless server, seeded world, GameTest-like structure fixtures + assertions over ticks) would be a differentiator. Bedrock's design (test = structure fixture + scripted assertions + tick timeout) is a good template.
- Content-only packs are data: their "test" is validation plus golden content reports; script mods need the headless runner.

### Gaps
- Signing and distribution (mod portals' signing, Steam Workshop, CurseForge, Modrinth policies, checksums) not researched in this pass.
- Dependency resolution algorithms (Factorio portal's auto-download of dependencies) not verified.

## Prioritized DX practices for Mossholm (synthesis of the above)

### Takeaway
Ranked by impact for a data-first platform where modders should write little Rust: (1) great load errors shown in game, (2) a fast reload loop for assets and safe data, (3) generated schema + docs from the Rust types, (4) the survival pack as the official sample plus a `mod new` template, (5) declarative rename migrations and engine-range manifests, (6) a CLI `mod check` for CI, (7) per-mod cost accounting, then for scripts (8) editor-attached debugging and a headless test runner.

### Cited Findings
- In-game error surface and log levels: Bedrock Content Log GUI — [Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts).
- Reload by command from the source folder: Vintage Story `-addOrigin` + `.reload textures/shapes/shaders` — [VS wiki](https://wiki.vintagestory.at/index.php/Special:MobileDiff/13675...187017).
- Machine-readable docs with their own format version: Factorio JSON docs — [Factorio](https://lua-api.factorio.com/latest/auxiliary/json-docs-runtime.html).
- Official content as sample: Mojang `bedrock-samples` — [GitHub](https://github.com/Mojang/bedrock-samples).
- One-command template including editor config: `dotnet new vsmod --IncludeVSCode` — [NuGet](https://packages.nuget.org/packages/VintageStory.Mod.Templates); Fabric generator — [Fabric](https://fabricmc.net/develop/template).
- Declarative renames recorded per save: Factorio JSON migrations — [Factorio](https://lua-api.factorio.com/latest/auxiliary/migrations.html).
- Per-mod time accounting: Factorio `show-time-usage` — [Factorio wiki](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues).
- Editor-attached debugger: Bedrock VS Code debugger — [Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/debugging-scripts); Wasm guest gdbstub — [Wasmtime](https://docs.wasmtime.dev/examples-debugging-guest.html).
- In-engine test framework: Bedrock GameTest — [Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/gametestbuildyourfirstgametest).

### Inferences
- Items 1 to 4 need no scripting runtime and build directly on what exists (validator, content hash, content-report, world-check, the two packs); they are the best near-term DX investment. Items 7 and 8 should be designed together with the scripting ADR (fuel/time per mod, debug port policy local-only).
- Anti-pattern to avoid, from Hytale's case: advertising "hot reload" while many changes still need a world restart creates confusion; Mossholm should say explicitly, per file kind, "live", "on reload command", or "needs world reopen", and the reload command should print which tier each changed file fell into.

### Gaps
- No user-research data (surveys of modders) was found ranking these practices; the ranking is an inference from what platforms invested in and from the project's constraints.
