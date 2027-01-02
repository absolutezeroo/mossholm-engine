---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-20, amended twice 2026-12-21)
date: 2026-12-20
decision-makers: owner
consulted: Claude (research `reports/Modular low poly pixel character.md`, notes in `research_notes/Modular low poly pixel character/`; prototypes in `target/study/blocky_proto/`, `target/study/anime_proto/`)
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

## Amendment (2026-12-21, accepted by the owner the same day): a look always wears its shape's body

The owner's decision: "a character must always be visible"; "these are a kind of skins: the player's base cannot be modified, it is the skin, as in Minecraft". The base is the player's body, as a Minecraft skin's model (classic or slim): the player picks the body shape and the colours, never a base of their own, never none.

**Context.** The owner's audit V5 (§2, `docs/MOSSHOLM_V5/V5_SEULE.md`) found that a look could resolve to no layer at all: `resolve_look` left a category the declaration omitted bare and dropped the categories this content does not know. A profile made on another pack, with eight categories this game lacks, filled the wire's eight slots before the client added the game's defaults; it resolved to nothing, `validate_look` accepted it, the look row had zero layers, `skin.wesl` discarded every fragment and no fallback applied: the body was not drawn. Review found worse: the server resolved with the same rule, so a hostile client declaring **no layer** was accepted and replicated, and was invisible to every other player (INV-02). "Resolved, never refused" above stays; what a resolved look contains changes.

**Options.** (1) *A body per shape in the pack, worn by every look (chosen).* (2) *Required categories whose layer the player may still choose* (the first draft of this amendment): rejected by the owner, the base is not the player's to choose. (3) *A non-empty look is enough*: rejected, a look of hair alone is a floating head. (4) *Always merge every default*: rejected, nothing could be left bare by choice (no top, bald). (5) *Change nothing*: rejected, the invisibility cheat stays.

**Decision.**
- `BodyShape` gains `body: {category: layer id}`: the layers every look on that shape wears. `validate_skins` checks it: never empty, at most `MAX_SKIN_LAYERS`, each a known category and a known layer of that category and of this shape; and no geometry part may hide a body category. The engine names no category (ADR 0039): the survival pack's `slim` wears `base` (`base/default`), written by `tools/character_models/blocky.py` (`BODY`).
- `resolve_look` puts the resolved shape's body first, whatever the declaration says in those categories, before the `MAX_SKIN_LAYERS` cap can drop anything; then the other categories as before (left out stays bare, unknown takes the default).
- `validate_look` refuses a look that does not wear its shape's body exactly (`LookError::NotItsBody`), so every look the server replicates and every row the client draws has it; `look_row` validates, so a look without its body wears row 0 (the default), never nothing.
- The client's declaration (`declared_look`) does not declare the body (each server puts its own), and puts the categories its game knows first (its choices, then the defaults), the foreign ones only in the room left. The `appearance` section of `client.ron` is never rewritten.

**Consequences.** Positive: no look is drawn as nothing, from any client or pack; the body is data, so another game names its own. Negative: a player cannot change or remove the body, by design; one more field per shape. For the code: `game_content::skins` (`BodyShape::body`, `validate_skins`, `resolve_look`, `validate_look`), `game_client::character::looks::declared_look`, the generator.

