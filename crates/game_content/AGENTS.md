# game_content: local rules

Pure content crate: loads the packs (`content/<pack>/pack.ron`, one `blocks/<name>.ron` per
block, one `items/<name>.ron` per item, one `bodies/<name>.ron` per body) into a `BlockRegistry`,
an `ItemRegistry` and `PackBodies`, the generator settings (`worldgen.ron`) into `WorldgenSettings`
and the player characters (`player/characters/<name>.ron`) into `SkinsDef`, with no generation or
assembly logic; it also holds the shared helpers of the layered configuration (`src/config/`).
This file holds the crate's **rules**. How each module works, and the tests that pin it, is in
its `//!` doc and in [`DESIGN.md`](DESIGN.md): read the section of the module you change first
(it is not loaded automatically), and update it in the same commit when the behaviour changes.

A type read from RON is documented for whoever writes a pack: its docs are the pages of
`docs/pack-reference/` (`cargo xtask pack-reference`, checked by `cargo xtask ci`). Every field says what it
does, in words that need no knowledge of the code.

Commands: `cargo xtask content-report [--content DIR] [--out FILE] [--against FILE]` (every
pack of the content folder, with the server's start-up checks), `cargo xtask families` and
`cargo xtask grow` (both with `--check`, in `cargo xtask ci`), `cargo xtask deps-check`,
`cargo xtask protocol-check`, `cargo xtask engine-names`.

## Exports

- A public name is reached through its module (`game_content::blocks::...`), exported there by name. The root
  holds only what nearly every file uses: the errors, the content hash, the program's version. No `pub use module::*`: the
  compiler then names what nobody uses.
- The top-level modules have an order, `crates/xtask/src/deps_check/domain_order.txt`: one uses only those
  before it (`cargo xtask deps-check`), and none goes up. A new one gets its line there. `blocks`, which holds
  `LoadedPacks`, is above what blocks name (`items`, `harms`, `statuses`, `structures`...): a reader of files that
  takes `&LoadedPacks` goes in `src/pack_rules/`, never in those; or give it the parts it reads.

## Untrusted input, no I/O

- **No Bevy, no I/O.** Functions receive file contents as `&str`; `game_server` and
  `game_client` read the disk (`cargo xtask deps-check`). A folder arrives as sorted
  `(path relative to the folder, contents)` pairs, dotfiles left out, a subfolder as `name/`;
  the listing rule is `folder_listing` (`src/listing.rs`) alone, everything else is judged here.
- **No `unwrap`/`expect`/`panic!`** outside tests: a mod pack is untrusted input. Every error
  is typed.
- Every deserialized struct carries `#[serde(deny_unknown_fields)]`: a typo fails with its line
  and column, never yields a silent default.
- Two passes: serde (syntax, types, position), then `validate` (`validate_worldgen` for
  `worldgen.ron`), which **collects every error** instead of stopping at the first. A new
  content rule goes in `validate`, with a test.
- Every file error names its file and position (`{pack_dir}/blocks/x.ron:3:5: ...`). A file
  name that is not `[a-z0-9_]+.ron` directly in its folder is an error, never a silent skip.
- Caps are checked before the work they bound (states counted with `checked_mul` before any
  expansion, a component's bytes before it is parsed, a fragment's lists before any merge).
- `src/snapshot.rs` and `src/snapshot/` face a possibly hostile server: `#![warn(clippy::indexing_slicing)]`, no
  panic, every list's length checked before it is allocated; keep it so. Only `VerifiedContent`
  hands a decoded registry out.

- A pack's folders are grouped by role (ADR 0011, amendment of 2026-12-30: `crafting/`, `tags/`, `player/`,
  `rules/`, `world/`, `assets/`): a new kind of file goes in one of them, never beside them without a reason. A
  folder that moves gets its line in `MOVED` (`src/listing.rs`), so that an old pack is told.

## Engine and game (INV-16, ADR 0039)

- Engine code names mechanisms (`half_cell`, `corners`, `connected`, `tapered`, `branching`,
  `floor`), never game content: components, feature and program names stay generic, so a mod
  uses them as the survival pack does. Which block does what is pack data
  (`cargo xtask engine-names`).
- Only test code names the game pack `mossholm_survival`; the engine pack `mossholm` holds the
  built-ins (air and the GUI assets).
- References use full names (`ns:block`); a pack's own definitions use its pack id as
  namespace. A script id is in the pack's namespace or a dependency's.

## Ids and stored worlds (ADR 0009, ADR 0033, ADR 0037)

- One file per definition, id from the path (ADR 0011 amendment): the file has no `name` field.
- Deterministic order: `mossholm:air` at id 0, then the blocks sorted by name; never the order
  of a `HashMap` (indexes are `BTreeMap`/`BTreeSet`).
- A world runs with **its own** ids: `assign_block_ids` (`src/blocks/ids.rs`) keeps every id of
  the persisted table, appends new names after the largest id, keeps removed names as named
  placeholders, never reuses an id and never rewrites a stored row; it refuses a table with a
  gap or without air at 0.
