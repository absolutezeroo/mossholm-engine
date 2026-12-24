# Repository foundations for an integrated mod editor (MCreator style)

Read-only survey of `/mnt/data/Developpment/voxel-mmo`, main working tree, branch `mossholm/foundation` at `a7f22ce7`, 2026-12-24. Paths are relative to that root, `:N` is a line number. Nothing was built or run: behaviour statements come from reading code and docs.

## 1. Which content kinds can a pack declare today?

### Takeaway
Blocks (37 components), block appearances and textures, block families, block tags, world generation (settings and fragments), one blocky player character, and a pack's own client settings and key actions exist. Items, recipes, loot, sounds, UI layouts, block entities and script execution do not: they are planned.

### Cited Findings

**Kinds that exist** (all RON; parsers in `crates/game_content`)

| Kind | File in a pack | Rust type | Notes |
|---|---|---|---|
| Manifest | `pack.ron` | `PackManifest` [pack.rs:32](crates/game_content/src/pack.rs) | id, version, api_version (only 1, :15), depends, former_ids, game, player_character, title |
| Block | `blocks/<name>.ron` | `BlockFile` [blocks/components/parse.rs:24](crates/game_content/src/blocks/components/parse.rs) then `BlockEntry` [blocks.rs:72](crates/game_content/src/blocks.rs) | id comes from the file name |
| Appearance (client only) | `assets/blocks/<name>.ron` | `AppearanceEntry` [appearance.rs:64](crates/game_content/src/appearance.rs) | textures, tint, random_rotation, overlay, parts, fluid, translucent, animation, glow, connect, offset, states, moving, body |
| Textures (client only) | `assets/textures/blocks/*.png`, `.mossmeta`, `_glow.png` | `texture_meta.rs` | 32×32 per frame/tile [game_client/AGENTS.md](crates/game_client/AGENTS.md); at most 256 layers [appearance.rs:37](crates/game_content/src/appearance.rs) |
| Block family (offline generator) | `families/<name>.ron` | `FamilyFile` [families.rs:29](crates/game_content/src/families.rs) | expanded by `cargo xtask families` into ordinary block + appearance files; the loader never reads it (module doc) |
| Block tag | `block_tags/<name>.ron` | `TagFile` [blocks/tags.rs:18](crates/game_content/src/blocks/tags.rs) | union across packs (ADR 0040) |
| World generation | `worldgen.ron` (game pack only) | `WorldgenSettings` [worldgen.rs:111](crates/game_content/src/worldgen.rs) | 1,201 lines in the shipped pack |
| Worldgen fragment | `worldgen/<name>.ron` (any loaded pack) | `worldgen/fragments.rs` | merged in load order [startup.rs:237](crates/game_server/src/startup.rs) |
| Player character, skins, models | `characters/<name>.ron`, `skins/`, `models/` | `SkinsDef` [skins.rs:74](crates/game_content/src/skins.rs) | only the game pack's `player_character` is used [startup.rs:292](crates/game_server/src/startup.rs) |
| Client settings | `client_settings.ron` | `ClientSettingsDef` [client_options.rs:77](crates/game_content/src/client_options.rs), `SettingKind` :122 | Switch, Integer, Decimal, Text, Choice; no shipped pack has one |
| Client key actions | `client_actions.ron` | `ClientActionsDef` [client_options.rs:258](crates/game_content/src/client_options.rs) | |

- Block top-level fields: `solid`, `opaque`, `breakable`, `placeable`, `render` (`opaque`|`cutout`), `color` (required), `properties`, `default`, `aliases`, `value_aliases`, `tags`, `components`, `permutations` [parse.rs:22-55](crates/game_content/src/blocks/components/parse.rs).
- Caps: 32 permutations and 32 components per list, 4096 bytes per component, script param depth 8 [blocks/components.rs:112-119](crates/game_content/src/blocks/components.rs).
- The survival pack holds 115 block files; the engine pack `mossholm` holds only `mossholm:air` and the GUI assets (crosshair) (`content/`, [ADR 0039:32-40](docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md)).

**The 37 block components** (`enum Component`, [blocks/components.rs:124](crates/game_content/src/blocks/components.rs); line of each variant in brackets). Scope is from `scope()` (:1331): **T** trait (generates properties, root list only), **S** shared (predicted, sent to clients), **V** server only.

