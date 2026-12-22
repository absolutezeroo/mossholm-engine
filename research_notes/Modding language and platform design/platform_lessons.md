# Lessons from moddable game platforms: data vs configurable components vs scripts, mod API design and versioning

Scope note: researched on 2026-12-22. Sources fetched or searched this session are cited inline. Facts from background knowledge that were not checked this session are kept out of "Cited Findings" and listed under "Gaps" as "unverified", so the report writer can weigh them separately. Search budget ran out before Roblox, Garry's Mod, Starbound, s&box, tModLoader, Space Engineers, Trove and Cube World could be checked against primary sources.

## 1. Per platform: what is data, what is a configurable component, what needs code, and who mods it

### Takeaway
The successful platforms split moddability in three layers: (a) declarative data that anyone can write (JSON/RON/XML/Lua tables), (b) a library of reusable, parameterized engine-provided "behaviors/components" that data attaches by name, and (c) code for anything new. Layer (b) decides how far non-programmers get; every platform hits a wall where new mechanics need code (Vintage Story: content mods "cannot add new behaviors or mechanics"; Bedrock: custom components bind JSON to scripts; Hytale: Java plugins, visual scripting still pending).

### Cited Findings

**Hytale (Early Access since January 2026; verified against hytale.com)**
- Hypixel's official modding post (November 2025) lists four categories: server plugins (Java .jar), data assets (JSON: blocks, items, NPCs, world generation, drop tables), art assets (Blockbench support), and save files (worlds, prefabs). Visual scripting is "planned but not yet available". — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Server plugins are "Extremely powerful and allows deep modifications to the gameplay experience and core server system", but "require programming skills and come with safety concerns". — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Text scripting is explicitly ruled out: "We do not have text-based scripting and we do not intend to add it." The plan is a sandboxed visual system where designers build logic visually and programmers add high-level nodes in Java or C#; long-term node-graph editors for NPCs, interactions and world generation inside the Asset Editor, eventually in-world logic (levers, doors, triggers). — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- The Asset Editor "Supports most asset types, with notable limitations around NPCs, world generation, and interactions"; the Asset Graph Editor was unfinished at the time; docs (GitBook) "in progress"; packaging and dependency management have "friction"; three UI frameworks being consolidated on NoesisGUI. — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Server source code release promised "as soon as we are legally able to", expected "1-2 months after release"; the server is not obfuscated meanwhile. — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Update 8 (December 2026): an "opt-in early preview of the new Asset Editor" ("This is not final yet and will change over time"); Node Editor improvements; interaction assets can no longer contain cycles and a compiled interaction path is capped at 128 interactions; custom UI nesting capped at 256 levels (beyond: a Custom UI error rather than a client crash); "legacy worldgen v1 JSON no longer loads", packs must be rebuilt for typed assets; custom world generators now run on a common pool thread. — [Update 8 Patch Notes](https://hytale.com/news/2026/12/2026-12-07-update-8-patch-notes)
- Update 8 also notes the server-side UI API (Noesis) is still work in progress and not available to plugin authors. — [Update 8 Patch Notes (via search summary)](https://hytale.com/news/2026/12/2026-12-07-update-8-patch-notes)
- "Early plugins" (an `earlyplugins` folder, enabled by a startup flag) do low-level class modification outside the plugin system; Hypixel calls them unsupported. — [GGServers knowledge base](https://ggservers.com/knowledgebase/article/accept-early-plugins-hytale-server/) (third-party host doc)

**Vintage Story**
- Three mod types: theme packs (visuals only), content mods ("don't utilize C# code and are mostly limited to JSONs"; blocks, items, mobs), and code mods ("more complex features and systems that require the use of C# code"); code mods mostly extend content made in content mods. — [VS wiki: Mod Types](https://wiki.vintagestory.at/index.php/Modding:Mod_Types)
- A content mod cannot add new behaviors or mechanics; code mods are needed for that. — [VS wiki: Mod Types (search summary)](https://wiki.vintagestory.at/index.php/Modding:Mod_Types)
- Behaviors are attached in a block's JSON as a `behaviors` array of `{ name, properties }`; "A block behavior encapsulates a modular, reusable feature that can be added to blocks." Base-game examples: BreakIfFloating, CanAttach, Container, Decor, Door, Harvestable, HorizontalAttachable, Ladder, Lockable, OmniRotatable, Pillar, RightClickPickup, Unstable, UnstableFalling, WrenchOrientable. Block entity behaviors go in a separate `entityBehaviors` field; collectible (item) behaviors are a third family. Page marked outdated (documents 1.18.14). — [VS wiki: Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- Block entity behaviors are used mostly by mechanical power blocks; a block needs a block entity class before it can have block entity behaviors. — [VS wiki: Block Entity Behaviors](https://wiki.vintagestory.at/index.php/Modding:Block_Entity_Behaviors); [VS wiki: Asset Patching in Code](https://wiki.vintagestory.at/Modding:Asset_Patching_in_Code)
- JSON assets are parsed into C# classes; patching assets in code is possible but "harder for other mods to find" than JSON patches. — [VS wiki: Asset Patching in Code](https://wiki.vintagestory.at/Modding:Asset_Patching_in_Code)

**Minecraft Bedrock add-ons**
- Custom components attach script behavior to blocks and items through their JSON, like built-in components; script side registers them via `BlockComponentRegistry` / `BlockCustomComponent` (and item equivalents). — [Microsoft Learn: Custom Components](https://learn.microsoft.com/minecraft/creator/Documents/CustomComponents)
- Custom Components V2 headline feature: parameters passed from the component's JSON into the script, for blocks and items; callbacks can use any Script API with the same constraints as ordinary scripts. — [Microsoft Learn: custom components (scripting)](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components)
- Several custom components on one block run in listed order; if a permutation and its base block both list `minecraft:custom_components`, only the permutation's run. — [Microsoft Learn: components tutorial](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/components-tutorial)
- Custom components appeared in 1.21.20. — [JaylyMC Script API docs](https://jaylydev.github.io/scriptapi-docs/features/custom-components.html) (third-party)

**Factorio**
- Startup has a settings stage and a prototype (data) stage; "Mods have no game instance and no standard Lua API during these stages"; each stage's Lua state is discarded afterward ("Any properties the game wasn't looking for are discarded"). In the control stage "prototypes can no longer be modified, and the global `data` variable is no longer accessible"; each mod's control.lua runs in its own persistent Lua state and registers events, remote interfaces and commands. — [Factorio Auxiliary Docs: Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Prototypes (data) are the definitions; control scripts react to events at runtime. — [Factorio modding tutorial (wiki)](https://wiki.factorio.com/Tutorial:Modding_tutorial/Gangsir)

**Luanti (Minetest)**
- Mods declare `name, title, description, depends, optional_depends, author, release, textdomain` in mod.conf; mods load from `games/<gameid>/mods/`, `mods/`, `worlds/<world>/worldmods/`; a world can embed its own game, then "no mods or games are loaded or checked from anywhere else". A "game" (e.g. Minetest Game) is itself a set of Lua mods on the engine. — [Luanti API: Mods](https://api.luanti.org/mods/)
- Client-side mods (CSM) cannot provide textures, sounds or models by themselves; media referenced must already be provided by server mods. — [Luanti docs: limitations](https://docs.luanti.org/for-creators/limitations/) (via search summary)

**Minecraft Java: datapacks vs loaders**
- Fabric injects into Minecraft with the Mixin library; the Fabric wiki warns mixins "can be fragile and at times cause conflicts" and recommends: vanilla features first, then Fabric API, then third-party libraries, own mixins only as a last resort. Fabric API is "intentionally kept relatively small, to make porting Fabric to newer Minecraft versions faster". — [Fabric wiki: introduction](https://wiki.fabricmc.net/_export/xhtml/tutorial:introduction)
- Mojang does not provide a Java modding API; Forge, Fabric and Bukkit-family servers fill the gap. — [Wikipedia: Minecraft modding](https://wikipedia.com/wiki/Minecraft_mod)

**RimWorld**
- PatchOperations modify XML Defs, targeting nodes by XPath (always starting `Defs/`); PatchOperationFindMod makes patches conditional on another mod being loaded (by its About.xml name). — [RimWorld wiki: XML Patches](https://rimworldwiki.com/wiki/Modding_Tutorials/Xml_Patches); [RimWorld wiki: PatchOperations](https://mail.rimworldwiki.com/wiki/Modding_Tutorials/PatchOperations)
- Community framework XML Extensions adds more patch operations (e.g. `selectSingleNode`, `SetScope` for performance). — [XML Extensions changelog](https://steamcommunity.com/sharedfiles/filedetails/changelog/2574315206)

**Stardew Valley (SMAPI + Content Patcher)**
- Every SMAPI mod or content pack has a manifest.json; content packs declare their framework with `ContentPackFor` (UniqueID `Pathoschild.ContentPatcher`, MinimumVersion). — [Stardew wiki: Manifest](https://stardewvalleywiki.com/Modding:Modder_Guide/APIs/Manifest)

### Inferences
- Vintage Story is the closest analogue to Mossholm's current RON model: named, parameterized behaviors attached in data, a separate family for block entities and for items, and code for new behaviors. Its split of "block behavior / block entity behavior / collectible behavior" maps directly to Mossholm's next features (items, block entities like chests and furnaces).
- Bedrock's evolution (JSON components first, then "custom components" = a JSON name bound to a script, then V2 with JSON parameters) is the pattern Mossholm should plan for: once scripting exists, a script-defined component should be attachable in RON exactly like an engine component, with typed parameters from data. That keeps the "data attaches by name" surface stable while the implementation moves from engine to script.
- Hytale shows a third route: no text scripting at all, Java plugins for programmers, data + visual graphs for designers. One year in, the visual layer is still incomplete (Asset Editor preview, Asset Graph Editor unfinished, UI API unavailable), so "modders can do almost everything without code" was not reached at launch even with a large studio.
- Hytale's Update 8 caps (no cycles, 128 interactions per compiled path, 256 UI nesting levels, error instead of crash) are the same kind of bounds Mossholm needs for data-defined logic on a 1000-player server.

### Gaps
- Roblox, Garry's Mod, Starbound, s&box, tModLoader, Space Engineers: not checked this session. Unverified background: Roblox is code-first (Luau scripts on an Instance tree with typed properties; data = Instance properties set in Studio); Garry's Mod is Lua code throughout (entities, SWEPs, gamemodes) with client Lua sent by the server (a long-standing security concern); Starbound uses JSON assets plus Lua scripts and JSON-patch (RFC 6902) `.patch` files; s&box uses C# compiled and hot-reloaded, with code distributed to clients; tModLoader is C# with mods auto-downloaded from the server when joining; RimWorld code mods use C# with Harmony runtime patching.
- Bedrock: the full list of built-in block/item JSON components and the point where creators must switch to scripts was not enumerated from a primary source.
- Hytale: how data assets reach clients (assumed streamed by the server, given the "no client mods" policy) is not stated in the official post.

## 2. How far data-driven components went before scripts were needed, and what modders complain about

### Takeaway
Data plus a fixed component library covers content (new blocks/items/mobs that reuse existing mechanics) but not new mechanics. The friction points are: components that are close but not configurable enough, documentation that lags (VS wiki pages marked outdated; Hytale docs "in progress"), patching other mods' data being conflict-prone, and the jump from data to code being steep.

### Cited Findings
- Vintage Story: content mods cannot add new behaviors or mechanics; code mods are needed for that. — [VS wiki: Mod Types](https://wiki.vintagestory.at/index.php/Modding:Mod_Types)
- Vintage Story behavior and block entity behavior wiki pages are flagged outdated / possibly not matching the latest update; the block JSON property table is incomplete. — [VS wiki: Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors); [VS wiki: Block Entity Behaviors](https://wiki.vintagestory.at/index.php/Modding:Block_Entity_Behaviors); [VS wiki: Block Json Properties](https://wiki.vintagestory.at/index.php/Block_Json_Properties)
- Bedrock needed "custom components" (JSON-declared, script-implemented) because built-in JSON components could not express custom behavior; `minecraft:custom_components` initially required the Beta APIs experimental toggle. — [Microsoft Learn: Custom Components](https://learn.microsoft.com/minecraft/creator/Documents/CustomComponents); [Microsoft block components reference](https://docs.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponentslist)
- Hytale admits "modding maturity is wildly uneven depending on what you want to build" and that some client behaviour is not yet exposed to the server; Asset Editor limited around NPCs, world generation and interactions. — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Hytale players asked for UI and keybind modding support through the official suggestions board. — [Hytale suggestion: UI and Keybind Modding Support](https://hytale.com/suggestions/69cbe5c27d9fa826113c5fef)
- RimWorld: PatchOperationFindMod "will execute once for every def xml file in every mod, including core" (performance complaint); FindMod failures are hard to diagnose from logs. — [Ludeon forum post](https://ludeon.com/forums/index.php?msg=489975); [RimWorld modding guide gist](https://gist.github.com/Lanilor/e36af29ce5ce725b9b29768c63b00ef2)
- Vintage Story: patching assets in C# is "harder for other mods to find" than JSON patches. — [VS wiki: Asset Patching in Code](https://wiki.vintagestory.at/Modding:Asset_Patching_in_Code)

### Inferences
- The lesson for Mossholm: the breadth and parameterization of the generic component library (the layer between data and script) is the main lever for "almost everything without much Rust". Each component needs a documented schema generated from code (to avoid the VS "outdated wiki" problem), e.g. a schema/reference generated by an xtask from the Rust types.
- Data-level modifications of other mods' content should stay declarative and introspectable (who changed what), since code-level patching hides changes from other mods.

### Gaps
- No primary-source survey of what Bedrock or Vintage Story modders complain about most; forum/Reddit sentiment was not gathered within budget.

## 3. Mod API stability and versioning: what makes ecosystems survive engine updates

### Takeaway
Two working models: (1) Bedrock's explicit semver-versioned API modules with a stable track (backward compatible within a major) and an opt-in beta track (no guarantees, world-level experiment toggle); (2) data-format versioning with automatic migration (Content Patcher's `Format` field, Factorio's JSON/Lua migrations). The failure model is "mods hook engine internals" (Mixins, Hytale plugins compiled against a specific server, early plugins), which forces a rebuild of every mod at every update.

### Cited Findings
- Bedrock script modules use semver independent of the game version; three tracks: stable (`1.1.0`), beta (`1.3.0-beta`), internal (`1.4.0-internal`, not usable). Stable APIs "should not change in functionality across releases where minor or patch versions are incremented"; a pack depending on `1.3.0` may be satisfied by `1.8.0` (like npm `^`); major bumps break compatibility, and "Minecraft may support multiple major versions of APIs in the future". — [Microsoft Learn: Script Module Versioning](https://learn.microsoft.com/en-us/minecraft/creator/documents/scriptversioning)
- Bedrock beta APIs "do not follow the rules of semantic versioning... even minor version increments can include backwards-compatibility breaking changes"; beta versions increment with major releases "without having an automatic upgrade", and require the "Beta APIs" experiment enabled per world. — [Microsoft Learn: Script Module Versioning](https://learn.microsoft.com/en-us/minecraft/creator/documents/scriptversioning)
- 2.0.0-beta script APIs introduced in 1.21.70 previews ("Scripting V2"). @minecraft/server version mapping table runs 1.0.0 (game 1.19.70) to 1.17.0 (1.21.60): roughly one minor per game release. — [Microsoft Learn: Script Module Versioning](https://learn.microsoft.com/en-us/minecraft/creator/documents/scriptversioning)
- Bedrock 1.26.40 ships @minecraft/server 2.9.0 stable plus 2.10.0 beta. — [Microsoft Learn: 1.26.40 release notes](https://learn.microsoft.com/en-us/minecraft/creator/documents/update1.26.40) (via search summary)
- Factorio migrations: each save records applied migration files so none runs twice; JSON migrations handle prototype renames/replacements, Lua migrations fix game state; `on_configuration_changed` fires when game or mod version, mod set, startup settings or prototypes change. — [Factorio Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Content Patcher uses the pack's `Format` field to convert an old content pack to the latest version at load time without changing files; "content packs work indefinitely without manual updates", although game changes may sometimes break them. — [smapi.io: cp-migrate](https://smapi.io/cp-migrate); [Stardew wiki: Migrate to 1.6](https://stardewvalleywiki.com/Modding%3AMigrate_to_Stardew_Valley_1.6). Note: the two sources cite different Format values for 1.6 (2.0.0 vs 2.8.0).
- Fabric: Minecraft 26.1 switched to Mojang's official mappings; renames "will not be handled by the migrate mappings tools", so authors update code by hand. Fabric's contributing rules: a Minecraft breaking change in one area is not a reason to break unrelated parts of Fabric API. — [Fabric docs: Porting to 26.1](https://docs.fabricmc.net/develop/porting/fabric-api); [Fabric CONTRIBUTING](https://github.com/opekope2/fabric/blob/1.20.6/CONTRIBUTING.md)
- Hytale: a plugin is compiled against a specific server version; Update 7 removed older server methods, requiring rebuilds. — [Run On Flux guide](https://runonflux.com/games/hytale/guides/mods) (third-party). Update 6: servers and plugins need a rebuild after a network protocol change. — [Update 6 Patch Notes](https://hytale.com/news/2026/8/update-6-patch-notes) (via search summary). Update 8 breaking changes: block and chunk packets now need a chunk grid network ID ("This breaks compatibility with many existing modded block interactions"), changed `WorldChunk`/`BlockChunk` signatures, new abstract `PermissionProvider.getUsersInGroup`, worldgen v1 JSON no longer loads; the debug draw `Text` shape is "explicitly not a stable API"; release builds now publish a sources jar. — [Update 8 Patch Notes](https://hytale.com/news/2026/12/2026-12-07-update-8-patch-notes)
- Hytale's official post makes no versioning/compatibility promise and says the team "cannot guarantee data integrity". — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Hytale Update 8 deprecates `Directional`/`Point` knockback types in favour of `Angled`/`Radial` while "old configs still work for now". — [Update 8 Patch Notes](https://hytale.com/news/2026/12/2026-12-07-update-8-patch-notes)

### Inferences
- For Mossholm: give each RON schema a format version per file kind with load-time migration (Content Patcher model) so packs keep loading; give the future script API semver modules with a stable/experimental split where experimental needs an explicit world/server opt-in (Bedrock model). Never expose engine internals to mods (no "early plugins").
- Hytale's experience (rebuild every plugin after protocol changes, breaking data schemas like worldgen v1 removal) is the cost of shipping a mod surface before stabilizing it; a deprecation window ("old configs still work for now") softens it.
- Keep the public surface small (Fabric API lesson): a small stable core ports faster than a large one.

### Gaps
- Factorio's API changelog/breaking-change policy and the 2.0 migration experience were not fetched (unverified: Factorio publishes per-version API changelogs and breaks freely at major versions such as 1.1 to 2.0).
- Luanti `min_minetest_version` and the `core.features` table (feature-detection flags) were not found in the fetched page; unverified background: mods test `core.features.<flag>` rather than version numbers.
- Roblox deprecation policy not checked (unverified: Roblox rarely removes APIs, marks them deprecated, because published experiences must keep working).

## 4. Load order, dependencies, conflicts and overriding other mods' content

### Takeaway
Multi-pass loading (Factorio: base, updates, final-fixes across all mods) and declarative patching (RimWorld XPath, Starbound JSON patch, Content Patcher, VS JSON patches) are the proven ways to let mods modify each other's content; the last-pass "final fixes" is the main source of conflicts and should be used sparingly.

### Cited Findings
- Factorio settings and data stages each run three passes over every enabled mod: `data.lua`, `data-updates.lua`, `data-final-fixes.lua`, each pass across all mods before the next; "The game tracks which mod changed which prototype." The `-updates` pass lets mods adjust other mods' prototypes "without relying on dependency order". — [Factorio Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Multi-phase loading was implemented in Factorio 0.11 after a community request. — [Factorio forum](https://forums.factorio.com/viewtopic.php?p=50399)
- Forum advice: treat final-fixes "as if it was read only" and avoid it where possible, as the most likely source of inter-mod conflicts. — [Factorio forum: data, data-updates and data-final-fixes](https://forums.factorio.com/viewtopic.php?p=330468)
- Luanti: `depends` = must load before; `optional_depends` = same without error; overriding a dependency's media is possible but "discouraged"; when media names collide, the parent folder's file wins. — [Luanti API: Mods](https://api.luanti.org/mods/)
- RimWorld XPath PatchOperations and conditional FindMod; XML Extensions custom operations interfere with other mods' Defs caches. — [RimWorld wiki: XML Patches](https://rimworldwiki.com/wiki/Modding_Tutorials/Xml_Patches); [RimWorld modding guide gist](https://gist.github.com/Lanilor/e36af29ce5ce725b9b29768c63b00ef2)
- Content packs declare the framework they target and minimum version (`ContentPackFor`). — [Stardew wiki: Manifest](https://stardewvalleywiki.com/Modding:Modder_Guide/APIs/Manifest)

### Inferences
- Mossholm's pack loader could adopt: (1) declared dependencies and optional dependencies; (2) a deterministic order (topological, ties by id); (3) a "define" pass then a "modify" pass that edits other packs' entries through a declarative patch format, with the loader recording provenance (which pack changed which field) for the content report; (4) conflicts (two packs setting the same field) reported, not silently last-wins.

### Gaps
- Starbound JSON-patch, Vintage Story JSON patch format, Bedrock pack stacking order: not fetched.

## 5. Multiplayer: syncing mods to clients without sending code; server-only vs client-required

### Takeaway
Three models: (a) server sends data and media only, client runs a fixed engine (Luanti media, Hytale's "no client mods", Bedrock packs); (b) everyone runs identical mod code in lockstep, synced by download (Factorio); (c) server sends code (Garry's Mod, Roblox, s&box). Mossholm's rule (no code to the client) puts it in model (a), whose limit is that every client-side behavior must be an engine feature parameterized by data.

### Cited Findings
- Hytale: "we don't intend to support any client mods", to avoid "a fragmented ecosystem" where servers need different modded clients and keep the client "stable, secure, and consistent"; players should join any modded server without installing anything. — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Luanti transfers files in `textures`, `sounds`, `media`, `models`, `locale`, `fonts` to clients; only whitelisted formats (png/jpg/tga, ogg, x/b3d/obj/gltf/glb, ttf/woff); ~16 MB per file limit. — [Luanti API: Mods](https://api.luanti.org/mods/)
- Luanti remote media: the client fetches an index of SHA1 hashes from an HTTP server and downloads only missing files, falling back to the UDP connection; since 5.12.0 a GET request, supporting static hosting. — [Luanti docs: Remote media](https://docs.luanti.org/for-server-hosts/remote-media/)
- Luanti 5.15.2 fixed a mod-security sandbox escape (CVE-2026-40960; exploitable with LuaJIT). — [CraftedSignal CVE feed](https://feed.craftedsignal.io/tags/cve-2026-40960/); [GamingOnLinux](https://www.gamingonlinux.com/2026/04/luanti-formerly-minetest-v5-15-2-brings-critical-security-updates/comment_id=292979)
- Factorio lockstep: joining players download an already-migrated save; `on_load` may only re-set metatables, re-subscribe conditional handlers and make local references, "Doing anything other than [these] will lead to desyncs, breaking both multiplayer and replays"; event registrations must match across players. — [Factorio Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Hytale Update 8: mod keybinds saved per player in settings.json; custom UI is server-defined with nesting/markup limits that now return an error instead of crashing the client. — [Update 8 Patch Notes](https://hytale.com/news/2026/12/2026-12-07-update-8-patch-notes)

### Inferences
- For model (a), Luanti's content-addressed media cache (hash index, download only missing, optional HTTP CDN) is a direct template for sending pack assets to Mossholm clients.
- Hytale's server-defined UI (with hard limits) and formspecs in Luanti show that UI can be data sent by the server; Mossholm will need a similar bounded UI description for chests/furnaces/crafting.
- Even sandboxed Lua had escapes (Luanti CVE); a server-only scripting runtime limits blast radius to the server host, which supports Mossholm's "no code to clients" rule.

### Gaps
- Bedrock: how behavior/resource packs are pushed to clients when joining a server, and whether scripts run client-side, not fetched (unverified: packs download on join; scripts run on the server/host).
- Factorio mod-sync on join (auto-download from the mod portal, mod checksum checks) not documented on the fetched page.
- Roblox / Garry's Mod / s&box code distribution not checked.

## 6. Distribution and discovery

### Takeaway
Every thriving ecosystem has a single canonical portal integrated with the game (Factorio mod portal, ContentDB, Modrinth/CurseForge, Steam Workshop); Hytale named distribution a "top priority" but shipped with "friction" and later added a Mod Browser with no paid mods.

### Cited Findings
- Hytale: packaging and dependency management have "friction"; distribution is "one of our top modding priorities". — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Hytale Update 6 announced a Mod Browser with no paid mods. — [Update 6 Patch Notes](https://hytale.com/news/2026/8/update-6-patch-notes) (via search summary)
- Hytale server manual: mods from sources like CurseForge go in `mods/`; the HytaleServer jar is to be published to a Maven repository as a dependency. — [Hytale Server Manual](https://support.hytale.com/hc/en-us/articles/45326769420827-Hytale-Server-Manual) (via search summary)
- Luanti mod.conf `release` field is for ContentDB internal use (ContentDB is Luanti's official package site). — [Luanti API: Mods](https://api.luanti.org/mods/); example package: [ContentDB](https://content.luanti.org/packages/luk3yx/sscsm/)

### Gaps
- Factorio mod portal in-game browsing, Modrinth API, Steam Workshop integration details not fetched.

## 7. Failures: where modding stagnated or broke, and why

### Takeaway
The documented failure patterns: promising an official API and never shipping it (Minecraft Java, 2012), shipping a mod surface without stability guarantees (Hytale Early Access rebuild churn), and relying on engine-internal patching that breaks every version (Mixins).

### Cited Findings
- Mojang hired Bukkit's developers in February 2012 to build an official modding API; Jeb told Kotaku the plan was to build "a proper modding API". — [Kotaku](https://kotaku.com/minecrafts-new-boss-puts-mod-improvements-in-game-book-5865106)
- Mojang still provides no Java modding API; community loaders fill the gap. — [Wikipedia: Minecraft modding](https://wikipedia.com/wiki/Minecraft_mod)
- Notch announced mod plans and changed them 30 minutes later due to "overwhelming feedback". — [PC Gamer](https://pcgamer.com/notch-reveals-minecraft-mod-plans-changes-them-30-minutes-later-due-to-overwhelming-feedback)
- Fabric: maintaining mods for two loaders is time-consuming (a developer's comment); mixins fragile; tooling (Retromod) now tries to predict mixin breakage across versions. — [Fireplace gist](https://gist.github.com/The-Fireplace/d092f25e892a46902ecdec68dee2b938); [Fabric wiki](https://wiki.fabricmc.net/_export/xhtml/tutorial:introduction); [Retromod on CurseForge](https://www.curseforge.com/minecraft/mc-mods/retromod/files/8438141)
- Hytale (development restarted after cancellation in 2025, see "HYTALE IS SAVED!") launched modding with crashes "severe enough to cause data loss", unfinished editors, and breaking plugin changes across Updates 6 to 8. — [HYTALE IS SAVED!](https://hytale.com/news/2025/11/hytale-is-saved); [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status); [Update 8 Patch Notes](https://hytale.com/news/2026/12/2026-12-07-update-8-patch-notes)

### Inferences
- The reason given for shelving Minecraft's API (integration complexity in a fast-changing game) comes from low-authority sources only; the safe lesson is structural: an API added late to a codebase not designed around it is hard to ship. Mossholm's "survival game is itself a pack on the public surface" rule is the antidote (the API exists because the game uses it).

### Gaps
- Starbound (modding stagnated after 1.4 when development ended), Cube World (no modding support, development silence), Trove: not checked; reasons not sourced this session.
- The reasons for the 2012 Minecraft API shelving lack a primary source (mc-mod.net and accelerated-ideas.com are low-authority).
