# Code templates: network messages

Sketches shaped like the real code, which each section names: copy that code rather than this page.

## Contents

1. Message variant and bounded fields
2. Tests: round trip, golden, size, rejection
3. Damaged messages
4. Server side

## 1. Message variant and bounded fields

`crates/game_protocol/src/edit.rs` (`ClientIntent`), `world.rs` (`WorldToClient`), `far.rs`, `pre_game.rs`.

```rust
// ADD VARIANTS AT THE END ONLY (postcard encodes the index).
pub enum ClientIntent {
    EditRequest { seq: u32, tick: u32, edit: Edit }, // index 0: never move
    // … the others up to the last one, then yours (bump PROTOCOL_VERSION):
    /// Intent: … Channel, expected frequency, what the server checks.
    MyIntent { block: BlockPos },
}
```

There is no decoder of ours to extend: lightyear decodes the registered types with postcard, so **each field bounds itself** in its `Deserialize`. Texts and lists are `BoundedText<MAX>` and `BoundedList<T, MAX>` (`src/command.rs`), checked before anything is copied; never a bare `String` or `Vec<T>`. A type of its own with a bound follows `EncodedChunk` (`src/world.rs`).

## 2. Tests

`crates/game_protocol/tests/edit_messages.rs`, with `encode` and `hex` of `tests/support/wire.rs`.

```rust
#[test]
fn my_intent_roundtrip(block in block_pos()) { // inside the file's `proptest!`
    let msg = ClientIntent::MyIntent { block };
    prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&encode(&msg)).unwrap(), msg);
}
```

- **Golden**: one more line in `golden_wire_format`. If an existing line changes, the wire format has changed: bump `PROTOCOL_VERSION`.
- **Size**: the largest value in `largest_messages_hit_the_max_size`.
- **Rejection**: `invalid_bytes_are_rejected` and `truncated_messages_are_errors_not_panics`.

## 3. Damaged messages

A new variant needs nothing: its golden line is damaged with the others. A new root enum gets its line in `read_as_everything` (`crates/game_protocol/tests/damaged_messages.rs`), with the most bytes it may take:

```rust
accepted(postcard::from_bytes::<NewRoot>(bytes).ok(), MAX_CLIENT_MESSAGE)?,
```

## 4. Server side

One system reads `ClientIntent`, `intents::read_intents` (`crates/game_server/src/intents.rs`): a new variant is an arm of its `match`, never a second reader. The arm bounds and records; it does no work that grows with what the client sent.

```rust
ClientIntent::MyIntent { block } => {
    if my_requests >= MAX_PER_FRAME {
        limiter.dropped = limiter.dropped.saturating_add(1);
        continue;
    }
    my_requests += 1;
    // … recorded on the link (whose session names the player, never the message),
    // for a system of a later stage.
}
```

The check is a pure function returning a typed rejection, as `edit::check_and_apply` does (`crates/game_server/src/edit/check.rs`, `EditRejection`): rate, session, rights, reach (`within_reach(editor.eyes(), block, editor.body.reach + REACH_SLACK)`, from the server's position), state, then the rule shared through `game_sim`. A link without a player is read by `read_intents_without_player`, which drops and counts what it does not keep: an arm there only if the message matters before the player exists.
