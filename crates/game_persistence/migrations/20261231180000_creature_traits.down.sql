-- An older build knows of no trait: each is as its number says.
DROP TABLE creature_trait;
ALTER TABLE creature DROP COLUMN coat;
ALTER TABLE creature DROP COLUMN sooner;
