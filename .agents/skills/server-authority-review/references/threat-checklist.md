# Checklist per domain

Indicative values, to be set in the server configuration and documented: reach, speeds, rates. They come from common practice (survey of 2026-12-07) and are not standards.

## Contents

1. Movement
2. Block editing
3. Inventory and items
4. Trading, commerce, mail
5. Combat
6. Chat and free text
7. Connection, authentication, session
8. Chunk streaming and AOI

## 1. Movement

- Recommended mode (ADR 0002): the client sends inputs, the server simulates. If a client position is accepted (degraded mode), it is checked.
- Displacement per tick ≤ `max_speed × dt × (1 + tolerance)`. Tolerance for lag, not for speed.
- Collision: the trajectory does not pass through a solid voxel (sweep, not just the end point).
- Flight and gravity: airtime bounded unless the player has a flight ability. Falling applied server-side.
- Violation: correction (snap-back to the last valid position), counter. Sanction only on repetition.
- Legitimate teleportation (portal, respawn): only the server initiates it, and it resets the verification references.

## 2. Block editing

- Reach from the **server** eye ≤ its body's `reach` (ADR 0055; 5 blocks for the engine's) + `REACH_SLACK` (1 block).
- Line of sight: not checked today, a documented choice (`game_server/src/edit.rs`); a new action that needs it casts the ray on the server.
- Block is breakable, `EDIT_COOLDOWN_TICKS` elapsed; once items exist, tool present in the given slot and break duration elapsed **as measured by the server** since the start of the action.
- Zone permission (claims, safe zone, building ownership).
- Placing: the block exists in the inventory and is consumed in the same operation. No placing inside an entity (player, mob).
- Rate: token bucket (for example 10 edits per second in bursts, 5 per second sustained).
- The message carries its `seq` and `tick`, and `Interact` the state it expects. On mismatch the server refuses and its `EditAck` gives the real cell.

## 3. Inventory and items

- Slot indices within bounds, quantities > 0 and ≤ stack size.
- Items are identified by a server `ItemId`, never created from a client description.
- Pickup: the item on the ground exists, it is within reach, and it has not already been picked up (transaction: a single winner).
- Crafting: known recipe, ingredients present and consumed in the **same** transaction as the creation.

## 4. Trading, commerce, mail

- Two-phase trade with locking. Any change to the offer cancels the acceptances.
- Atomic execution: a single `BEGIN IMMEDIATE` transaction of the writer (SQLite: one writer, no row locks), checking and writing both sides, with an `item_events` audit.
- Idempotency key per trade: a replay executes nothing.
- A disconnection during the trade cancels it cleanly, with no intermediate state.
- Auction house and mail: same rules. Currency is an integer (cents), never a float.

## 5. Combat

- Target exists, is visible (AOI) and within the ability's range.
- Cooldowns and costs (mana, stamina) checked and deducted server-side.
- Damage computed by the server. The client never proposes a value.
- Lag compensation: capped rewind (for example 200 ms) so as not to hit a player who is already in cover.

## 6. Chat and free text

- Length bounded at decode time, valid UTF-8, control characters filtered.
- Rate (for example 1 message per second, burst of 3) and anti-spam (repetitions).
- Text shown to others is escaped (UI). No interpretation of markup coming from a client.

## 7. Connection, authentication, session

- The login service checks credentials (argon2 hashing) and issues a short-lived signed token (netcode.io / connect token model).
- The game server only accepts a token that is valid, not expired and not reused. It then checks `PROTOCOL_VERSION`.
- Only one active session per account (the new connection is refused, INV-28).
- No gameplay message before the handshake is complete.
- Idle timeouts, cap on connections per IP.

## 8. Chunk streaming and AOI

- The client does not choose the chunks: the server pushes them based on the server position and the view distance (capped).
- No chunk request exists (INV-18): only `ChunkAck`, `SetViewDistance`, `SetFarView` and `TileAck`, each bounded.
- Byte budget per client and per tick. Distant chunks wait.
- Entities outside the AOI are not replicated, including invisible or stealthed players.