| RON name | Scope | What it does |
|---|---|---|
| `orientable` (126) | T | faces a direction chosen at placement (family) |
| `half` (128) | T | top or bottom half |
| `half_cell` (134) | T | slab: bottom, top, double, vertical halves |
| `replaceable` (136) | S | a placed block may take its cell |
| `requires_support` (142) | S | needs a support (side, area, allowed blocks) |
| `connects` (154) | S | connection group |
| `shape` (157) | S | collision and selection boxes on a 1/16 grid |
| `support` (165) | S | support offered per face |
| `corners` (174) | S | stair-like corner variants from neighbours |
| `swing` (180) | S | gate: swings a 3-value property |
| `interact` (190) | S | a press toggles/cycles/sets a property, optional timed revert |
| `joins` (204) | S | sides join connected blocks of other groups |
| `connected` (214) | S | fence/wall: post and arm boxes |
| `tapered` (230) | S | stacked base/middle/tip |
| `light` (239) | S | emitted level and colour |
| `sky_cap` (247) | S | maximum sky light entering |
| `dampens` (253) | S | block light absorbed per channel |
| `branching` (275) | T | branches of varying radius |
| `collapse` (284) | V | structure that falls when cut from the ground |
| `placed` (295) | T | remembers a player placed it |
| `fluid` (303) | T | fluid: spread, motion, contact, reactions |
| `holds_fluid` (314) | S | may share its cell with a fluid |
| `falls` (333) | V | gravity block |
| `floodable` (356) | V | washed away by fluids |
| `becomes` (368) | S | block left behind on break/wash/lost support |
| `multi_cell` (388) | T | one block over several cells |
| `pushes` (407) | T | piston-like pusher |
| `push` (433) | V | how it takes a push (weight, sticks) |
| `surface` (448) | S | slip, speed, jump, bounce |
| `climbable` (470) | S | climbing speeds |
| `drag` (490) | S | slows a body in the cell |
| `carries` (509) | S | conveyor |
| `lift` (526) | S | pushes a body (fan, current) |
| `responds` (552) | V | closed event → condition → action rule table (ADR 0058) |
| `timed` (565) | V | stages over time (growth) |
| `spreads` (590) | V | takes neighbouring cells over time |
| `script` (611) | V | `script(id: "ns:name", params)`; parsed, nothing runs it |

- `script` is checked only for the id's shape and namespace (own pack or a dependency) [blocks/components.rs:2148](crates/game_content/src/blocks/components.rs) and param depth; the runtime and the params schema are roadmap S0-S4 [ROADMAP.md:351-355](docs/ROADMAP.md).
- Combination rules between components are a data table (`Rule { subject, needs, excludes, excludes_because }`), one row per component [blocks/components/rules.rs:27-46](crates/game_content/src/blocks/components/rules.rs).

**Planned, not present**
- Items (`items/<stem>.ron`, `assets/items/`, block items generated): ADR 0023 Accepted, step I0 [ROADMAP.md:329](docs/ROADMAP.md); [ADR 0023](docs/adr/0023-item-definition-model.md).
- Tags for items, recipes, loot tables: I5 [ROADMAP.md:337](docs/ROADMAP.md).
- UI layouts (pack screens): U0 ADR, U1 schema, U2 interpreter [ROADMAP.md:332-335](docs/ROADMAP.md).
- Block entities (chests, signs, furnace): B5 [ROADMAP.md:338](docs/ROADMAP.md).
- Luau scripts: S0-S7 [ROADMAP.md:342-358](docs/ROADMAP.md).
- Shader packs (client-installed): row at [ROADMAP.md:105](docs/ROADMAP.md).

### Inferences
- `responds`, `timed`, `spreads` and `interact` are the closest thing to MCreator "procedures": closed, typed event/condition/action tables a visual editor could render without any script runtime.
- An MCreator-like "new item / recipe / GUI / mob" panel has nothing to write to yet; only block, look, family, tag, worldgen, character and option editors have a target format today.

### Gaps
- No sound or particle definition format and no roadmap step for a sound system was found (only "sound profiles" mentioned in [ROADMAP.md:125](docs/ROADMAP.md)).
- No entity/mob definition format or step was found in the sections read.

## 2. Can a third pack (a mod) be created and loaded by the game today?

