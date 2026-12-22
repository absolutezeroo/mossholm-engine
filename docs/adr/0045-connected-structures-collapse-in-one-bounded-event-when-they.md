---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-21
decision-makers: the owner
consulted: research `reports/Arbres dynamiques et abattage.md` (notes in `research_notes/Arbres dynamiques et abattage/`)
---

# ADR-0045: Connected structures collapse in one bounded event when they lose the ground

## Context and problem statement

The owner wants trees like the Minecraft mod Dynamic Trees: cutting a tree's base brings the whole tree down at once, without breaking every block (2026-12-21). The owner also set the rule this must follow: "tomorrow I want to create a block that breaks everything, I can: that's modularity". So felling must not be code written for trees: it must be an engine capability any pack's blocks opt into (a giant mushroom, a crystal pillar, a mod's structure), trees being its first user. Today a broken block only drops what stands on it through ADR 0038's support rule, one neighbour at a time; nothing removes a whole connected structure, and ADR 0029 forbids any sweep or tick that would do it lazily.

## Decision drivers

- Modularity: a pack declares the behaviour in data, with no engine code naming its blocks (INV-16, ADR 0039).
- ADR 0029: the cost follows the player who breaks, bounded, never a sweep of the loaded world.
- Server authority and persistence: one atomic edit (ADR 0024 journal), never a half-removed structure.
- Bandwidth: a felled tree of hundreds of cells must not cost hundreds of messages per watching player.
- Players' builds are never taken by a felling.

## Considered options

1. **A generic `collapse` component**: a block type declares which structure it belongs to; breaking a member removes, in the same server event, every part of the structure that no longer reaches the ground, bounded by a cap; clients animate the fall.
2. **Tree-specific felling code** in the server, keyed on the survival pack's tree blocks.
3. **ADR 0038's support chain only**: each block needs the one below it; removal cascades one support check at a time through the budgeted update queue.
4. **Scripts only (ADR 0013)**: leave felling to a mod hook `on-block-broken`.

## Decision

Chosen option: **1, a generic `collapse` component**, because it is data any pack uses, bounded by construction, and atomic; option 4 stays the way to go beyond it.

- **Data.** `collapse(structure: "ns:name", cap: ..)` on a block type (per type, shared): blocks of one structure name are members. Membership and the links between members come from the shapes' derived connections (ADR 0034: fences, speleothem stacks, a branching block's six-face masks): two members are linked when their connection says so. A structure may name the blocks a member **owns** (`owns: (blocks: "#ns:tag", cluster: ..)`, the cluster a shape of cells around a member): the tree's leaves around its twigs. Nothing in the engine names a tree.
- **Grounded.** A connected part of the structure is grounded when one of its cells connects into a full face of a block that is not a member, or touches an unknown or unloaded cell (ADR 0038's "unknown never breaks").
- **The event.** On a validated break of a member, the server floods from the broken cell's linked neighbours through links, at most `cap` cells (and a `server.ron` ceiling, `collapse_max_cells`, about 4,096, which a pack may lower, never raise). Every part not grounded falls: its cells become air, and its owned cells go by ownership stamps (cells stamped by a removed member's cluster, minus those stamped by a surviving member's, the same stamps generation used). Over the cap, only the broken cell breaks. Blocks resting on what fell go through ADR 0038's existing lost-support path (a collapse only writes air).
- **Atomic.** One tick's journal (ADR 0024), all or nothing against the modified-chunk caps: if every chunk the structure spans cannot be admitted, the whole collapse is refused and only the broken cell breaks. Drops, once items exist, join the same transaction (INV-07).
- **Wire.** One `StructureCollapsed { cut, toward, seed }` message, then one `BlocksChanged { chunk, revision, cells }` per chunk, on the ordered `World` channel: no geometry travels, the client holds the blocks and derives the links. Both are new messages: a `PROTOCOL_VERSION` bump, bounded decoding, a fuzz target, a `reviewer` pass (separate ADR 0012/protocol work at its step).
- **The fall** is the client's alone: before applying the edits it copies the falling cells, meshes them with the terrain mesher and rotates the mesh about the cut toward `toward`. No damage at first; if damage comes, the server computes the swept arc once at the cut.
- **Builds are safe** by content: the survival pack's tree blocks (`<wood>_branch`, the `branching` component) are their own blocks, not placeable (the owner's choice of 2026-12-21), so no player-placed log is ever a member. A pack that lets players place members accepts that they collapse.
- **Beyond it**: a behaviour no component covers ("a block that breaks everything around it") is a server-side script (ADR 0013, `on-block-broken -> list<command>`), held to the same caps and budgets.

> Summary: in the context of trees that must fall at once and of a modularity where any pack block can behave so, facing ADR 0029's cost rule and the need for atomic, cheap updates, we choose a generic `collapse` component (structure membership from derived connections, a bounded flood, grounding, ownership stamps, one journaled event, a client-side fall), to achieve Dynamic-Trees-like felling for any content, accepting a cap above which only the cut cell breaks and two new protocol messages.

### Consequences

- Positive: trees, giant mushrooms, crystal pillars or a mod's structures fall the same way, declared in data; one event per break, bounded; a felled tree costs two to three small messages per watching client instead of hundreds (about 1.2 to 1.4 KB against 4 to 5 KB for a 350-cell tree, estimate).
- Negative: a structure larger than the cap does not collapse (by design); correctness depends on the links being the structure's real topology: for trees, the invariant that a branching cell touches no cell of its own type but its parent and children (ADR 0015 forests amendment, enforced by the grower, the code validator and generation's priority pruning); a protocol bump and a new persistence path (one journal for many cells).
- Code and agents: `game_content` gains the component (validation, snapshot and hash if the client needs membership to animate: it does, so `CONTENT_HASH_VERSION` + 1); `game_server` gains the collapse system (flood, grounding, stamps, journal); `game_protocol` the two messages; `game_client` the fall animation. INVARIANTS: a collapse is always bounded by the smaller of its type's cap and `collapse_max_cells`, and is all or nothing.

