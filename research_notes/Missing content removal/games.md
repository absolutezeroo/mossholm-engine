# How moddable sandbox games handle a saved world that references content from a missing mod/pack

Scope: detection at world load, what the player sees, what happens to the missing blocks/items, dedicated server behaviour, known problems. Context: Mossholm decided (2026-12-19) that on world open, blocks of a missing pack trigger a confirmation screen in single player (back up then remove, or cancel), a dedicated server refuses to start unless an explicit option is given, and every missing block becomes air while its id stays reserved.

Method note: primary sources are source code read at a branch/tag (Forge `1.12.x` and `1.20.1`, NeoForge `1.21.1`, Fabric `1.21.1`, Luanti `master`, tModLoader `1.4.4`, vsapi `master`) and official docs/wikis. Forum material is marked as such. Genre reference only: no code is to be copied.

## Minecraft Forge / NeoForge: missing registry entries

### Takeaway
Legacy Forge (1.12.x) is the closest precedent to Mossholm's decision: on a local world it blocks load with a confirm/cancel query ("missing entries will get removed"), zips the whole world into the saves folder before continuing, aborts the load if the backup fails, and on a dedicated server waits for a console answer or a pre-set `-Dfml.queryResult=confirm|cancel`. Modern Forge (1.20.1) and NeoForge (1.21.1) dropped the prompt and the backup in the registry code: they only log a warning and the entries are dropped on the next save.

