# Implementation plan: layered configuration (ADR 0020)

Decision: `docs/adr/0020-layered-configuration.md`. Research: `reports/Configuration system.md`, `research_notes/Configuration system/`. Each step is one focused change (< 400 lines where possible), merged and verified before the next. Steps C1 to C3 start after the integrated server (ADR 0018) is merged, because they rewrite `game_server/src/config.rs` and the client connection set-up.

## C0. Shared layer helpers (`game_content/src/config/`)

`game_content` stays free of I/O: the helpers take file contents and an environment lookup closure, the binaries read the disk.

- `ConfigOrigin` (`Default`, `File { path, line, column }`, `Env { name }`, `Cli { flag }`) and `Sourced<T> { value, origin }`.
- `parse_layer::<L>(text, path) -> Result<L, Vec<ConfigError>>`: `ron` 0.12.3 with `deny_unknown_fields` on `L`, every field `Option`; the `SpannedError` position mapped to the error.
- `EnvLookup = &dyn Fn(&str) -> Option<String>` and `env_override::<T: FromStr>(lookup, name)`: one allowlisted variable per field, parse error naming the variable.
- `ConfigErrors` collecting every error (field path, origin, message) with a readable `Display` listing them all.
- Range helpers (`check_range(field, value, min..=max, &mut errors)`), the ceiling rule (a setting may lower a code ceiling, never raise it).
- Template rendering: each config type exposes `fn template() -> String`, a commented RON file built from its field docs and defaults (hand-written per type through a small macro or a `const` table; no proc-macro dependency).
- Tests: unknown key refused with its position, several errors reported at once, env parse error names the variable, precedence default < file < env < CLI on a toy layer.

## C1. Server file (`game_server/src/config/`) (done)

Done as planned, with these choices: the client timeout stays lightyear's default (not a setting yet); the netcode key still defaults to the public dev key (the dev client signs its own tokens; required once the token backend exists); the streaming settings are validated and exposed (`ServerConfig::interest`, `streaming_window`) and wired by S2; `ServerConfig` is not an ECS resource (it holds the key): `add_server_plugins` inserts the derived `EditLimits` and `game_net::InputLimits`; the file has a `version: 1` field; `cargo xtask config-template` runs `game_server --print-config-template`, and `cargo xtask ci` checks it.

- `ServerConfig` (bind address, allow LAN, max players, streaming radius/half-height/window caps, edit and input rate limits, client timeout, worldgen cache size, log level) and `ServerConfigLayer`; `server.ron` path from `VOXEL_SERVER_CONFIG` (default `server.ron` in the working directory, generated from the template if missing, with a log line).
- `VOXEL_BIND_ADDR` replaces `VOXEL_SERVER_ADDR` (old name read with a deprecation warning); `check_exposure` (INV-20) runs on the merged value.
- Netcode key: `VOXEL_NETCODE_KEY` or `VOXEL_NETCODE_KEY_FILE`, held in `secrecy::SecretBox<[u8; 32]>` (add `secrecy` 0.10.3 to `[workspace.dependencies]`, check `cargo deny`); test that `format!("{:?}", config)` contains no key byte pattern.
- The two `MAX_RADIUS` are renamed by meaning (`MAX_WORLD_RADIUS`, `MAX_STREAMING_RADIUS`); the seed is logged at `debug` only.
- Start-up log: effective configuration with the origin of each value.
- `cargo xtask config-template [--check]` writes or checks `config/server.ron.example`.

## C2. World settings locked at creation (`game_server/src/world/`) (done)

Done with step S4a-1 of `reports/Persistence.md` (ADR 0020 amendment of 2026-12-10), with these choices: `world.ron` is written once and holds no opened-by history (mutable state goes to the world database, S4a-2); no radius (the world is generated on demand) and no spawn point (computed from the generator) in it; the pack list and content hash wait for the content hash (ADR 0012); the snapshot is the pack file's text, verbatim, with an FNV-1a 64 hash; only a seed **set** by file or environment must match (the default is not a request; the template documents `seed` without writing it), and the pack's settings must equal the snapshot (compared parsed); the error names the requested seed, not the world's. No `.bak` yet: there is no migration before a second format. `world.lock` (`File::try_lock`) keeps a second process out. Code: `crates/game_server/src/world/folder.rs` (+ `folder/meta.rs`, tests in `folder/tests.rs`), `game_worldgen::GENERATOR_VERSION`. Settings `world_name` (`VOXEL_WORLD`) and `worlds_dir` (`VOXEL_WORLDS_DIR`).