### Takeaway
No, not as a drop-in mod. The server loads only the engine pack, one game pack and that game pack's dependencies; a mod that depends on the game pack is read (manifest) and then skipped. The client, by contrast, reads every pack folder.

### Cited Findings
- Server: `load_content` parses **every** `content/*/pack.ron`, picks the game pack, computes `pack_set`, and skips folders not in it [game_server/src/startup.rs:171-202](crates/game_server/src/startup.rs).
- `pack_set` = "the engine pack, `game` and every pack it depends on, directly or not; never the content folder's other packs" [blocks/packs.rs:169-195](crates/game_content/src/blocks/packs.rs); unit test `a_world_loads_its_game_and_what_the_game_needs` [blocks/packs/tests.rs:408](crates/game_content/src/blocks/packs/tests.rs). Same statement in [ARCHITECTURE.md:140](docs/ARCHITECTURE.md).
- The loader itself handles N packs: topological order, ties by id, enforced namespaces; "no optional dependency and no override yet" [blocks/packs.rs:1-10](crates/game_content/src/blocks/packs.rs).
- Game choice: `server.ron` `game_pack`, else the world's, else the only pack with `game: true`; several games with no choice is an error [blocks/packs.rs:84-190](crates/game_content/src/blocks/packs.rs), [startup.rs:153](crates/game_server/src/startup.rs). The only server setting is `game_pack` (no mod list) [config/settings.rs:378-381](crates/game_server/src/config/settings.rs).
- The game pack's `worldgen.ron` is read from `content/<game>/` [startup.rs:229](crates/game_server/src/startup.rs); fragments are merged only for loaded packs (:237-266).
- World record: `world.ron` (`WorldMeta`) stores `game_pack`, a verbatim snapshot of `worldgen.ron` and of the fragments `(pack, file, text)`, and `fluid_spread`; no list or versions of loaded packs [world/folder/meta.rs:40-75](crates/game_server/src/world/folder/meta.rs). The database stores a content hash and the block name table [world/database.rs:130,296](crates/game_server/src/world/database.rs); no `world_packs` table exists in `crates/game_persistence/migrations/`, although [ADR 0011](docs/adr/0011-packs-and-manifest.md) describes one.
- Client: `load_block_textures` reads appearances, textures and block tags of **every** pack folder [game_client/src/content.rs:221-247](crates/game_client/src/content.rs); `load_pack_options` too (:88); `load_player_character` requires exactly one game pack among all folders, else errors (:67-84).
- The client never builds a registry: it gets the server's snapshot [ADR 0012:38](docs/adr/0012-content-synchronisation.md). Assets are not transferred: "Binary assets, later (step C5)" [ADR 0012:43](docs/adr/0012-content-synchronisation.md).
- `game` binary: content is loaded once at process start and shared by all solo sessions [game/src/main.rs:68-76](crates/game/src/main.rs), [game/src/solo.rs:40](crates/game/src/solo.rs).
- Content folder: `content/` beside the executable, else the repository's; `VOXEL_CONTENT_DIR` / `content_dir` override [game_content/src/config/content_dir.rs](crates/game_content/src/config/content_dir.rs). A pack's folder name must equal its id.
- ROADMAP "Mods screen" (list packs, `pack.png`, enable/disable per world) is planned and needs "that per-world pack set" first [ROADMAP.md:360-367](docs/ROADMAP.md). ADR 0039: third-party packs, overrides and optional dependencies "stay in phase 6" [ADR 0039:39](docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md). F05 (synced pack sets) waits on multi-pack loading [ROADMAP.md:176](docs/ROADMAP.md).

### Inferences
- **What is missing to play a mod**: (1) a way to select extra packs (server setting and/or per-world pack set) and `pack_set` including them; (2) recording that set (ids + versions) in the world and checking it at open; (3) UI to enable it (Mods screen, world creation: the create form has name, seed and cheats only per [menu/create.rs:1-8](crates/game_client/src/menu/create.rs)); (4) for multiplayer, clients must already have the mod's asset files (no C5); (5) overrides/optional deps if a mod must change an existing block; (6) script runtime for any new mechanic.
- Workarounds that exist today, from code reading (not executed): edit the game pack directly; or add the mod to the game pack's `depends` (then the mod cannot itself depend on the game pack: cycle). A mod posing as a second `game: true` pack would work server-side with `game_pack` set and its own `worldgen.ron`, but `load_player_character` would make `game` and `game_client` fail at start (`SeveralGamePacks`).
- A broken block or appearance file in an unused pack folder would likely stop the client at start (it parses all folders), while the server ignores that pack's blocks.
- `cargo xtask content-report` loads **all** packs [examples/support/pack_files.rs:84-95](crates/game_content/examples/support/pack_files.rs), so it can report "ok" for a mod the server would never load; its usage text ("as the server does", [examples/content_report.rs:30-41](crates/game_content/examples/content_report.rs)) is stale on that point.

