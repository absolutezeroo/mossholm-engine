-- A creature has a parent and an age (ADR 0102).

-- The number of the one it came with or was born of. No reference: that one may be gone, and its number is never
-- given to another.
ALTER TABLE creature ADD COLUMN mother INTEGER CHECK (mother > 0);
-- The world's clock when it became the kind it is; without it, when it came to be.
ALTER TABLE creature ADD COLUMN became INTEGER CHECK (became >= 0);
