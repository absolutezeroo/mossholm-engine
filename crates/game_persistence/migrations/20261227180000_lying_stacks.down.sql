-- An older build knows no stack that lies in the world: they go.
DROP TABLE lying;
DELETE FROM item WHERE owner_kind = 3;
