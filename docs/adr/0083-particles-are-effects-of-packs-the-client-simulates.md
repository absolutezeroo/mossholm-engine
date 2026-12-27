---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: owner (the plan, its five steps, the ambience and what seeps through a block, on 2026-12-26)
consulted: Claude
---

# ADR-0083: Particles are effects described by packs, and simulated on the client's processor

## Context and problem statement

Nothing is seen of a block that breaks, of a foot that lands, of a torch that burns. The owner wants any particle to be made in a `.ron` file, each block to have its own, and steps, the air of a place, characters, leaves that fall and stone that seeps under water to go the same way. Who describes a particle, who moves it, and what does the server say of it?

## Decision drivers

- Everything in the packs' files, read again in game; the engine names no block.
- The server's cost does not grow with what is only seen (ADR 0029, INV-30).
- Particles meet the world's blocks and fluids, take the textures and tints of blocks, and are lit as the terrain is (ADR 0044).
- A hostile pack or server cannot make the frame long.

## Considered options

1. **A small system of our own**: effects read from the packs, moved on the processor, drawn in one instanced call per way of blending.
2. bevy_hanabi: effects simulated on the graphics card (its fit with Bevy 0.20 not verified).
3. An entity and a mesh for each particle.
4. The server decides and sends every particle.

## Decision

Chosen option: **1**. On the graphics card (2), a particle does not know the blocks: a drop could neither fall on a floor nor end in water without giving the card the world, and an effect is a program compiled when it is first seen, where ours is a line in a table. Option 3 costs an entity a piece for thousands of short lives. Option 4 pays in bandwidth for what each client already sees happen.

> Summary: in the context of packs that describe everything seen, facing particles that must fall on the world's own blocks, we choose effects in RON simulated on the client's processor, to give any pack the same means as the game, accepting a cap of some thousands at once.

1. **An effect is a file**, `assets/particles/<name>.ron`: up to eight emitters (look, colours, number, place, movement, life, what a block or a fluid does to it, the effects its end starts). A pack replaces one of a pack it depends on (`replaces`). Effects that start each other without end are refused when read.
2. **A block's look says its own** (`particles` in `assets/blocks/<name>.ron`): `broken`, `placed`, `struck`, `stepped`, `landed`, `entered`, and what it is `given_off` all the time, by state and by what is around it (`needs`: a fluid within so many blocks above has a rock drip). A block that says nothing has the engine pack's effects, made of its own texture.
3. **The air is an effect that `appears`** by itself: per biome, hour, weather, light, sky, and the block under or over it.
4. **Characters**: a movement, an emote or a worn part names effects and the bone they start from.
5. **The client starts all of these from what it sees.** The server tells of an effect only when a block's rule (`particles` in `responds`, ADR 0058) or `/particle` asks for one: `Particles`, a name and a place, at most 16 a tick to a client, within 5 chunks, lost past that. The server never reads an effect.
6. **Bounds are the client's**: 4,096 particles at once, 512 effects a frame, and an amount the player chooses (off, reduced, full). What a block gives off is drawn around the camera from a table by chunk, not by walking blocks each frame.

### Consequences

- Good: a mod's block has debris, steps and splashes without a line; a seeping rock is one line.
- Good: 100 players in one place cost the server nothing more.
- Bad: two players do not see the same leaf fall.
- Bad: a particle seen through a fluid is drawn over it: both are blended, in two passes.
- Bad: a cap of some thousands; a storm of tens of thousands stays what falls from the sky (ADR 0081), drawn otherwise.

### Confirmation

- Tests: caps hold whatever a file or a server asks, nothing goes through the ground, every shipped file loads, the shader compiles.
- Too many at once (2026-12-27): an effect says what it `matters` (`decor`, `event`, `warning`), and each may fill a share of the pool, decoration less from afar. Particles there are never evicted.
- The criterion to look again: a frame where particles take more than 0.5 ms on the owner's machine at the full amount.

## Pros and cons of the options

### 1. Our own, on the processor
- Pro: meets blocks and fluids exactly; one buffer, two draw calls; no pipeline by effect.
- Con: thousands, not hundreds of thousands.

### 2. bevy_hanabi
- Pro: very many particles, an editor's vocabulary of modifiers.
- Con: no blocks; another crate to move with each Bevy; compiles as effects appear.

### 3. Entities
- Pro: nothing to write.
- Con: spawning and despawning thousands a second; no shared texture array.

### 4. From the server
- Pro: everyone sees the same.
- Con: messages for what clients already know.

## Open points and references

- Sounds are to be started by the same events.
- Files, fields and examples: `docs/specs/particles.md`, `docs/pack-reference/particles.md`.
