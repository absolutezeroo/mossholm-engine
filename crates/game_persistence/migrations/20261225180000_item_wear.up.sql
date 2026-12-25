-- Wear (ADR 0024, step I3e): the uses a tool has taken, 0 for the rest. A tool at its last use
-- is destroyed, never kept worn out. A stack that wears holds one item.
ALTER TABLE item ADD COLUMN wear INTEGER NOT NULL DEFAULT 0 CHECK (wear BETWEEN 0 AND 65535);
