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
| G1 | Production: chunk lifecycle, edits, distance fade, settings (client `client.ron`, `grass` section), F3 toggle, diagnostics, fly-bench. **Status: implemented, awaiting build and visual check (see below).** |
| G2 | Wind, toon-compatible lighting, perspective lean. **Status: implemented with G1, awaiting build and visual check; toon bands come with P7.** |
| G3 | Interaction: nearby characters, then trails. **Status: nearby characters implemented, awaiting build and visual check (see below); persistent trails still to do.** |
| G4 | Pack data (`cover`, foliage bucket, ADR 0022 amendment), plant blocks (`short_grass`) in that bucket |
| G5 | Blades (owner's reference: Grassier Grass): dense geometric blades replace the cards as the default style, rolling gusts, density by distance, vertex budgets. **Status: implemented, awaiting build and visual check (see below).** |
| G6 | Optimisations, only if measured (was G5) |

Risks: overdraw; the terrain outlines planned with the toon pass (P7) drawing over grass; alpha mipmaps thinning distant grass; shader churn between Bevy versions.

**G0 status: merged 2026-12-09.** Verified after merge (release): the shader compiles (log `grass cards: sprite short_grass`), cards stand on open grass tops and receive shadows; fly-bench 30 s: at most 68.6 k grass vertices (mean 14 k, 10 chunks within the 48-block radius) against about 1 M terrain vertices, GPU main opaque pass unchanged at 0.20 ms. Security review fix: `u32` indices (stacked grass layers exceed `u16`), with a regression test. Look awaiting the owner's review (screenshots `g0-*.png`).

**G1 and G2 status: implemented 2026-12-09, awaiting the owner's build, fly-bench and visual check** (G0's colours, heights and density unchanged). Edits: the grass field runs in `PostUpdate`, after the frame's edits and their terrain remesh; a shown chunk whose blocks were replaced is rebuilt there in a `ComputeTaskPool` scope (at most `max_sync_builds` per frame, the rest async), the chunk below only if the air of the edited chunk's bottom layer changed. Distance fade: cards shrink toward their root between `fade_start` (36) and `radius` (48), so chunks appearing or leaving never pop. Wind: two world-space value noises sampled once per card at its root (a custom `GrassCardRoot` vertex attribute in both passes), a gust (24-block cells, 5 blocks/s, bend up to 0.35 per block of height) and a signed flutter (3-block cells, 4.5 blocks/s, 0.12), scrolled by our own phases wrapped at the period of the noise lattice along the wind, so the wind never jumps (Bevy's `globals.time` wraps hourly). View lean: tips lean up to 0.25 per block of height away from a camera looking down. Lighting keeps the ground's up normal; the toon bands plug into a marked hook with P7. Card bounds include the bend. Diagnostics: `client/grass/builds` added. Fly-bench with grass on and off still to run.

**G3 status (first part: nearby characters): implemented 2026-12-09, awaiting the owner's build and visual check; persistent trails (a world-space trail texture with accumulation and recovery) still to do.** Each frame (`PostUpdate`), `grass::interaction` gathers up to `max_interactors` (8) characters into a fixed array of `INTERACTOR_CAPACITY` (16): the local player first, then the characters nearest the camera within the grass radius plus `interact_radius` (1 block), ties broken by position, no allocation. The material's new `GrassInteraction` uniform (binding 104) carries their feet and radius; in `card_world_position`, each card is pushed away from every interactor within reach at its root (smoothstep falloff, `interact_strength` 0.7 per block of height at the feet), the wind fades out where characters press, the total stays clamped to `MAX_BEND` and the card keeps its length (pushed tips sink). Cards up to one radius above the feet count as level (a step at the shins bends); a character jumping or flying over the grass bends it less with height.

## G5 blades (owner's reference: Grassier Grass)

The owner found the look he wants in the Minecraft mod "Grassier Grass" (https://modrinth.com/mod/grassier-grass, all rights reserved): used only as a visual reference from its gallery, nothing of it copied. Target: many thin tapered geometric blades per block, dense enough to hide the ground, no sprite texture, a gradient from a darker base to a lighter tip with a little per-blade jitter, the block's tint; blades about 0.5 to 0.8 block tall, leaning, slightly curved, spilling a little over block edges; wind as rolling gusts (bands of bent grass travelling across the field) plus a small flutter; receives shadows, casts none; characters push it aside.

**Status: implemented 2026-12-09, awaiting the owner's build, fly-bench and visual check.** `GrassSettings::style` (`Blades`, the default, or `Cards`); every G1 to G3 mechanism kept for both (async builds, edits in their frame, radius and hysteresis, fade, view lean, characters, F3+V, diagnostics).

- **Geometry** (`terrain/grass/blades.rs`): on the cards' sites, 20 blades per block near the camera, each a strip of 3 segments narrowing to a point (7 vertices), 0.5 to 0.8 block tall, 0.08 to 0.14 wide at the base, curved forward (tip reach 0.1 to 0.45 per block of height), from an integer hash of the block position and the blade's rank (no RNG, no seed). Roots follow an R2 low-discrepancy sequence by rank, shifted per block, up to 0.08 block past the face's edges: any first `n` blades of a block cover its face evenly, so thinning by rank keeps the grass even.
- **Baked, not pulled**: one mesh per chunk as for the cards, 32 bytes per vertex (half floats and bytes through Bevy's own quantization), `u32` indices. Estimate on a flat meadow with the defaults: 0.62 to 0.68 M vertices (about 22 MB), 143 k for the densest chunk, against 0.8 to 1 M terrain vertices. Vertex pulling would cut memory about four times but draws as many vertices and would move the generator into WGSL, where no test reaches it.
- **Density by distance**: every blade within 16 blocks, then fewer down to a quarter at `fade_start` (36), the survivors up to 1.6 times wider and on 2 segments, then G1's fade to nothing at the radius (48). The shader thins blades by rank smoothly (no pop); each 8×8-column section of a chunk holds only the ranks the shader can show there, in 8 steps, chosen 4 blocks early and kept 4 blocks late (rebuilt asynchronously when a step changes); sections past the radius hold none.
- **Budgets**: `max_chunk_vertices` (200 k, cuts a chunk's blades: stacked grass layers; counted by `client/grass/clamped`) and `max_total_vertices` (1.5 M: past it no section gets denser). `client/grass/vertices` and `client/grass/clamped` are in the fly-bench table.
- **Shader** (`grass.wesl`, one `GRASS_BLADES` def set from the mesh layout): gradient from the tint, value and hue jitter per blade, colour clumps, upper part brighter when looking toward the sun, lighting normal blended between up and the blade's facing (35 %); wind: the gust noise, **rolling waves** (a sine across the wind sharpened into crests 20 blocks apart travelling at 6 blocks/s, fronts meandering with the gust noise) and the flutter at a per-blade phase, bending more toward the tip. Blades light through P7's shared toon function like the cards (`light_grass`, `toon_shade` with `ToonLook` at binding 110), and their prepass also writes normal alpha 0: no toon outline on blades.

To check: the look against the reference stills (density over the ground, colours against `grass_top`, blade width), the GPU cost (`render/main_opaque_pass_3d/elapsed_gpu` with grass on and off), the build cost while flying (`client/grass/builds`), and how the waves read in motion. Tunables to try first: `blades_per_block`, the blade sizes, `blade_root_value`/`blade_tip_value`, `wave_strength`/`wave_length`/`wave_band`.
