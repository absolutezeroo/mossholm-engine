-- A creature may have a home: the place it comes back to (ADR 0097). All three, or none: it has none yet.
ALTER TABLE creature ADD COLUMN home_x INTEGER;
ALTER TABLE creature ADD COLUMN home_y INTEGER;
ALTER TABLE creature ADD COLUMN home_z INTEGER;
