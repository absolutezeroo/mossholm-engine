# Blocky characters with layered skins: plan

The player character of ADR 0043 (accepted 2026-12-20): our own blocky humanoid (variant M1 of `target/study/blocky_proto/`), a pixel skin at 32 texels per block (16 until 2027-01-02), looks made of skin layers composited on the GPU. Research: `reports/Modular low poly pixel character.md`. This file is the plan the steps follow; the roadmap's Characters row lists them.

## Format (step CH1)

A new module `game_content::skins` reads `player/characters/<name>.ron` files of the new format and replaced the voxel humanoid's `character` module (retired at CH5). No Bevy, no I/O, no image decoding: the binaries and tools decode the PNGs and hand over RGBA8 pixels.

```ron
(
    bones: ["root", "body", "head", ...],
    secondary_bones: ["hair_tail"],
    attach_points: ["head_slot", "back_slot", "item_r", "item_l"],
    anatomy: (core: ["root", "body", "head"], torso: "body", head: "head", right_arm: ["arm_r"], left_arm: ["arm_l"], hand: "item_r"),
    shapes: {
        "slim": (model: "assets/models/player/slim.glb", layout: (64, 64), overlays: ["hair_overlay"], body: {"base": "base/default"}),
    },
    channels: ["skin", "hair", "eyes", "cloth_a", "cloth_b", "leather", "accent"],
    fixed: {"eye_white": ["#..." x RAMP_LEN], "metal": [...]},
    palettes: {"skin": [["#..." x RAMP_LEN], ...], ...},
    categories: ["base", "face", "legs", "feet", "torso", "hands", "hair"],
    layers: {
        "face/default": (category: "face", shape: "slim", image: "assets/skins/slim/face/default.png"),
    },
    parts: {
        "hat/straw": (slot: "head", model: "assets/models/player/hat/straw.glb", attach: "head_slot", hides: ["hair_overlay"]),
    },
    defaults: (shape: "slim", layers: {"base": "base/default", "face": "face/default"}, colors: {"skin": 0}),
)
```

