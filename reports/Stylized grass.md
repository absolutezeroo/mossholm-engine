# Stylized grass on voxel terrain

The owner wants in-game grass in the style of the Unity asset "A+ Grass" (https://4ydam.itch.io/unity-a-grass-shader): stylized, colour gradient, colour noise, wind, characters bending it, distance fade. Detailed note with sources: `research_notes/Grass/stylized_grass.md` (claims tagged as checked in the Bevy/wgpu sources, the repo or the web, or unverified).

## What the reference is

A+ Grass draws **textured cards**, not modelled blades: its documentation gives a patch of 21 quads at LOD0 (84 vertices), coloured by a gradient ramp and a noise texture, animated by two blended wind noises, with interaction that accumulates and recovers inside an "active area" following the view (very likely a world-space trail texture; not documented).

## Build, do not adopt

- `bevy_grass` 0.20.6 (MIT) is the only maintained Bevy 0.20 grass crate: compute-generated Bézier blades (a realistic look), grown on a heightmap with no grass under overhangs, tightly coupled to renderer internals, pre-1.0 with one maintainer. A heightmap would have to be rebaked on every chunk load and block edit. Useful as a reference only.
- `bevy_feronia` targets Bevy 0.18 (0.19 on a branch), `warbler_grass` 0.13.
- Bevy's custom-instancing example needs `NoIndirectDrawing` on the camera, which would also slow the terrain: rejected.

## Recommended design

- **Client-side only.** For each chunk in range, a grass mesh of sprite cards is built from grass blocks with air above, in the chunk's mesh task, rebuilt with the chunk (edits included). The server is never involved.
- **One shared `GrassMaterial`** (alpha cutout) for every grass mesh, with its own vertex shader and matching depth-prepass shaders: one extra batched draw per pass, no render-graph code.
- **Look:** the root colour matches the grass top (same tint and AO); base-to-tip gradient; colour noise from the world position only (never the world seed); lighting with the ground's up normal so the future toon bands run through the grass; wind from two world-space noises applied per card, with our own time value (Bevy's `globals.time` wraps every hour); receives shadows, casts none; distance fade then culling.
- **Interaction:** first a small list of nearby characters in a uniform (bend away from them), later a world-space trail texture (Bevy re-uploads a changed `Image` in place).
- **Data:** a `cover` field in block appearance files and a "foliage" render bucket (amendment of ADR 0022), so grass density and sprites are pack data, not code.

Cost estimate (not measured): 116k to 206k extra vertices at a 48 to 64 block radius in the worst case, against 0.80 M terrain vertices today. Pixels and overdraw are the real cost: measured early with the fly benchmark and GPU pass timings.

Note: the `short_grass` sprite is about twice as bright as `grass_top` (mean linear 0.815 against 0.411); the gradient base compensates.

## Plan

| Step | Content |
|---|---|
| G0 | Look-dev spike: cards on grass tops near the player, gradient, tint, cutout; screenshots for the owner. **Status: merged 2026-12-09 (see below).** |
| G1 | Production: chunk lifecycle, edits, distance fade, settings (client `settings.ron` at C5), F3 toggle, diagnostics, fly-bench. **Status: implemented, awaiting build and visual check (see below).** |
| G2 | Wind, toon-compatible lighting, perspective lean. **Status: implemented with G1, awaiting build and visual check; toon bands come with P7.** |
| G3 | Interaction: nearby characters, then trails |
| G4 | Pack data (`cover`, foliage bucket, ADR 0022 amendment), plant blocks (`short_grass`) in that bucket |
| G5 | Optimisations, only if measured |

Risks: overdraw; the terrain outlines planned with the toon pass (P7) drawing over grass; alpha mipmaps thinning distant grass; shader churn between Bevy versions.

**G0 status: merged 2026-12-09.** Verified after merge (release): the shader compiles (log `grass cards: sprite short_grass`), cards stand on open grass tops and receive shadows; fly-bench 30 s: at most 68.6 k grass vertices (mean 14 k, 10 chunks within the 48-block radius) against about 1 M terrain vertices, GPU main opaque pass unchanged at 0.20 ms. Security review fix: `u32` indices (stacked grass layers exceed `u16`), with a regression test. Look awaiting the owner's review (screenshots `g0-*.png`).

**G1 and G2 status: implemented 2026-12-09, awaiting the owner's build, fly-bench and visual check** (G0's colours, heights and density unchanged). Edits: the grass field runs in `PostUpdate`, after the frame's edits and their terrain remesh; a shown chunk whose blocks were replaced is rebuilt there in a `ComputeTaskPool` scope (at most `max_sync_builds` per frame, the rest async), the chunk below only if the air of the edited chunk's bottom layer changed. Distance fade: cards shrink toward their root between `fade_start` (36) and `radius` (48), so chunks appearing or leaving never pop. Wind: two world-space value noises sampled once per card at its root (a custom `GrassCardRoot` vertex attribute in both passes), a gust (24-block cells, 5 blocks/s, bend up to 0.35 per block of height) and a signed flutter (3-block cells, 4.5 blocks/s, 0.12), scrolled by our own phases wrapped at the period of the noise lattice along the wind, so the wind never jumps (Bevy's `globals.time` wraps hourly). View lean: tips lean up to 0.25 per block of height away from a camera looking down. Lighting keeps the ground's up normal; the toon bands plug into a marked hook with P7. Card bounds include the bend. Diagnostics: `client/grass/builds` added. Fly-bench with grass on and off still to run.
