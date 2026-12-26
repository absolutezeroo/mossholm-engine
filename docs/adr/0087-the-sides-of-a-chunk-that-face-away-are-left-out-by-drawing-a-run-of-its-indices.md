---
status: Proposed
date: 2026-12-26
decision-makers: the owner (the go-ahead for looking into the sides turned away, 2026-12-26; this text awaits their review)
consulted: Claude
---

# ADR-0087: The sides of a chunk that face away are left out, by drawing a run of its indices

## Context and problem statement

A frame costs the graphics card the terrain's vertices ("What a vertex hands on", `game_client`'s
`DESIGN.md`). On 2026-12-26 at view distance 32, over the scene `land`, the opaque pass was sent 24
million triangles and took 6 to 7 ms. About half look away from the camera: the card drops them, but
only after working out their corners.

## Decision drivers

- The picture stays the same, in the very frame, at every distance.
- No more entities, meshes or draws: 13,000 chunks are already drawn.
- Nothing walks every chunk each frame.

## Considered options

1. An entity for each of the six directions of a chunk.
2. One mesh, its indices grouped by direction, some groups twice, of which one run is drawn.
3. Meshlets, or triangles chosen by a compute shader.

## Decision

Option 2 (`terrain::facing`). The sides go once round (east, south, west, north, east) with the bottoms
and tops between, so whichever side of the chunk the camera is on, a run holds the directions it can see
and few others. The render world writes that run into the instance Bevy keeps of the mesh, from which the
card makes its table of draws. The setting is `video.skip_turned`, on by default, read at start-up.

### Consequences

- Positive: with as many faces each way, 50 to 67 % of a chunk's faces are drawn when the camera is off
  its three slices, 67 % level with it. No shader, no pass and no entity more.
- Positive: a chunk the module misses is drawn whole: slower, never wrong.
- Negative: half as many indices again, about 10 % of the terrain's video memory.
- Negative: it writes after Bevy into data of Bevy's (`MeshInputUniform`), public but its own: to check at
  each upgrade (skill `bevy-upgrade`).
- What is blended keeps its order, and is sent whole. So are the far tiles and the free models.
- The gain is **not measured yet**.
- For code and agents: the number of a chunk mesh's indices no longer says how many faces it has.

### Confirmation

- `terrain/facing/order/tests.rs`: every run holds all that can be seen, for every side and random meshes.
- `terrain/facing/gpu_tests.rs` (`cargo xtask long-tests gpu`): the picture is the same with and without,
  also in the frame a camera changes chunk.
- Two flights of `cargo xtask fly-bench --world land`, with and without the setting; `docs/OWNER_CHECKS.md`.

## Pros and cons of the options

- 1: exact, no index twice; up to six times the entities, uploads and draws.
- 3: finer still; a renderer of our own, which not every card runs.
