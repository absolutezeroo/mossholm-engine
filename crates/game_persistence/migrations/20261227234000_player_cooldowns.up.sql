-- What each player waits for before they use some items again, by the name of what those items share: a pack
-- taken away leaves its rows, unused, for the day it comes back. All of a player's rows are written again when
-- one changes. An older build knows nothing of it, and refuses the world.
CREATE TABLE player_cooldown (
    player INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    -- An item's full name, or that of a group of items (`pack:name`).
    name   TEXT    NOT NULL
           -- length() and GLOB stop at a NUL: the byte length must match too.
           CHECK (length(name) BETWEEN 3 AND 96 AND name NOT GLOB '*[^a-z0-9_:]*'
                  AND length(CAST(name AS BLOB)) = length(name)),
    -- What was left of it, in ticks of the simulation: no time goes by for a player who is away.
    left_ticks INTEGER NOT NULL CHECK (left_ticks BETWEEN 1 AND 2147483647),
    -- The ticks it lasts in all, for what shows how much of it is over.
    lasts_ticks INTEGER NOT NULL CHECK (lasts_ticks BETWEEN left_ticks AND 2147483647),
    PRIMARY KEY (player, name)
) STRICT, WITHOUT ROWID;
