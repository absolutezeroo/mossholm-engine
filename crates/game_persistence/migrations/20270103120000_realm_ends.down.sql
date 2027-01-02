-- Undoes 20270103120000_realm_ends.up.sql. What waits for players goes, and what is in it: an older build knows no such owner.
DELETE FROM item WHERE owner_kind = 2
    AND owner_id IN (SELECT item_id FROM item WHERE owner_kind = 5);
DELETE FROM item WHERE owner_kind = 5;
DROP INDEX creature_lack_by_region;
DROP INDEX creature_land_by_piece;
DROP TABLE waiting;
DROP TABLE realm_bearer;
DROP TABLE realm_share;
DROP TABLE realm_member;
DROP INDEX realm_ending;
DROP INDEX realm_by_end;
ALTER TABLE realm DROP COLUMN ends_at;
ALTER TABLE realm DROP COLUMN held_for;
ALTER TABLE realm DROP COLUMN brought;
ALTER TABLE realm DROP COLUMN lasts;
