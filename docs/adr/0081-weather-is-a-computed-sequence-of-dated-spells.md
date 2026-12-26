---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: owner (the choices listed at the end, on 2026-12-26: every recommendation taken)
consulted: Claude (report `reports/Data driven sky and weather.md`, notes in `research_notes/Data driven sky and weather/`)
---

# ADR-0081: Weather is a sequence of dated spells the server computes, and clients never get its seed

## Context and problem statement

A pack names weathers and says how they follow each other (ADR 0080). The server must know which one reigns now, tell everyone the same thing, survive a restart, and answer later for a date in the past, when something that lives by the rain is caught up (ADR 0029, rule 4). What does it keep, and what does it send?

## Decision drivers

- No cost by loaded chunk or by region (INV-30); no message that a timer repeats.
- A past date always gets the same answer, also after a command forced the weather.
- No client may work back to the world's seed (INV-21).
- A pack adds a weather without replacing the files of another.
- Flashes may harm: neither a pack nor a server may decide how strong they are.

## Considered options

1. **Epochs of two hours, each a walk drawn by a hash**: any date is computed.
2. A state stepped each tick, with the time left of the present weather (Minecraft).
3. A draw every hour among weighted weathers.
4. Simulated regions with their own state (Vintage Story).

## Decision

Chosen option: **1**. Option 2 forgets the past. Option 3 cannot say that a storm comes after clouds. Option 4 costs by region loaded.

> Summary: in the context of a server whose cost follows its players, facing a weather that the past will be asked about, we choose spells computed from a secret number and a list of forced dates, to answer for any moment without stepping anything, accepting that a changed table changes the natural past.

1. **Spells.** Running time is cut into epochs of two hours. Each starts with `first_weather`; a bounded walk draws how long a spell lasts and what follows it, until the epoch is full (at most 120 spells, 12 on average with the example). The draw is a hash of the weather's own seed, a zone, the epoch and the step.
2. **`after`, not `next`.** A weather says what it may come after, with a weight. An added weather touches no other entry.
3. **One zone for the whole world first.** The zone's number is in the hash from the start and is 0. Several zones with fronts that travel would change values and one message, not the saves.
4. **Forced weather is a list of dated intervals** laid over the natural sequence: at most 256, those older than the catch-up cap dropped, a command past the bound refused. The past stays as it was lived.
5. **Its own secret seed**, drawn from the operating system when a world first opens with a sky, and saved. Never made from the world's seed: the mixing used for land can be undone. Clients get the previous, the present and the next spell (`Weather`, about 20 bytes, when the next one becomes known or one is forced), never the seed.
6. **`precipitation` is a share, warm or cold by biome and height.** What falls stops at a *cover* the client computes from the blocks it holds (the highest cell with a collision box or a fluid), not at the sky's mask, which passes through what light passes through.
7. **Strikes are drawn, not lived**, at first: every client works out the same ones from the present spell. The day one sets fire or hurts, the server draws it with its secret and sends it: another decision.
8. **The limit on flashes belongs to the client**, where the light of the frame is computed: at most 0.06 more of the light, one pulse a second, up in 80 ms and down in 500 ms; any other change of the sky at most 0.25 of the light a second, but for the first sky on entering. (Written without the exemption for a teleport first planned: the biomes ease there anyway, and a server cannot use it.) What falls and the cover of the clouds change as slowly. The fog's distance, which follows the view a server grants, comes nearer at once, since it hides the edge of the land, and opens again by e^0.5 a second. Not covered: what the world itself holds, blocks and the fluid the eye is in, and the pictures of a pack. A setting: full, reduced (the strike alone), off.
9. **Nothing else obeys the weather yet.** Blocks that ask for the hour or for rain, then growth that counts them, come last and under an ADR of their own: a mistake there is saved in worlds.

### Consequences

- Good: 1,000 players cost some 35 bytes a second for the whole server; the server draws a spell every ten minutes.
- Good: a weather is written once, over every biome and every hour.
- Bad: everyone has the same sky at the same time, however far apart they are.
- Bad: changing a pack's table changes what the past would have been.
- Bad: a roof higher than the chunks held above the player lets what falls through.
- The `/weather` command asks for a right of its own, `mossholm.weather`.

### Confirmation

- Property tests: any date gives what the walk gives; forcing never changes a date before it; the walk always ends.
- A search of the bytes sent for the seed finds nothing.
- The limiter against a pack that asks for twenty strikes a minute and a server that changes its mind each tick. The published thresholds are a design target, not a certificate.

## Pros and cons of the options

### 1. Computed spells
- Pro: no state, any date, two integers a spell on the wire.
- Con: an epoch always starts with the same weather.

### 2. A stepped state
- Pro: the simplest.
- Con: no past; ending one weather can start another at once.

### 3. A draw every hour
- Pro: easy to write in a table.
- Con: no order between weathers.

### 4. Simulated regions
- Pro: a storm one can see coming.
- Con: work for every loaded region, refused by INV-30.

## Open points and references

Decided by the owner on 2026-12-26, each as recommended (the record itself stays Proposed until the owner accepts it):

| Choice | Decided |
|---|---|
| Zones | One for the world first |
| What falls through glass | Nothing: a cover of its own |
| Snow lying on the ground | Later, with growth by rain: layers need catching up, and white paint would whiten under trees |
| Flashes at the first launch | Reduced |
| Rain or daylight in growth | Later, decided after step 15 of the plan |

- Plan, steps and fields: `docs/specs/sky.md`. The hour and the files: ADR 0080.
- Compared, with sources, in the report: Minecraft, Vintage Story, Unturned, Hytale (community pages only), WCAG 2.2 on flashes.
