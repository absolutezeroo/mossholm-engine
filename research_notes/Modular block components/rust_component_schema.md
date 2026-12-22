# Rust-side design of a typed, data-driven block component schema

Scope: how "a block = a list of typed components" should be represented in RON and Rust for this workspace (Bevy 0.20, edition 2024, toolchain 1.100, `serde` 1.0.229, `ron` 0.12.3, `bevy_asset` 0.20.1 per `Cargo.lock`), validated with precise errors, namespaced, versioned, made conditional per state, compiled into per-state tables, and extended with server-only script components. Repository files were read on 2026-12-13; nothing was compiled or run. Repository sources are cited as `file:///` links; "calculated" marks my own arithmetic; "UNVERIFIED" marks claims I could not check at the exact version.

## Q1. What does the current code do that the component model must keep?

### Takeaway
The loader is already a strict two-pass pipeline: serde with `deny_unknown_fields` (one positioned error per file), then `validate`, which collects every rule violation across files. Names come from file paths, appearance is a separate client-side file, ids are content-ordered and then pinned by the world table. Registry tables are struct-of-arrays indexed by `BlockId`. The component model must keep all of this. Its real gap: validation errors past the first serde error have **no position**, because `ron` 0.12 keeps none for values, so the code falls back on a text search (`line_of`).

