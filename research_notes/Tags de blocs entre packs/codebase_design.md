# Block tags across packs: design fit in the Mossholm codebase

Scope: how block tags shared across packs would fit this repository (read-only reading of the code and docs at commit `5147a78` on branch `voxel/foundation`, 2026-12-20). Sources are repository files with line numbers; nothing was compiled or run. Paths are relative to the repository root `D:\Developpment\voxel-mmo`.

## Q1. The two ad hoc sets today: `requires_support(on: [...])` and `connects(group: ...)`

### Takeaway
Both are per-type facts carried by `BlockTypeDef` (`support_on: Vec<String>`, `connects: Option<String>`), hashed and sent as strings, resolved by the registry, and read by **shared, predicted** code (placement in `game_sim`, collision, aim, and both meshers). So whatever replaces them must reach the client through the snapshot and the content hash. `on` is limited to the declaring pack's own blocks, so no cross-pack support set is possible today. `connects` groups are undeclared free strings, so a typo makes a silent group of one. These are the two gaps tags would close.

### Cited Findings
**Declaration and parsing**
- `Component::RequiresSupport { side, area, on: Vec<String> }`: `on` holds "full names, each a block of the pack"; empty means any block offering the area. `Component::Connects { group: String }`: "any pack's: fences of two mods may share one". Both are per type, allowed only in the root list — [components.rs:87-99](crates/game_content/src/blocks/components.rs), `per_type` at [components.rs:240-247](crates/game_content/src/blocks/components.rs).
- `type_support_on` concatenates every `requires_support`'s `on`, then sorts and deduplicates it — [components.rs:324-338](crates/game_content/src/blocks/components.rs). `type_connects` keeps the root `connects` group — [components.rs:340-360](crates/game_content/src/blocks/components.rs). Both feed `BlockTypeDef` in `properties::block_type` — [properties.rs:181-190](crates/game_content/src/blocks/properties.rs).
- Validating a group only checks its syntax (`is_valid_name`, length ≤ `MAX_BLOCK_NAME_LEN`). Nothing checks that the namespace is a loaded pack or that the group is declared anywhere — [components.rs:458-466](crates/game_content/src/blocks/components.rs).

