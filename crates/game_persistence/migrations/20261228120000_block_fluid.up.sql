-- What a block that keeps a fluid holds (ADR 0098): the fluid by the name of its block, and how much, in
-- thousandths of a source. One row a cell, none for an empty one. It is written as the amount changes, with
-- the blocks of the same tick. An older build knows nothing of it, and refuses the world.
CREATE TABLE block_fluid (
    chunk INTEGER NOT NULL,
    local INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    fluid TEXT NOT NULL CHECK (length(CAST(fluid AS BLOB)) BETWEEN 1 AND 256),
    amount INTEGER NOT NULL CHECK (amount BETWEEN 1 AND 4294967295),
    PRIMARY KEY (chunk, local)
) STRICT;
