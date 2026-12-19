# Block tags in Minecraft Java data packs, Fabric and NeoForge (with a note on Bedrock)

Scope: how Minecraft's tag system works (file format, merging, errors, resolution, network sync) and how mod loaders extend it (conventional `c:` tags, NeoForge `remove`), as a genre reference for Mossholm's RON content packs. Behavior described only; no code copied. Research date: 2026-12-20 (current Java versions are numbered 26.x).

## 1. Data-pack tag files: folder layout and JSON fields

### Takeaway
A tag is a JSON file at `data/<namespace>/tags/<registry>/<path>.json` whose id is `<namespace>:<path>`. It holds `values` (ids, `#tag` references, or `{id, required}` objects) and an optional `replace` flag. The registry folders were renamed from plural to singular in 1.21 (snapshot 24w19a).

### Cited Findings
- Tag files are under `data/<namespace>/tags/`, then a folder named after the registry (`block`, `item`, `function`...), then the JSON file. The id is `<namespace>:<path>`, and paths can nest: `data/wiki/tags/block/foo/example.json` is the tag `wiki:foo/example`. — [Tag (Java Edition), minecraft.wiki](https://minecraft.wiki/w/Tag_(Java_Edition))
- The 1.21 rename: snapshot 24w19a renamed `items`→`item`, `blocks`→`block`, `entity_types`→`entity_type`, `fluids`→`fluid`, `game_events`→`game_event`. Snapshot 24w21a renamed `functions`→`function`. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition)); the Fabric wiki confirms that before 1.21 paths were plural (`tags/blocks/`) — [Fabric wiki, tutorial:tags](https://wiki.fabricmc.net/_export/raw/tutorial:tags)
- The intro of the block tag page: "Block tags are stored under the folder `data/<namespace>/tags/block` of a data pack". It also says they are used "in advancement and world generation files to determine which block types meet a condition" and that "Some block tags enable special behavior for the contained blocks." — [Block tag (Java Edition)](https://minecraft.wiki/w/Block_tag_(Java_Edition))
- For registries that are not Minecraft's own (mod registries), NeoForge documents an extra namespace level: `data/<tag_namespace>/tags/<registry_namespace>/<registry_path>/<tag_path>.json`. — [NeoForge docs, Tags](https://docs.neoforged.net/docs/resources/server/tags)
- Root fields:
  - `replace`: optional boolean, default `false`. It sets "Whether or not the contents of this tag should completely replace tag contents" from lower-priority packs. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
  - `values`: a list. Each entry is one of three forms: an object id string; a tag reference string prefixed with `#`; or an object with `id` (an id or a `#tag`) and `required`. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition)); [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
  - `required` defaults to `true`, and a plain string entry counts as required. An entry with `required: false` is skipped when its target is missing, which "prevent[s] load errors when a referenced object is missing". — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
  - `remove` is not vanilla. NeoForge adds it as "A finer-grained way to remove entries from the tag again, if present. Optional, NeoForge-added." — [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
- The `#` prefix marks a tag id where the game uses one (commands, JSON fields). — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
- Entry order is preserved. Reading follows the order written in the file and recurses into sub-tags. Order does not matter for membership checks, but it does for some consumers: loom patterns, enchantment tooltips, goat horn variants, superflat and world presets, function execution, and recipe previews. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
- History:
  - 1.13: block and item tags in 17w49a; function tags in 17w49b; nested tags and `replace` in 17w50a.
  - 1.14: fluid and entity type tags.
  - 1.16.2 (20w30a): the optional `required` entries.
  - 1.18.2 (22w06a): "tags for any registry"; biome tags in 22w07a.
  - 1.19.4: damage type tags.
  - 1.20.5: enchantment tags.
  - 1.21: the folder renames.
  - 1.21.6: dialog tags. 1.21.11: timeline tags.
  - 26.1: potion, villager trade and configured feature tags.
  - 26.4 (snap3): block sound set tags.
  — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
- Vanilla had 319 block tags at the time of reading, plus 12 removed tags listed separately. — [Block tag (Java Edition)](https://minecraft.wiki/w/Block_tag_(Java_Edition))

### Inferences
- The shape is small: a namespaced id, a path that can nest, an ordered list of ids or tag references, a per-entry optional flag, and a replace flag. It maps directly to RON (for example a struct with `values: [Entry]`, where `Entry` is `Id(..)`, `Tag(..)` or `{ id, required }`).
- The 1.21 rename shows that a folder layout is part of the public format. Choosing singular registry folder names from the start avoids a breaking migration.
- Keeping entries ordered costs little and leaves room for consumers that care about order (for example a creative-menu listing).

### Gaps
- I did not find an official Mojang changelog page for 1.13 or 1.21 that restates these points; the history comes from minecraft.wiki's history table.

## 2. Merging across several data packs; load order; `replace`

### Takeaway
Tags are the exception to "last pack wins": files with the same id merge additively in data-pack load order. A pack whose file has `replace: true` discards everything from lower-priority packs for that tag. Packs loaded after it still append to it.

### Cited Findings
- General rule for data pack files: "If a file exists in multiple data packs only the file in the last data pack is used." The tag exception: "tag files without "replace": true merge their content with the files loaded from earlier packs." — [Data pack, minecraft.wiki](https://minecraft.wiki/w/Data_pack)
- Load order is per world: "The loading order of data packs is stored in the level.dat file." It can be changed in the Data Packs screen at world creation and with `/datapack`. — [Data pack](https://minecraft.wiki/w/Data_pack)
- Merge rule: a higher-priority pack with `replace: false` has its contents appended to the lower-priority versions. With `replace: true`, it "fully replaces all lower versions". Values are "appended at the end of the resulting in-memory tag" in data-pack load order. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
- NeoForge on the same rule: "Overriding tag files is generally additive instead of replacing", unlike most data files, which replace. `replace` means "Whether to remove all pre-existing entries before adding your own (true) or just add your own (false)." — [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
- The Fabric wiki discourages `replace: true` because it "may break compatibility with other mods". — [Fabric wiki, tutorial:tags](https://wiki.fabricmc.net/_export/raw/tutorial:tags)
- Fabric datagen exposes `setReplace(true)`, and an option to "forcefully add a tag and ignore the broken format" (`forceAddTag`). For references to other tags it recommends `addOptionalTag`, "as the tag's contents may not be loaded during datagen". — [Fabric docs, Tag generation](https://docs.fabricmc.net/develop/data-generation/tags)
- Since 1.19 (22w11a), a pack's `pack.mcmeta` can "apply filters which block files from packs applied before the current pack". This is another way to remove an earlier pack's tag file outright. — [Data pack](https://minecraft.wiki/w/Data_pack)
- In 1.21.2, Fabric API removed resource conditions on tags: "Tags can no longer have resource conditions." — [Fabric for 1.21.2 blog](https://fabricmc.net/2024/10/14/1212.html)

### Inferences
- Effective semantics. Let P1..Pn be the packs in load order. Find the last pack Pk whose file for this tag has `replace: true`. The tag is then the ordered concatenation of the files of Pk..Pn, and the entries of P1..P(k-1) are lost. Vanilla has no way to remove a single entry: a pack either replaces the whole tag or filters the file. NeoForge's `remove` exists to fill that gap.
- For Mossholm, an additive merge with no `replace` (or a `replace` that is reported loudly) plus an explicit per-entry `remove` is the safer design. This aligns with the "content addable without code changes" goal: one pack can never silently erase another pack's membership.
- Load order must be deterministic and recorded per world, as level.dat does. Otherwise the result of a `replace` or `remove` depends on the order packs happen to be discovered in.

### Gaps
- Whether NeoForge's `remove` is applied per file before merging or after the whole merge, and whether it can reference `#tags`: the docs line is one sentence, not verified further.
- The exact `/datapack enable ... first|last|before|after` semantics are not covered on the Data pack page I read.

## 3. Errors: missing ids, missing tags, cycles; fatal vs warning

### Takeaway
A missing required entry (block id or referenced tag) makes that whole tag fail to load. It is logged as "Couldn't load tag X as it is missing following references: ...", and the tag is effectively emptied. A cycle between tags is a loading failure. Historically one bad tag cascaded into all tags failing. Tags that silently become empty have broken gameplay badly enough that the community wrote mods to keep the valid entries.

### Cited Findings
- Cycles: "a circular reference causes a loading failure." — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition)). NeoForge: circular tag dependencies prevent the datapack from loading. — [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
- Missing required entry: "If the entry is required, but the object is not present, the tag will not load." — [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
- Log format (1.19.x): the message is "Couldn't load tag luigis_mansion:items/poltergust_3000/music_cannot_overwrite as it is missing following references:", followed by each missing reference with "(from <pack>)". One bug had each reference printed once per loaded pack; it was resolved as Cannot Reproduce in 2023. — [MC-253229 (mojira.dev mirror)](https://mojira.dev/MC-253229)
- Historic cascade (1.14.4): "A malformed tag in a data pack will prevent all data tags from loading". A tag referencing a missing item or tag, referencing itself, or having a bad id stopped every tag from loading. The visible symptom was natural leaves decaying because `minecraft:logs` never loaded. It was closed as a duplicate of MC-135501, "Invalid tag inside another tag silently fails to reload data packs" (Fixed). — [MC-157190](https://mojira.dev/MC-157190); [MC-135501](https://bugs.mojang.com/browse/MC-135501)
- Related cascades in other tag kinds:
  - MC-259772: an invalid reference in one pack's tick/load function tag stops the tick/load functions of all other packs.
  - MC-164446: an invalid function inside a function tag makes the whole tag invalid.
  — search summary of [MC-259772](https://bugs-legacy.mojang.com/browse/MC-259772) and [MC-164446](https://bugs-legacy.mojang.com/browse/MC-164446) (ticket pages themselves not opened; treat as secondary)
- Failed reload is atomic: "If data pack reload fails, changes are not applied and the game continues using previous data." And: "Changes to data pack list are stored only after successful reload." — [Data pack](https://minecraft.wiki/w/Data_pack)
- Whole-tag loss in practice: the mod "Load My F***ing Tags" exists to "prevent Minecraft from throwing out an entire tag of its contents if one or more entries within the tag are invalid." Its example: one invalid entry added to `minecraft:mineable/pickaxe` makes every pickaxe-mineable block unmineable, which "breaks the game". It supports versions 1.17.1 through 26.4 on Fabric, Forge and NeoForge, which suggests the vanilla behavior is still current. — [LMFT on Modrinth](https://modrinth.com/mod/lmft)
- The "Forgiving Tags" mod reportedly does the same: it skips the missing entry and keeps the rest. Third-party claim. — [Forgiving Tags (modpackindex)](https://www.modpackindex.com/mod/214068/forgiving-tags)
- Forge once had a bug in `TagGroup.Loader` that used `HashSet` instead of `LinkedHashSet`, losing entry order. LMFT patched it. — [LMFT on Modrinth](https://modrinth.com/mod/lmft)
- Modpacks hit missing `forge:`/`c:` tags during the 1.21 migration. A datapack exists that "Fixes empty tags error in recipes in JEI". — [common_tags_fix on Modrinth](https://modrinth.com/datapack/common_tags_fix)

### Inferences
- The vanilla policy is "all-or-nothing per tag". One pack's broken entry empties a tag that many other packs contribute to, and the failure shows up only as a log line. This is the single biggest pitfall to avoid.
- Better options for Mossholm, either:
  - (a) reject the pack set at load with a typed error that names the pack, file and entry; or
  - (b) drop only the bad entry and report it in a content report.
  Never empty the whole tag silently.
- An explicit optional flag per entry (`required: false`) is still valuable for soft cross-pack dependencies, for example a tag that lists another pack's block only if that pack is installed.
- Cycle detection must be part of resolution (a DFS with visiting/visited marks) and reported with the cycle path.

### Gaps
- The exact current (26.x) behavior is not confirmed from a primary source: whether a failing tag is dropped (empty) while the reload still succeeds, or whether the reload fails. The NeoForge docs say "the tag will not load", and the LMFT description says the whole tag is thrown out. Together these suggest per-tag dropping, not reload failure. Unverified at source level.
- The exact current wording of the error log in 26.x is not verified (the quoted text is from 1.19).

## 4. Resolution: sets at load, block vs block state, registry tags, TagKey / HolderSet

### Takeaway
Tags are resolved at data load into flat sets of registry entries and bound to those entries. A tag names registry objects (blocks), never block states. Code checks membership through a `TagKey` (a typed, interned key) on a registry entry (`Holder`); `BlockState.is(tag)` delegates to the state's block. Since 1.18.2 every registry can have tags.

### Cited Findings
- "A block tag is a group of blocks." Where a tag's behavior depends on state, the condition lives in game logic, not in the tag. For example, `campfires` "takes effect only if the block has the `lit`, and `waterlogged` block states" with given values, and `bee_attractive` needs `waterlogged` false. — [Block tag (Java Edition)](https://minecraft.wiki/w/Block_tag_(Java_Edition))
- The network form of a tag is a list of numeric registry ids (VarInt) of registry objects (blocks, items...), not of states. — [Java Edition protocol/Packets, Update Tags](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- In 22w06a / 1.18.2, `TagKey` became "a key/identifier for a tag", interned as a singleton. "`TagKey` itself is not associated with any items." Methods like `BlockState#isIn` (Yarn name) take a `TagKey`. Registry entries (`RegistryEntry` in Yarn, `Holder` in Mojang mappings) check membership with `isIn(tag)`. A `RegistryEntryList` (`HolderSet`) is either "named" (a tag, formerly `Tag.Identified`) or "direct" (values listed inline). — [apple502j, 22w06a docs gist](https://gist.github.com/apple502j/4f0eaabb1d178cc92f0940b40361933b) (community documentation by a Fabric contributor)
- "Registration is now a hard requirement in 1.18.2": an unregistered block or item cannot be tagged, and the game crashes. — same gist
- NeoForge: create a key with `TagKey.create(Registries.BLOCK, id)`. For the general case, go through `registryAccess().lookupOrThrow(...).getOrThrow(tag)` to get a `HolderSet`. `BlockState` and `ItemStack` have an `is(tag)` helper. `HolderSet` is what data components and registry bootstrap use. — [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
- In 1.21.2, `Registry` implements the lookup interface, and tag `HolderSet`s are obtained with `getOptional`/`getOrThrow` from a `TagKey`. — [Fabric for 1.21.2](https://fabricmc.net/2024/10/14/1212.html)
- Registries that have vanilla tags today: banner pattern, block, block sound set, damage type, dialog, enchantment, entity type, fluid, function, game event, instrument, item, painting variant, point of interest type, potion, timeline, villager trade, and the worldgen registries (biome, feature, flat level generator preset, structure, world preset). Some file types (loot tables, recipes, predicates...) can be tagged in specific JSON fields without a vanilla registry. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))

### Inferences
- A tag is a set of blocks, not of states. This keeps tags orthogonal to state properties, and it is right for Mossholm, where a block type is the unit packs name. State-dependent behavior stays in the mechanic, as vanilla does with `campfires`.
- Resolution happens once at load, flattening nested `#refs` into a set of ids. Lookups at play time are then a membership test on a resolved structure, never a graph walk.
- Mossholm assigns dense `BlockId`s, so a resolved tag can be a bitset indexed by `BlockId` (or each block can carry a small bitset of tag indices). Both give constant-time tests in the tick. Minecraft's design (tag set stored on each registry entry, plus a per-tag list) is the same idea.
- A `TagKey`-like typed handle (registry kind + id) prevents mixing block tags with item tags at compile time. This maps naturally to a Rust newtype per registry.

### Gaps
- No primary source found that states how vanilla stores bound tags internally (for example a set on `Holder.Reference`) or the cost of `is(tag)`. Performance numbers for tag lookups were not found. Vanilla tag checks are believed to be cheap set lookups, but this is unverified.
- Whether 1.21.2 changed tag loading to happen together with registry loading ("pending tags") is unconfirmed. Fabric's notes only mention the removal of the `TAGS` reload listener key and of resource conditions on tags.

## 5. Network: the `update_tags` packet

### Takeaway
The server sends the resolved tags to the client as numeric id lists per registry in a clientbound `update_tags` packet. It is sent in the configuration phase and again in play (for example after `/reload`), and each tag sent replaces the client's copy. The client trusts this list. Mismatches are known to happen: tags leak between sessions on the client (MC-249007, still open).

### Cited Findings
- `update_tags` is clientbound only: Configuration ID 14 (0x0E) and Play ID 137 (0x89). There is no serverbound tag packet. — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Fields: a prefixed array of registries. Each has a registry identifier (for example `minecraft:block`) and a prefixed array of tags. Each tag has a name (an identifier without `#`) and a prefixed array of VarInt numeric ids for that registry's entries, and "replaces the previous list for that tag". — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Notes from the same page:
  - In play, the packet "only replaces the tags it names"; other tags are unaffected.
  - In reconfiguration, sending any Registry Data discards all previous tags of the synchronized registries.
  - If configuration finishes without Registry Data, earlier tags are kept unless they are sent again.
  — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Known packs: in configuration, the client and server exchange `select_known_packs`. For packs both sides know, the server may omit NBT data from Registry Data (but not the entry listings). The page does not say that known packs skip `update_tags`. — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Desync bug MC-249007, "Not all defined tags for registry are present in data pack after switching between worlds":
  - A tag defined by a data pack stays on the client after joining a world without that pack.
  - In 1.21, an item added to `#minecraft:stone_tool_materials` in one world could still repair stone tools at an anvil in another world.
  - It is confirmed through 26.1.1 and is still Open. The log message was removed in 26.1.1, but the tags still persist. The workaround is to restart the game.
  — [MC-249007](https://mojira.dev/MC-249007)
- After `/reload`, items with a block tag in their `can_place_on`/`can_break` components stop stacking (reported in the 1.21.2 era, unresolved): reload changes the identity of tag data that items compare. — search summary of [MC-276906 / MC-277570 family](https://bugs.mojang.com/browse/MC-277570) (ticket text not opened; treat as secondary)

### Inferences
- Why the client needs tags (inferred from what tags drive and from the fact they are synced; not stated in one primary source):
  - client-side movement prediction (`climbable`);
  - break-speed and tool prediction (`mineable/*`, `needs_*_tool`);
  - recipe book and creative/JEI-style displays (item tags);
  - rendering or particle decisions keyed on block groups.
- Because the server sends resolved numeric ids, the client never resolves or merges tags itself. Pack disagreement is then impossible by construction: the client simply uses what the server says. The real risk is stale state across sessions (MC-249007), which comes from not clearing all tag state on (re)join.
- For Mossholm, which already syncs the block registry and a content hash, two options:
  - (a) include resolved tags in what the content hash covers, so the client can rebuild them from the same packs and the hash catches a disagreement;
  - (b) send resolved tag bitsets in the handshake.
  Either way, rebuild tag state from scratch per session.

### Gaps
- No primary source found on what the vanilla client does when a tag the code expects (for example `climbable`) is absent or different from the server's. The likely result is client mispredictions, corrected by the server, but this is unverified.
- Whether `update_tags` is sent after every `/reload` in play could not be confirmed from the fetched excerpt. It is likely, given the play-state packet exists.

## 6. Conventional tags: Fabric `c:`, NeoForge, Forge; naming conventions and migration

### Takeaway
Since NeoForge 20.5 (MC 1.20.5) and Fabric's `fabric-convention-tags-v2` (MC 1.21), the loaders share one convention namespace `c:` for cross-mod tags, with plural, hierarchical names (`c:ores/iron`, parent `c:ores`). Forge adopted the same tags in 1.21.1 with back-compat for its old `forge:` tags. The motivation is that data packs and multi-loader mods need one name for "an iron ore from any mod".

### Cited Findings
- NeoForge 20.5 release notes: "Tags that are common across mods should now use the `c` namespace, standing for **c**ommon or **c**onvention." Also: "Groups of related tags are encouraged to use a hierarchical structure" (`c:ores`, `c:ores/tin`). The format "has also been adopted by the Fabric mod loader" and "should be safe to target by everyone in the modded community". — [NeoForge 20.5 for Minecraft 1.20.5](https://neoforged.net/news/20.5release)
- NeoForge docs: NeoForge-added tags use `c` (for example `c:ingots/gold`) because they are "unified between NeoForge and the Fabric mod loader". Some NeoForge-specific ones are exceptions (many damage type tags). The conventions:
  - plural names and folders, with an overall tag per folder (`c:ingots` containing the `c:ingots/*`);
  - your own namespace when the tag changes your mod's behavior;
  - `c` when other mods would use it.
  — [NeoForge docs](https://docs.neoforged.net/docs/resources/server/tags)
- Fabric wiki: conventional tags are "a standardized naming scheme" to reduce guesswork for mod, data pack and modpack authors. Names are "plural, with words separated with underscores" (`c:chests`, `c:water_buckets`, `c:is_end` for a biome). "Since 1.21", a hierarchical structure is used: "`c:ores/iron` is preferred over `c:iron_ores`". Use `c:` only for content interchangeable across mods; unique content uses the mod's namespace (`yourmodid:custom_machines`). — [Fabric wiki, tutorial:tags](https://wiki.fabricmc.net/_export/raw/tutorial:tags)
- Older revisions of the Fabric wiki stated the opposite (a flat `c:iron_ores` preferred), so the guidance changed at 1.21. — search summary of [Fabric wiki revisions](https://wiki.fabricmc.net/community:common_tags?rev=1743966872)
- Fabric API defines the tags in its convention tags module (v2). Older versions used a `fabric-conventional-tags-v1` module. — [Fabric wiki, tutorial:tags](https://wiki.fabricmc.net/_export/raw/tutorial:tags)
- The community list (Fabric wiki "common tags", MC 1.21.x):
  - parent tags include children by reference (`c:dyes` contains `#c:dyes/black`);
  - names are inconsistent in practice, with both singular and plural (`c:coal`, `c:dough`) and duplicates (`c:concrete`/`c:concretes`, `c:dough`/`c:doughs`, `c:cookedfish`/`c:cooked_fish`);
  - guidance: "If your item fits into one of these tags, then you should add it to that tag instead of defining your own."
  — [Fabric wiki, community:common_tags](https://wiki.fabricmc.net/community:common_tags)
- Forge (Paint_Ninja, 12 Oct 2024):
  - Forge 1.21.1 adopted "the de-facto common tags", calling it "the biggest collaborative tag update the Minecraft modding community has ever seen".
  - Forge "avoided breaking changes entirely", with "a graceful deprecation period for the old tags" and "bouncer fields" that make old code use the new tags.
  - Earlier attempts to copy NeoForge's implementation produced "various `forge:` namespaced tags being removed with no `c:` equivalents".
  - A shared central repo "fell through over disagreements on management and permissions".
  - "There is no versioning for the de-facto spec", tags differ across MC versions and loaders, and "it's a moving target".
  - Forge's older "tag convention warning" system "would recommend migrating to the wrong tags".
  — [Forge forums, Common tags in Forge](https://forums.minecraftforge.net/topic/152815-common-tags-in-forge/)
- The Forge changelog lists 52.0.20 implementing the common tags, 52.0.21 adding back-compat for legacy `forge:` tags, and later entries replacing specific `forge:` tags with `c:` equivalents. — search summary of the [Forge 1.21.1 changelog](https://maven.minecraftforge.net/net/minecraftforge/forge/1.21.1-52.1.9/forge-1.21.1-52.1.9-changelog.txt)
- NeoForge's common config has `logUntranslatedItemTagWarnings` (a mode enum) and `logLegacyTagWarnings` options. — [NeoForgeConfig.Common Javadoc (community mirror)](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/neoforged/neoforge/common/NeoForgeConfig.Common.html). Their exact behavior is unverified (see Gaps).

### Inferences
- The lesson of `forge:` → `c:`: a shared namespace has to exist from day one and be owned by the engine. Otherwise each ecosystem invents its own (`fabric:`, `forge:`) and must later migrate, with years of alias and back-compat work.
- For Mossholm, the engine or base content can reserve a convention namespace (a `c:`-like `common:` or the engine's own `mossholm:` keys, subject to ADR 0039's "engine names only built-ins" rule). That namespace would hold documented, versioned shared tags such as `stone`, `logs` or `ores/iron`. Two things are missing in Minecraft and should be added:
  - a version for the convention list, so it is not "a moving target";
  - a validator that flags near-duplicate names (singular/plural pairs).
- Plural names plus a hierarchy with an umbrella parent (`ores` includes `ores/*`) is the converged style. Adopting it costs nothing.
- Translation keys for tag names (NeoForge warns on untranslated item tags) matter for UIs that show "any #c:ingots/iron" in recipes.

### Gaps
- I could not open the Fabric API convention tags README on GitHub (404 on the guessed paths; `gh` is unauthenticated here). The exact module name (`fabric-convention-tags-v2` vs `fabric-conventional-tags-v2`) appears in both spellings across sources.
- The exact NeoForge 1.21 legacy `forge:` → `c:` migration mechanics (whether NeoForge auto-aliased old tags, and what each log option does) are not verified.

## 7. Known pitfalls reported by modders

### Takeaway
The recurring failures are:
- `replace: true` wiping other packs' entries;
- a whole tag silently becoming empty because of one missing entry;
- the historic cascade where one bad tag broke every tag;
- stale tags across sessions on the client;
- tag identity changing on reload;
- loss of entry order;
- naming drift in the shared namespace.

### Cited Findings
- Replace wipes the entries of lower-priority packs. The Fabric wiki discourages it because it "may break compatibility with other mods". — [Fabric wiki, tutorial:tags](https://wiki.fabricmc.net/_export/raw/tutorial:tags); [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
- One invalid entry empties the whole tag. In the `mineable/pickaxe` example, every pickaxe block becomes unmineable. Mods exist only to fix this. — [LMFT](https://modrinth.com/mod/lmft); [Forgiving Tags](https://www.modpackindex.com/mod/214068/forgiving-tags)
- One malformed tag prevented all tags from loading (1.14.4; leaves decayed because `logs` was empty). — [MC-157190](https://mojira.dev/MC-157190)
- Duplicate error lines appear once per pack. — [MC-253229](https://mojira.dev/MC-253229)
- Tags persist between worlds on the client (open since 1.18.2, still in 26.1.1). — [MC-249007](https://mojira.dev/MC-249007)
- Datagen cannot see other mods' tags, hence `addOptionalTag`. — [Fabric docs](https://docs.fabricmc.net/develop/data-generation/tags)
- A Forge loader bug used `HashSet` instead of `LinkedHashSet`, which broke the entry order that some consumers rely on. — [LMFT](https://modrinth.com/mod/lmft)
- Missing `c:`/`forge:` tags during migration cause empty-tag errors in recipe viewers. — [common_tags_fix](https://modrinth.com/datapack/common_tags_fix)
- Inconsistent names in `c:` (singular/plural duplicates). — [Fabric wiki, common tags](https://wiki.fabricmc.net/community:common_tags)
- A spec with no version that is "a moving target". — [Forge forums](https://forums.minecraftforge.net/topic/152815-common-tags-in-forge/)

### Inferences
- Each pitfall maps to a design rule for Mossholm:
  - **Bad entry:** refuse or report, never empty a tag silently (content report / `world-check` style output naming pack + file + entry).
  - **Removing entries:** no whole-tag `replace` by default. Use an explicit `remove`, logged in the content report.
  - **Resolution:** deterministic, recorded pack order; resolve once, detect cycles with the path.
  - **Error isolation:** one tag's error never affects another tag.
  - **Client state:** rebuild all tag state per session and per content hash.
  - **Order:** keep insertion order (an ordered set) where order is observable.
  - **Hashing:** tags feed the content hash, so client/server disagreement is detected at handshake.
- Performance: no modder reports were found of tag lookups being a bottleneck. With dense `BlockId`s, a bitset per tag makes it a non-issue. The cost to watch is resolution at load (nested references, many packs), and it is linear in total entries.

### Gaps
- No measured data on tag lookup performance in Minecraft was found.

## 8. Bedrock Edition block tags

### Takeaway
Bedrock has no standalone tag files. A custom block declares its own tags inside its definition. Since format version 1.26.20 this is an array in the `minecraft:tags` component; before that it was one `tag:<name>` component per tag. Tags are queried with Molang (`q.any_tag`, `q.all_tags`) in block descriptors, for example for tool destroy speeds.

### Cited Findings
- The current syntax is `"minecraft:tags": ["wood", "minecraft:is_axe_item_destructible", "wiki:very_useless"]` in the block's components; it "Requires format version 1.26.20 or later". — [Bedrock Wiki, Block Tags](https://wiki.bedrock.dev/blocks/block-tags)
- minecraft.wiki history: "Block tags are now specified under an array within the `minecraft:tags` component", replacing the per-component `tag:` format. On namespacing: "Block tags are now supposed to require a namespace, but in practice are still not." — [Block tag (Bedrock Edition)](https://minecraft.wiki/w/Block_tag_(Bedrock_Edition))
- Queries:
  - `q.all_tags(...)` and `q.any_tag(...)` in block descriptors, for example `"q.any_tag('wiki:glowing') && q.all_tags('wiki:custom_ore', 'stone')"`;
  - entity-side `q.block_has_all_tags` / `q.block_has_any_tag` with coordinates, and relative variants;
  - an item's `minecraft:digger` `destroy_speeds` can select blocks by tag.
  — [Bedrock Wiki, Block Tags](https://wiki.bedrock.dev/blocks/block-tags)
- Some vanilla tags only affect queries, while others grant behavior (for example `minecraft:cornerable_stairs` gives stair-corner behavior; made to work on all stairs in 26.40). Tool-category tags such as `#is_pickaxe_item_destructible` were added in 1.21.30, and some were removed in 1.21.50. — [Block tag (Bedrock Edition)](https://minecraft.wiki/w/Block_tag_(Bedrock_Edition)); search summary of [Bedrock Wiki](https://wiki.bedrock.dev/blocks/block-tags)
- Reported bugs: custom block tags not honored by the correct tool, and custom block tags not recognized by recipes. — search summaries of [MCPE-119294](https://bugs-legacy.mojang.com/browse/MCPE-119294) and [MCPE-168609](https://bugs-legacy.mojang.com/browse/MCPE-168609) (not opened; treat as secondary)

### Inferences
- Bedrock's model is "the block declares its tags" (an intrinsic, per-definition list). Java's is "the tag declares its members" (extrinsic files that any pack can extend). The Java model is what lets pack B tag pack A's blocks without editing them, which is the cross-pack requirement Mossholm has.
- A hybrid is possible and common in engines: a block can list tags in its own RON, and tag files can add members. Both are merged into the same resolved set at load.

### Gaps
- I found no learn.microsoft.com page on block tags. The Bedrock facts come from the Bedrock Wiki and minecraft.wiki, so official confirmation of the `minecraft:tags` component and format 1.26.20 is unverified.
- Nothing was found on whether Bedrock merges tags across behaviour packs. With per-block declaration, the last definition of a block presumably wins (unverified).
