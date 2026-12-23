-- Undoes 20261223120000_timed_cells.up.sql. The blocks stay as they are: only how far each was in
-- its stage is lost, and it begins that stage again.
DROP TABLE timed_chunk;
DROP TABLE timed_cell;
