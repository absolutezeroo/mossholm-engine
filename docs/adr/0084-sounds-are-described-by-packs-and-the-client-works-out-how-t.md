---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: owner (the plan, Kira, free recordings, the two mods as references, on 2026-12-26)
consulted: Claude
---

# ADR-0084: Sounds are described by packs, started by what the client sees, and heard through the world's own blocks

## Context and problem statement

The game is mute. The owner wants what two mods give another game: echo in a cave, voices muffled by a wall, a sound that comes from the door, and a nature that lives by place and hour. As for particles (ADR 0083), all of it must be in the packs' files. Who describes a sound, who starts it, what works out how it reaches the ear, and with which library?

## Decision drivers

- Everything in the packs' files, read again in game; the engine names no block.
- The server's cost does not grow with what is only heard (ADR 0029, INV-30).
- Nothing blocks the frame; a hostile pack or server fills neither the memory nor the ears.
- A library that does not hold back an update of Bevy, and that tests can run without a sound card.
- The repository is public: every recording may be shared.

## Considered options

1. **Kira** (0.12.6, MIT or Apache-2.0, 2026-10-28), with the acoustics ours. Versions read on crates.io on 2026-12-26.
2. bevy_seedling (0.9.0, for Bevy 0.20, 2026-11-24) over Firewheel (0.15.0), with the acoustics ours.
3. Steam Audio through `audionimbus` (0.18.0): acoustics simulated on meshes.
4. Bevy's own audio.

## Decision

Chosen option: **1**. Kira has tracks with a place, sends to echoes whose level changes while they play, filters, recordings read as they are heard, and a backend for tests; it knows nothing of Bevy. Option 2 has the same means and closer ties to Bevy: one more crate to wait for at each of its versions. Option 3 wants a mesh of the world, made again at each edit, and a C++ library; blocks give the answer from their own cells. Option 4 has neither echo nor filter.

> Summary: in the context of packs that describe everything heard, facing caves and walls that must be heard as such, we choose sounds in RON played by Kira, with our own acoustics worked out from the blocks on the client, to give any pack the same means as the game, accepting that two players do not hear the same bird.

1. **Files**: recordings in `assets/audio/`, sounds in `assets/sounds/`, what a kind of block sounds like in `assets/sound_sets/`, places in `assets/ambiences/`. They are neither in the content hash nor read by the server; a server sends them as it does pictures (ADR 0012's amendment).
2. **The client starts sounds from what it sees**, at the moments particles start. The server tells of one only when a block's rule or `/sound` asks: `Sound`, a name and a place, bounded as `Particles`.
3. **One filling of the air** around the ear, on a background thread, serves both the ambience (how open, how large, what is around) and the way round walls.
4. **Lines from the sound** say what walls take and how the place echoes. Three echoes, short, middle and long, are shared by all sounds, each sending more or less to each.
5. **Bounds are the client's** (`docs/specs/sounds.md`, Bounds).
6. **Recordings are CC0**, each with its source in the pack's `CREDITS.md`, made ready by `tools/sounds/build.py`. *(Since 2026-12-28 the packs play recordings made for this game, or computed by `tools/sounds/creatures.py`; the script went on 2027-01-02.)*

### Consequences

- Good: a mod's block sounds like its kind with one word, and is never mute.
- Good: 100 players in one place cost the server nothing more.
- Good: a wall built or a door opened is heard at once: nothing is prepared ahead.
- Bad: two players do not hear the same bird at the same time.
- Bad: echoes are three machines mixed, not the true answer of the place.
- Bad: a repository some tens of MiB larger for good.
- Bad: one more library in the client, and its threads.

### Confirmation

- Tests: the bounds hold whatever a file or a server asks; a sound behind a wall with a door comes from the door; a cave echoes more than a field; every shipped file loads.
- The criteria to look again: the frame's part above 0.5 ms, or the background one above 10 ms, on the owner's machine.

## Pros and cons of the options

### 1. Kira
- Pro: no tie to Bevy; echo, filters, sends, streaming, a mock backend.
- Con: a thin layer of ours between the world and its tracks; its panning is simple (left and right).

### 2. bevy_seedling
- Pro: sounds are entities; a cutoff in its spatial node.
- Con: follows Bevy's versions; an engine that moves fast (0.15).

### 3. Steam Audio
- Pro: true simulation, head-related panning.
- Con: meshes, C++, a cost for each edit.

### 4. Bevy's
- Pro: nothing to add.
- Con: neither echo, filter nor sends.

## Open points and references

- Head-related panning (front from back) is not there: to look at again if the owner misses it.
- Files, fields and the whole list: `docs/specs/sounds.md`.
- Sound Physics Remastered (GPL-3.0) and AmbientSounds (LGPL-3.0), read on 2026-12-26 for how they work; nothing copied.
