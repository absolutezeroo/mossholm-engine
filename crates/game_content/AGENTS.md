# game_content: local rules

Loading content packs (`content/<pack>/pack.ron`, `blocks.ron`) into a `BlockRegistry`, and the generator settings (`worldgen.ron`, `load_worldgen`) into plain data types (`WorldgenSettings`), and modular characters (`characters/<name>.ron`, `load_character`) into `CharacterDef`, without any generation or assembly logic. Plan: `reports/Contenu modulaire et mods voxel.md` (steps A4, B1 and following).

- **No Bevy, no I/O.** Functions receive file contents as `&str`; `game_server` and `game_client` are the ones that read the disk. Checked by `cargo xtask deps-check`.
- **No `unwrap`/`expect`/`panic!`** outside tests: a mod pack is untrusted input. Every error is typed.
- **Unknown fields rejected**: every deserialized struct carries `#[serde(deny_unknown_fields)]`. A typo must fail with its line and column, never yield a silent default value.
- **Two passes**: serde (syntax, types, position) then `validate` (`validate_worldgen` for `worldgen.ron`, which receives the registry to check block names), which **collects all errors** instead of stopping at the first one. A new content rule is added in `validate` with a test.
- **Full names in files** (`core:stone`), namespace equal to the pack id.
- **Deterministic order**: `core:air` at id 0, then sorted by name. Never the order of a `HashMap`. As long as the world's name→id table does not exist (step C1), adding a block can shift ids.
- The files in `content/core/` are tested as is (`include_str!`): they must always load.
