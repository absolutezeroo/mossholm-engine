---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-12
decision-makers: the owner
consulted: Claude Code (research `reports/Command system and roles.md`, conversation of 2026-12-12)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0031: Commands, capabilities and ranked roles, noclip and spectator

> Amended by ADR 0099 (proposed, 2026-12-27): there is no closed `GameMode`. A mode is a pack's file of rules, `PlayerMode` its number on each player; a world that allows cheats no longer makes blocks free, it allows commands. Hiding a spectator from the others is still to be made.

## Context and problem statement

Step D5 of `docs/ROADMAP.md`: a command system, roles and a true noclip. Today flight is the only granted ability (ADR 0026: `FlightPolicy`, set once at spawn from the link's identity), there is no way for a host or an admin to act on the world or on players, and ADR 0029 (servers up to 1000 players, solo and LAN co-op) needs moderation and an operator bootstrap before dedicated servers open past the LAN (X1). Commands will also be the first way server-side Wasm mods (ADR 0013) expose features. The research (`reports/Command system and roles.md`, notes in `research_notes/Command system and roles/`) compared Minecraft's Brigadier, Luanti, Vintage Story, LuckPerms, Factorio, Valheim and Rust, read this codebase, and found six traps in it.

## Decision drivers

- Server authority (INV-01, INV-02): the client sends intents; every command is checked on the server, which also decides who may run it.
- Protocol stability: commands, including mod commands, must not change the wire format each time they are added (postcard has no schema evolution, ADR 0004).
- No privilege escalation by construction, and permission changes applied live.
- Deterministic prediction kept (INV-05): noclip and spectator go through the shared simulation, granted like flight.
- Realistic survival (ADR 0029): cheats are a choice made when a world is created, visible afterwards.

## Considered options

1. **Wire**: (a) the raw command line, bounded, parsed on the server; (b) a structured, pre-parsed intent per command; (c) a Brigadier-style command graph sent to clients.
2. **Parser**: (a) hand-written tokenizer with spans and a data registry of command specs; (b) azalea-brigadier 0.16.0+mc26.1 (MIT, follows Minecraft releases; verified on crates.io 2026-12-12); (c) clap 4.6.10 with `multicall` (terminal-styled errors without positions, no schema for completion).
3. **Permissions**: (a) Minecraft's numeric levels 0 to 4; (b) LuckPerms-style nodes with deny, wildcards and weights; (c) additive named capabilities bundled into ranked roles.
4. **Spectator**: (a) one more field of `MoveAbilities`; (b) a `GameMode` component.

## Decision

Options **1a, 2a, 3c, 4b**, with the owner's answers of 2026-12-12 and the research's recommendations for the rest.

> Summary: in the context of an authoritative voxel survival sandbox whose servers will host from one to 1000 players and later Wasm mods, facing the need for commands and moderation without wire churn or privilege escalation, we choose a raw bounded command line parsed by a hand-written server registry, additive capabilities in ranked roles with a runtime owner, and noclip and spectator granted like flight, to achieve a stable protocol and safe live permissions, accepting a hand-written parser and a new protocol version per wire step.

### Commands

- The client sends `Command { line }`: a UTF-8 line without the leading `/`, at most `max_command_bytes` (default 256, ceiling 512, `server.ron`), on a reliable channel. The server answers `CommandReply { request_id, outcome }`: success with a message key and arguments (localisation later), or a `CommandErrorKind` (append-only enum) with the byte span of the failing argument. A command the issuer may not run answers exactly like an unknown one (no discovery of privileged commands).
- The issuer comes from the link (its player and identity), never from the line (INV-28). Commands are rate limited per connection with a token bucket counted in ticks (settings in `server.ron`), failures counted, past a threshold dropped then the link quarantined (no single-client disconnect before X1, #1812).
- Server side: a hand-written tokenizer returning spans, `CommandSpec`/`ArgSpec` data (a small closed set of argument kinds), a `CommandRegistry` resource filled through an `App` extension, each handler a Bevy one-shot system run by one exclusive dispatcher (`World::run_system_with`, whose result builds the reply). The same spec generates `/help` and, later, completion data, and is what a Wasm mod registers. The dedicated server's stdin console feeds the same registry as the owner.
- Completion, first phase: the list of command names (and usage) the player may run, sent on join and when its capabilities change; client-side completion of names only. No grammar graph on the wire.
- Chat comes later, in the same client field (a line without `/`), with its own moderation step.

### Capabilities and roles

- A capability is a namespaced id (`core.build`, `core.fly`, `core.noclip`, `core.kick`, `core.role.assign`, `mymod.warp.use`), registered at start-up by the engine and server-side mods with a description, its default roles and a `cheat` flag. Capabilities only add rights; no deny, no user-facing wildcard.
- A role is validated config data (ADR 0020 layers): id, rank (`i32`, gaps of 100), capabilities, an optional single parent, later quotas (fly speed, land claims). Built in: `visitor` (-100), `player` (0), `moderator` (200), `admin` (900, receives every capability, mods' included), and the implicit `owner`, never assignable in game.
- Five rules, the only behaviour: assign a role only below one's own rank; grant a single capability only if held, with the grant capability; act on (kick, ban, revoke, teleport) only players of strictly lower rank; nobody changes their own grants; the owner is changed only from the console or the config.
- Owner and bootstrap: solo and LAN, the host (`HostLink`, `local_host`) is the owner at runtime, never stored; dedicated, the local stdin console is the owner, and `server.ron` lists initial admins by `PlayerId`, never by display name. Default role `player` for dedicated servers and LAN guests, `dev_client` included (its unbounded player creation stays an X1 item). A LAN guest's grants last for the session unless the host chooses "remember this guest" (stored by its player). Whitelists are a later decision.
- **An identity anybody can claim gives no right** (amendment of 2026-12-23, full audit A21). A dedicated server on a LAN address with the public development key accepts anybody as any `dev_client`: the listed admins, and the roles and grants an earlier run stored, were there for the taking. Such a server refuses to start when `server.ron` lists admins, and a `dev_client` there has the default role at most (a lower stored role still counts); nothing is deleted, and the stored rows count again once the server has a key of its own. The console stays the owner. Refusing to start for stored rows too was not kept: it would need the world opened to say so, and a world played on the machine alone could no longer be shown on the LAN.
- Persistence: assignments and per-player capability overrides (only within what the grantor holds, with an optional `expires_at`) are rows of `world.sqlite`, none for players on the default role; each change writes an append-only `permission_audit` row in the same transaction. Other privileged commands are audited through `tracing` (player id, command, outcome; never an address nor the raw line at `info`). Capability ids no longer registered stay inert and are reported once at start-up.
- At runtime each online player's effective capabilities are a bitset (ids assigned at load), checked in O(1); a change recomputes it, applies at once and sends `CapabilitiesChanged`. `FlightPolicy` folds into this model: `core.fly` and a per-role `max_fly_speed` quota.

### Cheats (owner's answer)

- "Allow cheats" is chosen when a world is created (New world screen) and written in `world.ron` (written once, ADR 0020 amendment). Capabilities flagged `cheat` count only where it allows them, for everyone, the host included. Worlds created before this ADR have no field and read as allowed (today the host may always fly).
- The world database records that a cheat was used (`world_meta`); the world list shows it.

### Noclip and spectator (amends ADR 0026)

- Noclip: a capability, `MoveAbilities.noclip` (field appended), and a held bit in a new trailing `MoveInput.modes: u8` (the eight `buttons` bits are taken). The simulation honours it only with the ability and while flying (Luanti's rule); `move_aabb` then skips `SOLID` blocks only, the world's border and unknown chunks still stop the player (no outrunning generation). While the player's box overlaps solids and the ability holds, noclip stays on (no entombing when the key is released); when the ability is revoked inside blocks, the server rescues the player in the same tick through `placement::place` (lift or spawn point). Granted from `/noclip`; a client key is a later decision.
- Spectator: a replicated, predicted `GameMode { Survival, Spectator }` component set by the server only (`/spectate`, a capability), never by a client bit. It forces fly and noclip in the simulation, forbids edits (`EditRejection::Spectator`; the client skips edit prediction), leaves the player's body out of the edit checks' body list (which would reveal it), and hides it through a replication visibility filter (`Presence`, on every player from spawn: a missing filter hides an entity) from everyone but other spectators and holders of `core.see_hidden`.
- The mode is saved with the player (new migration, a committed one is never edited); on rejoin, a player saved in noclip or spectator skips the inside-blocks check only if its grant still holds (the grant is the policy's, never the row's, ADR 0026 and S4c-8).

### Consequences

- Positive: commands and mod commands never change the wire; escalation rules are tested pure functions; permission changes are live; grants survive the move to accounts (the subject is `PlayerId`); noclip and spectator stay deterministic and need no new validation path.
- Negative: a hand-written parser to maintain; several protocol versions (D5-3, D5-8, D5-9, D5-10, or fewer if grouped); the client cannot validate a command before sending it (errors come back from the server); the five traps found in the code (input bits, entombing, rejoin placement, the edit body list, the missing filter) must each be a failing test first. A sixth, client-side: the console's Escape must be handled before `toggle_pause`.
- For the code: new `game_server` modules (`command/`, `roles/`), messages in `game_protocol`, a migration in `game_persistence`, `GameMode` and noclip in `game_sim`, a console in `game_client`, `debug_remote` methods to type into it (`game/key text`, `game/console`). Branches D5-1 to D5-10 of the report, each under about 400 lines, reviewed by `reviewer`.

### Confirmation

- Tests: tokenizer and parser proptests (never panics, spans on char boundaries); one test per escalation rule and per refusal, each mutation-checked; server handler tests per refusal over the in-memory link; prediction tests for noclip (no divergence; a client holding the bit without the grant moves as before); the five traps as failing tests first; a client console test with real `KeyboardInput` events and a real window (`docs/PITFALLS.md` section 6), and a real-binary check typing a command through `game/key`.
- Questioned if: a mod needs argument kinds the closed set cannot express (then the spec grows, still server-side), or permission checks show in the 1000-player load test (LT).

## Pros and cons of the options

- **1b structured intents**: typed on the wire, but every new command or mod command changes the protocol. **1c graph on the wire**: rich completion, but parser ids become wire schema, an unknown one breaks the packet, and every permission change costs a resend (Minecraft's known issues).
- **2b azalea-brigadier**: a proven design, but releases follow Minecraft, nodes are `Arc<RwLock<…>>`, and its error positions are not verified. **2c clap**: robust, but no positions, no completion schema, a large binary cost.
- **3a numeric levels**: cannot say "may kick but not give" and let a level-3 operator mint a level-4 one. **3b LuckPerms nodes**: deny and weights mainly resolve conflicts between groups, which an additive model avoids; opt-in escalation rules are a known trap.
- **4a spectator in `MoveAbilities`**: simpler, but mixes movement with visibility and edit rights; a `GameMode` leaves room for later modes.

## Open points and references

- A client key for noclip (F-keys and WASD/ZQSD, Space, Shift, Ctrl are taken), the spectator speed cap and a "spectators generate chunks" switch: later, measured with `cargo xtask fly-bench`.
- Whitelists, temporary bans' storage, a one-time "claim owner" token for headless installs: later.
- Not verified: azalea-brigadier's error variants; Bevy 0.20's `SystemHandle`; the visibility filter when a player gains `core.see_hidden` later; how `/` arrives from an AZERTY keyboard.
- References: `reports/Command system and roles.md` and its notes; ADR 0004, 0013, 0018, 0020, 0026, 0029.