- A rename or a removed value goes through `aliases`, `property_aliases`, `value_aliases` or the manifest's
  `former_ids`, one of anything else a world keeps by name through `former_names` (`src/renamed.rs`); a removal without one is a risk for stored rows (`Change::is_risk`).
- A new value of a trait property is appended, so stored keys keep their meaning.
- Trait property names are **reserved** (`RESERVED` in `src/blocks/components.rs`), even on a
  block without the trait.
- `Component` is one closed enum and `scope` classifies every variant with an exhaustive
  `match`: never add a `_` arm.
- Combination rules (what a component needs beside it, what it never shares a block with) are
  rows of `RULES` in `src/blocks/components/rules.rs`, one per component, judged over the root
  list and every permutation; a new component gets its row (the tests' `one_of_each` stops
  compiling until it has its sample). Never a hand-written `has(..)` rule in `check`.
- Tests that pin ids (worldgen golden hashes) build their own registry, so adding a block never
  moves them.
- The missing-content consent token (`src/missing.rs`) is pinned: a token printed by one build
  is accepted by the next; changing it is a deliberate break.

## Hash, snapshot, report (ADR 0012)

- Any change to what `content_hash` hashes bumps `CONTENT_HASH_VERSION`. The snapshot payload
  **is** the hashed preimage: a layout change of `src/content_hash.rs`, `src/snapshot.rs` (read
  back by `src/snapshot/decode.rs` and `decode/types.rs`), `src/items.rs`' `ItemType`, `src/skies/rules.rs`' types, `src/recipes.rs`' table, `src/gauges.rs`' `GaugeBounds` or `game_voxel`'s `registry.rs`
  and `mining.rs` is a protocol bump (`cargo xtask protocol-check`).
- Never in the registry, its snapshot or its hash: aliases, server-scoped components
  (`collapse`, `floodable`, scripts; of `signal`, only where wires are drawn is: `SignalShape`), the source
  files of a type, appearances (`assets/blocks/`, client side).
- Every preimage byte is attributed in the report: a layout change updates its size functions
  (`src/report/size.rs`) too.
- `describe_state` (`src/describe.rs`) is the one wording of a state: never a second copy.

## Shipped packs and generated files

- The repository's `content/mossholm/` and `content/mossholm_survival/` are tested as is: they
  must always load. `test_support` reads their folders: a new pack file needs no line of Rust.
- `src/blocks/tests/shipped_states.txt` holds the states worlds may have saved: a name never leaves
  it. A block renamed or taken out needs its `aliases`, or the test fails.
