---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-20, amended 2026-12-21; required layers amendment Proposed 2026-12-21)
date: 2026-12-20
decision-makers: owner
consulted: Claude (research `reports/Personnage modulaire low poly pixel.md`, notes in `research_notes/Personnage modulaire low poly pixel/`; prototypes in `target/study/blocky_proto/`, `target/study/anime_proto/`)
---

# ADR-0043: Player characters are blocky humanoids with layered pixel skins composited on the GPU

## Context and problem statement

The player character today is the modular voxel humanoid of `reports/Optimized modular voxel characters.md` and `reports/Professional voxel character craft.md`: 1/32-block voxels greedy-meshed into one rigid mesh per region and bone, parts (`face`, `hair`, `shirt`, `pants`, `boots`) that replace body regions through `hides`, and per-player colour through exact key colours times a shade (`characters/humanoid.ron`, `game_content::character`). No ADR records that format; the reports do.

On 2026-12-20 the owner changed the art direction after comparing prototypes side by side (Hytale-like cuboids, a faceted low-poly figure, an organic anime low-poly figure with four faces, then three blocky variants): the player becomes **our own Minecraft-like blocky humanoid**, variant "M1": boxes only, a pixel skin at **16 texels per block**, about 29 texels tall (head 8, torso 10, legs 11, slim arms 3 wide), hair as one box inflated by half a texel with cut-out texels, the face painted on the skin. The owner also asked for **more modularity** than today's parts. The question is how such a character is described as data, made modular, drawn for crowds of up to 1,000 players (ADR 0029, 0032), and carried over the network.

## Decision drivers

- The owner's style choice is fixed: boxes, pixel skin, 16 texels per block, our own art (never Minecraft's or Luanti's assets or skin files; Luanti's `character.b3d` is CC BY-SA 3.0 and is not used).
- Modularity as data (INV-16, ADR 0039): a pack, a mod included, adds hairstyles, clothes, faces and colours by adding files, never code.
- Crowd cost (ADR 0029, 0032): one shared material for every player so draws batch; per-player state of a few bytes; no texture or material created per player.
- A compact appearance that the server validates (INV-02): known ids, one per category, palette indices in range, bounded size.
- Keep the skeleton contract: bone and anchor names (`root`, `body`, `head`, `arm_*`, `forearm_*`, `leg_*`, `shin_*`, `hair_tail`, `head_slot`, `back_slot`, `item_r`, `item_l`), clips addressed by name, held items on `item_r`/`item_l` (ADR 0023).

## Considered options

1. **Layered skins composited on the GPU**: one shared box body per body shape with one skin layout; clothes, faces and hairstyles are skin layers (images on that layout) in a texture array; each player's look is a short row of layer indices and colour choices that the character shader reads through the `MeshTag`; things that stick out of the body (hats, capes, bags) stay rigid box models on bones and anchors.
2. **Layered skins composited on the CPU**: the same layers, flattened into one skin image per distinct look (cached by a hash of the look) and bound per player or written into a slot of a texture array.
3. **One free skin image per player**, uploaded by the player as in Minecraft.
4. **Change nothing**: keep the voxel humanoid and its parts.

## Decision

