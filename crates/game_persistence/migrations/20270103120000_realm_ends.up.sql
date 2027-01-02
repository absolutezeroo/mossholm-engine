-- Realms that end (ADR 0109). One made on demand lasts for a time once nobody is in it, then goes with its rows, a few at a
-- time (`realm.state` 1), and what players had brought there is destroyed or held for them, as its file said when it was made.

-- How long it lasts once it is left, in ticks of the world's clock. NULL: it is kept.
ALTER TABLE realm ADD COLUMN lasts INTEGER CHECK (lasts >= 0);
-- What becomes of what players brought there. 0: destroyed. 1: held for them. 2: held, and given back as they have room.
ALTER TABLE realm ADD COLUMN brought INTEGER NOT NULL DEFAULT 0 CHECK (brought IN (0, 1, 2));
-- How long it is held, in ticks of the world's clock.
ALTER TABLE realm ADD COLUMN held_for INTEGER NOT NULL DEFAULT 0 CHECK (held_for >= 0);
-- When it ends, by the world's clock. NULL for one that is kept, or is open.
ALTER TABLE realm ADD COLUMN ends_at INTEGER CHECK (ends_at >= 0);
CREATE INDEX realm_by_end ON realm (ends_at) WHERE ends_at IS NOT NULL;
CREATE INDEX realm_ending ON realm (id) WHERE state = 1;

-- Who may enter it. A realm without a row lets anyone in.
CREATE TABLE realm_member (
    realm  INTEGER NOT NULL REFERENCES realm (id) ON DELETE CASCADE,
    player INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    PRIMARY KEY (realm, player)
) STRICT, WITHOUT ROWID;

-- How many items of a type a player brought in a realm that does not destroy them, less those they took out of it: what is
-- owed to them as it ends, of what is left. Counted in the transaction of each move.
CREATE TABLE realm_share (
    realm     INTEGER NOT NULL REFERENCES realm (id) ON DELETE CASCADE,
    type_name TEXT    NOT NULL CHECK (length(type_name) BETWEEN 1 AND 96),
    player    INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    brought   INTEGER NOT NULL CHECK (brought > 0),
    -- Of these, those still to be handed: worked out once, as the realm begins to end.
    due       INTEGER CHECK (due BETWEEN 0 AND brought),
    PRIMARY KEY (realm, type_name, player)
) STRICT, WITHOUT ROWID;

-- Who brought a stack that is like no other (it carries data, is worn, or holds stacks) in such a realm: that very one is theirs.
CREATE TABLE realm_bearer (
    item_id INTEGER PRIMARY KEY REFERENCES item (item_id) ON DELETE CASCADE,
    player  INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT
) STRICT;

-- What waits for a player (`item.owner_kind` 5, `owner_id` the player).
CREATE TABLE waiting (
    item_id INTEGER PRIMARY KEY REFERENCES item (item_id) ON DELETE CASCADE,
    -- The realm it was left in, `pack:name`.
    realm   TEXT    NOT NULL CHECK (length(CAST(realm AS BLOB)) BETWEEN 3 AND 64),
    -- Until when, by the world's clock.
    until   INTEGER NOT NULL CHECK (until >= 0),
    -- Whether it comes back by itself.
    given   INTEGER NOT NULL CHECK (given IN (0, 1))
) STRICT;

-- The end of a realm finds these by its range of columns, which their keys do not begin with.
CREATE INDEX creature_land_by_piece ON creature_land (piece);
CREATE INDEX creature_lack_by_region ON creature_lack (region);
