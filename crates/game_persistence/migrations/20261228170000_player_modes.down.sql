-- The stacks put aside go with what names their sets, and those inside them.
DELETE FROM item WHERE owner_kind = 2
    AND owner_id IN (SELECT item_id FROM item WHERE owner_kind = 4);
DELETE FROM item WHERE owner_kind = 4;
DROP TABLE player_inventory;
DROP TABLE player_mode;
