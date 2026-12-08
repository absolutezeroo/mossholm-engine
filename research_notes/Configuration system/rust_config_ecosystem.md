# Rust configuration ecosystem (December 2026) for a layered, validated, hot-reloadable config system (Bevy 0.20 voxel MMO)

Research date: 2026-12-08. Versions come from the crates.io API (`https://crates.io/api/v1/crates/<name>`), queried that day. "Local source" means the file was read in `~/.cargo/registry/src/index.crates.io-*/` on the developer machine.

## Q1. Layering crates: figment, config-rs, confique, twelf, serde-env/envy, clap (RON support, error quality, deny_unknown_fields across layers, maintenance, licences)

### Takeaway
None of the layering crates gives all four of: RON, file line/column in errors, active maintenance and typed layers. `config` 0.15.27 has a `ron` feature, but its values are loosely typed. `figment` 0.10.19 is typed, but it has no RON provider, its errors name the key and file without a line, and it has had no release since May 2024. `confique` 0.5.0 (Nov 2026) is the most active typed option, with derive-generated layers and template generation, but it reads only TOML, YAML and JSON5. Given our existing RON + `deny_unknown_fields` + span-based validation, the realistic options are: (a) a small home-made layering step (defaults, then RON file, then env, then CLI) over serde with our own error type, or (b) figment/figment2 with a custom RON `Provider`. Both are inferences; details below.

### Cited findings

**Version, maintenance and licence snapshot (crates.io API, 2026-12-08)**

| Crate | Latest stable | Last publish | Total / recent downloads | Licence |
|---|---|---|---|---|
| `figment` | 0.10.19 | 2024-05-17 | 52.3 M / 14.9 M | MIT OR Apache-2.0 |
| `figment2` (fork) | 0.11.5 | 2026-04-20 | 0.40 M / 0.19 M | MIT OR Apache-2.0 |
| `config` (config-rs) | 0.15.27 | 2026-09-30 | 137.6 M / 25.7 M | MIT OR Apache-2.0 |
| `confique` | 0.5.0 | 2026-11-22 | 0.72 M / 0.26 M | MIT OR Apache-2.0 |
| `twelf` | 0.15.0 | 2024-03-11 | 0.41 M / 0.06 M | MIT |
| `serde-env` | 0.3.1 | 2026-12-02 | 3.7 M / 1.0 M | Apache-2.0 |
| `envy` | 0.4.2 | 2021-01-04 | 26.1 M / 5.6 M | MIT |
| `clap` | 4.6.10 | 2026-11-24 | 1.44 B / 324 M | MIT OR Apache-2.0 |

