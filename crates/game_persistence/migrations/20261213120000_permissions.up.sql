-- Roles and capability grants (ADR 0031, step D5-5b). Only what differs from the defaults is
-- stored: a player on the server's default role has no row. The owner (a world's host, a
-- dedicated server's console) is never stored. Role ids and capability names are validated
-- by the server against its configuration at load; one no longer defined stays inert.

-- A player's role, when it is not the default one.
CREATE TABLE player_role (
    player     INTEGER PRIMARY KEY REFERENCES player (id) ON DELETE RESTRICT,
    -- A role id of the server's configuration (`[a-z0-9_]`, 1 to 32 bytes).
    role       TEXT    NOT NULL
               -- length() and GLOB stop at a NUL: the byte length must match too.
               CHECK (length(role) BETWEEN 1 AND 32 AND role NOT GLOB '*[^a-z0-9_]*'
                      AND length(CAST(role AS BLOB)) = length(role)),
    -- Unix milliseconds (UTC), bound by the writer.
    granted_ms INTEGER NOT NULL CHECK (granted_ms >= 0)
) STRICT;

-- Single capabilities granted to a player on top of its role, each within what its grantor
-- held, optionally until a time.
CREATE TABLE player_capability (
    player     INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    -- A capability name (`namespace.name`, at most 64 bytes).
    capability TEXT    NOT NULL
               CHECK (length(capability) BETWEEN 3 AND 64
                      AND capability NOT GLOB '*[^a-z0-9_.]*'
                      AND length(CAST(capability AS BLOB)) = length(capability)),
    granted_ms INTEGER NOT NULL CHECK (granted_ms >= 0),
    -- Unix milliseconds (UTC) after which the grant no longer counts; NULL: no end. Set by
    -- the server's clock, `granted_ms` by the writer's: not compared here (a short grant
    -- written late must never fail its tick), an end already past simply never counts.
    expires_ms INTEGER CHECK (expires_ms IS NULL OR expires_ms >= 0),
    PRIMARY KEY (player, capability)
) STRICT, WITHOUT ROWID;

-- Every change of the two tables above, append only, written in the change's transaction.
-- Never an address, a display name or a raw command line.
CREATE TABLE permission_audit (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    at_ms      INTEGER NOT NULL CHECK (at_ms >= 0),
    -- Who made the change: a player, or the owner's console.
    actor_kind TEXT    NOT NULL CHECK (actor_kind IN ('player', 'console')),
    actor      INTEGER REFERENCES player (id) ON DELETE RESTRICT,
    target     INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    action     TEXT    NOT NULL
               CHECK (action IN ('role_set', 'role_cleared', 'capability_granted',
                                 'capability_revoked')),
    -- The role id or the capability name.
    subject    TEXT    NOT NULL
               CHECK (length(subject) BETWEEN 1 AND 64
                      AND length(CAST(subject AS BLOB)) = length(subject)),
    CHECK ((actor_kind = 'player') = (actor IS NOT NULL))
) STRICT;
-- Child key indexes of the foreign keys, also "the history of a player".
CREATE INDEX permission_audit_by_target ON permission_audit (target);
CREATE INDEX permission_audit_by_actor ON permission_audit (actor);