- A world directory (`worlds/<name>/`, name from `server.ron`, `VOXEL_WORLD` override). At creation: `world.ron` written once (version, seed, radius, worldgen settings snapshot and hash, algorithm version, pack list and content hash, spawn point, opened-by history). At load: the stored snapshot is used for generation; a different seed, radius or worldgen hash requested by file, env or CLI is an error that names both values.
- Atomic write (temp file + rename), `.bak` before a migration rewrite.
- Tests: create then reopen gives identical chunks; reopening with another seed fails; tuning `content/mossholm/world/worldgen.ron` does not change an existing world.

## C3. Worldgen values still in code (`game_content` + `game_worldgen`) (done)

Done with these names: `default_block` (stone), `shore_block` (sand near sea level), `surface_depth` (1 to 32), `bedrock: Option<(block, max_layers, salt)>` (`max_layers` 1 to 32, salt unique among the noise salts; `None` replaces "no `mossholm:bedrock` block in the registry" as the way to have no floor). Every block named must exist in the registry. The shipped file keeps `version: 1`: chunks do not change, and the goldens did not move.

- `worldgen.ron` gains `surface_depth`, `bedrock_layers`, the bedrock salt name and the block names (stone, sand/filler defaults, bedrock); validation ranges; `version` bump of the shipped file.
- The frozen copy `tests/data/worldgen.ron` gains the same values with the current constants: **goldens must not move** (proof that the move is a pure refactor).

## C4. Simulation rules (`game_sim`)

- `SimRules` (the 13 player physics integers, edit cooldown, reach, eye height) as a resource with a `const DEFAULT`; `step_player` and `try_edit` read it instead of the constants; `TERMINAL_FALL_SPEED` keeps a code ceiling.
- Same values on both sides today; making it pack data sent in the registry snapshot waits for N8 (ADR 0012). Determinism tests unchanged.

## C5. Client settings (`game_client/src/settings/`) (done, awaiting build)

Done with these choices (ADR 0020 amendment of 2026-12-09): the file is **`client.ron`** (owner's decision, the pair of `server.ron`), in `dirs::config_dir()/voxel-mmo/` (`dirs` 7.0.0, chosen over `directories` 6.0.0 and `etcetera` 0.11.0), overridable with `VOXEL_CLIENT_CONFIG`; `version: 1`; read as a `ron::Value` then field by field, so a faulty value is reset to its default with a warning naming the field and its line and column, and the file rewritten atomically with a `.bak`; a newer version is read but never rewritten; only the values set are written, the others as commented defaults; invalid environment variables stay errors. Sections override the code defaults of `DebugSettings`, `FreeCameraSettings`, `MeshingSettings`, `GrassSettings`, `ToonSettings` (preset name and outlines), `FlyControls` and `RemoteSettings`; key bindings, colours and graph scales stay code values (Bevy `KeyCode` is not serialized yet). `ViewDistance` (`video_options/view_distance.rs`, default 8, range 2 to 32) is loaded and inserted; sending it to the server and the fog belong to the view distance work. `cargo xtask config-template` writes and checks `config/client.ron.example` too (`game_client --print-config-template`).

- Research first (crate for the user config directory: `directories`/`dirs`/`etcetera`, versions and licences verified).
- `ClientSettings` (view distance requested, mouse sensitivity, zoom step, keybindings, mesh upload budget and task count, shadows, UI scale, fog derived from view distance) in `client.ron`, versioned, **recoverable**: a faulty value is reset to its default with a warning and the file rewritten by the game. Still to come as settings: mouse sensitivity and zoom of the orbit camera, keybindings, shadows, UI scale, the texture sampler.
- `VOXEL_CONNECT_ADDR` replaces the client's `VOXEL_SERVER_ADDR`. View distance request capped by the server's streaming radius (message added with the streaming work, S2; done in protocol v7, ADR 0014 amendment of 2026-12-10: `ViewDistance` in `game_client::video_options::view_distance` is the setting, loaded from `client.ron`).

## C6. Enforcement

- xtask check: `std::env::var` only inside the config modules (allowlist of files).
- CI: `cargo xtask config-template --check`.
- Docs: `ARCHITECTURE.md`, crate `AGENTS.md`, `GLOSSARY.md` (scope, layer, origin), run configurations in `.run/` updated for the new variables.
