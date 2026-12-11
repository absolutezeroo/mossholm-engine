# Player persistence S4c: dupe, rollback and consistency risks, and what S4c must fix now so I2 needs no rework

Scope: step S4c (`PlayerId`, identity table, position / look / abilities loaded without blocking the tick, saved on leave and on an interval; `docs/ROADMAP.md`) looked at through the duplication bugs that player-versus-world save timing has caused elsewhere, so that step I2 (inventory persistence, ADR 0024, INV-23 to INV-27) only *adds* item rows to the transaction S4c defines. Research date: 2026-12-11.

Builds on, and does not repeat: `research_notes/Item system/inventory_persistence.md` Q2 (five dupe root causes; Minecraft wiki "outdated methods", PocketMine GHSA-f9jp-856v-8642, OSRS server crash glitch, RSC party hat, MUnique/OpenMU, TrinityCore trade transaction, Veloren `has_pending_database_action`, Stripe idempotency), `research_notes/Persistence/save_design.md` §4 (what player data to save, when, host identity) and §6 (shutdown order, loss budget, kill tests), `reports/Chunk persistence S4b.md` and `reports/Chunk loads and server shutdown.md` (tick batch transaction, unconfirmed map, `FinalSave`). Sources already cited there are re-cited here only where a new conclusion rests on them, and marked "(via Item system notes)".

Tagging: a claim with a link is sourced; **[inference]** is my reasoning; **[unverified]** was not confirmed in a primary source during this pass; **[repo]** is a fact read in this repository today.

---

## Q1. Catalogue of dupe classes caused by persistence timing

