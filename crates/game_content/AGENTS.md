# game_content: local rules

Loading content packs (`content/<pack>/pack.ron`, one `blocks/<name>.ron` per block) into a `BlockRegistry`, the generator settings (`worldgen.ron`, `load_worldgen`) into plain data types (`WorldgenSettings`), and modular characters (`characters/<name>.ron`, `load_character`) into `CharacterDef`, without any generation or assembly logic. Also the shared helpers of the layered configuration (`src/config/`, ADR 0020). Plan: `reports/Contenu modulaire et mods voxel.md` (steps A4, B1 and following).

- **No Bevy, no I/O.** Functions receive file contents as `&str`; `game_server` and `game_client` are the ones that read the disk. Checked by `cargo xtask deps-check`. A folder of definitions arrives as `(path relative to the folder, contents)` pairs: the caller lists every entry **except dotfiles**, passes a subfolder as `name/`, and sorts the list (`read_dir` order is unspecified); everything else is judged here.
- **One file per definition, id from the path** (ADR 0011 amendment): `blocks/stone.ron` of pack `core` is `core:stone`, and the file has no `name` field. A file name that is not `[a-z0-9_]+.ron` directly in the folder (upper case, `stone.ron.bak`, a subfolder) is an error, never a silent skip. Every file error names the file: `{pack_dir}/blocks/stone.ron:3:5: ...`.
- **No `unwrap`/`expect`/`panic!`** outside tests: a mod pack is untrusted input. Every error is typed.
- **Unknown fields rejected**: every deserialized struct carries `#[serde(deny_unknown_fields)]`. A typo must fail with its line and column, never yield a silent default value.
- **Two passes**: serde (syntax, types, position) then `validate` (`validate_worldgen` for `worldgen.ron`, which receives the registry to check block names), which **collects all errors** instead of stopping at the first one. A new content rule is added in `validate` with a test.
- **Full names in references** (`core:stone` in `worldgen.ron`, characters…), namespace equal to the pack id for a pack's own definitions.
- **Deterministic order**: `core:air` at id 0, then sorted by name. Never the order of a `HashMap`. As long as the world's name→id table does not exist (step C1), adding a block can shift ids.
- The files in `content/core/` are tested as is (`include_str!`): they must always load. `test_support` (feature `test-support`, dev-dependencies only) embeds them for other crates; its `CORE_BLOCK_FILES`, `CORE_APPEARANCE_FILES` and `CORE_TEXTURE_FILES` list every file by hand, and a test fails if one differs from its folder. Tests that pin ids (worldgen golden hashes) build their own registry, so adding a block never moves them.
- **Block appearances** (`src/appearance.rs`, ADR 0022 and its amendment): `assets/blocks/<name>.ron` is client-side and never enters the content hash. `load_core_appearances(pack_dir, &registry, appearance_files, texture_file_names)` checks file names (`[a-z0-9_]+.ron` / `.png`), that every block but air has exactly its file, texture names, tints, `random_rotation` face lists (non-empty), and the 256-layer cap; unknown names are reported as `file:line: field`. Pixels (size, mips) are checked by the client, which reads them. A block definition's `color` is its **map colour**, not its rendering.

## Configuration helpers (`src/config/`, ADR 0020, INV-22)

- Only the shared machinery lives here (parse, merge, check, template); each typed configuration (`ServerConfig`, `ClientSettings`, world settings) lives in the crate that owns it and follows the pattern of `config.rs`'s module doc, demonstrated by the toy configuration in `config/tests.rs`.
- **Still no I/O**: helpers take file contents plus a path used only in messages, and an `EnvLookup` closure. Never call `std::env::var` here.
- A layer struct has **every field `Option`** and `#[serde(deny_unknown_fields)]`; it is read by `parse_layer` (same `ParseError` path as packs, `implicit_some` on so files write `radius: 8`).
- Precedence is the order of the `Sourced::resolve` overrides: file, then `env_override`, then CLI. One allowlisted `VOXEL_*` variable per overridable field.
- Every check pushes into one `ConfigErrors` and runs on the merged value, so no source skips it and every error is listed at once. A code ceiling uses `check_ceiling` (a setting may lower it, never raise it).
- `env_override` errors never echo the value. Secrets do not go through these helpers (ADR 0020: dedicated variables, `secrecy` type).
- Each type's `template()` (built with `Template`) has a test that the generated file parses back to the defaults with every field present.
