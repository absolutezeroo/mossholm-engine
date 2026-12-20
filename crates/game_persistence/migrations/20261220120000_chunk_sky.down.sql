-- Dropping the stored sky columns loses only light: blocks are untouched, and the server then
-- predicts the sky of edited chunks not loaded from the generator until they are edited again.
DROP TABLE chunk_sky;
