-- Cells of two parts (step M5, ADR 0036 amendment of 2026-12-18): a cell may hold two slab
-- halves of different materials, the second part kept in a second layer per chunk.
-- A checkpoint stores that layer beside its blocks (NULL when the chunk holds no mixed
-- cell), with its own codec (game_persistence::ChunkCodec, 0 raw or 1 zstd: a uniform layer
-- is raw, any other the wire's zstd bytes) and the row's `format`. After `data`: a row read
-- whole reads it anyway, and the metadata columns stay before both blobs.
ALTER TABLE chunk ADD COLUMN parts_codec INTEGER CHECK (parts_codec IN (0, 1));
ALTER TABLE chunk ADD COLUMN parts BLOB
    CHECK ((parts IS NULL) = (parts_codec IS NULL)
           AND (parts IS NULL OR length(parts) BETWEEN 1 AND 65825));
-- A journal row's second part: the BlockId in the cell's second layer once the edit is
-- applied (0 = air: a single block, which every row written before this migration is).
ALTER TABLE chunk_edits ADD COLUMN second INTEGER NOT NULL DEFAULT 0
    CHECK (second BETWEEN 0 AND 65535);
