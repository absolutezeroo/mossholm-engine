-- The base pack is `mossholm` since 2026-12-13 (ADR 0033, step B1-4b): id 0 is air under its
-- new name, `mossholm:air`, or its old one, `core:air` (a world made before keeps its row:
-- rows are never rewritten). SQLite cannot change a CHECK in place: the table is rebuilt with
-- the same columns and rows (nothing references it by foreign key).
CREATE TABLE block_names_new (
    id   INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535),
    name TEXT NOT NULL UNIQUE,
    -- Id 0 is air, the only fixed id (BlockId::AIR).
    CHECK (id <> 0 OR name IN ('mossholm:air', 'core:air'))
) STRICT;
INSERT INTO block_names_new (id, name) SELECT id, name FROM block_names;
DROP TABLE block_names;
ALTER TABLE block_names_new RENAME TO block_names;
