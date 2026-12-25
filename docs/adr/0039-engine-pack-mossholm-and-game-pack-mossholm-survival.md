---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-19
decision-makers: project owner (accepted 2026-12-19, the characters and their models in the game pack)
consulted: Claude agent (conversation of 2026-12-19 on Luanti's engine and game split)
---

# ADR-0039: The engine pack `mossholm` holds only built-ins, the game is the pack `mossholm_survival`

## Context and problem statement

The project is an engine and a game, as Luanti is an engine and Minetest Game or VoxeLibre are games written as packs on it. Unlike Luanti, our core mechanics stay in Rust: they must be predicted (`game_sim`) and budgeted (ADR 0029), which scripts cannot be (ADR 0013). What we keep from Luanti is the discipline: **the engine never knows which game runs on it**; a mechanic is generic in Rust, and which blocks it applies to and with which values come from a pack.

Today the boundary holds, but nothing guards it and nothing shows it. The single pack `mossholm` (the former `core`, renamed at step B1-4b) mixes the engine's built-ins (`mossholm:air`, the GUI textures, the `mossholm.` capabilities and reply keys of B1-4c) with the survival game's content (stone, grass, oak, families, world generation, characters). The loader accepts only that pack (`game_content::load_core_pack`, `game_server::startup::load_core_pack`, `game_client::content::load_core_registry`). INV-16 still calls the base game "the `core` pack", and its planned mechanical check does not exist. The owner decided on 2026-12-19 to keep `mossholm` as the engine's namespace and to name the survival game's pack `mossholm_survival`.

## Decision drivers

- The engine/game boundary is checked mechanically, like the dependency rules (`deps-check`) and the environment rule (`env-check`), because it erodes through small shortcuts that each look reasonable.
- The owner's decisions B1-4b and B1-4c stay: the engine's namespace is `mossholm`, its capabilities and reply keys are `mossholm.*`.
- The game is loaded by the same code as any third-party pack (ADR 0011), so the mod path is exercised by our own content from the start.
- No unnecessary churn: the owner does not keep worlds made before a content rename (precedent of B1-4c).
- Embedding (A6) and licences are unchanged: both packs are ours and ship inside the executable.

## Considered options

1. **Change nothing**: one pack `mossholm` for everything, the boundary left to review.
2. **Engine pack `mossholm` with the built-ins only, game pack `mossholm_survival` with the game's content, and a check that engine code names only built-ins.**
3. Engine namespace `core` (or `engine`), the game keeping `mossholm`.
4. No engine pack: air and the GUI assets hard-coded in the engine, only game packs as data.

## Decision

Chosen option: **2**.

- **Engine pack `mossholm`** (`content/mossholm/`): what the engine itself needs whatever the game: `mossholm:air`, the GUI assets (crosshair, later fonts and UI), and the reserved namespace `mossholm.` of the built-in capabilities and reply keys (ADR 0031). It defines no gameplay block, item, recipe or world generation. It is always loaded, first.
- **Game pack `mossholm_survival`** (`content/mossholm_survival/`): every gameplay block and its appearance, textures, families, `worldgen.ron`, the characters and their models. Its manifest declares a hard dependency on `mossholm`. Its ids are `mossholm_survival:stone` and so on.
- **The engine names only built-ins.** Outside tests, examples, benchmarks and `xtask`, engine code may name `mossholm:air` (`game_voxel::AIR_NAME`) and `mossholm.` keys, and nothing else from content: no `mossholm_survival` string, no other `mossholm:` id, no `content/` path, no `BlockId(n)` literal but `BlockId::AIR`'s definition. A mechanic that needs a block reads it from the pack (a component, a group, a world generation setting). Checked by `cargo xtask engine-names`, run by `cargo xtask ci`; it is INV-16's planned check.
- **Loading an ordered set of packs.** The loader takes the engine pack plus one game pack, in ADR 0011's order (topological, ties by id) with its enforced namespaces. The world records its game pack in `world.ron` at creation, locked like the world generation settings (ADR 0020); a new world takes the server's configured game pack, `mossholm_survival` by default. This is the minimal subset of ADR 0011's multi-pack loading; third-party packs, overrides and optional dependencies stay in phase 6.
- **Worlds made before the split are not migrated.** Their `mossholm:stone` rows no longer resolve: ADR 0037's path (missing content removed after a verified backup) or deleting the world applies. No `former_ids` mapping across packs is added.

> Summary: in the context of an engine meant to host its game as a pack, facing a single pack that mixes the engine's built-ins with the survival game and a boundary that nothing checks, we choose an engine pack `mossholm` limited to built-ins, a game pack `mossholm_survival` loaded like any pack, and an `xtask` check that engine code names only built-ins, to make the boundary visible and enforced, accepting a large mechanical rename and that worlds made before the split do not open as they were.

### Consequences

- Positive: the boundary between engine and game is a CI failure, not a review comment; INV-16's planned check exists.
- Positive: the game runs through the multi-pack loader, so the mod path of phase 6 starts tested by real content.
- Positive: a second game (or a total conversion mod) needs no engine change: another game pack in `world.ron`.
- Negative: a large mechanical change (ids in content files, tests, goldens; the content hash changes, so content snapshots change and need human review, INV-15). It conflicts with any parallel work on the same files: it lands when no other branch is mid-change there.
- Negative: worlds made before the split need ADR 0037's removal or deletion.
- What changes for agents or the code: INV-16 is rewritten (engine pack and game pack, the check); `AGENTS.md` invariant 10 names both packs; `GLOSSARY.md` gains *engine pack* and *game pack*; `game_content::CORE_PACK_ID` keeps meaning the engine pack; the `load_core_*` functions become loaders of the world's pack set.

### Confirmation

- `cargo xtask engine-names` in `cargo xtask ci`, with its own tests (a violation of each kind found, comments and test code ignored).
- A test loads the engine pack alone: it holds only `mossholm:air` and its assets, and no gameplay block.
- A test loads a world whose `world.ron` names a game pack that is absent: a typed error naming the pack, no panic.
- Called into question if a real engine mechanic cannot be expressed without naming a game block: then the pack schema lacks a component or a setting, which is added instead of an exception.

## Pros and cons of the options

### 1. Change nothing
- Pro: no work.
- Con: the boundary is invisible in content and relies on review; a second game or a total conversion means sorting built-ins from content later, under pressure.

### 2. Engine pack `mossholm`, game pack `mossholm_survival`, a check
- Pro: keeps B1-4b and B1-4c; the boundary is visible in the folders and enforced by CI.
- Con: brings forward part of multi-pack loading; the rename touches most tests.

### 3. Engine namespace `core`, game keeps `mossholm`
- Pro: the game keeps short ids (`mossholm:stone`).
- Con: reverses B1-4b and B1-4c (capabilities, reply keys, protocol texts) six days after they were decided; rejected by the owner on 2026-12-19.

### 4. No engine pack, built-ins in code
- Pro: one fewer pack to load.
- Con: air's flags and the GUI assets leave the data path that every other definition follows; the GUI assets need a home anyway, and mods could not override them through the same mechanism.

## Open points and references

- The steps, each its own PR: **E1** `cargo xtask engine-names` and INV-16 rewritten (lands first: today's code passes it, it guards the rest); **E2** the loader of an ordered pack set and the game pack in `world.ron`; **E3** the move to `content/mossholm_survival/` with the rename of ids, tests and goldens (after the parallel ADR 0038 work lands); **E4** docs (`GLOSSARY.md`, `ARCHITECTURE.md`, `AGENTS.md`, the crate `AGENTS.md` files).
- The characters and their models belong to the game pack (the owner's answer of 2026-12-19).
- Open: the configuration key naming the default game pack in `server.ron`, and whether solo's world creation screen offers a choice when several game packs are present (later, with a second game).
- References: ADR 0009, 0011 (packs, order, namespaces), 0020 (locked world settings), 0031 (capabilities), 0033 (B1-4b, B1-4c), 0037 (missing content); `docs/ROADMAP.md` A6 and F05; Luanti's engine and games split (`doc/lua_api.md`, games as mod collections).

## Amendment (2026-12-19, Accepted by the owner the same day): how the pack set reaches every loader

The inventory of step E2 (every place that loads content today) found five points the decision above leaves open. Proposed answers:

1. **Step order.** E2a (done) is the pure loader, `game_content::load_packs`. **E2b**: every loader (server start-up, client looks, the tools) loads **every pack of the content folder** through it, in ADR 0011's order; with today's single pack nothing changes. **E3**: the move to `content/mossholm_survival/`. **E2c**: the world records its game pack in `world.ron` (format 3) and the server loads the engine pack, that game pack and the packs it depends on. E2c follows E3 because a game pack exists only then.
2. **The default game pack comes from data, never from a code literal** (the engine names no game, `cargo xtask engine-names`): a game pack says so in its manifest (`game: true`, optional, default `false`); `server.ron`'s `game_pack` (empty by default) names the one a new world takes, and empty means the only game pack of the content folder; none or several is a start-up error listing them.
3. **Textures are named by their pack** (`mossholm_survival:stone`), as blocks are: two packs may both ship `stone.png`. The 256-layer cap applies to the union of the loaded packs; an appearance file is named after its own pack's id; only the engine pack must leave air without a file.
4. **Characters are named by their pack** (`mossholm_survival:humanoid`), and the player's character is named by the game pack's manifest (`player_character`), never by engine code. The client loads the looks and characters of every pack in its content folder before any session (it learns the world only at the handshake); with several game packs, the one whose namespace the server's registry holds is the world's (later, with a second game).
5. **A world made before the split** (`world.ron` format 1 or 2) is refused at open with its own typed error, saying it was made before the engine/game split and can only be deleted; the world list shows it as unreadable with that reason. ADR 0037's removal does not apply as written above: such a world's generation snapshot names blocks no loaded pack defines, so it fails its settings check before its missing content is looked at.

## Amendment of 2026-12-25 (ADR 0072, Proposed): add-on packs, several games

ADR 0072 answers what was left for later: a world also names add-on packs, and with several game
packs installed the New world form asks which one. "Several is a start-up error" (point 2 above)
holds only for a dedicated server that makes a world without `game_pack` set.