**Validation of `on`, including the snapshot bound**
- `validate` requires each `on` name to be a block **of the same pack** (`seen` is the pack's own block set): "`on` names `{name}`, which is no block of the pack". A name may not appear twice. All the pack's `on` lists together may name at most as many blocks as the pack has, "the snapshot's bound is one per id … what loads here always makes a snapshot clients accept" — [blocks.rs:207-254](crates/game_content/src/blocks.rs).
- `load_packs` runs `validate(manifest, &blocks)` **per pack** — [packs.rs:143-145](crates/game_content/src/blocks/packs.rs). Cross-pack `on` is therefore refused by construction.

**Registry storage and resolution (game_voxel)**
- `BlockTypeDef.connects: Option<String>` and `support_on: Vec<String>` (sorted, each once, each "must name a type of the registry") — [state.rs:48-54](crates/game_voxel/src/registry/state.rs).
- `TypeEntry::new` checks that the group is a valid name (`InvalidGroup`) and that `support_on` is sorted, unique and made of valid names (`InvalidSupportBlocks`). Every text is checked against `MAX_BLOCK_NAME_LEN` first, because a hostile snapshot's text must never reach an error message — [state.rs:194-225](crates/game_voxel/src/registry/state.rs).
- `TypeEntry.support_types: Vec<BlockType>` is "`support_on` resolved, sorted (filled once every type is known)" — [state.rs:170-172](crates/game_voxel/src/registry/state.rs). `BlockRegistry::typed` resolves each name through `type_index` and fails with `UnknownSupportBlock` — [registry.rs:409-423](crates/game_voxel/src/registry.rs).
- `stands_on(id, neighbour)` = the area is covered AND `may_stand_on`. `may_stand_on` uses `binary_search` over `support_types`. If the neighbour has no type (a placeholder or an unknown id), it counts as a member: "a block of a removed pack still holds what stands on it (the audit's D05)" — [registry.rs:602-629](crates/game_voxel/src/registry.rs).
- `connects_group(id)` returns `&str`. `connection_mask` compares group **strings** for each of the 4 horizontal neighbours: `connects_shapes(cell.first) && connects_group(cell.first) == Some(group)`, else a full face when `connects_full_faces`. An unknown cell never connects — [registry.rs:639-652, 757-786](crates/game_voxel/src/registry.rs).
- A mixed cell supports through its parts together. Each part offering support must satisfy `may_stand_on` — [cell.rs:204-221](crates/game_voxel/src/cell.rs).

**Hash and snapshot**
- The content hash encodes each type in this order: name, properties, default, then `connects` as an option (tag byte plus string), then `support_on` as a count plus names, then shape sets, corners, connections and the full-faces byte. Aliases are never hashed — [content_hash.rs:59-124](crates/game_content/src/content_hash.rs). `CONTENT_HASH_VERSION = 2` — [content_hash.rs:22](crates/game_content/src/content_hash.rs).
- The snapshot decoder reads `connects` as a 0/1 option (`BadOption` otherwise), then the `on` count. That count is bounded per type by `type_count`, and over all types by `on_left = count` (one per id), with `TooMany` "blocks types stand on" — [snapshot.rs:336, 373-391](crates/game_content/src/snapshot.rs). Lengths are checked by `Reader::len(what, max)` before any allocation — [snapshot.rs:692-699](crates/game_content/src/snapshot.rs). Texts over `MAX_BLOCK_NAME_LEN` are refused before they are copied — [snapshot.rs:671-684](crates/game_content/src/snapshot.rs).
- A connected type without a group is refused before its variants are allocated (`BadConnections`) — [snapshot.rs:439-443](crates/game_content/src/snapshot.rs).
- The snapshot payload **is** the hash preimage, zstd-compressed, capped by `MAX_SNAPSHOT_LEN` / `MAX_SNAPSHOT_COMPRESSED_LEN` (4 MiB each) — [game_content AGENTS.md:17](crates/game_content/AGENTS.md), [game_voxel AGENTS.md:15](crates/game_voxel/AGENTS.md).

**Readers (shared code, so the client needs the data)**
- Placement (`game_sim`, run identically by the client to predict and by the server to decide): `if !registry.stands_on_cell(state, neighbour) { return Err(EditError::NoSupport) }` — [resolve.rs:123-133](crates/game_sim/src/edit/resolve.rs). The neighbour obstruction check and the placed state read `variant_at` (corners/connections) — [resolve.rs:258, 289](crates/game_sim/src/edit/resolve.rs).
- Movement collision reads `variant_at` → `connection_mask` — [collision.rs:348](crates/game_sim/src/physics/collision.rs).
- Both meshers draw a connected block as the variant its neighbours choose, through `variant_at` over the padded sample — [mesher.rs:377-381](crates/game_voxel/src/mesher.rs).
- Support breaks are **server-only** and event-driven. `support_of` → `stands_on_cell`, queued per change, budgeted (`block_updates_per_tick`), never a sweep — [updates.rs:1-21, 306-317](crates/game_server/src/edit/updates.rs). Owed checks are rebuilt when a chunk loads (ADR 0038, `scan_supports`) — [supports.rs:118](crates/game_voxel/src/chunk/supports.rs).

**Shipped content**
- No shipped block uses `on:`. `oak_shelf` uses `requires_support(side: behind, area: ...)` without `on` — `content/mossholm_survival/blocks/oak_shelf.ron:13`.
- `connects` is used by `oak_planks_fence` (`mossholm_survival:wood`), `stone_wall` and `cobblestone_wall` (`mossholm_survival:stone`) — `content/mossholm_survival/blocks/*.ron`. These come from the family generator's `{group}` — `content/mossholm_survival/families/stone_and_wood.ron:16-43, 82, 96`.

**Stated intent in the ADRs**
- ADR 0034, B3-5a: "Named groups (a pack-extensible 'fertile soil') come with the tags ADR (G4) and will be written in the same place" — [ADR 0034:159](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md).
- ADR 0034's amendment on connected blocks: "with tags, the material classes become tags (`wood`, `stone`) that any pack's block may carry, and a group will be one of them … a block joins a class by its tag instead of repeating a name" — [ADR 0034:188-195](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md). `connects(group)` is visual only and never creates a server link — [ADR 0033:57](docs/adr/0033-block-states-and-components.md).
- ROADMAP D05 "Tags across packs": "Planned: G4's ADR (plants need 'soil' sets); also the material classes connected blocks join … a `connects` group becomes a tag then" — [ROADMAP.md:125](docs/ROADMAP.md). D04-1 defers tags to D05 — [ROADMAP.md:116](docs/ROADMAP.md).
- The grass report's decision 5, "Support predicate": explicit block-name lists now, tags (`#core:soil`) as "a new content concept" — [reports/Grass as plant blocks.md:75](reports/Grass%20as%20plant%20blocks.md).
- The owner's audit V3, D05 "Classification entre packs":
  - a central declaration of the name, plus explicit contributions from the packs that depend on it;
  - refuse unknown sets when they condition a mandatory rule;
  - compile after overrides and alias resolution;
  - an absent optional definition may give a diagnostic;
  - forbid recursive sets for the trial;
  - "tags describe membership; they do not automatically give a collision, a port role or a write permission";
  - "if a group serves only one definition and crosses no pack, keep the simple list".
  Source: [docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md:371-375](docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md); repeated at :593, table row :473.
- The connected-blocks report: Minecraft tag files merge additively, `replace: true` drops earlier entries, and `required: false` entries are ignored when absent. Luanti resolves `group:` entries in `connects_to` to sorted id sets once at load, on both server and client. Failures are silent (MC-171286, fences missing from a tag). "Several groups per type" means `Option<String>` becomes a list, and the hash, snapshot and report change ("needed when panes must join walls") — [reports/Blocs connectés barrières.md:34, 63](reports/Blocs%20connect%C3%A9s%20barri%C3%A8res.md).

### Inferences
- **Migrating `on`**: let `on` entries be either a block name or a tag reference (for example `"#mossholm_survival:soil"`; `#` is not valid in `is_valid_name`, so the two never collide). In each case:
  - The hot path can stay exactly as it is if the registry flattens tag references into `support_types` at build time ([registry.rs:409-423](crates/game_voxel/src/registry.rs) already resolves names "once every type is known"). `may_stand_on` keeps its `binary_search`, and the placeholder rule is unchanged because it lives in the consumer, not in the set.
  - **What must change** is the per-pack restriction at [blocks.rs:207-254](crates/game_content/src/blocks.rs). A tag reference is what makes cross-pack soil possible. Cross-pack plain names could be allowed under ADR 0011's hard-dependency rule.
- **Migrating `connects`**: `connects(group: "#ns:wood")` resolves to a tag index, and `connection_mask` compares `u16` indexes instead of `&str`. That is cheaper in the mesher and collision loops, where the comparison runs 4 times per connected block.
  - **The semantics must be chosen.** Today's rule is symmetric by construction: both sides name the same string. A membership rule ("the neighbour is in my tag") can be asymmetric. If A's tag contains B but B's tag does not contain A, A draws an arm toward B and B draws none, leaving a half-block gap in both the mesh and the collision.
  - Two rules stay symmetric: "the neighbour is a connected block whose group is the same tag" (the tag is then a validated, declared name, and membership is only checked as "the block must itself be a member of its group tag"), or "each is a member of the other's group tag".
- **The client needs tag membership only where shared code reads it**:
  - support `on`: placement prediction ([resolve.rs:130](crates/game_sim/src/edit/resolve.rs));
  - connection groups: collision, aim, mesh, placement obstruction.
  - Support **breaks** are server-only ([updates.rs](crates/game_server/src/edit/updates.rs)), so they add no client need beyond what placement already needs.
  - Server-only consumers (G4 worldgen vegetation `on`, later loot, recipes, tool groups, scripts) do not need to be sent.
  - ADR 0033's "scope" split (exhaustive `match`: `Trait` / `Shared` / `Server`, [components.rs:206-211](crates/game_content/src/blocks/components.rs)) suggests the same split for tags: only the memberships referenced by shared components enter the snapshot and the hash.
- **Two representations for the snapshot**:
  - **(A) Send resolved sets**: per type, the flattened type indexes. This breaks the decoder's current "one per id over all types" bound, because 100 plants on a 50-member soil tag make 5,000 entries. A deduplicated table of type sets is still unbounded in the worst case.
  - **(B) Send a tag table** (tag name → sorted member type indexes) plus references from types. The per-type `on` bound ([snapshot.rs:381-387](crates/game_content/src/snapshot.rs)) stays valid, because a tag reference costs one entry whatever the tag's size. The tag table needs its own caps (see Q5).
  - ADR 0033 says "the content hash covers the compiled shared columns, not the component lists: renaming a component … changes no client byte" ([ADR 0033:44](docs/adr/0033-block-states-and-components.md)). By analogy, tag **names** need not be hashed: hashing indexes would make a tag rename invisible to clients. Today, though, group names *are* hashed as strings ([content_hash.rs:84-90](crates/game_content/src/content_hash.rs)), so this is a decision to make, not a given.
- **The audit's own test** ("if a group serves only one definition and crosses no pack, keep the simple list") argues for keeping plain names in `on` beside tag references, rather than replacing the list.

### Gaps
- No shipped `on:` list exists, so no real content measures what the migration would cost; only the tests use `on`.
- `game_client` was not read in depth. I did not verify every client call site of `variant_at` / `stands_on` beyond `game_sim` and `game_voxel::mesher`. Placement prediction in `game_sim` is confirmed shared.
- Whether `connects` should allow several groups per type (panes joining walls) is open in the connected-blocks report; no decision was found.

## Q2. Where tag files would load, and how ADR 0011's order and namespaces apply

### Takeaway
Tags belong in the pure multi-pack loader `game_content::load_packs`, which already orders packs topologically with ties broken by id and validates per pack. Tags are the first **cross-pack** content, so they need a resolution pass after every pack's blocks are known, in `build_registry` or `BlockRegistry::typed`, not in the per-block `block_type()`. ADR 0011 promises "merge by default, explicit `replace: true`". Under a topological order with id tie-breaks, the effect of `replace` on an *independent* pack's entries depends on alphabetical pack ids. That is the main semantic hazard to settle in the ADR.

### Cited Findings
- ADR 0011:
  - "a pack only registers `own_id:*` names";
  - an override of another pack's name requires a hard dependency, replaces the whole definition, and the last in load order wins;
  - "Mergeable collections (tags, tool groups), when they exist, will merge by default, with an explicit `replace: true` to replace";
  - load order is topological over dependencies, "ties broken by pack id (lexicographic order), as in Factorio".
  Source: [ADR 0011:41-44](docs/adr/0011-packs-and-manifest.md).
- The ADR 0011 amendment: one file per definition, `content/<pack>/<kind>/<stem>.ron`, id = `<pack id>:<stem>`. A subfolder or a bad file name is a load error, dotfiles are ignored, and binaries sort the listing — [ADR 0011:48-53](docs/adr/0011-packs-and-manifest.md).
- `load_packs`:
  - parses manifests and computes `load_order` (all errors at once: duplicate, engine pack absent, no dependency on the engine pack, a dependency absent or out of range, a cycle);
  - then, per pack in order, `parse_block_files` + `validate`;
  - then `build_registry` over all packs.
  It implements no override and no optional dependency: "two packs never define one name". Source: [packs.rs:1-9, 116-166, 178-243](crates/game_content/src/blocks/packs.rs).
- `PackSource { dir, manifest, block_files }` is the only per-pack input, so a `tag_files` field would be new — [packs.rs:21-26](crates/game_content/src/blocks/packs.rs).
- `build_registry` puts air first, then each pack's blocks sorted by name in load order — [blocks.rs:314-358](crates/game_content/src/blocks.rs).
- `pack_set(manifests, game)`: a world loads the engine pack, its game pack and their transitive dependencies, "never the content folder's other packs" — [packs.rs:87-109](crates/game_content/src/blocks/packs.rs).
- `game_content` does no I/O. A folder arrives as sorted `(relative path, contents)` pairs following the `folder_listing` rule — [game_content AGENTS.md:5-6](crates/game_content/AGENTS.md).
- Test support lists each shipped file by hand (`GAME_BLOCK_FILES`, `GAME_FAMILY_FILES`, …), with a drift test against the folder — [game_content AGENTS.md:19](crates/game_content/AGENTS.md).
- The audit: "a central declaration of the name, plus explicit contributions from the packs that depend on it" — [MOSSHOLM_AUDIT_CONCEPTION_V3.md:373](docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md).
- The ADR 0034 amendment speaks of tags "that any pack's block may carry" — [ADR 0034:193-195](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md). The components report classifies tags as a per-type **field**, not a component ("Map colour, tags and aliases are fields") — [reports/Composants de blocs modulaires.md:32](reports/Composants%20de%20blocs%20modulaires.md).

### Inferences
- **Declaration.** `content/<pack>/tags/blocks/<stem>.ron` declares the tag `<pack>:<stem>`. This mirrors the path-derived id rule and keeps "a pack only registers its own names".
- **Membership has two natural spellings**, and they compose:
  - **Block-side**: a top-level field `tags: ["mossholm_survival:wood"]` in a block's own file. This is Luanti groups / Bedrock tags style, and fits "any pack's block may carry". A pack only ever writes its **own** blocks, so namespaces are respected, and an override (whole-definition replacement, ADR 0011) naturally replaces the overridden block's memberships.
  - **Tag-side**: an entry list inside a tag file, Minecraft style. It is needed only for a compatibility pack that puts pack A's block into pack B's tag. A foreign tag cannot be a file at `tags/blocks/<stem>.ron` of another namespace without breaking the path-derived id rule. That needs either a nested `tags/blocks/<ns>/<stem>.ron`, which conflicts with the "subfolder is an error" rule as written for `blocks/`, or an explicit `extends: "ns:name"` field.
- **Dependency rule.** Contributing to `Q:t` (block-side or tag-side) should require a hard dependency on `Q`, as overrides do, and as the audit's "packs that depend on it" says. That guarantees the tag is declared before contributions load, and gives `replace` a defined order relative to the owner.
- **Merge.** Union of entries is commutative, so the load order does not matter for additive entries.
- **The `replace` hazard.** Packs R (replacer) and C (contributor) both depend on Q but not on each other, so their relative order is decided by pack id. Under Minecraft semantics ("replace drops entries from lower-priority packs"), C's entries survive if `C > R` alphabetically and vanish if `C < R`. Renaming a mod would change gameplay. Safer options:
  - (a) `replace` removes only the entries of packs R depends on, transitively;
  - (b) `replace` is refused unless R depends on every other contributor;
  - (c) offer explicit exclusions (`remove: [...]`, Hytale block sets distinguish inclusion and exclusion, cited by the audit at :377) and defer `replace`.
  ADR 0011's own "No patches at first" stance supports deferring.
- **Resolution timing.** Tag references must resolve once every pack's blocks are known. `properties::block_type` builds each `BlockTypeDef` in isolation ([properties.rs:181-190](crates/game_content/src/blocks/properties.rs)), so it can only carry *references*. Resolution belongs in `build_registry` or in `BlockRegistry::typed`, which is the pattern used for `support_on` names ([registry.rs:409-423](crates/game_voxel/src/registry.rs)).
- **Wiring outside the pure loader.** Every loader that reads `blocks/` would read `tags/` too: server start-up, `examples/support/pack_files.rs` for `content-report`/`families`, and the client only for local tools, since in networked play the client takes the snapshot (ADR 0012). Test support would gain a `GAME_TAG_FILES` list plus its drift test.

### Gaps
- Overrides and optional dependencies are not implemented ([packs.rs:7-9](crates/game_content/src/blocks/packs.rs)), so how `replace` interacts with an overridden block's memberships cannot be checked against code yet.
- No document decides between block-side and tag-side membership. The audit and ADR 0034 point in different directions (central declaration plus contributions, versus "a block may carry").

## Q3. Resolution: by type or by state; bitset or sorted list; interaction with the world registry, placeholders and aliases

### Takeaway
Resolve **by block type**: both existing sets are per type, the type numbering is the same in the content registry and every world registry, and per-state behaviour already has permutations. Store a sorted `Vec<BlockType>` per tag, or flatten into each consumer's resolved set (`support_types`, a `u16` group index), matching today's `binary_search`. Removed blocks need no tag logic, because world placeholders are untyped rows and the "placeholder counts as a member" rule lives in the consumers. The real hazard is that `assign_block_ids` rebuilds the world registry from `content.type_defs()`: tag data kept outside `BlockTypeDef` would be silently dropped unless it is carried through.

### Cited Findings
- `assign_block_ids(content, table)` rebuilds the world registry with `BlockRegistry::with_states(defs, types, rows)`, where `types = content.type_defs()` — [ids.rs:105-125, 211](crates/game_content/src/blocks/ids.rs). Removed names become `placeholder(name)` rows with `BlockFlags::UNKNOWN_BLOCK` and no type — [ids.rs:136-164, 316-322](crates/game_content/src/blocks/ids.rs). Types are "air first then blocks by name", in content order — [game_content AGENTS.md:7](crates/game_content/AGENTS.md).
- `TypeEntry` → `BlockTypeDef` copies `connects` and `support_on` back out (`type_defs`) — [state.rs:340-353](crates/game_voxel/src/registry/state.rs), [registry.rs:955](crates/game_voxel/src/registry.rs). `without_aliases` exists for the snapshot comparison — [registry.rs:944](crates/game_voxel/src/registry.rs).
- `may_stand_on`: `block_type(neighbour).is_none_or(|other| support_types.binary_search(&other).is_ok())`. A placeholder or an unknown id is a member of every `on` set — [registry.rs:618-629](crates/game_voxel/src/registry.rs). For connections, "a placeholder of a removed pack offers full faces (the audit's D05), so arms stay toward it" — [ADR 0034:185-187](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md).
- Block aliases (`aliases: ["mossholm:old_furnace"]`) resolve world rows; they are never sent nor hashed — [game_content AGENTS.md:7](crates/game_content/AGENTS.md), [content_hash.rs:6-7](crates/game_content/src/content_hash.rs). `BlockRegistry::resolve_name` resolves a name through the world registry — [registry.rs:533](crates/game_voxel/src/registry.rs).
- ADR 0037: missing content is detected at open, and after consent and a verified backup its cells become air; ids are never reused — [ADR 0037:40-95](docs/adr/0037-missing-content-removed-after-a-verified-backup.md). ADR 0038: "A block that no longer stands after a content change (a pack narrowing its support rule …) … falls then, through the normal break path" at its chunk's next load — [ADR 0034:231-236](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md).
- Every state of a type shares its type's `support_on`/`connects`. Per-state variation goes through permutations, but these components are root-list only — [components.rs:240-247, 451-456](crates/game_content/src/blocks/components.rs).
- The registry's per-id data are `Vec`s indexed by id, and types are indexed by `BlockType` (u16); the indexes are `BTreeMap`s — [registry.rs:166-181](crates/game_voxel/src/registry.rs).
- The audit: "compile the result after overrides and alias resolution" — [MOSSHOLM_AUDIT_CONCEPTION_V3.md:373](docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md).

### Inferences
- **By type, not by state.** A state-level tag would multiply entries by up to 64 (`MAX_STATES_PER_BLOCK`) and would be meaningless for both current consumers, which are per type. `BlockType` numbers are identical in the content registry and a world registry: `types` is passed through unchanged. That makes tag membership independent of a world's id history, so the same tag table is valid for every world opened with the same content. An alias row maps through `state_of` to its type, so it inherits membership for free.
- **Storage choices**:
  - (i) one sorted `Vec<BlockType>` per tag, membership by `binary_search` (O(log m), the same as today's `support_types`);
  - (ii) one bitset per tag over types (O(1); 8 KiB per tag at the 65,536-type ceiling, a few bytes at today's scale);
  - (iii) flatten into each consumer at build time: `support_types` is the union of the named types and the members of the referenced tags, and the connection group becomes a `u16` tag index.
  (iii) changes no hot path, and the tag table then only serves the report and the snapshot.
- **Placeholders.** A world that lost pack B, whose blocks were in `a:soil`, still holds B's cells as untyped placeholders. Those count as members through the existing consumer rule, so nothing falls until an ADR 0037 removal turns them to air. Then ADR 0038's load-time checks make the plants on them fall. This is consistent with the current `on` behaviour, and tags need no placeholder logic of their own.
- **A tag naming a block absent from the loaded content** is a content-level question, not a world-level one, because world registries take types from the content:
  - a *required* entry (the default) is a load error naming `file:line`;
  - an optional entry (`required: false`, Minecraft style, cited in the connected-blocks report) is skipped and listed in the content report.
  - Entries should resolve through block `aliases` before failing, so that a rename in pack A does not break pack B's tag (the audit's "after alias resolution").
- **Pitfall to test.** If the tag table lives in `BlockRegistry` outside `BlockTypeDef`, then `type_defs()`, `assign_block_ids`, `with_states`, `without_aliases` and the snapshot decoder must all carry it. Otherwise the content registry has tags, the server's world registry has none, and placement rules silently relax. Putting the resolved references inside `BlockTypeDef` (as `support_on` is today) avoids that class of bug.
- **A tag narrowing destroys player content without consent.** Example: a compatibility pack that put `a:gravel` into `a:soil` leaves. Plants on gravel fall at the next chunk load (ADR 0038). This is *not* "missing content", so ADR 0037's backup-and-consent path does not apply.

### Gaps
- Whether ADR 0038's rebuild treats a narrowed `on` set exactly like a narrowed area could not be confirmed by tests. The ADR text says "a pack narrowing its support rule", and `scan_supports` calls `stands_on_cell`, which includes `may_stand_on` ([supports.rs:118](crates/game_voxel/src/chunk/supports.rs)), so it appears to.
- No decision exists on whether a tag-narrowing content change should warn at world open, as `world-check` does for missing content.

## Q4. Content report, `cargo xtask content-report`, and the families generator

### Takeaway
The report already prints `on:` and `connects:` per type and attributes every preimage byte. A tag section must join that attribution, and the comparison must treat lost membership as a risk. Today the comparison ignores `support_on` changes entirely, an existing blind spot that tags would widen. The families generator's `{group}` substitution maps directly onto tags: a material's `group` becomes a material tag that members inherit only when their shape asks for it.

### Cited Findings
- `TypeReport` has `support: String` (the needs), `support_on: Vec<String>` and `connects: Option<String>`. The text prints `  on: …` and `  connects: …` — [report.rs:107-112, 411-416](crates/game_content/src/report.rs). `REPORT_FORMAT = 3`; older files are refused as `ReportError::Format` — [report.rs:43, 357-361](crates/game_content/src/report.rs).
- Preimage size attribution counts `connects` (option byte plus string) and `support_on` (varint plus strings) per type — [report.rs:628-644](crates/game_content/src/report.rs). `every_preimage_byte_is_attributed` checks the sum against `encode_preimage(..).len()` — [game_content AGENTS.md:18](crates/game_content/AGENTS.md).
- `compare_reports` emits `SupportChanged` when the **need** string changes and `ConnectsChanged` when the group changes. **There is no change for `support_on`**: [compare.rs:361-373](crates/game_content/src/report/compare.rs) compares only `support` and `connects`. `ConnectsChanged` is not a risk; `SupportChanged` and `ShapesChanged` are risks — [compare.rs:104-128](crates/game_content/src/report/compare.rs).
- Provenance: `ContentReport::of_packs` prints the packs in load order and "defined in `<pack>/blocks/<name>.ron`" per type. Sources stay out of the registry and the hash — [game_content AGENTS.md:18](crates/game_content/AGENTS.md).
- Families:
  - a material may carry `group: Option<String>` (`ns:name`), substituted for `{group}` in its members' components (`MissingGroup` if a shape writes `{group}` and the material has none; `InvalidGroup` if the group is not `namespace:name`) — [families.rs:52-55, 116-119, 197-235, 261-265, 358-359](crates/game_content/src/families.rs);
  - the loader never reads a family; generated files are ordinary pack files — [game_content AGENTS.md:9](crates/game_content/AGENTS.md);
  - the families report lists "What propagates from material to shape: colour only, or also support, sounds, future tags" and recommends an "explicit per-shape list of what propagates from material" — [reports/Familles de blocs générées.md:143, 163](reports/Familles%20de%20blocs%20g%C3%A9n%C3%A9r%C3%A9es.md).

### Inferences
- **Report additions**:
  - a `tags:` section: each tag with its declaring file, members (sorted type names), contributor pack per entry, entries skipped as optional, entries removed by `replace`/`remove` and by whom, the types that reference it (`on`/`connects`), and a warning for an empty tag that a shared rule references;
  - per type, a `tags:` line (its memberships);
  - the preimage attribution extended to the tag table;
  - `REPORT_FORMAT` bumped to 4.
- **Comparison additions**:
  - a `TagMembershipChanged { tag, added, removed }` change, a risk when members are removed from a tag that any `requires_support` references (stored blocks may fall at the next load, ADR 0038), a note otherwise;
  - a `SupportOnChanged` for the existing blind spot.
  - This is the only place a server owner would see "your plants on gravel will fall" before opening the world.
- **Families**: `group: "mossholm_survival:wood"` becomes a material-level `tags: [...]` list. A shape opts in (for example a `propagate: [tags]` flag, or writing `{tags}`) so that a slab of dirt does not silently become `soil`. `connects(group: "{group}")` becomes `connects(group: "#{group}")`, or the fence/wall shape references the class tag. The generator stays offline and pure; generated files remain ordinary.

### Gaps
- Whether `ConnectsChanged` should become a risk once collision depends on tag membership was not determined. Connections are "visual only" in the server-link sense (ADR 0033:57) but do change predicted collision shapes.

## Q5. Snapshot and hash cost, decoder caps, versioning

### Takeaway
The safe shape is a tag table in the preimage (names, or only indexes, plus sorted member type indexes), with types referencing tags by index. It needs a total-membership cap enforced both by the decoder (before allocating) and by the loader (so a server never builds what its clients refuse, the existing `on_left` pattern). Any layout change bumps `CONTENT_HASH_VERSION`, changes the pinned preimage golden, and trips `cargo xtask protocol-check`, so it needs a `PROTOCOL_VERSION` entry, or the current practice of folding it into the unreleased v14.

### Cited Findings
- The preimage layout is pinned by `snapshot::tests::the_preimage_layout_is_pinned`. `content_hash.rs`, `snapshot.rs` and `game_voxel`'s `registry.rs` are watched by `cargo xtask protocol-check`: "a layout change is a protocol bump" — [game_content AGENTS.md:16-17](crates/game_content/AGENTS.md), [PROTOCOL_CHANGELOG.md:62](crates/game_protocol/PROTOCOL_CHANGELOG.md).
- "Any change to what is hashed bumps `CONTENT_HASH_VERSION`" — [game_content AGENTS.md:16](crates/game_content/AGENTS.md). Yet `CONTENT_HASH_VERSION` is still `2` ([content_hash.rs:22](crates/game_content/src/content_hash.rs)), although B3-5a (`on`, needs), B3-6a (corners) and C2 (connections) all changed the layout. The changelog records those as "folded into this unreleased version" of v14 — [PROTOCOL_CHANGELOG.md:8-12](crates/game_protocol/PROTOCOL_CHANGELOG.md). `PROTOCOL_VERSION = 14` — [game_protocol/src/lib.rs:47](crates/game_protocol/src/lib.rs).
- The decoder's bounds pattern: every list length is checked by `Reader::len(what, max)` before `Vec::with_capacity`; running totals use `checked_sub` (`values_left`, `sets_left`, `on_left`, `corners_left`, `connections_left`); texts are capped at `MAX_BLOCK_NAME_LEN` before they are copied; `#![warn(clippy::indexing_slicing)]`; proptest `arbitrary_bytes_never_panic` — [snapshot.rs:316-474, 660-699](crates/game_content/src/snapshot.rs), [game_content AGENTS.md:17](crates/game_content/AGENTS.md). The shape-table bound review: "a bound per type alone let 64 sets per type through, about 1.3 GB from a 4 MiB preimage" — [snapshot.rs:332-335](crates/game_content/src/snapshot.rs).
- Loader mirror: "what loads here always makes a snapshot clients accept" — [blocks.rs:207-210](crates/game_content/src/blocks.rs).
- ADR 0012: snapshot caps are checked before any allocation; the client recomputes the hash and compares it with the announcement before use or caching; a mismatch is a typed refusal — [ADR 0012:36-37](docs/adr/0012-content-synchronisation.md).

### Inferences
- **Cap design**:
  - Tag count ≤ ids (or a constant such as `MAX_TAGS`).
  - Members per tag ≤ `type_count`.
  - Total memberships over all tags ≤ a fixed multiple of the ids, or a constant such as `MAX_TAG_MEMBERS`. Without a total, 65,536 tags × 65,536 types is 4.3 G entries.
  - Alternatively, a byte-derived bound: every varint costs at least 1 byte, so a length is at most the bytes left. That caps memberships near 4 M (≈8 MiB as `u16`) from a 4 MiB preimage. It is a new pattern in this decoder, which so far uses semantic bounds.
  - Per-type tag references (`on` tags, the `connects` tag index) stay within the existing per-type bounds. Indexes must be checked `< tag_count` (a `BadTagRef` analogous to `BadShapeRef`).
  - The same caps must be enforced at load, with an error naming the file, mirroring [blocks.rs:237-252](crates/game_content/src/blocks.rs).
- **Hash content.** Hash the resolved memberships (sorted type indexes per tag, in tag order), never declaration order or provenance. Whether tag *names* are hashed is a choice: hashing them lets the client report show names, while hashing only indexes follows ADR 0033's "compiled shared columns" principle. If only shared-consumer tags are sent (Q1), a server-only tag edit changes no client byte and does not invalidate client caches.
- **Cost.** The sizes are rough and unmeasured: tag names are tens of bytes each, and members cost 1-3 bytes as varint type indexes. Even hundreds of tags stay in the KiB range, far below the 4 MiB cap. The measurement to run is `cargo xtask content-report` on a pack with tags (the report already prints the preimage size against `MAX_SNAPSHOT_LEN`).
- **Versioning.** Bump `CONTENT_HASH_VERSION` (2 → 3), because cached client preimages are decoded under the version byte and an old cache must not be misread. Update the preimage golden for human review. Add a `PROTOCOL_CHANGELOG.md` entry (a new version, or folded into the unreleased v14 per the current practice). Add decoder tests for each new bound.

### Gaps
- The project's actual rule for when `CONTENT_HASH_VERSION` moves is ambiguous: the AGENTS rule says every change, while the code shows 2 across several v14 layout changes. I could not find the decision explaining this; it may be a "pre-release, folded" convention or an oversight.

## Q6. Engine/game boundary (ADR 0039, `cargo xtask engine-names`)

### Takeaway
The engine should know no tag by name. Every mechanic reads its set from a component or setting written in a pack (`requires_support(on: ["#…:soil"])`, `connects(group: "#…:wood")`, a worldgen `on`), so tags fit ADR 0039 with no exception. `engine-names` would already flag any `mossholm:<tag>` or `mossholm_survival` literal in engine code, so an engine-named tag would need an explicit change to the check.

### Cited Findings
- ADR 0039: "The engine names only built-ins … A mechanic that needs a block reads it from the pack (a component, a group, a world generation setting)", and "Called into question if a real engine mechanic cannot be expressed without naming a game block: then the pack schema lacks a component or a setting, which is added instead of an exception" — [ADR 0039:38, 58](docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md).
- `engine-names` flags any string literal containing a game pack id (`GAME_PACKS = ["mossholm_survival"]`) or `mossholm:<name>` where `<name>` is not in `BUILT_IN_BLOCKS = ["air"]`. Test code and `xtask` are exempt — [engine_names.rs:1-29, 178-201](crates/xtask/src/engine_names.rs). The reserved `mossholm.` prefix (dot) is for capabilities and reply keys — [ADR 0039:36](docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md).
- Precedent for a data-chosen default: the default game pack comes from data (`game: true` in the manifest), "never from a code literal" — [ADR 0039:90](docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md).

### Inferences
- **Classic engine-known tags** (Minecraft hard-codes `#minecraft:logs`, `#minecraft:leaves`, `#mineable/pickaxe`, `#climbable`, `#replaceable`) each map here to a component on the consumer, or to a pack setting that names a tag:
  - `replaceable` is already a component;
  - climbing, mining tool groups (I1, "tool groups" in ADR 0011:44), leaf decay and tree felling would be components like `climbable`, or `mineable(by: "#pack:pickaxe")`, or pack settings.
  So the engine never needs a tag literal.
- **The one real risk** is a default fallback, such as "if `on` is empty, use `#mossholm:soil`". That would need `mossholm:soil` in the engine pack and in `BUILT_IN_BLOCKS` (or a new `BUILT_IN_TAGS`). Following the game-pack precedent, a pack manifest or setting should name such a default instead.
- **A blind spot in the check**: a literal naming a *third-party* namespace (`"somemod:soil"`) is not flagged, because only `mossholm:` and the listed game packs are. That is acceptable, since engine code has no reason to name mods, but it is not enforced.

### Gaps
- Whether any planned engine mechanic (fluids under ADR 0017, light under B4, mining under I1) intends to key off a named set was not checked in those ADRs' texts.

## Q7. Determinism and ADR 0029 lookup cost

### Takeaway
Tags fit determinism and the cost model if they are resolved once at load into sorted `Vec`s or `BTreeMap`-built tables indexed by `BlockType`, and read only on events (edits, queued support checks, mesh builds, collision), never swept.

### Cited Findings
- `game_sim` forbids std `HashMap`/`HashSet`, wall clocks and transcendental floats — [game_sim AGENTS.md:6](crates/game_sim/AGENTS.md). Content uses `BTreeMap`/`BTreeSet` indexes in deterministic order ("never the order of a `HashMap`") — [game_content AGENTS.md:7, 14](crates/game_content/AGENTS.md). Hashing is "built from the registry's lists, never from a `HashMap`" — [content_hash.rs:5-6](crates/game_content/src/content_hash.rs).
- ADR 0029 / INV-30: no periodic sweep over loaded blocks; block updates are triggered by events — [ADR 0029:47-49](docs/adr/0029-realistic-survival-sandbox-on-large-servers.md). Support checks are queued per change and budgeted (`block_updates_per_tick`, default 256, ceiling 4,096; queue ≤ 65,536) — [updates.rs:1-21](crates/game_server/src/edit/updates.rs), [game_server AGENTS.md:56](crates/game_server/AGENTS.md).
- Today's membership tests: `binary_search` over `support_types` ([registry.rs:625-628](crates/game_voxel/src/registry.rs)); a string equality per neighbour in `connection_mask` ([registry.rs:776-778](crates/game_voxel/src/registry.rs)); `scan_supports` at chunk load, one need lookup per palette entry ([game_voxel AGENTS.md:10](crates/game_voxel/AGENTS.md)).

### Inferences
- Tag resolution at load costs O(E log E) over entries, done once per process; the registry is immutable for the process's life (ADR 0012).
- Runtime membership is O(log m), or O(1) with a bitset or a flattened group index. Connection masks get cheaper than today's string compare.
- Iterating a tag's members must never become a hidden sweep. For example, "every block in `#soil` grows grass" would violate ADR 0029 if run over loaded cells. Tags answer "is X in T" for an event at hand, never "find all T in the world".
- Determinism holds as long as tag tables are built from sorted lists and resolution never depends on file discovery order. Folders are already sorted by the callers.

### Gaps
- No benchmark covers `connection_mask` in the mesher, so the string-to-index gain is unmeasured. The greedy mesher bench (`benches/greedy.rs`) could take a fence fixture.

## Q8. Failure modes and the tests they need

### Takeaway
Most failure modes map onto patterns the crate already tests: collected positioned errors, decoder bounds with proptests, `shipped_*` loads, content/world registry equality. The two new risk classes are cross-pack ordering (`replace`) and silent world damage from a narrowed tag.

### Cited Findings
- Existing test patterns:
  - `load_order` errors collected at once (cycle, missing dependency, version) — [packs.rs:174-243](crates/game_content/src/blocks/packs.rs);
  - a proptest that the order does not depend on discovery order — [ADR 0011:67](docs/adr/0011-packs-and-manifest.md);
  - decoder tests per bound, a flipped bit, trailing bytes, `arbitrary_bytes_never_panic` — [game_content AGENTS.md:17](crates/game_content/AGENTS.md);
  - `a_connected_block_joins_its_group_and_full_faces` over the 16 neighbourhoods, groups, full faces, slabs, unknown cells and placeholders — [game_voxel AGENTS.md:16](crates/game_voxel/AGENTS.md);
  - "witness T4: a fence group between two packs (visual connection only)" — [ADR 0034:122](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md);
  - the audit's comparison test "three explicit supports vs a common tag with two independent packs" — [MOSSHOLM_AUDIT_CONCEPTION_V3.md:375](docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md);
  - MC-171286: fences shipped without the right tag and did not connect — [reports/Blocs connectés barrières.md:34](reports/Blocs%20connect%C3%A9s%20barri%C3%A8res.md).

### Inferences
Failure modes and the tests they suggest (inferred, not existing):
1. **A cycle between tags** (if nested tags are ever allowed): a load error listing the cycle, all cycles collected. With flat tags (the audit's trial rule) this is impossible, so test instead that a `#` entry inside a tag file is refused.
2. **A tag naming a missing block**: a required entry is an error at `file:line` naming the tag and the block; an optional entry is skipped and listed in the report; an entry naming an alias resolves to its block.
3. **A reference to an undeclared tag** (the typo case, today's silent `connects` group): an error naming the file, for `on`, `connects` and family output.
4. **`replace` wiping another pack's entries**: a test with two independent packs whose ids sort on either side of the replacer. The result must not depend on the alphabetical order, or the rule refuses the replace. A proptest over pack-id permutations giving the same resolved table.
5. **Empty tags**: a tag referenced by `requires_support` with no members is either an error or a report warning. Test that a plant whose `on` resolves empty and has no names can never be placed, rather than becoming placeable anywhere (an empty `support_types` today means "any block", [registry.rs:625](crates/game_voxel/src/registry.rs)). **This is a semantic trap**: flattening an empty tag into an empty `support_types` would *widen* the rule to everything. Keep "declared but empty" distinct from "no `on`".
6. **A world opened after a pack left**: its blocks become placeholders, and dependents stay standing (`may_stand_on` placeholder rule). After an ADR 0037 removal they fall at the next load (ADR 0038). If only a tag contributor left, the plants fall with no consent prompt. Needs a server test, plus a `compare_reports` risk test.
7. **Client and server disagree**:
   - a snapshot round trip preserving every membership and group index (`registry rebuilt == registry.without_aliases()`, the existing comparison);
   - the content hash changing when one membership changes;
   - `assign_block_ids` keeping tags in the world registry (the pitfall in Q3);
   - a client+server test where a fence of pack A and a fence of pack B share a tag and the client mesh and collision equal the server's.
8. **A hostile snapshot**: tag count, members per tag, total memberships and a tag index past the end, each refused with a typed error before allocation; proptest of arbitrary bytes.
9. **An asymmetric connection** (if a membership-based rule is chosen): a test that A joins B if and only if B joins A for every pair of connected types in the shipped pack, and in a proptest over random tag assignments.
10. **Loader and decoder bounds drift**: a pack at exactly the loader's cap builds a snapshot that `verify_snapshot` accepts (the `fences_go_through_the_snapshot_and_many_fit_its_bound` pattern).

### Gaps
- `game_server` world-open tests and the client+server in-process harness were not read in detail, so I cannot say which existing harness test is the best host for items 6 and 7.
- No repository document estimates how many tags or memberships real content (G4 plants, I1 mining, families) would need.
