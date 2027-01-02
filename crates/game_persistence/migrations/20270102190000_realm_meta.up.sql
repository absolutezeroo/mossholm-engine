-- What a realm beside the main one has of its own of what the world keeps by name (`world_meta`): the hour, the
-- weather, the danger, whether players harm one another, once a command changed them there (ADR 0109). A key without a
-- row is as the realm's file says, else as the world has it. The main realm's are in `world_meta`, as ever.
--
-- With this migration players go from one realm to another: a build that does not know it refuses the world, where it
-- would put who is elsewhere at the same place of the main realm.
CREATE TABLE realm_meta (
    realm INTEGER NOT NULL REFERENCES realm (id) ON DELETE CASCADE,
    key   TEXT    NOT NULL CHECK (key IN ('day_anchor', 'weather', 'players_harm_players', 'danger')),
    value TEXT    NOT NULL CHECK (length(CAST(value AS BLOB)) <= 65536),
    PRIMARY KEY (realm, key)
) STRICT, WITHOUT ROWID;
