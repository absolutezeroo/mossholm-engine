---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-21
decision-makers: owner
consulted: Claude (research of Minecraft's face shading, the performance baseline)
---

# ADR-0044: The base rendering is plain voxel shading; cast shadows and the toon look are shader packs

## Context and problem statement

The client renders a toon look (step P7 of `reports/Rendering performance.md`): sun light quantized into soft bands, cast shadows from a cascaded shadow map, a cool shadow tint on a resaturated albedo, a rim light and screen-space outlines from depth and normal prepasses. ADR 0029 kept it as the art direction ("low-poly voxel, toon shading"). On 2026-12-21 the owner judged it does not look right ("l'effet toon rend pas terrible au final … tout l'ensemble") and pointed out that Minecraft has no cast shadows at all: effects of that kind belong to shader packs a player installs, as Minecraft's Iris or OptiFine packs, which mods can change. The question: what does the base game render, and where do the toon look and the shadows go?

## Decision drivers

- The base game should look and cost like a plain voxel game; heavy effects are opt-in.
- The owner's target is 4 GB graphics cards (2026-12-21): the shadow pass and the outline pass run every frame.
- One lighting function for the terrain and the characters, so both always match (as today).
- What the client already computes stays: smooth voxel light and AO per corner (ADR 0042), the held light, the fog.
- Effects must stay possible later, without the server sending code (ADR 0009 to 0013).

## Considered options

1. **Plain voxel shading in the base game; the toon look and cast shadows become shader packs** (chosen).
2. Keep the toon look, with shadows as a setting off by default.
3. Retune the toon look (softer bands, no outlines).

## Decision

Chosen option: **1**, because the owner rejected the toon look as a whole and wants the base game to look like Minecraft, with effects added by packs.

> Summary: in the context of a voxel survival game aimed at 4 GB cards, facing a toon look the owner rejected and cast shadows Minecraft never had, we choose plain Minecraft-like voxel shading in the base game and move the toon look and the shadows to future shader packs, to keep the base simple and cheap, accepting a flatter base image until packs exist.

**The base shading.** One function in the shared WESL module lights every lit material (terrain, characters):

`colour = albedo × face(n) × AO × light`

- `face(n)`: a fixed brightness per face, Minecraft's (community-documented, not published by Mojang: greyminecraftcoder 2013 and 2020, the Shadeless mod's page, Mojira MC-54479): top 1.0, north and south 0.8, east and west 0.6, bottom 0.5. For a normal off the axes (characters) the weights are its squared components.
- AO: the corner AO curve the terrain already has.
- `light`, per colour channel: the brighter of the sky light and the block light (or the held light), each through Minecraft's level curve `x / (4 − 3x)` (ADR 0042), never under the `darkness` floor.
- No sun, no ambient light, no physically based lighting, no exposure, no tonemapping: an albedo reaches the screen as authored. The distance fog stays.
- The values are code defaults of the client's shading settings (art values, not a player setting).

**Removed from the base game**: the directional light and its cascaded shadow maps; the bands, the shadow tint and saturation, the rim light; the outline pass with the depth and normal prepasses it needed; the prepass and shadow shaders of the terrain and character materials; the `toon` and `lighting` sections of `client.ron` (an old file's sections are removed with a warning, as any unknown setting); the F3+O chord and the `game/toon` debug method. Git keeps all of it for the shader packs.

**Shader packs** (ROADMAP row "Shader packs", after Options and water): player-installed, client-local packs that replace or add shaders (cast shadows, water, sky, post-process), like Minecraft's. Never code a server sends. Their entry points, validation and safety are a later ADR; the removed toon look and shadows become their first official packs.

This amends ADR 0029's art direction: the look is low-poly voxel with plain shading; "realistic" still applies to the mechanics only.

### Consequences

- Positive: the base image is Minecraft-like and predictable (no tonemapping shift, no exposure); two render passes (shadows, outlines) and the depth and normal prepasses leave every frame; one small lighting function.
- Negative: a flatter image until shader packs exist; the outlines that separated characters from the terrain are gone; the work of P7 (presets, outlines) waits in git.
- For code and agents: the toon module becomes the shading module; the `toon-rendering` skill becomes a shading skill; a lit material calls the shared function, never Bevy's PBR lighting (kept rule); no base-game effect of the toon or shadow kind is added: it is proposed as shader pack content.

### Confirmation

- Tests: the shader's face brightnesses and constants are mirrored by the Rust settings (as the toon look's were); each axis face gets its brightness; the old sections of `client.ron` are removed with a warning; no lit material calls Bevy's PBR lighting.
- Before and after screenshots from fixed cameras, approved by the owner; `cargo xtask menu-check` shows no shader error.
- `cargo xtask fly-bench --profile` at view distance 32 shows no shadow or outline pass.
- Called into question if the owner finds the base image too flat once water and biomes are in: then a light, cheap effect (a soft directional term, a sky tint) is decided case by case, still without cast shadows.

## Pros and cons of the options

### 1. Plain voxel shading, effects as shader packs
- Pro: the owner's look; cheapest frames; effects stay possible, chosen by players.
- Con: a flatter base image; a shader pack system to build later.

### 2. Keep the toon look, shadows as a setting
- Pro: no rendering work now.
- Con: keeps a look the owner rejected as a whole; the outline pass stays.

### 3. Retune the toon look
- Pro: smaller change.
- Con: the owner rejected the whole look, not a value of it.

## Open points and references

- The shader pack system: entry points, WGSL validation, a pack format, safety (its own ADR).
- Day and night: the sky light's level will vary with time (ADR 0042 already carries it); the base shading needs nothing more.
- Minecraft face shading: https://greyminecraftcoder.blogspot.com/2020/04/lighting-1144.html, https://greyminecraftcoder.blogspot.com/2013/08/lighting.html, https://www.curseforge.com/minecraft/mc-mods/shadeless, https://bugs-legacy.mojang.com/browse/MC-54479.
- `reports/Performance baseline.md` (the frame's cost), `reports/Rendering performance.md` (P7, the toon look).
