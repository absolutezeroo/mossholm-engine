# Sky and weather: plan and field reference

A pack describes its sky, the server owns the hour and the weather, the client draws them. Decisions: ADR 0080 (the hour, the files), ADR 0081 (the weather), ADR 0019 (biomes on the wire, amendment of 2026-12-26); all Proposed, their open choices answered by the owner on 2026-12-26. Reasons, sources and a whole example of both files: `reports/Data driven sky and weather.md`. Update this file when a step finishes.

## In short

- **Rules** (`world/skies/<name>.ron`, hashed): the parts of the day, the biomes that vary, which weather may follow which.
- **Looks** (`assets/skies/<name>.ron`, the client's alone, read again with F3+A): colours and light by hour, fog, discs, stars, clouds, what falls.
- **On the server**: one saved anchor over the world clock, and a sequence of dated spells. Two short messages, sent when something changes.
- **On the client**: one buffer written each frame, one multiplication in `shade_lit`, one triangle for the sky, one colour function for the sky and the fog. No mesh is built or lit again when night falls.

## Steps

Each step is one change with its own gate. Steps 1 and 2 change neither the protocol nor the content hash. Steps 3 to 6 share one branch, so that the golden files move once for them; steps 10 and 12 change the format again. The version numbers are taken when merging.

| # | One change | Gate | What can go wrong first | Status |
|---|---|---|---|---|
| 0 | ADR 0080, ADR 0081, the amendment of ADR 0019, this plan | The owner's answers to the open choices | | Written 2026-12-26, choices answered the same day |
| 1 | The frame light buffer; the sky's level and tint in `shade_lit`; `game/sky` sets them | A neutral light draws the same picture (GPU test). **Owner sees**: a night at six levels, with a cave mouth | Buffer resized; held light lost | Written 2026-12-26, neither built nor tested |
| 2 | The sky's triangle, the colour shared with the fog, the dither | A wholly fogged surface equals the sky (GPU test); `fly-bench` before and after. **Owner sees**: dusk and night without seam or bands | Drawn over fluids; eye in a fluid; title; camera without a window | Written 2026-12-26, neither built, tested nor measured |
| 3 | Pure day arithmetic: parts, hour, anchor (`game_sim`) | Property tests: continuous across parts, midnight, rate, new length of day | Overflow; wrap at midnight; rate 0 | Written 2026-12-26, neither built nor tested |
| 4 | `world/skies/*.ron`: loader, hash, snapshot, reference, report | One refusal test a rule; a hostile snapshot refused; goldens to the owner | A sky no pack names; another game's sky | Written 2026-12-26, neither built nor tested |
| 5 | The anchor on the server, saved with the tick; `/time` | Kill and open again: same hour, clock untouched; refused to a player without the right | Two sets in one tick; anchor ahead of the clock | Written 2026-12-26, neither built nor tested |
| 6 | `DayTime`; the client's hour, eased and bounded in speed | Two clients with 200 ms of jitter and 5 % loss agree within a few ticks. **Owner sees**: the day turning by itself | Tick jump; clock stopped while a player loads; leave and rejoin | Written 2026-12-26, neither built nor tested; the day is seen to turn from step 7, whose files hold its colours |
| 7 | `assets/skies/*.ron`, with F3+A | A wrong file keeps the last good sky. **Owner tunes** the day | Looks of a pack the world does not use; no look file | Written 2026-12-26, neither built nor tested. Each later step adds its own fields to the file: until then they are refused as unknown |
| 8 | Discs and stars | **Owner looks** at each phase, and at a rise behind hills | A disc below the horizon; stars that shimmer | Written 2026-12-26, neither built nor tested. The stars are drawn in the sky's shader, not as quads of their own: each pixel takes the share of it a star covers, so they do not shimmer, and there is nothing to sort against fluids |
| 9 | Clouds: off, flat, boxes | The same clouds for two clients; `fly-bench`. **Owner looks** from below, above and inside | A jump where the pattern wraps; precision after months | Written 2026-12-26, neither built nor tested nor measured. One mesh of 128 by 128 cells, repeated around the camera; no flat layer beyond the boxes, which fade in the sky at 1,000 blocks |
| 10 | A biome index per column in `ChunkData` (ADR 0019) | Goldens; a generated chunk and a saved one carry the same map; time per chunk | A hostile palette; cost for saved chunks | Written 2026-12-26, neither built nor tested nor measured. Runs instead of a palette; read for a saved chunk from the columns the sky of the server already asks the generator for |
| 11 | The biome layer, blended by place and time | Walk, fly and teleport over a border: no jump. **Owner looks** | Islands of one block that flicker | Written 2026-12-26, neither built nor tested. The reach and the time are the look's own (`blend`) |
| 12 | Weather rules: spells, forced intervals, own seed, message, `/weather` | Any date equals the walk; forcing never changes the past; no seed in the bytes sent | A table edited; a weather gone from the pack; list full | Written 2026-12-26, neither built nor tested. `/weather set <name> [seconds]`, `/weather free`; the secret and the dates in one record, `weather`; the draw is a keyed BLAKE3, which nobody can undo; what was asked for is kept as long as `timed_max_unloaded_ticks` |
| 13 | The weather's look: light, fog, clouds | **Owner looks** at each at noon, dusk and night | Two changes in one transition; crossing a biome in rain | Written 2026-12-26, neither built nor tested. A weather that comes while another was still coming takes the place of what was seen; `clear`, the discs and stars still seen, is a field of a biome too; the light's least holds for biomes too |
| 14 | What falls, and its cover, with a density setting | Dry under glass and a ledge, falling outside the window; measured on a weak card. **Owner looks** | A roof placed or broken in the rain; the chunk above missing | Written 2026-12-26, neither built, tested nor measured. Strips over a cover kept by column of chunks (`skies/cover.rs`); setting `sky.precipitation`: off, near (5 blocks, the default), far (10); a strip stands upright where it would lean from under a roof; what lands is a ring drawn by the shader, no picture; what falls from the previous weather and from the next are both drawn while one takes the other's place |
| 15 | Strikes, the limit on flashes, its setting | The limiter against a hostile pack and server. **Owner looks** at full and reduced | Several strikes at once; `/weather` repeated | Written 2026-12-26, neither built nor tested. `shading/sky/limit.rs` is the last thing the sky passes through; setting `sky.flashes`: off, reduced (the strike alone, the default), full (the pulse too). Stricter than planned: a teleport is **not** exempt from the 0.25 a second (the biomes already ease there), a strike itself is seen once a second at most, all strikes together, the sun and the moon fade out and in rather than jump, and the clouds' cover follows the same limit. A strike is drawn on the sky, behind the land and the clouds, 48 to 289 blocks away; without sound. Not limited: the pictures of what falls, which a pack could draw striped and fast, and the distance of the fog when a server changes the view distance it grants |
| 16 | *Optional*: several zones, fronts that travel | One change a crossing at most. **Owner looks** at a front coming | Walking along an edge | |
| 17 | The hour and rain asked by `responds` | `timed` and `spreads` refuse them; the same answer after a restart | The `_` arm of `passing` hides a new condition; the wrong clock | |
| 18 | Growth by daylight and rain, the cover on the server: **an ADR of its own** | Watched equals left alone, through skips, forced rain and freezes | Growth rewritten; a burst of due stages | |

## Trials

Settled only on a screen or by a measure.

| Trial | Question | If it fails |
|---|---|---|
| The sky's triangle, after the cut-out terrain, in the main opaque pass (the place of Bevy's own `Skybox`: what is written) | Right with 4× anti-aliasing, with fluids, with the camera without a window? | A pass of its own between the opaque and the transparent ones, with the same pipeline |
| The shared function on every fogged pixel | Its cost at view 32 and far view 128; is a fogged surface exactly the sky's colour? | The fog's colour computed per vertex |
| Clouds as boxes | Cost at 1,000 blocks; does the end of the clouds show? | Larger cells, or `flat` by default |
| Strips at 5 and 10 blocks | Cost on an integrated graphics card | 5 blocks by default |

