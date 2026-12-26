-- Stacks held by a container (ADR 0088): `item.owner_kind` 1, `owner_id` the cell's chunk and
-- place in it. No column nor table changes: the migration is what makes an older build, which
-- reads no such rows and would open a container as empty, refuse the world.
SELECT 1;
