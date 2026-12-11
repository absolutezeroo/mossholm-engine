# Player identity before real accounts (step S4c)

Scope: how the server should know "which saved player is this connection" before accounts exist
(ROADMAP S4c: "`PlayerId`, identity table, position / look / abilities loaded without blocking the
tick, saved on leave and on an interval"), in single player (integrated server, ADR 0018), with the
dev network client, and later on LAN (step LAN, behind N8 and X1). Builds on, and does not redo:
`research_notes/Persistence/codebase_map.md` §2.5 and §3 (identity hooks, `players` table sketch),
`research_notes/Integrated server solo and LAN/integrated_server.md` §4 (LAN tokens),
ADR 0018 "Identity of the host before open to LAN" (2026-12-09), ADR 0003 l.90 (user data in
tokens), INV-01, INV-02, INV-20. Date context: 2026-12-11.

Source tags: [REG] = crate source read in the local cargo registry (the exact version the
workspace builds), [REPO] = this repository, [WEB] = fetched page. Everything not tagged with a
source is in an "Inferences" or "Gaps" list.

## 1. What lightyear 0.31 exposes as the client identity, and who picks it today

### Takeaway
lightyear 0.31.0 (still the newest release on crates.io) identifies a netcode connection by
`RemoteId(PeerId::Netcode(u64))`, the `client_id` inside the connect token, and since 0.31.0 also
inserts a `TokenUserData([u8; 256])` component with the token's user data on the same link at
`Connected`. In this repository the client id is **chosen by the client** on the network path
(`Authentication::Manual` with the public dev key) and is the constant `1` in single player, so
neither is an identity the server can trust or keep once real tokens arrive.

### Cited Findings
- `Authentication` has three variants: `Token(ConnectToken)` ("The backend will generate a new
  `client_id` for the user, and use that to generate the [`ConnectToken`]"), `Manual { server_addr,
  client_id, private_key, protocol_id }` ("This is only useful for testing purposes. In production,
  the client should not have access to the `private_key`") and `None` — [REG lightyear_netcode-0.31.0/src/auth.rs](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/auth.rs); `Manual` simply calls `ConnectToken::build(server_addr, protocol_id, client_id, private_key)` on the client — same file l.61-66.
- `USER_DATA_BYTES = 256`, `CONNECT_TOKEN_BYTES = 2048` — [REG lightyear_netcode-0.31.0/src/lib.rs l.121-123](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/lib.rs). `ConnectTokenBuilder::user_data([u8; USER_DATA_BYTES])`, and the doc example says `client_id` is a "globally unique identifier for an authenticated client" — [REG token.rs l.280-296, 368](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/token.rs).
- On a new netcode connection the server plugin inserts, in one bundle, `Connected, LocalId(PeerId::Server), RemoteId(PeerId::Netcode(id)), ClientOf, TokenUserData(user_data)` on the link entity; `TokenUserData` is documented as "User data extracted from the client's connection token. Contains up to 256 bytes of custom data embedded by the token issuer" and re-exported as `lightyear_netcode::prelude::server::TokenUserData` — [REG server_plugin.rs l.37-40, 372-382](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/server_plugin.rs), [REG lib.rs l.72, 106-109](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/lib.rs).
- `PeerId` variants: `Entity(u64)`, `Raw(SocketAddr)`, `Netcode(u64)`, `Steam(u64)`, `Local(u64)` ("A local client to use when running in HostServer mode"), `Server` — [REG lightyear_core-0.31.0/src/id.rs l.47-61](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_core-0.31.0/src/id.rs).
- Netcode server checks, in order: token server address whitelist, link entity already connected, **`client_id` already connected → `Error::ClientIdInUse`** (no `Denied` packet is sent, the request is dropped), token MAC already used → `ConnectTokenInUse`, `max_clients` → `Denied(ServerFull)`, then the pluggable `ConnectionRequestHandler::handle_request(PeerId)` → `Denied(reason)` — [REG lightyear_netcode-0.31.0/src/server.rs l.690-805](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/server.rs). The handler only receives the `PeerId`, not the user data — [REG lightyear_connection-0.31.0/src/shared.rs l.19-34](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_connection-0.31.0/src/shared.rs).
- The netcode standard: the private connect token is "encrypted and signed with a private key shared between the web backend and dedicated server instances" (XChaCha20-Poly1305 AEAD); user data is "user defined data specific to this protocol id"; "If a client with the client id contained in the private connect token data is already connected, ignore the packet"; "A connect token is therefore usable for exactly one connection" — [WEB netcode STANDARD.md](https://raw.githubusercontent.com/mas-bandwidth/netcode/main/STANDARD.md).
- Key generation without a new dependency: `lightyear::netcode::try_generate_key()` fills 32 bytes from `OsRng` — [REG crypto.rs l.39-60](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/crypto.rs).
- lightyear's newest release on crates.io is still 0.31.0 (2026-10-21); no 0.31.1 yet (X1 waits on it) — [WEB crates.io API lightyear](https://crates.io/api/v1/crates/lightyear).
- **Current setup in this repository:**
  - Dev network client: `ServerTarget::new` takes `VOXEL_CLIENT_ID` if set, else `RandomState::new().hash_one(std::process::id())` (a new random id per process); `authentication()` builds `Authentication::Manual { client_id: target.client_id, private_key: game_net::DEV_PRIVATE_KEY, .. }` only under the `dev` feature, and without it network play bails ("network play needs a connect token") — [REPO crates/game_client/src/net/connection.rs l.19-58](file:///D:/Developpment/voxel-mmo/crates/game_client/src/net/connection.rs). So **the client chooses its own `client_id`**.
  - Dedicated server: `private_key: config.netcode_key()`, which is the environment key or, by default, the public `DEV_PRIVATE_KEY` — [REPO crates/game_server/src/main.rs l.118-128](file:///D:/Developpment/voxel-mmo/crates/game_server/src/main.rs), [REPO crates/game_server/src/config/key.rs l.21, 81](file:///D:/Developpment/voxel-mmo/crates/game_server/src/config/key.rs).
  - Single player: a per-session key from `try_generate_key()`, the client uses `Authentication::Manual { client_id: LOCAL_CLIENT_ID (= 1), server_addr: IN_MEMORY_ADDR, .. }`, `max_clients: 1`, `server_addr_check: false`; `FlightPolicy.host = Some(PeerId::Netcode(LOCAL_CLIENT_ID))` — [REPO crates/game/src/integrated.rs l.48-50, 127-149, 236-262](file:///D:/Developpment/voxel-mmo/crates/game/src/integrated.rs).
  - The integrated server spawns the server-side mirror of the in-memory link itself: `world.spawn((LinkOf { endpoint: server }, Link::default(), link))` then `LinkStart` — [REPO integrated.rs l.268-275](file:///D:/Developpment/voxel-mmo/crates/game/src/integrated.rs).
  - `spawn_player` (observer on `Add<Connected>`) reads `&RemoteId` with `ClientOf`, grants abilities through `FlightPolicy::abilities(remote.0)`, spawns at `SpawnPoint` every time; there is no `PlayerId` anywhere — [REPO crates/game_server/src/session.rs](file:///D:/Developpment/voxel-mmo/crates/game_server/src/session.rs), [REPO research_notes/Persistence/codebase_map.md §3](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/codebase_map.md).
- ADR 0018 already flags: "under `Authentication::Manual` a client picks its own `client_id`. Safe while the only link is the in-memory one; before LAN opens, identify the host by the server-side entity of its in-memory link, or require host-issued connect tokens" — [REPO docs/adr/0018-integrated-server-solo-and-lan.md](file:///D:/Developpment/voxel-mmo/docs/adr/0018-integrated-server-solo-and-lan.md).
- ADR 0003: "connection tokens issued by a login service; their 256 bytes of user data will later carry the account identity, converted to a `PlayerId` (INV-10)" — [REPO docs/adr/0003-networking-stack.md l.90](file:///D:/Developpment/voxel-mmo/docs/adr/0003-networking-stack.md).

### Inferences
- Since `TokenUserData` is in the same bundle as `Connected`, the existing `Add<Connected>`
  observer can read it (Bevy triggers `Add` observers after the whole bundle is written; standard
  Bevy behaviour, **not re-verified in bevy_ecs 0.20 source** for this note). It is the natural
  carrier for a host-issued identity on LAN tokens: it is AEAD-protected by the server key, so a
  client holding only a token cannot alter it.
- `client_id` is a per-connection handle in lightyear's design ("the backend will generate a new
  `client_id`"), not a durable identity. Durable identity must live in our own table, keyed by an
  authenticated subject, and map to our own `PlayerId` (INV-10: never `Entity`, and never a
  lightyear type persisted).
- Anyone who holds the signing key can mint a token with any `client_id` and any user data. Today
  that is: every dev client (public `DEV_PRIVATE_KEY`) against any dedicated server run with the
  default key. So `RemoteId` on the dedicated server proves nothing about who the player is.
- The netcode `ClientIdInUse` check gives "refuse the newcomer while the same `client_id` is
  connected" for free, but only if the same identity always maps to the same `client_id`.

### Gaps
- Not checked whether `TokenUserData` is present on links in lightyear's `HostClient` mode (not
  used here) or on crossbeam links with `Authentication::Manual` (it should be: `Manual` builds a
  real token with zeroed user data; not tested).
- docs.rs for lightyear 0.31 was not fetched; the registry source is the same published crate.

## 2. How Minecraft, Luanti, Vintage Story and Veloren identify players offline and on LAN

### Takeaway
All four separate "who are you" (an account UUID from an auth service, or a name) from "what is
saved about you" (a per-world player record keyed by that id). Offline modes fall back to an id
**derived from the player's chosen name** (Minecraft v3 UUID of `OfflinePlayer:<name>`, Veloren's
`derive_uuid(username)`, Luanti's name itself), which is exactly as weak as trusting a
client-chosen id. Single player is special-cased as a fixed local identity (Minecraft's
`level.dat` `Player` tag, now `singleplayer_uuid`; Luanti's reserved name `singleplayer`;
Veloren's `derive_singleplayer_uuid()`; Bedrock's `~local_player` key).

### Cited Findings
**Minecraft (Java and Bedrock)**
- Offline UUID: "UUID version 3, generated from the MD5 hash of" `OfflinePlayer:<username>`;
  account UUID: "A player UUID is generated when the user purchases and registers a new Minecraft:
  Java Edition account"; Bedrock uses the Xbox User ID (XUID) — [WEB minecraft.wiki UUID](https://minecraft.wiki/w/Universally_unique_identifier).
- `online-mode`: "Whether to only allow players verified with the Minecraft account database to
  join"; when false "The server does not attempt to check connecting players" and "hackers with
  fake accounts can connect if this is set to false" — [WEB minecraft.wiki server.properties](https://minecraft.wiki/w/Server.properties).
- Player data: the format is "used within level.dat files to store the state of the singleplayer
  player, which overrides any <player>.dat files with the same name as the singleplayer player";
  "Player data files are now named by UUID instead of by Username" (1.7.6-pre1) — [WEB minecraft.wiki Player.dat format](https://minecraft.wiki/w/Player.dat_format).
- 26.1 Snapshot 6: "The Player tag in level.dat has been replaced with a singleplayer_uuid tag"
  ("UUID of the player in singleplayer"), and `playerdata` moved to `players/data` (files
  `<uuid>.dat`) — [WEB minecraft.wiki Java Edition level format](https://minecraft.wiki/w/Java_Edition_level_format).
- Bedrock keeps players as keys in the world's LevelDB: `~local_player` for the host, `player_…`
  for others — [WEB minecraft.wiki Bedrock level format](https://minecraft.wiki/w/Bedrock_Edition_level_format) (as cited by [REPO research_notes/Persistence/save_design.md](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/save_design.md); not re-fetched).
- LAN: user bug reports say joining a vanilla "Open to LAN" world fails without Internet access
  (authentication servers unavailable), i.e. LAN joiners are authenticated online — [WEB MC-170460](https://bugs.mojang.com/browse/MC-170460), [WEB MC-268676](https://bugs-legacy.mojang.com/browse/MC-268676) (user reports, not an official statement). The OfflineLAN mod adds an online-mode toggle to the LAN screen and warns that with it off "External players' data will be identified with a locally generated UUID", so progress can be lost if the setting changes — [WEB Modrinth OfflineLAN](https://modrinth.com/mod/offlinelan) (third party).

**Luanti (Minetest)**
- `auth.sqlite`: tables `auth` (`id`, `name`, `password`, `last_login`) and `user_privileges`;
  password format `#1#<salt>#<verifier>`, "an RFC 2945 compatible SRP verifier"; `world.mt` keys
  `auth_backend` and `player_backend`; player data holds `name`, `position`, `pitch`, `yaw`, `hp` —
  [WEB luanti doc/world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md).
- Identity = player name + SRP password, registered on first login: with no auth entry and
  single player (or no default password) the client is offered `AUTH_MECHANISM_FIRST_SRP` and sets
  its own verifier, stored by `m_script->createAuth(playername, encpwd)` (trust on first use) —
  [WEB luanti src/network/serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp).
- Single player: the name `singleplayer` is reserved ("Or the "singleplayer" name to be used on
  regular servers" is refused), authentication is skipped for it ("skip authentication check for
  singleplayer world"), and "Do not allow multiple players in simple singleplayer mode" — same file.

**Vintage Story**
- One SQLite save per world with a `playerdata` table: `playerid` ("autogenerated, required by
  sqlite3"), `playeruid` ("UUID of the player"), `data`; "Each player that has logged into the
  server (or just the one player in single player) has a playerdata row"; example
  `PlayerUID: "6mkR85hnMVMvGjIY0hSWWj3+"` — [WEB VS wiki VCDBS format](https://wiki.vintagestory.at/Modding:VCDBS_format).
- `VerifyPlayerAuth`: "If true, every time a player joins the server verifies if that player is a
  valid, logged in, registered buyer of the game"; `WhitelistMode` default is "On for dedicated
  servers, Off for singleplayer open to LAN servers" — [WEB VS wiki Server Config](https://wiki.vintagestory.at/index.php/Server_Config).

**Veloren**
- With an auth server: `let uuid = srv.validate(token).await?;` then the username is looked up from
  the UUID. Without one: "Username is expected", `let uuid = derive_uuid(username);` (a fixed-seed
  hash of the name); `pub fn derive_singleplayer_uuid() -> Uuid { derive_uuid("singleplayer") }` —
  [WEB veloren server/src/login_provider.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/login_provider.rs).
- Players are indexed by that UUID ("we must maintain the invariant that there is just one player
  per UUID!"); characters are separate rows selected by `character_id` after login — [WEB veloren server/src/sys/msg/register.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/msg/register.rs), [WEB character_screen.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/msg/character_screen.rs).
- Loading and saving run on background threads: `CharacterLoader` ("making requests to modify or
  load character data in a background thread", responses "polled on each server tick", a
  "non-blocking iterator") and `CharacterUpdater` (thread `persistence_updater`, one transaction
  per batch) — [WEB character_loader.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_loader.rs), [WEB character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs).

### Inferences
- The shared pattern maps directly onto the planned table: `(provider, subject) → PlayerId`, where
  provider is "account service", "offline name-derived", or "the local single player".
- Name-derived offline ids (Minecraft offline, Veloren without auth) are the industry's accepted
  "trusted network only" mode, with an explicit warning. A random secret stored by the client is
  strictly better than a name for the same cost (a name is public, a secret is not).
- Mojang's 26.1 move from "host player embedded in `level.dat`" to "the host is a normal player
  file, referenced by `singleplayer_uuid`" says the long-term shape is: the host is a row like any
  other player, plus a world-level pointer saying which row is the host.

### Gaps
- What Minecraft 26.1 does when a world whose `singleplayer_uuid` names account A is opened by
  account B (does B get A's character?) — not documented on the pages read.
- Vintage Story: how `PlayerUID` is produced (account service) and what happens with
  `VerifyPlayerAuth: false` was not found in primary sources (a forum post reports offline
  players still rejected; not used).
- Vanilla Minecraft source for LAN authentication was not read (only bug reports).

## 3. Identity options for this codebase, and which keeps `PlayerId` stable when accounts arrive

### Takeaway
Use a **server-allocated `PlayerId`** (per world, never reused) behind an **identity table**
`(provider, subject) → PlayerId`. The netcode `client_id` is a per-connection handle, never stored.
Providers today: `local_host` (single player and the host of a LAN world), `dev` (dev network
client, insecure, documented); at the LAN step: `lan_device` (a secret the client keeps in its
profile, trust on first use); with accounts: `account` (subject from the signed token user data).
Accounts then only add rows; existing `PlayerId`s and everything keyed on them (positions,
inventories, item journal, quotas) stay valid.

### Cited Findings
- Option A — netcode `client_id` as identity: chosen by the client under `Manual`; random per
  process by default for the dev client; constant 1 in solo; and lightyear expects the backend to
  "generate a new `client_id` for the user" per token — sources in §1. Not stable, not trusted.
- Option B — a locally generated, persisted id: the client already has a per-user config folder,
  `dirs::config_dir()` + `voxel-mmo/client.ron`, written atomically — [REPO crates/game_client/src/settings/disk.rs l.5, 45-54, 193](file:///D:/Developpment/voxel-mmo/crates/game_client/src/settings/disk.rs); `dirs` 7.0.0 is in `[workspace.dependencies]` — [REPO Cargo.toml](file:///D:/Developpment/voxel-mmo/Cargo.toml). A 32-byte secret can come from `try_generate_key()` (OsRng) with no new crate — §1. `blake3` 1.8.9 is already a workspace dependency (content hash) — [REPO Cargo.toml](file:///D:/Developpment/voxel-mmo/Cargo.toml).
- Option C — server-assigned `PlayerId` mapped from an external identity: the earlier persistence
  notes propose `players(player_id INTEGER PRIMARY KEY, auth_kind TEXT, auth_subject TEXT,
  UNIQUE(auth_kind, auth_subject), created_at, last_seen)` with `local_host`, `dev_client_id`,
  `account` — [REPO research_notes/Persistence/codebase_map.md §3](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/codebase_map.md). Vintage Story's `playerdata(playerid autogenerated, playeruid)` is the same split — §2.
- SQLite rowid reuse: without `AUTOINCREMENT`, "ROWIDs from previously deleted rows might be
  reused"; `AUTOINCREMENT` "prevent[s] the reuse of ROWIDs over the lifetime of the database", at
  "extra CPU, memory, disk space, and disk I/O overhead" — [WEB sqlite.org autoinc](https://www.sqlite.org/autoinc.html).
- Option D — the integrated-server host as a fixed local identity: Minecraft (pre-26.1 `level.dat`
  `Player`), Luanti (`singleplayer`), Veloren (`derive_singleplayer_uuid`), Bedrock
  (`~local_player`) all do this — §2.
- INV-10 / AGENTS item 9: "Network/persisted identifiers = our newtypes (`PlayerId`, `ItemId`,
  `ChunkPos`…), never `bevy::Entity`" — [REPO AGENTS.md](file:///D:/Developpment/voxel-mmo/AGENTS.md).

### Inferences
- **Two tables, not one**: `players(player_id INTEGER PRIMARY KEY AUTOINCREMENT, created_at,
  last_seen, pos…, yaw, flying, …)` and `player_identities(provider TEXT NOT NULL, subject BLOB NOT
  NULL, player_id NOT NULL REFERENCES players, created_at, PRIMARY KEY(provider, subject))`. One
  player may later have several identities (a LAN device identity linked to an account), which a
  single `players` row with one `(auth_kind, auth_subject)` cannot express without a migration.
  `AUTOINCREMENT` is worth its small cost here: player rows are created rarely, and a reused
  `PlayerId` would hand a deleted player's item journal and ledger rows (INV-23..27) to a new one.
- `PlayerId(i64)` or `(u64)` newtype in `game_protocol` (`game_persistence` may depend on it); no
  wire use in S4c, so no `PROTOCOL_VERSION` bump.
- A world-level pointer `world_meta.host_player_id` (or the `local_host` identity row) is the
  Minecraft 26.1 shape: the host is an ordinary player row.
- Subject encoding: store only what is needed to recognise the identity, never a usable secret:
  `local_host` → empty or constant subject; `dev` → the 8-byte `client_id`; `lan_device` →
  `blake3(secret)` (32 bytes); `account` → the account id from the token user data.
- Stability when accounts arrive: nothing keyed on `PlayerId` changes. A migration or an in-game
  "link this character to my account" adds an `('account', id) → PlayerId` row. A pure UUID-v4
  `PlayerId` (Option B as the key) would also be stable, but it makes the client the author of the
  primary key and must still be mapped once accounts exist; a server-allocated integer keeps the
  authority on the server (INV-01) and is compact in the item journal.
- The netcode `client_id` stays a session handle. For host-issued LAN tokens it may be set to the
  `PlayerId` (see §5) so netcode's "same `client_id` already connected" check also blocks double
  logins; it is still never read back as an identity from the token itself.

### Gaps
- Whether `PlayerId` should be global across worlds (a future account service) or per world: per
  world is what Vintage Story and Minecraft do (player files live in the world); a global id
  belongs to the future account service and maps in through `player_identities`. Owner decision.
- Display names: none today; out of S4c scope (no source needed).

## 4. Risks of trusting a client-supplied id, mitigations before X1, and what INV-01/02 imply

### Takeaway
A client-supplied id lets any LAN machine load, play and overwrite another player's save
(including the host's) and, once items exist, empty their inventory. Before X1 the acceptable
mitigations are: identity never taken from a game message; the host identified by its in-process
link, not by an id; LAN guests identified by a host-issued token carrying a server-chosen identity
after a trust-on-first-use secret check; the dev identity marked insecure and confined to `dev`
builds. Real authentication stays an X1 requirement (INV-20).

### Cited Findings
- INV-01: "The server is authoritative over all world state. The client sends intents and inputs,
  never states." INV-02: every client message is "validated (session, ownership, range, cooldown,
  state) before it touches state" — [REPO docs/INVARIANTS.md](file:///D:/Developpment/voxel-mmo/docs/INVARIANTS.md). Server rule: "the session bound to the connection (never an identifier supplied by the client)" — [REPO crates/game_server/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_server/AGENTS.md).
- INV-20: no server beyond the local network until X1; "Lifting X1 also requires real
  authentication (connect tokens) and keying the per-player quotas that are per connection today
  on `PlayerId` (modified-chunk quota `max_modified_chunks_per_client` …: a player reconnecting in
  a loop can fill the global cap …)" — [REPO docs/INVARIANTS.md](file:///D:/Developpment/voxel-mmo/docs/INVARIANTS.md).
- The dedicated server defaults to the public dev key, and the dev client picks its `client_id` —
  §1. "Tokens for LAN: the public `DEV_PRIVATE_KEY` means any LAN machine can forge tokens with
  any `client_id` (impersonation of the host's id included)" — [REPO research_notes/Integrated server solo and LAN/integrated_server.md §4](file:///D:/Developpment/voxel-mmo/research_notes/Integrated%20server%20solo%20and%20LAN/integrated_server.md).
- ADR 0018: LAN players receive a `ConnectToken` "issued by the host … The `client_id` is chosen by
  the host, never by the requester"; the hand-out service needs bounded reads, timeout, rate limit
  per source, private sources only; an access code "may gate the handing out of the token (point to
  be confirmed)" — [REPO docs/adr/0018](file:///D:/Developpment/voxel-mmo/docs/adr/0018-integrated-server-solo-and-lan.md).
- Industry precedent for the risk: Minecraft offline mode "hackers with fake accounts can connect"
  — [WEB server.properties](https://minecraft.wiki/w/Server.properties); offline servers rely on
  third-party auth plugins against username hijacking — [WEB Aternos forum](https://board.aternos.org/thread/88055-am-hacked/) (anecdotal). Luanti counters it with a per-name SRP verifier registered on first login (trust on first use) — [WEB serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp).
- The private connect token (and so its user data) is AEAD-encrypted and signed with the server
  key — [WEB netcode STANDARD.md](https://raw.githubusercontent.com/mas-bandwidth/netcode/main/STANDARD.md).

### Inferences
- Threat list before X1: (1) a LAN guest claims `client_id` 1 and gets the host's flight grant and,
  after S4c, the host's character (already noted by ADR 0018); (2) a dev client sets
  `VOXEL_CLIENT_ID` to another player's id and loads their save; (3) a guest who learns another
  guest's device secret (plaintext token hand-out on the LAN) becomes them.
- Mitigations, by step:
  - **S4c (solo + dev only)**: identity resolved only from the link (host marker) or from netcode's
    `RemoteId`; the `dev` provider is documented as forgeable, enabled only on servers that accept
    the dev key; never a "player id" field in any client message (INV-01).
  - **LAN step**: the host's identity no longer depends on `client_id` (link marker, §6); guests
    get tokens from the hand-out service only; the hand-out request carries a device secret, the
    host stores `blake3(secret)` on first sight (TOFU like Luanti's first SRP) and puts the
    resolved `PlayerId` (or the subject hash) into the token's user data and `client_id`; the
    game server reads it from `TokenUserData`. A host-shown access code (ADR 0018 open point) stops
    strangers on the LAN from creating identities at all.
  - The plaintext hand-out on a LAN is sniffable; acceptable under INV-20's "trusted LAN" rule
    and to be replaced by real accounts at X1. A challenge–response or SRP would remove it, at a
    cost not justified before accounts.
  - Per-player quotas (`max_modified_chunks_per_client`) move from `EditLimiter` (per connection)
    to the `PlayerId` record as soon as `PlayerId` exists: it closes the "reconnect in a loop"
    hole INV-20 names, for every provider except one that can mint unlimited identities (the
    `dev` provider and an un-gated TOFU), hence the access code.

### Gaps
- No primary source on how commercial games secure LAN-only identity without an online service
  (Minecraft LAN uses online auth; Luanti uses SRP passwords).

## 5. Duplicate logins of one identity: kick the old session or refuse the new, and the save

### Takeaway
Minecraft and Veloren **kick the old session** ("You have logged in from another location"),
Luanti **refuses the new one** (`SERVER_ACCESSDENIED_ALREADY_CONNECTED`). Veloren shows the save
interaction: the new login is deferred a tick so the old player is removed first, and a character
whose logout save is still pending cannot be loaded ("You have recently logged out, please wait a
few seconds and try again"). For us, lightyear 0.31.0 cannot cleanly disconnect one client
(#1812), so before X1: refuse the newcomer while the identity is online, and on a rejoin hold the
spawn until the previous session's save is confirmed (or serve it from the in-memory departing
snapshot).

### Cited Findings
- Veloren: when a UUID is already online the new login is pushed to `retries`, the old client is
  sent `DisconnectReason::Kicked("You have logged in from another location.")` and disconnected
  with `DisconnectReason::NewerLogin`; "We can't login the new client right now as the removal of
  the old client and player occurs later in the tick, so we instead setup the new login to be
  processed in the next tick" — [WEB veloren register.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/msg/register.rs).
- Veloren: logouts are queued by `add_pending_logout_update` ("will be persisted in the next batch
  update") in `pending_database_actions: HashMap<CharacterId, DatabaseAction>`, kept until
  `process_batch_completion`; `has_pending_database_action(character_id)` — [WEB character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs); selecting such a character answers "You have recently logged out, please wait a few seconds and try again" — [WEB character_screen.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/msg/character_screen.rs).
- Luanti: "If player is already connected, cancel" → `SERVER_ACCESSDENIED_ALREADY_CONNECTED`; a
  second check for two first-time registrations racing on one name ("Another client beat us to
  it") — [WEB serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp).
- Minecraft: the vanilla server's default is to drop the first session with "You logged in from
  another location"; a mod changes it to refuse the second ("This account is already connected to
  the server") — [WEB CurseForge DupePlayerBlock](https://www.curseforge.com/minecraft/mc-mods/dupeplayerblock) (third party); lag can make a client join twice and trigger it — [WEB MC-172541](https://bugs-legacy.mojang.com/browse/MC-172541) (not fetched: connection reset; title from search). The "Same Player Twice" duplication glitch (two clients as one player) is listed among Minecraft's outdated dupes — [WEB minecraft.wiki outdated duplication methods](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods) (as cited by [REPO save_design.md](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/save_design.md)).
- netcode: a second connection with a `client_id` already connected is ignored (`ClientIdInUse`,
  no `Denied` packet, the client times out) — [REG server.rs l.725-731](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/server.rs), [WEB STANDARD.md](https://raw.githubusercontent.com/mas-bandwidth/netcode/main/STANDARD.md).
- lightyear 0.31.0: "the host cannot kick a single client (#1812)" — [REPO docs/adr/0018](file:///D:/Developpment/voxel-mmo/docs/adr/0018-integrated-server-solo-and-lan.md), [REPO docs/INVARIANTS.md INV-20](file:///D:/Developpment/voxel-mmo/docs/INVARIANTS.md).
- The earlier notes recommend a write-back cache "so a player who reconnects before the save of
  its disconnect is committed gets the in-memory latest record (the "double load" dupe class of
  ADR 0024)" — [REPO codebase_map.md §2.5](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/codebase_map.md).

### Inferences
- **Refuse new** is the only policy implementable without a reliable per-client kick, and it is
  what netcode already does per `client_id`. Make it identity-level: an `OnlinePlayers`
  map `PlayerId → link` on the server; a second link resolving to an online `PlayerId` gets no
  player (and, on LAN, the hand-out service refuses to issue a token for an online identity, which
  needs no kick at all). Setting LAN tokens' `client_id` = `PlayerId` makes netcode enforce it too.
- **Kick old** (Minecraft, Veloren) is friendlier after a crash or a half-open connection (the
  old link lingers until netcode's `client_timeout_secs`, 3 s by default per ADR 0018). Revisit at
  X1 when lightyear can disconnect one client; it then needs Veloren's ordering: old player saved
  (snapshot taken) and despawned first, new one loaded from that snapshot one tick later.
- **Rejoin during the leave save**: keep the leaving player's snapshot in a `Departing` map until
  the writer confirms the request that carried it (the same "unconfirmed" idea S4b-6a uses for
  chunks: `ChunkSaves::is_unconfirmed`, [REPO crates/game_server/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_server/AGENTS.md)); a rejoin takes the snapshot from memory instead of reading the older row (no Veloren-style "wait a few seconds" refusal needed). After a halted writer, refuse the join (the save state is unknown), like Veloren's "recovering from an error".
- In single player the duplicate case cannot occur (`max_clients: 1`, one in-memory link).

### Gaps
- Vanilla Minecraft source for the kick order (save old, then load new) was not read.
- Bevy 0.20 ordering of lightyear's `SessionBased` despawn versus an `On<Remove, PlayerIdentity>`
  observer is still "verify for 0.20" in the earlier notes; not checked here.

## 6. The integrated-server host: identity in single player and after "open to LAN"

### Takeaway
Identify the host by **the link the `game` binary spawns itself** (the server-side mirror of the
in-memory crossbeam link), not by `client_id` 1. Mark that entity (`HostLink`) at spawn; the
session code resolves it to the `local_host` identity of the world. A UDP link is spawned by
lightyear when a datagram arrives and can never carry the marker, so no LAN guest can claim it,
whatever `client_id` its token holds. The host's player is an ordinary `players` row that the
world points to, as Minecraft 26.1 does with `singleplayer_uuid`.

### Cited Findings
- The integrated server spawns the mirror link with `world.spawn((LinkOf { endpoint: server },
  Link::default(), link))` — [REPO crates/game/src/integrated.rs l.268-275](file:///D:/Developpment/voxel-mmo/crates/game/src/integrated.rs); "a UDP server would spawn it when a new address writes to its socket" (same comment). UDP links are tagged `UdpLinkOfIO` — [REPO integrated_server.md §2](file:///D:/Developpment/voxel-mmo/research_notes/Integrated%20server%20solo%20and%20LAN/integrated_server.md).
- Today the host is recognised by `FlightPolicy.host = Some(PeerId::Netcode(LOCAL_CLIENT_ID))` —
  [REPO integrated.rs l.236-240](file:///D:/Developpment/voxel-mmo/crates/game/src/integrated.rs), [REPO session.rs](file:///D:/Developpment/voxel-mmo/crates/game_server/src/session.rs); ADR 0018 asks to replace that before LAN opens — §1.
- Minecraft: single-player state lived in `level.dat`'s `Player` tag, overriding a player file of
  the same name; since 26.1 snapshot 6 it is a `singleplayer_uuid` pointing at a player file —
  §2. Bedrock: `~local_player` key — §2. Luanti: the reserved `singleplayer` name, no auth, one
  client only — §2. Veloren: `derive_singleplayer_uuid()` — §2.
- Minecraft's integrated server: `openToLan(GameMode, boolean cheatsAllowed, int port)` "Opens a
  server for LAN connections. This is only supported on an integrated server" — [REPO integrated_server.md §1](file:///D:/Developpment/voxel-mmo/research_notes/Integrated%20server%20solo%20and%20LAN/integrated_server.md) (Yarn docs). The host keeps its local connection (inference in those notes).

### Inferences
- `HostLink` is unforgeable by construction (only code in the `game` binary inserts it) and works
  unchanged after "open to LAN" adds `ServerUdpIo` to the same server. `FlightPolicy.host` should
  key on it (or on the host's `PlayerId`) instead of `PeerId::Netcode(1)`.
- `local_host` is a property of the **world**, not of the machine: copying a world folder to
  another PC gives that PC's player the host character, like Minecraft's legacy `level.dat`
  `Player` and Luanti's `singleplayer`. This is the safe default for solo (a lost or reinstalled
  client profile never orphans a solo character). If the owner wants "my character follows me
  between my worlds on LAN" later, the host can additionally register its `lan_device` identity
  for the same `PlayerId` when the world is opened to LAN (two identity rows, one player).
- A dedicated server has no host; it never inserts `HostLink`, so no `local_host` identity is
  ever resolved there.

### Gaps
- Whether lightyear 0.31 lets a link entity spawned by user code carry extra components through
  `LinkStart` / netcode connection without them being removed: very likely (components are not
  touched), not tested.

## 7. Crate versions and dependencies

### Takeaway
No new dependency is needed for S4c: `PlayerId` is a server-allocated SQLite integer, secrets
come from `lightyear::netcode::try_generate_key()`, hashing from `blake3` (already a workspace
dependency), the client profile folder from `dirs`. `uuid` 1.29.3 is the newest release and is
already in `Cargo.lock`, but only as a transitive dependency of Bevy client crates; it is not in
`[workspace.dependencies]`.

### Cited Findings
- `uuid` newest/max version 1.29.3 (2026-11-17), Apache-2.0 OR MIT; previous 1.29.2 (2026-11-09),
  1.29.1 (2026-11-06) — [WEB crates.io API uuid](https://crates.io/api/v1/crates/uuid).
- `Cargo.lock` has `uuid` 1.29.3 (deps `getrandom` 0.4.3, `serde_core`, …), pulled by `accesskit`,
  `bevy_animation`, `bevy_asset`, `bevy_picking`, `bevy_reflect`, `bevy_reflect_derive`, `bevy_ui`,
  `bevy_world_serialization`, `gilrs`, `gilrs-core`; no workspace `Cargo.toml` names it — [REPO Cargo.lock](file:///D:/Developpment/voxel-mmo/Cargo.lock), [REPO Cargo.toml](file:///D:/Developpment/voxel-mmo/Cargo.toml). The persistence notes also record "no `uuid`" — [REPO codebase_map.md](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/codebase_map.md).
- `blake3` 1.8.9, `dirs` 7.0.0, `secrecy` 0.10.3 are in `[workspace.dependencies]` — [REPO Cargo.toml](file:///D:/Developpment/voxel-mmo/Cargo.toml).
- `try_generate_key()` → 32 random bytes from `OsRng` — [REG crypto.rs](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear_netcode-0.31.0/src/crypto.rs).

### Inferences
- Adding `uuid` (features `v4` or `v7`) would only be justified if `PlayerId` were client- or
  account-generated; with a server-allocated integer it is not needed. If an account service later
  hands out UUIDs, they go into `player_identities.subject` as 16 bytes, and `uuid` can be added
  then through `[workspace.dependencies]` (INV-14).
- Which `uuid` features Bevy enables (and so whether `v4`/`v7` would compile in for free) was not
  checked.

### Gaps
- `uuid` feature flags in the lockfile build and the `v7` API were not verified on docs.rs (not
  needed by the recommendation).

## 8. Recommendation for this codebase (S4c now, LAN and accounts later)

### Takeaway
S4c: add `PlayerId` (server-allocated, `AUTOINCREMENT`, per world), tables `players` and
`player_identities(provider, subject) → player_id`, a `HostLink` marker on the integrated server's
in-memory link resolving to `local_host`, and a `dev` provider keyed on the netcode `client_id`
(documented insecure). Resolve identity and load the record asynchronously in a pending-spawn
state; refuse a second session of an online identity; keep a departing snapshot until its save is
confirmed. LAN step: host-issued tokens whose `client_id` and user data carry the identity
resolved from a TOFU device secret. Accounts: an `account` provider, nothing else changes.

### Cited Findings
- Every building block is cited above: `TokenUserData` and `RemoteId` (§1), the mirror link spawn
  (§6), netcode `ClientIdInUse` (§5), Veloren's background loader/updater and pending-logout guard
  (§2, §5), SQLite `AUTOINCREMENT` (§3), INV-01/02/20 (§4), ADR 0003 l.90 and ADR 0018 (§1).
- The existing plan already wants the async request + `PendingSpawn` on the link, fitting ADR
  0012's pre-game `AwaitingContent → Ready` (N7) — [REPO codebase_map.md §2.5 and S4c](file:///D:/Developpment/voxel-mmo/research_notes/Persistence/codebase_map.md); the server's tick reaches the database only through `WorldDatabase::try_send`, replies drained in `First` (INV-09) — [REPO crates/game_server/AGENTS.md](file:///D:/Developpment/voxel-mmo/crates/game_server/AGENTS.md).

### Inferences
1. **Types**: `PlayerId(i64)` in `game_protocol` (no wire use yet, no protocol bump);
   `IdentityKey { provider: IdentityProvider, subject: SmallVec/[u8; ≤32] }` server side only;
   `IdentityProvider` an enum stored as text (`local_host`, `dev`; later `lan_device`, `account`;
   new variants appended).
2. **Schema** (new migration, never edit a committed one):
   `players(player_id INTEGER PRIMARY KEY AUTOINCREMENT, created_at, last_seen, pos_x, pos_y,
   pos_z, yaw, flying, modified_chunks_quota_used, …)`;
   `player_identities(provider TEXT NOT NULL, subject BLOB NOT NULL, player_id INTEGER NOT NULL
   REFERENCES players(player_id), created_at, PRIMARY KEY(provider, subject))`;
   optionally `world_meta.host_player_id`. "Resolve or create" is one writer request in one
   transaction (lookup, insert both rows if absent, return the record), so two racing first
   logins cannot create two players (Luanti's "Another client beat us to it" case).
3. **Who the link is** (in `session.rs`, at `Add<Connected>`, never from a message): `HostLink`
   present → `(local_host, [])`; else the server's identity mode decides: dedicated server with the
   dev key → `(dev, client_id.to_le_bytes())` with a start-up `warn` that identities are forgeable;
   later LAN → read `TokenUserData`. A link with no acceptable identity gets no player (counted,
   `debug` log; it times out since a per-client kick is not reliable in 0.31.0).
4. **Flight**: `FlightPolicy.host` keyed on the host link / host `PlayerId`, not on
   `PeerId::Netcode(1)`; the `game` binary still passes `client_id` 1 but nothing trusts it.
5. **Load without blocking the tick**: `PendingSpawn { request }` on the link, the writer/reader
   answers, the spawn system creates the player at the saved position (validated: in world, not
   inside a now-solid block, else nudge up or spawn point) or at `SpawnPoint` for a new player.
   A timeout or a database error refuses the join (never spawn a fresh player over an unreadable
   record: same rule as "never generate over a saved chunk").
6. **Duplicates**: `OnlinePlayers: BTreeMap<PlayerId, Entity>`; a link resolving to an online id
   gets no player. `Departing: BTreeMap<PlayerId, (snapshot, request)>` until the writer confirms;
   a rejoin uses the snapshot. Kick-old waits for X1 (#1812).
7. **Quotas**: `max_modified_chunks_per_client` counted on the `PlayerId` record (INV-20).
8. **Dev client**: keep `VOXEL_CLIENT_ID`; consider persisting a random id in the client profile
   so a dev player keeps its save between runs (today every run is a new player: a new `players`
   row per run, harmless but noisy). Owner decision.
9. **Tests** (headless, `tests/connection.rs` harness): the host link resolves to `local_host`
   whatever its `client_id`; a link with `client_id` 1 but no `HostLink` is not the host; two dev
   ids give two players; same dev id after reconnect gives the same player; a second link of an
   online identity gets no player; a rejoin during an unconfirmed leave save gets the latest
   position; resolve-or-create is idempotent under two concurrent requests.
10. **Docs**: ADR 0018 amendment (host identity by link), an ADR or ADR 0006 amendment for the
    identity table and providers, `GLOSSARY.md` (`PlayerId`, identity provider, host link),
    `crates/game_server/AGENTS.md` session section.

### Gaps
- Owner decisions: `PlayerId` per world vs global; whether the dev client persists its id;
  whether the LAN hand-out requires an access code; whether the host also registers a
  `lan_device` identity.
- Not verified: Bevy 0.20 observer order (`Add<Connected>` sees `TokenUserData`; save observer
  versus lightyear's `SessionBased` despawn); lightyear 0.31 keeping a user component on a
  user-spawned crossbeam link.
