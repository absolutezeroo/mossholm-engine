---
status: Proposed
date: 2026-12-26
decision-makers: the owner (the go-ahead for skipping what is hidden, 2026-12-26; this text awaits their review)
consulted: Claude
---

# ADR-0085: The card skips what the land hides, by cutting the opaque pass in two

## Context and problem statement

What a frame costs the graphics card is the terrain's vertices. Culling by the camera's view and by
the caves (`terrain::culling`, `terrain::sight`) leaves the chunks behind hills: counted on 2026-12-26
at view distance 32, one place of the scene `land`, most of the chunks in view had no pixel on the
screen (55 to 73 % from the ground). The owner wants the spikes gone without any detail lost inside
the view distance the player chose.

## Decision drivers

- The picture stays the same, in the very frame.
- No prepass (ADR 0044): it would send every vertex twice, which is what we pay for.
- Nothing more on the main thread: no walk of the chunks, no reading back from the card.

## Considered options

1. Bevy's `OcclusionCulling` with its depth prepass.
2. Bevy's culling, with the opaque pass cut in two in place of the prepass.
3. Tests on the processor (a coarse drawing of the land, or queries read back a frame late).
4. A lower detail far away inside the view distance.

## Decision

Option 2 (`terrain::covered`). First the meshes that pass the test against the last frame's depth
are drawn, then the depth pyramid is made of that, then those that pass against it. Each mesh is drawn
once. The setting is `video.skip_covered`, on by default; a card that does not cull by itself skips nothing.

### Consequences

- Positive: the gain follows what hides what: large on the ground and in valleys, small from high up.
- Negative: the module orders its systems by name around Bevy's own, which a Bevy upgrade can move
  (skill `bevy-upgrade`); the opaque pass's time is now the sum of two; a mesh drawn outside its box can
  go missing; the graphics memory is not reduced.
- Negative: Bevy's tables of draws are written five times a frame instead of once. The first flights
  (2026-12-26) lost 4 ms by it, more than the culling gained: Bevy ran one job per blended mesh.
  `terrain::blended_jobs` makes them one, also without the culling.
- Measured with that (2026-12-26, RTX 3060 Ti, view distance 32, no window, two runs each in turn, mean
  frame with / without): standing on the ground 5.06 and 5.38 / 5.60 and 5.63 ms, in flight 10.32 and
  9.01 / 10.66 and 10.50 ms. On the ground the opaque pass falls from 4.9 to 1.1 ms, but the card is then
  busy at 40 %: the render thread (5.1 ms) sets the frame.
- For code and agents: a mesh stays in its `Aabb` or has `NoFrustumCulling`.

### Confirmation

- `terrain/covered/gpu_tests.rs` (`cargo xtask long-tests gpu`): the picture is the same with and
  without, in the frame a thing comes out, for under half of the vertices.
- Two flights of `cargo xtask fly-bench --world land`, with and without the setting; `docs/OWNER_CHECKS.md`.

## Pros and cons of the options

- 1: nothing to keep of our own; the vertices twice.
- 3: works on any card; costs the main thread, or shows things late.
- 4: refused by the owner: that belongs beyond the view distance (the far view, ADR 0046).
