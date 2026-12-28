-- What a creature feels for each player it knows of old (ADR 0102): how much it trusts that one. Written with
-- its row, all of them at once: one it forgot has no row.
CREATE TABLE creature_trust (
    creature INTEGER NOT NULL REFERENCES creature (creature_id) ON DELETE CASCADE,
    player   INTEGER NOT NULL REFERENCES player (id) ON DELETE CASCADE,
    -- In thousandths, of 100.
    value    INTEGER NOT NULL CHECK (value BETWEEN 1 AND 100000),
    -- The world's clock when that player last did something to it.
    seen     INTEGER NOT NULL CHECK (seen >= 0),
    PRIMARY KEY (creature, player)
) STRICT, WITHOUT ROWID;

-- A player who goes from the world takes their rows along without a walk over all of them.
CREATE INDEX creature_trust_by_player ON creature_trust (player);
