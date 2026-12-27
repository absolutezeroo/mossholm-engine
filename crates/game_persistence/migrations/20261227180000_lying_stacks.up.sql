-- Stacks lying in the world (ADR 0091): `item.owner_kind` 3, `owner_id` the game_persistence::ChunkKey
-- of the chunk each lies in. An older build knows no such owner, and refuses the world.

-- Where each lies in it, one row a stack, written in the transaction that puts it there and gone with
-- it: the writer deletes the row of one that is picked up.
CREATE TABLE lying (
    item_id    INTEGER PRIMARY KEY REFERENCES item (item_id) ON DELETE CASCADE,
    -- game_voxel::SubBlockPos, in 1/4096 of a block.
    x          INTEGER NOT NULL CHECK (x BETWEEN -2147483648 AND 2147483647),
    y          INTEGER NOT NULL CHECK (y BETWEEN -2147483648 AND 2147483647),
    z          INTEGER NOT NULL CHECK (z BETWEEN -2147483648 AND 2147483647),
    -- The game ticks it still lies there when somebody is near, as this row was written. NULL: it never
    -- goes by itself.
    ticks_left INTEGER CHECK (ticks_left >= 0)
) STRICT;
