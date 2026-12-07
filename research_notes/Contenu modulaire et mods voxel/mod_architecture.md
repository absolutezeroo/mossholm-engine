# Architecture of moddable multiplayer games: packaging, loading, server→client sync, versioning, persistence

Scope: the plumbing around mods, independent of the scripting language. Sources checked December 2026. Luanti facts come from the `master` branch of luanti-org/luanti (lua_api.md, networkprotocol.h, world_format.md, settingtypes.txt), fetched directly.

## 1. How content packs and mods are structured (Luanti, Minecraft, Vintage Story, Hytale, Factorio, Fabric/NeoForge)

### Takeaway
Every engine uses the same skeleton: a folder or zip with a small manifest (id, version, dependencies, sometimes side), a namespace equal to the mod id, and typed subfolders for definitions and for client media. Luanti, Minecraft data packs and Factorio also ship the base game as a pack or mod of the same kind, so the engine has almost no hard-coded content.

### Cited Findings
**Luanti**
- A "game" is a directory `games/<gameid>/` holding `game.conf` (`title` required; also `first_mod`, `last_mod`, `allowed_mapgens`, `disallowed_mapgens`, `default_mapgen`, `disabled_settings`, `map_persistent`, `aliases`, `textdomain`), a `mods/` folder, menu images and `settingtypes.txt`. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Mod load paths are `games/<gameid>/mods/`, `mods/` and `worlds/<worldname>/worldmods/`. A world can also bundle its own game in `<worldname>/game/`, in which case no other mods or games load. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `mod.conf` fields are `name`, `title`, `description`, `depends`, `optional_depends`, `author`, `release` and `textdomain`; `depends.txt` is deprecated. A modpack is a directory containing `modpack.conf`. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Media folders are `textures`, `sounds`, `media`, `models`, `locale` and `fonts`, with a whitelist of formats: png/jpg/tga, ogg, .x/.b3d/.obj plus .gltf/.glb since 5.10, ttf plus woff since 5.11. "Other formats won't be sent to the client." — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Naming: registered names are `modname:<whatever>`. This is "to prevent conflicting names from corrupting maps and is enforced by the mod loader." A leading `:` lets a mod override a name from another mod, and it must depend on that mod. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