## Choices for the owner

Decided by the owner on 2026-12-26: every recommendation below is taken. The first group is in ADR 0080, the second in ADR 0081. What only an eye can settle stays to be judged at its step (`docs/OWNER_CHECKS.md`); each value is in the pack's files or in `client.ron`, never in code.

| Choice | Decided | Judged at step |
|---|---|---|
| Length of the day | 30 minutes, 9 of them dark | 6 |
| How dark a night is | 0.20 of the day's light at full moon, 0.12 at new moon | 1 |
| `darkness` (caves) | 0.03 instead of 0.04, a field of the looks | 1 |
| Start of the fog by clear weather | 0.60 of the distance drawn, today 0.45 | 2 |
| Skipping the night | Moves the sky alone, no beds | 5 |
| Time while nobody plays | Stands still | 5 |
| Looks of a server's pack | The sky's sent first, once looks travel | 7 |
| Weather zones | One for the world first | 12 |
| What falls through glass | Nothing | 14 |
| Snow lying on the ground | Later, with step 18 | 18 |
| Flashes at the first launch | Reduced | 15 |
| Rain or daylight in growth | Later, decided after step 15 | 18 |

## Rules: `world/skies/<name>.ron`

At most 64 KiB, 64 skies, 64 weathers, 255 biomes (their numbers travel as one byte, 0 for a biome not listed). Unknown fields are refused; every error is collected with its file and line. Without `extends` the file is a sky, named `pack:stem`; with it, each entry fills a slot of the sky it extends (ADR 0080, point 7). A slot is a weather, a biome, one disc, or one of `day`, `first_weather`, `sky`, `light`, `fog`, `stars`, `clouds`.

