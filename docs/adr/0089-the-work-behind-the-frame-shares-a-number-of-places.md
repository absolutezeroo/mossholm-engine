---
status: Proposed
date: 2026-12-26
decision-makers: the owner (asked for the limit to suit every machine, not only theirs, 2026-12-26; this text awaits their review)
consulted: Claude
---

# ADR-0089: The work behind the frame shares a number of places, counted from the machine

## Context and problem statement

Flying into new land makes four pools of threads and the light thread work at the same moment: chunks
generated, lit and meshed, and the far view built and meshed. Each pool is sized from the machine's
threads alone, and has at least one. In the slowest frames 11 threads were at work on a processor of 8
cores (16 threads) where 4 are in an ordinary one, and no step of the frame was at fault: all were
slower. On 2 cores (4 threads) as many threads are wanted as with 8, and threads wait for a core.

## Decision drivers

- The same rule on every machine, from 2 cores up: nothing tuned for one.
- No detail nor distance taken away.
- Nothing around the player waits behind the far view, and the far view never stops.
- No thread blocks, no `unsafe`, nothing of one system only.

## Considered options

1. Fewer threads in each pool.
2. A low priority for these threads.
3. Threads held to a part of the cores.
4. A number of places shared by the pools: a task runs only while it has one.

## Decision

Option 4: the crate `game_work`. There are as many places as half of the machine's threads
(`meshing.background_places`, 0 by default; a number as large as the machine's threads or more is no
limit; read at start-up). In single player the server's tasks take theirs from the client's. A dedicated
server has no limit: no frame shares its machine.

- A task without a place gives its thread back and is woken once it is given one. One that waits for the
  database holds none.
- A freed place goes to the kind of work that had the least time, counted by share: meshes 4, chunks 3,
  each half of the far view 1. No kind is ever left out.
- The light takes a place without waiting: no chunk is meshed before it.

### Consequences

- Positive: before it was written, the idea was tried on the game as it was, by holding these threads to
  half of the machine's (option 3, `taskset` on Linux; scene `land`, no window, one flight each but two
  without on 2 cores):

  | Machine, view distance | Frames over 16.7 ms, without and with | p99, without and with |
  |---|---|---|
  | 2 cores, 12 chunks | 3.27 and 4.37 %, 0.03 % | 21.5 and 22.8 ms, 11.2 ms |
  | 4 cores, 12 chunks | 0.01 %, 0 % | 9.0 ms, 7.4 ms |
  | 8 cores, 32 chunks | 1.60 %, 0.38 % | 17.8 ms, 15.2 ms |

  The smaller machines were the same processor with fewer of its cores: real ones are slower, and have
  smaller graphics cards.
- Negative: land comes later when the machine is short of places: on 2 cores a chunk took 234 ms to be
  made instead of 162, and the last meshes seconds. A quarter of the machine's threads was too few: on 8
  cores, chunks arrived four times later.
- **Not measured yet**: the places themselves. They do not keep the frame's threads and the others on
  different cores, as the trial did: the gain may be smaller. To measure with the setting at 0 and at 256.
- For code and agents: work behind the frame that lasts more than a millisecond asks for a place.

### Confirmation

- `crates/game_work/src/tests.rs`: never more at once than places, no task lost or left asleep, shares
  kept with a single place, on real threads too.
- Two flights of `cargo xtask fly-bench --world land`, with 0 and 256.

## Pros and cons of the options

- 1: simple, but the pools are then too small when they work alone, and one thread each is already too
  many on 2 cores.
- 2: tried on 2 cores: no gain (5.2 % of frames over 16.7 ms, a compilation running for part of the
  flight). It also needs a crate for each system's own call.
- 3: what was measured, but each system has its own way, macOS none, and a core left idle by the frame
  is lost to the rest.
