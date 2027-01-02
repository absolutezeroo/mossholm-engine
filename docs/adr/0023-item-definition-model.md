---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-08
decision-makers: project owner
consulted: research agents (reports/Item system.md, research_notes/Item system/)
---

# ADR-0023: Item definition model: one file per item type, optional sections, generated block items, name-keyed persistence, shared mining formula

## Context and problem statement

The game has blocks as data (ADR 0021, 0022) but no items. Tools exist as Blockbench models, and inventories, crafting, mining speed, drops and trading all need an item definition first. The choices to make now: where an item type is defined and with which fields, how block items relate to blocks, which identities exist (type versus held stack) and how they are persisted and sent, how mining time is computed so that client prediction and server validation agree, and what happens when a pack removes or renames an item.

## Decision drivers

- Same content rules as blocks: one validated file per definition, id from the path, every error reported with its file.
- The client receives only what it renders or predicts; economy rules stay on the server.
- Persisted items survive pack changes (never silently deleted).
- One mining computation shared by prediction and validation (no mismatch, no "dig too fast" exploit).
- YAGNI: sections arrive with the feature that uses them.

## Considered options

1. **Component-style definitions** (optional sections per concern), like Minecraft 1.20.5+ data components, Bedrock item components, Vintage Story collectibles and Veloren `ItemDef`.
2. **Item classes in code** (a Rust enum of item kinds with fixed fields): rigid for mods, every new kind is a code change.
3. **Scripted items** (Luanti `register_tool` in Lua): no data validation, code on the client excluded by ADR 0009/0013.

## Decision

Chosen option: **1**.

> Summary: in the context of a data-driven, moddable MMO that needs items before inventories, crafting and mining, facing the choice between rigid item classes and composable definitions, we decided for one RON file per item type with optional sections, generated block items, name-keyed persistence with an in-memory type id, and one integer mining formula in `game_sim`, to keep items as moddable as blocks and mining exploit-free, accepting an unknown-item placeholder path to maintain.

**Files.** `content/<pack>/items/<stem>.ron`, id `<pack>:<stem>` (ADR 0011 amendment rules: flat folder, `[a-z0-9_]+.ron`, errors name the file). Optional sections, each validated: `stack: (max: 99)` (default **99**, range 1..=999; any item with `durability` has `max: 1`), `durability: (max)`, `tool: (class, tier, speed)`, `weapon`, `consumable`, `equip: (slot)`, `places: "<block>"`, `fuel`, `rarity`, `tags`, `script(..)` hooks (ADR 0021 behaviour model, server-only). Appearance lives client-side in `assets/items/<stem>.ron` (ADR 0022 split): held model, icon override, display transforms (see Rendering below).

**Block items.** Every placeable block gets a generated item with the same name (`places` = the block, icon and held model from the block appearance); a block file may opt out with `item: none`. An explicit `items/<stem>.ron` with the block's name overrides the generated item (pack override rules of ADR 0011 apply).

**Identities.** The **type name** (`core:wooden_pickaxe`) is what files and SQL store. An **`ItemTypeId(u16)`** exists only in memory and on the wire, assigned at server start (sorted by name) and sent in the registry snapshot (ADR 0012); since items are never stored in chunk data, it needs no append-only world table and has no lifetime budget, unlike `BlockId` (ADR 0021). **`ItemId`** (ADR 0006, INV-08) identifies one persisted stack. Per-stack data is a **difference from the definition** (durability used, custom name, namespaced mod data), stored as JSON in SQL (ADR 0024) and sent on the wire as the same difference. Two stacks merge only when type and difference are equal and the total fits.

**Mining.** A block declares `mining: (ticks, tool, tier, requires_tool)` (ADR 0021 "Mining" concern, amended here); a tool declares `tool: (class, tier, speed)`. Break time in ticks is computed by **one integer function in `game_sim`**: base ticks, divided by the tool speed when the class matches, multiplied by a wrong-tool penalty otherwise; a block whose `requires_tool` tier is not met breaks but drops nothing (harvest gate). The client predicts the crack overlay with it; the server rejects a break that arrives earlier than the function allows (minus a tolerance) and enforces a delay between breaks. Penalty, tolerance and delay are tunables (ADR 0020).

**Unknown and renamed items.** Aliases declared in packs resolve renames at load; a persisted item whose type no longer exists becomes an **inert placeholder** that keeps its name and data and can be restored if the pack returns; permanent renames are SQL migrations. Nothing is ever deleted automatically.

**Rendering (client).** `.bbmodel` is the source, binary `.glb` (Generic format) the runtime file. Items are modelled **upright**: 1 Blockbench unit = 1 voxel (1/32 block), head toward +Y, striking edge toward −Z, origin at the grip centre, 32 px per block texel density. Per-context display transforms (`hand`, `back`, `ground`, `icon`) live in the appearance file, with defaults per hold class (`tool`, `sword`, `polearm`, `block`, `flat`) and partial overrides per item; the default hand transform is a −90° rotation around X. Held items are rigid children of the `item_r` / `item_l` / `back_slot` bone entities. Block items are meshed from the block appearance with the terrain material. Icons are rendered at load into an atlas (orthographic render-to-texture), with an optional hand-drawn PNG per item. This **changes the held-item rule of the `voxel-character-art` skill** (which asks for models already posed in hand); the skill is updated with the first held-item step.