| Field | Unit | Default | Bounds and checks |
|---|---|---|---|
| `extends` | `pack:name` | none: a sky of its own | this pack's, or one of a pack it depends on |
| `day.parts` | list | none: always noon | 1 to 8, `from` strictly rising; a whole day of 60 to 604,800 s |
| `day.parts[].name` | name | required | `[a-z0-9_]+`, 32 bytes, unique; what `/time set` takes |
| `day.parts[].from` | hour of a 24 h clock | required | 0 to under 24, by 0.001 |
| `day.parts[].lasts_s` | real seconds | required | 1 to 86,400 |
| `day.starts_at` | hour | the first part's `from` | 0 to under 24 |
| `day.cycle_days` | days | 1: no phases | 1 to 64 |
| `biomes{name}.precipitation` | `warm`, `cold`, `nothing` | `warm` | a biome of the merged world generation |
| `biomes{name}.cold_above` | block height | none | -512 to 512, within the world |
| `first_weather` | `pack:name` | none: no weather | required if there are weathers |
| `weathers{name}.lasts_s` | (least, most) seconds | required | 60 to 7,200, in order |
| `weathers{name}.comes_s` | seconds | 60 | 1 to 600, at most the least `lasts_s` |
| `weathers{name}.precipitation` | share | 0 | 0 to 1 |
| `weathers{name}.after` | weights by weather | empty | 1 to 1,000 each; every weather can be reached from the first; one that no other comes after is followed by `first_weather`, so that an add-on can add one without touching the game's file |

The game pack names the sky of its worlds in its `pack.ron` (`world_sky: "day"`); a sky no pack names is loaded and checked all the same. A biome must be one of the game's own land or of what the packs make of it: checked at the server's start and by `cargo xtask content-report`. The whole format, weathers included, entered the content hash at once at step 4 (version 23), so step 12 changes only the protocol.

A part spreads its hours evenly over its real seconds: a pack makes the night longer without touching a colour.

The `biomes` list also numbers the biomes on the wire (ADR 0019): a look that varies a biome needs it here, if only as `()`.

## Looks: `assets/skies/<name>.ron`

