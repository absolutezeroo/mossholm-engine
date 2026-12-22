# Generated block families: what each option changes in Mossholm's content pipeline (codebase reading)

Scope: read-only reading of the local repository at `D:\Developpment\voxel-mmo` (branch `voxel/foundation`, 2026-12-19). Nothing was compiled or run. "Source" links are local file paths with line numbers as read on that date. Lines marked **(opinion)** are this researcher's design judgement, not facts about the code. Options: **A** load-time template expansion (`families/wood.ron` expanded by the loader), **B** offline generator writing ordinary checked-in `blocks/*.ron` + `assets/blocks/*.ron`, **C** inheritance (`parent:`/`extends:`), **D** named shape/appearance profiles referenced by small per-block files.

## Q1. How block definitions flow today, from pack files to ids, hash, snapshot, report and client appearances

### Takeaway
One file is one block type. Its name is derived from its path. The loader is a pure function over sorted `(file name, contents)` pairs given to it by the server, the client and the tools, and it loads only the base pack. The content registry is ordered as air, then types by name, then states in index order. Each world then maps that registry onto its own append-only name table. The hash and snapshot are built only from the compiled registry: no file name, alias or position reaches them. The report adds provenance from a side map, `sources`. The client draws each block type from the one appearance file that has the type's name.

