---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0096: A creature belongs to its chunk, moves by a player's inputs, and is told by messages

## Context and problem statement

The owner wants a living world (2026-12-27). Creatures move, last, and are seen by many, on a server meant for 100 players
with ease (ADR 0029). Who owns one, what moves it, and how do clients learn of it? ADR 0006 says creatures are not saved.

## Decision drivers

- The cost follows the players, not the loaded world (INV-30); a tick may take 16 ms in all.
- What moves and harms players moves and harms creatures, with nothing written twice (ADR 0055, 0086).
- An animal somebody raised is still there tomorrow, once and only once.

## Considered options

1. **Kept by the server alone, moved by `step_player`; clients told of what changes and working out the way.**
2. Entities replicated by lightyear, as players are.
3. Positions sent several times a second by messages of our own.
4. Never saved, drawn again from the seed, as ADR 0006 had it.

## Decision

Chosen: **1**.

> Summary: in the context of hundreds of creatures near many players, facing a replication whose cost grows with every
> pair of entity and client, we choose creatures owned by the server and followed by the clients from what they are
> doing, to pay only when one changes its mind, accepting our own messages and the same movement run on both sides.

1. **On the server**, a creature is an entry of one resource, as a stack that lies is, not an entity: no system written
   for players meets one by accident, and what moves them is a function that tests call. It holds what a body has. How
   the gauges' code, today written for players, serves them is settled: `GaugesHeld`, worked out from the tick.
2. **Its mind writes a `MoveInput`**, and `step_player` moves it. It is granted no ability a file does not give.
3. **At rest it is not stepped** until it decides something or a cell near it changes, as a stack that lies (ADR 0091).
4. **Clients** hold those of the columns near them. A message gives the exact state and the input held from
   then on; the client steps the same function from the moment it hears, and what then parts the two fades. No tick is
   told: a creature answers to nobody's keys, so a tenth of a second late is not seen. The server says again
   at each change, once in two seconds while it moves, and once it stands. Named by a number of this run, never by its row
   nor an `Entity`; its kind by its name, by which the client finds its look, and its body by its number, which the
   content snapshot has. So the files of creatures are the server's alone, and out of the content hash.
5. **A channel of its own**, ordered and reliable, so that a flow of chunks does not hold creatures back. It asks the
   link's budget, as every bulk does.
6. **Saved with its chunk**: one row by an identity never used again, written when it crosses, when the players leave it,
   now and then while it lives, and when it dies; not at the chunk's saves, which follow edits. Death, and what it gives, are one commit. This amends ADR 0006 ("Not persisted: NPCs and mobs").
7. **Where they come from** is the packs' (`spawns/`): with the land, once for each piece, which is recorded in the commit of
   the creatures themselves; or over time, around players, out of sight. One a pack says `leaves` is never saved.
8. **Far from every player it is still**, and caught up in one bounded step when someone comes back.

### Consequences

- Positive: nothing at rest, no bytes for one that walks straight; belts, currents, ladders and statuses act on it.
- Negative: a client that lacks a chunk draws a way that differs until the next word; the movement of creatures costs the
  clients too; two creatures never push one another (they steer apart).
- What changes: a protocol version, a channel, a migration, `docs/ARCHITECTURE.md`.

### Confirmation

- A creature followed by a client under delay and loss is where the server has it at each message (test).
- 1,500 creatures, 600 of them walking, 100 bots: their share of the tick at most 4 ms at the 99th percentile, and their
  bytes at most a quarter of the players'. **Measured in step V1, before any mind is written.** Past it, both
  radii shrink and fewer come near each player, then option 3 is looked at again for what is far.
- Kill tests: no creature twice, none lost once its chunk was saved, no gift without its death.

## Pros and cons of the options

### 2. Replicated by lightyear
- Pro: spawning, visibility and smoothing exist.
- Con: replicon visits every (entity, client) pair whose archetype changed; ADR 0032 works around that for players alone.

### 3. Positions several times a second
- Pro: simple, never wrong for long.
- Con: about ten bytes each, ten times a second, for each client: what players cost, times fifteen.

### 4. Never saved
- Pro: no migration.
- Con: no farm, no name, no trust; a death would come back with the chunk, and with it what it gives.

## Open points and references

- `docs/specs/creatures.md`: plan, cases, sources.
