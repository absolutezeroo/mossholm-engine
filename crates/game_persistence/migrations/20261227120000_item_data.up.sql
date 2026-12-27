-- What mods keep on a stack (`docs/specs/mod-data.md`): `item.data`, every mod's compartment in one
-- value the server writes and reads, NULL for a plain stack. From this schema on a stack may also be
-- held by another, a disk or a bag: `item.owner_kind` 2, `owner_id` the holder's `item_id`. An older
-- build knows neither, and refuses the world.
ALTER TABLE item ADD COLUMN data BLOB CHECK (data IS NULL OR length(data) BETWEEN 1 AND 65536);
