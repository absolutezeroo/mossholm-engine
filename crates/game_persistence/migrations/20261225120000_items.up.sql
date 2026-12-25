-- Items (ADR 0024, step I2). A stack of items is in one slot of one owner; everything that
-- happens to it is appended to item_events. Written in the tick's transaction with the world it
-- came from (INV-23, INV-24), read with its owner.

CREATE TABLE item (
    -- game_protocol::ItemId, from a block reserved in id_blocks: never reused (INV-25).
    item_id    INTEGER PRIMARY KEY CHECK (item_id >= 1),
    -- The item type's name, never its number (INV-16): a type whose pack is gone keeps its rows.
    type_name  TEXT    NOT NULL CHECK (length(type_name) BETWEEN 1 AND 96),
    quantity   INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 65535),
    -- Who holds it: 0 a player (owner_id is player.id). A new kind comes with a migration, so
    -- that an older build refuses the world.
    owner_kind INTEGER NOT NULL CHECK (owner_kind BETWEEN 0 AND 255),
    owner_id   INTEGER NOT NULL CHECK (owner_id >= 1),
    -- -1 is where one of two swapped stacks waits inside its transaction: no committed row is
    -- there.
    slot       INTEGER NOT NULL CHECK (slot BETWEEN -1 AND 65535),
    UNIQUE (owner_kind, owner_id, slot)
) STRICT;

-- The ledger: one row per stack an operation touched, never updated nor deleted. The deltas of a
-- stack add up to what it holds.
CREATE TABLE item_events (
    event_id   INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Unix milliseconds (UTC), bound by the writer.
    at_ms      INTEGER NOT NULL CHECK (at_ms >= 0),
    -- ItemOp's kinds, numbered as item/batch.rs gives them: append only.
    op         INTEGER NOT NULL CHECK (op >= 0),
    item_id    INTEGER NOT NULL CHECK (item_id >= 1),
    -- What the operation added to the stack (negative: took), and what it holds after (0: gone).
    delta      INTEGER NOT NULL,
    quantity   INTEGER NOT NULL CHECK (quantity >= 0),
    -- Where the stack is after it (where it was, for one that is gone).
    owner_kind INTEGER NOT NULL,
    owner_id   INTEGER NOT NULL,
    slot       INTEGER NOT NULL,
    -- The item type, on the rows that make a stack.
    type_name  TEXT
) STRICT;
CREATE INDEX item_events_by_item ON item_events (item_id);

-- Ids the server may give without asking again: a block is reserved by a committed transaction
-- before any of its ids is used, so that a crash burns ids and never gives one twice.
CREATE TABLE id_blocks (
    name TEXT    PRIMARY KEY NOT NULL,
    -- The first id not reserved yet.
    next INTEGER NOT NULL CHECK (next >= 1)
) STRICT, WITHOUT ROWID;

INSERT INTO id_blocks (name, next) VALUES ('item', 1);
