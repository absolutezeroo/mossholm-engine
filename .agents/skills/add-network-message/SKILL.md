---
name: add-network-message
description: Use whenever a task adds or changes a packet, message, RPC, network event, the handshake or a serialized field, or touches crates/game_protocol. Covers ClientIntent/WorldToClient, channel choice, bounds, PROTOCOL_VERSION bump and changelog, game_net registration, server validation, golden and fuzz tests.
---

# Add or modify a network message

A message crosses four crates: `game_protocol` (type and format), `game_net` (registration), `game_server` (validation + effect), `game_client` (sending or display). Follow the steps in order. The code templates are in `references/code-templates.md`.

## 0. Before coding: qualify the message

Answer these questions in writing (in the commit message):

| Question | Consequence |
|---|---|
| Direction: client to server, or server to client? | Client to server = **hostile input**, step 4 is mandatory with the `server-authority-review` skill. |
| Intent or state? | The client **never** sends a resulting state ("I picked up the item"), only an intent ("I want to pick up item 42"). |
| Frequency? | Every tick → unreliable channel, minimal size, quantization. Rare → reliable ordered. |
| Loss acceptable? | Inputs: yes, they are made redundant. Inventory, chat: no → reliable ordered. Chunks, unloads, `BlockChanged` and `EditAck` → `World` channel, reliable ordered (ADR 0003 amended, ADR 0014). |
| Maximum encoded size? | Under 1200 bytes (fragmentation threshold). Otherwise, revisit the design, or go through the chunk channel. |
| New channel or reliability change? | It needs an ADR (skill `write-adr`). |

## 1. Define the type in `game_protocol`

1. Add the variant **at the end** of the root enum (`ClientIntent`, `WorldToClient`, `PreGameToServer`, `PreGameToClient` or `FarToClient`), or create a dedicated struct referenced by a new final variant.
   - postcard encodes the variant **index** and the field **order**: inserting in the middle or reordering silently corrupts exchanges between versions.
2. Field types:
   - identifiers: our newtypes (`PlayerId`, `BlockPos`, `BlockId`, `ChunkPos`), never `Entity` or `usize`;
   - positions and angles: quantized types (`SubBlockPos`, `BlockPos`, `u16` yaw), no raw `f32`;
   - strings and lists: bounded types (`BoundedText<MAX>`, `BoundedList<T, MAX>`, `command.rs`) whose deserialization **rejects** an overflow;
   - unavoidable floats: reject NaN and ±inf on decode;
   - no `HashMap` (non-reproducible bytes).
3. No `#[non_exhaustive]` on the root enum, and no `_ =>` arm in the handlers' `match`: adding a variant must break compilation everywhere it needs to be handled.
4. Document the variant: direction, channel, expected frequency, what the server checks.

## 2. Version

1. Bump `PROTOCOL_VERSION` (`crates/game_protocol/src/lib.rs`).
2. Add an entry at the top of `crates/game_protocol/PROTOCOL_CHANGELOG.md`: `## vN — YYYY-MM-DD`, list of on-the-wire changes, ADR if any.
3. Even a "compatible" addition needs a bump: postcard has no schema evolution, and `#[serde(default)]` does not help.

## 3. Register in `game_net`

- Register the message and its channel in the shared protocol plugin (`ProtocolPlugin`).
- The docs.rs documentation for lightyear 0.31 is not generated: copy the calls of `game_net/src/protocol.rs` (`add_channel`, `register_message::<M>().add_direction(..)`), appended last so that no id moves; anything else, read in the sources. **Do not invent the API.**
- Registration must be **identical** on the client and server sides. That is why it lives in `game_net`, shared by both.

## 4. Server handler (client to server)

In `game_server`, a system reads the messages received during the tick and, for each one:

1. **Session**: the actor is derived from the connection, never from a message field.
2. **Rate**: token bucket per connection and per message type. Beyond it: reject, counter, then throttle or cut the link off (lightyear 0.31.0 cannot disconnect one client safely, #1812).
3. **Business validation**: ownership, reach and line of sight, cooldown in server ticks, state (dead, trading...), existence of targets.
4. **Effect**: modify the state through the normal path (`Commands`, `game_sim` events). If an item or currency changes owner: go through `game_persistence` in a transaction (skill `persistence-change`).
5. **Rejection**: typed error (`EditRejection::OutOfReach`...), counter, `debug` log. No `warn` on every packet (log DoS). No panic.
6. Optional reply to the client: an explicit refusal if the UI needs it (to cancel a prediction).

Then run the `server-authority-review` skill checklist on this handler.

## 5. Client side

- Sending: from input or UI, never in an unbounded loop.
- Receiving (server to client): treat the message as **data** (the server is trusted, but a bug must not crash the client: `Result`, no `unwrap`).
- If the action is predicted locally (breaking a block), plan for cancellation if the server refuses.

## 6. Tests (mandatory)

In `crates/game_protocol/tests/`:

1. **Proptest round trip**: `decode(encode(m)) == m` for every generated value of the variant.
2. **Byte golden** (insta): encoding of a fixed, representative value, snapshot in `tests/snapshots/`. If this snapshot changes, the format has changed: `cargo xtask protocol-check` then requires the bump.
3. **Maximum size**: the largest possible value encodes in under 1200 bytes (or the channel limit).
4. **Rejection**: length beyond the bound, NaN, unknown variant index, truncated input. Decoding returns an error, without panicking.

In `game_server`: one test per rejection rule of the handler (out of reach, not the owner, too fast...) and one test of the nominal case, on a headless App.

In `game_bots`: `tests/coverage.rs` does not compile until a new `ClientIntent` (or `Edit`) has its line. Give it a behaviour that sends it (`crates/game_bots/AGENTS.md`, "To add a behaviour": one file, one line in the list), so that a load test measures its cost, or an entry in `EXCUSED` with the reason. An entry that is no longer true fails.

Damaged messages: `game_protocol`'s `tests/damaged_messages.rs` changes, cuts and lengthens every message of the golden files and reads it with every decoder. A new variant is covered by its golden line; a new root enum is one more line in `read_as_everything` (and its golden file in `GOLDEN_FILES`). After a change of a decoder, a long run:
```sh
cargo xtask long-tests damaged
```

## 7. Verification

```sh
cargo check -p game_protocol && cargo check -p game_net
cargo nextest run -p game_protocol -p game_server
cargo insta test --check -p game_protocol     # snapshot changed: flag it for human review
cargo xtask protocol-check --pin              # after the bump and the goldens: pins them to the version
cargo xtask protocol-check origin/mossholm/foundation
cargo clippy --workspace --all-targets --locked -- -D warnings
```

## Common pitfalls

- Variant inserted in the middle, field reordered: no compile-time test sees it. Only the golden detects it.
- Component replicated or predicted by lightyear (`SimPos`, `SimVel`, `MoveState`...) or registration order in `game_net/src/protocol.rs`: these are also wire formats, covered by the goldens in `crates/game_net/tests/wire_format.rs`. An added field or a moved registration changes these snapshots and requires bumping `PROTOCOL_VERSION` (checked by `cargo xtask protocol-check`).
- Unbounded `Vec<T>`/`String`: a client sends 100 MB and the server allocates. Always bound **at decode time**.
- `usize`/`isize`: platform-dependent size, forbidden.
- `f32` positions sent as is: bandwidth and cheating (NaN, teleportation). Quantize and validate.
- The client sends the player identifier in the message: the server must ignore it and use the session.
- A message that triggers work proportional to a client value ("send me the chunks within a radius of r"): bound r on the server side.
- Forgetting registration on one side (client or server): the error only shows up at runtime. The client + server integration test detects it.
- Accepting a changed insta snapshot without flagging it: it is a change to the network contract.
