-- What mods' scripts keep (ADR 0050), by pack, kind (0 the stored values, 1 the timers,
-- 2 the protected areas) and
-- key: written in the tick's transaction with what the same events did to the world and to
-- items, so that a crash takes them back together. The value's bytes are read by the script
-- runtime alone. The rows of a pack that is no longer loaded are kept: the pack may come back.
CREATE TABLE mod_data (
    pack  TEXT NOT NULL CHECK (length(CAST(pack AS BLOB)) BETWEEN 1 AND 96),
    space INTEGER NOT NULL CHECK (space IN (0, 1, 2)),
    key   TEXT NOT NULL CHECK (length(CAST(key AS BLOB)) BETWEEN 1 AND 1024),
    value BLOB NOT NULL CHECK (length(value) <= 65536),
    PRIMARY KEY (pack, space, key)
) STRICT;
