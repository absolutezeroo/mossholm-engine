-- An older build knows no stack held by another: they go.
DELETE FROM item WHERE owner_kind = 2;
ALTER TABLE item DROP COLUMN data;