**Design defaults recorded here** (project owner, 2026-12-08): slot inventory without weight, default stack 99, tools at zero durability become **broken and repairable** (never destroyed), tool tiers by speed plus harvest gate. Deferred until combat exists: personal versus group loot, death penalty (none in v1).

**A pack changes an item of a pack it depends on** (`item_changes/<name>.ron`, 2027-01-01): any field of any section, an entry of a list by its name, `without` for what goes; its own file stays as it is, and the item that a block makes is changed the same. The rules are those of creatures (ADR 0097) and bodies (ADR 0055): two packs that say one thing of an item otherwise are refused at the load, both files named, unless one depends on the other, which then has the last word; the order they are loaded in never decides. Done before the types are made, so that clients are told the item as it comes out, in the same layout.

**Former names** (2027-01-01, accepted 2027-01-01; it takes the place of "permanent renames are SQL migrations" above, which a pack cannot write). A pack says in `pack.ron` what its things were called, `former_names: (items: {"old": "new"}, ..)`, for all that a world keeps by name: items, improvements, creatures, spawns, gauges (of players and, apart, of creatures: `creature_gauges`), statuses, modes, sets of slots, dangers. Two former names may become one; a name that something has still, one that two packs claim and a name of today that is not the pack's are refused at the load. What follows needs no line: the item of a renamed block (`aliases`), all the names of a pack that had another id (`former_ids`). The names are written as they are today when the world opens, in one transaction, before anything is read: resolved in memory alone they would part the server from its database, whose every statement on a stack names its type (INV-23), and each reader of a name would have to know of it. So a former name is no longer needed once every world was opened, and a pack that takes its thing's old name back says so the same way. `world.ron` is never written again: the mode it names is followed each time it is read, as is the one that `server.ron` asks for. Blocks stay as they are: their table of names is never rewritten (ADR 0033).

### Consequences

- Positive: items are as moddable and validated as blocks; mining cannot be predicted differently from how it is validated; pack changes never destroy player items.
- Negative: generated block items and overrides add load-time rules; placeholders must be handled by every inventory path.
- For code and agents: `game_content` gains `items/` loading and validation and block-item generation; the registry snapshot (ADR 0012) gains item types; `game_sim` gains the mining function; the six wooden tools are re-authored to the convention above before use; GLOSSARY gains *item type*, *item stack*, *block item*, *placeholder item*, *hold class*.

### Confirmation

- Tests: validation (unknown section field, durability with stack > 1, unknown block in `places`, file name rules), generated block items and overrides, mining function properties (tool faster than hand, wrong tool slower, gate drops nothing), placeholder round trip.
- Reconsider if a pack needs per-instance data that does not fit a JSON difference, or if item types exceed 65,535.

**Note (2026-12-09, held-item models):** the 13 PixMesh tools (`wooden_*`, `flint_*` `.bbmodel`) are replaced by the purchased **PrimitiveTools** pack (19 tool types × 4 materials, 76 models), a licensed asset whose licence forbids redistribution: the repository stays **private** (AGENTS.md "Do not"). Its sources live in `content/core/models/items/primitive_tools/source/` (see the `README.md` there); `tools/item_models/split_glb.py` derives one runtime `<material>_<type>.glb` per tool in the convention above, the transform baked into the vertices. Two points differ from the rule above for this pack only: it is a `.glb` (Blender) source, not a `.bbmodel`, and it keeps its native size, 1 pack unit = 1 block (one pack texel = 2 voxels, one-handed tools about 1.2 blocks, long weapons up to 2.3, as the developer's tool style guide `references/tool-style.md` of the `voxel-character-art` skill asks), which gives 16 texels per block instead of 32 (textures not resampled). The runtime unit of item glbs is the block (1 glb unit = 32 voxels), as for the humanoid glbs. **Amended 2026-12-23:** the repository is public (GPL-3.0-only), so the pack and its derived `.glb` files left it and its whole history; they are kept outside it (`.gitignore`), and the published game needs held-item models of its own. **Amended 2027-01-02:** the owner uses the pack no more. What a hand holds is the item's own picture given thickness (`tools/pixel_art/`), so the scripts that split, turned and recoloured models (`tools/item_models/`) are gone; the format still takes a `model`.

## Pros and cons of the options

### 1. Component-style definitions (chosen)
- Pro: proven at scale (Minecraft, Bedrock, Vintage Story, Veloren); composable; validated.
- Con: optional sections need clear combination rules.

### 2. Item classes in code
- Con: every new kind of item is a code change; mods cannot add kinds.

### 3. Scripted items
- Con: no data validation; client-side code excluded.

**Amendment (2026-12-25, step I1, accepted 2027-01-01):** how the server times a break. The client sends `ClientIntent::Mine { tick, block, item }` (protocol v19) when it starts on a block that takes time; it waits in the same ordered queue as the edit requests (ADR 0070), and the server measures from applying it to applying the break, on its own ticks, less `mining_tolerance_ticks`; a start counts no longer than the block's time plus 5 s. Until there is an inventory, `item` is what the client says it holds (step I3 reads the held slot). The wrong-tool penalty is per block (`mining.wrong_tool`, percent, 300 when left out), so it is pack data and travels in the registry snapshot; the delay between breaks stays the edit cooldown.

**Amendment (2026-12-27):** what uses cost and the end of wear. `durability` gains `costs` (`mine`, 1 without it; `use`, a use told to the scripts, 0 without it) and `at_end`: `gone`, `broken` or `becomes("ns:item")`. Without `at_end` an item is `gone`, as the code has done since step I3 and against the default recorded above ("broken and repairable"): the item guide of 2026-12-27 (`docs/refs/Mossholm_Composants_Items.md`) asks that `durability: (max: 60)` keep its behaviour. The owner's answer (2026-12-27): wait for the features. `gone` stays the default while nothing mends an item, since a broken one could only fill a slot; "broken and repairable" becomes the default with mending. Worn out is no new state: it is a wear that has reached `max`, which the client is already told, so neither the protocol nor the content hash changes. `becomes` keeps the stack (its id, its data, what it holds) through a new operation, `ItemOp::Turn`. `costs.work` (1 without it) is what a block worked costs (ADR 0041's amendment of the same day).

