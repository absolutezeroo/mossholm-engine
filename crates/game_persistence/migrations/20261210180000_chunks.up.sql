-- Chunks (reports/Chunk persistence S4b.md, step S4b-1; ADR 0006 and ADR 0024 amendments of
-- 2026-12-10): every explored chunk's bytes at one revision (a checkpoint), and the journal
-- of the block edits made since, written in the tick's transaction. Loading a chunk = its
-- checkpoint, then its journal rows in seq order. A checkpoint deletes its chunk's journal
-- rows in the same transaction.

-- One row per saved chunk. A rowid table: a row of up to 4,061 bytes stays whole in its
-- 4 KiB leaf page (a WITHOUT ROWID table would spill past ~1,002 bytes). The small columns
-- come before the blob, so reading them never touches a large chunk's overflow pages.
CREATE TABLE chunk (
    -- game_persistence::ChunkKey: the ChunkPos packed offset-binary, never negative.
    key      INTEGER PRIMARY KEY CHECK (key >= 0),
    -- game_voxel::CHUNK_FORMAT_VERSION of the encoding inside data.
    format   INTEGER NOT NULL CHECK (format BETWEEN 0 AND 255),
    -- game_persistence::ChunkCodec: 0 raw encode() bytes, 1 zstd (the wire's bytes),
    -- 2 reserved for zstd with a trained dictionary.
    codec    INTEGER NOT NULL CHECK (codec IN (0, 1, 2)),
    -- The dictionary of codec 2 (a future table); NULL for every other codec.
    dict_id  INTEGER CHECK ((dict_id IS NOT NULL) = (codec = 2)),
    -- The chunk's ChunkRevision (a wrapping u32) at this checkpoint.
    revision INTEGER NOT NULL CHECK (revision BETWEEN 0 AND 4294967295),
    -- At most game_voxel::MAX_COMPRESSED_CHUNK_LEN bytes.
    data     BLOB NOT NULL CHECK (length(data) BETWEEN 1 AND 65825)
) STRICT;

-- The block edits since a chunk's checkpoint, in the order the server applied them. Small
-- rows with a two-column key: a WITHOUT ROWID table, so a chunk's edits are one contiguous
-- range, read in order and deleted at once by its next checkpoint. No foreign key to chunk:
-- the rows of a chunk and its first checkpoint commit in the same transaction (in that
-- order or the other), and edits without a checkpoint are corruption the loader reports.
CREATE TABLE chunk_edits (
    chunk    INTEGER NOT NULL CHECK (chunk >= 0),
    -- Global order of the journal, numbered by the writer from max(seq) + 1 at open.
    seq      INTEGER NOT NULL CHECK (seq >= 1),
    -- The ChunkRevision this edit produced.
    revision INTEGER NOT NULL CHECK (revision BETWEEN 0 AND 4294967295),
    -- game_voxel::LocalPos index in the chunk (x + z*32 + y*1024).
    local    INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    -- The BlockId placed (0 = air: a block broken).
    block    INTEGER NOT NULL CHECK (block BETWEEN 0 AND 65535),
    PRIMARY KEY (chunk, seq)
) STRICT, WITHOUT ROWID;