- **Anatomy**: what the bones are for, whatever they are called and however many. The clips move every bone; the game itself turns the `torso` and the `head` to the look, raises the arms in first person and hangs the item from the `hand`. A character that leaves one out does without: one with no arms strikes by its clips alone, one with no `head` sees nothing of its own body. A game gives its players another skeleton with a character of its own (`player_character` in its `pack.ron`), its clips and its `assets/animations/`; the clips of one skeleton do not play on another.
- **Ramp**: exactly `RAMP_LEN` = 8 colours, dark to light. A palette entry is a ramp; a fixed ramp is a colour no player chooses.
- **Layer texel** (RGBA8): R = shade (ramp position, `round(R / 255 × 7)`), G = channel (`0..channels.len()` the player channels in file order, then the fixed ramps in name order), B = 0 (reserved), A = 0 (not covered) or 255 (covered). A layer's image has its shape's layout size.
- **Categories** are listed in draw order (first = bottom). A look holds at most one layer per category and at most `MAX_SKIN_LAYERS` = 8 layers; with what is worn over it, `MAX_DRAWN_LAYERS` = 15 are drawn.
- **Body**: each shape's `body` maps categories to the layers every look on that shape wears (the survival pack: `base`). No look changes or removes them and no part hides them, so a character is always drawn (the owner's decision of 2026-12-21: the base is the player's body, as a Minecraft skin's model; ADR 0043 amendment "a look always wears its shape's body").
- **Geometry parts** take a `slot` (a free name, one part worn in each), hang from a bone or attach point, and `hides` names overlays of the shape or layer categories.
- **Look**: a shape, a layer per category (by name), a palette entry per player channel and at most `MAX_LOOK_PARTS` = 6 parts. On the wire by names (`game_protocol::Appearance`), resolved by `resolve_look` on each side, never refused (ADR 0043 amendment of 2026-12-21): the shape's body first, whatever was declared, then the other categories.
- **Compositing**: `composite_texel(layers top-down, x, y, colors)` = the first covered texel from the top, its ramp entry for its channel (the player's palette entry, or the fixed ramp). The shader of CH3 does the same; a golden test pins the function.

## What other packs add

A pack adds hairstyles, clothes and parts (wings, a tail, a hat) to a character of a pack it depends on, usually the game's, without touching the game's files:

```ron
// content/mymod/player/wardrobes/player.ron
(
    character: "mygame:player",
    layers: {
        "hair/tail": (category: "hair", shape: "slim", image: "assets/skins/hair/tail.png"),
    },
    parts: {
        "wings": (
            slot: "back",
            model: "assets/models/wings.glb",
            attach: "back_slot",
            plays: { idle: (clip: "fold"), fly: (clip: "flap") },
        ),
    },
)
```

- The image is of the pack that writes the file (`content/mymod/assets/skins/hair/tail.png`), encoded and sized as any layer of that shape: 256 x 128 for the game's `slim`, two texels to each unit of its model.
- Outside the file the layer is `mymod:hair/tail`: that is what a look names, and what a player writes in `client.ron`: `appearance: (layers: {"hair": "mymod:hair/tail"})`. The whole name is 32 bytes at most, so keep pack ids and names short. Two packs may use the same name.
- It is worn in the worlds that play with the pack. Elsewhere, and on the screen of a player who has not the pack, the character's own layer of that category is drawn.
- **A part** is a `.glb` of the pack, 4 MiB at most, its origin on the bone or attach point it hangs from, its front towards −Z, one unit to a block. `slot` is any name: parts of two packs that both say `back` are never worn together, so use the usual ones, `head`, `face`, `back`, `tail`. A look lists what it wears: `appearance: (parts: ["mymod:wings"])`. Without the pack, nothing is drawn in its place.
- **A part that moves** has clips in its own `.glb`, and `plays` says which goes with each movement of the body, by the names of `assets/animations/`: `idle`, `walk`, `run`, `jump_start`, `fall`, `land`, `swim`, `tread`, `sneak`, `sneak_idle`, `fly`, `climb`, `glide`. A movement left out plays its neighbour's. The clips may move at most 32 nodes, turned and moved but not resized, each at most a block from its place; a clip lasts at most 10 s, and one that loops ends as it starts. What cannot be played is told in the client's log.
- A part is only seen. What makes its wearer fly, glide or run is a status its item gives (`allows`, ADR 0086), or its body (ADR 0055).
- **An item that is worn** names layers and parts of these files in its look, `worn: (layers: [...], parts: [...], hides: [...])`
  (`assets/items/<name>.ron`, ADR 0100): they are drawn over the look of its wearer, each in the place of the look's own
  in that category or slot. A look is still never needed for that: `content/examples_worn` is an example.
- `cargo xtask content-report` reads these files as a server does; F3+R in the game reads them again.
- **A category** the character lacks: `categories: {"gloves": (over: "torso")}`, drawn right over `torso` (over everything without `over`). Its layers say `category: "mymod:gloves"`, and a look wears one: `layers: {"mymod:gloves": "mymod:gloves/neon"}`. A look has 8 layers at most, the character's own kept first.
- **A colour of its own**: `channels: {"glow": [[8 colours, dark to light], ...]}`. A layer paints with it through `codes`, what each channel code of its image names from 0: `codes: ["cloth_a", "mymod:glow"]` makes code 0 the character's `cloth_a` and code 1 the pack's `glow`. Prefer `codes` everywhere: an image without them breaks if the game adds a colour. A look picks an entry: `colors: {"mymod:glow": 1}`; left out, it is the first.
- **More choices for a colour of the character**: `palettes: {"hair": [[8 colours], ...]}`. A look picks one by the pack, `colors: {"mymod:hair": 0}`, over its own `hair`, which is seen again without the pack: the numbers of two packs never mix.
- In all these files a name without a pack is the character's own, and `pack:name` what that pack adds, one this one depends on or this one itself.
- **Another body**: a shape is a `.glb`, 8 MiB at most, with a skin layout of its own and the layers of its body:

  ```ron
  shapes: {"giant": (model: "assets/models/giant.glb", layout: (128, 64), overlays: [], body: {"base": "mymod:giant_skin"})},
  layers: {"giant_skin": (category: "base", shape: "mymod:giant", image: "assets/skins/giant.png")},
  ```

  Its model has every bone of the character, by the same names, each under the same one and turned the same way at rest; where each is, and what is drawn on it, is free. It needs no clip: the character's play on it, each bone moving as far from its own place as it does from the character's. A look wears only the layers laid out for its shape (`appearance: (shape: "mymod:giant")`), so a new body starts with its own skin alone. What a player walks into stays the size of its body in the simulation (ADR 0055): a shape is only seen. One whose model cannot be used is told in the client's log, and drawn as the default shape.
- Not possible yet: a part tinted by a look's colours (step MC3b below). An add-on's body keeps the bones of the character it is added to; other bones are another character, of a game.

## Rules checked (CH1), each with a test

- Paths confined to the pack (as `character`); bone, secondary bone and attach point names unique and non-empty bones; the anatomy names listed bones (its `hand`, a bone or an attach point), each in one arm at most.
- Shapes: at least one; layout sides in `1..=256`; overlay names unique per shape; a body of 1 to `MAX_SKIN_LAYERS` entries, each a known category and a layer of that category and shape.
- Channels: at least one, unique, at most `MAX_TINT_CHANNELS` = 16; fixed ramp names unique and distinct from channels; channels plus fixed ramps at most 256.
- Ramps: `RAMP_LEN` colours in `#rrggbb`; every channel has a palette of 1 to 256 ramps; no palette for an unknown channel.
- Categories: at least one, unique. Layers: known category and shape, confined image path.
- Parts: a slot named as a look's names are, confined model, known attach node, `plays` with a clip's name of 1 to 64 bytes, a stride of 0.1 to 20 blocks only where the body steps or climbs, a `fade_ms` of at most 2000, `hides` naming an overlay of some shape or a category, never a body category.
- Defaults: a known shape, each layer of its category and of that shape, at most `MAX_SKIN_LAYERS`, a colour in range for every channel and none for an unknown one.
- Layer pixels (`validate_layer_pixels`): size equals the layout, A in {0, 255}, B = 0, G below the channel count.
- Wardrobes (`add_wardrobes`, every error at once): file name, at most 64 KiB; a known character of a pack this one depends on; names of `[a-z0-9_/]`, 32 bytes with the pack's id, once per pack; a category and a shape the character has, never a category of the shape's body; an image inside the pack; at most `MAX_CHARACTER_LAYERS` = 256 layers and `MAX_CHARACTER_PARTS` = 256 parts with the character's own.
- Shapes of packs: as the character's own, named as layers are; at most `MAX_CHARACTER_SHAPES` = 16 in all; their body's layers laid out for them.
- Categories and colours of packs: named as layers are; `over` a category of the character's own; a channel whose name is not one of its colours, a palette for one of its channels; palettes of 1 to 256 ramps; at most 64 categories, 48 channels and 2048 ramps in all; `codes` that name channels or fixed ramps there are.
- Looks (`validate_look`): known shape, layers known, of that shape, under their category, at most `MAX_SKIN_LAYERS`; a colour in range for every channel of the character's own and for those of packs it names, at most `MAX_TINT_CHANNELS` in all, one palette to a channel; known parts, one to a slot, at most `MAX_LOOK_PARTS`.

## Steps

| Step | Content | Done when |
|---|---|---|
| CH1 | `game_content::skins`: types, parse, `validate_skins`, `validate_layer_pixels`, `validate_look`, `composite_texel` (done 2026-12-20) | one test per rule; a golden of composited texels; `cargo nextest run -p game_content` green |
| CH2 | (done 2026-12-20: generator, layers, `player.ron`, `slim.bbmodel`, `slim.glb` with the clips, shipped-files test, skill) generator in `tools/character_models/` (from the prototype `blocky.py`): body `.bbmodel`/`.glb` per shape, layer PNGs, `player/characters/player.ron`; a check script (layout, sizes, channels, overlay transparency); the skill `voxel-character-art` rewritten | the pack's file loads and validates; layer images pass `validate_layer_pixels`; contact sheet shown to the owner |
| CH3 | (CH3a done 2026-12-20: `content::load_player_skins` decodes and checks the layers; `character::skin::SkinData` builds the layer array, the ramp table and each look's row of words, proven texel for texel equal to `composite_texel` on three looks; CH3b done 2026-12-20: `SkinMaterial`, `skin.wesl`, the body and clips from `slim.glb`, every player on one material, `pack.ron` names `player`; CH3c done 2026-12-20: `skin_prepass.wesl` masks depth, normals and shadows by each look's coverage; CH3d done 2026-12-21: on the real game, after renaming the WGSL reserved word `layout` the run found, the character drawn, shadowed and outlined, walking and jumping, no error in the log) `game_client`: layers in a texture array per shape, ramps in a table, one material, the per-player row behind the `MeshTag` (next to the light at the eyes), `composite.wesl` mirroring `composite_texel`; the local player drawn with the default look | headless test: N looks, one material; screenshots on the real game |
| CH4 | (done 2026-12-21, plan in ADR 0043's amendment of 2026-12-21: names on the wire, resolved never refused, no persistence) CH4a `game_content::skins::resolve_look`; CH4b `ClientIntent::SetAppearance(Appearance)` and the replicated `game_net::PlayerAppearance`, folded into the unreleased v14, changelog, goldens; CH4c the server (`game_server::appearance`: the game's `player_character` loaded at start, the latest declaration kept per player and applied at most once per `appearance_cooldown_ticks`, the default look from the spawn); CH4d the client (`character::looks`: the `appearance` section of `client.ron` over the game's defaults, declared when the player appears and on change; each player's look resolved against the local files and drawn through a shared, counted row of the looks buffer, its index in the `MeshTag`'s high 16 bits) | `game_server::appearance::tests` (unknown names fall back, last wins, cooldown and its wrap, unchanged not rewritten, no character drops), `game_protocol` round trip, decode bounds and golden, `character::looks::tests`, end to end `net::tests::appearance` |
| CH5 | (the voxel humanoid retired and the docs updated 2026-12-21: `game_content::character`, `player/characters/humanoid.ron`, `assets/models/humanoid/`, `tools/voxel_models/` (its study script moved to `tools/character_models/study.py`); the owner's look on the real game still to come) the voxel humanoid retired (`character` module, `assets/models/humanoid/`, `tools/voxel_models/humanoid.py`), docs (ARCHITECTURE, GLOSSARY, crate AGENTS, skill) | `cargo xtask ci` green; the owner's look on the real game |

## Modular character (ADR 0082)

The owner's goal of 2026-12-26: a pack can add anything that is seen of a character, up to another body. Cosmetic only.

| Step | Content | Done when |
|---|---|---|
| MC1 | Parts of packs: `parts` in `player/wardrobes/`, `slot`; `Look::parts`, the wire's `Appearance::parts` (protocol 33), the `appearance.parts` setting; `character::parts` hangs each from its bone, hides what it hides, lights it | tests of `skins`, `appearance`, `character::parts`; a part worn in the real game (owner check) |
| MC2 | Parts that move: `plays`, a clip of the part's own model for each movement of the body (the slots of ADR 0074) | a pose follows the body's slot (test); the cost of 100 players with 3 moving parts measured |
| MC3 | Categories, channels and palettes of packs: `categories`, `channels`, `palettes` in `player/wardrobes/`, `codes` in a layer; a look's row on the graphics card grows to 64 words | a layer of a pack's category in a pack's colour equals `composite_texel` (test) |
| MC3b | Parts tinted by a look's colours: a shader of its own, written once the rest is built and seen | a part in a look's colour, in the real game |
| MC4 | Body shapes of packs, several drawn at once: `shapes` in `player/wardrobes/`, a model, a skin layout and a body each; the character's clips moved to its bones (`Clips::on`); one material per shape, one looks buffer for all | a clip moves each bone as far on another body, a character's model is that of its look's shape (tests); two shapes side by side (owner check) |
| MC5 | What each bone is for (head, torso, arms, hand) said by the character's file: `anatomy` | no bone name left in `game_client` outside its tests (search), a character of another anatomy is posed (test) |