Source: crates.io API — [figment](https://crates.io/crates/figment), [figment2](https://crates.io/crates/figment2), [config](https://crates.io/crates/config), [confique](https://crates.io/crates/confique), [twelf](https://crates.io/crates/twelf), [serde-env](https://crates.io/crates/serde-env), [envy](https://crates.io/crates/envy), [clap](https://crates.io/crates/clap)

**figment 0.10.19**
- The built-in providers are `Env` (feature `env`), `Toml` (`toml`), `Json` (`json`) and `Yaml`/`YamlExtended` (`yaml`), plus `Serialized`, `(key, value)` tuples and `Jail` (feature `test`, a sandboxed env and filesystem for tests). The docs do not mention RON, so RON would need a custom `Provider` impl. — [docs.rs figment](https://docs.rs/figment/latest/figment/)
- Errors carry the `path` of the offending key and `Metadata`: the source name, a `Source` enum and the code location where the provider was added. The documented example reads "key `debug.port` in TOML file App.toml". The docs mention no line or column. — [docs.rs figment](https://docs.rs/figment/latest/figment/)
- Profiles: the built-ins are `Default` and `Global`, chosen with `select`. `nested()` turns top-level keys into profiles. — [docs.rs figment](https://docs.rs/figment/latest/figment/)
- `Env::prefixed("APP_")` strips the prefix. `split("_")` maps `APP_FOO_KEY=20` to `foo.key = 20`. Keys are lowercased by default (`lowercase(false)` turns this off) and lookups are case-insensitive. Values are parsed as TOML-like literals (bools, ints, floats, `[..]` arrays, `{k=v}` dicts, quoted strings). The provider also offers `filter`, `map`, `filter_map`, `only` and `ignore`. — [docs.rs figment::providers::Env](https://docs.rs/figment/latest/figment/providers/struct.Env.html)
- Upstream's last release is 0.10.19, published 2024-05-17 ([crates.io](https://crates.io/crates/figment)). `figment2` calls itself a "Remaintained fork of figment" and gives no reason or change list in its README ([GitHub lmmx/figment2](https://github.com/lmmx/figment2)). A web search found no upstream statement about maintenance.

**config-rs 0.15.27**
- It supports JSON, TOML, YAML, INI, RON, JSON5 and Corn, each behind a feature flag (RON needs the `ron` feature). A `Format` trait handles custom formats. — [GitHub rust-cli/config-rs](https://github.com/rust-cli/config-rs)
- Values are loosely typed, can be read as any type with a reasonable conversion, and are addressed with JSONPath-like strings (`databases[0].name`). It cannot write changed values back to files. The repository had 112 open issues and 28 open PRs when fetched. — [GitHub rust-cli/config-rs](https://github.com/rust-cli/config-rs)
- confique's README calls config-rs "loosely typed", with string paths, no schema, and repeated code needed for templates. — [GitHub confique](https://github.com/LukasKalbertodt/confique)

**confique 0.5.0**
- It reads TOML, YAML and JSON5 files, env vars and any serde Deserializer. CLI is covered by deriving `clap::Args` on the layer type, which the changelog describes as an example, not a built-in layer. RON is not mentioned. — [README](https://github.com/LukasKalbertodt/confique), [CHANGELOG](https://raw.githubusercontent.com/LukasKalbertodt/confique/main/CHANGELOG.md)
- Derive attributes: `default`, `env`, `validate`, `nested`, `parse_env` and `layer_attr`. Sources are loaded with a builder chain such as `.env().file(...).file(...).load()`. — [README](https://github.com/LukasKalbertodt/confique)
- `toml::template`, `yaml::template` and `json5::template` generate a commented sample config from doc comments, default values and env var names. — [README](https://github.com/LukasKalbertodt/confique)
- 0.5.0 (2026-11-22): the layer type is now public as `{Name}Layer`, and each field gets `validate_{field}` and `deserialize_{field}` functions. `null` always means "not set". `FileFormat` became `#[non_exhaustive]`. MSRV is 1.88. — [CHANGELOG](https://raw.githubusercontent.com/LukasKalbertodt/confique/main/CHANGELOG.md)
- 0.4.1 (2026-11-19): `layer!` and `config!` macros, and `Layer::validate()`. Field validation errors now include the field name. 0.4.0 (2025-10-27) renamed `Partial` to `Layer` and allowed several `validate` attributes per field. 0.3.0 (2024-10-18) added validation (`validate = path`, assert-style syntax, struct-level validation). — [CHANGELOG](https://raw.githubusercontent.com/LukasKalbertodt/confique/main/CHANGELOG.md)
- The README says the core interface "is unlikely to change much". The repository had about 227 stars. — [GitHub confique](https://github.com/LukasKalbertodt/confique)

**clap 4.6.x (derive + `env` feature)**
- `#[arg(env)]` / `env = "NAME"` maps to `Arg::env` and needs the `env` cargo feature. Without a value, the variable name defaults to the case-converted field name, controlled by `rename_all_env` (default `SCREAMING_SNAKE_CASE`). — [docs.rs clap _derive](https://docs.rs/clap/latest/clap/_derive/index.html)
- `Arg::hide_env_values(true)` hides env var values in `--help` and is documented as "useful when ENV vars contain sensitive values". — local source `clap_builder-4.6.7/src/builder/arg.rs` (equivalent: [docs.rs Arg::hide_env_values](https://docs.rs/clap/latest/clap/struct.Arg.html#method.hide_env_values))

**ron 0.12.3 (already used by content packs)**
- `ron::error::SpannedError { code: Error, span: Span }`, with `Span { start: Position, end: Position }` and `Position { line, col }`, both 1-based. `Error` is `#[non_exhaustive]` and includes `NoSuchStructField`, which is the error `deny_unknown_fields` produces. — local source `ron-0.12.3/src/error.rs` (equivalent: [docs.rs ron::error](https://docs.rs/ron/0.12.3/ron/error/index.html))

### Inferences
- `deny_unknown_fields` across layers: in figment and config-rs, all layers are merged into a dynamic value tree before the single typed deserialize. A typo in the file and a stray `APP_*` env var then both surface as unknown-field errors against the merged tree. figment's error reports the key path and the source name, but not the line. This comes from the documented architecture (figment "aggregates layers in a dynamic store", per the confique README), not from a test. Verify with a spike before committing.
- RON line/column is only available when the RON text is deserialized directly with `ron::Options::from_str`/`from_reader`. Once a provider converts RON into a figment `Value` or config-rs `Value`, spans are lost. To keep the "all errors with line:col" quality of the content-pack validator, parse each file layer directly with ron into a typed "layer" struct (every field `Option<T>` + `deny_unknown_fields`), then merge typed layers. That is the confique `Layer` pattern, and it can be done by hand or with confique plus a custom RON loader (confique accepts "any serde Deserializer").
- Env overrides (`VOXEL_*`) are best restricted to an explicit allowlist of keys (figment's `only`, or a hand-written table). This avoids the double-underscore ambiguity and the risk that a stray env var could change behaviour (an invariant-style concern).
- `envy` (last release 2021) and `twelf` (last release 2024-03) look dormant by publish date. `serde-env` is active, but licensed Apache-2.0 only (fine for `cargo deny` if Apache-2.0 is allowed).

### Gaps
- Whether figment2 0.11.x adds RON, line numbers or other changes: its README states nothing ([GitHub](https://github.com/lmmx/figment2)), and its changelog was not read.
- config-rs error quality (key path, file position) and env separator behaviour were not documented on the README fetched. The issue tracker was not reviewed.
- clap's precedence between CLI arg, env var and default was not confirmed from docs within the budget. The widely known behaviour (CLI > env > default) is unverified here.

## Q2. Schema and docs: schemars, generated commented default config, serde_path_to_error

### Takeaway
`schemars` 1.2.3 (MIT) produces JSON Schema from serde types. That helps editors only for TOML (Taplo / Even Better TOML read `#:schema`) or JSON/YAML. RON has no JSON Schema tooling. The RON options are `ron-schema` (its own `.ronschema` format) and `roniker` (a toolkit for custom RON language servers). For "generated documentation", the strongest ready-made path is confique-style templates, which are TOML/YAML/JSON5 only. For RON you would generate a commented default file yourself from doc comments (a derive or a `const META` table).

### Cited findings
- `schemars` 1.2.3, MIT, published 2026-10-12, about 294 M recent downloads. Default features are `derive` and `std`, with optional `preserve_order` and `raw_value` (local `schemars-1.2.3/Cargo.toml`). It depends on `serde_json` for those features. — [crates.io schemars](https://crates.io/crates/schemars)
- Taplo associates a JSON Schema with a TOML document through a `#:schema <path-or-url>` header directive. Relative paths resolve against the document, and more than one directive gives undefined behaviour. — [Taplo directives](https://taplo.tamasfe.dev/configuration/directives.html)
- `ron-schema` / `ron-schema-cli` validates RON against its own `.ronschema` format. The project says RON lacks a JSON Schema equivalent. Recent versions add JSON error output, imports, defaults and warnings. — [docs.rs ron-schema-cli 0.10.0](https://docs.rs/ron-schema-cli/), [docs.rs ron-schema 0.8.0](https://docs.rs/ron-schema/0.8.0/ron_schema/)
- `roniker` 0.2.0 is a library for building custom RON language servers from Rust config structs, used with editors such as Helix. — [docs.rs roniker 0.2.0](https://docs.rs/crate/roniker/0.2.0)
- confique templates are generated from doc comments, default values and env var names, for TOML, YAML and JSON5. — [confique README](https://github.com/LukasKalbertodt/confique)
- `serde_path_to_error` 0.1.20 (MIT OR Apache-2.0, dtolnay, published 2025-09-15) and `serde_ignored` 0.1.14 (dtolnay) are both actively downloaded (153 M and 27 M recent). — [crates.io serde_path_to_error](https://crates.io/crates/serde_path_to_error), [crates.io serde_ignored](https://crates.io/crates/serde_ignored)

### Inferences
- `serde_path_to_error` wraps any Deserializer, so it can be combined with `ron::Deserializer` to get both the key path (`network.max_players`) and ron's `Span`. In a merged-layer design, it is how env and CLI layer errors get a key path, since they have no file position.
- `serde_ignored` is an alternative to `deny_unknown_fields`: it collects unknown keys as warnings instead of failing hard. This is useful for forward compatibility when an older binary reads a newer config. It is a policy choice to make in the ADR.
- If the config format stays RON, editor validation probably means accepting ron-schema/roniker (niche, low adoption) or doing without editor validation and relying on our own validator, run by `cargo xtask` / the server at startup.

### Gaps
- No primary source was read showing `serde_path_to_error` + `ron` 0.12 interop, or `schemars` derive interplay with `deny_unknown_fields` (schemars normally emits `additionalProperties: false`). Not verified.
- ron-schema and roniker adoption and maintenance (download counts, licence) were not checked.

## Q3. Format choice: RON vs TOML for human-edited server and client settings

### Takeaway
Veloren, the closest Rust voxel MMO precedent, uses RON for its server settings files, with pretty serialization and versioned migrations. TOML has better general editor support (Taplo plus JSON Schema) and is the convention for Rust tools. The repo already ships RON (ron 0.12.3) with a span-aware validator, so one format (RON) minimises dependencies and validator code. TOML would buy editor schema validation and familiarity for server admins. This is a trade-off, not a clear winner.

### Cited findings
- Veloren's `EditableSetting` loads with `ron::de::from_reader` and saves with `ron::ser::to_string_pretty(&raw, PrettyConfig::default())`. — [Veloren server/src/settings/editable.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/settings/editable.rs)
- `toml` 1.2.3 (spec 1.1.0) and `toml_edit` 0.25.21 (format-preserving edits), both MIT OR Apache-2.0, published 2026-11-25. — [crates.io toml](https://crates.io/crates/toml), [crates.io toml_edit](https://crates.io/crates/toml_edit)
- `ron` 0.12.3, MIT OR Apache-2.0, published 2026-10-28. — [crates.io ron](https://crates.io/crates/ron)
- TOML gets JSON Schema validation through Taplo `#:schema`. RON has no JSON Schema equivalent. — [Taplo](https://taplo.tamasfe.dev/configuration/directives.html), [ron-schema-cli](https://docs.rs/ron-schema-cli/)
- confique's template generator supports TOML but not RON. — [confique README](https://github.com/LukasKalbertodt/confique)

### Inferences
- `toml_edit` would let the client settings UI rewrite `client.toml` while keeping the user's comments. RON has no format-preserving editor I found, so writing RON back from code (as Veloren does) loses user comments. This matters for client settings changed in-game.
- A possible split: RON for content (data authored like code, enums and tuples, e.g. `BlockShape::Slab`) and TOML for operator- and user-facing settings (flat key/value, comments preserved, schema in editors). The other option is RON everywhere, for one parser and one validator. Either is defensible. Note that ron is already a dependency, while toml is already in the lockfile transitively (several `toml` versions are present in the local registry, which shows it in the dependency tree).

### Gaps
- No survey of other Rust game servers (e.g. Minecraft-like servers in Rust) was done within the budget. "Many servers use TOML" remains unverified here.

## Q4. Hot reload: notify / notify-debouncer-full, Bevy 0.20 file_watcher, custom watcher thread into the tick

### Takeaway
Bevy 0.20.1's `file_watcher` feature uses `notify-debouncer-full` **0.7.0**. The latest releases are `notify` 9.0.0 and `notify-debouncer-full` 0.8.0 (2026-11-21). A custom config watcher should pin debouncer-full 0.7 to avoid two notify versions in the tree. Bevy's asset watcher is tied to `AssetPlugin` and the `multi_threaded` feature. A small dedicated debouncer thread that only signals "file X changed", followed by an async read-and-parse task whose result goes through a channel into a system at a tick boundary, keeps blocking I/O out of the tick.

### Cited findings
- `bevy_asset` 0.20.1: feature `file_watcher = ["notify-debouncer-full", ..., "multi_threaded"]`, and `embedded_watcher = ["file_watcher"]`. The dependency is `notify-debouncer-full = { version = "0.7.0", default-features = false }`, non-wasm only. — local source `bevy_asset-0.20.1/Cargo.toml`
- `FileWatcher::new(path, sender: Sender<AssetSourceEvent>, debounce_wait_time)` is built on `notify_debouncer_full::new_debouncer`. Its doc says debouncing "introduces a small delay ... but it helps reduce event duplicates. A small delay is also necessary on some systems to avoid processing a change event before it has actually been applied." The default debounce is `Duration::from_millis(300)` (`io/source.rs`). Hot reload can be toggled at runtime with `AssetPlugin::watch_for_changes_override: Option<bool>`. — local source `bevy_asset-0.20.1/src/io/file/file_watcher.rs`, `src/io/source.rs`, `src/lib.rs`
- `notify` 9.0.0 (2026-11-21), CC0-1.0 licence, MSRV 1.91: `Watcher::update_paths` replaces `paths_mut`, `Config` is no longer `Copy`, `ErrorKind` matches need a wildcard arm, and `Config::with_event_kinds` filters events. With `futures`/`tokio` features, an unbounded channel sender can be the handler. 8.2.0 (2025-08-03) reports hitting inotify `max_user_watches`. 8.1.0 fixed a Windows hang when trashing folders. 8.0.0 (2025-01-10) had MSRV 1.77. — [notify CHANGELOG](https://raw.githubusercontent.com/notify-rs/notify/main/notify/CHANGELOG.md)
- `notify-debouncer-full` 0.8.0 and `notify-debouncer-mini` 0.8.0 were published 2026-11-21, MIT OR Apache-2.0. — [crates.io notify-debouncer-full](https://crates.io/crates/notify-debouncer-full)
- Local registry contains `notify-8.2.2` and `notify-types-2.3.1`, consistent with debouncer-full 0.7 pulling notify 8.x. — local `~/.cargo/registry/src` listing

### Inferences
- Licence check: `notify` is CC0-1.0. Confirm `deny.toml` allows CC0-1.0 (it is already in the tree through Bevy's `file_watcher` if the client enables it).
- Server: the headless server probably does not enable `file_watcher`, since Bevy features are additive and server default features are off per AGENTS.md. A watcher only for `server.ron`/`world.ron` (directory watch, because editors save through rename) is cheap. The debouncer callback should do no parsing, only `try_send` a path into a crossbeam/async channel. Parsing and validation should run on `IoTaskPool`/`AsyncComputeTaskPool`. A `FixedUpdate`/`PreUpdate` system then swaps in the validated `Res<ServerSettings>` and emits a `SettingsChanged` message. On a validation error, keep the old config and log the errors (the same as content-pack errors).
- Settings that look safe to apply live: log levels, MOTD and description, rate limits and chat filters, AOI and view-distance caps (with clamping), max players (for new joins only), and client graphics and audio settings. Settings that need a restart: bind address and port, netcode keys and protocol settings, world seed and worldgen settings, the DB URL, the tick rate (it affects determinism, ADR 0007), and the content pack list. Mark these in the type (e.g. `#[reload = "restart"]` or two structs) so a live change produces a warning "requires restart".
- The client can reuse Bevy's asset system (a RON asset loader + `AssetEvent::Modified`) when `file_watcher` is on in dev, but user settings live outside `assets/` (in the OS config dir), so a dedicated watcher or no hot reload is simpler for the client.

### Gaps
- notify-debouncer-full 0.7.0 → 0.8.0 changelog not read. Exact notify version required by debouncer-full 0.7 not confirmed from its Cargo.toml.
- Bevy 0.20 docs on using `AssetWatcher` for non-asset files not consulted.

## Q5. Versioning and migrations of config files

### Takeaway
Veloren's `EditableSetting` is a mature reference pattern. Each file has a versioned on-disk enum. Old versions convert step by step to the latest (infallible `Into` preferred). Files are rewritten atomically after migration. A bad file is renamed to `<name>.invalid.ron` and defaults are written.

### Cited findings
- `EditableSetting` declares `const FILENAME`, `type Legacy: Serialize + DeserializeOwned + Into<Self>`, `type Setting: TryInto<(Version, Self), Error = Self::Error> + From<Self>` and `type Error`. The docs advise making `Error` ideally `Infallible`, so migrations do not reject old valid files. `Legacy` uses `Into` "so that old save files aren't invalidated without warning". Migrations chain version to version, and `banlist` is the documented example. — [Veloren editable.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/settings/editable.rs)
- `load(data_dir)`: if the file is missing, it calls `create_and_save_default`. Otherwise it parses as `Setting` and runs `try_into()`. On failure it rewinds and parses as `Legacy`, reporting the original error if both fail. For `Version::Old` it rewrites the file in the modern format. — [Veloren editable.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/settings/editable.rs)
- On a parse failure it logs a warning, renames the file to `<name>.invalid.ron` (or `invalid1.ron`, and so on), then writes and returns `Default`. — [Veloren editable.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/settings/editable.rs)
- Saving serializes, validates by round-trip `try_into()`, creates parent directories, then writes with `atomicwrites::AtomicFile` (`AllowOverwrite`). The public `Error<S>` is `Integrity(S::Error)` or `Io(io::Error)`. Veloren's code `panic!`s if a just-validated value fails its identity conversion. — [Veloren editable.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/settings/editable.rs)

### Inferences
- For this repo: a `version: u32` field at the top of each config file, plus `enum ConfigFile { V1(ConfigV1), V2(ConfigV2) }` (or untagged legacy structs), and `From<V1> for V2` migrations, mirrors Veloren without its `panic!`, which would break invariant 3 in `game_server`. Return a typed error instead.
- Silently replacing a broken file with defaults suits client settings, but is risky for a server: a typo could reset the world settings. For server and world config, failing fast with all errors (line:col) is probably safer, while the client should rename to `.invalid` and fall back to defaults the way Veloren does.
- Migrations that rewrite the file lose user comments with RON (see Q3). With TOML, `toml_edit` could apply targeted edits.

### Gaps
- The concrete Veloren `banlist` v0/v1/v2 modules and the main `settings.rs` were not read (the `server/src/settings.rs` URL returned 404, so the path has probably moved). Veloren's licence (GPL-3.0) means: copy the pattern, not the code (unverified here).

## Q6. Secrets: netcode keys, `secrecy`, keeping secrets out of logs

### Takeaway
`secrecy` 0.10.3 (Apache-2.0 OR MIT, last release 2024-10-09, still about 68 M recent downloads) wraps secrets in `SecretBox<T>`/`SecretString`. Its `Debug` prints `[REDACTED]`, the value is zeroized on drop, reading it needs an explicit `ExposeSecret`, and it can be deserialized from config but only serialized if the type opts in through the `SerializableSecret` marker. Combined with a separate key file and clap's `hide_env_values`, this covers "never logged".

### Cited findings
- `pub struct SecretBox<S: Zeroize + ?Sized>`, and `pub type SecretString = SecretBox<str>`. `impl Debug` writes `SecretBox<{type}>([REDACTED])`. Values are zeroized on drop (re-exports `zeroize`). Access is through `trait ExposeSecret<S>` / `ExposeSecretMut`. — local source `secrecy-0.10.3/src/lib.rs` (equivalent: [docs.rs secrecy 0.10.3](https://docs.rs/secrecy/0.10.3/secrecy/))
- With the `serde` feature, `Deserialize` is implemented for `SecretBox<T>` and `SecretString`. `Serialize` requires `T: SerializableSecret`, which is "done deliberately to prevent accidental exfiltration of secrets via `serde` serialization". — local source `secrecy-0.10.3/src/lib.rs`
- `clap` `Arg::hide_env_values(true)` keeps env values out of `--help`. — local `clap_builder-4.6.7/src/builder/arg.rs`
- crates.io: secrecy 0.10.3, updated 2024-10-09, Apache-2.0 OR MIT. — [crates.io secrecy](https://crates.io/crates/secrecy)

### Inferences
- Netcode private key (lightyear) and DB URL: store them in a separate file (e.g. `secrets/server_key.ron`, outside the committed config), loaded into `SecretBox<[u8; 32]>`. On Unix, refuse or warn if the mode is broader than 0600. On Windows, file ACLs are harder to check, so at least warn. Accept env override only through a `*_FILE` indirection (`VOXEL_NETCODE_KEY_FILE`), so values never appear in process listings. These are common ops conventions, not sourced here.
- Because the config struct derives `Debug` and gets logged at startup ("effective config"), every secret field must be a `secrecy` type, or the struct must have a hand-written `Debug`. Add a unit test asserting that the `Debug` output of the loaded config contains no secret bytes.
- secrecy has had no release for over two years but is widely used. This is low risk because its API surface is small. Flag it in the ADR.

### Gaps
- lightyear 0.31's expected key type and loading API were not checked in this pass.
- Windows ACL checking crates were not researched.