Chosen option: **1, layered skins composited on the GPU**, because it is the only one that keeps one material for every player (batched draws, ADR 0032's crowds) while making every look pure data that packs extend.

> Summary: in the context of a blocky player character chosen by the owner, facing the need for more modularity and crowds of up to 1,000 players, we choose shared box bodies with skin layers composited per pixel in the character shader from a per-player row, to achieve data-driven looks with one material and a few bytes per player, accepting up to eight texture samples per character pixel and a rewrite of the character content format.

What it means in detail:

- **Body shape**: boxes per bone at 16 texels per block, an inner layer and an overlay layer (boxes inflated by half a texel whose transparent texels are cut out), one skin layout (where each box face lies in the skin image). One shape (`slim`) first; a second shape adds a file, not code.
- **Skin layer**: an image on its shape's layout, in a closed category (`base`, `face`, `legs`, `torso`, `feet`, `hands`, `hair`, more by data), drawn in category order, at most `MAX_SKIN_LAYERS` = 8 per look (a format limit, like `MAX_PALETTE_COLORS`). Each texel stores a shade (position on a ramp), a tint channel and coverage. Tint channels replace key colours: `skin`, `hair`, `eyes`, `cloth_a`, `cloth_b`, `leather`, `accent`, or `fixed` for a colour painted as is.
- **Colour**: a player picks, per channel, an entry of a closed palette; an entry is a short hue-shifted ramp (cool shadows, warm lights, as in the approved soft painting), so a recolour keeps the shading.
- **Geometry parts**: hats, helmets, capes, bags, large hair volumes and held items remain rigid box models parented to bones or anchors, with `hides` naming the overlay boxes or layer categories they replace.
- **Drawing**: one `CharacterMaterial` for all players. A player's `MeshTag` (already used for the terrain light at the eyes, ADR 0042 L6) indexes a storage buffer row holding its layer indices and channel choices; the fragment shader walks the layers from the top and stops at the first covered texel. A pure Rust function computes the same texel colour, for tests, bots and previews.
- **Network and persistence**: the appearance is the body shape, the layer per category and the palette entry per channel, sent as content ids of the session's snapshot (ADR 0012) and persisted by name (as items, ADR 0023). It is validated by the server and replicated with the player. The message itself is added later with its protocol bump, changelog and golden test (INV-06); this ADR fixes only its shape and bounds (INV-02).
- **Tooling**: a Python generator writes the body `.bbmodel`/`.glb` and the layer images; a check script verifies layout, sizes, channels and the transparent texels of the overlay; the skill `voxel-character-art` is rewritten for this style.

### Consequences

- Positive: about 156 triangles per character instead of about 1,000; detail lives in the skin, not in geometry; one material for every player; a look is a few bytes; mods add looks as images plus a few lines of RON; compositing is per pixel, so a new look costs no texture upload.
- Positive: `hides` and the hair states generalize to coverage: a hat hides the hair overlay, a helmet the hair layer, boots the bottom of the trousers.
- Negative: the characters' 16 texels per block differ from the blocks' 32 (ADR 0022); the owner accepted it on 2026-12-20.
- Negative: up to eight texture samples per character pixel; to measure on the crowd scene before ADR 0032's cap is raised.
- Negative: the content format changes: `CharacterDef` (`regions`, `key_colors`, `KeyColor`, `PartDef.model` for clothes) is replaced; the voxel parts under `content/mossholm_survival/models/humanoid/` and `tools/voxel_models/humanoid.py` retire; the clips are re-keyed to the new pivots (names unchanged).
- Negative: the style is close to a well-known game; the art, proportions and layout must stay our own.
- What changes for agents and the code: `game_content::character` gets the new format and its validation; `game_client::character` the shared layered material and the per-player row; the skill `voxel-character-art` is rewritten (style, layout, layers, checks); GLOSSARY gains body shape, skin layer, tint channel; the ROADMAP's Characters row is replaced by the steps of this ADR.

### Confirmation

- `game_content` tests: every layer matches its shape's layout size, names known channels and a known category, has no covered texel outside the layout; defaults and palettes valid; a look with two layers of one category or more than `MAX_SKIN_LAYERS` is refused.
- A golden test of the pure compositing function on a few chosen texels (layer order, cut-out, ramp lookup), and a headless test that players with different looks share one material.
- On the real game (`debug_remote`, skill `debug-running-game`): screenshots of several looks, front, back and at 10 and 30 blocks.
- Revisit if 64 visible characters cost more than 1 ms of GPU frame time on the reference machine (`cargo xtask fly-bench` with a crowd; threshold not yet measured), or if eight layers prove too few for the clothes the game needs.

## Pros and cons of the options

### 1. Layered skins composited on the GPU
- Pro: one material, batched draws, no per-player texture; new looks are data; changing clothes costs a buffer write.
- Pro: the same row carries what ADR 0042's light already puts behind the `MeshTag`.
- Con: up to eight samples per pixel; a custom fragment shader on top of the toon one.

### 2. Layered skins composited on the CPU
- Pro: one sample per pixel; simple shader.
- Con: one texture (or array slot) per distinct look: uploads when looks change, a slot budget, and either one material per look (draws stop batching) or a bounded array that crowds can exhaust.

### 3. One free skin image per player
- Pro: unlimited player expression, familiar to players.
- Con: an image from the network is untrusted input (size, content, moderation), heavy on bandwidth for 1,000 players, and gives packs nothing to extend; possible later as an extra, not as the base.

### 4. Change nothing
- Pro: no rewrite; the voxel parts work today.
- Con: contradicts the owner's choice of style; about 1,000 triangles per character and key colours capped at six shades per slot.

## Amendment (2026-12-21, accepted by the owner the same day): the look is a profile property, sent by names

The owner's direction of 2026-12-21: a look will belong to the player's **account**, as a skin belongs to a Mojang account in Minecraft, and the server will take it from the account service; until accounts exist (authentication is the X1 gate's), the client declares it when it joins; the world save does not keep it. This replaces "content ids of the session's snapshot, persisted by name" above.

- **By names on the wire.** An account's look must read on every server, whatever its packs and their order: an `Appearance` names the body shape, a layer per category and a palette entry (an index) per channel. Bounded: at most `MAX_SKIN_LAYERS` layers and `MAX_TINT_CHANNELS` colours, each name 1 to 32 bytes of `[a-z0-9_/]` (a pack's names follow the same rule, checked by `validate_skins`), about 1.1 KB at most; sent rarely (a join, a change).
- **Resolved, never refused, against the server's content.** The server turns a declared look into one valid on its own character file: an unknown shape, category, layer or channel, a layer of another category or shape, or a colour past its palette falls back to the file's default for that place (`game_content::resolve_look`, pure, tested); the result always passes `validate_look`. A look made on another server's packs still shows. Bounds and the charset are refused at decode (INV-02); a change is rate-limited (a `server.ron` setting).
- **One source, replaceable.** The server keeps the resolved look as a replicated player component, set from one place: today the client's `SetAppearance` intent (at join and on change), later the account service, which will then ignore the intent. Clients resolve it again against their own pack (an older or different pack shows the nearest look) and draw it through a look row (one row per distinct look, freed when unused).
- **No persistence.** The player row stores no look: the client (later the account) sends it at every join.
- **Where the player sets it, for now.** An `appearance` section of `client.ron` (the layers by category and the colours by channel, by names), standing in for the account's profile until accounts and a character screen exist.

Steps (`docs/specs/characters.md`): CH4a `resolve_look`; CH4b the protocol (`Appearance`, `ClientIntent::SetAppearance`, the replicated component, `PROTOCOL_VERSION` + 1, changelog, golden, bound tests); CH4c the server (the character file loaded at start-up, the intent checked and rate-limited, the component set); CH4d the client (the `appearance` section, sent at join and on change, look rows per distinct look, two clients seeing each other's looks end to end).

## Amendment (2026-12-21, Proposed): a look always keeps its shape's required layers

**Context.** The owner's audit V5 (§2, `docs/MOSSHOLM_V5/V5_SEULE.md`) found that a look can resolve to no layer at all: `resolve_look` leaves a category the declaration omits bare (on purpose: the player's choice), and drops categories this content does not know. A profile made on another pack, with eight categories this game lacks, fills the wire's eight slots before the client adds the game's defaults; it resolves to nothing, `validate_look` accepts it, the look row has zero layers, `skin.wesl` discards every fragment and no fallback applies: the body is not drawn. Review found worse: the server resolves with the same rule, so a hostile client declaring **no layer** is accepted and replicated, and is invisible to every other player (INV-02: never trust the client). "Resolved, never refused" above stays; what a resolved look must contain changes.

**Decision drivers.** A body is always drawn, whatever any client sends or whichever pack it came from; the engine names no category (ADR 0039: `base` is the survival pack's word, not the engine's); a hat-less or bald look stays possible; the player's original profile is never rewritten, so going back to the previous pack gives its choices back; constant work per look.

**Options.**
1. *Required layers per body shape, in the pack (chosen).* Each shape lists the categories it cannot be drawn without and the fallback layer of each: `required: {"base": "base/slim"}` on `slim`.
2. *A non-empty look is enough.* Refuse or replace a look with zero layers. Rejected: a look with only a hair layer passes and is still a floating head; it does not say what a body needs.
3. *Always merge every default.* Rejected: no category could be left bare by choice (a bald character, no top).
4. *Change nothing.* Rejected: the invisibility cheat stays.

**Decision.**
- `BodyShape` gains `required: BTreeMap<category, layer id>`. `validate_skins` checks each entry: a known category, a known layer of that category and of this shape. The survival pack's `slim` requires `base`; a pack may require more (a face) or other names.
- `resolve_look` serves the resolved shape's required categories **first**: the declared layer if it fits that category and shape, else the required fallback; then the other categories as today (left out stays bare, unknown takes the default). Required layers are reserved before the `MAX_SKIN_LAYERS` cap can drop anything, so the cap never removes them.
- `validate_look` refuses a look missing one of its shape's required categories, so "the result always passes `validate_look`" now also means "has its body". The server stores and replicates only resolved looks; each client resolves again against its own pack, so a client whose pack requires more also draws a body.
- The client's declaration (`declared_look`) puts the categories its game knows first (its choices, then the defaults), and foreign categories only in the room left: an old profile no longer crowds out the game's own categories. The `appearance` section of `client.ron` is never rewritten.
- Defence in depth: the client's look row is never built for a look without its required layers (`look_row` returns an error, the character wears row 0, the default).

**Consequences.** Positive: no look draws nothing, from any client; the rule is data, so another game picks its own required categories. Negative: one more field per shape in the character file (the generator writes it) and one more validation; a player cannot remove a required layer, by design. For the code: `game_content::skins` (format, `validate_skins`, `resolve_look`, `validate_look`), `game_client::character::looks` (`declared_look`, `look_row`), `tools/character_models/blocky.py` (writes `required`), the skill `voxel-character-art`.

**Confirmation.** `apparence.patch`'s test (an eight-category foreign profile keeps the shipped body after the server's and the client's resolution; failing before); a server test where a client declares no layer and every other client sees the base; a proptest that `resolve_look` of any declaration on the shipped character passes `validate_look` and holds every required category; on the real game, a foreign profile drawn with its body, its shadow and its outline.

**Open questions for the owner.**
- Telling apart "absent" (take the default) and "removed on purpose" (bare) in `client.ron`: today a category left out of the section takes the default when declared. A reserved value (`""` or `none`) for "bare" is the proposal.
- Whether a pack check (O01) should prove that every layer of a required category covers all the inner boxes' texels: the character file does not describe the boxes' places on the layout today.

## Open points and references

- Body shapes: one `slim` shape now; when to add a broader one, and whether the layout is shared between shapes.
- The overlay inflation (half a texel, as prototyped) and whether the hair overlay is part of the hair layer or a geometry part.
- Faces: blinking and expressions by swapping the face layer or by a UV offset.
- Imported player skins (option 3) as a later extra, behind moderation.
- Prototypes and lineups the owner chose from: `target/study/blocky_proto/blocky_variants.png` (M1 chosen), `target/study/anime_proto/variants.png`; generator `proto/blocky.py` (session scratchpad, to be moved into `tools/`).
- Research: `reports/Personnage modulaire low poly pixel.md` (texel density, tint ramps, modular systems, tools).
