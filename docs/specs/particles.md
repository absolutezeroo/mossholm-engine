# Particles: how a pack makes them

Decision: ADR 0083 (Proposed). Every field, its bounds and its default: [`docs/pack-reference/particles.md`](../pack-reference/particles.md). In game, F3+A reads every file below again; a wrong one keeps the last good set and is told in the log.

## An effect

`assets/particles/spark.ron` of the pack `mymod` is the effect `mymod:spark`:

```ron
(
    emitters: [(
        count: (2, 3),
        color: ["#ffd27a"],
        glow: 1,
        speed: (1, 3),
        gravity: 14,
        life_s: (0.3, 0.8),
        size: 0.05,
        at_blocks: bounces(0.4),
    )],
)
```

- `look`: a plain `square`, `block(pixels: 4)` (a piece of the block's own texture), or `picture(texture: "leaf", frames: 4, plays: one)` of `assets/textures/particles/`.
- `colored_by: tint` takes the block's tint (a grey leaf on any tree), `block` its colour on the whole.
- `at_blocks`: `stops`, `through`, `ends`, `bounces(0.3)`. `at_fluids`: `through`, `stops` (it floats), `ends`.
- `at_contact`, `at_end`: the effects that start there. A drop hangs, falls, then splashes: three files.
- `replaces: "othermod:spark"` takes the place of an effect of a pack this one depends on.

## What a block gives

In its look, `assets/blocks/<name>.ron`:

```ron
particles: (
    broken: ["shards"],        // `[]`: nothing; left out: pieces of its texture
    stepped: ["dust"],
    given_off: [
        (effect: "falling_leaf", per_s: 0.006, from: bottom),
        (effect: "torch_spark", per_s: 1.2, point: (8, 13, 12), when: { "lit": true }),
        // What seeps: a fluid on it, or on the block over it.
        (effect: "water_drop", per_s: 0.06, from: bottom,
         needs: [(side: top, of: ["mymod:water"], within: 2)]),
    ],
),
```

`per_s` is for one block: 0.006 is a leaf every three minutes from each, a few a minute from a tree.

## The air of a place

An effect that `appears` starts by itself around the player:

```ron
appears: [(
    per_s: 80, within: 24, hours: (20, 5), sky: open, light: (0, 9),
    weathers: ["mymod:clear"], over: ["mymod:grass"],
)],
```

`per_s` is what there would be if every place around fitted: most do not.

## Characters

- A movement or an emote, in `assets/animations/<character>.ron`: `particles: [(effect: "mymod:confetti", from: "hand_r", at_s: 0.4)]`, or `every_s` to go on.
- A part a character wears, in its geometry: `particles: [(effect: "mymod:feather", per_s: 0.5, moving: true)]`.

## From the server

- A block's rule: `responds(rules: [(on: [pressed], do: [particles(effect: "mymod:spark")])])`.
- `/particle mymod:spark`, or `/particle mymod:spark 10 64 -3`; the right is `mossholm.particles`.

A client whose packs lack the effect shows nothing.

## Known limits

- 4,096 particles at once; past that the new ones do not come.
- A particle in a fluid or behind it is drawn over it.
- `biomes` and `weathers` are those the world's sky lists: the others are not told to a client.
- Rain and snow are the sky's (ADR 0081), not effects.
