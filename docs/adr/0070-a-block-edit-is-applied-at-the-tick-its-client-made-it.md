---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-23
decision-makers: the owner (findings A05, A23 and A24 of the audit of 2026-12-22, left to the author)
consulted: lightyear 0.31.0's sources (`lightyear_prediction`'s `correction.rs`, `lightyear_sync`)
---

# ADR-0070: A block edit is applied at the tick its client made it

## Context and problem statement

The client simulates a few ticks ahead of the server, even in single player, so that its inputs arrive before the tick they are for. Movement inputs carry their tick; block edits (ADR 0014) did not: the server applied an edit on arrival, with its own player still where the client's was a few ticks before. A block placed under a jump was refused (the server's player still stood in the cell), and the ground dug underfoot went too early, so the client's fall was corrected. The cooldown between two edits, measured by the client between its clicks and by the server between their arrivals, refused rightly spaced clicks when the first came late. And a correction, whatever its cause, showed as a jump. How do both sides judge an edit in the same state?

## Decision drivers

- Same inputs, same ticks, same result (INV-05): the edit is part of what the prediction depends on.
- The tick is the client's word: it may not buy reach, speed or memory (INV-01, INV-02).
- An edit is still answered in the order it was sent: the client reads an ack as the end of every edit before it.
- The simulated position stays exact and fixed-point (ADR 0007): smoothing is drawing.

## Considered options

1. **The request carries the client's tick; the server holds it until it has simulated that tick.**
2. The edit travels in the movement input of its tick.
3. The server judges each edit against the player's position at that tick, kept in a history (lag compensation).
4. Leave the ticks, and widen the server's tolerances.

## Decision

Chosen option: **1**.

- **The message.** `EditRequest { seq, tick, edit }`, `tick` being the last tick the client had simulated when it applied the edit itself, between two ticks (protocol v16).
- **The wait.** `HeldEdits`, on the link, keeps the requests in arrival order. The edit systems run after each tick the server simulates, those of a late server that simulates several in one update included, and apply each request whose tick has been simulated: between the same two ticks as the client did. A late request is applied at once. So is one naming a tick more than `MAX_EDIT_LEAD_TICKS` (one second) ahead, which no client is. A link holds at most `MAX_HELD_EDITS` (10); one more is dropped and counted, as those past the per-frame cap. A request never passes one sent before it. The client's clock may jump back (lightyear's `LocalTimelineShift`, when it ran too far ahead): a request naming an earlier tick than one sent before it proves it, and those before it wait no more. The client moves its own cooldown with its clock.
- **The cooldown** is measured between the ticks the edits were made at. That tick is never after the server's, nor before the last accepted edit's, and at most `MAX_EDIT_LATENESS_TICKS` (half a second) old. A client that lies about its ticks gains three edits together after a pause, never a faster rate: the token bucket, in server ticks, stays what bounds it.
- **Everything else is judged as before**, against the server's state when the edit is applied: rights, reach, world, caps, bodies.
- **Corrections are eased in.** The simulation is right at once; the drawn player catches up from where it was drawn, exponentially (`orbit_camera.correction_smoothing_rate`), for a correction up to `correction_smoothing_max` blocks; a longer one is a teleport, shown as it is. The aim's reach reads the real position, and the eye's smoothing over steps does not see the offset. lightyear's own visual correction is not used: it blends the component itself, as a float.

### Consequences

- Positive: a player may build under a jump and dig under its feet without being refused or moved back; tests compare both sides' positions tick by tick.
- Positive: two clicks spaced by the cooldown are accepted however their packets arrive.
- Negative: the other players see an edit when its tick comes on the server, a few ticks later than on arrival. The client that made it shows it at once, as before.
- Negative: a frozen world (agents, step F2) applies an edit only when time moves on.
- Unchanged: a rollback replays its ticks against the world as it is now, edits made since included, and an edit of somebody else reaches a client after the ticks it is already ahead by. Both may still cause a correction, now eased in.

## Rejected options

- **2** would make the movement input, sent five times over an unreliable channel at every tick, carry rare and larger data, and would lose the ordered acks of ADR 0014.
- **3** keeps a history of positions for each player and judges a placement against bodies that have moved since: a block could appear inside another player. The wait needs no history, since the client is ahead.
- **4** does not make the two simulations equal, and every tolerance is a gift to a modified client.

## Confirmation

- `game_client` `net/tests/moving_edits.rs`: `a_block_placed_under_a_jump_is_accepted_and_carries_the_player`, `digging_under_ones_feet_moves_nobody_back` (both fail when a request is applied on arrival), the same jump over a slow link, and `an_edit_is_applied_between_two_ticks_of_one_update` (a late server).
- `game_server` `edit/held.rs` (order, late, absurd and wrapped ticks, a clock that jumps back, a full queue) and `edit/tests/limiter.rs`: `edits_rightly_spaced_are_accepted_however_close_they_arrive`, `a_false_tick_never_shortens_the_cooldown`, `backdated_edits_are_a_short_burst_never_a_faster_rate`.
- `game_client` `player/correction.rs`: never a jump, over within a second, teleports as they are, and the whole of it in an app (`the_drawn_player_walks_on_through_a_correction`); `player/aim.rs`: `a_correction_eased_in_changes_nothing_to_the_reach`; `player/control.rs`: `the_edit_cooldown_follows_the_clocks_jump`.