### Confirmation

- Headless server tests: cut a limb (only beyond it falls), cut the base (all falls, the stump stays), a cap reached (only the cut cell breaks), an unloaded neighbour counts as grounded, a refused admission leaves nothing removed, a neighbour tree's leaves survive; a test pack's non-tree structure collapsing with the same component.
- Protocol golden, fuzz target and `reviewer` pass on the two messages; a bot load test with 100 clients watching repeated collapses.
- Called into question if a measured collapse of a capped structure costs more than a tick's budget on the server (then the flood is spread over ticks with the structure locked).

## Pros and cons of the options

### 1. A generic `collapse` component
- Pro: data-driven, reusable by mods, bounded, atomic, cheap on the wire.
- Con: needs derived links that equal the real structure (the tree invariant) and a cap.

### 2. Tree-specific felling code
- Pro: simplest for trees alone.
- Con: engine code naming game content (against ADR 0039); no other structure can fall; the owner's modularity rule refuses it.

### 3. ADR 0038's support chain
- Pro: no new mechanism.
- Con: a support need is local (one neighbour), so a branching tree cannot express "held by the trunk", and the cascade costs one update per cell through the queue, hundreds of messages, a visible collapse spread over ticks.

### 4. Scripts only
- Pro: fully general.
- Con: every pack would rewrite the same flood; the script host (ADR 0013) does not exist yet; a declarative component is predictable and checkable at load.

## Implementation note (forests stage X1, 2026-12-21)

- **Membership stays on the server.** The client needs no membership to animate: the cells that fall are exactly those the `BlocksChanged` after a `StructureCollapsed` remove, which it copies before applying them (stage X2). So `collapse` is a server-scoped component (`game_content::Scope::Server`), carried by `LoadedPacks::collapse` (type name to `CollapseRule`) to the world's ids (`game_server::edit::CollapseRules`, built when the world opens); the registry, its snapshot and `CONTENT_HASH_VERSION` are unchanged (the decision above expected a hash bump).
- **Links and the ground**, as implemented (`game_server/src/edit/collapse.rs`): members of one structure are linked when face neighbours, two branching members only when of one type (their arms join); a part is held by an unknown cell, or by a full face of a block that is neither a member nor owned (a branching member: only below, where its arm goes into a full top face, the rule `branch_arms` draws). A component of the flood stops as soon as it is held.
- **Owned cells**: `owns: (blocks, around, radius, height)`, the disc a feature cover stamps (`cover_offsets`' rule), never naming a member; an owned cell goes when a removed member (a fallen one, or the cut itself) of radius `around` or less stamps it and no member left (of any structure owning that block, in its own disc) does; a cell where such a keeper could stand that is not known keeps it (ADR 0038). Cutting a twig's tip therefore takes the leaves it alone held, nothing else. The survival pack gives each `<wood>_branch` the widest cover its kinds grow (the jungle's: the giant's 3, 3, 1), so a felling takes its own leaves and keeps a neighbour's. Owned cells are bounded at four per cell of the cap.
- **Wire**: `BlocksChanged` carries at most 128 cells (the protocol's 1,200 bytes), each cell one revision, so a chunk's changes split into several messages without new rules for the client; protocol v14 (unreleased).
- **Measured** (release, 2026-12-21, `collapse_of_generated_structures_measured`): every member without a member under it in a generated jungle (seed 42), 2,085 cuts: the slowest plan 3.9 ms, the largest fall 185 members and 594 owned cells, well inside a tick. Default `collapse_max_cells` 4,096 (the code ceiling); the pack's trees cap at 2,048.
- **The fall** (stage X2): the client copies the cells the changes after a `StructureCollapsed` remove, meshes them with the terrain mesher (without the random texture turns the shader takes from the world position) and turns them a quarter about the cut toward `toward`, the angle growing as the square of the time, over `client.ron`'s `fall.fall_ms`, then takes them away; `seed` is unused so far.
- A 2×2 base holds while one of its four cells stands (each is a member linked to the rest).
- **Player-placed owned blocks** (the owner's choice of 2026-12-21, open point (1) below): a `placed` trait marks a block a player places (`placed=true`, `game_sim::placement_state`); `CollapseRules` never counts such a state as owned, so leaves a player places stay when a tree is felled. The survival pack's leaves carry it.
- **Open, for the owner** (review of X1): (1) owned blocks may be placeable (resolved above): the survival pack's leaves are, so leaves a player places within a felled tree's disc, stamped by no member left, go with it, against the driver "builds are never taken" (options: generated leaves of their own, not placeable, as the wood; a persistent state; or accept it); (2) no per-tick budget on collapses: each is bounded (3.8 ms measured at worst), their number per tick only by the players and the edit cooldown (6 ticks); the bot load test with clients felling and watching is this ADR's confirmation, still to run.

## Open points and references

- The cap's default, from a measured collapse of the largest shipped tree (stage X1).
- Whether a pack may let players place members (a "built structure collapses" game rule) or a `persistent` state per member, decided when items come (stage L1).
- Damage and a falling-entity physics: deferred; the swept-arc computation if wanted.
- Research: `reports/Arbres dynamiques et abattage.md`; Dynamic Trees (MIT), Vintage Story `ItemAxe.cs` (bounded flood, 2,500 cells), Rust devblog 186 (client-side fall).