- Never edit a generated file. Family members (`GENERATED_MARKER`): edit the family
  (a pack's `families/<name>.ron`), then `cargo xtask families`. The programs between
  `// <grow NAME>` markers in `worldgen.ron`: edit the kit (the repository's
  `tools/grower/`), then `cargo xtask grow`.

## Configuration helpers (`src/config/`, ADR 0020, INV-22)

- Only the shared machinery lives here (parse, merge, check, template); each typed configuration
  lives in the crate that owns it and follows the pattern of `config.rs`'s module doc.
- Still no I/O: helpers take file contents, a path for messages and an `EnvLookup` closure.
  Never call `std::env::var` here.
- A layer struct has **every field `Option`** and `#[serde(deny_unknown_fields)]`, read by
  `parse_layer`.
- Precedence is file, then `env_override`, then the command line (`Sourced::resolve`): one
  allowlisted `VOXEL_*` variable per overridable field.
- Every check pushes into one `ConfigErrors` and runs on the merged value. A code ceiling uses
  `check_ceiling`: a setting may lower it, never raise it.
- `env_override` errors never echo the value. Secrets never go through these helpers.
- Each type's `template()` has a test that the generated file parses back to the defaults with
  every field present.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Folder listing, pack sets, load order, test support | `src/listing.rs`, `src/blocks/packs.rs`, `src/test_support.rs` | Packs and loading |
| What the server follows of the blocks and items (`ServerRules`), a field for each component it alone reads | `src/blocks/packs/rules.rs` | Components and shapes |
| What is judged with all the packs read: the order, for the server and the content report | `src/pack_rules.rs` | Packs and loading, "What packs say together" |
| Former names of all but blocks (ADR 0023) | `src/renamed.rs`, `src/pack_rules/renamed.rs` | Packs and loading, "Former names" |
| Properties, aliases, world ids, missing content | `src/blocks/properties.rs`, `src/blocks/ids.rs`, `src/missing.rs` | Block properties, ids and missing content |
| Components, shapes, support, connections | `src/blocks/components.rs`, `src/blocks/components/` (one file per kind), `src/blocks/shapes.rs`, `src/blocks/shapes/` | Components and shapes |
| Block tags | `src/blocks/tags.rs` | Block tags |
| Item types, block items (ADR 0023) | `src/items.rs`, `src/items/` | Items |
| What packs change of the items, statuses and modes of others: a reader that judges the names of an item asks `LoadedPacks::item_pack`, never `manifest` | `src/changed_files.rs`, `src/changed_files/` | Files that other packs change |
| Tags of items (ADR 0092) | `src/items/tags.rs`, `src/pack_rules/item_tags.rs` | Items |
| What items throw, projectiles (ADR 0106) | `src/items/throws.rs`, `src/projectiles.rs`, `src/pack_rules/thrown.rs`, `src/block_names.rs` | Items |
| What improves a stack (ADR 0107) | `src/improvements.rs`, `src/improvements/load.rs`, `src/pack_rules/improved.rs` | Items |
| How dangerous a world may be (ADR 0108) | `src/dangers.rs` | Creatures |
| Realms: the lands beside the main one, and what they change (ADR 0109) | `src/realms.rs` | Worldgen settings, "Realms" |
| What blocks give when they go, tables (ADR 0092) | `src/blocks/drops.rs`, `src/loot.rs` | Loot |
| Recipes, kinds of places, what a grid makes (ADR 0092) | `src/recipes.rs`, `src/recipes/` | Recipes |
| Blocks that work alone, fuel, what slots take (ADR 0092) | `src/blocks/components/works.rs`, `src/items/fuel.rs`, `src/slot_rules.rs` | Recipes, "Blocks that work" |
| Sides of containers, blocks that move stacks (ADR 0095) | `src/blocks/components/movers.rs` | Components and shapes, "Moving stacks" |
| Blocks that keep a fluid and move it (ADR 0098) | `src/blocks/components/reservoirs.rs` | Components and shapes, "Fluids kept" |
| Bodies (ADR 0055) | `src/bodies.rs`, `src/bodies/` | Bodies |
| Block appearances, textures (`.mossmeta`), orientation | `src/appearance.rs`, `src/appearance/`, `src/texture_meta.rs` | Block appearances |
| Families (generated block files) | `src/families.rs`, `examples/families.rs` | Block families |
| Content hash, registry snapshot | `src/content_hash.rs`, `src/snapshot.rs`, `src/snapshot/` | Content hash and registry snapshot |
| A pack's own options and actions | `src/client_options.rs` | Client options |
| Language files, text keys, plurals (ADR 0073) | `src/lang.rs`, `src/lang/` | Client options |
| Content report, state descriptions, components that do nothing | `src/report.rs`, `src/report/`, `src/describe.rs`, `src/blocks/idle.rs` | Content report |
| Worldgen fragments, features, programs, caves | `src/worldgen.rs`, `src/worldgen/` | Worldgen settings |
| What characters play, by slot (ADR 0074) | `src/animations.rs`, `src/animations/` | Animations |
| Emotes' rules (ADR 0074) | `src/emotes.rs` | Animations |
| Skies: the day's length, biomes, weathers (ADR 0080, 0081) | `src/skies.rs`, `src/skies/` | Skies |
| Gauges: what is measured of a player, what a snapshot holds of them (ADR 0086) | `src/gauges.rs`, `src/gauges/` | Gauges |
| Harms, what blocks do to bodies (ADR 0086) | `src/harms.rs`, `src/pack_rules/harms.rs`, `src/blocks/components/touch.rs` | Harms |
| Structures players build around a core (ADR 0094) | `src/structures.rs`, `src/pack_rules/structures.rs`, `src/blocks/components/matches.rs` | Structures |
| Slots where things are worn, what a worn item says, what is seen of it (ADR 0100) | `src/worn.rs`, `src/items/worn.rs`, `src/skins/dressed.rs`, `src/worn_looks.rs` | What is worn |
| Statuses: what lasts on a body (ADR 0086) | `src/statuses.rs`, `src/pack_rules/statuses.rs` | Statuses |
| How stacks lying in the world look and sound (ADR 0091) | `src/lying_looks.rs` | Items in the hand |
| Creatures: their kinds and deeds, what they look like (ADR 0096, 0097), what packs change of those of others | `src/creatures.rs`, `src/creature_looks.rs`, `src/changes.rs` | Creatures |
| Critters: small life that each client makes for itself (ADR 0103) | `src/critters.rs` | Creatures |
| How statuses and harms are seen and heard (ADR 0086) | `src/status_looks.rs`, `src/status_looks/` | Statuses, "Their looks" |
| Particles: effects, what blocks give (ADR 0083) | `src/particles.rs`, `src/particles/` | Particles |
| Sounds: sets, ambiences, what blocks say (ADR 0084) | `src/sounds.rs`, `src/sounds/` | Sounds |
| Mod screens: definitions and looks (ADR 0071); menus (ADR 0079), displays of gauges (ADR 0086) | `src/screens.rs`, `src/screens/` | Screens |
| Player characters, looks | `src/skins.rs`, `src/skins/` | Blocky characters |
| The script API: what a mod sees and may ask (ADR 0050) | `src/script_api.rs`, `src/script_api/` | Script API |
| Layered configuration | `src/config.rs`, `src/config/` | Configuration helpers |
