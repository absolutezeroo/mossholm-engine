-- The open sky (ADR 0042, amendment of the open sky, step L5): a chunk's sky columns (32 x 32
-- bits, "this column holds a cell the sky cannot fall through"), stored only for chunks whose
-- columns an edit changed from those they were generated with, so that the server knows them
-- while the chunk is not loaded. `columns`: the columns now; `generated`: those it had when
-- generated (the row is deleted when `columns` comes back to them). Each: 32 rows of a
-- little-endian u32, row z, bit x. Written in the tick's transaction with the edit that
-- changed it.
CREATE TABLE chunk_sky (
    -- game_persistence::ChunkKey, as chunk.key.
    key       INTEGER PRIMARY KEY CHECK (key >= 0),
    columns   BLOB NOT NULL CHECK (length(columns) = 128),
    generated BLOB NOT NULL CHECK (length(generated) = 128)
) STRICT;
