-- The statuses each player has (ADR 0086), by the status's name: a pack taken away leaves its rows,
-- unused, for the day it comes back. All of a player's rows are written again when one changes.
CREATE TABLE player_status (
    player INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    -- A status's full name (`pack:name`).
    status TEXT    NOT NULL
           -- length() and GLOB stop at a NUL: the byte length must match too.
           CHECK (length(status) BETWEEN 3 AND 64 AND status NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(status AS BLOB)) = length(status)),
    -- How many times it counts.
    times  INTEGER NOT NULL CHECK (times BETWEEN 1 AND 255),
    -- What was left of it, in ticks of the simulation: no time goes by for a player who is away.
    -- NULL: only something else ends it.
    left_ticks INTEGER CHECK (left_ticks BETWEEN 1 AND 2147483647),
    PRIMARY KEY (player, status)
) STRICT, WITHOUT ROWID;
