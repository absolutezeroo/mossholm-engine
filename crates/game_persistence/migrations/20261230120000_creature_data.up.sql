-- What mods keep on a creature (ADR 0050): one compartment for each pack, in one value of bytes.
ALTER TABLE creature ADD COLUMN data BLOB CHECK (data IS NULL OR length(data) <= 4096);
