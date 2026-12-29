---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-28)
date: 2026-12-28
decision-makers: the owner
consulted: none
---

# ADR-0101: Who is struck is found by the server, in what the attacker saw

## Context and problem statement

Weapons (step C6 of `docs/specs/item-components.md`) are the first rule by which one body acts on another. Every client draws the
others in the past: its own player is ahead of the server (ADR 0070), the other players are drawn 100 ms behind the last state
received (ADR 0003), creatures as they were when the last message left (ADR 0096). A blow judged where bodies are now misses what was
under the crosshair. Who says who was struck, where were they, and when does the blow land?

## Decision drivers

- The client says what it does, never what comes of it (INV-01), and gains as little as may be by lying (INV-02).
- What one aims at on an ordinary link is what one strikes.
- Players and creatures are struck, and later strike, by one function; projectiles (C7) find bodies with it too.
- The cost follows the blows and what moves, not who is connected (INV-30).
- What a weapon does is a pack's data; harm goes through its one place (ADR 0086).

## Considered options

1. **The client says when, and how late it saw the others; the server looks for who is struck, among bodies put back by a bounded time.**
2. The client names its target; the server checks that it is near enough.
3. The server looks for it among bodies where they are now.
4. The server puts bodies back by a time that it measures itself.

## Decision

Chosen: **1**.

> Summary: in the context of blows between bodies that each client sees late, facing a client that may lie, we choose a search by the
> server in a bounded past to strike what was aimed at, accepting that one may be struck just after reaching cover.

1. **The message** is `ClientIntent::Strike { tick, players_behind, creatures_behind }`: the tick it was pressed at, and how many ticks before it the
   others were drawn, one number for each since they are not equally late. No target, item, direction nor strength. It waits for its tick as an
   edit does, within the same bounds (ADR 0070).
2. **The blow lands `lands_s` after the press** (0.15 s by default, 0 for at once). The server then takes its own state of the attacker at that tick:
   where it is, where it looks, what is in its hand. Hand changed, dead or gone by then: lost. The time is in the item's file, not
   read from the clip as the spec had it: a clip is the look's, which the server does not have. The client plays the clip so that its
   `contact` falls then, as it does for mining.
3. **Bodies are put back** by the number told, at most `strike_rewind_ms` (`server.ron`, 250 by default, 0 to 500). Never past a teleport, a
   return to life or a change of body. The world is not put back: a wall built since stops the blow. Only places are: whether one is alive, spared by
   its mode or where nothing harms is asked as the blow lands.
4. **Who**: the bodies whose box is within `reach` of the eyes and within `arc` of the view, with no block between that a body would not
   pass; first the one the view's line meets, then the nearest; `most` of them (1). A pure function of `game_sim`, in integers.
5. **The break button** strikes if that function finds a body nearer than the block aimed at, or if no block is aimed at; else it mines. The client
   asks the same function, so `reach`, `chain_s`, and the `arc`, `every_s` and `lands_s` of each blow are in the content snapshot; harm, push and `most` stay the server's.
   With `arc: 0` only the line counts: so for the bare hand and the tools, which mine beside a body without striking it.
6. **Its pace** is the server's: a blow lands `every_s` after the last at the soonest. One pressed too early waits, one at most, and the button held
   down strikes again at that pace: clicking fast is neither rewarded nor punished. No weaker blow for a hurried press, and no time during which one
   just struck cannot be: each attacker has their own pace.
   **A weapon is a chain of blows** (`blows`, 1 to 8), each with its own arc, pace, harm and push. The next one follows if it is pressed within `chain_s` of the
   last, else the first comes again. One blow is a weapon without a chain.
7. **Those of one tick are all found, then all done**: two may kill each other. Harm, wear (`costs.strike`, once a blow that met someone) and the death of a
   creature with what it gives are in the tick's batch; if it is refused, nothing happens.
8. **`push`** is added to the speed of the body struck, away from the attacker and a little up, bounded, less by what resists. Its own client learns it as
   it learns any correction, eased in (ADR 0070). It is not predicted.
9. **Seen**: the attacker's client swings at once and shows no harm before the server's word. The others see the swing by a count in
   `PlayerAction`, and who is struck by `PlayerHurt`.