### Cited Findings
- **Disk to pairs (callers do the I/O).**
  - `game_server::startup::load_core_pack` reads `content/mossholm/pack.ron`, the `blocks/` folder listing and `worldgen.ron`, then calls `game_content::load_core_pack` — [crates/game_server/src/startup.rs L146-167](crates/game_server/src/startup.rs).
  - The listing rule is `folder_listing`: every entry except dotfiles, a subfolder passed as `name/` so the loader reports it, sorted by name — [crates/game_content/src/listing.rs L5-24](crates/game_content/src/listing.rs).
  - The client does the same in `load_core_registry` (tests and tools only; a playing client receives the server's registry) and in `load_block_textures` — [crates/game_client/src/content.rs L12-24, L39-52, L107-114](crates/game_client/src/content.rs).
- **Parse.** `parse_block_files` turns each pair into a `BlockEntry`.
  - The file path becomes `{pack_dir}/blocks/{path}`.
  - `file_stem` must match `[a-z0-9_]+.ron`, else `ContentError::InvalidFileName`.
  - The shell `BlockFile` is parsed once with components as borrowed `&RawValue`. `components_of` then parses each component and moves its span back into the file.
  - The name is set as `format!("{}:{stem}", pack.id)` — [crates/game_content/src/blocks.rs L125-171](crates/game_content/src/blocks.rs).
  - `BlockFile` fields (all `deny_unknown_fields`): `solid`, `opaque`, `breakable`, `placeable`, `color`, `properties`, `default`, `aliases`, `value_aliases`, `components`, `permutations`. There is no `name`, `parent` or profile field — [crates/game_content/src/blocks/components/parse.rs L17-44](crates/game_content/src/blocks/components/parse.rs).
  - `BlockEntry` keeps `name`, `file`, the flags, `color`, `properties`, `default`, `aliases`, `value_aliases`, `components: Vec<Placed>` and `permutations`. It derives `PartialEq` — [crates/game_content/src/blocks.rs L40-70](crates/game_content/src/blocks.rs).
  - `Placed` is `{ component, line, col }`, with no file of its own — [crates/game_content/src/blocks/components.rs L277-281](crates/game_content/src/blocks/components.rs).
- **Validate.** `validate` collects every error:
  - manifest checks; name validity; namespace equal to the pack id;
  - `NameTooLong` against `MAX_BLOCK_NAME_LEN`; `Duplicate`; per-block component checks;
  - `requires_support` `on` lists (pack blocks only, at most one name per block of the pack);
  - aliases (a valid name, never a defined block, claimed once) — [crates/game_content/src/blocks.rs L173-274](crates/game_content/src/blocks.rs).
- **Ids in content order.** `build_core_registry_after`:
  - refuses a pack whose id is not `mossholm` (`NotCore`);
  - sorts with air first, then by name;
  - compiles each `block_type()` (properties, components, shapes);
  - appends `former_ids` aliases (`core:x`);
  - flattens each type's `state_defs` in state index order into `BlockRegistry::with_types` — [crates/game_content/src/blocks.rs L292-334](crates/game_content/src/blocks.rs).
  - "single-pack loader: no load order" is printed by the report — [crates/game_content/src/report.rs L285](crates/game_content/src/report.rs).
- **World ids.** `assign_block_ids(content, table)` keeps every persisted row and id and never rewrites or reuses one. It resolves each stored key through a definition, then a block alias, then a named placeholder, and appends unreached states in content order ("pack load order, then name, then state index") — [crates/game_content/src/blocks/ids.rs L95-140](crates/game_content/src/blocks/ids.rs). Rules: [ADR 0009 L40, L43](docs/adr/0009-data-driven-content.md), [ADR 0033 L45](docs/adr/0033-block-states-and-components.md).
- **Hash and snapshot.**
  - The preimage is: the version byte (2); per id, the full state key string, flags and colour; per type, its name, properties and values, default, `connects`, `support_on`, per-state shape set indexes and corner indexes; per id, (type, state index); then the deduplicated shape tables.
  - Aliases are never hashed — [crates/game_content/src/content_hash.rs L1-14, L58-129](crates/game_content/src/content_hash.rs).
  - Shapes, footprints and sets are interned (stored once) — [crates/game_voxel/src/registry/shapes.rs L2, L77-96](crates/game_voxel/src/registry/shapes.rs).
  - The snapshot payload *is* that preimage, zstd-compressed and capped at 4 MiB — [crates/game_voxel/src/registry.rs L50-53](crates/game_voxel/src/registry.rs); [crates/game_content/AGENTS.md L15](crates/game_content/AGENTS.md).
- **Provenance (report only).**
  - `LoadedPack { registry, manifest, sources }` maps each type name to `mossholm/blocks/<file>`, built from `BlockEntry.file` with the pack folder prefix removed. It is kept out of the registry, snapshot and hash — [crates/game_content/src/blocks.rs L356-400](crates/game_content/src/blocks.rs).
  - `ContentReport::of_pack` sets each type's `defined_in` from `sources`. The text prints `defined in {file}` — [crates/game_content/src/report.rs L252-265, L356](crates/game_content/src/report.rs).
- **Client appearances.**
  - `read_entries` derives an appearance's block name as `{CORE_PACK_ID}:{stem}` from `assets/blocks/<stem>.ron`. The pack id is hard-coded to the base pack — [crates/game_content/src/appearance.rs L490-535](crates/game_content/src/appearance.rs).
  - `file_name_of` looks up the type name of an id, so there is one file per type for all its states — [crates/game_content/src/appearance.rs L368-377](crates/game_content/src/appearance.rs).
  - The strict loader requires "every block but air has exactly its file". The tolerant `PackAppearances::resolve` gives a block without a file the missing texture tinted by its map colour — [crates/game_content/AGENTS.md L18](crates/game_content/AGENTS.md).
  - The texture-layer cap is `MAX_TEXTURE_LAYERS = 256` — [crates/game_content/src/appearance.rs L20](crates/game_content/src/appearance.rs).
- **The four slabs today.** Each slab file is identical except for `color` and comments: `components: [slab, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))]`. The appearance files differ in `textures` (`all("stone")`, `all("cobblestone")`, `all("oak_planks")`, `top_bottom_side(...)` for the oak log) and in `random_rotation` — `content/mossholm/blocks/{stone,cobblestone,oak_planks,oak_log}_slab.ron` and `content/mossholm/assets/blocks/*_slab.ron`.

### Inferences
- Everything after `parse_block_files` works on `Vec<BlockEntry>` and does not care where an entry came from. Its only link to a source is the `file: String` field (and `line`/`col` inside `Placed`). So all four options can be added as one stage between the listing and `build_core_registry_after`, or before the listing (B). The rest of the pipeline is untouched.

### Gaps
- `snapshot.rs` decoding and `report.rs` byte attribution (`every_preimage_byte_is_attributed`) were not read line by line. The byte formulas below come from `content_hash::encode`.

## Q2. Naming stability: ids derived from paths, aliases, and what each option does to renames and additions

### Takeaway
Ids are keyed by name strings stored per world (`block_names`), so a block's identity is its full name `ns:path`. Adding a material or shape is safe under every option, because new names are appended. Renaming is safe only with `aliases` (and `value_aliases` for values). The real difference between the options is how easy it becomes to rename many blocks without noticing. Under A, C and D, one edit to a pattern or parent can rename or reshape a whole family. Under B the rename shows up as a diff of many files.

### Cited Findings
- **The name comes from the path.** "The id is derived from the path: `<pack id>:<stem>`; the definition has no `name` field" — [docs/adr/0011-packs-and-manifest.md L48-53](docs/adr/0011-packs-and-manifest.md). The same amendment says "Subfolders inside ids (`core:wood/oak`), templates or variants … come later, each addable without breaking existing packs" (L53).
- **`/` is not allowed in a path today.** `is_valid_name` accepts two non-empty `[a-z0-9_]` parts. The `/` proposed by the report is not accepted — [docs/adr/0009-data-driven-content.md L36](docs/adr/0009-data-driven-content.md). A subfolder under `blocks/` is a load error — [crates/game_content/AGENTS.md L6](crates/game_content/AGENTS.md).
- **Existing worlds keep their ids.** A world keeps every id, appends new names "pack load order, then sorted by name", and never reuses an id — [docs/adr/0009-data-driven-content.md L40](docs/adr/0009-data-driven-content.md); [crates/game_content/src/blocks/ids.rs L97-104](crates/game_content/src/blocks/ids.rs).
- **Renames and removals.**
  - A rename is "remove + add" unless an `aliases` entry claims the old name (ADR 0033 decision 3) — [crates/game_content/AGENTS.md L7, L13](crates/game_content/AGENTS.md).
  - A value removed without `value_aliases` falls back to the default with a warning (`ValueFallback`) — [crates/game_content/AGENTS.md L7](crates/game_content/AGENTS.md).
  - A whole namespace rename used `former_ids`, applied per block in `build_core_registry_after` — [crates/game_content/src/blocks.rs L310-318](crates/game_content/src/blocks.rs).
- **The comparison flags risky changes.** `compare_reports` marks as a risk: `TypeRemoved` with no alias claiming it, `ValueRemoved` without a value alias, alias removed, property removed, shapes or support changed — [crates/game_content/src/report/compare.rs L111-126](crates/game_content/src/report/compare.rs).
- **Content order is only a fresh-world matter.** Content ids are sorted by name, so adding a block shifts the content ids after it. A world uses its own table, and tests that pin ids build their own registry — [crates/game_content/src/test_support.rs L9-11](crates/game_content/src/test_support.rs).

### Inferences
- **Adding a material later** (for example `spruce`) creates new names (`mossholm:spruce_planks_slab`) under every option. Old worlds append them, existing ids are untouched, and nothing changes for persistence. Under A, C and D this is one edit (a family list entry, a parent reference, or a small file). Under B it means re-running the generator plus N new files in the diff.
- **Adding a shape to all materials** (for example `fence` for every wood) also only appends names under every option. Under A it is one template edit producing N types. Under B it is N files written by the generator.
- **Renaming a family member is the dangerous case.** Under A, changing the name pattern (`{material}_slab` → `{material}_half`) silently renames every member: N risky `TypeRemoved` in the report, N placeholders in old worlds unless N aliases are written. Today an alias is per block (`BlockEntry.aliases`), so A would need either a family-level alias rule (`aliases: ["mossholm:{material}_slab"]`) or N hand aliases. Under B the generator would emit N `aliases:` lines into the N files, visible in review. **(opinion)** A safeguard for A, C and D would be to make `cargo xtask content-report --against` part of the review flow for any family edit. It already lists every removed type and whether an alias claims it.
- **C and D can change many types without renaming any.** A shared parent or profile edited in place changes the compiled shapes or properties of every child without renaming them. `compare_reports` marks shape and support changes as risks, which is the right signal. With properties, removing a property from a parent drops it from every child: N `PropertyRemoved` risks.
- **The `{material}` placeholder is only a name.** The 96-byte cap is checked per final state key (see Q5), so long material names in a mod namespace can push generated keys over it. Under A, C and D the error appears at load. Under B it appears when the generated files load (the generator could also check it).

### Gaps
- No code or ADR defines family-level aliases or the "subfolder ids" form (`core:wood/oak`). ADR 0011 L53 only says they "come later".

## Q3. Error positions, report provenance, hash/snapshot, `test_support` lists, client appearances: per option

### Takeaway
The hash and snapshot do not change under any option as long as expansion yields the same compiled registry: they are built from the registry only. What differs is everything keyed by file:
- `BlockEntry.file` and `Placed.line/col`: one file and one span origin per type;
- `LoadedPack.sources`: one file per type;
- the client's appearance lookup: one `assets/blocks/<type>.ron` per type;
- `test_support`'s hand lists, tested against the folder.

Option B changes none of these. Options A, C and D each need a provenance model that is richer than "one type = one file".

### Cited Findings
- **How errors are positioned today.**
  - Every file error names the file (`{pack_dir}/blocks/stone.ron:3:5: ...`) — [crates/game_content/AGENTS.md L6](crates/game_content/AGENTS.md).
  - Component errors are `ContentError::Component { file, line, col, at, message }`.
  - Some errors name only the block, not a file: `InvalidProperty`, `InvalidAlias`, `TooManyStates`, `InvalidDefault`, `Duplicate`, `NameTooLong` — [crates/game_content/src/lib.rs L86-198](crates/game_content/src/lib.rs). Today block name and file are equivalent, because the name comes from the path.
  - A component's span is "moved back into the file (`start_of`; first line: column offset, later lines: line offset)", relying on three `ron` behaviours pinned by a test — [crates/game_content/AGENTS.md L8](crates/game_content/AGENTS.md).
- **Provenance in the report.** `sources` holds one file per type name — [crates/game_content/src/blocks.rs L364-366, L382-394](crates/game_content/src/blocks.rs). The report prints `defined in mossholm/blocks/<name>.ron` — [crates/game_content/src/report.rs L356](crates/game_content/src/report.rs).
- **Hash and snapshot contents.** The hash covers registry contents only: names, flags, colours, types, shape tables. Never files, aliases or appearances — [crates/game_content/src/content_hash.rs L1-14](crates/game_content/src/content_hash.rs). Shapes are interned by value, not by any profile name — [crates/game_voxel/src/registry/shapes.rs L77-96](crates/game_voxel/src/registry/shapes.rs).
- **`test_support` lists.**
  - `CORE_BLOCK_FILES`, `CORE_APPEARANCE_FILES` and `CORE_TEXTURE_FILES` are hand lists of `include_str!` embeds, "sorted by file name like a disk listing. A test keeps it equal to the folder" — [crates/game_content/src/test_support.rs L19-75](crates/game_content/src/test_support.rs).
  - Tests `embeds_every_shipped_block_file`, `embeds_every_shipped_appearance_file` and `lists_every_shipped_texture` compare the lists with `std::fs::read_dir` — [crates/game_content/src/test_support.rs L103-152](crates/game_content/src/test_support.rs).
- **Client appearance naming.** The block name is `{CORE_PACK_ID}:{stem}` of `assets/blocks/<stem>.ron`. A file naming no block of the registry is `UnknownBlock` (strict) or ignored (tolerant). A block without a file is an error (strict) or gets a tinted missing texture (tolerant) — [crates/game_content/src/appearance.rs L490-535](crates/game_content/src/appearance.rs); [crates/game_content/AGENTS.md L18](crates/game_content/AGENTS.md).
- **Texture file names.** Texture files must be `[a-z0-9_]+.png` directly in `assets/textures/blocks/` (`InvalidFileName` with `extension: "png"`) — [crates/game_content/src/appearance.rs ~L610-622](crates/game_content/src/appearance.rs).
- **Generated files already exist in the repo.** xtask already has "generate and check in" commands with `--check`: `config-template [--check]`, `codemap [--check]`, `sync-skills [--check]`, all run by `cargo xtask ci` — [crates/xtask/src/main.rs L11-22, L246-249](crates/xtask/src/main.rs); [AGENTS.md "Commands" table](AGENTS.md).

### Inferences (per option)

**A. Load-time templates (`families/wood.ron`)**
- **Error positions.** Positions point into the family file, not into a per-block file.
  - If expansion replaces values after parsing (a `RawValue` re-parsed per member), component spans stay valid in the family file. But one template error is reported N times, once per member, unless it is deduplicated. AGENTS.md L8 already reports "an invalid component compiles nothing (reported once)" per block, not per family.
  - If expansion replaces `{material}` in the text before parsing, spans move and the `start_of` arithmetic stops working, because the substituted text is not the file.
  - Errors that name only the block (`TooManyStates`, `NameTooLong`, `Duplicate`) would name a block that has no file. They need a "from family F, member (oak, slab)" context.
- **Report provenance.** `sources` would need a value like `mossholm/families/wood.ron [material=oak, shape=slab]`. `BlockEntry.file` is a single `String` today.
- **Hash and snapshot.** Unchanged if the expanded `BlockEntry`s compile to the same registry.
- **`test_support`.** A new `families/` folder and a new embed list with its folder test. `CORE_BLOCK_FILES` shrinks.
- **Client.** The client must also expand appearances (`assets/families/wood.ron` or a texture pattern), or keep N appearance files. `read_entries` maps one file stem to one name, so a family appearance needs a second code path in `appearance.rs`. That code runs on the client against the server's registry: a client with an older family file would mis-draw silently through the tolerant path.
- **Loader input.** A new folder kind, `families/`. ADR 0011's file-layout rule ("one file per definition", subfolders an error) and `folder_listing` callers (server, client, `worldmap` and `content_report` examples) all gain a second listing.
- **Collisions.** A generated name equal to a hand-written `blocks/oak_planks_slab.ron` must be a `Duplicate`. `validate` already refuses duplicates by name, but the message would need both origins.

**B. Offline generator, checked-in files**
- **Error positions.** No loader change. Every error still names a real file with its real line and column.
- **Report provenance.** `defined in mossholm/blocks/oak_planks_slab.ron` is still exact. The family appears only in the generator's input and in a header comment the generator writes. Today's files already start with a `// Block ...` comment, and comments are free in RON.
- **Hash and snapshot.** Unchanged by construction.
- **`test_support`.** Every generated file must be added to the hand lists. With 70 woods' worth of files, the hand lists in `test_support.rs` become long. The test catches any omission but does not write the lines. **(opinion)** The generator could also print the lines, or those lists could be generated by the same xtask.
- **Client.** Unchanged: one appearance file per type.
- **Drift and review cost.** Generated output can be hand-edited and drift from the generator. A `--check` mode, as with `config-template` and `codemap`, would catch that in CI. Diffs are N files per family edit: very visible, but noisy.

**C. Inheritance (`parent:` / `extends:`)**
- **Error positions.** Every compiled field and component can come from a different file. `Placed {line, col}` has no `file`, so a component inherited from a parent would print the child's file with the parent's line numbers. That would be a wrong position, which AGENTS.md forbids in spirit ("every error names its file"). `Placed` would need a file index.
- **Merge semantics.** Merging lists (`components`, `permutations`, `aliases`) needs rules: replace or append? ADR 0011 L43-44 fixes "whole-definition override" and "no patches at first" between packs, and the audit's D05 rejects "arbitrary inheritance" for the first batch: "Provenance, ordre, cycles et conflits de listes complexes. | Écarter au premier lot" — [docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md L355-365](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md).
- **New checks.** Cycle detection and a depth cap. Parents must be either abstract (not blocks) or real blocks. If real, a parent change changes children that are themselves stored in worlds.
- **Hash and snapshot.** Unchanged if the result is identical.
- **`test_support`.** Unchanged except for any abstract-parent folder.
- **Client.** An appearance `parent:` needs the same work on the client.

**D. Named profiles (`shape: "mossholm:slab"`, `textures: "mossholm:wood/{material}"`)**
- **Error positions.** A shape-profile error is reported once, at the profile's file and line. Each use is a short reference at its own line ("unknown profile `x`" at the block file's line). This matches the existing pattern of `connects(group: "ns:name")` and `on: [...]` (named references checked at their line, [crates/game_content/src/blocks.rs L203-250](crates/game_content/src/blocks.rs)).
- **What stays per block.** Every block keeps its own file, so naming, `sources`, `test_support`, the strict "exactly its file" rule and `file_name_of` are unchanged. Only the *contents* get shorter.
- **What it does not remove.** The N block files and N appearance files still exist (fewer lines each). It removes duplicated geometry and texture boilerplate, not file count.
- **Hash and snapshot.** Shape tables intern by value, so a profile name never needs to cross the wire. The hash is unchanged, unless the design hashes profile names, which ADR 0034 does not require.
- **Texture template.** A `textures: "mossholm:wood/{material}"` template conflicts with today's flat texture namespace (no `/`, no subfolder in `assets/textures/blocks/`). It would need either a naming convention (`{material}_planks`) or a texture-folder rule change.
- **ADR status.** ADR 0034 already plans "named shared profiles (`full`, `none`, `slab_bottom`, ...) from the pack (D05's profiles)". It defers them until D05's experiment: "pack-wide named profiles (`slab_bottom`, ...) follow that experiment" — [docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md L66-69, L137-140](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md). ROADMAP B3-1b says the same — [docs/ROADMAP.md L93, L123](docs/ROADMAP.md).

