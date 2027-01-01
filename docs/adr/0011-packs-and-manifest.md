---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Modular content and voxel mods.md`)
---

# ADR-0011: Packs with a `pack.ron` manifest, topological order with ties broken by id, enforced namespace

> Direction approved by the owner on 2026-12-07. Accepted on 2026-12-23.

## Context and problem statement

ADR 0009 groups content into packs, the base game being the `core` pack. For a mod author, the shape of a pack, how its dependencies are declared, the load order and the override rules form a **public contract**: once mods are written, changing it breaks them. The load order also determines the order in which new ids are assigned, so it must be deterministic.

## Decision drivers

- Determinism: same set of packs ⇒ same order ⇒ same new ids ⇒ same hash.
- Clear and complete errors for the mod author (all errors at once).
- No silent conflicts between two packs.
- The minimum set of fields that covers what Luanti, Minecraft, Factorio, Fabric and Vintage Story do.

## Considered options

1. **Minimal RON manifest, topological sort with ties broken by id, enforced namespace, whole-definition override with a hard dependency.**
2. Load order chosen by the administrator (ordered list in the configuration).
3. Overrides through structured patches (RFC 6902, Vintage Story style).

## Decision

Chosen option: **1**.

- **Shape of a pack**: a `content/<id>/` folder containing `pack.ron` and definition files (`blocks.ron`, *amended 2026-12-08: one file per definition, `blocks/<name>.ron`, see the end of this section*, later `items.ron`, `recipes.ron`, and `scripts/` for the server code of ADR 0013). The `core` pack has exactly the same shape.
- **`pack.ron` manifest** (`#[serde(deny_unknown_fields)]`):
  - `id`: `[a-z][a-z0-9_]*`, also serves as the namespace (`id:thing`); `core` is reserved for the base game;
  - `version`: semver;
  - `name`: display name;
  - `depends`: hard dependencies, pack id → semver range (`BTreeMap`, deterministic order);
  - `optional_depends`: same shape; an absence gives a warning, a presence adds an ordering constraint;
  - `api_version`: version of the scripts' host API (the WIT package of ADR 0013), distinct from `PROTOCOL_VERSION`; mandatory only if the pack contains scripts (*amended 2026-12-23: in every pack, and checked, see the end of this section*).
