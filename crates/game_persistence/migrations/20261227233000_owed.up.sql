-- What the blocks that went are still to leave on the ground (ADR 0092): written in the transaction of the
-- change of the block, already drawn, and taken away in the one that makes the stacks. So a stop in between
-- neither loses it nor gives it twice. Most worlds have no row at all. An older build knows nothing of it, and
-- refuses the world.
CREATE TABLE owed (
    chunk INTEGER NOT NULL,
    -- Its place in its chunk's list, which is written whole.
    place INTEGER NOT NULL CHECK (place >= 0),
    local INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    -- NULL: the stacks of the container that was in that cell, which are its own still (`item`).
    type_name TEXT CHECK (length(CAST(type_name AS BLOB)) BETWEEN 1 AND 256),
    quantity INTEGER NOT NULL CHECK (quantity BETWEEN 0 AND 4294967295),
    data BLOB CHECK (length(data) BETWEEN 1 AND 65536),
    PRIMARY KEY (chunk, place)
) STRICT;
