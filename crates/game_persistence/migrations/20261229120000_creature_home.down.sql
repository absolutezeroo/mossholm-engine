-- An older build knows of no home: each goes where it likes.
ALTER TABLE creature DROP COLUMN home_z;
ALTER TABLE creature DROP COLUMN home_y;
ALTER TABLE creature DROP COLUMN home_x;
