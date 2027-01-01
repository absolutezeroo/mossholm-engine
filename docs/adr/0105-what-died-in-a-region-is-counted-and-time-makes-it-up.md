---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-31
decision-makers: the owner
consulted: none
---

# ADR-0105: What died in a region is counted, and time makes it up

## Context and problem statement

Creatures come with the land once, then over time around who plays (ADR 0096). So either a kind never came back where it was hunted (wolves, bears, owls: a valley
emptied in an evening stayed empty for ever), or it came without end however many were killed. The owner wants a world that is hunted out, comes back, and is filled again
from beside. How does the server know how many live somewhere, when most of them sleep in the database with their chunks?

## Decision drivers

- The server's cost follows what players do (INV-30): nothing goes through the regions, nor through the creatures that sleep.
- Nothing comes by dying twice, nor by leaving and coming back; a crash gives back no life.
- A pack says how many and how fast; a second pack may say otherwise.
- Worlds that exist already go on as they are.

## Considered options

1. **Count the dead**: each region keeps, for each file of `world/spawns/`, how many are missing and since when; how many are back is worked out when somebody asks.
2. Count the living: a number for each region and kind, moved as creatures are born, die and cross its edges.
3. A simulation of the regions far away: births, hunts and moves by steps of an hour.
4. Change nothing, and let everything come over time without end.

## Decision

Chosen: **1**.

> Summary: in the context of creatures that mostly sleep in the database, facing land that was emptied for ever or refilled without end, we choose to keep what is missing in
> each region and to work out its return from the world's clock, to have hunting matter at no cost while nobody is there, accepting that the living are never counted one by one.

1. `population` of a `world/spawns/` file says how many live in a region (`most`), how long until there is one more while some are left (`back_s`), how long until one comes over from a
   region beside once none is (`from_beside_s`; without it they are gone for good), and how wide a region is (`region`, 256 blocks).
2. One that dies, of whatever, is missed by the region it died in: by the first file, in the order of their names, that names its kind and holds for its biome, or else by the first that names it, since
   one may die beside where its own live. One born of two that a player fed is
   nobody's loss, nor is one that a command or a script takes away.
3. Those that stay come `over_time` only in the place of one that died, once time made up for it: one of its kind or of those `with` it, as often as the file has of each with the land, so that
   no kind of a herd dies out for the others; no young. Those that `leave` come less often, in proportion to what is left.
4. A region has a row (`creature_lack`: missing in thousandths, dead whose place nobody took, the world's clock) from the first that dies to the last that is made up for, in the transaction of the death.
   It is read at the start, held in memory, and never gone through.
5. An empty region is filled if half of them live in one of the four beside, or do again since some came there, three regions farther at most.

### Consequences

- Positive: a region nobody visits costs nothing and comes back all the same; a world never hunted in has no row.
- Positive: the prey a pack of wolves kills is made up for as well as what a player does.
- Negative: `most` is what a file says, not what was drawn with the land: a region that was given three of a kind of eight comes back to three, and the command says "eight of eight".
- Negative: land that is seen for the first time has all its creatures, even in a region that was emptied: what was never seen was never hunted.
- Negative: one that walks into another region and dies there is missed there. Over 256 blocks it hardly matters.
- Negative: another `region` in a world that is played forgets what died, as another name of the file does.
- Negative: one put there by a command or a script counts as any other when it dies; and one that `becomes` a kind that no file names has left its region without being missed.
- In the code: whatever has a creature die goes through `Creatures::dying`; a new way that skips it would empty the land without a trace.

### What packs and scripts can do with it

- `.ron`: the four values above, for each file. In the code: three regions looked at beside, half of them for some to come over.
- Other packs: one file `replaces` another, population included; no field of it alone can be changed.
- Luau: nothing reads nor sets it, nor hears that a region is empty (`MS-26`).
- The rest: `/creature_region <kind> [missing]` says it and sets it (`mossholm.creature`). Nothing is shown to players. Rows of a file that is gone stay, and count again if it comes back.

### Confirmation

Tests: `game_server` `creatures::stocks::tests` (one for one, those `with` them, one that dies elsewhere, an empty region, those that leave, what is saved), `creatures::harmed::tests`, `creatures::spawns::tests`
(each of the game's that stays has one), `game_persistence` (rows, upgrade). In question if players find land dead after a week of play, or herds without end round a farm.

## Rejected options

- **2**: a count and the creatures themselves are two truths, and each crash, removed pack or lost chunk parts them for good.
- **3**: a cost for each region ever seen, and lives nobody watches; the same outcome is one division.
- **4**: killing has no weight, and what is rare is so only until one waits ten minutes.

## Open questions

- Are the game's times right (sheep one more each half hour, wolves each hour and a half, an empty region first filled after two to six hours)? To be judged in play.
- Seasons: nothing makes `back_s` differ by the time of the year yet.
