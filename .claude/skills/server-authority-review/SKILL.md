---
name: server-authority-review
description: Covers an anti-cheat and security review checklist for every client input path of the MMO server. It covers the session, message bounds and validation, rate limiting (token bucket), reach and line of sight, server-side cooldowns, state machines, replay and idempotence, unbounded work (DoS), panics, information leaks through replication, and economic operations. It produces a report of findings ranked by severity and the rejection tests to write. Use before finishing any change that adds or modifies a client message handler, a player intent, movement validation, block editing, inventory, trading, chat or authentication, or when asked for a security or anti-cheat audit.
---

# Server authority review

Principle: **a modified client can send any byte, at any rate, in any order.** The server trusts only its own state. The detailed categories (movement, blocks, inventory, chat, combat, trading) are in `references/threat-checklist.md`.

With Claude Code, the `reviewer` subagent (`.claude/agents/reviewer.md`) applies this checklist read-only, with fresh eyes: use it in addition to your own pass.

## 1. Inventory the input paths

1. List the `ClientMessage` variants that were added or modified (`git diff` on `crates/game_protocol`).
2. For each one, find the handler in `game_server` and follow the flow: decoding, then validation, then effect on state, then persistence if any, then replication to the other clients.
3. Also list the indirect inputs: components **replicated from the client to the server** (there should be none), inputs, handshake, reconnection.

## 2. Checklist per path (each item: OK, KO or not applicable)

**A. Decoding and bounds**
- [ ] Packet size capped before deserialization.
- [ ] Strings and lists bounded at decode time (`BoundedString`, `BoundedVec`).
- [ ] Floats: NaN and ±inf rejected. Out-of-range values (angle, slot index, quantity ≤ 0) rejected.
- [ ] No `unwrap`, `expect`, `panic!` or `[i]` indexing on received data.

**B. Identity and authorization**
- [ ] The actor is derived from the **connection or session**, never from a message field.
- [ ] Ownership checked (the item, entity or slot really belongs to the actor).
- [ ] Zone or claim permission (protected building, safe zone).

**C. Physical and temporal plausibility**
- [ ] Reach: distance between the actor's **server** position and the target ≤ maximum (explicit and documented lag margin).
- [ ] Line of sight where relevant (no actions through walls).
- [ ] Cooldowns and durations measured in server ticks. A duration announced by the client is ignored.
- [ ] Movement: displacement per tick ≤ max speed × dt + tolerance, no passing through solid voxels, gravity respected.

**D. State machine**
- [ ] Is the action allowed in the current state (dead, sitting, trading, loading, teleporting)?
- [ ] Order: a message received "too early" (before the handshake, after logical disconnection) is rejected.

**E. Rate, replay, idempotence**
- [ ] Token bucket per connection **and** per message type. Thresholds documented.
- [ ] A replayed message (same sequence number, same idempotency key) does not produce the effect twice.
- [ ] Rejection: counter and `debug` log; disconnection after a threshold; no `warn` on every packet.

**F. Bounded work (anti-DoS)**
- [ ] No client value drives a loop, an allocation or a DB query without a cap (chunk radius, number of elements, pagination).
- [ ] Per-client queues bounded: on overflow, drop or disconnect; memory does not grow.
- [ ] No client action triggers blocking work in the tick (DB, disk).

**G. Economy and persistence**
- [ ] Every item or currency transfer fits in **one** transaction (`persistence-change` skill).
- [ ] No "removed from A but not yet added to B" window that is observable or exploitable through a disconnection.

**H. Information leaks**
- [ ] Replicated components contain nothing private (someone else's inventory, position of an invisible player, unrevealed loot).
- [ ] Visibility (AOI) filters out entities that are out of range. No wallhack possible by simply reading the traffic.
- [ ] Error messages sent back to the client do not reveal internal information.

**I. Logs and secrets**
- [ ] No password, token or personal data in logs. IP only at `debug` level, or hashed.

## 3. Tests to require

For each validation rule, **one rejection test** on a headless server App: a hand-built message sent to the handler, then an assertion that the state is unchanged and that the rejection counter went up. Plus one test of the nominal case. Typical cases:

- out of reach; not the owner; cooldown not elapsed; forbidden state;
- rate exceeded (N+1 messages in the window);
- replay of the same message;
- extreme values (NaN, i32::MIN, max length + 1).

Decoder fuzzing: see the `add-network-message` skill.

## 4. Report format

```markdown
| Severity | Location | Problem | Exploit scenario | Fix |
|---|---|---|---|---|
| blocker | game_server/src/actions/break_block.rs:42 | reach not checked | a client breaks blocks 200 m away | compare to MAX_REACH from the server position |
```

Severities:
- **blocker**: easy cheat, dupe, crash or DoS;
- **major**: exploitable under conditions;
- **minor**: defense in depth.

Then the list of items checked with no problem. Do not make up a finding if there is none.

## Pitfalls

- Validating on the client "for UX" and forgetting the server side: client validation is only a convenience.
- Using the position announced by the client to check reach: the server position is what counts.
- Auto-banning on the first movement anomaly: lag produces false positives. Correct (snap-back), count and log, then sanction on repetition.
- Thinking a "rare" message does not need a rate limit: that is exactly the one that gets spammed.
