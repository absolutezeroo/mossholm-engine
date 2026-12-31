-- What a creature that was born has from its parents (ADR 0102). One that came otherwise has none of it: the
-- server draws it from its number.

-- How much sooner it grows for what was done to it, in ticks of the world's clock.
ALTER TABLE creature ADD COLUMN sooner INTEGER NOT NULL DEFAULT 0 CHECK (sooner >= 0);

-- The number its colours and its size are drawn from, that of a parent.
ALTER TABLE creature ADD COLUMN coat INTEGER CHECK (coat BETWEEN 0 AND 255);

-- Its traits, by their names in its file. They never change: written once, with its first row. One that its
-- kind has no more stays, unused.
CREATE TABLE creature_trait (
    creature INTEGER NOT NULL REFERENCES creature (creature_id) ON DELETE CASCADE,
    -- length() and GLOB stop at a NUL: the byte length must match too.
    trait    TEXT NOT NULL CHECK (length(trait) BETWEEN 1 AND 32 AND trait NOT GLOB '*[^a-z0-9_]*'
                AND length(CAST(trait AS BLOB)) = length(trait)),
    -- What it multiplies by, in thousandths.
    value    INTEGER NOT NULL CHECK (value BETWEEN 1 AND 100000),
    PRIMARY KEY (creature, trait)
) STRICT, WITHOUT ROWID;