### Gaps
- None of these failure modes was run; a runtime check is needed to confirm them.

## 3. Validation and errors; parser style; schema

### Takeaway
Validation is a pure, I/O-free library with typed errors that collects most errors at once, with line/column for syntax and component errors. Types are mostly plain serde derives but Deserialize-only, and there is no JSON Schema or generated reference.

### Cited Findings
- `game_content` has no Bevy and no I/O: functions take file contents as `&str` [game_content/AGENTS.md:18](crates/game_content/AGENTS.md).
- `ParseError { line, col, message }` [lib.rs:140](crates/game_content/src/lib.rs); `ContentError` [lib.rs:148](crates/game_content/src/lib.rs); `LoadError` :355 (`Invalid(Vec<ContentError>)` lists all).
- Block files are read in two passes: components kept as raw text (`ron::value::RawValue`), each parsed alone and its position mapped back, so every bad component is reported at its own line and column [blocks/components/parse.rs:1-4](crates/game_content/src/blocks/components/parse.rs); `ContentError::Component { file, line, col, at, message }` (line 0 = whole list).
- Only `Component` and `Parse` errors carry line/column; many others name only the block, pack or file (`Duplicate`, `OpaqueCutout`, `InvalidProperty`, `TooManyStates`, `UnknownTag`…) [lib.rs:146-350](crates/game_content/src/lib.rs).
- Stages: all manifest errors first, then load order, then all block/tag/validation/cross-reference errors together [blocks/packs.rs:231-400, parse_manifests](crates/game_content/src/blocks/packs.rs). Other RON files stop at the first serde error, then semantic validation collects all [game_content/AGENTS.md:26-28](crates/game_content/AGENTS.md). Appearance and texture errors are reported at once [game_client/src/content.rs:215-220](crates/game_client/src/content.rs).
- At start-up errors propagate with `?` and the program does not start [game/src/main.rs:71-76](crates/game/src/main.rs). Showing them in game is planned (X0) [ROADMAP.md:339](docs/ROADMAP.md).
- `cargo xtask content-report [--content DIR] [--out F] [--against F]`: ids vs 65,536, snapshot bytes vs cap, longest key, texture layers vs 256, per-type states/properties/shapes/support, then start-up checks (appearances, worldgen.ron, player character, registry snapshot); `--against` lists changes with risks marked; non-zero exit on failure; report serialised as RON [examples/content_report.rs](crates/game_content/examples/content_report.rs), [report.rs:60](crates/game_content/src/report.rs), [report/compare.rs:190](crates/game_content/src/report/compare.rs).
- `cargo xtask families [--check] [--pack DIR]` (default `content/mossholm_survival`): expands families, loads the pack as the server does, fails on drift/orphans/collisions, never deletes [examples/families.rs:1-30](crates/game_content/examples/families.rs).
- Parser style: 125 `deny_unknown_fields` occurrences in `game_content/src`; custom deserializers are few: `Condition`, `Scalar`, `FluidOutcomes` [parse.rs:71-135](crates/game_content/src/blocks/components/parse.rs), `unique_faces`, `script_params` [components.rs:166,613](crates/game_content/src/blocks/components.rs), `named_fields` [worldgen.rs:135](crates/game_content/src/worldgen.rs); `SettingValue` is `untagged`.
- `Serialize` is derived only for `ContentPreimage`, `SettingValue`, `FluidRenewal` and the report types (grep of `game_content/src`); `BlockEntry`, `Component`, `AppearanceEntry`, `WorldgenSettings` are read-only.
- No JSON Schema, `schemars` or generated reference in the workspace (grep of `crates/` and `Cargo.toml`); X0 plans "generated content reference and JSON Schema; `cargo xtask mod-check`; declarative renames" [ROADMAP.md:339](docs/ROADMAP.md). ADR 0050 plans one Rust API description generating WIT, Luau definitions and docs [ADR 0050:45](docs/adr/0050-mods-are-written-in-luau-behind-the-wit-contract-inside-a-sa.md).
- `describe_state` is the single wording of a block state, shared by the report and the in-game inspector [game_content/AGENTS.md](crates/game_content/AGENTS.md).

