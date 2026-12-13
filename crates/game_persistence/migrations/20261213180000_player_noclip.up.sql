-- Noclip (ADR 0031 "Noclip and spectator", step D5-8c): the movement mode a player was
-- saved in, next to `flying`. The mode, never the grant (the server's rights decide whether
-- it is restored). A new column, never an edit of the committed players migration.
ALTER TABLE player_state ADD COLUMN noclip INTEGER NOT NULL DEFAULT 0 CHECK (noclip IN (0, 1));
