---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-08
decision-makers: project owner
consulted: research agents (reports/Block system.md, research_notes/Block system/block_data_model.md)
---

# ADR-0021: Block definition model: one id per state, engine behaviours selected by data, fields split by consumer

## Context and problem statement

A block is today a name, five flags and a colour (`crates/game_voxel/src/registry.rs`). Oriented blocks (furnace, stairs), lit or open states, mining rules, drops, sounds, placement rules, ticking and mod logic all need a place in the definition before content grows, and the choice of how states are stored touches chunks, the mesher, `game_sim` and the protocol. ADR 0009 ties world ids to names and forbids reusing an id; ADR 0012 sends the client a registry snapshot; ADR 0013 runs mod code server-side in Wasm.

## Decision drivers

- No change to the hot path: chunk storage, mesher, collision and network stay keyed by a `BlockId`.
- Everything a modder needs is data; code only where data cannot express it, and then on the server.
- The client gets exactly what it renders or predicts, nothing else (no drops, no scripts).
- Validation reports every error, with its file.
- YAGNI: fields arrive with the feature that uses them.

## Considered options

1. **One `BlockId` per state** (Minecraft Java runtime state ids, Bedrock permutations, Vintage Story variants).
2. **Block id + state bits per voxel** (Luanti `param2`, Veloren data bytes): a second per-voxel channel in chunks, mesher and protocol.
3. **Free-form scripted blocks** (Luanti `register_node` in Lua): rejected by ADR 0009/0013 for the client side, and gives no data-level validation.

## Decision

Chosen option: **1**, with a closed set of engine behaviours selected by data.

> Summary: in the context of a data-driven block system that must grow to oriented, stateful and modded blocks, facing the choice between per-state ids and per-voxel state bits, we decided for one `BlockId` per state, behaviours composed from an engine-defined closed set plus server-side script hooks, and per-consumer flat tables, to keep chunks, mesher, simulation and protocol unchanged, accepting a lifetime budget of 65,536 ids per world.

**States.** A block file declares optional `properties` (`facing: [north, east, south, west]`, `lit: bool`…). Each combination becomes a state with its own `BlockId`; the world table (ADR 0009) persists the full key `core:furnace[facing=north,lit=false]` (properties sorted by name; `[` is not allowed in names, so keys cannot collide with plain names). Budget rules: a block declares at most 64 states (validation error beyond); states derivable from neighbours (fence and glass-pane connections) are **never** stored, the mesher computes them; large per-block data goes in a block entity. A property **added** by a pack update renames the existing ids in place (old key = new key with the default value); **removing** a property, which merges ids, needs an ADR 0009 amendment first.

**Behaviours.** A block lists `behaviors`, a closed RON enum implemented by the engine and parameterised by data (`orientable(on: horizontal)`, `falls`, `replaceable`, `requires_support(side: down)`…), plus `script("ns:name", (..))` for mod logic. Script parameters are validated at load against a schema exported by the Wasm module (ADR 0013); script hooks run **on the server only**, skipped through a per-id "has hook" bitset. A new engine behaviour is a code change with its tests; a new mod behaviour is a script.

**Fields grouped by concern**, each arriving with its feature:

| Concern | Fields | Consumer | When |
|---|---|---|---|
| Identity | id from the path (ADR 0011 amendment), `properties` | all | B0/B1 |
| Physics | collision shape, light opacity, friction, climbable | sim + client | B3/B4 |
| Rendering | appearance reference (ADR 0022), render bucket, light emission | client | B2/B4 |
| Placement | behaviours `orientable`, `replaceable`, `requires_support` | sim + server | B1 |
| Mining | break time, tool tier, material (sound set) | client (prediction, sounds) + server | with items |
| Drops | loot table | server only | with items |
| Ticking | random / scheduled ticks | server only | with the scheduler |
| Scripts | `script(..)` behaviours | server only | with the Wasm runtime |

**Registry layout.** Definitions are flattened at load into per-id tables split by consumer: a small shared core (`flags`, shape id) for `game_sim` and the mesher, a render table on the client, a gameplay table on the server. The snapshot sent to the client (ADR 0012) contains the shared core, rendering, placement and mining data, never drops, scripts or tick rules. The current `BlockFlags` stay as the shared core; `SOLID` will split into "has collision" and a per-side support mask with the shapes (ADR to come, step B3).

### Consequences

- Positive: chunks, mesher, collision and protocol are untouched by states; modders get validated, documented fields; the client never learns server-only rules.
- Negative: the 65,536-id lifetime budget must be watched (a load-time report of ids used); state explosion is prevented by validation, not by design.
- For code and agents: `game_content` gains `properties` and `behaviors` with validation; `game_voxel::BlockRegistry` gains state lookup (`state_of(id)`, `with_property(id, name, value)`); the `voxel-chunk-work` and `add-gameplay-system` skills document "state = id"; `docs/GLOSSARY.md` gains *block state*, *behaviour*, *state key*.

### Confirmation

- Tests: state expansion order is deterministic; the persisted key round-trips; adding a property keeps old worlds loading with the same ids; more than 64 states is refused; a behaviour with unknown parameters is refused with its file and line.
- Load-time log of ids used versus the 65,536 budget.
- Reconsider if a pack legitimately needs more than 64 states per block or the id budget passes half its size.

## Pros and cons of the options

### 1. One id per state (chosen)
- Pro: no second per-voxel channel; paletted chunks cost the same as (id, state) pairs; Minecraft Java and Bedrock prove it at scale.
- Con: lifetime id budget; renaming rules when properties change.

### 2. Id + state bits
- Pro: no id growth with states.
- Con: changes chunk storage, codec, mesher, collision and protocol; Luanti's `param2` meaning differs per block, a source of bugs.

### 3. Scripted blocks
- Con: no data validation, code on the client side forbidden by ADR 0009/0013.

**Amendment (2026-12-08, ADR 0023):** the Mining concern takes the form `mining: (ticks, tool, tier, requires_tool)` on the block, evaluated with the tool's `tool: (class, tier, speed)` by one integer function in `game_sim`; a block may opt out of its generated block item with `item: none`.

## Open points and references

- WIT shape of script parameter schemas (with ADR 0013 implementation).
- Sources: `reports/Block system.md`; Minecraft block states and chunk format, Bedrock permutations and custom components, Vintage Story block types, Luanti nodes and groups, Terasology block families.
