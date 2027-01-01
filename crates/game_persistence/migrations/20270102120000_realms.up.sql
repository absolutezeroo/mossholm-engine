-- The realms of a world beside its main one (ADR 0109). The main realm has no row: its number is 0, and its
-- chunks, columns and containers keep the keys they always had, so nothing that is stored is written again. The
-- rows of another are found by its number, which their keys begin with (`ChunkKey`, `ColumnKey`, `cell_id`).

-- What generates a realm, kept once for all those made from the same settings, whatever the pack says since.
CREATE TABLE realm_land (
    id     INTEGER PRIMARY KEY CHECK (id BETWEEN 1 AND 4294967295),
    -- Of `data`, by which another realm finds it: the same bytes in another format are another land.
    hash   BLOB    NOT NULL CHECK (length(hash) = 32),
    -- How `data` is written: the server's, never read here.
    format INTEGER NOT NULL CHECK (format BETWEEN 1 AND 255),
    data   BLOB    NOT NULL CHECK (length(data) BETWEEN 1 AND 16777216),
    UNIQUE (hash, format)
) STRICT;

-- AUTOINCREMENT: a number is never given again, even once its realm is gone. The last is `RealmId::MOST`.
CREATE TABLE realm (
    id        INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 2097150),
    -- The file it is made from, `pack:name`, kept as it is when its pack goes, for the day it comes back.
    name      TEXT    NOT NULL
              -- length() and GLOB stop at a NUL: the byte length must match too.
              CHECK (length(name) BETWEEN 3 AND 64 AND name NOT GLOB '*[^a-z0-9_:]*'
                     AND length(CAST(name AS BLOB)) = length(name)),
    -- Whose it is among those of one file made on demand; empty for the only one of a file.
    key       TEXT    NOT NULL CHECK (length(CAST(key AS BLOB)) <= 64),
    seed      INTEGER NOT NULL,
    land      INTEGER NOT NULL REFERENCES realm_land (id) ON DELETE RESTRICT,
    -- The version of the generator that makes its land.
    generator INTEGER NOT NULL CHECK (generator BETWEEN 0 AND 4294967295),
    -- 0: it may be entered. 1: it is ending, its rows being deleted.
    state     INTEGER NOT NULL CHECK (state IN (0, 1)),
    -- The world's clock when it was made.
    made      INTEGER NOT NULL CHECK (made >= 0)
) STRICT;
-- The same file and key are one realm for as long as it is not ending.
CREATE UNIQUE INDEX realm_living ON realm (name, key) WHERE state = 0;
CREATE INDEX realm_by_land ON realm (land);

-- Where a player is: `x`, `y` and `z` are of this realm. No foreign key, as the main one has no row.
ALTER TABLE player_state ADD COLUMN realm INTEGER NOT NULL DEFAULT 0
    CHECK (realm BETWEEN 0 AND 2097150);

-- The places a player goes back to, from the oldest (`depth` 0) to the one it left last. All of a player's rows
-- are written again when one changes.
CREATE TABLE player_way (
    player INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    depth  INTEGER NOT NULL CHECK (depth BETWEEN 0 AND 7),
    realm  INTEGER NOT NULL CHECK (realm BETWEEN 0 AND 2097150),
    x      INTEGER NOT NULL CHECK (x BETWEEN -2147483648 AND 2147483647),
    y      INTEGER NOT NULL CHECK (y BETWEEN -2147483648 AND 2147483647),
    z      INTEGER NOT NULL CHECK (z BETWEEN -2147483648 AND 2147483647),
    yaw    INTEGER NOT NULL CHECK (yaw BETWEEN 0 AND 65535),
    PRIMARY KEY (player, depth)
) STRICT, WITHOUT ROWID;
