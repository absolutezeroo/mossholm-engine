# Configuration system: scopes, layers, validation

The project needs every tunable in validated files, with environment variables only as overrides, and no silent fallback. Established games converge on **four scopes** that never mix: a server file, data stored *with each world* and locked at creation, content packs, and a client options file written by the game itself. No Rust crate covers the whole need without losing what the content packs already give us (RON with `deny_unknown_fields`, every error reported with its line and column), so the recommended design is a small in-house layer: each source is parsed into an all-optional "layer" struct, the layers are merged, and one validator produces the typed configuration while collecting every error. Simulation constants that client prediction depends on are a separate case: they never become server-only settings. Detailed notes and sources: `research_notes/Configuration system/` (`game_config_practices.md`, `rust_config_ecosystem.md`, `tunables_inventory.md`).

## Games split configuration into four scopes

**Server or instance file.** Minecraft `server.properties` ([wiki](https://minecraft.wiki/w/Server.properties)), Factorio `server-settings.json` ([wiki](https://wiki.factorio.com/Multiplayer)), Vintage Story `serverconfig.json` ([wiki](https://wiki.vintagestory.at/Server_Config)) and Veloren `server_config/settings.ron` ([book](https://book.veloren.net/players/server-hosting/configuration.html)) hold operator settings: address, player cap, view distance cap, timeouts. Access lists (ops, whitelist, bans) live in separate files edited by commands.

**Per-world data, locked at creation.** The seed and the generator settings are saved with the world: Minecraft `level.dat` ([wiki](https://minecraft.wiki/w/Java_Edition_level_format)), Luanti `world.mt` and `map_meta.txt` ([world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)), Factorio map-gen-settings used only with `--create` ([wiki](https://wiki.factorio.com/Command_line_parameters)). Luanti marks mapgen settings `world_creation` ("only applied to new worlds") and refuses to change them once the map exists ([map_settings_manager.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/map_settings_manager.cpp)); Vintage Story marks most worldgen options "available only during world create stage" ([wiki](https://wiki.vintagestory.at/World_Configuration)). Veloren is the counterexample: the seed lives in the server file and the world is regenerated at every start unless the admin switches `map_file` to `Load` ([book](https://book.veloren.net/players/world-generation.html)). For us, an existing world started with a different `VOXEL_SEED` must be an **error**, not a new world.

**Content packs** are a separate, per-world layer. Minecraft data packs reload only partly, and never their worldgen parts ([wiki](https://minecraft.wiki/w/Data_pack)). This matches our `worldgen.ron` in the `core` pack.

**Client options** are written by the in-game UI. Only Minecraft `options.txt` carries a version (the data version of the last client that saved it) to upgrade old files ([wiki](https://minecraft.wiki/w/Options.txt_(Java_Edition))). The server caps the client's view distance in both Minecraft (`view-distance`) and Veloren (`max_view_distance`, client request `SetViewDistance`, [docs](https://docs.veloren.net/veloren_common_net/msg/client/enum.ClientGeneral.html)).

## Self-describing settings and strict validation

Luanti's `settingtypes.txt` declares, for each setting, its type, default, range, scope and documentation, and the settings menu is generated from it ([settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)). Factorio mod settings do the same and add the startup / runtime-global / runtime-per-user split ([wiki](https://wiki.factorio.com/Tutorial:Mod_settings)). The equivalent for us is one Rust type per scope whose fields carry a default, a range and a scope (`world_creation`, `restart`, `runtime`), with a generated, commented default file.

Veloren's `EditableSetting` is the best model for versioned files: an on-disk enum per version, infallible `Legacy → Current` migrations chained version by version, validation on every edit, atomic write, and a typed error separating "validation failed, nothing changed" from "applied but not saved" ([editable.rs](https://docs.veloren.net/src/veloren_server/settings/editable.rs.html)). Two parts are **not** to copy: it renames an invalid file and silently starts on defaults, and its main `settings.ron` falls back to full defaults on a parse error ([mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/settings/mod.rs)). The server and world files must fail fast with every error listed; only the client file may recover by resetting the faulty values.

Hot reload is narrow everywhere: Minecraft `/reload` keeps the previous data if a reload fails, and `server.properties`, registries and worldgen need a restart. Settings safe to change live are the ones that touch neither the world nor the protocol (player cap for new connections, rate limit thresholds, log level, MOTD).

## The Rust ecosystem offers no drop-in solution

| Crate (version, 2026-12-08) | RON | Typed | Error position | Status |
|---|---|---|---|---|
| `figment` 0.10.19 | no provider | yes | key path + source, no line | no release since 2024-05 |
| `config` 0.15.27 | yes | loose string paths | weak | active |
| `confique` 0.5.0 | no (TOML/YAML/JSON5) | yes, layer type + template generation | from the format parser | active (2026-11) |
| `clap` 4.6.10 | n/a | yes, `#[arg(env)]`, `hide_env_values` | n/a | active |

Sources: [figment](https://docs.rs/figment/latest/figment/), [config](https://crates.io/crates/config), [confique](https://github.com/LukasKalbertodt/confique), [clap](https://docs.rs/clap/latest/clap/_derive/index.html). Libraries that merge before deserializing lose the file position. `ron` 0.12.3, already in the workspace, gives `SpannedError` with 1-based line and column, and `deny_unknown_fields` errors ([ron error](https://docs.rs/ron/0.12.3/ron/error/index.html)). Recommendation: parse each file layer with `ron` into a `*Layer` struct (all fields `Option`, `deny_unknown_fields`), read an **allowlist** of `VOXEL_*` variables (each parsed with the field's own type, error naming the variable), merge defaults < file < env < CLI, then validate once, recording the source of each value for the startup log. The security checks (`check_exposure`) run on the final merged value, so no override can skip them.

**Format.** RON everywhere keeps one parser and matches content packs and Veloren. TOML would bring editor validation through a `#:schema` directive ([taplo](https://taplo.tamasfe.dev/configuration/directives.html)) and comment-preserving rewrites with `toml_edit`, which matters for a client file the game rewrites. RON written back from code loses comments; the client file can avoid that by being written only by the game (comments regenerated from the field docs).

**Secrets.** `secrecy` 0.10.3 prints `[REDACTED]` in `Debug`, zeroizes on drop and requires `expose_secret()` ([docs](https://docs.rs/secrecy/0.10.3/secrecy/)). The netcode key never goes in a config file: env variable or a file path (`VOXEL_NETCODE_KEY_FILE`), required on a dedicated server, generated per session in solo, covered by a test that the config's `Debug` contains no secret.

**Hot reload**, later: Bevy 0.20 `file_watcher` uses `notify-debouncer-full` 0.7.0, so pin that version to avoid two `notify` in the tree. The watcher only signals; parsing runs on a task pool; a channel swaps the config at a tick boundary; a failed validation keeps the old config.

## Where our ~90 tunables belong

Only env variables are configurable today (`crates/game_server/src/config.rs`, `crates/game_client/src/net/connection.rs`); everything else is a `const`. The inventory classifies each value:

- **Simulation rules that prediction depends on** (13 player physics integers in `game_sim/src/physics/player.rs`, `EDIT_COOLDOWN_TICKS`, `EDIT_REACH`, `EYE_HEIGHT`): never a server-only setting, or every client mispredicts permanently. Group them into one `SimRules` struct with a const default; later, pack data sent as integers in the registry snapshot (ADR 0012) and covered by the content hash. Minecraft took the same route with per-entity attributes sent to the client (`gravity`, `jump_strength`, `step_height`, `block_interaction_range`, [wiki](https://minecraft.wiki/w/Attribute)); Veloren keeps compile-time constants ([GRAVITY](https://docs.veloren.net/veloren_common/consts/constant.GRAVITY.html)). `TERMINAL_FALL_SPEED` keeps a code ceiling because it bounds the collision sweep.
- **Server file** (with code ranges and ceilings): bind address, LAN flag, player cap (16), interest radius and half-height (8/4, plus a client request capped by the server), in-flight window (32), input messages per frame, edit token bucket, worldgen cache size, client timeout.
- **World, locked at creation**: seed, world radius, worldgen settings snapshot and hash, algorithm version, global map resolution, spawn point.
- **Pack data** (`worldgen.ron`): `SURFACE_DEPTH`, `BEDROCK_LAYERS`, the bedrock salt and the block names `core:stone`/`core:sand`/`core:bedrock` still written in `game_worldgen` code.
- **Client file**: view distance, mouse sensitivity, zoom, keybindings, mesh upload budget and task count, shadows, UI scale, fog (which must follow the view distance).
- **Stay in code**: `MAX_CHUNK_PAYLOAD_LEN` (INV-19), the X1 exposure refusal, the dev key outside `dev`, protocol and format constants, `TICK_HZ` (ADR-level), the 4×8×4 density lattice (algorithm structure), the hard ceilings that bound server work.

Problems the inventory found: two different `MAX_RADIUS` in `game_server`; `VOXEL_SERVER_ADDR` means "bind" on the server and "connect to" on the client, which collides in the integrated `game` binary; fog ends at 250 blocks while the client draws 192; the seed is logged at `info` level.

## Proposed sequence

1. **ADR**: four scopes, layer model, precedence, failure policy, secrets, format.
2. **Config crate work**: a small `game_config` module (or inside `game_content`) with the layer/merge/validate helpers and the RON error reporting already used by packs.
3. **Server file** `server.ron` + world metadata locked at creation (stored next to the world; SQLite later), split of `VOXEL_SERVER_ADDR`.
4. **`worldgen.ron`** gains the values still in code.
5. **`SimRules`** struct in `game_sim` (pack data synced through the registry snapshot when N8 lands).
6. **Client `client.ron`** (named `settings.ron` in this report's first version; renamed by the owner on 2026-12-09) written by the game, versioned, recoverable.

## Gaps

Enshrouded's official page refused access; no source on file permission checks for secrets in any game; the server setting ranges are proposals until measured with bots; Veloren's default view distance is not confirmed from a primary source; whether a lightyear channel's priority must match on both sides was not checked.
