-- Players (reports/Player persistence S4c.md, step S4c-1; ADR 0006 amendment "player
-- persistence design"). A PlayerId is this world's own id for a person: allocated by the
-- server tick, written in the tick's transaction, never reused, never deleted (INV-29). Items
-- (I2) and grants will reference player(id).

CREATE TABLE player (
    -- game_protocol::PlayerId (u32, never 0). AUTOINCREMENT keeps sqlite_sequence as the
    -- ledger of the largest id ever written, which the allocator reads at open.
    id         INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 4294967295),
    -- Unix milliseconds (UTC), bound by the writer when the row is created.
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0)
) STRICT;

-- Outside identity -> PlayerId. Several identities may map to one player (a LAN device
-- linked to an account later). Values are appended by migration only; 'lan_device' and
-- 'account' are reserved like chunk codec 2.
CREATE TABLE player_identity (
    provider   TEXT    NOT NULL
               CHECK (provider IN ('local_host', 'dev_client', 'lan_device', 'account')),
    -- Empty for local_host (the world's host); the netcode client id (u64 big-endian) for
    -- dev_client; blake3(device secret) for lan_device; the account id for account.
    -- Never a usable secret.
    subject    BLOB    NOT NULL CHECK (length(subject) <= 64),
    player     INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0),
    CHECK ((provider = 'local_host') = (length(subject) = 0)),
    PRIMARY KEY (provider, subject)
) STRICT, WITHOUT ROWID;
-- Child key index of the foreign key, also "every identity of a player".
CREATE INDEX player_identity_by_player ON player_identity (player);

-- What the server restores at spawn. Created with the player (at the spawn point), so every
-- identity has a state row; a missing one is corruption.
CREATE TABLE player_state (
    player   INTEGER PRIMARY KEY REFERENCES player (id) ON DELETE RESTRICT,
    -- Fencing token: bumped by each join in its tick's batch; a save must carry the current
    -- value (UPDATE ... WHERE session = ?, rows_affected = 1, else the tick fails and halts).
    session  INTEGER NOT NULL CHECK (session >= 1),
    -- game_sim::SimPos feet, i32 in 1/4096 block (ADR 0007). The i32 range only: world
    -- bounds are checked by the loader, so a bounds change never rebuilds the table.
    x        INTEGER NOT NULL CHECK (x BETWEEN -2147483648 AND 2147483647),
    y        INTEGER NOT NULL CHECK (y BETWEEN -2147483648 AND 2147483647),
    z        INTEGER NOT NULL CHECK (z BETWEEN -2147483648 AND 2147483647),
    -- game_protocol::MoveInput::yaw (u16, one turn): the heading of the last input.
    yaw      INTEGER NOT NULL CHECK (yaw BETWEEN 0 AND 65535),
    -- The movement mode (MoveState::flying), never the grant (FlightPolicy decides that).
    flying   INTEGER NOT NULL CHECK (flying IN (0, 1)),
    -- Unix milliseconds (UTC), bound by the writer: the last join and the last save.
    login_ms INTEGER NOT NULL CHECK (login_ms >= 0),
    saved_ms INTEGER NOT NULL CHECK (saved_ms >= 0)
) STRICT;