**Minecraft Java**
- A data pack has a mandatory `pack.mcmeta` and content under `data/<namespace>/<type>/` (function, recipe, loot_table, ...). "The `minecraft` namespace is used for vanilla files and can be used to override them." — [minecraft.wiki Data pack](https://minecraft.wiki/w/Data_pack)
- Vanilla features come from a built-in data pack. "Experiments are enabled by adding separate bundled data packs to a world." — [Data pack](https://minecraft.wiki/w/Data_pack)
- Fabric's `fabric.mod.json` requires `id` (regex `^[a-z][a-z0-9-_]{1,63}$`) and `version` (SemVer optional). It has `environment` (`*`, `client`, `server`), the dependency kinds `depends`/`recommends`/`suggests`/`conflicts`/`breaks` with semver ranges (`^`, `~`, `>=`, `1.x`, `*`), and separate `main`/`client`/`server` entrypoints. — [Fabric wiki: fabric.mod.json spec](https://wiki.fabricmc.net/documentation:fabric_mod_json_spec)
- NeoForge `neoforge.mods.toml`: `[[mods]]` with a mandatory `modId`. `[[dependencies.<modid>]]` has `type` (required/optional/incompatible/discouraged), `versionRange` (Maven ranges), `ordering` (BEFORE/AFTER/NONE) and `side` (BOTH/CLIENT/SERVER, "the physical side the dependency must be present on"). — [NeoForge docs: Mod files](https://docs.neoforged.net/docs/gettingstarted/modfiles/)

**Vintage Story**
- `modinfo.json`: `type` (Theme / Content / Code), `name`, `modId` ("Must only contain lowercase letters and numbers"), `version` (used for dependency resolution), `networkVersion` (defaults to `version`; change it when older versions must not connect), `side` (Server/Client/Universal, default Universal), `requiredOnClient` (default true: "If set to false and the mod is universal, clients don't need the mod to join") and `requiredOnServer`. `dependencies` maps modid to a version, compared with SemVer; `""` or `"*"` means any version, and the base game is itself a dependency (`"game"`, `"survival"`). — [VS wiki Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)

**Factorio**
- `info.json` requires `name`, `version` (`number.number.number`, each 0..65535), `title` and `author`, plus `factorio_version`. Dependency prefixes: `!` incompatible, `?` optional, `(?)` hidden optional, `+` recommended, `~` "does not affect load order", no prefix = required. `base` is the default dependency, and an empty array removes it. Zips must be named `{mod-name}_{version}`. — [Factorio Lua API: Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html)

**Hytale**
- Official strategy (Nov 2025): mods are "Server Plugins - Java .jar files", "Data Assets - JSON files" and "Art Assets - Sounds, models, textures". "Blocks, Items, NPCs, World Generation, UIs, systems, and behaviours are all driven by data and code that you can influence", and "we built the game with the tools that we deliver with the game". — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- "we don't intend to support any client mods". Players should join "any modded Hytale server without downloading external mods or juggling client packs". "even when you join singleplayer, you join a local server that is just for yourself." — [same post](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- The post lists "Managing dependencies between plugins, asset packs, and worlds" as current friction. — [same post](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)

### Inferences
- Luanti, Minecraft vanilla and Factorio's `base` mod all show the same pattern: ship vanilla content as the first pack and make the engine load it through the same path as third-party mods. Vintage Story's dependencies on `game`/`survival` show the same thing. For this project, the existing hard-coded `BlockId` constants in `game_voxel` would become a "core" pack loaded through the same registry code.
- A manifest of about 6 fields covers what all six systems share: id `[a-z][a-z0-9_]*`, semver version, display name, dependencies with semver ranges and optional/incompatible kinds, a side or required-on-client flag, and a network version. The id doubles as the namespace prefix (`id:thing`).

### Gaps
- Roblox: no primary source was fetched. Its model (all content lives in the place and is delivered by the platform, with no client mods) is not verified here.
- Hytale's per-pack `manifest.json` fields: the official Server Manual returned HTTP 403, and third-party pages (CurseForge, Nitrado) were not used as authority.
- Veloren asset handling was not researched (budget).

## 2. Server → client sync of definitions and assets

### Takeaway
Two families exist. (a) Data-only sync, as in Luanti, Minecraft registries and Hytale: the server sends definitions plus a list of media identified by hash, and the client downloads only the hashes missing from its local cache, optionally from an HTTP mirror. (b) Code sync, as in Factorio and Vintage Story: the client must run the same mod binaries or scripts and downloads them from an official mod portal, never directly from the game server. Engines that refuse client code (Hytale, Luanti by default) only send data and media in whitelisted formats.

### Cited Findings
- Luanti: "Mods are contained and ran solely on the server side. Definitions and media files are automatically transferred to the client." — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti wire protocol:
  - `TOCLIENT_ANNOUNCE_MEDIA` sends a zstd-compressed array of file names, a `char[20] sha1_digest` per file and a `remote media server url`.
  - The client answers with `TOSERVER_REQUEST_MEDIA`, listing only the names it needs.
  - The server sends files in numbered "bunches" (`TOCLIENT_MEDIA`, zstd-compressed data).
  - Node and item definitions travel as a whole serialized `NodeDefManager`/`ItemDefManager` blob, zstd-compressed (`TOCLIENT_NODEDEF`, `TOCLIENT_ITEMDEF`).
  - Runtime additions use `TOCLIENT_MEDIA_PUSH` (raw_hash, filename, callback_token, should_be_cached).
  - [networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h)
- Luanti `remote_media` setting: "Specifies URL from which client fetches media instead of using UDP... Files that are not present will be fetched the usual way." Clients have `enable_remote_media_server` (default true). — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Luanti size limit: "Currently the engine is unable to handle files over ~16MB in size." — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti `core.dynamic_add_media` pushes media at runtime, either to everyone or to one player (`to_player`).
  - `ephemeral` and `client_cache` (5.14.0) control caching. "The file must be a supported image, sound or model format." "Dynamically added media is not persisted between server restarts."
  - "Adding media files with the same name twice is not possible."
  - Clients fetch these files through remote media when it is configured.
  - [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti client code is off by default and experimental: `enable_client_modding` defaults to false ("experimental and API can change"). Server-sent client-side modding (`enable_sscsm`) defaults to `nowhere` and is marked "Warning: Experimental". `csm_restriction_flags` lets servers restrict client mods. — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Minecraft Java has a dedicated Configuration phase between login and play (protocol 777, game 26.3 per the wiki):
  - `Registry Data` carries one synchronized registry per packet: entry ids plus optional NBT data, which can be omitted if it comes from a known pack.
  - `Known Packs` is a clientbound list (namespace, id, version); the client replies with the subset it has, so the server can skip NBT. Entries must still be listed.
  - `Update Tags` uses VarInt entry ids.
  - `Feature Flags` (`minecraft:vanilla` enables vanilla features).
  - `Finish Configuration`, after which the client validates registries and tags and acknowledges.
  - [minecraft.wiki Java protocol packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Minecraft `Add Resource Pack` fields are UUID, URL, Hash ("40 character hexadecimal, case-insensitive SHA-1"; without a valid hash the client "likely waste[s] bandwidth"), Forced (declining a forced pack gets the player kicked) and an optional Prompt Message. `Resource Pack Response` results are 0 loaded, 1 declined, 2 failed download, 3 accepted, 4 downloaded, 5 invalid URL, 6 failed reload, 7 discarded. Assets are served from an external URL, not through the game connection. — [minecraft.wiki packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Minecraft vanilla recognizes only one known pack, `minecraft:core` (as of 1.21.8), and other pack data is always sent. "If an entry is not mentioned in a Registry Data packet, it will not exist in the game session". Some data-driven registries are server-only; only the synchronized ones go to the client. — [minecraft.wiki Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Hytale (Update 7, Oct 2026):
  - "A server must now declare the true asset size in `AssetInitialize`." The client disconnects servers that send more bytes than declared.
  - "a single asset is capped at 256 MiB."
  - Some config packets "ship the beam assets", so "this needs a matching client".
  - [Hytale Update 7 modder patch notes](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)
- Factorio (lockstep): "All game instances need the installation of exactly the same game-versions and mods". "Mod checksums are calculated when the game starts and are compared with other peers when joining". "Mods that don't affect game state are not needed to be synchronized". — [Factorio wiki Multiplayer](https://wiki.factorio.com/Multiplayer)
- Factorio offers a "sync mod list" step on join that downloads mods and restarts. A 1.1.53 bug report says startup mod settings were not synced on the first attempt. This comes from forum reports, not official docs. — [Factorio forums 1.1.53 thread](https://forums.factorio.com/viewtopic.php?p=566075)
- Factorio joining players download the already-migrated save, and only `control.lua`/`on_load()` run for them. — [Factorio Data lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Vintage Story prompts on join to download the server's required mods, stores them per server (a `ModsByServer` folder) and can only auto-download mods hosted on the official ModDB. This comes from community and host sources, not official docs. — [VS forum: players can't download mods on server join](https://www.vintagestory.at/forums/topic/15902-players-cant-download-mods-on-server-join/), [VS forum: question about joining multiplayer and mods](https://www.vintagestory.at/forums/topic/22447-question-about-joining-multiplayer-and-mods/)

### Inferences
- For an authoritative server MMO with no client code (the Hytale or Luanti-default model), a minimal design has six steps.
  1. After the handshake, the server sends a manifest: content hash, list of (asset path, blake3/sha256, size).
  2. The client checks its content-addressed cache.
  3. The client requests the missing assets.
  4. The server streams them in bounded chunks, or points to an HTTP mirror.
  5. The server sends the compressed definitions blob.
  6. The client confirms ("ready"), then play starts.

  This mirrors the Luanti and Minecraft configuration phase. In lightyear terms it is a separate reliable channel or a pre-play state.
- Security: send only data in whitelisted formats (png, ogg, glTF) with per-file and total size caps declared up front (Hytale's `AssetInitialize` lesson). Verify each file's hash before caching it. Never send executable code to clients. Hash-addressed caching makes repeat joins cheap.

### Gaps
- No official Luanti doc was found on the exact client cache layout (believed to be `cache/media/<sha1>`, unverified).
- No official Vintage Story doc on mod sync on join was found; the community sources above are the only ones.
- Hytale's asset hash/cache mechanism is not documented in the official posts read.

## 3. Content and protocol versioning; numeric id assignment

### Takeaway
Engines separate the wire protocol version (code) from the content set (data). Minecraft assigns numeric ids per session from the order the server sends entries in, and Luanti assigns content ids at runtime and maps them by name. A content mismatch is handled by syncing content (Luanti, Minecraft, Hytale) or by refusing the join or offering to download (Factorio, Vintage Story `networkVersion`). Hytale shows that a content schema change can still force a protocol bump.

### Cited Findings
- Minecraft: "The ordering of the entries in the Entries array defines the numeric IDs that they will be assigned to." A reference to a missing id disconnects the client. Built-in registries (block, item, entity_type) have ids hard-coded in the client that "can and often do change between versions". — [minecraft.wiki Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Minecraft: the vanilla data pack can change without a protocol version bump; Known Packs carries a pack version (example `minecraft:core` `1.21.10`). — [minecraft.wiki packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Minecraft data packs declare compatibility with `min_format`/`max_format` in `pack.mcmeta`. Overlays exist since 1.20.2, and minor pack formats for non-breaking changes since 1.21.9. — [Data pack](https://minecraft.wiki/w/Data_pack)
- Luanti: "After registration of a node, its Content ID will remain the same throughout execution of the mod" (so it is stable per run only). `core.CONTENT_UNKNOWN` is a builtin constant id. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti handshake: `TOSERVER_INIT` carries a serialization version and a min/max supported protocol version range. Server and client minimums are 37. Servers can set `protocol_version_min` and `strict_protocol_version_checking`. — [networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h), [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Vintage Story `networkVersion`: "Change this number when a user that has an older version of your mod should not be allowed to" connect. It is distinct from `version`. — [VS Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)
- Hytale Update 7: several packet layout changes mean "The client and the server have to be built from the same protocol build" and "Clients and servers have to be on matching protocol versions". Asset renames mean "anything pointing at the old ids no longer resolves". — [Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)
- Factorio compares mod checksums with peers at join to catch local edits. — [Factorio wiki Multiplayer](https://wiki.factorio.com/Multiplayer)

### Inferences
- For this project, `PROTOCOL_VERSION` (ADR-governed, golden-tested) must stay independent of content. Add a `content_hash` (a hash of the canonical serialized registry plus asset manifest) to the handshake, and give each pack its own `network_version`.
- Assign `BlockId` numbers per session or world from a name→id table. Use a deterministic order so `game_sim` stays reproducible, for example the persisted world table first, then new names sorted. The server sends this table to the client, as in Minecraft's Registry Data. The existing palette-based chunk format already serializes per-chunk palettes, which fits well.

### Gaps
- No source states how Minecraft (Fabric/NeoForge) syncs modded *built-in* registry ids such as block and item; this was not fetched.

## 4. Persistence: recording the content set, name→id tables, migrations, unknown content

### Takeaway
Store names, not ids, at the persistence boundary. Luanti writes a per-mapblock id→name mapping, Minecraft saves the pack load order in `level.dat`, and Factorio records which migrations have run. Unknown content resolves to a placeholder (Luanti's `unknown` node and item), and renames go through aliases (Luanti `register_alias`, Factorio JSON migrations) or lazy load-time fixers (Luanti LBMs).

### Cited Findings
- Luanti map format ≥ 29 stores "node ID mappings" per block: u16 id, u16 name length, name. "The mapping maps node content IDs to node names." `world.mt` stores `gameid`, `backend` and per-mod `load_mod_<mod> = true|false|path`. — [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Luanti: `"unknown"`: "An item that represents every item which has not been registered", and `core.CONTENT_UNKNOWN` is the "ID for 'unknown' nodes". — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti aliases: `core.register_alias(alias, original_name)` "Does nothing if an item named `alias` is already registered"; `register_alias_force` unregisters the existing item first. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti LBMs run when a mapblock is activated, for example "Upgrade legacy doors". With `run_at_every_load = false`, the world stores an introduction timestamp per LBM, and "only LBMs whose introduction timestamp is newer than the mapblock's timestamp are run". — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Minecraft: world packs live in the world's `datapacks/` folder and the load order is saved in `level.dat`. If a pack fails to load, Safe Mode loads only vanilla. — [Data pack](https://minecraft.wiki/w/Data_pack)
- Factorio: saves record which migration files have run. JSON migrations (prototype renames) run first, then Lua migrations. Configuration counts as changed when a game or mod version changes, a mod is added or removed, a startup setting changes, prototypes are added or removed, or a migration is applied. `on_configuration_changed` runs for every mod or for none. — [Factorio Data lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Hytale Update 7: "`BlockSection` blobs moved to version 7. Older servers cannot read those blobs." — [Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)

### Inferences
- For `game_persistence`, add two SQL tables in a new migration:
  - `world_content(pack_id, version, network_version, hash)`: the packs the world was last opened with.
  - `block_names(id smallint, name text unique)`: the world's stable name→id table, append-only.

  On startup, diff the packs and run the declared renames (aliases), then run versioned migrations once, tracking them like Factorio does. Map names missing from the registry to an `UNKNOWN` block that keeps its original name, so that re-adding the mod restores the content. Because chunk palettes are already per chunk, names could also be stored in each persisted chunk palette, as Luanti does per block.

### Gaps
- Luanti does not document the exact runtime behaviour when a block's mapping names an unregistered node. It is presumably shown as unknown and the name preserved, but this is unverified in the docs read.

## 5. Load order, dependency resolution, conflicts, overrides, namespacing

### Takeaway
Load order is a topological sort on dependencies with a deterministic tie-break: Factorio uses dependencies then internal name, and Luanti `game.conf` has `first_mod`/`last_mod`. Overrides come in three kinds:
- Whole-file replacement, last pack wins (Minecraft data packs).
- Name re-registration with an explicit prefix and a dependency (Luanti `:`).
- Structured patches (Vintage Story RFC 6902-style JSON patches).

Mergeable collections such as tags merge by default unless they opt out.

### Cited Findings
- Factorio: "The game gives all active mods an order that takes into account their dependencies first and their internal names second." The `~` dependency does not affect load order. — [Data lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html), [Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html)
- Minecraft: later packs override earlier ones for the same file. Tag files "merge their content with the files loaded from earlier packs" unless `"replace": true`. Order is set via the UI or `/datapack`. — [Data pack](https://minecraft.wiki/w/Data_pack)
- NeoForge: `ordering` BEFORE/AFTER/NONE per dependency; "circular ordering" can crash. — [NeoForge Mod files](https://docs.neoforged.net/docs/gettingstarted/modfiles/)
- Fabric: `breaks` and `depends` failures are hard, `conflicts` and `recommends` failures are soft (warnings). — [fabric.mod.json spec](https://wiki.fabricmc.net/documentation:fabric_mod_json_spec)
- Vintage Story JSON patching is based on RFC 6902 plus `addmerge`/`addeach`, with ops add, addmerge, addeach, remove, replace, move and copy. It targets `domain:path` files (`game:` is vanilla), and a `side` field limits a patch to server or client. Patching "significantly improves mod interoperability" compared with replacing files. — [VS wiki JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Luanti: the `:` prefix override requires a dependency on the original mod, and names are namespaced `modname:` and "enforced by the mod loader". — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Hytale asset inheritance: "Every field except `LocalizationKey` falls back to the parent value when you leave it out". — [Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)

### Inferences
- A minimal Rust design:
  - Parse manifests and resolve dependencies with `semver::VersionReq`.
  - Topologically sort with ties broken by pack id, which keeps the order deterministic for `game_sim` and for the content hash.
  - Enforce that a pack only registers `own_id:*` names. Overriding another pack's name requires a hard dependency on that pack (the Luanti rule).
  - Offer RFC 6902 patches (the `json-patch` crate exists in the ecosystem, unverified here) as the override mechanism rather than whole-file replacement.

### Gaps
- No primary source was found on how Luanti orders mods that have no dependency relation (alphabetical or otherwise).

## 6. Splitting content data, behaviour and client assets; who needs what

### Takeaway
Everyone splits declarative definitions (needed by both sides: the server for rules, the client for prediction and rendering), behaviour code (server-only in Luanti, Hytale and VS server mods; both sides in Factorio lockstep) and client assets (client only, sent or downloaded). Minecraft makes the split explicit: data packs on the server, a subset of registries synced, resource packs fetched by URL. Vintage Story makes it per mod with `side` and `requiredOnClient`.

### Cited Findings
- Minecraft: data packs define advancements, recipes, functions and world generation. Resource packs are a separate system pushed by URL and SHA-1. Only "synchronized" data-driven registries go to the client; others are server-only. — [Data pack](https://minecraft.wiki/w/Data_pack), [Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Vintage Story: mod `type` Theme/Content/Code; `side` Server/Client/Universal; `requiredOnClient=false` lets clients join without a universal mod. JSON patches can be marked `"side": "server"` or `"client"`. — [VS Modinfo](https://wiki.vintagestory.at/Modding:Modinfo), [VS JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Luanti: behaviour runs only on the server; definitions and media are sent to clients. Client-side mods are optional, experimental and restrictable by the server. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md), [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Hytale: Java plugins (server), JSON data assets, art assets; no client mods. — [Hytale Modding Strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Factorio: mods that don't affect game state need no sync, while all game-state mods must match exactly because every peer simulates the whole world. — [Factorio wiki Multiplayer](https://wiki.factorio.com/Multiplayer)
- Fabric: separate `client`/`server`/`main` entrypoints and an `environment` field. NeoForge: a `side` field per dependency. — [Fabric spec](https://wiki.fabricmc.net/documentation:fabric_mod_json_spec), [NeoForge](https://docs.neoforged.net/docs/gettingstarted/modfiles/)

### Inferences
Mapped onto this workspace:
- **`game_voxel`**: pure data types for the registry (`BlockDef`: solidity, collision shape, is_placeable, hardness, palette color, texture *key*), plus the name→id table. No I/O.
- **`game_protocol`**: handshake fields (`content_hash`, pack list with network versions) and the messages `ContentManifest`, `RequestAssets`, `AssetChunk`, `RegistrySnapshot` (the name order defines the numeric ids). These are additions, so they need `PROTOCOL_VERSION` + 1 and an ADR for the new channel.
- **`game_sim`**: reads only the frozen, id-indexed registry resource, built identically on both sides from the same snapshot so prediction stays deterministic. It never reads files.
- **`game_server`**: discovers packs on disk, resolves them, builds the registry, computes the hash and serves assets off-tick (invariant 8).
- **`game_client`**: caches assets by hash on disk, and gets a "loading content" state before play.
- **`game_persistence`**: the world_content and block_names tables.

Because `game_sim` is shared and predicted, any behaviour that affects the simulation must exist identically on both sides. That is the Factorio constraint. It argues for keeping mod behaviour server-only (Luanti/Hytale), with only declarative data affecting client prediction.

### Gaps
- Veloren's asset system (hot reload, `assets_manager` crate) was not verified in this pass.

## 7. Shipping vanilla as a built-in pack

### Takeaway
Confirmed in Luanti (games are mod collections), Minecraft (the built-in vanilla data pack, `minecraft` namespace, `minecraft:core` known pack, feature packs for experiments), Factorio (the `base` mod as the default dependency) and Vintage Story (the `game`/`survival` dependencies). Hytale states its developers built the game with the same tools they ship.

### Cited Findings
- Luanti games: `games/<gameid>/mods/`, `game.conf`, a world bound by `gameid`. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md), [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Minecraft: vanilla features are a built-in data pack; experiments are "separate bundled data packs"; Safe Mode falls back to vanilla only. — [Data pack](https://minecraft.wiki/w/Data_pack)
- Minecraft `minecraft:core` is the one known pack used to avoid resending default registry data. — [Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Factorio: `base` is the default dependency in `info.json`. — [Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html)
- Vintage Story: the example dependencies include `"game"` and `"survival"`. — [VS Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)
- Hytale: "we built the game with the tools that we deliver with the game." — [Hytale Modding Strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)

### Inferences
- The Minecraft "known pack" trick applies directly. The client ships with the `core` pack and the server sends only `(pack_id, version, hash)` for it, transferring full definitions and assets only for third-party packs. This keeps the join cost near zero for an unmodded server.

### Gaps
- None material for this question.
