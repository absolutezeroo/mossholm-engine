-- Creatures are saved with the chunk each stands in (ADR 0096). An older build knows nothing of them, and
-- refuses the world.

-- One row a creature, whose number is never given to another, even once it is gone: AUTOINCREMENT keeps the
-- highest ever used. One that goes into another chunk is the same row: never in two places.
CREATE TABLE creature (
    creature_id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (creature_id > 0),
    -- The game_persistence::ChunkKey of the chunk it stands in.
    chunk       INTEGER NOT NULL,
    -- `pack:name` (its byte length is asked too: length() and GLOB stop at a NUL), a file of `creatures/`. One that no pack has any more keeps its row.
    kind        TEXT NOT NULL CHECK (length(kind) BETWEEN 3 AND 64 AND kind NOT GLOB '*[^a-z0-9_:]*'
                AND length(CAST(kind AS BLOB)) = length(kind)),
    -- game_voxel::SubBlockPos of its feet, in 1/4096 of a block.
    x           INTEGER NOT NULL CHECK (x BETWEEN -2147483648 AND 2147483647),
    y           INTEGER NOT NULL CHECK (y BETWEEN -2147483648 AND 2147483647),
    z           INTEGER NOT NULL CHECK (z BETWEEN -2147483648 AND 2147483647),
    yaw         INTEGER NOT NULL CHECK (yaw BETWEEN 0 AND 65535),
    -- The world's clock when it came to be, and when this row was written.
    born        INTEGER NOT NULL CHECK (born >= 0),
    saved       INTEGER NOT NULL CHECK (saved >= 0)
) STRICT;

CREATE INDEX creature_by_chunk ON creature (chunk);

-- What it had of each of its gauges when its row was written, in thousandths.
CREATE TABLE creature_gauge (
    creature INTEGER NOT NULL REFERENCES creature (creature_id) ON DELETE CASCADE,
    gauge    TEXT NOT NULL CHECK (length(gauge) BETWEEN 3 AND 64 AND gauge NOT GLOB '*[^a-z0-9_:]*'
                AND length(CAST(gauge AS BLOB)) = length(gauge)),
    value    INTEGER NOT NULL CHECK (value BETWEEN -1000000000 AND 1000000000),
    PRIMARY KEY (creature, gauge)
) STRICT, WITHOUT ROWID;

-- The pieces of land that were given their creatures, by the file of `spawns/` that says which: never twice.
CREATE TABLE creature_land (
    spawn TEXT NOT NULL CHECK (length(spawn) BETWEEN 3 AND 64 AND spawn NOT GLOB '*[^a-z0-9_:]*'
                AND length(CAST(spawn AS BLOB)) = length(spawn)),
    -- The game_persistence::ColumnKey of the first chunk column of the piece.
    piece INTEGER NOT NULL,
    PRIMARY KEY (spawn, piece)
) STRICT, WITHOUT ROWID;
