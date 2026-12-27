-- The mode each player is in, and the sets of slots their other modes hold (ADR 0099). A player with no row
-- follows the world's mode and holds its set: every player of a world from before. An older build knows
-- nothing of it, and refuses the world.
CREATE TABLE player_mode (
    player INTEGER PRIMARY KEY REFERENCES player (id) ON DELETE RESTRICT,
    -- A mode's full name (`pack:name`), kept as it is when its pack goes, for the day it comes back. NULL: the
    -- world's.
    mode   TEXT
           -- length() and GLOB stop at a NUL: the byte length must match too.
           CHECK (mode IS NULL OR (length(mode) BETWEEN 3 AND 64 AND mode NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(mode AS BLOB)) = length(mode))),
    -- The set of slots its stacks of `item.owner_kind` 0 are, `pack:name`, empty for the one without a name.
    holds  TEXT    NOT NULL
           CHECK (length(holds) <= 64 AND holds NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(holds AS BLOB)) = length(holds))
) STRICT;

-- The sets put aside that have stacks. Those are `item.owner_kind` 4, `owner_id` the player's id times 256 plus
-- `number`. All of a player's rows are written again when one changes, and a number whose set is empty is given
-- to another.
CREATE TABLE player_inventory (
    player INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 255),
    name   TEXT    NOT NULL
           CHECK (length(name) <= 64 AND name NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(name AS BLOB)) = length(name)),
    PRIMARY KEY (player, number),
    UNIQUE (player, name)
) STRICT, WITHOUT ROWID;
