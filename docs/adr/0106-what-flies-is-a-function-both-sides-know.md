---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-31
decision-makers: the owner
consulted: none
---

# ADR-0105: What flies is a function both sides know

## Context and problem statement

Items are thrown and drawn (step C7 of `docs/specs/item-components.md`). What leaves the hand goes fast, meets blocks and bodies, and may be
the real stack, to be picked up again. Who moves it, who says what it met, what do the others receive, and where is the stack meanwhile?

## Decision drivers

- The server alone says who shot, how hard and what was met (INV-01, INV-02).
- A stack is never copied nor lost, the process killed at any moment included (INV-23).
- The cost follows the flights, not the players nor the loaded world (INV-30); a flight costs its watchers two messages, not one a tick.
- What it does is a pack's data, and a script may launch one and hear where it ended.

## Considered options

1. **A flight is a resource of the server, moved by a pure function of `game_sim`; clients are told how it left and how it ended.**
2. An entity replicated by lightyear.
3. A stack that lies (ADR 0091) with another motion.

## Decision

Chosen: **1**.

> Summary: in the context of what is thrown, facing many short, fast flights, we choose one function of the content and the world that both
> sides compute to send two messages a flight, accepting that a client may see one go where a block it has not received yet stops it.

1. **The way** is `game_sim::step_flight`, in integers: the speed of the tick after weight, drag or the fluid's, then the whole segment of the tick
   against the shapes of the blocks, grown by the size of the projectile. Bodies are looked for by the server alone on the same segment, so nothing is
   jumped over. No body is put back in time (ADR 0101 does it for blows): one aims ahead of who runs, as the way takes time anyhow.
2. **Told**: `WorldToClient::Flights`, on the `World` channel: `Left` or `Here` (kind, item, place, speed; not who threw it, whom no message names) to each client that holds the chunk it is in, near enough to be told of what lies,
   when it leaves or as it comes into one; `Ended` (place, why) to each that was told of it. The end told wins over the one computed.
3. **The hand**: a use is held with `ClientIntent::Consume`, as what is consumed; the new `ClientIntent::LetGo { tick }` ends it to some effect, where
   `Consume { item: None }` ends it for none (another slot, a screen). The server times it, takes its own state of the player as it lets go, and gives the
   power. Neither the power, the direction nor the ammunition is in a message.
4. **The stack** that may be picked up again is moved to the chunk of its thrower in the commit of the shot, as a stack that lies there, but it is in no
   list that is walked or told while it flies. Where it ends, one more commit gives it to the chunk it is in. Killed in between, the world has it where it was
   thrown from. If the chunk it ends in is not loaded or is full, it lies there too. One that is `gone` at every end is destroyed at the shot.
5. **Stuck**: a stack that `stays` lies with a direction and the cell that holds it; it is looked at again when a cell near it changes, and falls once
   that one no longer stops it. Neither is saved: once its chunk is read again it falls.
6. **Bounds**: `projectiles_per_player` (32) and `projectiles_moved_per_tick` (1024) in `server.ron`; past them a throw is refused, nothing taken. A flight ends
   after its `lasts_s`, 60 s at most, and at the edge of what is loaded.

7. **Creatures throw too** (added 2027-01-01, as this ADR is still proposed): a strike of a creature's file may name a projectile. It is aimed once, as it leaves (`FlightBody::aimed`, the same integers as the way), at where who it is
   after is then. No player answers for it: it harms players as the blows of creatures do, and never who threw it. Nothing tells a client it is a creature's. They have half of the room there is, all together, so that
   players can always shoot.

### Consequences

- Good: a flight costs two messages a watcher and one step a tick; it has no component, no interest set and no interpolation.
- Good: the way is testable without a server, and a script's flight is the same as a player's.
- Bad: the content hash and the snapshot carry the projectiles; a new version of both.
- Bad: a client that lacks a chunk draws the flight stopping at its edge until it is told more.

### Confirmation

- Tests of `step_flight` (nothing jumped over at any speed, the same on both sides) and of the server: conservation of stacks over random throws and ends.
- `server-authority-review` for `LetGo`; the golden files of the protocol.

## Why the other options were not chosen

- **2**: an entity a shot costs its archetype move, its visibility per client and a state each tick; ADR 0032 keeps those for bodies.
- **3**: what lies is walked at rest rules, joins what is like it, is picked up and has no thrower to answer for harm; and what a script or a spell
  launches is no stack.

## When to reconsider

- Flights steered while they fly, or thousands at once by design: then a stream of states by distance.