### Cited Findings
- **Detection (1.12.x):** in `GameData.injectSnapshot`, the saved id map of the world is compared with the registries of installed mods; missing entries are posted to the missing-mappings event so mods can remap them; entries left at action `DEFAULT` are logged "Unidentified mapping from registry {}" and collected in `defaulted` — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- **Screen text (1.12.x), verbatim:** "Forge Mod Loader detected missing registry entries.\n\nThere are N missing entries in this save.\nIf you continue the missing entries will get removed.\nA world backup will be automatically created in your saves directory.\n\n" followed by the list; shown through `StartupQuery.confirm` (confirm / cancel). Declining calls `StartupQuery.abort()` — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- **Missing whole registries (1.12.x):** a separate prompt "Forge Mod Loader detected missing/unknown registrie(s). ... If you continue the missing registries will get removed. This may cause issues, it is advised that you create a world backup before continuing." (no automatic backup for this case) — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- **Backup (1.12.x):** after confirmation, `ZipperUtil.backupWorld()` runs unless the system property `fml.doNotBackup=true` (then it logs ten times "!!!!!!!!!! UPDATING WORLD WITHOUT DOING BACKUP !!!!!!!!!!!!!!!!"). On `IOException` the user is told "The world backup couldn't be created.\n\n" + error, and the load is aborted — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- **Backup location and name (1.12.x):** a zip of the whole world folder, written into the saves directory, named `"%s-%2$tY%2$tm%2$td-%2$tH%2$tM%2$tS.zip"` (world folder name + `-YYYYMMDD-HHMMSS.zip`); logs "World backup created at {}." or "World backup failed." and rethrows — [Forge 1.12.x ZipperUtil.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/fml/common/ZipperUtil.java)
- **What happens to the content (1.12.x):** the code marks each missing entry as a *dummy* (`reg.markDummy(rl, id)`); the inline comment says air is substituted for missing blocks so their ids stay in the map. The prompt says "removed" but the id stays reserved by a dummy — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- **Dedicated server (1.12.x):** `StartupQuery` reads the JVM property `fml.queryResult`; `confirm` answers yes, `cancel` answers no (case-insensitive); logs "Using fml.queryResult {} to answer the following query:\n{}"; an invalid value logs "Invalid value for fml.queryResult: {}, expected confirm or cancel" and falls back to asking. Abort calls `server.initiateShutdown()` and throws `AbortedException` "to halt the server" — [Forge 1.12.x StartupQuery.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/fml/common/StartupQuery.java)
- **Dedicated server UX complaints:** admins report the server stopping at a prompt asking for `/fml confirm` or `/fml cancel`, typed commands not being taken, and people working around it by opening the world in single player, confirming there, and re-uploading; the `-Dfml.queryResult` flag must be in the JVM launch line (forum reports, not official) — [FTB forum thread](https://forum.feed-the-beast.com/goto/post?id=1710188); [Forge forum posts](https://forums.minecraftforge.net/profile/156858-entchenbrot/content/)
- **Non-local (remote) snapshots (1.12.x):** a client joining a server with missing entries gets no prompt; `injectSnapshot` returns `defaulted` early and the client marks the ids as dummies "for this session" — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- **Modern Forge (1.20.1):** the same warning text ("Forge Mod Loader detected missing registry entries ... If you continue the missing entries will get removed. A world backup will be automatically created in your saves directory.") is only *logged*, then "There are unidentified mappings in this world - we are going to attempt to process anyway"; there is no `StartupQuery` and no `ZipperUtil.backupWorld` in this file, so the "backup will be created" text is not backed by code there — [Forge 1.20.1 GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.20.1/src/main/java/net/minecraftforge/registries/GameData.java)
- **Mod-side remapping:** `MissingMappingsEvent` lets a mod remap a missing key (rename) or ignore/fail it; `getMappings(registryKey, namespace)` returns the missing entries of one namespace — [Forge 1.19.3 javadoc, MissingMappingsEvent](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.19.3/net/minecraftforge/registries/MissingMappingsEvent.html)
- **NeoForge (1.21.1):** `RegistryManager.applySnapshot` collects unknown keys into `missing`, re-applies registry *aliases* (`addAlias`), and for local worlds logs a warning starting "NeoForge detected missing registry entries." / "There are N missing entries in this save." / "These missing entries will be deleted from the save file on next save." plus "Missing <key>" lines. No prompt, no backup in this file — [NeoForge 1.21.1 RegistryManager.java](https://github.com/neoforged/NeoForge/blob/1.21.1/src/main/java/net/neoforged/neoforge/registries/RegistryManager.java)
- **NeoForge network case:** if a synced id snapshot contains unknown keys, later ids are not registered "because a partial ID mapping could leave nulls", and the code comment says the player will be disconnected and the registry reverted — [NeoForge 1.21.1 RegistryManager.java](https://github.com/neoforged/NeoForge/blob/1.21.1/src/main/java/net/neoforged/neoforge/registries/RegistryManager.java)
- **Third-party cleanup tools exist** because players want controlled remap/replace of missing ids, e.g. "Reliable Replacer" documents remapping missing block ids during chunk load — [Reliable Replacer docs](https://moddedmc.wiki/cs/project/reliable-replacer/latest/docs/reliable-replacer/missing_ids)

### Inferences
- Forge 1.12's design (confirm, automatic full-world zip *before* any write, abort if the zip fails, server answer via an explicit startup flag) is essentially Mossholm's decision; it worked as a safety net for a decade. The weak point was the server UX (an interactive console prompt on a headless server), which Mossholm avoids by refusing to start unless an explicit option is given.
- Forge's "removed" wording vs dummy-id code shows the value of keeping the id reserved even when the content is gone: it prevents a later pack from reusing the id and reinterpreting old data (matches Mossholm's "id stays reserved").
- Modern Forge/NeoForge downgraded to a log warning, which means a player who launched without a mod loses that mod's blocks on the next autosave with no backup: the exact data-loss scenario the old prompt prevented.

### Gaps
- Not verified whether modern Forge/NeoForge show any client screen for missing entries elsewhere (e.g. a world-list hook); only the registry files were read. The caller of `injectSnapshot` in 1.20.1 was not read.
- Exact Forge version where the prompt/backup was removed: not established.
- The 1.12 client GUI class that renders `StartupQuery` (button labels) was not read.

## Minecraft vanilla and Fabric

### Takeaway
Vanilla never asks about missing *blocks*; it has generic "back up before loading" screens (older/newer version, experimental settings) with a "Create Backup and Load" button, and a data-pack "Safe Mode" screen. Fabric's registry sync is about client/server id agreement over the network, not world saves.

### Cited Findings
- **Vanilla backup screen strings (1.21.4):** button "Create Backup and Load" (`selectWorld.backupJoinConfirmButton`), skip button "I know what I'm doing!" (`selectWorld.backupJoinSkipButton`); questions "Worlds using Experimental Settings are not supported", "Downgrading a world is not supported", "Do you really want to load this world?"; warning e.g. "This world was last played in version %s; you are on version %s. Please make a backup in case you experience world corruptions." — [vanilla en_us.json 1.21.4 (mirror)](https://github.com/InventivetalentDev/minecraft-assets/blob/1.21.4/assets/minecraft/lang/en_us.json)
- **Vanilla manual backup:** Edit World screen has "Make Backup", result "Backed up: %s" / "Backup failed", and "Open Backups Folder" — [vanilla en_us.json 1.21.4 (mirror)](https://github.com/InventivetalentDev/minecraft-assets/blob/1.21.4/assets/minecraft/lang/en_us.json); backups are dated `.zip` files — [Sportskeeda guide (secondary)](https://www.sportskeeda.com/minecraft/how-back-minecraft-world)
- **Vanilla data pack failure:** "Errors in currently selected data packs prevented the world from loading.\nYou can either try to load it with only the vanilla data pack (\"safe mode\"), or go back to the title screen and fix it manually." with a "Safe Mode" button; failure: "Failed to load world in Safe Mode." / "This world contains invalid or corrupted save data." — [vanilla en_us.json 1.21.4 (mirror)](https://github.com/InventivetalentDev/minecraft-assets/blob/1.21.4/assets/minecraft/lang/en_us.json)
- **Label confusion:** a Mojang bug noted the "Backup and load" wording reused on the "Optimize world" screen was confusing; fixed in 24w33a — [MC-133862](https://bugs-legacy.mojang.com/browse/MC-133862)
- **Fabric registry sync:** when a client receives remote registry entries it does not have, Fabric logs "Received unknown remote registry entries from server" and "Registry entry ({}) is missing from local registry ({})", groups the missing namespaces, and fails the connection (network handshake, not world load) — [Fabric 1.21.1 RegistrySyncManager.java](https://github.com/FabricMC/fabric/blob/1.21.1/fabric-registry-sync-v0/src/main/java/net/fabricmc/fabric/impl/registry/sync/RegistrySyncManager.java)
- **Bedrock keeps a placeholder:** a Bedrock report shows "Unknown Block" placeholders filling voids in a converted world, i.e. Bedrock renders unresolvable blocks as an "unknown" block rather than air — [MCPE-112642](https://bugs-legacy.mojang.com/browse/MCPE-112642)

### Inferences
- Vanilla's pattern for any risky load is the same three-way screen: "Create Backup and Load" / "I know what I'm doing!" (load without backup) / cancel. Mossholm's two choices (back up then remove, or cancel) are stricter: no "skip backup" option, which is safer but should be a deliberate decision.

### Gaps
- Vanilla Java's handling of an unknown block name inside a chunk palette (widely believed to become air with a log line such as "Recoverable errors when loading section") was not confirmed in a primary source; Mojira only shows the log line alongside other palette errors — [Mojira attachment search result, unverified](https://mojira.dev/MC-125807).
- Whether Fabric (on any version) persisted id maps in `level.dat` and how it handled missing entries there was not verified.

## Luanti (Minetest)

### Takeaway
Luanti never deletes unknown content: each mapblock stores names, an unregistered name gets a dummy node id at load and is shown with the `unknown_node.png` texture; the name survives saves. Cleanup is the job of mods via aliases and LBMs. Missing mods listed in `world.mt` are reported in the log.

### Cited Findings
- **Storage:** each mapblock carries a name-id mapping ("The mapping maps node content IDs to node names") — [Luanti world_format.md](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md)
- **Detection and keep-as-placeholder:** `MapBlock::correctBlockNodeIds` resolves each local id by name; if the name is not registered it calls `allocateUnknownNodeId(name)`, which calls `NodeDefManager::allocateDummy(name)`: a new id with an empty definition but the original name kept. Only if no id can be allocated does it throw "Could not allocate global id for node name" — [Luanti mapblock.cpp](https://github.com/luanti-org/luanti/blob/master/src/mapblock.cpp); [Luanti server.cpp](https://github.com/luanti-org/luanti/blob/master/src/server.cpp); [Luanti nodedef.cpp](https://github.com/luanti-org/luanti/blob/master/src/nodedef.cpp)
- **Rendering/behaviour:** the built-in `unknown` content uses texture `unknown_node.png` on all faces and "Unknown nodes can be dug" (`dig_immediate = 2`) — [Luanti nodedef.cpp](https://github.com/luanti-org/luanti/blob/master/src/nodedef.cpp)
- **Items:** `"unknown"` is "An item that represents every item which has not been registered"; `ItemStack("foobar"):get_description()` returns "Unknown Item" — [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **API warning:** "Note that in some cases you will stumble upon things that are not contained in these tables (e.g. when a mod has been removed). Always check for existence before trying to access the fields." — [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Remap tools for mods:** `core.register_alias` / `register_alias_force` "can be used for maintaining backwards compatibility"; LBMs run on mapblock activation for listed `nodenames` ("Names of non-registered nodes ... will work as well"), once per mapblock (`run_at_every_load = false`) or every activation — [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Missing mods at world open:** `world.mt` lists `load_mod_<mod> = true|false|path`; mods declared but not found produce the log error "The following mods could not be found: ..." (and, if found elsewhere, "Unable to load X as the specified path ... could not be found") — [Luanti world_format.md](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md); [Luanti mod_configuration.cpp](https://github.com/luanti-org/luanti/blob/master/src/content/mod_configuration.cpp)

### Inferences
- Luanti chose "never destroy data": a removed mod's nodes stay as visible unknown blocks that players dig away by hand or a mod cleans with an LBM. This is lossless and reversible (reinstall the mod and the nodes come back) but leaves ugly, collision-bearing placeholder blocks in the world.
- Because Luanti stores names per mapblock, there is no global id to reserve; Mossholm's global id table makes "keep the id reserved" the equivalent safety property.

### Gaps
- Whether the Luanti main menu/server refuses to start when `load_mod_X = true` names a missing mod: the function read only logs (no throw seen in it); the overall start-up outcome was not verified.
- No primary source found for a Luanti UI warning screen about unknown nodes; there appears to be none.

## Vintage Story

### Takeaway
Vintage Story keeps a per-world code-to-id table that never forgets an id; blocks/items whose code is no longer loaded become "missing" placeholders (`IsMissing`), and the server even preserves their block-entity data verbatim so they can come back. Remapping is manual (`/bir`, `/iir` commands) or shipped by mods in `remaps.json`, which triggers a "remappings are required" dialog.

### Cited Findings
- **Id table:** the engine "assigns a per-world unique number to each item and block"; the savegame maps code to id; ids are never removed from the table; two codes cannot be merged into one id ("all ids must be unique") — [VS wiki, Modding:The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- **Missing content becomes placeholders:** when a mod is removed or codes change, the blocks "will become unknown items"; the page gives no backup or warning text beyond the remap dialog — [VS wiki, Modding:The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- **Flag in the API:** `Collectible.IsMissing`: "This value is set by the BlockId- or ItemId-Remapper if it encounters a block/item in the savegame, but no longer exists as a loaded block/item" — [vsapi Collectible.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Collectible.cs)
- **Block entity data preserved:** on the server, if `Block.IsMissing`, `FromTreeAttributes` stores the raw tree and `ToTreeAttributes` writes it back unchanged, so the missing block's data survives save cycles — [vsapi BlockEntity.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/BlockEntity.cs); info text for a code-less block: "Unknown Block with ID " + id — [vsapi Block.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs)
- **Remap commands:** "The commands /bir and /iir let you edit the mapping table", e.g. `/iir remap hyperbasket uberbasket force`; mods can ship remaps in `assets/game/config/remaps.json`, after which players see a dialog that "remappings are required" — [VS wiki, Modding:The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper); `/bir remap <old> <new> force` examples for renamed blocks — [VS wiki, Updating Old Worlds](https://wiki.vintagestory.at/index.php/Updating_Old_Worlds)
- **No built-in removal:** a forum reply notes `/fixmapping applyall` is only for game updates, not removed mods (forum, via search summary) — [VS forum 6239](https://www.vintagestory.at/forums/topic/6239-how-to-remove-missing-blocks-using-the-command/); a third-party mod ("EternalS Doctor") exists to scan and replace missing blocks and warns to back up the entire world first, noting cleanup hits player-placed blocks too — [VS ModDB, mod 62327](https://mods.vintagestory.at/show/mod/62327)
- **Community reports:** threads of mass "missing block ids" appearing in structures, and of blocks becoming "unknown" placeholders after mod removal (third-party guide) — [VS forum 21857](https://www.vintagestory.at/forums/topic/21857-missing-block-ids-one-day/); [Supercraft guide (third-party)](https://supercraft.host/wiki/vintage-story/vintage_story_mod_save_corruption_during_update/)

### Inferences
- VS is the most conservative id design (never forget an id, preserve unknown data byte for byte) and matches Mossholm's "id stays reserved", but it leaves cleanup to admins and third-party mods, which players perceive as a gap.

### Gaps
- Exact rendering of a missing block (texture, collision) and any load-time warning text were not found in primary sources (the remapper lives in the closed `VintagestoryLib`).
- No evidence of an automatic backup on load in VS.

## Terraria tModLoader

### Takeaway
tModLoader deliberately keeps unloaded content: items become "Unloaded Item" carrying the mod name, item name and full saved data, and turn back into the real item when the mod returns; tiles/walls/chests are kept as unloaded placeholders. Removal is explicit, via `/purgeunloaded`. The rationale is reversibility for players who toggle mods.

### Cited Findings
- **Unloaded item:** `UnloadedItem` stores `ModName`, `ItemName` and the original data tag; tooltip lines "Mod: {0}" and "Item: {0}", display name "Unloaded Item" — [tModLoader 1.4.4 UnloadedItem.cs](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/ModLoader/Default/UnloadedItem.cs); [tModLoader 1.4.4 en-US localization](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/Localization/Content/en-US/tModLoader.json)
- **Restore on return:** in `LoadData`, if `ModContent.TryFind(ModName, ItemName, ...)` succeeds, the item is rebuilt (`SetDefaults`, modded prefix, mod data, global data); a guard handles "unloaded items containing unloaded items recursively" caused by "previous bugs" — [tModLoader 1.4.4 UnloadedItem.cs](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/ModLoader/Default/UnloadedItem.cs)
- **Unloaded tiles:** hovering an unloaded tile shows "{modName}: {name}", with the note "Onwards only works in singleplayer" — [tModLoader 1.4.4 UnloadedTile.cs](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/ModLoader/Default/UnloadedTile.cs); localization also has "Unloaded Chest", "Locked Unloaded Chest", "Prefix from unloaded mod: {0}" — [tModLoader en-US localization](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/Localization/Content/en-US/tModLoader.json)
- **Explicit purge:** command "/purgeunloaded [ModName] [-t (purge tiles)] [-w (purge walls)] [-p (confirm purge action)]": "Removes unloaded tiles and walls from the world" — [tModLoader en-US localization](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/Localization/Content/en-US/tModLoader.json)
- **Player experience:** players report e.g. a Calamity item showing as "Unloaded Item, mod: CalamityMod" and tiles turning into "ugly unloaded entities" after a mod update (Steam discussions, via search) — [Steam discussion](https://steamcommunity.com/app/1281930/discussions/0/3774616756097749475); a 2016 commit made "modded tiles preserved when their mods are unloaded and reloaded" — [tModLoader commits listing](https://opencollective.ecosyste.ms/collectives/tmodloader/commits?page=54)
- **Vanilla interop:** "you will lose Modded Tile and Items if you use tModloader worlds/characters in vanilla" — [tModLoader FAQ wiki](https://github.com/tModLoader/tModLoader/wiki/Basic-tModLoader-Usage-FAQ)

### Inferences
- The "opposite design" is justified by Terraria's usage: players frequently enable/disable mods per playthrough and characters travel between worlds, so destroying data on a missing mod would be catastrophic and common. The price is persistent junk placeholders, bugs (recursive wrapping), and partial features (tile info only in single player).
- For Mossholm, tModLoader shows the alternative to "air + reserved id": keep the raw cell data so a returning pack restores it. Mossholm's choice trades reversibility for a clean world, which makes the pre-removal backup the only undo path.

### Gaps
- No primary source found for an explicit design rationale statement from the tModLoader team; the rationale above is inferred.
- Whether tModLoader shows any warning screen at world load about unloaded mods was not verified.

## Factorio

### Takeaway
Factorio has prototype migrations (JSON renames, Lua scripts) applied once per save; content whose prototype disappears without a migration is dropped (ghosts explicitly removed; references in `storage` become invalid). No placeholder is kept.

### Cited Findings
- **Migrations:** "Migrations are a way to fix up a save file which was used in an older version of the game or mod"; files in the mod's `migrations` folder, JSON before Lua, each applied once per save, all of a mod's migrations run when it is added to an existing save — [Factorio Auxiliary Docs 2.1.28, Migrations](https://lua-api.factorio.com/latest/auxiliary/migrations.html)
- **Renames:** "JSON migrations allow changing one prototype into another. This is typically used to rename a prototype." (example `wall` to `stone-wall`); a renamed entity keeps its `unit_number` — [Factorio Migrations](https://lua-api.factorio.com/latest/auxiliary/migrations.html)
- **Removed prototypes:** "When a prototype is removed, any references to it saved in `storage` will also become invalid."; "Ghost entities are not always able to be migrated, in which case they are removed instead." — [Factorio Migrations](https://lua-api.factorio.com/latest/auxiliary/migrations.html)
- **Community expectation / bugs:** a player loading a save without its mods expected "the original modded save should be loaded and all items coming from the mods should be removed", and hit a crash (1.0.0 report) — [Factorio forum p=517775](https://forums.factorio.com/viewtopic.php?p=517775)

### Inferences
- Factorio, like Mossholm, removes missing content; the expectation quoted above ("load and remove") shows players accept removal as long as the load works.

### Gaps
- The exact load-time GUI (mod sync dialog, list of removed prototypes) was not verified in a primary source; I recall a "sync mods with save" option and a migration report but did not confirm it.
- Whether Factorio creates an automatic backup before such a load: not found.

## Lessons: what players expect, data-loss stories, what the backup must guarantee

### Takeaway
Three designs exist: remove with confirm and automatic backup (Forge 1.12, Mossholm's choice), keep as placeholder (Luanti, Vintage Story, tModLoader, Bedrock), remove silently with a log line (modern Forge/NeoForge, Factorio). The recurring complaints are silent loss on autosave, headless servers stuck on interactive prompts, and cleanup tools that cannot tell modded leftovers from player builds.

### Cited Findings
- Forge 1.12 made the backup a precondition: the backup runs after confirmation and *before* the snapshot is applied; a failed backup aborts the load — [Forge 1.12.x GameData.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/registries/GameData.java)
- Forge's backup is a full zip of the world folder with a timestamped name next to the worlds — [Forge 1.12.x ZipperUtil.java](https://github.com/MinecraftForge/MinecraftForge/blob/1.12.x/src/main/java/net/minecraftforge/fml/common/ZipperUtil.java)
- NeoForge today only logs that entries "will be deleted from the save file on next save" — [NeoForge 1.21.1 RegistryManager.java](https://github.com/neoforged/NeoForge/blob/1.21.1/src/main/java/net/neoforged/neoforge/registries/RegistryManager.java)
- Server admins struggled with the interactive `/fml confirm` prompt and the `-Dfml.queryResult` flag placement (forum) — [FTB forum](https://forum.feed-the-beast.com/goto/post?id=1710188)
- Cleanup tools warn that replacement also hits player-placed blocks and require a full-world backup first — [VS ModDB, mod 62327](https://mods.vintagestory.at/show/mod/62327)
- Placeholder designs need defensive code everywhere ("Always check for existence ... e.g. when a mod has been removed") — [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md); tModLoader needed a fix for recursively wrapped unloaded items — [tModLoader UnloadedItem.cs](https://github.com/tModLoader/tModLoader/blob/1.4.4/patches/tModLoader/Terraria/ModLoader/Default/UnloadedItem.cs)

### Inferences
- For Mossholm the backup must: (1) be taken before any write to the world (including the id-table update and any autosave), (2) cover the whole world consistently (with SQLite, a consistent snapshot via the online backup API or `VACUUM INTO` on the writer thread, not a file copy of a live database with a WAL), (3) be verified complete before removal proceeds, aborting otherwise (Forge precedent), (4) carry a timestamped, discoverable name and location shown to the player, (5) never be overwritten by a later backup.
- The screen should list the missing packs (and counts of affected block types), say plainly that the blocks will become air, and give the backup path; Forge's list-plus-count text is a good model. Offering a "load without backup" button is a vanilla habit Mossholm can skip.
- A dedicated server option like Forge's `-Dfml.queryResult=confirm` maps onto Mossholm's explicit start option; it should be a one-shot flag (or config entry that is consumed) so a server does not silently keep deleting content on every future pack removal, and it should still take the backup.
- Keeping the id reserved (Forge dummies, VS never-forgotten ids) is the common safety property even among games that remove the content.
- Mossholm's choice is lossy compared with Luanti/VS/tModLoader; the main counter-argument players raise in those communities is the "I forgot to install the mod" case. The confirmation screen plus mandatory backup is the mitigation; telling the player which pack to install to avoid the loss (Cancel path) addresses the most common cause.

### Gaps
- No quantitative data on how often players lose worlds to missing mods; evidence is anecdotal forum threads.
- One reported problem (restored Forge backup loading once, then ids shifting on second load because of `level.dat` handling) appeared only in a search summary and could not be tied to a specific thread: unverified.