### Gaps
- The precise line ranges of `texture_names` and of the report's per-type byte functions were not read in full. The figures above come from greps.
- I did not check whether `ron` 0.12's `RawValue` re-parse would let a template be instantiated per member while keeping positions. AGENTS.md L8 pins three `ron` behaviours; a template design must test this.

## Q4. A mod pack extending a family from another pack, under each option

### Takeaway
Today no mod can extend anything: only the base pack loads, and the pack id must be `mossholm` (`NotCore`). ADR 0011 plans a topological load order, an enforced namespace and whole-definition overrides, with no patches at first. Each option therefore depends on the multi-pack loader. The options differ in whether a mod's additions get the mod's namespace (A, B and D: yes, naturally) and in whether "add a shape to all materials of another pack" is even expressible without patching that pack (only A with cross-pack family contributions, or D with exported profiles, can do it).

### Cited Findings
- **The current loader is single-pack.** `build_core_registry_after` pushes `ContentError::NotCore` when `pack.id != CORE_PACK_ID` — [crates/game_content/src/blocks.rs L298-299](crates/game_content/src/blocks.rs). The report prints `(single-pack loader: no load order)` — [crates/game_content/src/report.rs L285](crates/game_content/src/report.rs). ROADMAP: "Only the base pack loads until mods load (`load_core_pack`)" — [docs/ROADMAP.md L125](docs/ROADMAP.md).
- **ADR 0011's plans.**
  - Topological sort with ties broken by id, enforced namespace, `depends`/`optional_depends`.
  - "Override: a pack may redefine a name from another pack only if it declares a hard dependency … replaces the whole definition; the last pack in load order wins."
  - "No patches at first. Mergeable collections (tags, tool groups) … will merge by default, with an explicit `replace: true`" — [docs/adr/0011-packs-and-manifest.md L25-44](docs/adr/0011-packs-and-manifest.md).
  - "the override rule above applied per file come later" (L53).
