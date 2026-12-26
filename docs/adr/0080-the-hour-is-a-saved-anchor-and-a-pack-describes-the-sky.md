---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: owner (the choices listed at the end, on 2026-12-26: every recommendation taken)
consulted: Claude (report `reports/Data driven sky and weather.md`, notes in `research_notes/Data driven sky and weather/`)
---

# ADR-0080: The hour is a saved anchor over the world clock, and a pack describes the sky in rules and looks

## Context and problem statement

The game has one hour, noon, and one sky, a constant colour. The owner asked for skies that packs define: the length of the day, its colours and its light, a sun, a moon, stars, clouds, fog, variations by biome, then weather (ADR 0081). Two questions come first. Who owns the hour, when the world clock (ADR 0052) only goes forward and everything that grows counts on it? And what does a pack write, in which file, read by whom?

## Decision drivers

- Night must cost nothing on the server and mesh nothing again: the sky's light is already a channel of its own in every mesh (ADR 0042, ADR 0044).
- Setting the hour must not touch what grows, burns or falls due (ADR 0052, ADR 0053).
- Data only, checked and bounded, with mechanism names (invariant 10); two packs that disagree are told, never silently merged.
- An author sees a colour change without starting the game again.

## Considered options

The hour:
1. **An anchor**: at clock `c` it was `t` ticks into day `d`, passing at rate `r`; the present is computed.
2. The world clock itself, moved when the hour is set.
3. A second counter stepped each tick.

The files:
- a. **Two files: rules (hashed) and looks (the client's alone).**
- b. One file for both.
- c. Layers above each other, the hour being one of them (Minecraft's timelines).

## Decision

Chosen options: **1 and a**. Option 2 is refused by the database, which stops the saves when the clock goes back, and would rewrite growth. Option 3 drifts between the server and its clients. Option b would make a colour part of the content hash. With c, no biome can have a night of its own, since the hour's layer covers it.

> Summary: in the context of a world whose clock everything that grows relies on, facing a sky that packs define and commands may move, we choose an anchor computed over that clock and two files a sky, to move the sky without touching the world and to tune it live, accepting that a skipped night grows nothing.

1. **The anchor.** `DayAnchor { clock, day, ticks, rate, parts }`: integers only, computed and never stepped. Setting the hour, skipping, freezing and speeding up each write a new anchor at the present clock. The hour is always set *forward*, to the next such hour: the day number never falls. `rate` goes from 0 to 100 times. The anchor keeps the parts of the day it was computed with, so a pack that changes the length of its day does not make the sun jump.
2. **Saved with the tick**, in the same transaction as the clock: a crash takes both back together. An unreadable anchor starts the day again at `starts_at` with a warning. An unreadable clock still refuses the world.
3. **Sent when it changes**: one `DayTime` message (about 20 bytes) on entering, on a command, and when the clock stops or starts. No timer sends it again: the client computes the hour from the synchronised tick, and eases differences over real time. No client message is added; the command asks for a right of its own, `mossholm.time`.
4. **Rules, `skies/<name>.ron`**: the parts of the day and their length, the biomes that vary, the weathers (ADR 0081). Hashed, in the snapshot, read again when the world opens. The game pack names its sky in `pack.ron` (`world_sky`); a world whose packs name none keeps today's fixed sky.
5. **Looks, `assets/skies/<name>.ron`**: colours and light by hour, fog, discs, stars, clouds, and what biomes and weathers change. The client's alone, not hashed, read again with F3+A; a wrong file leaves everything as it was.
6. **The hour is an axis, not a layer.** Every layer may be written by hour. There are three: the world, then the biome (the resolved values averaged by each biome's share around the camera), then the weather.
7. **Entries are slots.** A file with `extends` adds to a sky of its own pack or of one it depends on. Two packs that fill the same slot are refused with both files named, unless one depends on the other: then it replaces the whole entry. Load order never decides.
8. **How it is drawn.** One *frame light* buffer, written in place, holds the held light, the sky's light and its colours. The sky's light multiplies the light curve; blocks' light is untouched, so a lamp is as strong at night. The sky is one full-screen triangle, and the sky and the fog call one function of the direction looked at, so that land lost in the fog takes the colour of the sky behind it.

### Consequences

- Good: nothing is meshed or lit again when night falls, whatever the size of the world.
- Good: the hour costs the server one record and a message when it changes.
- Bad: the content hash and the protocol change once each for the rules and the message.
- Bad: the server sends no looks yet (ADR 0072): a player who lacks the pack gets the hour, and sees the engine's fixed sky.
- Bad: tiles of the far view carry no block light: a distant village stays dark at night.
- Bad: the pause does not stop the clock yet, so the hour runs behind the pause menu.
- Seasons are not designed here.

### Confirmation

- Property tests: the hour is continuous across the parts, midnight, a change of rate and a new length of day; never a panic at any clock.
- Kill the server and open the world: the same hour. Set the hour: the clock is untouched.
- GPU tests: a neutral frame light draws the same picture; a wholly fogged surface is the colour of the sky behind it.
- To be questioned if the shared function costs more than 0.3 ms a frame (a first bound, not measured) at the widest view (`cargo xtask fly-bench` before and after): then the fog's colour is computed per vertex.

## Pros and cons of the options

### 1. An anchor
- Pro: any moment is answered without living those before; one record to save.
- Con: a day already past cannot be asked for once the anchor is replaced (what grows by daylight would need them kept: a later decision).

### 2. The world clock moved
- Pro: one time only.
- Con: stamps ahead of the clock, saves refused, growth rewritten.

### 3. A second counter
- Pro: simple.
- Con: one more value to step, save and correct on every client.

## Open points and references

Decided by the owner on 2026-12-26, each as recommended (the record itself stays Proposed until the owner accepts it):

| Choice | Decided |
|---|---|
| Length of the day | 30 minutes, 9 of them dark |
| How dark a night is | 0.20 of the day's light at full moon, 0.12 at new moon |
| `darkness`, where neither sky nor lamp reaches | 0.03 instead of 0.04, judged beside the nights |
| Where the fog starts by clear weather | 0.60 of the distance drawn, today 0.45 |
| Skipping the night | It moves the sky alone; no beds in this work |
| Time while nobody plays | It stands still, as the clock does |
| Looks of a server's pack | The sky's are the first to be sent, the day looks travel |

- Plan, steps and fields: `docs/specs/sky.md`. Weather: ADR 0081. Biomes on the wire: ADR 0019, amendment of 2026-12-26.
- Compared, with sources, in the report: Minecraft's attributes and timelines, Vintage Story, Luanti, Unturned, Valheim, Terraria, Hytale.
