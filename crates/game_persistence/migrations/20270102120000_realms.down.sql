-- Undoes 20270102120000_realms.up.sql. A world that made a realm cannot go down: an older build would take the
-- keys of its rows for damaged ones, and would put who was in it at the same place of the main one. The guard's
-- CHECK fails then, and the migration with it. `sqlite_sequence` remembers a realm that is gone: its rows may not
-- all be.
CREATE TEMP TABLE realms_down_guard (made INTEGER NOT NULL CHECK (made = 0)) STRICT;
INSERT INTO realms_down_guard (made)
    SELECT (SELECT count(*) FROM sqlite_sequence WHERE name = 'realm' AND seq > 0)
         + (SELECT count(*) FROM player_state WHERE realm <> 0);
DROP TABLE realms_down_guard;
DROP TABLE player_way;
ALTER TABLE player_state DROP COLUMN realm;
DROP TABLE realm;
DROP TABLE realm_land;