### Inferences
- An editor can call `load_packs`, `parse_appearances`, `load_worldgen`, `ContentReport`, `compare_reports` and `describe_state` in-process: validation matches the server's without a second rule set.
- It cannot round-trip files through serde as is: it needs Serialize derives or a dedicated writer, and must preserve comments (shipped files open with explanatory headers, generated files carry markers).
- Forms cannot be derived automatically today (no reflection/schema); the choices are `schemars`-like derives, a hand-written metadata table (as `section!` does for client settings), or both. Ranges and cross-rules live in validation code and `RULES`, not in the types, so a schema alone would under-describe them. `RULES` is `pub(super)`: it needs exposing.
- A JSON Schema describes JSON, not RON syntax (`all("x")`, `boxes([...])`, `s(30)`); external-editor support would need checking.

### Gaps
- Whether all semantic validators return every error for skins, client options and families was taken from module docs, not tested.

## 4. Reload: what can change without restarting?

### Takeaway
Content has no hot reload: any pack change needs a program restart. World compatibility rules then decide whether an existing world sees or survives the change.

### Cited Findings
- "No hot reload of gameplay data: it would change the `BlockId`s and the prediction under the client's feet. Bevy hot reload stays reserved for client visuals, in dev." [ADR 0009:49](docs/adr/0009-data-driven-content.md); "Registry immutable for the life of the server process" [ADR 0012:40](docs/adr/0012-content-synchronisation.md).
- No file watcher or content reload code found (grep for hot reload / `file_watcher` / `AssetEvent::Modified` in `crates/` and Cargo files); content is read once at start [game/src/main.rs:68-76](crates/game/src/main.rs).
- Content hash: BLAKE3 over name, flags, colour, block types (properties, values, default, group, supports), states and shape tables; aliases excluded [game_content/DESIGN.md "Content hash"](crates/game_content/DESIGN.md); the snapshot also carries light and movement values [INVARIANTS.md:24](docs/INVARIANTS.md). Never hashed: aliases, server-only components, appearances [game_content/AGENTS.md](crates/game_content/AGENTS.md).
- World ids are append-only and never reused; a removed block keeps a placeholder, and the world opens only after consented removal with a verified backup [ADR 0009 amendment](docs/adr/0009-data-driven-content.md), [ADR 0037](docs/adr/0037-missing-content-removed-after-a-verified-backup.md). Renames use `aliases`, `value_aliases`, `former_ids`.
- A world generates from its own snapshot of `worldgen.ron`, fragments and fluid spread; the pack's later edits are never compared [ARCHITECTURE.md:135](docs/ARCHITECTURE.md), [meta.rs:57-75](crates/game_server/src/world/folder/meta.rs).
- Planned: E10 hot reload, "a same-format texture first", after O01; "a collision or id change keeps the coordinated reload" [ROADMAP.md:165](docs/ROADMAP.md); S5 reload command stating per file kind live / command / world reopen [ROADMAP.md:356](docs/ROADMAP.md); U2 layouts reloaded while developing [ROADMAP.md:335](docs/ROADMAP.md).

### Inferences
- For an editor's "test in game" button: restart the game process (or a child process) with `content_dir` pointing at a scratch copy and a disposable world; worldgen changes require creating a new world.
- Appearance/texture edits change no hash, so they are the safe first candidate for live preview; anything adding, removing or reshaping block states needs a fresh session.

### Gaps
- Restart/load time of the game with the shipped pack was not measured (no runs allowed).

## 5. UI technology and reusable widgets

### Takeaway
The client uses first-party `bevy_ui` + `bevy_ui_widgets` with a small themed in-house kit; no egui. It covers menus and settings forms, not an authoring application.