**Amendment (2026-12-27, mending):** `durability` gains `mends: [(with, percent, at)]`. Each entry is a recipe like any other (ADR 0092), made when the content loads, so that grids, the recipe book, `replaces` and blocks that work need nothing of their own. With it comes the default recorded above: without `at_end`, an item that something mends is `broken` at its end, and stays to be mended; one that nothing mends, or that is consumed, is still `gone`. The shipped tools are mended by a quarter with one of what they are made of. `/repair` (capability `mossholm.repair`, a cheat) records the new `ItemOp::Mend`, which keeps the stack's id.

**Amendment (2026-12-27, cooldowns, accepted 2027-01-01):** a section `cooldown: (lasts_s, group)`, from 0.05 to 3600 s. It is the player's and not the stack's, by the name of a group (the item's own without one), so that neither throwing the item away nor holding a second one goes round it. It starts when a use succeeded: consumed, or told to the scripts. Its start and end are ticks of the server, told to that player alone (`UiToClient::Cooldown`, protocol v60); the client waits from the moment it sends a use, so that no refusal comes as a surprise. It is saved as the ticks left (`player_cooldown`), counts only while the player is in the world, and goes on after death. The section travels in the registry snapshot, and changes the content hash.

## Open points and references

- Recipes and loot tables get their own records with steps I5 and I6.
- Sources: `reports/Item system.md` and the notes in `research_notes/Item system/`.

**Amendment (2026-12-25, step 11 of the animations, accepted 2027-01-01):** what an item looks like in the hand. `content/<pack>/assets/items/<stem>.ron`, for the pack's own items, says `model: "....glb"` or `picture: "....png"` (a square image of at most 64 pixels a side, given thickness by the client: grip at the lower left, head at the upper right, edge at the upper left), and optionally `hand: (turn, offset, size)`. The purchased models cannot be in the public repository, so the shipped wooden tools are pictures; a model takes their place by changing one line. Without a file, an item that places a block is drawn as that block. Looks only: neither hashed nor sent.

**Amendment (2026-12-26, accepted 2027-01-01):** two more optional fields of `assets/items/<stem>.ron`. `first_person: (turn, offset, size)` is how its own player sees the item held in first person, each field falling back on `hand`, then on what the client has for a picture, a model or a block: the arm raised before the eyes turns the hand otherwise than one that hangs. `icon: (turn, size, flat)` is how a slot shows the block an item places, by default as a cube seen from above one of its corners.

**Amendment (2026-12-27, descriptions, accepted 2027-01-01):** two more optional fields of `assets/items/<stem>.ron`, for the box under the pointer. `words` is a key of the language files (ADR 0073), whose text goes under the name; `name_color` is the colour of the name. Under the words the client writes by itself what it knows of the item: its uses left, what mends it (read in the recipes, ADR 0092), how long one waits to use it again. Which of these lines, and in what order, is the look's of the slot (`tip_facts`). Looks only: neither hashed nor sent.

**Amendment (2026-12-31, accepted 2027-01-01):** an item may be a tool of several classes, `tool: [(class, tier, speed), ..]`, 8 at most and each once, and say what it asks to place its block, `places: (block, consumes, range, on)`. A block names one class, so one entry at most answers it. What an item asks for a placement is its own and not its block's: seeds of a bag and a sapling may place the same block by other rules. Such an item places from the hand alone, since the server must know whose rules hold. Both forms that exist, one tool and a block's name, are unchanged. The rules are hashed and sent (content hash 42): the client aims and predicts with them.
