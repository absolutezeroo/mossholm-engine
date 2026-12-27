-- What mods keep on a block (`docs/specs/mod-data.md`): every mod's compartment in one value the
-- server writes and reads, for one cell of a chunk, written in the tick of what changed it. An older
-- build knows nothing of it, and refuses the world.
CREATE TABLE cell_data (
    chunk INTEGER NOT NULL,
    local INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    data BLOB NOT NULL CHECK (length(data) BETWEEN 1 AND 65536),
    PRIMARY KEY (chunk, local)
) STRICT;