### Cited Findings
- UI kit `crates/game_client/src/ui/`: theme, font, button, switch, slider, cycler, one-line text field, tabs, scroll, focus [ui.rs:1-28](crates/game_client/src/ui.rs); "A one-line text" [ui/text_field.rs](crates/game_client/src/ui/text_field.rs). Never the deprecated `bevy_ui::Interaction/Button` [game_client/AGENTS.md](crates/game_client/AGENTS.md).
- Screens: `AppState` Title / Session / Leaving [app_state.rs:11](crates/game_client/src/app_state.rs); title sub-states spawned on enter with `DespawnOnExit` (title, solo, create, multiplayer, options…) [menu.rs doc](crates/game_client/src/menu.rs).
- Options menu is **generated from metadata**: `FieldMeta` / `FieldKind` (Switch, Integer, Decimal, Text, Choice, ScreenSize, Ron) with label, doc, unit, step, scale, page, level, apply mode [settings/fields.rs:48-135](crates/game_client/src/settings/fields.rs); a row = label, explanation, widget, Reset, error text [menu/options/rows.rs:1-7](crates/game_client/src/menu/options/rows.rs); [ADR 0048:17](docs/adr/0048-the-options-menu-edits-client-settings-live-and-the-game-wri.md). It rejected Bevy reflection with a generic inspector (:22). Packs' settings get their own page.
- No crate references egui or `bevy_feathers` (grep of `crates/` and Cargo.toml files); no file-dialog crate appears in `Cargo.lock`. Bevy features: defaults + `free_camera` [game_client/Cargo.toml:47](crates/game_client/Cargo.toml).
- In-game inspection already exists: F3 block inspector (key, id, type, pack, flags, support, light, boxes) and placement trace (roadmap O02 done) [ROADMAP.md:146-148](docs/ROADMAP.md); a dev-only localhost channel can drive the client (ADR 0027).
- The research report `reports/Modding language and platform design.md` (section "Screens become pack data") recommends bevy_ui for pack UI and egui "debug and admin tools only", and notes Bevy text entry lacks placeholder, masking or undo.

### Inferences
- Reusable for an editor: theme, the simple widgets, the metadata-to-rows pattern. Missing: multi-line text/code editor, dropdown, list/tree/table, colour picker, numeric spinner, image/3D preview panel, file picker, drag and drop, undo/redo.
- An editor as a separate tool (egui or another toolkit) is not constrained by the client's UI rules, but is a new dependency in `[workspace.dependencies]` and a new crate row.

### Gaps
- No decision record on the UI technology of an authoring tool was found.

## 6. Constraints and roadmap dependencies

### Takeaway
An editor must produce data only, reuse the engine's own validators and decision code, name no game content in engine code, keep tunables in config and respect the crate DAG. The written plan puts modder tools (X0) first and postpones a graphical studio until an experiment shows it pays off.

### Cited Findings

**Binding rules**
- Server authority; never trust the client [AGENTS.md:81-82](AGENTS.md).
- Server never sends code; mod code server-side only, outside `game_sim` and prediction [INVARIANTS.md:24](docs/INVARIANTS.md) (INV-17); [ADR 0012](docs/adr/0012-content-synchronisation.md); Luau behind a WIT "events in, validated commands out" contract [ADR 0050:38](docs/adr/0050-mods-are-written-in-luau-behind-the-wit-contract-inside-a-sa.md).
- Engine code names no game content, comments and strings included; only `mossholm:air` and `mossholm.` keys (INV-16 [INVARIANTS.md:23](docs/INVARIANTS.md), [ADR 0039:38](docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md)); `cargo xtask engine-names` scans `crates/` except xtask [xtask/src/engine_names.rs:14-44](crates/xtask/src/engine_names.rs). The game pack is "a mod like any other".
- Every tunable in a validated config file, env read only by the config layers [INVARIANTS.md:29](docs/INVARIANTS.md), [AGENTS.md:91](AGENTS.md).
- Crate dependencies: `ALLOWED_DEPS` [xtask/src/main.rs:190](crates/xtask/src/main.rs): `game_content` may use only `game_voxel` (no Bevy, no I/O); `game_client` never depends on `game_server` or persistence; only `game` depends on both [AGENTS.md workspace map](AGENTS.md). A new editor crate needs a row and its own `AGENTS.md`; no `unwrap` on untrusted pack input.
- Content files and everything in the repo are in English; public GPL repository: no asset whose licence forbids redistribution [AGENTS.md:126](AGENTS.md).
- Generated content is never hand-edited: family members and the `// <grow NAME>` blocks in `worldgen.ron` [game_content/AGENTS.md:90-93](crates/game_content/AGENTS.md).
- Owner's rule (auto-memory note `worldgen-everything-in-ron`, 2026-12-23, recorded in [docs/specs/worldgen.md](docs/specs/worldgen.md) M4): all world generation, shapes included, goes through `.ron` files and is changeable by other packs.

