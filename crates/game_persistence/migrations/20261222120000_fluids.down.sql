-- Undoes 20261222120000_fluids.up.sql. A world holding a fluid cannot go down: dropping the
-- columns would drain it without a word, so the guard's CHECK fails and the migration with it.
CREATE TEMP TABLE fluids_down_guard (wet INTEGER NOT NULL CHECK (wet = 0)) STRICT;
INSERT INTO fluids_down_guard (wet)
    SELECT (SELECT count(*) FROM chunk WHERE fluids IS NOT NULL)
         + (SELECT count(*) FROM chunk_edits WHERE fluid <> 0);
DROP TABLE fluids_down_guard;
-- `fluids` first: its CHECK names `fluids_codec`.
ALTER TABLE chunk_edits DROP COLUMN fluid;
ALTER TABLE chunk DROP COLUMN fluids;
ALTER TABLE chunk DROP COLUMN fluids_codec;
