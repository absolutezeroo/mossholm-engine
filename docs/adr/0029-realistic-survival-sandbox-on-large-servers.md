---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-12
decision-makers: the owner
consulted: Claude Code (conversation of 2026-12-12)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0029: Realistic survival sandbox on large servers: 100 players with ease, 1000 as the target

## Context and problem statement

The project was framed as a "cartoon-style voxel MMORPG" (classes, loot, economy, RPG combat: ADR 0002, 0006). On 2026-12-12 the owner redirected the game: it becomes a **survival sandbox with realistic mechanics**, in the genre of Vintage Story, rather than an MMORPG. The owner kept, and sharpened, the scale goal: a server must hold **100 players without any issue and 1000 players without any issue**. The owner wants this game to do better than common survival servers, whose cost grows with the loaded world: Minecraft ticks each dimension in a sequential loop and gives every loaded chunk section `randomTickSpeed` (default 3) random block ticks per tick, whether or not a player looks ([Tick](https://minecraft.wiki/w/Tick)); Folia's parallel regions only help while players are spread out, since touching regions merge, and ask for at least 16 cores ([Folia](https://github.com/PaperMC/Folia), [overview](https://docs.papermc.io/folia/reference/overview)). The question: what is the product, and what does it require of every future mechanic?

## Decision drivers

- The owner's product vision: survival, crafting in steps, a world that reacts realistically (seasons, food, heat, geology).
- Scale is a differentiator, not an option: 100 players with ease, 1000 per server as the target.
- The foundations already built (authoritative server, integrated server and LAN, one database per world, data-driven packs, server-side mod code) must keep their value.
- Realistic mechanics multiply what the server simulates; their cost must stay bounded.

## Considered options

1. **Change nothing**: keep the MMORPG framing (classes, loot tables, economy first).
2. **Survival sandbox on small servers** (a few to a few dozen players), which would simplify interest management, bandwidth and persistence.
3. **Realistic survival sandbox on large servers**: 100 players with ease, 1000 as the target, every mechanic designed for that cost model.

## Decision

Chosen option: **3**, because it is the owner's vision and keeps the scale goal that option 2 drops; option 1 no longer describes the game.

> Summary: in the context of a voxel game turning from an MMORPG into a realistic survival sandbox, facing the server cost that realistic mechanics add, we choose large servers (100 players with ease, 1000 as the target) with a simulation whose cost follows player activity, to achieve servers that do not degrade the way common survival servers do, accepting stricter design rules for every mechanic and an unproven 1000-player target until it is measured.

Genre reference only: mechanics, content, names and visuals are our own; nothing is taken from Vintage Story or any other game. The art direction is unchanged (low-poly voxel, toon shading): "realistic" applies to the mechanics, not to the look. *Amended by ADR 0044 (2026-12-21, Proposed): the base rendering is plain voxel shading; the toon look and cast shadows become shader packs.* *Note (2026-12-25): the game pack's block textures are for now those of the Faithful 32x resource pack, and many of its blocks bear common names of the genre; what is third-party, and its licence, is in `content/mossholm_survival/CREDITS.md`. The owner reviews it before any release.*

### Consequences

- Positive: no code changes; the existing foundations (ADR 0002, 0003, 0006, 0009 to 0014, 0018, 0020) stay valid as they are. The roadmap's order (foundations before gameplay) stays.
- Negative: every realistic mechanic must be designed against the cost model below, which costs design time; the 1000-player target is not measured. Two known limits of the network stack stand in its way:
  - lightyear's netcode server accepts `MAX_CLIENTS` = 256 clients by default, configurable with `ServerConfig::with_max_clients` (checked in `lightyear_netcode` 0.31.0, `src/server.rs`); our own ceiling is `MAX_PLAYERS` = 16 (`game_server` config), to be raised only with measurements;
  - entity replication goes through bevy_replicon (0.45.9 in `Cargo.lock`) since lightyear 0.27, and its change collection was profiled as roughly proportional to replicated entities × replicated components × connected clients ([lightyear#1350](https://github.com/cBournhonesque/lightyear/issues/1350), open). No published benchmark of lightyear or Replicon with hundreds or 1000 clients was found; lightyear's own replication benches go up to 16 clients.
  No primary source was found of one unsharded voxel world holding about 1000 players: BitCraft splits its world into region databases ([SpacetimeDB and BitCraft](https://bitcraftonline.com/news/spacetimedb-and-bitcraft)), and proxies such as Velocity front separate servers, not one world.
- What changes for agents and the code: the **cost model**, a design rule for every mechanic, recorded in `docs/ARCHITECTURE.md`:
  1. The server's cost follows player activity, not the size of the loaded world: no periodic sweep over loaded blocks (no "random ticks").
  2. Processes that last (crop growth, food spoilage, firing, cooling) store their start time and are evaluated when someone observes them or when their chunk loads (catch-up), never stepped every tick while nobody looks. A catch-up's own cost is bounded: a capped number of steps, and a cap on the elapsed time it replays. Vintage Story does the same for crops, replaying 3 to 4 hour steps with the climate of each past date and never more than a year (`BlockEntityFastForwardGrowth.cs` in [vssurvivalmod](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BlockEntityFastForwardGrowth.cs)), and computes spoilage from timestamps stored on the stack ([`Collectible.cs`](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Collectible.cs)); prior art for the rule, not code to copy.
  3. Block updates (falling soil, collapses) are triggered by events (a neighbour changed), never by polling.
  4. Climate and seasons are pure functions of position, seed and world time, not stored state advanced every tick.
  5. Bandwidth per player is budgeted (chunks, entities) as already required by ADR 0003 and 0014.
- Items: realistic mechanics put changing state on stacks (temperature, freshness). ADR 0023's per-stack difference can carry it, but its merge rule (equal difference) does not fit values that change over time; this will need its own decision when such items arrive.

### Confirmation

- Review of each mechanic's design against the cost model (design and `reviewer` pass).
- A load test with bots (skill `testing-strategy`) before gameplay features build on the network: tick duration, memory and bytes per client at 100, then 1000 simulated players. If one process cannot hold 1000 players within the tick budget (ADR 0002), a new ADR decides how (network stack, sharding of the world across processes, or a revised target).
- ADR 0006's note of 2026-12-08 (SQLite per world, PostgreSQL re-evaluated for a large server) is re-examined with the same load test.

## Pros and cons of the options

### 1. Change nothing
- Pro: no document to change.
- Con: describes a game the owner no longer wants to make; RPG-first priorities (classes, loot, economy) would come before survival systems.

### 2. Small servers
- Pro: simpler interest management, bandwidth and persistence; closer to what common survival servers handle today.
- Con: drops the owner's scale goal; the very limitation the owner wants to beat would be designed in.

### 3. Large servers with an activity-bound simulation
- Pro: keeps the foundations and the scale goal; the cost model gives each mechanic a concrete test.
- Con: stricter design; the target is unproven until the load test.

## Open points and references

- Load test: placed by the owner on 2026-12-12 in Phase 3 of `docs/ROADMAP.md` (row LT, before networked gameplay); harness decided by ADR 0030, plan in `reports/Server load testing with bots.md`. It measures the replication cost per client (lightyear#1350) as well as the tick, and needs `MAX_PLAYERS` and the netcode client cap raised for the test only.
- Whether a single world shared by 1000 players needs one process or several (region shards like BitCraft, regions ticked in parallel like Folia, with its limit when players crowd one place).
- The cost model becomes INV-30 in `docs/INVARIANTS.md`; its check is review until the load test exists.
- Per-stack changing state (temperature, freshness) and stack merging: a future ADR, amending ADR 0023.
- ADR 0002 mentions RPG-style combat; combat remains (creatures, survival), so 30 Hz is kept. ADR 0002, 0003 and 0006 carry an amendment pointing here.
- Research for this ADR (2026-12-12): Minecraft tick and random ticks ([wiki](https://minecraft.wiki/w/Tick)), Folia ([README](https://github.com/PaperMC/Folia), [FAQ](https://docs.papermc.io/folia/faq): its test server peaked at about 330 players), Vintage Story's crop catch-up and spoilage (links above; its server config defaults to 16 clients, [Server Config](https://wiki.vintagestory.at/Server_Config)), lightyear's releases and issue #1350, BitCraft. Not verified: any official player limit for Minecraft, Vintage Story or Hytale servers.