**Written position on an editor**
- D11 verdict: build a compile report and a placement explanation first; "a full graphical editor and live reload of all systems can wait" [MOSSHOLM_AUDIT_CONCEPTION_V3.md:573-619](docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md).
- D12 principle: each rule stays in the Rust module that decides; CLI and panels consume a readable result; a rule re-coded in the editor could disagree with the server (:643).
- E01 Block Editor: edit a RON definition reusing O01 and O02; test: change one property, save a copy, recompile, unrelated properties unchanged (:669). Organisation: commands in `xtask`, in-situ explanations in dev mode, editors in a possible "Mossholm Studio"; before a dedicated app, try E01 on one block family and compare time, errors and fidelity with RON + O01; if the gain is small, improve diagnostics and defer (:680).
- Roadmap rows: E01 waits on that try; E02 shape editor after B3-5; E03 texture studio after B3-5's front face; E04 waits shape profiles (family files are its input meanwhile); E05 waits character art; E06 waits I1; E07 waits particles; E08 waits O07; E09 waits structures; E10 after O01 [ROADMAP.md:156-165](docs/ROADMAP.md). O01 partly done, O02 done (:147-148).
- Report `reports/Modding language and platform design.md`: non-programmers should compose typed data components rather than script; load errors shown in game and a reload loop that says what it reloaded rank above other tools; generate reference and JSON Schema from the Rust types; a `mod-new` template.

**Decision/code divergences an editor would hit**
- ADR 0033 says `pack.ron` has a `format` schema-version number [ADR 0033:41](docs/adr/0033-block-states-and-components.md); `PackManifest` has no such field and refuses unknown fields [pack.rs:30-52](crates/game_content/src/pack.rs).
- ADR 0011's `name`, `optional_depends`, whole-definition override and `world_packs` record are not implemented [ADR 0011:37-43](docs/adr/0011-packs-and-manifest.md), [blocks/packs.rs:8](crates/game_content/src/blocks/packs.rs) (the manifest has `title`).

**Ongoing work (not merged into `mossholm/foundation`)**
- Branches `worldgen/all-in-ron` / `worldgen/sea-biomes` (head `cc4fb47d`) include `15e92648` "Packs change the land, its courses and its caves": fragments may overwrite, add, disable or remove land, course and cave values (its message says "Not compiled nor tested yet" at that commit).
- Branch `content/bodies` (`a21e8fee`) starts ADR 0055 on movement rules.

### Inferences
- **Dependencies of an editor**, in order: (a) multi-pack loading with a per-world pack set (phase 6, Mods screen) so a mod made by the editor can be played at all — this is the first blocker and would need to move ahead of S0-S7, which the roadmap already allows for the client-only Mods screen once the pack set exists; (b) X0 (positioned errors everywhere, generated reference/schema, `mod-check`, renames) — the editor's natural backend, "alongside" phase 5 already; (c) a write path for content types; (d) item/recipe panels after I0/I5; GUI panels after U0-U2; procedure/script panels after S0-S4; (e) A6 (base content embedded in the executable) would change how an editor reads base-game definitions and textures to reference or copy them [ROADMAP.md:91](docs/ROADMAP.md); C5 for sharing mods in multiplayer.
- Building a Studio now would reorder the plan and contradict D11/D12's staged approach; a narrow E01 (block + appearance, validate, launch a test world) is compatible with it. This is a decision for the owner, ideally recorded as an ADR.
- A first editor could run outside the game (depending on `game_content` + `game_voxel` only) for validation and forms; 3D preview identical to the game would require `game_client`'s meshing, hence a larger crate or an in-game mode.

### Gaps
- `reports/Modular content and voxel mods.md` and `reports/Modular block components.md` were not read (only grepped for editor terms); ADRs 0021, 0022, 0058 were only skimmed by title or status.
- `docs/MOSSHOLM_V5` audit was only grepped: its E01-E10 text (V5 lines 338, 1036-1047) appears to repeat V3/V4.
