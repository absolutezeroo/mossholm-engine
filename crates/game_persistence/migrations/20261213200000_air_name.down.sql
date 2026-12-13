-- Undoes 20261213200000_air_name.up.sql: back to `core:air` only (a world whose air row is
-- `mossholm:air` cannot go down: the copy fails on the CHECK, and the migration with it).
CREATE TABLE block_names_old (
    id   INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535),
    name TEXT NOT NULL UNIQUE,
    -- Id 0 is air, the only fixed id (BlockId::AIR).
    CHECK (id <> 0 OR name = 'core:air')
) STRICT;
INSERT INTO block_names_old (id, name) SELECT id, name FROM block_names;
DROP TABLE block_names;
ALTER TABLE block_names_old RENAME TO block_names;
