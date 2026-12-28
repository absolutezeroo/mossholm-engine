---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-13
decision-makers: project owner
consulted: research agents (reports/Block states B1.md, reports/Modular block components.md and their notes; reports/Block system.md)
---

# ADR-0033: Block states as resolved ids, blocks composed of typed components, placement by inputs

Amends ADR 0021 (block definition model), ADR 0009 (the world's name→id table) and ADR 0012 (the registry snapshot); applies ADR 0029's cost model to technical blocks.

## Context and problem statement

Step B1 of `docs/ROADMAP.md`: blocks need states (a log's axis, a slab's half, a furnace lit or not, a crop's age) and behaviour chosen by data, before shapes (B3), light (B4), plants (G4), block entities (B5), and before the technical blocks mods will build (the owner's example: a mod's electricity, machines, multiblock machines). ADR 0021 chose one id per state and engine behaviours selected by data, but left open how a world's ids stay meaningful when packs add, rename or remove properties, how a client places an oriented block without naming a state, and how a block is composed. The owner asked (2026-12-13) for a modular model "like Bedrock's components", on which modders can build technical blocks. The research is `reports/Block states B1.md` (16 recommendations, approved by the owner on 2026-12-13) and `reports/Modular block components.md` (the component schema; its seven B1 decisions recommended to the owner the same day).

## Decision drivers

- Content as data, modular (INV-16, ADR 0011): a block is assembled from parts a pack declares, never from engine code per block; mods extend it.
- Stable worlds: an id in a world means what it meant, across pack edits and rollbacks (INV-16); no chunk-format or SQL migration for a property change.
- The server stays authoritative and the prediction deterministic (INV-01, INV-05): a client never names a state it could cheat with.
- The cost model (ADR 0029, INV-30): no block is stepped every tick for nobody; technical blocks included.
- A bounded id budget: 65,536 ids per world, for every state of every block of every pack.

## Considered options

1. **State storage**: one id per state (A); id plus dense side bits (B); id plus a paletted side channel (B′); unlinked variants (Vintage Story).
2. **Composition**: per-block engine code; free scripts; **typed engine components selected by data, a closed set grown by ADR, plus server-side script components** (Bedrock's components and custom components).
3. **World table after a pack edit**: rename rows in place (ADR 0021's text); **resolve every stored key at open, never rewrite**; names in chunk palettes.
4. **Placement intent**: the client names the state; the default state plus the server's yaw; **the default state plus the hit point, yaw and pitch, the state computed by a shared pure function**.

## Decision

1. **One id per state, typed properties** (option A, confirms ADR 0021). Properties are `bool`, bounded integer or enum, names and values `[a-z0-9_]+`, at most 16 per block, at most **64 states per block** (refused at load before any allocation); above 16 values a warning suggests a block entity. Canonical key: properties sorted by name, every property always written (`core:oak_log[axis=y]`), values in declared order, the last property varying fastest; an explicit `default` map, else the first values. `BlockId` stays the stored state id; in memory `BlockType` and `PropertyId` index struct-of-arrays tables built once at load (`state_of`, `with_property`, `default_state`, `canonical`), indexes in `BTreeMap`s.
2. **A block is a list of typed components** (Bedrock's model, kept data only):
   - Each component is a variant of one closed Rust enum, parsed from the block's RON file with its parameters, validated at load (every error collected, with file and line), owned by exactly one engine system. An unknown component is a load error naming the file.
   - **Traits** are the components that generate properties: `orientable(family)` (families horizontal 4, axis 3, facing 6, horizontal-up-down 8; `facing` = the front, with an `offset`), `half` (top or bottom). A property is written by exactly one component; a block may also declare plain properties (a crop's `age`) that only its owner system writes.
   - **Behaviour components** of B1: `replaceable`, `requires_support`, `connects(group)`. Data components of later steps join the same enum with their own ADR or roadmap step: shapes (B3), light (B4), mining (I1), render kinds (G4), and the technical ones below.
   - Mods add logic through `script(id)` components: server side only (ADR 0013, INV-17), able to veto or react to events, never choosing a predicted state.
   - **Permutations** (Bedrock's, typed): `permutations: [(when: { "lit": true }, components: [...])]` apply components to the states matching a conjunction over the block's own properties (no expression language), compiled to value masks at load. A permutation replaces a component, never removes one; two permutations setting the same component for one state are a load error (Bedrock silently keeps the later one); traits stay in the root list. Caps: 32 permutations and 32 components per list (to confirm on real content).
   - **File shape**: engine components are bare names (RON variant names cannot carry `ns:`); mods get only `script(id: "ns:name", params: ...)` with plain-data parameters (no floats, ADR 0013), checked against the mod's declared schema before blocks load. Anything that may differ between states of one block is a component; top-level fields are per-type facts. A `format` number in `pack.ron` versions the schema (absent = 1), upgraded by pure functions from frozen structs, separate from `api_version` and `CONTENT_HASH_VERSION`.
   - **Errors**: every error carries its file, line and column, all of them collected: the file is read with each component kept raw, then each component is parsed alone and its position mapped back.
   - **Scope**: an exhaustive `match` (no `_` arm) classifies every component as a trait, shared (read by `game_sim`, the mesher, the snapshot and the hash) or server-only (scripts; a `ServerBlockTable` that cannot be serialized, so it never reaches a client). A placement a script vetoes is predicted then rolled back until a mod needs better.
   - At load, components compile into per-state columns (flags, shapes, light, behaviour bits) read by the hot paths, which never walk a component list. The content hash covers the compiled shared columns, not the component lists: renaming a component or editing a script changes no client byte.
3. **The world table is a record, resolved at every open, never rewritten** (option 3, INV-16): each stored key is interpreted by the current content. A missing property takes its default, an unknown one is dropped, a removed value goes to its declared `value_aliases` or the default (a warning), a renamed block goes through its block `aliases`. Several rows may resolve to one state: the smallest id is canonical, the others are aliases. No SQL migration, no chunk-format change; putting an old pack back restores the exact original states. Published defaults are frozen by authoring rule. `CONTENT_HASH_VERSION` 2; the snapshot (ADR 0012) carries the properties and per-id entries.
4. **Never-stored states**: connections, stair corners, fire faces, leaf-distance bookkeeping and random visual rotation are derived when used (Luanti's way), from neighbours read identically on client and server (an unloaded neighbour = not connected). No `waterlogged` property: the name `contains_fluid` is reserved and the fluids ADR decides a separate layer.
5. **Placement by inputs**: `Edit::Place` names the block's default state plus the quantized hit point, yaw and pitch; a pure `game_sim::placement_state` computes the state, run by the client to predict and by the server to decide. `PLACEABLE` is set only on default states, so any other state id is refused by the existing check. One protocol bump (B1-7), which also carries "place into a replaceable cell".
6. **Budget guard rails**: the per-block cap; a start-up log "ids used N / 65,536", a warning past 32,768, a content report sorted by state count; derived states never stored. Names in chunk palettes stay the escape hatch past half the budget.
7. **Flag bits**: bit 5 stays reserved for `LIQUID` (ADR 0017); `REPLACEABLE` bit 6, `CONNECTS` bit 7; flags widen to `u16` when another is needed (a hash version bump each time). (Correction of 2026-12-22: bit 7 went to `CUTOUT` (ADR 0022 stage D), and `CONNECTS` never became a flag, connection groups travel with the block types; `LIQUID` takes bit 5 under ADR 0047.)

### Technical blocks are built by mods on engine primitives

The owner's example is a mod's electricity: the engine does not implement power, machines or multiblocks; it gives mods the primitives to build them without breaking the cost model (ADR 0029). Each primitive comes with its own ADR when it is built (block entities with B5, the script API with the Wasm work of ADR 0013). The rules a mod's technical block follows, enforced by the API's shape:

- **State is what is finite, visible or predicted** (a machine's `facing`, `active`, `lit`, a multiblock's `formed`); everything unbounded or server-only lives in the block's **block entity** (inventory, stored energy, progress, configuration). Never an energy level or an item count in a state (the 64-state cap and the id budget).
- **Work runs when there is work** (ADR 0029 rules 1 and 2): no hook steps a block every tick for nobody and there is no random-tick hook. A block entity asks to be woken at a tick (a scheduled wake-up, AE2's sleeping ticks as prior art) or by an event (a neighbour changed, its chunk loaded, an input arrived); in between, its output is computed by catch-up from its stored start and rate, bounded in steps and replayed time.
- **`connects(group)` is visual only** (amendment of 2026-12-19, research `reports/Connected blocks and fences.md`, the audit's D04-7 and witness T4): it decides which neighbours a block's derived shape joins (a fence's arms), read identically by client and server, and never creates a server link, a record or an update; two packs' blocks join by sharing a group's name. Flows are a separate primitive.
- **Networks form server-side graphs updated by events** (rule 3), declared by a future `network` component (its own ADR, never `connects`): the engine maintains each network's graphs incrementally when a member is placed, broken, loaded or unloaded, through a bounded, budgeted queue, and hands a mod per-network aggregates (members, per-chunk counts) where it solves its own logic, for example a supply ratio constant between two events (Factorio's model), which makes catch-up exact. Connectivity is derived, never stored per block; network records are persisted, not rediscovered by loading every chunk.
- **Multiblocks** are a controller block whose block entity validates its structure on events inside a registered footprint, and records `formed` as its own state; members point to the controller.
- **Budgets per mod**: each mod's hooks and queues run within a per-tick budget the server measures, so one mod cannot take the tick (the server's cost follows activity whoever writes the logic).

> Summary: in the context of a modular voxel survival game whose worlds must outlive pack edits and whose server must hold 1000 players, facing block states, mods and technical blocks, we choose one id per typed state, blocks composed of typed data components (a closed engine set plus server scripts), a world table resolved at every open and never rewritten, and placement computed from the player's inputs by shared code, accepting a 64-state cap per block, a protocol bump and that machines and networks keep their unbounded data in block entities and run by catch-up and events.

### Consequences

- Positive: existing worlds open unchanged (bare keys resolve to default states); rollbacks are exact; no chunk, mesher or SQL change; one protocol bump; B3, B4 and G4 become per-state columns; technical blocks fit without a new state model.
- Negative: the 64-state cap forces some designs into block entities; derived states cost a few neighbour reads where they are used; components grow only by engine releases and ADRs (mods use scripts).
- What changes for agents and the code: `game_voxel` gains state keys and tables (B1-1, B1-2); `game_content` gains properties, components and resolution (B1-3, B1-4, B1-6); `game_sim` gains `placement_state`; `game_protocol` the new `Place` (B1-7); INV-16's wording gains "several rows may resolve to one state" (B1-4); the glossary gains block state, state key, canonical id, alias id, component, trait; `voxel-chunk-work` and `add-gameplay-system` skills get notes. Branches B1-1 to B1-10 of the report, about 1,200 to 1,800 lines.

### Confirmation

- Proptests: key round trip; `property(with_property(id, p, v), p) == v`; over random successive pack edits, ids dense and never reused, every row resolving to a state, an alias or a placeholder, **edit then revert = the original resolution**.
- A reopened world keeps its ids (`game_server` world database tests); a bare `core:oak_log` keeps its id after gaining `axis`.
- `placement_state` swept over every yaw boundary, face, hit and pitch: every output is a legal state; client prediction equals the server for an oriented block.
- Called into question if the id budget passes half on real content, or if a technical block needs a per-tick sweep: either needs a new ADR.

## Pros and cons of the options

The full comparison, sources and numbers are in `reports/Block states B1.md` (state storage costs, Bedrock's upgrade schemas, Vintage Story's and Luanti's models, Minecraft's state counts). In short: side bits or a side channel change the chunk format and the mesher for no budget gain at 32³ paletted chunks; per-block code or free scripts break INV-16 and prediction; renaming rows in place makes rollbacks lossy; a client-chosen state is a cheat surface and a protocol bump per new state shape.

## Open points and references

- A world-pinned fill value for a default that changes (deferred: authoring rule for now).
- Bedrock-style explicit state remaps for complex upgrades (later, beside aliases).
- The primitives for mods' technical blocks (block entities, wake-ups, the graph service, per-mod budgets): their own ADRs, B5 and the Wasm API; the research found no surveyed tech mod that fits ADR 0029, so a load test with bots precedes them. Open for those ADRs: partially loaded networks, signal logic as state, mass visual changes (500 lamps on one grid), the script-parameter schema format.
- The base pack's namespace becomes the game's name, `mossholm` (owner, 2026-12-13): `mossholm:stone` instead of `core:stone`, done after B1-4 through a namespace alias `core` → `mossholm` so existing worlds keep their ids without rewriting.
- Research: `reports/Block states B1.md`, `reports/Modular block components.md`, `reports/Block system.md`; ADR 0021, 0009, 0012, 0017, 0029; Bedrock block components and traits ([Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/)), not verified again for this ADR.

## Amendment of 2026-12-19 (ADR 0037): decision 3 after a content removal

The world table stays a record resolved at every open and never rewritten. A block whose pack
is gone is missing content: once a person accepts its removal (ADR 0037), its cells become air
and its ids are listed in `world_meta`'s `removed_blocks`. Putting the pack back afterwards
restores its ids, not its states; until a removal is accepted, putting an old pack back still
restores the exact original states.

## Amendment of 2026-12-23 (Proposed): what a block leaves in its place

A block that goes may leave another: the `becomes` component (block components plan) names one
per loss, `on_break` (a player breaks it), `on_wash` (a fluid washes it away, with `floodable`)
and `on_unsupported` (what held it is gone, with `requires_support`). Before it, each such block
needed a script.

- **Shared data.** The three names travel in the registry, its snapshot and its hash
  (`CONTENT_HASH_VERSION` 14): a player's break is predicted, so the client must know what it
  leaves. The other two are only read by the server; they stay beside the first so that one
  function (`BlockRegistry::left_by`) says what any loss leaves.
- **The state left** is the named block's default one, with the value of each property both
  blocks have where it has that value too (`keeps: false`: the default state alone). A block laid
  along an axis leaves one laid the same way.
- **What stands.** Nothing is left where it would not stand (its own `requires_support`). Where
  the cell that would hold it is in a chunk that is not loaded, nobody guesses: a player's break is
  refused, a lost support and a wash wait for that chunk (ADR 0038).
- **Players.** A break whose remains would hold a player is refused as a placement is; a loss
  nobody asked for leaves nothing instead.
- **Fluids** (ADR 0047). What a wash leaves takes the cell first; the fluid then enters when the
  new block holds fluids, and goes round it when not. What a wash leaves is never itself
  `floodable`, so no cell is washed for ever. Losses that come by themselves (a wash, a lost
  support) never lead back to the same block, through however many blocks: such a round is refused
  at load, over every pack, or two cells could take the whole budget of the block updates. A
  reaction that turns a block into a fluid is not a wash and leaves nothing.
- **Structures and falls** (ADR 0045). A cut that leaves a block is a cut: the rest falls unless
  that block holds it. The cells a collapse or a fall takes leave nothing: `falls` has its own
  `becomes` and `bad_landing`.
- **Refused at load**: a name no pack defines, air, the block itself, a fluid; `on_break` on a
  block that never breaks; the component on a fluid or beside `half_cell`, whose cell two blocks
  share.

Options not taken: the component as server data (the client would show an empty cell for a round
trip at each break); a list of drops or chances (items come with I1, and a random result could not
be predicted); a state in full in place of `keeps` (a pack would write one line per state).

## Amendment of 2026-12-26 (Proposed): 256 states

A block type may have **256 states**, not 64. ADR 0057 kept 64 until a pack needed more: the game pack's
signals do (ADR 0075). A wire that lies on any of six sides with sixteen strengths has 96 states, a
comparator set by a press 128, a counter 256.

256 is what the format already held (a value of a property is one byte, a state's place a `u16`), so
nothing else changes: the count is still made before anything is expanded, a file past it is refused with
each property's number of values, and the snapshot's decoder holds the same cap. A client of an earlier
version would refuse such a block: protocol 38. The other bound stays the 65,536 ids of a world, which
`cargo xtask content-report` counts: what is unbounded or the server's alone still goes in a block entity.

## Amendment of 2026-12-28 (Proposed): a property may change name

Decision 3 let a block change name (`aliases`) and a value go to another (`value_aliases`), not a property: one
renamed was one dropped and another added, so every placed block took the default. A block file may now say
`property_aliases: { "open": "opened" }`, the former name first. A stored key that writes the former name gives its
value to today's, then through `value_aliases`, which name the property as it is today. Nothing stored is
rewritten, so the old pack put back finds its states again.

- A former name is never a property the block still has, and today's always is: refused at load.
- A key that writes both keeps today's; of two former names of one property, the first in byte order. What is left
  over is dropped, and the start-up report says so.
- As the other aliases, they serve the resolution alone: never in the snapshot nor in the hash, so no protocol
  version.
