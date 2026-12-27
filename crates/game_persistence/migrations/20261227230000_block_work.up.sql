-- What a block that works alone was at (ADR 0092): the recipe it makes by name, how far it is, what burns
-- in it, and the world's clock when that was true. Its stacks are its container's (`item`). A row changes
-- only when the course of the work does, never as time passes. An older build knows nothing of it, and
-- refuses the world.
CREATE TABLE block_work (
    chunk INTEGER NOT NULL,
    local INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    recipe TEXT NOT NULL CHECK (length(CAST(recipe AS BLOB)) <= 256),
    done INTEGER NOT NULL CHECK (done >= 0),
    burning INTEGER NOT NULL CHECK (burning BETWEEN 0 AND 4294967295),
    burns INTEGER NOT NULL CHECK (burns BETWEEN 0 AND 4294967295),
    at INTEGER NOT NULL CHECK (at >= 0),
    PRIMARY KEY (chunk, local)
) STRICT;
