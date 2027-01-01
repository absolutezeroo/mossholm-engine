-- Whether blocks that gather pick the stack up, when a script said it (ADR 0091). NULL: as the file of its item says.
ALTER TABLE lying ADD COLUMN gathered INTEGER CHECK (gathered IN (0, 1));