- **The audit's D05 on families and packs.**
  - It keeps "une définition finale explicite par nom, la règle de remplacement complet et l'historique des ID" ("one explicit final definition per name, the whole-replacement rule and the history of ids").
  - "Si deux profils écrivent la même propriété, exiger un choix explicite plutôt qu'appliquer une priorité implicite" ("if two profiles write the same property, require an explicit choice rather than an implicit priority").
  - "Les règles de remplacement **entre packs** … demeurent distinctes" ("the replacement rules **between packs** … stay separate").
  - For cross-pack sets (tags), it proposes a central declaration plus explicit contributions from dependent packs, with no recursive sets — [docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md L355-375](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md).
- **Existing cross-pack references.**
  - Scripts may name "the pack's namespace or a dependency's", and `connects(group)` takes any pack's group "so fences of two mods may connect" — [crates/game_content/AGENTS.md L8](crates/game_content/AGENTS.md).
  - `requires_support`'s `on` today accepts only "full names of the pack's blocks" — same file, L8.
- **The namespace rule.** A pack's own definitions must use the pack id as namespace (`WrongNamespace`) — [crates/game_content/src/blocks.rs L180-191](crates/game_content/src/blocks.rs).

### Inferences
- **A.**
  - *Adding a material:* a mod could add a material to `mossholm:wood` only through a contribution mechanism ("family contributions", like the audit's tag contributions). The generated names must be in the mod's namespace (`mymod:spruce_planks_slab`), not `mossholm:`, or they break the enforced-namespace rule. So the family file needs a namespace-aware name pattern.
  - *Adding a shape to all materials:* a mod adding a shape to all of mossholm's woods would generate `mymod:oak_fence` for mossholm's oak. Legal under the namespace rule, but the appearance and texture references cross packs (the mod reads mossholm's `oak_planks` texture). The single-pack appearance loader (`CORE_PACK_ID` hard-coded in `read_entries`) cannot express that today.
  - *Load order:* the expansion must run after all packs load, in topological order, so that ids are deterministic.
- **B.** A mod author runs the generator on their own pack and gets plain files in their namespace. They can only reuse mossholm's family *definition* if the generator reads mossholm's family input (a dev-time dependency, not a runtime one). Nothing changes at runtime: no new cross-pack semantics. "Add a shape to all of mossholm's materials" becomes "generate N files in my pack that reference mossholm's textures". That still needs cross-pack texture references in appearances, which do not exist yet.
- **C.** A mod block `extends: "mossholm:oak_planks_slab"` crosses packs and needs a hard dependency, like overrides. If mossholm later changes the parent, every mod child changes silently. This is the "provenance, order, cycles" risk the audit cites.
- **D.**
  - *Using profiles:* profiles named `ns:name` fit the existing cross-pack reference pattern (`connects(group: "ns:name")`, scripts from dependencies). A mod can use `shape: "mossholm:slab"` with a dependency and define its own profiles in its namespace.
  - *Adding a material:* there is no family list to extend; the mod writes its own small files.
  - *Adding a shape to all materials:* still N small files in the mod.
- **(opinion)** "Add a shape to all materials of another pack" is the only requirement that forces a family *object* (A) to exist at runtime. It is also the requirement that most conflicts with ADR 0011's "no patches at first" and with the audit's explicit-final-definition rule. B and D answer it with N explicit files, which is the audit's recommendation.

### Gaps
- ADR 0011 does not define how a mod references another pack's textures in an appearance file (ADR 0022 and C5 are the relevant follow-ups). Not checked in depth.

## Q5. Limits that matter, and the cost of 10 woods × 7 shapes

### Takeaway
At this engine's state model (connections derived, never stored; corners derived, never stored), a family of 10 woods × (planks, slab, stairs, fence, fence gate, door, trapdoor) costs about 70 types and roughly 700-800 ids, about 1% of the 65,536-id space. By my byte estimate the preimage is about 50-60 KB, about 1.3% of the 4 MiB snapshot cap. The binding limits are per type (64 states, 16 properties) and per key (96 bytes). Long mod namespaces and long material names come close to the 96-byte cap on the most-property state keys (gate, door, trapdoor).

### Cited Findings
- **The caps.**
  - `MAX_STATES_PER_BLOCK = 64` — [crates/game_voxel/src/registry/state.rs L18](crates/game_voxel/src/registry/state.rs).
  - `MAX_PROPERTIES = 16` — [crates/game_voxel/src/registry/state_key.rs L16](crates/game_voxel/src/registry/state_key.rs).
  - `MAX_BLOCK_NAME_LEN = 96` and `MAX_SNAPSHOT_LEN = MAX_SNAPSHOT_COMPRESSED_LEN = 4 << 20` — [crates/game_voxel/src/registry.rs L44, L50, L53](crates/game_voxel/src/registry.rs).
  - `MAX_IDS = 65,536` — [crates/game_content/src/report.rs L44](crates/game_content/src/report.rs).
  - The state count is checked with `checked_mul` before expansion, and every state key is checked against `MAX_BLOCK_NAME_LEN` — [crates/game_content/src/blocks/properties.rs L19-20, L76, L107-108](crates/game_content/src/blocks/properties.rs); [crates/game_content/AGENTS.md L7](crates/game_content/AGENTS.md).
- **State key format.** `ns:path[prop=value,prop2=value]` — [crates/game_voxel/src/registry/state_key.rs L148-154](crates/game_voxel/src/registry/state_key.rs). Properties are in a `BTreeMap`, so sorted by name — [crates/game_content/src/blocks/components.rs L291-301](crates/game_content/src/blocks/components.rs).
- **Preimage cost per id:** varint length + full key bytes + 1 flags byte + 3 colour bytes, then the state row (1 + varint type + varint index). Per type: name, properties with value strings, default, `connects`, `support_on`, one shape-set varint per state, two varints per corner variant. The shape tables are deduplicated — [crates/game_content/src/content_hash.rs L58-129](crates/game_content/src/content_hash.rs); [crates/game_voxel/src/registry/shapes.rs L2](crates/game_voxel/src/registry/shapes.rs).
- **Trait state counts.**
  - `slab` has 7 values (`bottom, top, double, north, south, east, west`).
  - `orientable(family: horizontal)` has 4; `half` has 2.
  - `corners` adds four variants per state in the shape tables, not new ids.
  - Connections are "derived, never stored" — [crates/game_content/AGENTS.md L8](crates/game_content/AGENTS.md); [docs/ROADMAP.md L116](docs/ROADMAP.md) (D04-2).
- **Shipped state counts.** The stairs file is `orientable(horizontal), half, corners, shape(...)`: 4 × 2 = 8 states. The slab file has 7 states — `content/mossholm/blocks/cobblestone_stairs.ron`, `stone_slab.ron`.
- **Multiblocks and transitions.** Multiblocks (a two-cell door) wait for B5. Who writes a property such as `open` (D04-3) waits for a decision before B5 — [docs/ROADMAP.md L115, L117](docs/ROADMAP.md).
- **The audit's synthetic test.** A 900-type corpus with prefix `atelier:module_industriel_` exceeds the 4 MiB preimage (4,909,518 bytes) with 57,601 ids. The prefix `m:b` fits (3,564,018 bytes). "Le nombre d'ID ne prédit donc pas à lui seul l'admissibilité du registre" ("the id count alone does not predict whether the registry fits") — [docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md L379-390](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md).

### Inferences (estimate, assumptions stated)

**States per wood.** Assumes Mossholm's model: connections derived, no `waterlogged` and no `powered` yet.

| Shape | Properties | States |
|---|---|---:|
| planks | none | 1 |
| slab | slab trait, 7 values | 7 |
| stairs | facing 4 × half 2 | 8 |
| fence | connections derived | 1 |
| fence gate | facing 4 × open 2 | 8 |
| door | facing 4 × half 2 × hinge 2 × open 2 | 32 |
| trapdoor | facing 4 × half 2 × open 2 | 16 |

- **Total.** 73 ids per wood, so 10 woods ≈ 70 types and 730 ids (1.1% of 65,536).
- **With Minecraft's extra properties** (powered, waterlogged, in_wall):
  - door 64, at the per-type cap;
  - trapdoor 64;
  - gate 32 (facing 4 × open 2 × in_wall 2 × powered 2);
  - total ≈ 1 + 14 + 16 + 2 + 32 + 64 + 64 = 193 per wood, so ≈ 1,930 ids for 10 woods (2.9%).
  - A door with one more boolean would exceed 64 and be refused as `TooManyStates`.
- **Preimage (my arithmetic, not measured).**
  - Approximate keys and bytes per id:

    | Example key | Characters | Bytes per id |
    |---|---:|---:|
    | `mossholm:oak_planks_slab[slab=bottom]` | 37 | ~45 |
    | `mossholm:spruce_stairs[facing=north,half=bottom]` | 48 | ~55 |
    | `mossholm:dark_oak_door[facing=north,half=bottom,hinge=left,open=false]` | 70 | ~77 |

  - That is roughly 65 bytes per id on average, so about 47 KB for 730 ids.
  - Type definitions, shape-set varints (one per state) and stairs corners (8 × 4 × 2 varints ≈ 64 B per stairs type) add a few KB.
  - Shape tables do not grow per material: the 10 slab types share the same interned boxes.
  - Total ≈ 50-60 KB, about 1.3% of 4 MiB.
- **Key length is the closest limit.**
  - `mossholm:dark_oak_fence_gate[facing=north,in_wall=false,open=false,powered=false]` is about 81 bytes against the 96-byte cap.
  - With a mod namespace of 17 characters (`atelier_industrie`) instead of `mossholm`'s 8, the same key reaches about 90.
  - Material names such as `crimson_stem`/`dark_oak` are realistic, so a generated family can hit `NameTooLong` on its longest-property type only.
  - Under A, C and D this is found at load, per generated name. Under B it is found when the generated files load (or by the generator itself). In every case, the content report's "longest key against 96" line (`ContentReport`) shows the margin — [docs/ROADMAP.md L125](docs/ROADMAP.md).
- **Texture layers.** 10 woods × (planks, log side, log top, door top, door bottom, trapdoor) ≈ 60 textures against `MAX_TEXTURE_LAYERS = 256`. Overlays add layers per (texture, overlay) pair. Woods are a quarter of the budget, so the texture cap, not ids or the preimage, is likely the first content limit for wood families. **(opinion; counts assumed)**

### Gaps
- The per-id byte figures are hand estimates from the encoder's layout. The real number would come from `cargo xtask content-report` on generated files: not run, per the read-only constraint.
- Door and trapdoor state sets in Mossholm are not decided (D04-3, B5). The counts above are assumptions.

## Q6. Fit with the project rules, and what the D05 experiment would concretely measure

### Takeaway
Option B fits every current rule with no engine change, and it is exactly the experiment the audit (D05), ADR 0034 and ROADMAP prescribe: "an offline generator experiment before content grows (3 woods × 2 shapes compared with hand-written files)". Option D is the planned next step if B proves too slow for authors. A is possible but needs new provenance, appearance and multi-pack machinery. C is explicitly rejected for the first batch by the audit, and set aside by the earlier modular-content report.

### Cited Findings
- **Project rules.** `game_content` does no I/O and has no Bevy; every error is typed and positioned; deterministic order; "content as data"; unknown fields rejected; two passes, collecting all errors — [crates/game_content/AGENTS.md L5-13](crates/game_content/AGENTS.md); [AGENTS.md invariant 10](AGENTS.md). The owner's memory states "content addable without code changes" and "quality over speed" (user memory index).
- **The D05 decision so far.**
  - ROADMAP D05: "Profiles and generated families instead of copies | Waits: an offline generator experiment before content grows (3 woods × 2 shapes compared with hand-written files). B3-1b keeps shape profiles out of the pack format until then" — [docs/ROADMAP.md L123](docs/ROADMAP.md).
  - The audit (paraphrased from the French): *"First trial without a format change. A tool outside the engine produces three wood species × two shapes in a test folder. Each final file keeps its explicit identity under ADR 0011 L50–52. Compare the compiled tables with six hand-written files. Move to a profile field in the pack format only if offline generation slows authors down."* Thirty-species test: *"change the shared stair geometry, change a single species, then remove a pack. Measure the files touched, the differences in compiled content and how easy it is to trace where a value comes from"* — [docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md L357-367](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md).
  - The audit's E04 Material Editor: *"compare three species and two shapes with six explicit definitions. Report property conflicts"* — [docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md L672](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md).
- **An earlier report set variants and parents aside.** "At the start we set aside Vintage Story-style variants (`variantgroups`, wildcard `…ByType`) and `parent` inheritance: we will add them when a real family (16 wools, planks per wood species) justifies them" — [reports/Modular content and voxel mods.md L46](reports/Modular%20content%20and%20voxel%20mods.md).
- **Comparison tools that already exist.**
  - `ContentReport` with `to_text`/`to_ron` and `compare_reports` (types, properties, values, states, shapes digest, support, aliases, totals, risks), run by `cargo xtask content-report [--pack DIR] [--out FILE] [--against FILE]`. That command also runs the server's start-up checks (strict appearances, `worldgen.ron`, `build_snapshot`) — [crates/game_content/AGENTS.md L16](crates/game_content/AGENTS.md).
  - `content_hash(&registry)` and `encode_preimage(&registry)` — [crates/game_content/src/content_hash.rs](crates/game_content/src/content_hash.rs).
- **Comparing entries is not comparing results.** `BlockEntry` derives `PartialEq` and carries `file` and component `line`/`col` — [crates/game_content/src/blocks.rs L40-70](crates/game_content/src/blocks.rs); [crates/game_content/src/blocks/components.rs L277-281](crates/game_content/src/blocks/components.rs).
- **The layering rule.** `xtask` is std only — [AGENTS.md workspace map](AGENTS.md). An xtask generator could not call `game_content` to validate its output. A `game_content` example could (as `content_report` does).

### Inferences
- **Fit by option (opinion, grounded in the citations above):**
  - **B:** no rule touched. Generator I/O lives in xtask or an example, never in `game_content`. The output is ordinary data, and positions and provenance stay exact. The costs are file count, the `test_support` hand lists and drift (needs a `--check`). Fits "content addable without code changes" only partly: adding a wood means running a tool, though no Rust changes.
  - **D:** no I/O issue, positioned errors kept (one place per profile), deterministic. It is the format change ADR 0034 already anticipates. Main open point: texture templates versus the flat texture namespace.
  - **A:** possible within the rules (the expansion is pure over the pairs), but it needs: a new folder kind and listing, per-member provenance in `BlockEntry`/`sources` and in block-named errors, a family-aware appearance path on the client, a namespace-aware naming pattern, and probably family-level aliases. It most directly meets "add a wood with one line".
  - **C:** touches the audit's rejection, needs a file per `Placed`, merge rules, cycle checks, and conflicts with "one explicit final definition per name".
- **What the D05 experiment would concretely measure** (my reading of the audit applied to this code):
  1. **Equivalence.** Generate `{oak, spruce, birch} × {planks? slab, stairs}` (six types) into a test pack folder, and hand-write the same six. Compare `encode_preimage(&registry)` byte for byte, or `content_hash`, plus the `ContentReport` text minus `defined in`. Do not compare `BlockEntry` (positions and files differ by design). Also compare the resolved appearances (`ResolvedAppearances`/`TolerantAppearances`) for the six types, since the hash does not cover them.
  2. **Edit cost: shared change.** Change the stairs geometry (one box). Count files touched (hand: 3; generator: 1 input + 3 regenerated outputs) and check that `compare_reports` lists exactly three `shapes changed` risks.
  3. **Edit cost: single-member override.** Change one species only (for example birch slab's map colour or texture). Does the generator need an override mechanism, or is the file hand-edited and then overwritten at the next regeneration (drift)?
  4. **Rename safety.** Rename the pattern (`_slab` → `_half`). Check that the generator emits `aliases` and that `compare_reports` shows no unclaimed `TypeRemoved`. Without aliases, `assign_block_ids` on an existing table gives placeholders (`HowResolved`), visible in `WorldBlocks::resolutions`.
  5. **Removing a pack or species.** Remove one species. Check the placeholder behaviour and that what stood on it survives (the D05 row already done: test `a_missing_packs_block_still_holds_what_stands_on_it`, [docs/ROADMAP.md L126](docs/ROADMAP.md)).
  6. **Provenance.** Time and steps to find where a value comes from (in B: the file, plus a header comment naming the generator input).
  7. **Limits.** From the report: ids, preimage bytes per type, longest key, texture layers, extrapolated to 30 species × 4 shapes (the audit's thirty-species test).
  8. **Tooling friction.** Lines added to `test_support` lists, whether a `--check` mode is needed, CI time.
- **The decision rule written into the audit and ADR 0034:** move to a profile field (D) only "si la génération hors ligne freine les auteurs" ("if offline generation slows authors down"), and require an explicit choice when two profiles write the same property.

### Gaps
- There is no generator in the repository yet: no xtask subcommand, no `game_content` example. A `tools/terrain_textures/` Python generator exists for textures, but it is not a content-file generator. The owner's preference between an xtask command (std only, cannot validate through `game_content`) and a `game_content` example (can validate) is not recorded.
- How "slows authors down" would be quantified is not specified anywhere I found.
