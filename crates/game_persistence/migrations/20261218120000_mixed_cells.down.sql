-- Undoes 20261218120000_mixed_cells.up.sql. A world holding a second part cannot go down:
-- dropping the columns would turn its mixed cells into single blocks without a word, so the
-- guard's CHECK fails and the migration with it.
CREATE TEMP TABLE mixed_cells_down_guard (mixed INTEGER NOT NULL CHECK (mixed = 0)) STRICT;
INSERT INTO mixed_cells_down_guard (mixed)
    SELECT (SELECT count(*) FROM chunk WHERE parts IS NOT NULL)
         + (SELECT count(*) FROM chunk_edits WHERE second <> 0);
DROP TABLE mixed_cells_down_guard;
-- `parts` first: its CHECK names `parts_codec`.
ALTER TABLE chunk_edits DROP COLUMN second;
ALTER TABLE chunk DROP COLUMN parts;
ALTER TABLE chunk DROP COLUMN parts_codec;
