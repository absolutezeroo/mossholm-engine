---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-13
decision-makers: the owner
consulted: research agents (reports/Player interest management.md)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0032: Player interest management: a server grid of chunk columns drives replication visibility, then distance bands and a visible cap for crowds

## Context and problem statement

Every player is replicated to every client (`game_net::replicated_player`: `Replicate::to_clients(NetworkTarget::All)`). The load test (ADR 0030, LT-8, `research_notes/Server load testing with bots/lt8_runs.md`) measured the cost: from 50 to 100 bots, replication's median grew about 4.8 times and the tick's p99 reached 13.3 ms against the 16 ms budget of a 30 Hz tick (ADR 0002). ADR 0003 planned "visibility through a grid of regions around the player, plus a per-client bandwidth budget" and the `server-authority-review` checklist asks that visibility filter out entities out of range; neither exists. ADR 0029's target (100 players with ease, 1000 as the goal) cannot be reached without it. This ADR decides how the server chooses which players each client receives, and how often. It amends ADR 0003's "Entity replication" row; it does not change the wire format.

The research (`reports/Player interest management.md`, three notes in `research_notes/Player interest management/`) read lightyear 0.31.0 and bevy_replicon 0.45.9 at source level:

- replicon keeps per client a set of hidden entities (visible by default); a hidden pair costs no bytes and no serialization, but `collect_changes` still visits it every tick its archetype changed (players move every tick), so hiding removes bandwidth and per-pair writing, not the per-pair loop (replicon #799: about 20 to 25 ns per pair on 0.45.7);
- lightyear rooms use a `u16` `RoomId` whose allocator never frees and panics on exhaustion, and re-evaluate all clients or all entities on every membership change; a `VisibilityFilter` is immutable and evaluated only on insert, so it cannot follow a moving player;
- replicon 0.45.11 (2026-12-06, semver-compatible with lightyear 0.31) caches each client's visibility per entity (reported 225 → 48 ms for one `collect_changes` pass with 1000 bots).

## Decision drivers

- Server cost per tick must follow player activity, bounded per tick whatever players do (INV-02, INV-30): a teleport or a whole crowd crossing a border in one tick must not cost an unbounded amount.
- The predicted own player must never disappear from its owner; nothing must reach a link before `Ready` or after a refusal (step N8-3).
- No visible churn: a player walking along a border must not be spawned and despawned on the observers every few ticks (on the client, gaining a player builds its whole character model).
- Crowds: 100+ players in one spot is where interest management alone gains nothing; the design must have room for rate and count limits.
- Every tunable in the validated config (INV-22); the fewest library internals depended upon (replicon plans a visibility rework).

## Considered options

1. **Rooms per grid cell** (lightyear `Rooms`): rejected. Panics when `RoomId` runs out, never frees ids, O(clients) or O(entities) work on every crossing; the docs call rooms "semi-static".
2. **A distance `VisibilityFilter`**: rejected. Immutable and evaluated only on insert: it never follows a moving player.
3. **Our own grid of cells driving one manual visibility bit** (`ClientVisibility::set` through lightyear's `VisibilityExt`): chosen. Work only on the pairs at the moving edge of a player's window.
4. **Several replicon worlds (shards)**: rejected for now. lightyear 0.31 expects one world for replication and connections (#1350), and an open world has no disjoint shards. Kept as the escape hatch if 1000 players in one region is ever required.
5. **Change nothing, rely on replicon 0.45.11**: rejected as the answer, kept as a step. It lowers the constant, not the N × N curve, and sends every player's bytes to every client.

## Decision

1. **Interest cells are chunk columns** (32 × 32 blocks, horizontal only in this version: a player's cell is its feet's `ChunkPos` without `y`). The server keeps an index of the players in each cell, updated when a player's cell changes, never by sweeping.
2. **Binary relevance with hysteresis.** A pair (observer link, player) becomes visible when the Chebyshev cell distance is at most `R`, hidden when it exceeds `R + h`, and keeps its state in between. Defaults: `R` = 4 cells (128 blocks, the player tracking range of Paper for Minecraft), `h` = 1. `R` is a server setting of its own, separate from the chunk streaming radius, capped at the drawn chunk radius (a player is never shown standing on terrain its observer has not drawn). A link never chooses its own `R`.
3. **Visibility is set on crossings only**: when a player changes cell, the server diffs the cells entering and leaving its window and sets the bit for the affected pairs, both ways (who it now sees, who now sees it). A teleport is a full recomputation for that player. The work is bounded per tick (`interest_crossings_per_tick`): crossings beyond the budget wait in a queue (coalesced per player) for the next ticks; a waiting player keeps its old visible set meanwhile.
4. **Three pairs are guarded, each by a test**: a player is never hidden from its own link (the predicted copy would be despawned); a new player is hidden from far links in the frame it spawns (replicon's default is visible); a link before `Ready`, refused or quarantined receives nothing (it has no `ReplicationSender`, unchanged).
5. **Leaving despawns** (replicon's `WhileVisible`, lightyear's default for `Replicate`): the client despawns the remote player and its character. Hysteresis bounds the churn; the client spawns character models under a per-frame budget, nearest first (a `client.ron` setting). A retained copy (`lose_visibility_retained`) is rejected: the client would get no signal (replicon #740), keep a silent ghost, count a stale body in edit prediction, and keep a position the server meant to hide.
6. **Filters combine with AND**: the interest bit is one filter among others; ADR 0031's spectator `Presence` filter keeps hiding a spectator inside the radius.
7. **Crowds, later layers in the same module**: (a) **distance bands** through replicon's per-client `PriorityMap`, set by the crossing diff (far visible players receive mutations less often; spawns and despawns are never delayed); (b) a **visible cap** `K` per link, nearest first, with its own hysteresis, an always-include hook (party, target) and a bounded recompute per tick. Values come from crowd measurements (starting near 64). lightyear's per-link byte quota stays off, a safety net only.
8. **bevy_replicon 0.45.11 first**, as its own measured step (only `Cargo.lock` changes).
9. **1000 players**: even with perfect interest management replicon visits every (moving player, client) pair per tick (about 25 ms at 1000 × 1000 on replicon 0.45.7). 500 looks reachable; 1000 in one server needs replicon's announced visibility rework or sharding, decided by the measurement of step 10 in a later ADR.

**One-sentence summary**: in the context of player replication growing as N × N and a 16 ms tick budget, facing rooms that panic and filters that cannot follow movement, we decided for a server grid of chunk columns that sets replicon's visibility bit on cell crossings, with hysteresis, the own player always visible and a per-tick budget, followed by distance bands and a nearest-first visible cap for crowds, to reach 100 players with ease and measure the way to 1000, accepting that hidden pairs still cost replicon a visit each tick and that 1000 players may need a library change or shards.

## Consequences

- Good: bytes per client follow the players near it, not the server's population; spread-out servers scale far past today's 100; the authority checklist's visibility item is met; positions of far players no longer leak.
- Good: no wire change (`PROTOCOL_VERSION` unchanged); the protocol golden of registration order must stay unchanged, or a bump follows INV-06.
- Bad: new server state (cell index, per-link visible sets) and new invariants to test; tests that assumed everyone sees everyone (players a few blocks apart today) must keep their players within `R`.
- Bad: crowds gain nothing until the bands and the cap; the client must budget character spawns.
- Code: a new server module (`player_interest`, pure index with proptests against a brute-force reference, then the Bevy side), a `game_net` wrapper over `VisibilityExt`, settings `entity_interest_radius`, `entity_interest_hysteresis`, `interest_crossings_per_tick` (then bands and cap), metrics (visible players per link, visibility changes per tick, replication bytes per link). The plan's ten steps are in `reports/Player interest management.md` and row IM of `docs/ROADMAP.md`.

## Confirmation

- Tests: the three guarded pairs; a far player never received, not even one tick; walking away despawns on the observer only past `R + h`; oscillating on a border toggles nothing; teleport far and back; all players crossing in one tick stay within the budget; a spectator stays hidden inside `R`.
- Load test (`cargo xtask load-test`, crowd-only and spread-only mixes): spread-only 100 replication p99 at most half of the step before; default mix 200 PASS with tick p99 ≤ 16 ms; after bands and cap, crowd-only 200 and 500 PASS.
- Called into question if a 200-bot default mix still fails after step 6, or if replicon's visibility rework changes `ClientVisibility`.

## Open questions

- The size of one player's replicated update on the wire, and the bytes per link today (step 1 measures them).
- Whether lightyear's visibility plugin changes the registration golden.
- How the client's smoothing of the other players (ADR 0003, amendment of 2026-12-25) behaves with mutations spaced by distance bands: it stops between two updates farther apart than its delay.
- The frame cost of one character spawn on the client (sets the spawn budget).
- Vertical interest (caves, towers): horizontal only until measured.
- Implementation note (IM-4, review): `R` is checked against the drawn radius along the axes only. Interest is a square of columns and the drawn terrain a disc, so in the corners and in the band a player may stay visible up to about `(R + h + 1) × √2` chunks, past the drawn edge, where the fog hides it. A strict bound (`2 (R + h + 1)² ≤ drawn²`) would make the default radius 2 columns: to decide with the measurements.