### Cited Findings
- `BlockEntry` is today `#[serde(deny_unknown_fields)]` with `solid`, `opaque`, `breakable`, `placeable` (default `true`) and a required `color: [u8; 3]`. The name is `#[serde(skip)]` and filled from `<pack id>:<file stem>`, so writing `name:` is an unknown-field error (test `a_name_field_is_rejected`) — [repo: crates/game_content/src/blocks.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/blocks.rs)
- `parse_block_files` parses each file independently and pushes one `ContentError::Parse { file, error }` per bad file, then continues. `build_core_registry_after` merges those with `validate`'s errors into one `LoadError::Invalid(Vec<ContentError>)`, displayed as "N content error(s):" with one bullet per error. Test `parse_errors_name_their_file_and_position` expects `content/core/blocks/stone.ron:4:5: Unexpected field named `sold`` — [repo: blocks.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/blocks.rs)
- `parse_ron_with` maps `ron::error::SpannedError` to the crate's own `ParseError { line, col, message }` from `e.span.start`, "so `ron` does not leak into the public API". The current entry point requires `T: DeserializeOwned` — [repo: crates/game_content/src/lib.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/lib.rs)
- `line_of(src, needle)` points post-parse validation errors at "the first occurrence of `needle`", with the comment "text search, not a span (`ron` 0.12 keeps no positions for values) … switch to spans if `ron` offers them" — [repo: lib.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/lib.rs)
- `ContentError` already carries field paths for typed validation errors (`at: String`, "such as `biomes[1].top`"), plus `OutOfRange { at, expected }`, `UnknownName { at, kind, name }` and `DuplicateId` — [repo: lib.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/lib.rs)
- Crate rules: no Bevy and no I/O (contents arrive as `&str`; folders as sorted `(relative path, contents)` pairs); no `unwrap`/`panic!` ("a mod pack is untrusted input"); every struct has `deny_unknown_fields`; two passes, the second collecting **all** errors; full names in references; deterministic order, never `HashMap` order — [repo: crates/game_content/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_content/AGENTS.md)
- Appearance (`assets/blocks/<name>.ron`) is client-side and never enters the content hash (ADR 0022). A block definition's `color` is only its map colour — [repo: game_content/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_content/AGENTS.md); [repo: blocks.rs doc comment](file:///D:/Developpment/voxel-mmo/crates/game_content/src/blocks.rs)
- `assign_block_ids(content, table)` keeps every persisted id, appends new names in content order, keeps removed names as `UNKNOWN_BLOCK` placeholders, and never reuses an id. It is O(n²) today (`table.iter().any` per content entry) — [repo: crates/game_content/src/blocks/ids.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/blocks/ids.rs); the B1 report puts this at ~4.3 × 10⁹ comparisons at 65,536 rows and replaces it with `BTreeMap` indexes — [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md)
- `BlockRegistry` is SoA: `names: Vec<String>`, `flags: Vec<BlockFlags>`, `colors: Vec<[u8;3]>`. `flags(id)` is a bounds-checked `get` that falls back to `UNKNOWN_BLOCK`. `BlockFlags(pub u8)` has 5 bits used; `KNOWN` rejects unknown bits (a new bit bumps `CONTENT_HASH_VERSION`). `id_of` is a linear scan, "looked up at load time only" — [repo: crates/game_voxel/src/registry.rs](file:///D:/Developpment/voxel-mmo/crates/game_voxel/src/registry.rs)
- `PackManifest` has `api_version: u32`, the "Version of the host API scripts are written against" (the WIT package version, ADR 0013), and no content-format version field — [repo: crates/game_content/src/pack.rs](file:///D:/Developpment/voxel-mmo/crates/game_content/src/pack.rs); [repo: docs/adr/0011](file:///D:/Developpment/voxel-mmo/docs/adr/0011-packs-and-manifest.md)
- ADR 0033 (draft) decides: "Each component is a variant of one closed Rust enum, parsed from the block's RON file with its parameters, validated at load (every error collected, with file and line), owned by exactly one engine system. An unknown component is a load error naming the file." Traits (`orientable`, `half`) generate properties, "a property is written by exactly one component". Mods use `script(id)`, "server side only … never choosing a predicted state". "At load, components compile into per-state columns … the hot paths … never walk a component list" — [repo: docs/adr/0033](file:///D:/Developpment/voxel-mmo/docs/adr/0033-block-states-and-components.md)
- ADR 0021 already planned `script("ns:name", (..))` with "parameters … validated at load against a schema exported by the Wasm module", hooks "skipped through a per-id 'has hook' bitset", and per-consumer tables (a shared core for `game_sim` and the mesher, a client render table, a server gameplay table). The snapshot carries "never drops, scripts or tick rules". Its confirmation includes "a behaviour with unknown parameters is refused with its file and line" — [repo: docs/adr/0021](file:///D:/Developpment/voxel-mmo/docs/adr/0021-block-definition-model.md)
- The B1 report's illustrative syntax (`properties: { "facing": enum([...]) }`, `behaviors: [ orientable(mode: horizontal, …), replaceable() ]`) is explicitly "not checked against the RON parser" — [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md)

### Inferences
- Invariants to carry over unchanged: id from path; `deny_unknown_fields` on every struct and on the component enum (it covers struct variants, see Q2); every file parsed even after another fails; one `LoadError::Invalid` with every error; sorted, deterministic expansion; no `ron` type in the public API; appearance kept out of block files and out of the hash.
- What the component model adds is the need for **several positioned errors inside one file** (one per bad component). Serde stops at the first error of a document, so this needs a structural change to parsing (Q2), not only more `validate` rules.
- The existing `at`-path convention (`components[2].light.level`) is the natural fallback when a position is unavailable. Keep both: `file:line:col: at: message`.

### Gaps
- No test today pins a validation error's position other than through `line_of`; how often `line_of` points at the wrong line on real content is unmeasured.

## Q2. serde + RON patterns for a closed component enum, positions, and collecting all errors

### Takeaway
Use serde's default externally tagged enum (`light(level: 13)`, `replaceable`, `script(...)`) with `#[serde(deny_unknown_fields)]`. `ron` 0.12.3 gives accurate 1-based spans for the **first** error inside nested enums (unknown variant, unknown field, missing field, invalid value). Neither `ron::Value` nor `serde_spanned` fits a two-pass design here: `ron::Value` cannot hold enums at all, and `serde_spanned` needs a deserializer that recognises its private protocol. The workable way to collect every component error with exact positions is to deserialize the file's shell with `components: Vec<&RawValue>` borrowed from the source, then parse each `RawValue` on its own, offsetting its relative positions by the slice's byte offset in the file.

### Cited Findings
- Versions in the workspace: `ron = "0.12.3"` (root `Cargo.toml`, with a comment dating the check to 2026-12-07), `serde` 1.0.229, `serde_spanned` 1.1.3 and `toml` 1.2.3 present only as transitive dependencies, and no `serde_path_to_error` in `Cargo.lock` — [repo: Cargo.toml / Cargo.lock](file:///D:/Developpment/voxel-mmo/Cargo.lock)
- RON enum syntax: "Enums: `Unit`, `Newtype(1.5)`, `Tuple(1, "two")`, `Struct(x: 1.0, y: 2.0)`" — [ron README v0.12.3](https://github.com/ron-rs/ron/blob/v0.12.3/README.md)
- "RON requires struct, enum, and variant names to be valid Rust identifiers", so a namespaced `core:light` **cannot** be a variant tag — [ron README](https://github.com/ron-rs/ron/blob/v0.12.3/README.md)
- Limitations: internally and adjacently tagged and untagged enums have "limited support" (detection of serde's internal buffer/`Content` type); `#[serde(flatten)]` has "limited support" ("ron only supports string keys inside maps flattened into structs"); "RON does not yet make any guarantees about roundtrips through `ron::Value`" — [ron README](https://github.com/ron-rs/ron/blob/v0.12.3/README.md)
- serde: `deny_unknown_fields` "is not supported in combination with flatten, neither on the outer struct nor on the flattened field"; `untagged` "does not produce an informative error" when no variant matches — [serde container attributes](https://serde.rs/container-attrs.html)
- serde variant attributes: `#[serde(other)]` only on "a unit variant inside an internally or adjacently tagged enum"; `#[serde(untagged)]` on a variant ("untagged variants must be last"); `#[serde(alias)]` deserializes a variant "from the given name or from its Rust name" — [serde variant attributes](https://serde.rs/variant-attrs.html)
- `ron::error::SpannedError { pub code: Error, pub span: Span }`, with `Span { start: Position, end: Position }` — [docs.rs ron 0.12.3 SpannedError](https://docs.rs/ron/0.12.3/ron/error/struct.SpannedError.html), [Span](https://docs.rs/ron/0.12.3/ron/error/struct.Span.html). Full start/end spans arrived in 0.11.0 ("now stores the full error span … to support tools like language-server error highlighting") — [ron CHANGELOG](https://docs.rs/crate/ron/0.12.3/source/CHANGELOG.md)
- Position accuracy inside nested enums, from `ron`'s own test `203_error_positions.rs` (enum `Test` is `#[serde(deny_unknown_fields)]` with a `StructVariant { a: bool, b: NonZeroU32, c: i32 }`). All positions are 1-based:
  - unknown variant `NotAVariant` → `NoSuchEnumVariant`, span 1:1–1:12;
  - unknown field `d` in `StructVariant(a: true, b: 1, c: -42, d: "gotcha")` → `NoSuchStructField`, span 1:38–1:39;
  - missing field → `MissingStructField` at 1:30;
  - duplicate field → `DuplicateStructField` 1:30–1:31;
  - invalid value `b: 0` for `NonZeroU32` → `InvalidValueForType`, span 1:27–1:28 (the value itself);
  - a custom `Deserialize` error is spanned over the consumed value text.
  — [ron 0.12.3 tests/203_error_positions.rs](https://docs.rs/crate/ron/0.12.3/source/tests/203_error_positions.rs)
- The repository's own test confirms line/column inside a multi-line file (`stone.ron:4:5`) — [repo: blocks.rs tests](file:///D:/Developpment/voxel-mmo/crates/game_content/src/blocks.rs)
- `ron::Value` variants: `Bool, Char, Map, Number, Option, String, Bytes, Seq, Unit`. Its deserializer "does not support enums (because Value does not store them)". It carries no span — [docs.rs ron 0.12.3 value::Value](https://docs.rs/ron/0.12.3/ron/value/enum.Value.html)
- The `ron` 0.12.3 crate root and `Deserializer` expose no span for values: the public inherent methods are `from_str(_with_options)`, `from_bytes(_with_options)`, `remainder`, `span_error`, `extensions` and `end`. No `Spanned<T>` type is documented — [docs.rs ron 0.12.3 Deserializer](https://docs.rs/ron/0.12.3/ron/de/struct.Deserializer.html), [crate root](https://docs.rs/ron/0.12.3/ron/index.html)
- `ron::value::RawValue` (since 0.9.0) "can (de)serialize any valid RON". Its methods:
  - `from_ron(&str) -> SpannedResult<&Self>`;
  - `get_ron(&self) -> &str` ("guaranteed to contain valid RON");
  - `into_rust<'de, T: Deserialize<'de>>(&'de self) -> SpannedResult<T>`;
  - `trim(&self) -> &Self` (strips whitespace and comments).

  `impl<'de: 'a, 'a> Deserialize<'de> for &'a RawValue` (borrowed from the input), `Box<RawValue>` for owned — [docs.rs RawValue](https://docs.rs/ron/0.12.3/ron/value/struct.RawValue.html). 0.12.3 fixed "`RawValue` accumulating extra whitespace around nested values" and added `ron::de::from_value` — [ron CHANGELOG](https://docs.rs/crate/ron/0.12.3/source/CHANGELOG.md)
- `serde_spanned::Spanned<T>` deserializes by calling `deserialize_struct` with the private name `"$__serde_spanned_private_Spanned"` and fields `$__serde_spanned_private_start/_end/_value`, and its visitor only implements `visit_map`. The source comment: "supported deserializers should catch this and not literally emit these strings" — [serde_spanned 1.1.3 source](https://docs.rs/serde_spanned/1.1.3/src/serde_spanned/spanned.rs.html). Its docs' example is `toml::Spanned` — [docs.rs serde_spanned](https://docs.rs/serde_spanned/1.1.3/serde_spanned/struct.Spanned.html)
- Third-party RON crates with spans exist (`ron-schema` defines a `Spanned<T>`; `ron2` notes that converted values get "synthetic spans (line 0, column 0)") — [search result: ron-schema span.rs](https://docs.rs/crate/ron-schema/0.6.0/source/src/span.rs), [ron2 span.rs](https://docs.rs/crate/ron2/latest/source/src/error/span.rs). Their maturity, licences and maintenance were not checked.

### Inferences
- **Recommended file shape** (keeps today's fields valid; illustrative, UNVERIFIED against the parser until a test exists):
  ```ron
  // content/core/blocks/furnace.ron
  (
      color: (90, 90, 90),
      properties: { "facing": enum(["north", "east", "south", "west"]), "lit": bool },
      components: [
          orientable(family: horizontal, from: player),
          light(level: 0),
          script(id: "mymod:smelter", params: { "rate": 4 }),
      ],
      permutations: [ (when: { "lit": true }, components: [ light(level: 13) ]) ],
  )
  ```
  The enum would be `#[derive(Deserialize)] #[serde(rename_all = "snake_case", deny_unknown_fields)] enum Component { Orientable { family: Family, … }, Light { level: u8 }, Replaceable, Script { id: String, params: ron::Value }, … }`. The default external tagging is the only representation `ron` supports without "limited support" caveats. Avoid `flatten` (it would silently disable `deny_unknown_fields`), `untagged` (uninformative errors) and `#[serde(other)]` (not available for externally tagged enums anyway).
- **Unit variants**: write them bare (`replaceable`), not `replaceable()`. Whether `ron` 0.12.3 accepts `()` after a unit variant is UNVERIFIED; pin it with a test either way, because the B1 report's examples use `replaceable()`.
- **Why not `ron::Value` as the first pass**: it drops variant tags, so `light(level: 13)` cannot survive it (inference from "Value does not store" enums). It also loses positions. `serde_spanned` is the `toml` protocol; nothing in `ron` 0.12.3's docs or changelog says `ron` recognises it, so expect it not to work with `ron` (inference, UNVERIFIED by a test; a 10-line test would settle it).
- **Recommended two-pass parse** (no new dependency):
  1. **Shell pass**: deserialize the file into `BlockFile<'a> { color, properties, components: Vec<&'a RawValue>, permutations: Vec<PermutationFile<'a>>, … }` with `deny_unknown_fields`, borrowed from the source string (needs a `parse_ron_borrowed<'a, T: Deserialize<'a>>`, since today's `parse_ron` requires `DeserializeOwned`). A syntax error is still one positioned error, which is unavoidable: the file's structure is unknown past it.
  2. **Component pass**: for each `raw` call `raw.trim().into_rust::<Component>()` and collect every `Err`. Positions in that error are relative to the slice. Map them back with the slice's byte offset in the file, computed as `raw.get_ron().as_ptr() as usize - src.as_ptr() as usize` (a pointer-to-integer cast, allowed under `unsafe_code = "forbid"`), then convert the offset to a line and column once. `str::substr_range` would express this better, but whether it is stable at Rust 1.100 is UNVERIFIED. Add a guard that the slice lies inside `src`, falling back to the `at` path if not.
  3. **Typed validation pass**: on `Vec<(Span, Component)>`, check cross-component rules (one writer per property, duplicate component kinds, permutations) and point each error at the component's own span, which replaces `line_of` for components.
- The same trick gives per-permutation and per-property positions by making those entries `&RawValue` too. Do it only where several independent errors per file are likely (components, permutations), so the shell stays simple.
- Error type: extend `ParseError`/`ContentError` with a `Spanned { file, line, col, at, message }` form (or add `at` to `Parse`), keeping `ron` out of the public API as today.
- Cost: each component is re-scanned once by `into_rust`, so total parse work is about 2× the components' text. That is negligible at load (inference; a 65,536-id content set is a few MB of RON at most).

### Gaps
- Not verified by running: that `&RawValue` inside `Vec` borrows a subslice of the original input (the trait signature implies it, the docs do not state it), that `trim()` keeps it a subslice, and how `ron` reports positions inside a `RawValue` parsed alone (expected to be relative, starting at 1:1). Each needs a unit test in the first branch.
- Whether `ron` 0.12.3 detects duplicate keys in a `{ }` map deserialized into `BTreeMap` was not found. serde's `BTreeMap` visitor overwrites silently (general serde behaviour, not re-checked), so keep components a `Vec` (duplicates are detectable in pass 3) and check map duplicates explicitly where maps are used (`properties`).
- `ron-schema` and `ron2` were seen only in search results; not evaluated.

## Q3. Namespacing mod components: a closed engine set plus opaque, mod-validated script parameters

### Takeaway
Keep engine components a closed Rust enum with bare identifiers (implicitly `core`), and give mods exactly one open door: `script(id: "ns:name", params: <plain data>)`. This is how Bedrock's custom components work (namespaced id, registered by script, parameters passed to it as opaque data). It is also forced by RON, which cannot use `ns:name` as a variant tag. Bevy's reflection uses the opposite design (an open set keyed by full type-path strings, resolved through a type registry), which suits an open component world but not a closed, predicted set.

### Cited Findings
- Bedrock custom components v2: attached "just" by adding the namespaced key to the block's `components` object next to native ones (`"content:turn_to_air": {}`). In v1 they were listed in a `minecraft:custom_components` array. The registered name "Must have a namespace". A custom component registered by one behaviour pack can be used from another. Parameters from the JSON reach the script's event as `CustomComponentParameters` (`p.params`), which the script casts to its own type. "Just like other components, a component on a permutation overrides the component on the base block." Events go to multiple custom components "in the order they are listed" — [Microsoft Learn, Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components)
- Bedrock removed `minecraft:custom_components` in format 1.21.90; custom components now sit directly in `components` — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- Bevy's `ReflectDeserializer` "expects a map with a single entry, where the key is the _full_ type path of the reflected type", for example `{ "my_crate::MyStruct": (value: 123) }` — [docs.rs bevy_reflect 0.20.0 ReflectDeserializer](https://docs.rs/bevy_reflect/0.20.0/bevy_reflect/serde/struct.ReflectDeserializer.html)
- Veloren's asset layer is built on `assets_manager`, using its `Ron` loader with dotted specifiers (`"core.ui.backgrounds.city"`). With its `plugins` feature it combines RON files from the filesystem and plugin tars (`CombinedCache`, `MultiRon<T>`, a `Concatenate` trait for `Vec`/`HashMap`/`Ron<T>`). No asset-format versioning scheme is visible in `common/assets/src/lib.rs` — [Veloren common/assets/src/lib.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/assets/src/lib.rs)
- ADR 0013: scripts are server-only on wasmtime with a WIT contract; "the WIT world uses **only integers** for simulation quantities"; the WIT package version is the manifest's `api_version`; "events in, validated commands out" — [repo: docs/adr/0013](file:///D:/Developpment/voxel-mmo/docs/adr/0013-wasmtime-script-runtime-and-component-model.md)
- ADR 0021: script parameters "validated at load against a schema exported by the Wasm module"; the WIT shape of that schema is an open point — [repo: docs/adr/0021](file:///D:/Developpment/voxel-mmo/docs/adr/0021-block-definition-model.md)

### Inferences
- **Engine set**: `Component` variants are bare snake_case identifiers. Their namespace is the engine's, not a pack's, so no pack can collide with them. A new engine component is a code change plus a test (and an ADR or roadmap step, per ADR 0033). Mods never add variants.
- **Script components**: `Script { id: String, params: ron::Value }`. `ron::Value` is the right container precisely because it **cannot** hold enums or struct names. Params are therefore plain data (maps, sequences, numbers, strings, bools), the shape a WIT `variant`/`record` value or a schema check can consume without any Rust type of the mod. Load-time rules, all collected:
  - `id` is a valid `ns:name`;
  - `ns` is the pack itself or a declared dependency (mirrors `WrongNamespace`);
  - the id is exported by a loaded module (server only; `game_content` takes the set of known script ids and their schemas as a pure input, keeping "no I/O");
  - params match the exported schema;
  - **floats are refused** in params, matching ADR 0013's integer-only WIT world;
  - a size cap on params (nesting depth and byte length). `ron` has a `recursion_limit` (0.12.3 fixed its enforcement for nested variants); the exact default is UNVERIFIED.
- Prefer a `Vec` of components over a Bedrock-style map keyed by component name. RON variant tags must be identifiers, so a map would need string keys (`"core:light": (...)`), losing typed variant dispatch and duplicate detection (Q2 gap). The list also gives a stable order for "events delivered in listed order", as Bedrock does.
- Bevy's type-path map is the model to avoid for the engine set: it is an open registry, and nothing in it marks a component as predicted or server-only. If later a mod must contribute **predicted** data, the route is new engine data components fed by declarative values (ADR 0013: "a mod influences prediction only through declarative data"), not reflection.
- Veloren's combine-by-concatenation is the counterpart of our pack layering, but it offers no per-component namespace or schema validation to borrow; our explicit `ns:` rule is stricter.

### Gaps
- The WIT shape for a mod-exported parameter schema (ADR 0021 open point) is not designed. Options (a WIT `record` describing allowed fields, or a JSON-Schema-like RON file shipped in the pack) were not researched here.
- Bedrock's validation of custom component params (whether an unregistered custom component id is a content error) was not found on the page read.

## Q4. Schema versioning: where the version lives, upgrade functions, testability

### Takeaway
Put one `format` version in `pack.ron` (absent = 1, today's shape), separate from `api_version` (the WIT contract). Keep each old file shape as a frozen typed struct, and upgrade with pure `From<V1> for V2` functions to the current in-memory model. Never upgrade by rewriting text or a `ron::Value`, which cannot hold the component enum. Bedrock shows the risk of per-file versions: the same JSON means different things per file.

### Cited Findings
- Bedrock: every block file declares its own `format_version`, and "the file's `format_version` field must be updated for versioned changes to take effect". Older versions keep older semantics in specific cases (for example before 1.26.0 `geometry.full_block` was read as `full_block_v1`). Breaking changes include `block_light_emission` renamed to `light_emission` with floats 0.0–1.0 → integers 0–15 (1.19.20), `collision_box` requiring an array (1.26.60), and `custom_components` removed (1.21.90) — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- Bevy's `.meta` files carry `meta_format_version: String`, with `META_FORMAT_VERSION = "1.0"` that "will be updated whenever a breaking change is made to the format". `AssetMeta::deserialize` is a plain `ron::de::from_bytes`, and the part of `meta.rs` read showed no comparison against the constant (the last ~43k characters of the file were not read) — [docs.rs bevy_asset 0.20.0 meta.rs](https://docs.rs/bevy_asset/0.20.0/src/bevy_asset/meta.rs.html), [meta module](https://docs.rs/bevy_asset/0.20.0/bevy_asset/meta/index.html)
- Bedrock upgrade schemas list the edit kinds a state system must survive (`renamedIds`, `addedProperties`, `renamedProperties`, `removedProperties`, `remappedPropertyValues`, `flattenedProperties`, `remappedStates`) — cited in [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md) from [pmmp/BedrockBlockUpgradeSchema](https://raw.githubusercontent.com/pmmp/BedrockBlockUpgradeSchema/master/README.md)
- The repository already versions its other formats with explicit constants and goldens: `CONTENT_HASH_VERSION`, `CHUNK_FORMAT_VERSION`, `PROTOCOL_VERSION`, and the preimage golden watched by `cargo xtask protocol-check` — [repo: game_content/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_content/AGENTS.md); [repo: game_voxel/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_voxel/AGENTS.md)

### Inferences
- **Per pack, not per file.** A pack is authored and released as a unit with one semver, and mixed versions inside a pack would multiply test cases. A `format: u32` field in `PackManifest` (optional, default 1) is one `deny_unknown_fields`-compatible addition. Refuse a `format` newer than the engine knows with a clear error (never "parse anyway").
- **Three independent version axes**, documented together:
  - `format` (file shapes, the author-facing schema);
  - `api_version` (WIT, scripts);
  - `CONTENT_HASH_VERSION` (compiled tables and wire).

  A component rename bumps `format` only. A new flag bit or column bumps the hash version. The two never need to move together, because the snapshot carries compiled columns, not the component enum (Q6).
- **Upgrade code shape**: a module per frozen version (`blocks/format/v1.rs` with `BlockFileV1`, its own `deny_unknown_fields`), and `impl From<BlockFileV1> for BlockFileV2`, which is pure and total. A fallible step uses `TryFrom` and returns a `ContentError` with the same position machinery. Dispatch: read `format` from the manifest first, then parse each file with that version's struct, then chain the upgrades. Parsing directly with the old struct keeps positions exact; upgrading text would lose them.
- **Today's shape is v1**: the flag bools (`solid`, `opaque`, …) can stay as v1 fields and become components in v2 (`solid` → a `collision` component in B3, for instance) through `From`, so the shipped `core` pack and mods written now keep loading.
- **Tests**:
  - one fixture folder per format version (frozen, never edited), and a test that each loads and equals the expected compiled registry;
  - an `insta` snapshot of the compiled tables per fixture (human review, per repo rules);
  - a test that `core` content written in the latest format equals itself upgraded from an archived v1 copy (the pattern of the existing `one_file_per_block_keeps_the_blocks_ron_registry` test);
  - a proptest that the upgrade never panics on arbitrary v1 values.

### Gaps
- Whether Bevy 0.20 actually rejects a mismatched `meta_format_version` was not confirmed (the relevant part of `meta.rs` was not read).
- No source found on how Veloren versions its RON assets; it appears not to (inference from the file read).

## Q5. Per-state conditional components ("permutations"): representation, conflicts, cost caps

### Takeaway
Represent a condition as a typed conjunction over the block's own properties (`when: { "lit": true, "facing": ["north", "south"] }`), never an expression language. Evaluate it once per state at load, into per-state component sets, then compile to columns. Bedrock's rules ("latest wins", per-component override of the base, side-effect-free conditions over `q.block_state` only) are the reference. A stricter variant (refuse two permutations that set the same component for one state) gives order-independent content and better errors.

### Cited Findings
- Bedrock: the `permutations` array applies components "conditionally"; each entry has a Molang `condition` that "can only use `q.block_state()`" and may not have side effects (no `math.random`, no variable assignment). "The latest component list in the `permutations` array takes priority"; "Only one instance of each component can be active at once" — [Bedrock Wiki, Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations)
- Bedrock limits: at most 65,536 permutations per block ("the equivalent of 4 states with 16 values each"; exceeding it "removes some states and logs a content error"), and a world "should not exceed 65,536 custom block permutations" (a warning, "may degrade performance"). Each state holds at most 16 values — [Bedrock Wiki, Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations); [search summary of Bedrock Wiki states page](https://wiki.bedrock.dev/blocks/block-states.html) (the 16-value figure is from a snippet, not re-read)
- Example of the same custom component with different parameters per permutation, using `"condition": "query.block_state('content:state_name') == 1"` — [Microsoft Learn, Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components)
- ADR 0033 caps: ≤ 16 properties, ≤ 64 states per block "refused at load before any allocation", values `[a-z0-9_]+`; a property is written by exactly one component — [repo: docs/adr/0033](file:///D:/Developpment/voxel-mmo/docs/adr/0033-block-states-and-components.md). The expansion uses `checked_mul` and refuses above 64 "before anything is allocated" — [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md)

### Inferences
- **Representation**:
  ```rust
  struct Permutation { when: BTreeMap<String, ValueSet>, components: Vec<Component> }
  // `ValueSet` is one value or a list of values
  ```
  Resolved at load into `when: Vec<(PropertyId, u64 /* bitmask of allowed value indexes */)>`. Matching a state is then one AND per constrained property, the state's value index tested against the mask (≤ 64 values per property, so a `u64` fits). Unknown property or value names are positioned errors (Q2 pass 3).
- **Why not Molang-like expressions**: Bedrock's own restriction (only `q.block_state`, no side effects) shows conditions are just predicates over state values. A typed conjunction plus value lists covers that, needs no parser, and is trivially deterministic. A disjunction is written as two permutations.
- **Conflict rules** (recommendation, ours not Bedrock's):
  1. base components apply to every state;
  2. a permutation's component **replaces** the base component of the same kind for matching states (Bedrock's override);
  3. two permutations that both match a state and both set the same kind is a **load error** naming both permutations and the state key. Bedrock silently takes the later one; refusing removes order-dependence and catches typos;
  4. **trait components** (`orientable`, `half`, which generate properties) and `script` ordering rules are **not allowed inside permutations**. A trait inside a permutation would make the property set depend on itself.
- **Cost caps**:
  - ≤ 64 states (existing);
  - a permutations cap per block, for example 32 (a proposal, not sourced);
  - a components-per-list cap, for example 32.

  Worst-case evaluation: 64 states × 32 permutations × 16 property checks = 32,768 mask tests per block (calculated), microseconds. All of it happens at load, never at runtime: the output is per-state columns. The per-world budget is the existing id budget (65,536 ids, a start-up report). Bedrock's 65,536-per-world figure is the same order, which supports the existing cap choice.
- Script components may vary per permutation (Bedrock does it). They compile into a per-state "script set" index on the server only (Q7), so this costs the client nothing.

### Gaps
- No source on how Bedrock orders component evaluation within one permutation, or what it does when a permutation removes a base component. The design above has no "remove" (a component kind may only be replaced); whether content needs "remove" is open.

## Q6. Compiling into immutable per-state struct-of-arrays tables with O(1) lookups

### Takeaway
At load, compile `(block type, state) → resolved component set` into flat `Vec` columns indexed by world `BlockId` (the stored state id), each column owned by one consumer. Intern large or repeated values (shapes, script sets) into side tables addressed by a small per-state index. Hot paths do one bounds-checked `get(id as usize)` per voxel, with an `UNKNOWN_BLOCK` fallback, exactly as `BlockRegistry::flags` does today. Nothing at runtime walks a component list.

### Cited Findings
- Today's pattern: `flags.get(usize::from(id.0)).copied().unwrap_or(BlockFlags::UNKNOWN_BLOCK)`, columns built once, "immutable afterwards, so the simulation can hold it as a shared resource and client and server can compare it by hash" — [repo: crates/game_voxel/src/registry.rs](file:///D:/Developpment/voxel-mmo/crates/game_voxel/src/registry.rs)
- B1 runtime plan:
  - `BlockType(u16)` in memory only;
  - per type: properties, strides, default index and the canonical world id of each state;
  - per world id: `state_of: Vec<StateRef { block: u16, state: u16 }>`, "256 KiB at the 65,536 cap";
  - "`flags`, `colors` and every later per-state table stay indexed by world id".

  It cites Azalea "per-state physics in flat arrays indexed by state id, with a one-byte class table for the empty and full fast paths" and Valence's stride arithmetic — [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md), citing [azalea shapes.py](https://raw.githubusercontent.com/azalea-rs/azalea/main/codegen/lib/code/shapes.py) and [valence block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- Flag widening rule: bit 5 reserved for `LIQUID`, `REPLACEABLE` bit 6, `CONNECTS` bit 7, "flags widen to `u16` when another is needed (a hash version bump each time)" — [repo: docs/adr/0033](file:///D:/Developpment/voxel-mmo/docs/adr/0033-block-states-and-components.md)
- ADR 0021: per-consumer tables (a shared core for `game_sim` and the mesher, a client render table, a server gameplay table); the snapshot sends the shared core, rendering, placement and mining data, "never drops, scripts or tick rules" — [repo: docs/adr/0021](file:///D:/Developpment/voxel-mmo/docs/adr/0021-block-definition-model.md)
- The content hash is BLAKE3 over a hand-written postcard preimage `(name, flags, colour)` in id order, pinned by a golden snapshot and watched by `protocol-check` — [repo: game_content/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_content/AGENTS.md)
- The mesher and greedy merging key on face data (layer, flags, tint, AO), never on the id; that matters for per-state rotations — [repo: game_voxel/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_voxel/AGENTS.md); [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md)

### Inferences
- **Pipeline** (pure, in `game_content`):
  1. parse (Q2);
  2. upgrade (Q4);
  3. validate (all errors);
  4. expand states (sorted properties, `checked_mul` ≤ 64);
  5. resolve each state's component set (base + permutations, Q5);
  6. lower each component kind into its column value: `Orientable` → nothing per state (it only defines properties and feeds `placement_state`), `Light { level }` → `emission[id]`, `Replaceable` → `REPLACEABLE` flag, a future `Shape` → `shape_index[id]` into an interned `Vec<Shape>`;
  7. assign world ids (`assign_block_ids` v2);
  8. scatter per-state values into per-id columns, aliases sharing their canonical state's values.

  The output types are frozen (no `&mut` API after build), like `BlockRegistry` today.
- **Column sizing at the 65,536-id cap** (calculated): a `u8` column is 64 KiB, `u16` 128 KiB, `BlockFlags(u16)` 128 KiB, `StateRef` 256 KiB. A collision path touching `flags` + `shape_index` reads 192 KiB of tables, under a typical L2. Real worlds use far fewer ids.
- **SoA over AoS**: the mesher reads flags + appearance, collision flags + shape, lighting emission + opacity. Separate columns keep each loop's working set small, and let each crate own only the columns it uses (crate boundary = consumer boundary, Q7). A per-id `StateInfo` struct would drag render data into `game_sim`.
- **Interning**: shapes, rotated models and script sets are deduplicated at load (sort + dedup, or a `BTreeMap<Shape, u16>`, never `HashMap` order) so the per-id column is a `u16` index. Precompute the rotated variants per state (B1 report: "precomputed per state at load, so no hot path rotates anything").
- **Determinism and hashing**: hash the **compiled shared columns** (by id order), not the component list. Two different authorings that compile to the same tables then hash the same, and component renames never touch the wire. Each new shared column joins the preimage with a `CONTENT_HASH_VERSION` bump and a golden update, per the existing rule.
- **A test that pins O(1)**: a `debug_assert`-free hot accessor (`#[inline]`, a `get` + fallback). A bench at 10k and 60k ids for registry build time (B1-5 already plans "registry-load bench at 10k/60k").

### Gaps
- No measurement of build time or memory for the compiled tables at 60k ids. Planned in B1-5, not done.

## Q7. Script components: server-only hooks that cannot change predicted outcomes, and enforcing the split

### Takeaway
Split at the type level and at the crate boundary. Parsing produces one list, but compilation partitions it into a shared compiled registry (in `game_voxel`, seen by `game_sim`, the client and the hash) and a server-only `ServerBlockTable`, a plain data type with no `Serialize`, consumed only by `game_server`. Scripts get veto/react hooks whose effects flow back as validated commands and replicated `BlockChanged`. A shared per-state "server may veto" bit lets the client decline to predict such blocks (Luanti's `node_placement_prediction` idea), so a veto is never a visible misprediction. Enforce with `clippy.toml` `disallowed-types`, the planned `deps-check` rule against `wasmtime` in `game_sim`/`game_client`, and a test that server-only edits leave the snapshot bytes unchanged.

### Cited Findings
- ADR 0013:
  - "Neither `game_client` nor `game_sim` depends on wasmtime";
  - "a mod influences prediction only through declarative data … read by Rust systems of `game_sim`. An unpredicted scripted effect is corrected by replication after a round trip";
  - scripts return commands that "Server Rust systems validate … like client intents";
  - fuel per hook call, a per-tick budget, a trap never panics the server.

  Predicted mod code would need "its own ADR" — [repo: docs/adr/0013](file:///D:/Developpment/voxel-mmo/docs/adr/0013-wasmtime-script-runtime-and-component-model.md)
- INV-17: "Mod code runs server side only, outside `game_sim` and prediction". To add: "`cargo xtask deps-check` rejects `wasmtime`/`wasmi` in `game_client` and `game_sim`" — [repo: docs/INVARIANTS.md](file:///D:/Developpment/voxel-mmo/docs/INVARIANTS.md)
- INV-05 enforcement already uses `crates/game_sim/clippy.toml` with `disallowed-methods` and `disallowed-types` — [repo: docs/INVARIANTS.md](file:///D:/Developpment/voxel-mmo/docs/INVARIANTS.md)
- `xtask deps-check` enforces the crate layering via `ALLOWED_DEPS`; `game_sim` may depend only on `game_voxel`, `game_protocol`, `game_content` — [repo: crates/xtask/src/main.rs](file:///D:/Developpment/voxel-mmo/crates/xtask/src/main.rs); [repo: AGENTS.md](file:///D:/Developpment/voxel-mmo/AGENTS.md)
- B1 report: hooks `allow-place` (veto), `on-placed`, `on-broken`, `on-neighbour-changed` "may not re-choose a predicted state"; "a vetoed prediction is rolled back by the existing `EditAck`/`BlockChanged` path". Luanti "predicts placement from item data (`node_placement_prediction`) before 'the server later sends the actual result'" — [repo: reports/Block states B1.md](file:///D:/Developpment/voxel-mmo/reports/Block%20states%20B1.md), citing [Luanti definition tables](https://api.luanti.org/definition-tables/)
- ADR 0021: hooks "skipped through a per-id 'has hook' bitset" — [repo: docs/adr/0021](file:///D:/Developpment/voxel-mmo/docs/adr/0021-block-definition-model.md)
- Bedrock delivers custom-component events "in the order they are listed", and its event notifications "are stateless" — [Microsoft Learn, Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components)

### Inferences
- **Type split**:
  - The parse-level `Component` enum can be one enum, for one file syntax and one error path.
  - `compile()` returns `CompiledContent { shared: BlockRegistry /* game_voxel */, server: ServerBlockTable }`. `ServerBlockTable` holds:
    - per id, a `u16` index into interned `Vec<ScriptSet>`;
    - each `ScriptSet` an ordered `Vec<(ScriptId, ParamsValue)>`;
    - a `has_hook` bitset per hook kind (one bit per id per hook: 8 KiB per hook kind at 65,536 ids, calculated).
  - `ServerBlockTable` derives no `Serialize`, so it cannot end up in the snapshot or the hash by accident. The snapshot encoder's signature already takes only `&BlockRegistry` (`encode_preimage(&registry)`).
  - Script ids and params live only on the server type, so no code path in `game_sim` can read them.
- **Crate boundary**: `game_content` stays I/O-free and builds both outputs. `game_server` consumes `server`, while `game_client` gets `shared` through the verified snapshot and never builds content itself (it resolves appearances against the server's registry, step N8-5).
- **Enforcement layers**:
  1. `crates/game_sim/clippy.toml` and a new `crates/game_client/clippy.toml` entry: `disallowed-types = [{ path = "game_content::ServerBlockTable", reason = "server-only (INV-17)" }]`. This is the same mechanism INV-05 uses.
  2. The planned `deps-check` rule: no `wasmtime`/`wasmi` in `game_sim`, `game_client` or `game_bots`.
  3. A test: changing only script components (or their params) in a fixture leaves `encode_preimage` bytes and `content_hash` unchanged, and changing a shared component changes them.
  4. A test: every `Component` variant is classified (an exhaustive `match` in a `const fn is_shared(&Component) -> bool` with no `_` arm, so adding a variant forces a decision). The repo already bans `#[non_exhaustive]` on protocol enums for the same reason.
- **Prediction safety rule**:
  - Hooks are **veto** (`allow_place`, `allow_break`: return allow/deny) or **react** (`on_placed`, `on_broken`, `on_neighbour_changed`: return commands).
  - A hook never receives or returns "the state to place": placement stays `game_sim::placement_state` (ADR 0033).
  - React commands are new server edits, replicated as `BlockChanged`, never folded into the predicted edit.
  - For vetoes, compile a shared flag bit `SERVER_VETO` (or `NO_PREDICT`) per state for blocks with an `allow_*` hook. The client then shows the placement only after the ack, instead of predicting and rolling back.

  The cost is one shared bit, so the snapshot reveals *that* a block has a server rule, never *what* it is. Whether to spend a flag bit (bits 5–7 are already allotted, so this forces the `u16` widening) is a design choice to put to the owner.
- **Determinism inside the server**: hooks run in a fixed order (listed order, then ascending id or position for batches), under per-call fuel and a per-tick budget. The integer-only params (Q3) keep the door open for the "predicted Wasm" ADR without a format change.

### Gaps
- Whether `clippy::disallowed_types` fires for a type reached only through a re-export or a field of an allowed type is UNVERIFIED (it matches paths of used types, so a field of a non-disallowed struct may slip through). Pair it with the crate-boundary rule and the hash test rather than relying on it alone.
- Bedrock's before-event cancellation API (`beforeOnPlayerPlace` and its `cancel` field) was not verified on the page read.
- The WIT signatures of veto/react hooks and the params schema are undesigned (ADR 0013, ADR 0021 open points).