### Takeaway
Four timing classes recur, all with primary or first-hand evidence: (A) **split-write** (world/container saved, player not, or the reverse: Minecraft MC-25488, the oversized-chunk "book/chunk ban" dupe, Luanti's separate stores), (B) **duplicate session** (one identity live twice: Minecraft MC-37586 ghost players, MU Online, Roblox's motivation for session locks), (C) **crash rollback of independently saved owners** (OSRS 2019 crash glitch: trade, then crash, the giver rolls back and the receiver does not), (D) **reconnect / kick before save** (stale read of a save not yet written: Paper #492 kick dupe, MU Online "saves after a connection closes"). Class C is the same root as A seen across two players; class D is the same root as B seen across time.

### Cited Findings

**Class A: split-write (two durable stores written at different times)**
- Minecraft MC-25488 "Items can be deleted/duplicated on a server crash" (1.6.2, 2013): "The server doesn't sync transactions between players and chests. This way it is possible that items can get deleted or even duplicated." Repro: put items in a chest, stop the server cleanly, take the items out, SIGKILL the server, restart: duplicated. The reporter: "This is a simple transaction-unsafe problem … Ideally it must be ensured that every change on a storage (inventory, chest, world, etc.) which also changes another storage is saved in a transaction-safe way (committing)." Resolved **Invalid**; a commenter: "the information isn't written to the disk because the process logically can't do this anymore." Mojang never treated cross-store atomicity as a bug. — [Mojira MC-25488](https://mojira.dev/MC-25488) [primary bug tracker mirror]
- The "chunk ban" / "book dupe" (an oversized chunk that cannot be saved while the player file is): Paper patch "Allow Saving of Oversized Chunks" (Aikar, 2019-02-15): "The Minecraft World Region File format has a hard cap of 1MB per chunk … This limit can be reached fairly easily with books, resulting in the chunk being unable to save to the world. Worse off, is that nothing printed when this occured, and silently performed a chunk rollback on next load. This leads to security risk with duplication and is being actively exploited." The fix spills large entities and tile entities to a side file and merges them on load. — [Paper patch 0333](https://ayakael.net/mirrors/papermc/raw/commit/b3cc88799f83500b0d4277a46818e422a6a623f6/Spigot-Server-Patches/0333-Allow-Saving-of-Oversized-Chunks.patch) [primary, Paper source mirror]; same exploit described on Forge forums as "duplicates items by overloading (>1MB) a chunk and thus not saving edited data" — [Forge forums 70018](https://forums.minecraftforge.net/topic/70018-book-duplication-bug-chunk-overload) [secondary]
- Minecraft wiki "outdated methods": Alt+F4 method, chunk memory overflow, "Dropped Items" relog, Bedrock "Dirt Chest" — all save timing between two stores (via Item system notes) — [Minecraft Wiki](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods)
- Luanti keeps map and players in **separate stores with independently chosen backends**: `world.mt` has `backend = sqlite3` "which DB backend to use for blocks (sqlite3, dummy, leveldb, redis, postgresql)" and `player_backend = sqlite3` "which DB backend to use for player data"; the world folder lists `map.sqlite` and `players/` separately. — [Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md) [primary]
- Luanti saves them **one after the other**, not atomically: in `Server::AsyncRunStep`, under "// Save map, players and auth stuff", every `server_map_save_interval`: `m_env->getMap().save(MOD_STATE_WRITE_NEEDED);` then `m_env->saveLoadedPlayers();` then `m_env->saveMeta();`. Shutdown: "Saving players" (`saveLoadedPlayers`), kick, `saveLoadedPlayers(true)`, `deactivateBlocksAndObjects`, `saveMeta`, then `delete m_env` ("this also deletes and saves the map"). `DeleteClient` (a player leaving) contains no explicit save call in the part read. — [Luanti server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp) [primary; only the first 100,000 characters were read, so a leave-time save elsewhere is **[unverified]**]. `saveLoadedPlayers` saves a player only if `force || player->checkModified() || …`. — [Luanti serverenvironment.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary]
- I found **no Luanti GitHub issue** documenting a dupe caused by this split; search returned none [gap, not a proof of absence].

**Class B: duplicate session (the same identity loaded twice)**
- Minecraft MC-37586 "Ghost Players in Multiplayer / Item Duplication" (1.7.2 to 1.8.8; fix versions listed 14w30c, 1.8.1-pre4): a timed-out player stays in the world as a "ghost" that "is able to take damage as if it were a normal player"; the player rejoins and gets a second instance loaded from the save; killing the ghost drops its items: "Then I lagged out, rejoined, and I still had the 8 diamonds … So we ended up with 15 diamonds through the lag." A 2014 comment: "the server allows multiple instances of the same player (with the same UUID) to exist inside the game at the same time." Grum (Mojang, quoted from MC-66611): "That is how timeouts work, the server thinks you are still there until it doesn't anymore." — [Mojira MC-37586](https://mojira.dev/MC-37586) [primary mirror]; duplicate MC-68951: "you have to wait for your duped player to leave before it is possible to reconnect" — [Mojira MC-68951](https://mojira.dev/MC-68951)
- Paper's `PlayerList.disconnectAllPlayersWithProfile` disconnects every existing session with the same UUID (or name, behind a proxy) with `DUPLICATE_LOGIN_DISCONNECT_MESSAGE`; `remove(player)` calls `this.save(player)` and only then `removePlayerImmediately`, and removes the `playersByUUID` entry only `if (serverPlayer == player)` (so the old session's teardown cannot remove the new one); `saveAll` is forced onto the main thread (`MCUtil.ensureMain("Save Players", …)`). — [Paper PlayerList.java.patch](https://raw.githubusercontent.com/PaperMC/Paper/main/paper-server/patches/sources/net/minecraft/server/players/PlayerList.java.patch) [primary]. Whether the old session's save completes before the new session's file is read is **[unverified]** from the excerpt (the call site was not visible); the synchronous main-thread save makes it likely [inference].
- Luanti refuses a second live player of one name as a hard assertion: `FATAL_ERROR_IF(getPlayer(player->getName(), true), "Player name not unique");` — [Luanti serverenvironment.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary]
- MU Online (OpenMU): an account could be logged in twice; fix "One account can only be connected to one server at the same time" (via Item system notes) — [MUnique](https://munique.net/item-duplication-exploits/)
- Roblox ProfileService exists because of this class across servers: "session-locking is essential to keeping your data protected from multiple server editing"; without it, "a potential cause of item loss or item duplication loopholes". — [ProfileService docs](https://madstudioroblox.github.io/ProfileService/) [primary, library docs]

**Class C: crash rollback of independently saved owners**
- OSRS "Server crash glitch" (26–27 Nov 2019): after a crash players revert to their save from "15 minutes ago, or their last logout"; coins traded to another account, giver logged out, crash forced: giver reverted, receiver kept the coins (via Item system notes). — [OSRS Wiki](https://oldschool.runescape.wiki/w/Server_crash_glitch) [wiki]
- TrinityCore saves **both** traders' inventory and gold in one transaction after a trade ("desynchronized with the other saves here") (via Item system notes). — [TradeHandler.cpp](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/game/Handlers/TradeHandler.cpp) [primary]
- Diablo II Battle.net: dupes were commonly obtained by "intentionally causing the game or entire servers to crash" — [Blizzard D2R forum thread](https://us.forums.blizzard.com/en/d2r/t/the-original-d2-experience-dupes/146884) [player forum, anecdotal]; Blizzard's 2002 Q&A gives no mechanism but the remediation: "Character files were scanned for duplicated items. All duplicate items but one were deleted", and PlanetDiablo's note says each item carries "an invisible, unique identifier" — [PlanetDiablo: Blizzard duping Q&A](https://gamespy-archives.quaddicted.com/sites/www.planetdiablo.com/features/articles/dupeqa/index.html) [Blizzard answers primary; the identifier note is the site's]. Open Battle.net and single-player D2 characters were local `.d2s` files — [Blizzard support 34724](https://support.blizzard.com/th/article/34724) [primary], the classic case of a client-held save.

**Class D: reconnect or kick before the save (stale read)**
- Paper #492 "Item Duplication" (2016): with two clients, drop an item at the moment the server is disconnecting client 1 (kick), reconnect: duplicated; "Works best on servers that have a low TPS"; reporter's hypothesis: "player save files aren't registering the drop before being loaded up by client". Closed after a PR that stopped kicking in that path (no save-order fix documented). — [Paper #492](https://github.com/PaperMC/Paper/issues/492) [primary issue; root cause unconfirmed]
- MU Online: forced server changes let a stale session overwrite newer data "because the server saves the account data after a connection closes" (via Item system notes). — [MUnique](https://munique.net/item-duplication-exploits/)
- Veloren blocks reloading a character while `has_pending_database_action` (via Item system notes). — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs) [primary]
- PocketMine GHSA-f9jp-856v-8642: a player killed while disconnecting drops loot, then logs back in with the original items (leaving-entity class, overlaps D) (via Item system notes).

### Inferences
- [inference] All four classes need **two copies** of a value that are allowed to disagree durably: two files (A), two live entities (B), two snapshot times (C), or a write and a read racing (D). The design target for S4c is therefore: one durable store, one writer, one ordering, one live copy per identity, and reads that cannot see a state older than what the server already acted on.
- [inference] The oversized-chunk case adds a rule the S4b code already follows: **a save that cannot be written must stop the world from changing, never be skipped silently**. Paper's bug was the silent rollback. Ours: an edit that cannot be journaled halts the saves and refuses edits [repo: `crates/game_server/AGENTS.md`, chunk saves]. S4c must extend the same halt to player saves (Q6).
- [inference] Class C is weaponisable when an attacker can crash the server. lightyear 0.31.0 has known client-triggerable memory exhaustion (#1808/#1815, INV-20) [repo: `docs/INVARIANTS.md` INV-20]: until X1, crash timing is something a LAN guest could choose, so "a crash gives no dupe" must hold by construction, not by luck.

### Gaps
- No primary Luanti, WoW (retail) or EVE postmortem tying a dupe to save timing was found. The two CCP dev blogs reached ([CARBON inventory part 2](https://www.eveonline.com/article/inventory-corification-part-2-creation-of-carbon-inventory), 2011: "toughen up some of the item transfer mechanisms to counter specific item transfer exploits"; ["Srsly, which one is the original?"](https://www.eveonline.com/news/view/srsly-which-one-is-the-original-1), about blueprint singletons) give no mechanism. EVE's 2010 incident was the opposite failure: a script **recycling item ids** left new items without ids, "up to 114,000 items" lost — [Engadget 2010](https://www.engadget.com/2010-05-07-eve-database-issue-causes-thousands-of-items-to-go-missing.html) [secondary], which supports INV-25 (never reuse ids).
- No technical TrinityCore/AzerothCore issue on a logout-save versus login-load race was found.

---

## Q2. Which mechanism prevents each class

### Takeaway
Map each class to one mechanism the project already has or S4c adds: A → **one SQLite file, one transaction per tick for chunks + players (+ items in I2)**; B → **one live session per `PlayerId` with an old-session save fence** (in-memory state machine; the OS `world.lock` already fences processes); C → **consistent prefix** (all owners in the same ordered transactions, never per-player snapshots of tradable state); D → **read-your-writes**: a player is loaded only after the writer confirmed the request carrying their last save (the chunk side's unconfirmed map, applied to players). A monotonic **session generation** checked in SQL is a cheap second line of defence (a fencing token); idempotent request keys matter for trades (I3+), not S4c.

### Cited Findings
- SQLite: one transaction is atomic across all tables of one file. Across **attached** files it is not, in WAL mode: "Transactions involving multiple attached databases are atomic, assuming that the main database is not ':memory:' and the journal_mode is not WAL. If … the journal_mode is WAL, then transactions continue to be atomic within each individual database file. But if the host computer crashes in the middle of a COMMIT where two or more database files are updated, some of those files might get the changes where others might not." — [SQLite ATTACH](https://www.sqlite.org/lang_attach.html) [primary]. The world database runs WAL [repo: `crates/game_persistence/AGENTS.md`].
- Fencing tokens: a lock service hands out "a number that increases" with each grant; "Client 1 acquires the lease and gets a token of 33, but then it goes into a long pause and the lease expires"; client 2 writes with 34; when client 1 resumes, the storage "rejects the request with token 33". — [Kleppmann, How to do distributed locking](https://martin.kleppmann.com/2016/02/08/how-to-do-distributed-locking.html) [primary]
- ProfileService's fence on the old holder: once a profile is "released remotely" (another server force-loaded it), `Profile.Data` "will no longer be saved", and "After Profile:ListenToRelease() is triggered, it is too late to change Profile.Data for the final time"; the docs recommend kicking the player then. Dead sessions (a crashed server's lock) need "ForceLoad"/"Steal". Auto-save runs "(less than 30 seconds)". — [ProfileService API](https://madstudioroblox.github.io/ProfileService/api/) [primary]
- Stop-the-world snapshot as the alternative to a journal: ServUO's `World.Save` calls `NetState.FlushAll()` and `NetState.Pause()` before saving, and its safety log warns of adds/deletes during a save: "This action could cause inconsistent state." — [ServUO World.cs](https://raw.githubusercontent.com/ServUO/ServUO/master/Server/World.cs) [primary]
- Veloren: pending save blocks reload; on a failed batch it disconnects all clients and skips further persistence (via Item system notes). — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs)
- Unique item ids as the detection layer: Blizzard deleted "all duplicate items but one" after scanning (D2, 2002) — [PlanetDiablo Q&A](https://gamespy-archives.quaddicted.com/sites/www.planetdiablo.com/features/articles/dupeqa/index.html); RSC party hat: no traceable ids, no rollback possible (via Item system notes).
- Idempotent retries (Stripe keys) (via Item system notes). — [Stripe](https://stripe.com/blog/idempotency)
- Already in place [repo]: `world.lock` via `File::try_lock`, one process per world (INV-22); a single writer, FIFO, one `BEGIN IMMEDIATE` transaction per `CommitTick`; the unconfirmed map clears a chunk only on the reply of the request carrying its latest save; an unconfirmed chunk is never unloaded nor loaded back; a failed commit halts the journal (`DbError::JournalHalted`) and refuses edits (`crates/game_persistence/AGENTS.md`, `crates/game_server/AGENTS.md`).

### Inferences
| Class | Mechanism (S4c) | Why it is enough here | Defence in depth |
|---|---|---|---|
| A split-write | Player rows in `world.sqlite` only, written only inside `CommitTick`, never in an attached or second file, never by a second request type with its own transaction for the same tick's state | One transaction per tick is atomic for every row it touches; ATTACH in WAL is not | Kill tests whose oracle covers chunks **and** players at the same `N` |
| B duplicate session | `Sessions` resource: `BTreeMap<PlayerId, SessionState>` with `Joining { after: RequestId }`, `Online(Entity)`, `Leaving { save: RequestId }`; at most one entity per `PlayerId`; a second login of an `Online`/`Leaving` id kicks the old (Minecraft model) or is refused, and waits | One process per world (`world.lock`), so no cross-process lock table is needed (ProfileService needs one because many servers share a store) | `session_gen` in the `player` row, bumped in the join's batch, checked by every save (`WHERE player_id = ? AND session_gen = ?`, `rows_affected == 1`, else halt): a fencing token in the project's existing "expected state" style |
| C crash rollback | Everything tradable (items, currency, from I2) moves through the per-tick journal; the player row never holds tradable state | A crash returns the **whole** world to the end of a committed tick: no owner can roll back alone | The `item_events` ledger and unique `ItemId` (INV-25) to detect anything that slips through |
| D stale read | A join reads the `player` row (and, from I2, its items) only after the tick has received the confirmation of the request that carried that player's last save; the read starts after that confirmation (a WAL reader sees every commit before its read transaction began) | Same rule and same `RequestId` bookkeeping as the chunks' unconfirmed map | Test with the writer stalled by a lock held elsewhere (the existing S4b technique) |
- [inference] A durable per-world **batch sequence** (one integer incremented in every `CommitTick` transaction, e.g. in `world_meta` or a one-row table) gives a "save generation" usable by tests and logs ("world at batch N", "player saved at batch N") and lets the kill-test oracle assert that chunks and players come from the same prefix. Optional for correctness (FIFO + one transaction already orders everything), cheap to add now, awkward to backfill later.
- [inference] Idempotency keys belong to client-initiated multi-step operations (trade accept, I3+). S4c has no client-initiated persisted operation (position comes from the simulation, not from a client claim; INV-01), so none is needed now.

### Gaps
- Whether lightyear 0.31's `Lifetime::SessionBased` despawn of the player entity (on `Disconnected`) leaves a hook where the player's components are still readable (an `On<Remove>`/`On<Despawn>` observer runs before removal in Bevy 0.20 **[unverified for this exact path]**) was not checked: S4c must verify it or stop relying on `SessionBased` for the player entity [repo: `crates/game_server/src/session.rs` doc comment "Disconnection needs no code: … lightyear despawns it when the link gets `Disconnected`"].

---

## Q3. Rollback semantics: whole world to the last committed batch, or per-player saves?

### Takeaway
A consistent whole-world rollback to the last committed tick is the safe choice and, with a per-tick journal, it costs players at most a few ticks (plus, under `synchronous=NORMAL`, recent commits after a power cut), not the minutes of a snapshot system. Per-player save times are exactly what made the OSRS crash glitch possible; TrinityCore patches the trade case with a shared transaction; ServUO gets consistency by pausing the whole world. Position and look may stay write-behind (they are not tradable), as long as nothing that can change owner is stored with them.

### Cited Findings
- Per-player snapshots enable crash dupes: OSRS players revert to "15 minutes ago, or their last logout" independently (via Item system notes). — [OSRS Wiki](https://oldschool.runescape.wiki/w/Server_crash_glitch)
- Operators then use **consistent world rollbacks** as the remedy: OSRS potion storage dupe (1 Oct 2024), worlds rolled back to 9:45 GMT (via Item system notes). — [OSRS Wiki: Glitch](https://oldschool.runescape.wiki/w/Glitch)
- Consistent snapshot by pausing: ServUO pauses network state during `World.Save` and warns that changes during a save "could cause inconsistent state". — [ServUO World.cs](https://raw.githubusercontent.com/ServUO/ServUO/master/Server/World.cs)
- Shared-transaction patch for the trade case only: TrinityCore (via Item system notes). — [TradeHandler.cpp](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/game/Handlers/TradeHandler.cpp)
- Luanti, with map and players saved in sequence on a timer, rolls them back to **different** instants after a crash (the order above) — [Luanti server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp). Blizzard, for D2R: "any loss from a server crash should be limited to several minutes" — [Wowhead summary of Blizzard's statement](https://www.wowhead.com/diablo-2/news/blizzard-responds-to-diablo-ii-resurrected-server-outages-324508) [secondary].
- ADR 0024 already accepts "a crash loses at most the ticks not yet committed, for items and chunks alike" and "a power cut can lose recent progress (never create items)" [repo: `docs/adr/0024-inventory-persistence-ordered-journal.md`]; S4b-9a's kill tests check "the model after N whole ticks with acknowledged <= N <= sent" [repo: `crates/game_persistence/AGENTS.md`].

### Inferences
- [inference] For this project (one SQLite file per world, up to `MAX_PLAYERS` = 16 per server [repo: `crates/game_server/AGENTS.md`]), the whole-world consistent prefix is not a compromise but the cheapest correct design: no stop-the-world pause (the journal is incremental), a rollback window of about one or two ticks on a process crash, and no player can make "their side" roll back alone. Large MMOs shard characters across databases and so must fall back to per-transaction atomicity for every cross-owner operation (TrinityCore); the principle is the same: **every owner touched by an operation commits in the same transaction**.
- [inference] Position write-behind is acceptable: after a crash a player may stand up to `player_save_interval` behind the world (inside a block they placed, above a hole they dug). That is a comfort issue, handled by validating the position at load (in world bounds, not inside a solid block: push up or move to spawn; `save_design.md` §4.1), not a dupe. Saving moved players' positions far more often is cheap at 16 players (16 upserts per batch) and may be chosen once measured; it is a tunable, not a correctness rule (INV-22).
- [inference] What must **never** be write-behind once I2 exists: anything that can be given, dropped, traded, consumed or crafted. Today that is nothing in S4c's scope (position, look, flight grant and state). The S4c rule that protects I2 is structural: **the `player` row holds no item, currency or tradable counter**, so its save time can never matter for conservation (generalises INV-26 to the player row; already stated for inventories in `save_design.md` §4.1).
- [inference] The flight **grant** must be re-derived from server policy at load (ADR 0026: granted at spawn by `FlightPolicy`), not trusted from the row; storing it is for display/audit only. This avoids a "rollback restores a revoked grant" class later when roles exist.

### Gaps
- No public MMO postmortem compares consistent-snapshot and per-player rollback policies directly; the comparison above is inferred from the cases.
- The behaviour of `synchronous=NORMAL` after a real power cut (prefix kept, never torn across tables) is still to be confirmed by the planned power-cut test (ADR 0024).

---

## Q4. Duplicate login of one identity: why it matters and the fence required

### Takeaway
Two live copies of one player is a dupe generator the moment items exist (MC-37586, MU Online), and even before items it corrupts saves (the older session's later save overwrites the newer one: the MU Online "saves after a connection closes" case). The fence: at most one session per `PlayerId`; on a second login the old session is marked leaving **in the same tick** (INV-27), its final snapshot goes into that tick's batch, and the new session is loaded only after the writer confirms that batch. A per-row `session_gen` makes any late write from the old session fail loudly.

### Cited Findings
- Ghost player + rejoin = two instances, items duplicated by killing the ghost — [Mojira MC-37586](https://mojira.dev/MC-37586).
- Minecraft/Paper kick the older session (`DUPLICATE_LOGIN_DISCONNECT_MESSAGE`) and save it in `remove` before removing it from the world; the identity map is only cleared if it still points at that old player — [Paper PlayerList.java.patch](https://raw.githubusercontent.com/PaperMC/Paper/main/paper-server/patches/sources/net/minecraft/server/players/PlayerList.java.patch).
- Luanti: a second player with the same name is a fatal error — [serverenvironment.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp).
- Veloren: no reload while a save is pending (via Item system notes) — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs).
- ProfileService: a remotely released profile is never saved again; the old server should kick its player — [ProfileService API](https://madstudioroblox.github.io/ProfileService/api/).
- Fencing token: storage rejects writes carrying an older token — [Kleppmann](https://martin.kleppmann.com/2016/02/08/how-to-do-distributed-locking.html).
- Our server today: a player entity is spawned on lightyear `Connected`, keyed on the netcode `RemoteId` ("never a value from a game packet"), with `Lifetime::SessionBased` (despawned by lightyear on `Disconnected`); no `PlayerId` exists yet [repo: `crates/game_server/src/session.rs`]. Netcode's client timeout defaults to 3 s [repo: `research_notes/Integrated server solo and LAN/integrated_server.md`], so a reconnect can arrive while the old link has not timed out yet: exactly MC-37586's window.

### Inferences
- [inference] Fence, step by step (all in the tick, no blocking):
  1. New link authenticated → resolve `PlayerId` (from the identity table, never from a game packet).
  2. `Sessions[player_id]` is `Online(old)` → insert `Leaving` on `old` now (INV-27: no intent, edit or item op accepted from now on, including in later systems of the same tick), disconnect its link, put its final snapshot (and, from I2, nothing else: items are already journaled op by op) in **this** tick's batch; state becomes `Leaving { save: <that request's id> }`.
  3. `Leaving { save }` or a pending join → the new link waits in `Joining`; no player entity is spawned, no stream started.
  4. When `drain_replies` sees `TickCommitted` for `save`, start the read of the `player` row (reader connection, off the tick, like chunk acquires), spawn on its answer, bump `session_gen` in the next batch.
  5. A failure (`JournalHalted`) → refuse the join (nothing more can be saved, so a session must not start).
- [inference] Policy choice for the owner: **kick the old session** (Minecraft; best for a player whose old link is a dead timeout) or **refuse the new one** (simpler, but locks a player out for up to the netcode timeout). Both are safe with the fence; kicking is the expected UX.
- [inference] Disconnect without a second login (plain logout or timeout) uses the same path minus step 1: `Leaving`, final snapshot in the tick's batch, `Leaving { save }` until confirmed; a reconnect during that window waits (class D).
- [inference] The old session must not be able to write after the new one started: in one process with a FIFO writer this holds if the old entity is gone before step 4; `session_gen` in the `UPDATE … WHERE session_gen = ?` turns any violation (a bug) into a halt instead of a silent overwrite.

### Gaps
- Whether Mojang's vanilla login path awaits the old session's save before reading the new player's file was not confirmed from source in this pass.

---

## Q5. Integrated server and LAN host: extra risks

### Takeaway
In single player the host owns `world.sqlite` and is trusted by definition: editing the file or restoring a backup is "cheating against yourself" and out of scope. Three real risks remain for LAN: (1) **identity**: with the public dev netcode key, a LAN guest can mint a token with any client id, including the host's, so a `PlayerId` derived from the netcode client id is spoofable until per-session keys or accounts exist; (2) the host can edit or roll back guests' data (inherent to hosting, same as Minecraft LAN where guests' data lives in the host's world); (3) a world file edited by another process while the server runs is not prevented by SQLite's locks and must surface as a halt, never as silent divergence.

### Cited Findings
- LAN tokens: "the public `DEV_PRIVATE_KEY` means any LAN machine can forge tokens with any `client_id` (impersonation of the host's id included)"; recommendation: per-session random key, in-process authentication for the host, a token handout for guests [repo: `research_notes/Integrated server solo and LAN/integrated_server.md`].
- Host identity: "The integrated server identifies the host by its in-memory link … never by a client-chosen id, so opening to LAN cannot let a LAN player claim the host's data" [repo: `research_notes/Persistence/save_design.md` §4.3].
- The server keys the host's flight grant on the integrated server's own client id today [repo: `crates/game_server/AGENTS.md`, Fly].
- `world.lock` stops a second **server** process, but SQLite's own locks are per transaction, so another program (a DB browser) can write while the server runs; `locking_mode=EXCLUSIVE` would also lock out our readers [repo: `save_design.md` §5.5; `crates/game_persistence/AGENTS.md` "Never `locking_mode = EXCLUSIVE`"].
- Locally held character saves were the D2 open Battle.net weakness (`.d2s` files on the player's machine) — [Blizzard support 34724](https://support.blizzard.com/th/article/34724).
- INV-20: LAN "open to LAN" is subject to X1; lifting X1 requires real authentication and keying per-player quotas on `PlayerId` instead of the connection [repo: `docs/INVARIANTS.md`].

### Inferences
- [inference] S4c identity rule: `PlayerId` is an opaque server-assigned id stored in an identity table keyed by an **authenticated** external identity (`auth_kind`, `auth_subject`); in single player the host's row comes from a local profile id handed over in-process; LAN guests get rows keyed by whatever the LAN handshake authenticates. Never `PlayerId = netcode client id`, otherwise the dev key lets a guest load the host's player (and from I2 the host's inventory: a duplicate-session dupe across two people).
- [inference] A guest's data in the host's world is under the host's control; that is acceptable and should be stated in the LAN UX, not engineered against. What must hold is that a **guest** cannot rewrite the host's or another guest's data: covered by INV-01/INV-02 and by the identity rule above.
- [inference] Restoring a world backup in single player is a legitimate rollback of everything together (consistent by construction because `VACUUM INTO` snapshots are consistent); it is only a dupe vector if characters or items can **leave** a world (export/import of a character between worlds, Terraria-style). Rule: player and item data never leave a world's database without an ADR (an import is a trust boundary).
- [inference] Out-of-process edits: the I2 expectation checks (`rows_affected == 1`) and S4c's `session_gen` check turn them into a halt with a log, which is the correct outcome for a host who tampers mid-session.
- [inference] Host shutdown with guests present: `FinalSave` must include every online player's final snapshot in the journal tail before the `Flush` barrier (the Luanti destructor also saves players before tearing down the map, but in a separate store).

### Gaps
- How Minecraft authenticates LAN joiners was not documented in the sources found (`integrated_server.md` gap); no external source on host-side tampering policy.

---

## Q6. What S4c must put in place now so that I2 only adds item rows

### Takeaway
Seven things: (1) player rows go through `CommitTick` (a new section of `TickBatch`), in the same transaction as the tick's chunk edits; (2) an append-only identity table with a never-reused, never-deleted `PlayerId` that item rows can reference by foreign key; (3) a `Sessions` state machine with the save fence and read-after-confirmation joins; (4) a `session_gen` (fencing) column checked by every player save, and optionally a durable per-world batch counter; (5) the halt extended to players (failed save → no new joins); (6) disconnect capture that reads the player before lightyear despawns it, with `Leaving` inserted immediately; (7) tests that extend S4b's kill test and lifecycle proptest to players. Two new invariants are warranted (INV-28, INV-29; the last existing is INV-27).

### Cited Findings
- Current transaction boundary: `Request::CommitTick(TickBatch)`, `TickBatch { edits: Vec<JournalEdit>, checkpoints: Vec<Checkpoint> }`, one `BEGIN IMMEDIATE` transaction, failure halts the journal; the server clears unconfirmed entries by the reply's request id [repo: `crates/game_persistence/src/chunk/batch.rs`, `src/request.rs`, `crates/game_persistence/AGENTS.md`].
- ADR 0024 plans the item journal in "the same stream and the same transaction" with `item(… owner_kind, owner_id, slot …)`, `item_events`, `id_blocks` [repo: `docs/adr/0024-inventory-persistence-ordered-journal.md`]; `item_events(event_id, tick, …)` and "the tick restarts at 0 on every start: journals are ordered by an autoincrement, not by tick" [repo: `reports/Persistence.md`].
- ADR 0024: "Player position and other non-item state keep ADR 0006's write-behind" [repo].
- Migrations: `STRICT` tables, keys and `CHECK`s in the schema; committed migrations never modified [repo: `crates/game_persistence/AGENTS.md`].
- SQLite WAL atomicity is per file — [SQLite ATTACH](https://www.sqlite.org/lang_attach.html).

### Inferences

**1. Transaction boundary (the one thing I2 must not have to change).** [inference]
- Extend `TickBatch` with `players: Vec<PlayerSave>` (upserts of the snapshot) and `joins: Vec<PlayerJoin>` (the `session_gen` bump and `last_login`), committed in the same transaction, in this order: identity rows created this tick → chunk journal and checkpoints → player saves. I2 then inserts `item ops` + `item_events` + `id_blocks` into the same function, after identity rows (foreign keys) and in game order; nothing about the request, the reply or the unconfirmed bookkeeping changes.
- Rename or document `TickBatch` as the **world's** tick batch (not a chunk batch) and move it out of `chunk/` when it gains a second section (the crate's module-folder rule); `Outcome::TickCommitted` keeps clearing by request id.
- No second request type that writes player rows in its own transaction during the session (a `SavePlayer` request would be a second ordering domain). Start-up and tooling may use blocking calls, as today.
- Never put players in another file or an `ATTACH`ed database (WAL atomicity is per file).

**2. Schema hooks (first S4c migration).** [inference]
- `player(player_id INTEGER PRIMARY KEY, created_at_batch INTEGER NOT NULL, session_gen INTEGER NOT NULL CHECK (session_gen >= 0), data_version INTEGER NOT NULL, pos_x/y/z INTEGER NOT NULL /* SubBlockPos, 1/4096 */, yaw INTEGER NOT NULL, pitch INTEGER NOT NULL, flying INTEGER NOT NULL CHECK (flying IN (0,1)), last_saved_batch INTEGER NOT NULL, retired INTEGER NOT NULL DEFAULT 0) STRICT` — no item, currency, health-as-currency or any tradable column, ever.
- `player_identity(auth_kind TEXT NOT NULL, auth_subject TEXT NOT NULL, player_id INTEGER NOT NULL REFERENCES player, PRIMARY KEY (auth_kind, auth_subject)) STRICT` — append-only; `PlayerId` allocated as `max + 1` in SQL with the same "next free id, checked" pattern as `block_names` (never reused, never skipped).
- Players are **never deleted**, only `retired` (I2's `item.owner_id` and `item_events` will reference them; deleting would orphan the ledger, like reusing block ids would corrupt chunks).
- Optional but cheap now: a durable batch counter (`world_meta` key or one-row table) incremented in every `CommitTick`; rows record `created_at_batch` / `last_saved_batch`. I2's `item_events` can record it too, giving one global order for chunks, players and items across restarts.

**3. Sessions and the fence (game_server).** [inference]
- `Sessions` resource (`BTreeMap`, deterministic iteration): `Joining { after: Option<RequestId> }`, `Loading`, `Online(Entity)`, `Leaving { save: RequestId }`. Exactly one entry per `PlayerId`; one entity per `Online`.
- A join reads the `player` row only when no save of that `PlayerId` is unconfirmed (read-your-writes; the same rule as `ChunkSaves::is_unconfirmed`). From I2 the same gate covers the player's items, because they are written in the same batches.
- Second login of an `Online`/`Leaving` id: kick-old (recommended) or refuse-new, decided by the owner; both wait for the old session's save confirmation.
- Per-player quotas move from the connection to `PlayerId` here (INV-20 asks for it at X1; doing it in S4c avoids the "reconnect loop resets the quota" issue noted for `max_modified_chunks_per_client`) [repo: `docs/INVARIANTS.md` INV-20].

**4. Fencing.** [inference] `UPDATE player SET … WHERE player_id = ?1 AND session_gen = ?2` with `rows_affected == 1`, else `DbError` that halts like a failed expectation in ADR 0024. The join batch bumps `session_gen`. This is the in-SQL fencing token; it costs one column and one predicate.

**5. Halt and stop.** [inference] A halted journal (`JournalHalted`, full queue carried, database lost) → refuse joins (a typed rejection at the pre-game stage, no protocol change needed if it reuses the disconnect reason path; to check with N7), keep online players' entities (their state cannot be saved, so they are never unloaded silently, like modified chunks after a halt). While `Stopping`: no joins (already: `spawn_player` returns early), every online player's final snapshot in `FinalSave` before the barrier.

**6. Disconnect capture.** [inference] Either an observer on the link's `Disconnected` that inserts `Leaving` and records the snapshot before lightyear's `SessionBased` despawn runs, or drop `SessionBased` for the player entity and despawn it ourselves after recording. Every gameplay system filters `Without<Leaving>` (INV-27 already demands it for item ops; S4c should apply it to edits and movement too, so a kick dupe like Paper #492 has nothing to act on). Verify Bevy 0.20 / lightyear 0.31 ordering by a headless test (the snapshot taken on disconnect equals the last simulated position).

**7. Tests (S4c, all headless, no window).** [inference]
- Kill test: extend `game_persistence/tests/kill.rs`'s workload and model with player joins, saves and leaves; oracle: chunks **and** players equal the model after the same `N` whole ticks (`acknowledged <= N <= sent`), `session_gen` monotonic.
- Stale read: the writer stalled by a lock held elsewhere (S4b technique), player leaves and rejoins at once: the join waits, then loads the leave snapshot; fails if the join reads before the confirmation.
- Duplicate login: two links, one `PlayerId`: at every tick at most one entity for that id; the second session's first state equals the first session's final snapshot.
- Fencing: a save with an old `session_gen` halts and writes nothing.
- Halt: a failed commit refuses later joins and keeps online players loaded.
- Lifecycle proptest: extend `src/world/tests/lifecycle.rs`'s fake writer model with players (join, move, leave, rejoin, kick-old, writer delays and failures): invariants "one live entity per `PlayerId`", "a loaded player equals the last committed snapshot", "no player loaded while unconfirmed".
- Leaving: an edit or intent received after `Disconnected` (or in the same tick, after `Leaving` was inserted) is not applied.

**Candidate invariants** (last existing number: **INV-27** [repo: `docs/INVARIANTS.md`]):

| ID | Invariant | Why | Checked by |
|---|---|---|---|
| INV-28 | One live session per `PlayerId`. A player is loaded only once every save of its previous session is confirmed by the writer; a second login of an online or leaving `PlayerId` [kicks the old session \| is refused] and waits for that confirmation. A session's saves carry its `session_gen` and a save from an older generation fails and halts the journal. `PlayerId` comes from an authenticated identity, never from the netcode client id or a game packet. | The same identity live twice, or loaded before its last save, duplicates whatever it holds (MC-37586, MU Online, Paper #492). | Duplicate-login and stale-read scenario tests; lifecycle proptest with players; review. |
| INV-29 | Player state is written only by the world writer inside the tick's `CommitTick` transaction, in `world.sqlite` (never another or attached file). The player row holds no item, currency or other transferable value (those live only in the item tables, INV-23 to INV-26). `PlayerId`s are never reused or deleted. | Two stores or two transactions for one tick let a crash keep one side of a change (MC-25488, OSRS crash glitch); in WAL mode ATTACHed files are not atomic together. | Kill tests (chunks and players from the same prefix); schema review; review. |

Alternatively INV-29 can be folded into INV-24 by rewording it to "chunk edits, player saves and item operations of a tick are committed in one transaction"; INV-28 is new ground and deserves its own row. Either way, an ADR (or an ADR 0006/0024 amendment) records the session fence, per `docs/INVARIANTS.md` ("Changing one requires an ADR").

### Gaps
- The exact Bevy 0.20 / lightyear 0.31 ordering of `Disconnected`, `SessionBased` despawn and observers was not verified (see Q2 gaps).
- Commit latency of a batch with 16 player upserts plus chunk rows on Windows was not measured (`research_notes/Chunk persistence S4b/sqlite_chunk_throughput.md` may cover the chunk side); a `player_save_interval_ticks` tunable keeps the cost bounded either way.
- Whether the pre-game stage (N7, ADR 0012) can carry a "joining, please wait" state without a protocol change was not checked.
