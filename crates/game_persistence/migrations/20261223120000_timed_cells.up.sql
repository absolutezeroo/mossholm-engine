-- What time makes of blocks (ADR 0053, step K16). A block whose type changes as time passes keeps a
-- few numbers from which its stage is worked out at any time: nothing counts here. Times are in the
-- world's clock (world_meta 'world_clock', ADR 0052), in game ticks.

-- One row per cell with such a block, written in the tick's transaction when the block comes, when
-- something changes how fast it goes, and deleted when it is gone. Small rows with a two-column key:
-- a WITHOUT ROWID table, so a chunk's cells are one contiguous range. No foreign key to chunk: a
-- generated chunk's cells may be written before its first checkpoint, and rows of a chunk that is
-- never saved are written over when it is generated again.
CREATE TABLE timed_cell (
    -- game_persistence::ChunkKey, as chunk.key.
    chunk    INTEGER NOT NULL CHECK (chunk >= 0),
    -- game_voxel::LocalPos index in the chunk, as chunk_edits.local.
    local    INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    -- The world's clock when progress was what it is.
    anchor   INTEGER NOT NULL CHECK (anchor >= 0),
    -- In 1/1024 of a tick, since the process began.
    progress INTEGER NOT NULL CHECK (progress >= 0),
    -- The progress it makes a tick: 1024 when nothing slows it down, 0 while it waits.
    speed    INTEGER NOT NULL CHECK (speed BETWEEN 0 AND 65535),
    -- What its stages are drawn from: the 64 bits of an unsigned number.
    seed     INTEGER NOT NULL,
    PRIMARY KEY (chunk, local)
) STRICT, WITHOUT ROWID;

-- One row per chunk that has such cells and left the loaded world, deleted when it is loaded again:
-- the world's clock when it left. A chunk with cells and no row here was loaded when the world
-- stopped.
CREATE TABLE timed_chunk (
    chunk    INTEGER PRIMARY KEY CHECK (chunk >= 0),
    released INTEGER NOT NULL CHECK (released >= 0)
) STRICT;
