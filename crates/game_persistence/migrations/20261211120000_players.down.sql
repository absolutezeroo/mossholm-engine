-- Children first: with foreign keys on, dropping a parent that still has children runs an
-- implicit delete the child keys refuse.
DROP TABLE player_state;
DROP INDEX player_identity_by_player;
DROP TABLE player_identity;
DROP TABLE player;