**Confirmation.** `game_content` tests `the_body_is_worn_whatever_is_declared`, `a_look_without_its_body_or_with_another_is_refused`, `every_shape_has_a_body_of_its_own_layers`, `no_part_hides_the_body`, the proptest that any declaration resolves valid with its body; `game_server` `a_hostile_declaration_still_wears_the_body` (no layer, another base, a layer of another category, eight foreign categories); `game_client` `a_profile_from_another_pack_keeps_the_body_visible` (the audit's `apparence.patch`, failing before) and `the_declared_look_stays_within_the_wires_caps`. Still to see on the real game: a foreign profile drawn with its body, shadow and outline.

**Open question for the owner.** Telling apart "absent" (take the default) and "removed on purpose" (bare) for the other categories in `client.ron`: today a category left out takes the default; a reserved value (`none`) for "bare" is the proposal.

## Open points and references

- Body shapes: one `slim` shape now; when to add a broader one, and whether the layout is shared between shapes.
- The overlay inflation (half a texel, as prototyped) and whether the hair overlay is part of the hair layer or a geometry part.
- Faces: blinking and expressions by swapping the face layer or by a UV offset.
- Imported player skins (option 3) as a later extra, behind moderation.
- Prototypes and lineups the owner chose from: `target/study/blocky_proto/blocky_variants.png` (M1 chosen), `target/study/anime_proto/variants.png`; generator `proto/blocky.py` (session scratchpad, to be moved into `tools/`).
- Research: `reports/Modular low poly pixel character.md` (texel density, tint ramps, modular systems, tools).

## Amendment (2026-12-25, the look chosen by the owner the same day, the rest proposed): limbs bend in one piece

**Why.** An arm or a leg was two boxes that turned apart: bent, a notch opened outside the elbow or knee, and the lower box's top showed inside it.

**Options.** (1) *One mesh per limb, its two halves sharing an edge at the joint (chosen).* (2) *A cube in the joint, turned by half the angle*: drawn at two sizes, refused by the owner: it sticks out, or leaves patches of cloth. (3) *Our own vertex shader*: needs an angle per limb and player where a mesh has only its `MeshTag`, already full.

**Decision.** The mesh of a limb is held by three bones with a weight of 1 each: the one above the joint, the one below, and `<below>_mid`, which holds the shared edge and which the game turns by half of what the bone below turns. Bevy's own skinning draws it, with the one material of every player. Same texels, same layout: standing straight, nothing changes. The boxes of the limbs lose their names in the model; a part that `hides` one names the limb (`arm_limb_overlay_r`).

**Consequences.** 12 meshes a player instead of 20, 8 of them held by bones, 208 triangles instead of 240. A limb is a little thinner where it bends. The lower box's first row of texels repeats the last of the upper: the joint is in the middle of that row. What the bones cost with many players has not been measured on a graphics card yet.

## Amendment (2026-12-26, the look chosen by the owner, the rest proposed): a humanoid's skeleton

**Why.** The owner asked for "a rig for real animations, Mixamo style". Eleven bones, a trunk in one block and no hands or feet lose what makes such a motion human.

**Options.** (1) *Our names, with the bones that were missing (chosen).* (2) *Mixamo's skeleton as it is*: 65 bones, fingers and toes a body of boxes has not, and every clip of today to write again. (3) *A converter at run time*: work at each start for what a tool does once.

**Decision.** The clips move 19 bones: `hips`, `chest`, and a `shoulder`, `hand` and `foot` on each side join the eleven, which keep their names. The trunk bends at the chest, the limbs at the wrist and the ankle too, each in one piece as above: a mesh is held at its ends and at each joint. The boxes, the layout and the skins stay; the neck is painted as skin. `tools/character_models/mocap.py` fits the motion of another humanoid: turns for the trunk and the arms, the path of the ankles for the legs.

**Consequences.** 288 triangles instead of 208, 29 bones that move instead of 15: the cost with many players has not been measured. A clip of a pack made for the eleven bones still plays. Shipped motions are CC0; Mixamo's cannot be in a public repository, and are left to each pack's author.

## Amendment (2026-12-26, pending the owner's approval): packs add layers to a character

**Why.** Everything a character is made of was in its game's own file: a pack could bring blocks, animations and emotes, but neither a hairstyle nor clothes.

**Options.** (1) *A file of its own, `wardrobes/<name>.ron`, that names the character and adds layers (chosen).* (2) *A `characters/player.ron` in each pack, merged with the game's*: the whole format to merge, for layers alone. (3) *Change nothing*: each such pack would replace the game's file, so two could never go together.

**Decision.** `skins::add_wardrobes` adds the layers of the world's packs to the character, each under `pack:name`, on the server and on each client from its own files. A pack never changes nor replaces a layer of another, and never touches the body. A look still travels by names; `LookName` takes `:` as well (protocol 33, still 32 bytes at most).

**Consequences.** A client that has not the pack draws the character's own layer instead, as for any unknown name: images are never sent. A shape's layers stay within one texture array, 256 at most. Categories, palettes, shapes and geometry parts still come from the character's own file.

## Amendment (2027-01-02, decided by the owner): the skin has 32 texels to a block

**Why.** The blocks, the items and the coats of the animals are at 32, drawn again with more care than in December; the player at 16 looked unfinished beside them ("il fait tâche dans le monde").

**Options.** (1) *The same boxes, a layout twice as large, every layer painted again (chosen).* (2) *The old layers enlarged*: the same picture, no finer. (3) *Change nothing*.

**Decision.** The layout of `slim` is 256 x 128, the most that `MAX_LAYOUT_SIDE` allows. The model keeps its boxes, its bones and its clips, byte for byte: only the skin in it changes, since its uv go from 0 to 1. Layers, channels, ramps and names stay, so looks already chosen stay too. The painters are `tools/character_models/wardrobe.py`; the gloves, the hat and the wings of `examples_worn` follow.

**Consequences.** A layer takes 128 KB on the graphics card instead of 32, 32 MB for the 256 layers there may be. A pack that had drawn a layer for `slim` at 128 x 64 must draw it again or enlarge it twice: until then its layer is refused by its size, and the game's own is drawn. Held items and parts may be drawn at 32 too. Nothing in the protocol. The cost for the eyes of a crowd was not measured: as many reads a pixel as before.
