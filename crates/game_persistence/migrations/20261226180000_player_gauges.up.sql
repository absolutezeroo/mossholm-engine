-- What each player has of each gauge (ADR 0086), by the gauge's name: a pack taken away leaves its
-- rows, unused, for the day it comes back. A gauge with no row has what its file starts it at.
CREATE TABLE player_gauge (
    player INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    -- A gauge's full name (`pack:name`).
    gauge  TEXT    NOT NULL
           -- length() and GLOB stop at a NUL: the byte length must match too.
           CHECK (length(gauge) BETWEEN 3 AND 64 AND gauge NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(gauge AS BLOB)) = length(gauge)),
    -- In thousandths.
    value  INTEGER NOT NULL CHECK (value BETWEEN -1000000000 AND 1000000000),
    PRIMARY KEY (player, gauge)
) STRICT, WITHOUT ROWID;
