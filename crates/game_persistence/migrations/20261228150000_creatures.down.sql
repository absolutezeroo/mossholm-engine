-- An older build knows no creature: they go.
DROP TABLE creature_land;
DROP TABLE creature_gauge;
DROP TABLE creature;
DELETE FROM sqlite_sequence WHERE name = 'creature';
