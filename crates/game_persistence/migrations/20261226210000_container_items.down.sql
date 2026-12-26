-- An older build knows no container: their stacks go.
DELETE FROM item WHERE owner_kind = 1;
