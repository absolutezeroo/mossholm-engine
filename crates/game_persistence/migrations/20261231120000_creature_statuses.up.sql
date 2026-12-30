-- What lasts on each creature (ADR 0086, ADR 0102), by the status's name: a pack taken away leaves its
-- rows, unused, until their time runs out. All of a creature's rows are written again with its row.
CREATE TABLE creature_status (
    creature INTEGER NOT NULL REFERENCES creature (creature_id) ON DELETE CASCADE,
    -- A status's full name (`pack:name`).
    status TEXT    NOT NULL
           -- length() and GLOB stop at a NUL: the byte length must match too.
           CHECK (length(status) BETWEEN 3 AND 64 AND status NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(status AS BLOB)) = length(status)),
    -- How many times it counts.
    times  INTEGER NOT NULL CHECK (times BETWEEN 1 AND 255),
    -- What was left of it at the creature's `saved`, in ticks of the simulation: the time a creature is
    -- away is taken from it. NULL: only something else ends it.
    left_ticks INTEGER CHECK (left_ticks BETWEEN 1 AND 2147483647),
    PRIMARY KEY (creature, status)
) STRICT, WITHOUT ROWID;
