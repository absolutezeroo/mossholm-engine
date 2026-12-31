-- How many are missing in a region of those that a file of the packs says live there (ADR 0105): one that died is
-- one more, and time makes it fewer. A region that lacks none has no row.
CREATE TABLE creature_lack (
    -- The file, `pack:name`. length() and GLOB stop at a NUL: the byte length must match too.
    spawn  TEXT NOT NULL CHECK (length(spawn) BETWEEN 3 AND 64 AND spawn NOT GLOB '*[^a-z0-9_:]*'
              AND length(CAST(spawn AS BLOB)) = length(spawn)),
    -- The first column of chunks of the region (`ColumnKey`).
    region INTEGER NOT NULL,
    -- In thousandths of one.
    lack   INTEGER NOT NULL CHECK (lack BETWEEN 0 AND 1000000),
    -- How many of those that died no other has taken the place of yet.
    gone   INTEGER NOT NULL CHECK (gone BETWEEN 0 AND 1000),
    -- The world's clock when it was so.
    since  INTEGER NOT NULL CHECK (since >= 0),
    PRIMARY KEY (spawn, region),
    CHECK (lack > 0 OR gone > 0)
) STRICT, WITHOUT ROWID;
