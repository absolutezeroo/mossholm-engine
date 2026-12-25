---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-20
decision-makers: project owner (accepted 2026-12-20)
consulted: Claude agent (research `reports/Block tags across packs.md`, notes in `research_notes/Block tags across packs/`)
---

# ADR-0040: Block tags are declared on blocks and merged as a union

## Context and problem statement

The owner's audit D05 ("Tags across packs") asks for sets of blocks that mechanics read and that several packs can share: plants (G4) need "soil", fences and walls need material classes ("wood", "stone"), mining (I1) will need tool classes. Two ad hoc mechanisms exist today, both per block type and both read by the shared simulation and the client (`docs/adr/0034`, `game_voxel` `registry.rs`):

- `requires_support(on: [...])` lists the blocks a type may stand on. It may only name blocks of its own pack (validation runs per pack), so a mod cannot add a soil a game's plant accepts.
- `connects(group: "ns:name")` puts fences and walls in a group. A group is never declared, only syntax-checked: a misspelled group silently makes a group of one.

ADR 0011 promised that mergeable collections "will merge by default, with an explicit `replace: true` to replace". The research shows `replace` cannot keep that promise here: two packs that do not depend on each other are ordered by pack id (ADR 0011's tie-break), so which pack's entries a `replace` wipes would follow alphabetical names, and the result would not be a function of the pack set the content hash identifies. Minecraft's history adds the other lesson: tags that empty themselves silently (one bad entry, one missing tag) broke worlds for years.

## Decision drivers

- The result depends only on the set of packs, never on their order (the content hash claims exactly this).
- A modder's mistake is a positioned load error, never a silently empty or widened set.
- The client and the server resolve the same sets: prediction, collision and meshing read them.
- The engine names no tag (ADR 0039, `cargo xtask engine-names`); tags are game data.
- Removing a pack never makes another pack's builds fall without the consent ADR 0037 asks for.

## Considered options

1. **Membership declared on the block (`tags: [...]` in its own file), tags declared by files, merged as a union; no `replace`, no nesting at first.**
2. Minecraft-style tag files listing members, any pack adding to any tag, `replace: true` as ADR 0011 says.
3. No tag files: Luanti-style free group names on blocks, never declared.
4. Keep the two ad hoc mechanisms and widen `on` to other packs' block names.

## Decision

Chosen option: **1**.

- **A tag** is a declared set of block **types** (never states: a state-dependent rule stays in the component that reads the tag). It is declared by a file `content/<pack>/block_tags/<stem>.ron`, id `<pack>:<stem>`, holding a description (a file per definition, path-derived id: ADR 0011's amendment). The folder name is frozen once shipped.
- **Membership** is written on the block: `tags: ["mossholm_survival:soil"]` in its block file (root list only, per type), naming tags of the block's own pack or of a pack it hard-depends on. A pack therefore only ever puts **its own blocks** in a tag.
- **Merging** is a set union over every block of the loaded packs: commutative, so the load order cannot change a tag. **No `replace`**: ADR 0011's sentence is amended to say tags merge by union and offer no replace. Tag-side member lists (a pack adding another pack's blocks to a tag) and `remove` are not offered; if a compatibility pack ever needs them, a later ADR defines them with hard dependencies on both the tag's pack and the block's pack, and with their own answer to the case below.
- **No nested tags** at first (a tag never lists another tag); a later step adds them with cycle detection reporting the cycle's path.
- **Errors**, collected and positioned like every content error: a block naming an undeclared tag (a typo), a tag of a pack it does not depend on, a reader (`on`, `connects`, a family's output) naming an undeclared tag. A tag no block joins is a warning in the content report, never an error, and a reader treats it as empty: a plant whose only support is an empty tag may stand **nowhere**, never everywhere (today an empty `on` list means "any block": a tag never falls into that case).
- **Readers.** `requires_support(on: [...])` accepts `"#ns:tag"` beside block names; `connects(group: "ns:tag")` must name a declared tag, and two connected types join when their group tags are equal (symmetric). Both resolve once at load, after overrides and aliases, into what the registry already stores (the per-type `support_types`, a connection group index), in `BlockTypeDef` so that a world's registry built from the content's types keeps them (`assign_block_ids`).
- **A pack leaving.** Since a pack only tags its own blocks, a pack that leaves takes its tagged blocks with it: they become a world's placeholders, which already count as any support (ADR 0037, ADR 0038), so nothing stands on air without the removal ADR 0037 asks consent for. A block whose own pack drops a tag in an update is that pack narrowing its own rule, as today; the content report marks it a risk (`TagMembershipChanged`).
- **Snapshot and hash.** The tags shared code reads (those named by `on` and `connects`) go into a capped table of the registry snapshot and the content hash, names included (they aid diagnosis, as today's hashed group strings); `CONTENT_HASH_VERSION` and `PROTOCOL_VERSION` are bumped, the preimage golden updated for human review. Tags only the server reads stay server side.
- **Conventions** (`soil`, `logs`, `wood`...) live in the game pack's namespace with a documented list; the engine defines none.
- **Families**: a material's `group` becomes a material tag its members carry when their shape asks for it (`{group}` today).
- **Content report**: a tag section (each tag, its declaring pack, its members and where each comes from) and the comparison's `TagMembershipChanged` and, closing an existing blind spot, `SupportOnChanged`.

> Summary: in the context of packs that must share sets of blocks (soil, material classes) read by the server and the predicting client, facing ADR 0011's promised `replace` whose effect would follow alphabetical pack ids and Minecraft's silently emptied tags, we choose tags declared by files, joined by blocks in their own file, merged as a commutative union with positioned errors and no replace, to get sets that depend only on the pack set, accepting that a pack cannot yet put another pack's blocks in a tag.

### Consequences

- Positive: a mod's soil works for the game's plants (`on: ["#mossholm_survival:soil"]`); a misspelled group or tag fails at load.
- Positive: the pack set alone decides every tag, so the content hash keeps its meaning; a pack leaving never silently drops support under another pack's builds.
- Negative: a pack cannot tag another pack's blocks (a compatibility pack must wait for tag-side lists); ADR 0011's promise is narrowed.
- Negative: a snapshot and hash layout change (protocol bump, golden review), and one more content folder per pack.
- What changes for the code and agents: `game_content` loads `block_tags/`, resolves memberships in `build_registry`; `game_voxel`'s `BlockTypeDef` keeps the resolved sets; ADR 0011 gets an amendment; `GLOSSARY.md` gains *block tag*; `game_content/AGENTS.md` documents the folder, the errors and the readers.

### Confirmation

- The audit's witness: two independent packs depending on the game pack each tag a soil block of their own; a plant with `on: ["#…:soil"]` stands on both, as it would on the three names written out.
- A proptest: permuting pack ids and discovery order gives the same resolved tags and content hash.
- Tests for each error (undeclared tag, tag of a pack not depended on, typo in `connects`), for an empty tag making a plant placeable nowhere, for a connection being symmetric (proptest over random tag assignments), for the world registry keeping memberships, for the snapshot round trip and a hostile snapshot's caps, and an in-process client and server agreeing on a cross-pack soil and fence.
- ADR 0034's witness T4: fences of two packs sharing a group tag join, in mesh and collision.
- Called into question if real content needs a pack to tag another pack's blocks: then tag-side lists come with their own ADR.

## Pros and cons of the options

### 1. Declared on blocks, union, no replace
- Pro: order-independent; a pack only changes sets with its own blocks; matches today's per-type readers.
- Con: no cross-pack tagging yet.

### 2. Minecraft-style tag files with `replace`
- Pro: familiar to modders; a compatibility pack can tag anything.
- Con: `replace` follows alphabetical pack ids here; any pack can narrow another's sets, which lets a leaving pack drop support under other packs' builds; Minecraft's silent-emptying history.

### 3. Free group names (Luanti)
- Pro: nothing to declare.
- Con: a typo is a new group, the very defect `connects` has today; no namespace.

### 4. Widen `on` to other packs' names
- Pro: smallest change.
- Con: every plant lists every soil by name; a new soil means editing every plant; `connects` keeps its silent typos.

## Open points and references

- Steps (each its own PR): **T1** the ADR 0011 amendment and this ADR; **T2** `game_content`: `block_tags/` loading, `tags` on blocks, resolution, errors, content report section; **T3** the readers (`on` with `#`, `connects` naming a tag) and the snapshot and hash table, protocol bump; **T4** families' material tags, the shipped pack's first tags (wood, stone), the witnesses.
- Later: tag-side lists and `remove` (a compatibility pack's need), nested tags with cycles, several connection groups per type (panes), tool classes for I1.
- Item tags (phase 5, I5) follow the same rules: declared on the item, merged as a union, loud errors. The owner's example of 2026-12-20: a furnace reads `#fuels` instead of a list of fuels, so a mod's new wood burns by joining the tag, the furnace untouched. A graded value (how long a fuel burns) is not a tag: it is a component of the item (`fuel(burn_ticks: ..)`), the tag only saying which items a machine accepts (Vintage Story keeps such values apart from tags; Luanti's rated groups mix both).
- References: ADR 0011 (packs, order, namespaces), 0012 (snapshot, hash), 0029 (cost: a tag answers "is X in T" for an event at hand, never a scan), 0033 and 0034 (components, `connects`), 0037 (missing content), 0038 (support catch-up), 0039 (engine and game); `reports/Block tags across packs.md`.

## Implementation notes

- Step T3 (2026-12-20): the snapshot's tag table holds the tags `on` lists name (a `connects` group stays a hashed text: its members are not read, only its name), and a type keeps the tags it names as indexes into that table, never expanded into its own list (security review of T3: a hostile snapshot of 65,536 types naming one tag of 65,536 members would otherwise cost gigabytes); a tag no `on` names is refused, so the table has one form. The layout change is folded into the unreleased protocol v14, as this version's other content layout changes are, so `CONTENT_HASH_VERSION` stays 2 until v14 ships.
- Shipped materials (2026-12-25, audit 2, COMPOSANTS-06): the game pack declares the conventional tags this ADR counts on, `soil`, `sand`, `rock`, `ores`, `logs`, `branches`, `planks`, `leaves` and `ice`, each holding whole blocks. `stone` and `wood` stay what they were, the shapes that join each other. No shipped component reads the new tags, so ids, snapshot and content hash do not move; a pack whose `on` names one adds that tag, with its members, to the snapshot of the worlds that play with it.