- **Load order**: topological sort over the dependencies (hard ones and present optional ones), **ties broken by pack id** (lexicographic order), as in Factorio. The order in which folders are discovered has no influence. A cycle, a missing hard dependency or an out-of-range version stops the server with **the complete list** of errors.
- **Namespace enforced by the loader**: a pack only registers `own_id:*` names.
- **Override**: a pack may redefine a name from another pack **only if it declares a hard dependency** on that pack. The override replaces the **whole definition**; the last pack in load order wins. The world id does not change (it is tied to the name, ADR 0009).
- **No patches** at first. Mergeable collections (tags, tool groups), when they exist, will merge by default, with an explicit `replace: true` to replace. *Amended 2026-12-20 by ADR 0040: tags merge as a union with no `replace` (see the amendment at the end of this section).*
- **Ruled out**: a `side` / client-required field (the client never loads a pack: it receives the server's snapshot, ADR 0012) and a per-pack network version (the content hash detects any difference).
- The set of loaded packs (id, version, hash) is recorded in `world_packs` (ADR 0009); a pack added or removed since the last startup is logged.

**Amendment (2026-12-08, step B0 of `reports/Block system.md`, status Accepted): one file per definition.**

- Definitions live **one per file** in a folder per kind: `content/<pack>/blocks/<stem>.ron` (later `items/`, `recipes/`, `biomes/`…), replacing the single `blocks.ron` list. Sources: Minecraft data packs and Veloren assets, `research_notes/Content file layout/content_file_layout.md`.
- The id is **derived from the path**: `<pack id>:<stem>`; the definition has no `name` field, so the two can never disagree. File stems match `[a-z0-9_]+` and end in `.ron`; any other file name (upper case, extra dots, backups such as `stone.ron.bak`) or a subfolder is a load error; dotfiles are ignored. This makes case collisions between Windows and Linux impossible.
- The binaries list and **sort** the files (`read_dir` order is unspecified); `game_content` receives `(relative path, contents)` pairs and stays I/O-free. Every error names its file (`content/core/blocks/stone.ron:3:5`).
- Id assignment is unchanged (air = 0, the rest sorted by name), so the move from `blocks.ron` changes no id. Subfolders inside ids (`core:wood/oak`), templates or variants, and the override rule above applied per file come later, each addable without breaking existing packs.

**Amendment (2026-12-20, ADR 0040, status Accepted): tags merge as a union, without `replace`.**

- A `replace: true` cannot keep this ADR's first decision driver for tags: two packs that do not depend on each other are ordered by pack id, so which entries a replace wipes would follow alphabetical names, and the result would not be a function of the pack set.
- Block tags (ADR 0040) are declared by files and joined by blocks in their own file; a tag is the union of its members over the loaded packs, whatever their order. No `replace` and no `remove` are offered; tag-side lists, if a compatibility pack ever needs them, come with an ADR of their own, restricted by hard dependencies.

**Amendment (2026-12-23, audit A81): `api_version` is required in every pack, and checked.**

- Every `pack.ron` writes it, scripts or not: a pack that gains scripts later, or a manifest whose meaning changes, is then told apart from an old one without guessing.
- A build loads the versions it lists (`SUPPORTED_API_VERSIONS` in `game_content`, `[1]` until the host API of ADR 0013 exists) and refuses any other with a message naming the pack, its version and those supported. Before, the number was read and never looked at.
- A break of the host API adds a number; an old one leaves the list only when the build no longer runs what was written for it.

> Summary: in the context of content packs written by third parties and loaded by the same code as the base game, facing the risk of silent conflicts and non-reproducible ids, we choose a six-field RON manifest, a topological order with ties broken by id, an enforced namespace and whole-definition overrides subject to a hard dependency, to get deterministic loading and complete errors, accepting that we do not offer fine-grained patches at first.

### Consequences

- Positive: the same set of packs always gives the same order, hence the same new ids and the same content hash.
- Positive: a name conflict between two independent packs is impossible; an override is always intentional and visible in the manifest.
- Negative: a mod that wants to change a single field of a `core` block must copy the whole definition.
- Negative: an administrator cannot force a different load order.
- Code and agents: parsing, resolution and ordering in `game_content` (ADR 0010); folder discovery in `game_server` (I/O in the binary). Terms added to `docs/GLOSSARY.md`.

### Confirmation

- Proptest (step B1): the load order does not depend on the order in which packs are discovered.
- Tests (steps B1, B2): cycle, missing dependency, out-of-range version → all errors listed; name outside the namespace rejected; override without a hard dependency rejected; override with a hard dependency applied, last one wins.
- To be called into question if many third-party mods modify the same definitions: structured patches would then pay off.

## Pros and cons of the options

### 2. Order chosen by the administrator
- Pro: full control.
- Con: two servers with the same packs may assign different ids; human error is easy.

### 3. Structured patches
- Pro: fine-grained interoperability between mods (Vintage Story: "significantly improve mod interoperability").
- Con: complexity, known pitfalls ("Patching the patches does not work"), useless without an ecosystem of third-party mods.

## Open points and references

- Exact syntax of the accepted semver ranges (that of the `semver` crate, `VersionReq`, 1.0.28 verified on crates.io on 2026-12-07).
- Initial version of the `core` pack and version policy (does it follow the game's?).
- Factorio *Data lifecycle* and *Mod structure*; Luanti `lua_api.md` (namespacing, `:` prefix); Fabric `fabric.mod.json`; minecraft.wiki *Data pack*; Vintage Story wiki *Modinfo*, *JSON Patching*.

## Amendment of 2026-12-25 (ADR 0072, Proposed): each world names its packs

The set of packs is not that of the folder, nor recorded in `world_packs`: a world names its game
pack and its add-on packs in its `world.ron`, and loads them with what they depend on, in the order
above.

## Amendment of 2026-12-30: the folders of a pack are grouped by what they are for

The game pack's own folder had 24 folders and 5 files side by side: definitions, pictures, rules and
land, in the order of the alphabet. The owner asked for an order one finds one's way in, and chose this
one among three on 2026-12-30.

| Folder | Holds |
|---|---|
| `blocks/`, `items/`, `creatures/`, `bodies/`, `screens/`, `families/`, `scripts/`, `tests/` | as before |
| `assets/` | what is seen and heard: as before, and `models/`, `skins/` |
| `crafting/` | `recipes/`, `recipe_kinds/`, `loot/` |
| `tags/` | `blocks/`, `items/`, `creatures/` (were `block_tags/`, `item_tags/`, `creature_tags/`), `loot/` |
| `player/` | `characters/`, `emotes/`, `wardrobes/`, `worn_slots/`, `hand.ron` |
| `rules/` | `gauges/`, `statuses/`, `harms/`, `modes/` |
| `world/` | `worldgen.ron`, `worldgen/`, `skies/`, `spawns/`, `structures/` |

- **No name changes**: an id is still `<pack id>:<stem>`, whatever the group, so worlds and saved
  players are as they were. The paths written in files are still from the pack's folder
  (`assets/models/player/slim.glb`).
- **One layout for every pack.** What lies at a former place is an error that says the new one
  (`game_content::listing::moved_entries`), in the server, the client and the content report: never
  read, never passed over.
- Definitions still lie directly in their folder: no subfolder of one's own in `blocks/`.
- The files of tags that travel to a client (ADR 0012) have their new path: `PROTOCOL_VERSION` 77.
  Models and skins still do not travel, though in `assets/`.

Ruled out: `assets/` and `data/` alone, which puts the same twenty folders one level down; moving
only `models/` and `skins/`, which leaves 22 side by side.
