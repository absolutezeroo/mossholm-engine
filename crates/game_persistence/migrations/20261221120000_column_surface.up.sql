-- The far view (ADR 0046, step L3): a chunk column's surface, stored only where an edit made
-- the top of some of its block columns differ from the generator's, so that the server builds
-- far tiles of edited land without loading its chunks. `key`: the chunk column (x then z,
-- each offset by 2^20 and 21 bits wide: game_persistence::ColumnKey). `surface`: the block
-- columns that differ, sorted by index, 6 bytes each, little endian: index u16 (x + 32 z
-- inside the chunk column, below 1024, strictly increasing), height i16 (the column's top
-- block), block u16 (its id). The row is deleted when every column is the generator's again.
-- Written in the tick's transaction with the edit that changed it.
CREATE TABLE column_surface (
    key     INTEGER PRIMARY KEY CHECK (key >= 0),
    surface BLOB NOT NULL
        CHECK (length(surface) BETWEEN 6 AND 6144 AND length(surface) % 6 = 0)
) STRICT;
