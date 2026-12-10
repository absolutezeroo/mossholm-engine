-- The world's own state (reports/Persistence.md, step S4a-2).
-- page_size, auto_vacuum and journal_mode = WAL are set by the writer connection when the
-- file is created, before this first table.

-- Mutable world state, one value per key (the keys are `MetaKey` in game_persistence).
-- world.ron holds what made the world and never changes; what changes goes here.
CREATE TABLE world_meta (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
) STRICT;

-- The world's block name -> id table (ADR 0009): its ids are the `BlockId`s of every chunk
-- saved in this world. Append only: a row is never updated nor deleted, an id never reused
-- (a block whose pack is gone keeps its row and becomes a named placeholder).
CREATE TABLE block_names (
    id   INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535),
    name TEXT NOT NULL UNIQUE,
    -- Id 0 is air, the only fixed id (BlockId::AIR).
    CHECK (id <> 0 OR name = 'core:air')
) STRICT;