The same stem as the rules, or `extends` to add to another's, by slots as for the rules: each field below is one, and each disc, biome and weather. A world is drawn from its own packs alone, read when it is entered (its server names them); the look of a sky that is not the world's is never shown. `darkness` (0 to 1, the client's own when left out) is what is left in caves. A list by hour holds 1 to 32 keys, sorted, and wraps around midnight. Colours are `"#rrggbb"` in sRGB, mixed in Oklab; levels and shares are mixed linearly.

| Field | Unit | Default | Bounds |
|---|---|---|---|
| `sky[]`: `hour`, `zenith`, `horizon`, `lit` | hour, colours | today's sky; `lit` = `horizon` | `lit` is the horizon on the side of the leading disc |
| `horizon_degrees` | height where the zenith's colour is reached | 35 | 5 to 90 |
| `light[]`: `hour`, `level`, `at_new`, `tint` | factor of **linear** light; colour | 1; `level`; white | 0 to 1 |
| `light_least` | the same factor | 0.10 | 0 to 1; no weather goes below it |
| `fog`: `start`, `end` | share of the distance drawn | the client's `start_fraction`; 1 | 0 to 1; `end` at least 0.1 |
| `discs{name}`: `texture` | `name`, a file of the pack's `assets/textures/sky/`, or `pack:name` | required | a square of at most 256 pixels a side per phase; 8 discs |
| `discs{}`: `size_degrees`, `noon`, `tilt_degrees` | degrees, hour when highest, degrees | 8, 12, 0 | 0.5 to 45; 0 to 24; -60 to 60 |
| `discs{}`: `phases`, `leads` | images side by side; flag | 1; false | 1 to 64, on one disc at most (`at_new` follows it), the next one when the disc is lowest; one leader at most |
| `stars`: `count`, `size_degrees`, `seed`, `color`, `shown[]` | number, degrees, number, colour, (hour, share) | 0, 0.35, 0, white, always | 4,096, fewer when they are large (1,350 of 2 degrees); 0.05 to 2; they turn with the leading disc's path |
| `clouds`: `height`, `thickness`, `cell` | blocks | required, 4, 16 | -1,024 to 4,096; 0 to 32; 8 to 64 |
| `clouds`: `cover`, `opacity`, `speed`, `toward_degrees`, `seed` | shares, blocks/s, degrees, number | 0.3, 1, 0.8, 270, 0 | 0 to 1; 0 to 1; 0 to 20 |
| `clouds`: `color[]`, `underside` | (hour, colour), share | white lit by the sky, 0.8 | the colour from above; 0 to 1 of it from below |
| `blend`: `blocks`, `seconds` | how far around the player biomes count, how long two thirds of a change take | 24, 1.5 | 0 to 64; 0 to 30 |
| `biomes{}`, `weathers{}`: `sky`, `light`, `fog`, `clouds`, `clear` | changes (below) | nothing | `clear`, what is still seen of the discs and the stars, 0 to 1; `light: (times, tint)`, `times` 0 to 2 and never past full day; `fog: (start, end, end_least)`, the last in blocks, 0 to 4,096 |
| `weathers{}.comes` | (from, to) shares of `comes_s` | (0, 1) | for `clouds`, `sky` (light and fog too), `precipitation` |
| `weathers{}.precipitation.warm`, `.cold` | `texture` (as a disc's, one square, 4 blocks a side), `speed` blocks/s, `slant`, `sway` blocks, `splash` | slant 0, sway 0, no splash | 0.1 to 40; slant up to 0.27, the way the clouds go; sway up to 2; nothing is drawn where the one needed is left out |
| `weathers{}.strikes`: `per_minute`, `color`, `flash` | number, colour, added light | none | 0 to 20, seen from one place on average; white; 0, up to 1 of full day, of which the client gives 0.06 at most |

A change of colour is `tint` (multiply), `toward` (mix towards a colour), `gray` (mix towards its own grey, of so much of its light) or `keys` (another list by hour). Light multiplies. Fog may only come nearer: a weather never clears a biome's mist.

## First values, all to be judged by eye

| Quantity | First value |
|---|---|
| Whole day | dawn 3, day 15, dusk 3, dark 9 minutes |
| Night's light, full and new moon | 0.20 and 0.12, tint `#a9bbff` |
| Rain on the sky | grey 0.75, share 0.70; light × 0.70 |
| Storm | grey 0.40, share 0.85; light × 0.45 |
| Clouds | height 192, 4 thick, cells of 16, 0.8 block/s, cover 0.30 |
| Biomes blended | over 24 blocks, 1.5 s (`blend`) |
| Strikes seen in a storm | 2 a minute |

The ten keys of the day's colours are in the report's example.