10. **A creature is struck as a player is**: its kind's gauges, those of a kind of harm that takes from none of them doing nothing. What it does of it (flee, face the
    attacker) is its file's, by who harmed it last. A creature that strikes, step V6 of `creatures.md`, calls the same function, put back by nothing.
11. **Who may**: `players_harm_players` in `world.ron`, off by default; a mode's rule `strikes`, on by default. The bare hand is a file of the game's pack
    (`hand.ron`); without one it strikes nobody.

### Consequences

- Positive: a modified client chooses a moment within 250 ms, never a target through a wall, a farther reach nor a faster pace. Aim done by a
  program is not prevented.
- Negative: one struck may already be behind a corner on its own screen: 1.4 blocks at a run, at the most.
- Negative: 250 ms is about 100 ms of round trip, once the drawing's 100 ms and the client's lead are counted. Past that one has to aim ahead. More would be
  paid by those struck.
- What changes: a protocol version and one of the content hash; the places of the last ticks kept for players and for the creatures that move; new
  fields `strike` and `recover` of what a status does to hands; scripts' `harms.on_dealt` says by whom and with what.

### Confirmation

- A client under 0, 50 and 100 ms each way, with loss, strikes a target that runs across, as often as without delay (test); past the bound, never beyond it.
- Property: whatever the message says, no body is struck beyond `reach`, out of `arc`, behind a block, or put back past the bound.
- A test for each row of the cases of C6, and the `server-authority-review` list.
- 100 bots that strike in a crowd: measured before it is called done. In question if keeping places costs more than 0.2 ms of a tick.

## Pros and cons of the options

### 2. The client names its target
- Pro: always what the player saw; no past to keep. Con: strikes behind its back, through any gap the checks leave; every check becomes a tolerance.

### 3. Where they are now
- Pro: the simplest, and fair to who is struck. Con: on 50 ms each way a runner is about a block and a half from where it is drawn.

### 4. A time the server measures
- Pro: nothing told to lie about. Con: it does not know the drawing's delay, a setting of the client, and a round trip can be made longer by the client
  anyway. The bound protects as much in both cases.

### Amendment (2026-12-29, pending the owner's approval)

`players_harm_players` is kept in the world's database (`world_meta`), not in `world.ron`: that file is written once, when the world is made, and an operator
may change this one any day. Off in a new world; `/pvp on` and `/pvp off` change it (right `mossholm.pvp`, an admin's, no cheat), in the tick's
batch. What a blow takes from a player is saved with that player's gauges at their own time, as after any harm, not in the tick's batch (point 7): a crash
soon after a fight gives it back, and nothing else. The clients are told of the rule (`WorldToClient::PlayersHarmPlayers`), since where players harm nobody the break button mines through one.

### Amendment (2026-12-29, the owner's choice): both sides of a border

Between players, the attacker's place counts as the target's does (point 3): a blow from an area that keeps the other out, or from a place where nothing harms, does nothing. Before, one could
strike passers-by from the door of a protected house and not be struck back. Creatures are struck from there as before.

## Open points and references

- The owner accepted this on 2026-12-28, with a blow that waits rather than a weaker one, and `players_harm_players` that an operator may change afterwards.
- The direction the owner gave: not the fighting that Minecraft's 1.9 left, nor its rework never finished; rather Hytale's or Veloren's. Taken from here on: chains of
  blows and the button held down (the rework's tests had a hold too). To come, each as data over what exists: a guard (`drawn` and a status that resists, C7), blows and guards that cost a gauge
  (stamina), a held blow that charges (C7), stagger by a status. Read of these games: summaries of searches on community pages, not the games themselves.
- Order of work: striking and creatures first (what one can play alone), then push, then between players.
- Read on 2026-12-28: Unity Netcode 1.8, "Server-side rewind" (https://docs.unity3d.com/Packages/com.unity.netcode@1.8/manual/server-rewind.html), which advises 250 to 500 ms of
  history; Minecraft's damage (https://minecraft.wiki/w/Damage), in part, by a summary. Valve's two pages on lag compensation refused to be read.
