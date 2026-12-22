-- Fluids (ADR 0047, step W5): a chunk's fluids lie in a layer of their own, beside its blocks
-- and its second parts. A checkpoint stores that layer as it stores the second one: NULL when
-- no cell holds a fluid, with its own codec (game_persistence::ChunkCodec, 0 raw or 1 zstd)
-- and the row's `format`.
ALTER TABLE chunk ADD COLUMN fluids_codec INTEGER CHECK (fluids_codec IN (0, 1));
ALTER TABLE chunk ADD COLUMN fluids BLOB
    CHECK ((fluids IS NULL) = (fluids_codec IS NULL)
           AND (fluids IS NULL OR length(fluids) BETWEEN 1 AND 65825));
-- A journal row's fluid: the BlockId in the cell's fluid layer once the change is applied
-- (0 = none, which every row written before this migration has).
ALTER TABLE chunk_edits ADD COLUMN fluid INTEGER NOT NULL DEFAULT 0
    CHECK (fluid BETWEEN 0 AND 65535);
