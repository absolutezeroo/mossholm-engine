# Content-creation and mod-making tools other than MCreator (state: December 2026)

Method note: official pages, changelogs and source code were read where possible (source read on 2026-12-24 from the default branches). Items marked "(search summary)" come from a search tool's summary of the linked page, which was not opened; treat them as weaker. Items marked "older" describe a state before 2026.

## For each tool: where it runs, what a non-programmer can create, preview/reload loop, error display, logic authoring

### Takeaway
Shipping tools split by job: world building and placement tuning happen in-game; content definitions, models, particles and logic are mostly authored in a separate desktop or web tool. Among the tools read, the common no-code path to behaviour is typed components or behaviours attached by name with parameters (Bedrock, Vintage Story) or device-to-device event binding (UEFN); general visual scripting is announced for Hytale but I found no release of it.

### Cited Findings

#### Minecraft Bedrock Editor (in-game mode, PC only; world building)
- "Editor looks like your usual Minecraft game with a user interface (UI) on top of it"; "Editor is PC only, and not available on mobile or console" (page updated 2026-12-11). — [Microsoft Learn: Editor overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/bedrockeditor/editoroverview)
- An Editor project is a world plus Editor-only data (including extension data). "Export as Playable World" creates a separate copy and does not replace the project; the playable export does not carry Editor data or extensions; an `.mcproject` backup keeps the editable version. — [same](https://learn.microsoft.com/en-us/minecraft/creator/documents/bedrockeditor/editoroverview)
- Editor also runs on the Windows Bedrock Dedicated Server; clients joining get the editor interface (multi-user editing sessions). — [same](https://learn.microsoft.com/en-us/minecraft/creator/documents/bedrockeditor/editoroverview)
- The latest "What's New" (U7) adds annotations (shared text, drawings, comments), guide planes and reusable layouts: the features listed are building features. — [same](https://learn.microsoft.com/en-us/minecraft/creator/documents/bedrockeditor/editoroverview)

#### Bedrock add-on tooling (files + external tools)
- Microsoft's own "Commonly Used Tools" page (updated 2026-12-16) points creators to third-party tools: Blockbench (models/textures/animation), Snowstorm (particles), bridge. (add-on editor), Blockception's VS Code extension (completion, validation, diagnostics), NPC DialogueDesigner (web app), plus Mojang's Minecraft Creator Tools (website + npm CLI with validators). — [Microsoft Learn: Commonly used tools](https://learn.microsoft.com/en-us/minecraft/creator/documents/commonlyusedtools)
- Mojang's Creator Tools is open source and offers a web editor at mctools.dev and a CLI (`mct create`, `mct validate`, `mct deploy`); the project describes itself as in preview. (search summary) — [GitHub: Mojang/minecraft-creator-tools](https://github.com/Mojang/minecraft-creator-tools)
- Reload is uneven. Official table (page updated 2026-01-28): block, entity and item definitions "Partial"; scripts "Yes"; textures, models and sounds "No" (exit and restart the world). Partial/yes types are reloaded with the `/reload` command. — [Microsoft Learn: Add-on development workflow](https://learn.microsoft.com/en-us/minecraft/creator/documents/addondevelopmentworkflow?view=minecraft-bedrock-stable)
- Errors surface in the game's Content Log; the troubleshooting guide says to check it first, and warns that event subscriptions multiply after repeated `/reload`. (search summary) — [Microsoft Learn: Troubleshooting add-ons](https://learn.microsoft.com/en-us/minecraft/creator/documents/troubleshootingaddons?view=minecraft-bedrock-stable)
- Logic model "custom components": a script registers a namespaced component (e.g. `content:turn_to`); block JSON attaches it by name in `components`, with JSON parameters (`{"into": "..."}`); block-state permutations can override parameters; the same component is reusable across blocks and packs. Script callbacks hot-reload; changes to JSON or to component registration need leaving and re-entering the world (page updated 2025-10-22). — [Microsoft Learn: Custom components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components)

#### bridge. (web app and installable editor for Bedrock add-ons; open source)
- Official description: "light-weight, dedicated editor", "zero setup", instantly bootable online environment, syntax highlighting, completions and file diagnostics, "desktop and mobile platforms". — [Microsoft Learn: Commonly used tools](https://learn.microsoft.com/en-us/minecraft/creator/documents/commonlyusedtools)
- Live previews, an extensible compiler, and extensions that add custom components, custom commands, file presets and themes; packs can sync to the game folder. — [bridge. site](https://bridge-core.github.io/)
- Projects are stored outside the game's `com.mojang` folder; bridge. compiles them into it once the folder is linked (native app: "Link Folder"; web app: drag the folder in). — [bridge. guide: com.mojang syncing](https://bridge-core.app/guide/misc/com-mojang-syncing)
- It has both a text editor and a tree editor for JSON; the tree editor is schema-driven (the tab loads the file-type schema). — [source: TreeEditorTab.ts](https://github.com/bridge-core/editor/blob/main/src/components/Tabs/TreeEditor/TreeEditorTab.ts)

#### Blockbench (desktop + web; models, textures, animations)
- A plugin is a single JavaScript file registered with `Plugin.register`, declaring `variant: desktop | web | both`; it can add formats and codecs; distribution is by pull request to the `blockbench-plugins` repository. — [Blockbench wiki: Creating a plugin](https://www.blockbench.net/wiki/docs/plugin)
- The desktop build gates Node modules behind permission prompts: `fs` ("access and change files on your computer", scoped to a directory), `child_process`, `net`, `https`, etc.; the dialog offers "Allow once / Always allow for this plugin / Uninstall plugin / Deny"; a short list (path, crypto, zlib...) is free. — [source: native_apis.ts](https://github.com/JannisX11/blockbench/blob/master/js/native_apis.ts)
- Exports include Bedrock entity models, Java block models and OBJ. — [Microsoft Learn: Commonly used tools](https://learn.microsoft.com/en-us/minecraft/creator/documents/commonlyusedtools)
- Hytale ships an official Blockbench plugin for its models, textures and animations, instead of building its own modeller. — [Hytale: Modding strategy and status (2025-11-20)](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)

#### Snowstorm (web app + VS Code extension; Bedrock particles)
- Form-based "custom editor for Minecraft Bedrock Edition particle files", at snowstorm.app and on the VS Code marketplace, GPL-3.0, by Blockbench's author. — [GitHub: JannisX11/snowstorm](https://github.com/JannisX11/snowstorm)
- Loading a file restarts the emitter playback view (built-in preview). — [source: import.js](https://github.com/JannisX11/snowstorm/blob/master/src/import.js)

#### Hytale (in-game Asset Editor + Node Editor, standalone and in-game)
- Official strategy (2025-11-20): all modding is server/host side, no client mods planned; the Asset Editor edits data assets and "supports most asset types, with notable limitations around NPCs, world generation, and interactions". — [Hytale blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Same post: no text scripting language will be added; visual scripting is a "core pillar" ("Instead of text-based scripting, we will add visual scripting"), because a script language forces two languages and expects designers to learn programming ("We see that as a false compromise"); from their Unreal Blueprints experience, "Designers feel genuinely empowered when they can build logic visually". Node editors for NPCs, interactions and worldgen are to be integrated into the Asset Editor because these are "painful to configure in raw JSON". — [Hytale blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Same post, rough edges: crashes, some with data loss; "cannot guarantee data integrity"; three UI frameworks in use at once; incomplete documentation. — [Hytale blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Third-party guide (2026-05-07): the Asset Editor opens in-game (Creative mode, Creation Tools tab); forms for blocks and items (hardness, drops), NPC stats and loot, loot tables, particles; NPC behaviour trees and worldgen graphs have limited GUI support and may need raw JSON; base-game assets are read-only and overridden by duplicating them into a pack with the same ID; packs are saved in the world's mods folder and must be copied elsewhere for reuse; load errors (bad JSON, missing dependency, bad path) appear in game logs. — [CurseForge: Asset Editor guide](https://blog.curseforge.com/hytale-asset-editor-guide/)
- Sources conflict on live reload: that guide says changes appear only after the pack/world is reloaded ([CurseForge](https://blog.curseforge.com/hytale-asset-editor-guide/)); a hosting FAQ says Asset Editor changes apply without restart (search summary, [Apex Hosting](https://apexminecrafthosting.com/guides/hytale/how-to-install-hytale-server-mods-plugins-assets/)).
- Update 8 (2026-12-10): a new Asset Editor ships as an opt-in preview (inheritance support, docking, unified asset browser, nested property search; pasting a value that does not fit is rejected with an error). Node Editor improvements both standalone (new auto-sort, extract a subtree into a new file) and in-game (drag to reconnect, splice). Validation: more range checks at load, translatable asset load messages, a failing pack load order stops the server with an error naming the mods. No visual scripting feature is listed (only the first 100k of 114k characters of the notes were read). — [Hytale Update 8 patch notes](https://hytale.com/news/2026/12/update-8-patch-notes)
- Update 9 pre-release (December 2026): the new editor asks for confirmation before a type change rebuilds an object's properties; shows the real connection error; adds audio response graph previews. — [Hytale Update 9 pre-release notes](https://hytale.com/news/2026/12/pre-release-patch-notes-update-9)

#### Vintage Story
- VS Model Creator is the official standalone Java tool for shapes and animations (texture auto-reload, undo/redo, keyframes, attachment points); the wiki advises starting from an existing game shape. (search summary) — [VS Model Creator tutorials](https://wiki.vintagestory.at/Modding:VS_Model_Creator_tutorials), [repository](https://github.com/anegostudios/vsmodelcreator)
- In-game transform editor: hold an item and run `.tfedit` for live adjustment of GUI, hand and ground placement. (search summary) — [wiki: Simple item tutorial](https://wiki.vintagestory.at/index.php/Translations:Modding:Content_Tutorial_Simple_Item/23/en)
- A bundled `ModMaker.exe` (apparently a text-menu program) compares edited assets with the originals and packages JSON patches as a content mod; "recommended to have some knowledge of content mods" (last verified on version 1.20.4, older). — [wiki: Inbuilt ModMaker](https://wiki.vintagestory.at/Modding:Inbuilt_ModMaker)
- Behaviour without code: a block's JSON lists `behaviors`, each a `name` plus optional `properties` (e.g. `Unstable`, `HorizontalAttachable` with their parameters); the wiki page listing them is marked outdated. (search summary) — [wiki: JSON block behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- Errors: JSON patch errors go to the in-game log and `server-main` log, naming the patch, target file and failing path; `/errorreporter 1` turns on an in-game error reporter while editing (older pages). (search summary) — [wiki: JSON patching](https://wiki.vintagestory.at/Modding:JSON_Patching), [basic examples](https://wiki.vintagestory.at/index.php?mobileaction=toggle_view_desktop&title=Modding%3ABasic_Modding_Examples)

#### Luanti (formerly Minetest)
- Mod creation is Lua; the docs state basic programming knowledge as the prerequisite. (search summary) — [Luanti docs: Creating mods](https://docs.luanti.org/for-creators/creating-mods/)
- External tools cover geometry only: rubenwardy's NodeBox Editor exports a box-shaped node as installable Lua mod code (old tool). (search summary) — [NodeBox Editor](https://rubenwardy.com/NodeBoxEditor/); a web/desktop [NodeBox Creator](https://codeberg.org/luanti-tools/nodebox-creator-desktop/) also exists
- In-game tools found are building tools (WorldEdit, Schematic Editor), not content definition. (search summary) — [ContentDB: WorldEdit](https://content.luanti.org/packages/sfan5/worldedit/), [Schematic Editor](https://content.luanti.org/packages/Wuzzy/schemedit/)
- The client has a built-in content browser installing ContentDB packages in one click. (search summary) — [Luanti docs: ContentDB](https://docs.luanti.org/about/contentdb/)

#### Roblox Studio (standalone desktop editor)
- Logic is text (Luau). "Script Sync" mirrors scripts to disk for external editors, two-way (page updated 2026-12-18). — [Roblox docs: Script Sync](https://create.roblox.com/docs/en-us/scripting/sync.md)
- No official block or node scripting was found; a community thread asking for it has no staff reply, and block/node tools are third-party plugins. (search summary) — [DevForum thread](https://devforum.roblox.com/t/should-roblox-add-node-based-scripting-visual-scripting/4757678), [Roswaal plugin](https://devforum.roblox.com/t/roswaal-100-visual-scripting-for-luau-reimagined-completely-free-forever/4875225)

#### Fortnite UEFN (standalone desktop editor)
- No-code logic is "direct event binding": pick placed devices by name in the Details panel and bind an event of one to a function of another; it replaced pairing channels as the default. The same event/function model carries into Verse (text). (search summary) — [Epic docs: Direct event binding](https://dev.epicgames.com/documentation/en-us/uefn/direct-event-binding-in-unreal-editor-for-fortnite), [Coding device interactions in Verse](https://dev.epicgames.com/documentation/en-us/uefn/coding-device-interactions-in-verse)
- Gap between the two layers: custom Verse device events cannot be bound from the Details panel (older forum thread). — [forum: binding custom Verse devices](https://forums.unrealengine.com/t/direct-binding-custom-verse-devices/2046113)
- A creator concern that mismatched bindings may fail silently. (search summary) — [forum: event bindings in the Details panel](https://forums.unrealengine.com/t/event-bindings-in-the-details-panel/2840720)

#### Factorio
- The in-game map editor builds scenario maps but "cannot be used to create custom scenario scripts"; logic needs Lua. (search summary) — [Factorio wiki: Map editor](https://wiki.factorio.com/Map_editor), [Scenario system](https://wiki.factorio.com/Scenario_system)

#### tModLoader
- Developing is C# in an external IDE; the in-game "Develop Mods" menu (needs developer mode) has Build, "Build + Reload" and Publish. (search summary) — [Steam guide](https://steamcommunity.com/sharedfiles/filedetails/?id=3482218965)
- Errors are logged in `client.log` with stack traces; the official FAQ advises focusing on the earliest error, and notes a crash that often appears only after reloading mods (textures not properly unloaded). — [tModLoader wiki: Usage FAQ](https://github.com/tModLoader/tModLoader/wiki/Basic-tModLoader-Usage-FAQ)
- Reload defects appear in the tracker, e.g. mods not fully unloading after Build + Reload. (search summary) — [issue #1956](https://github.com/tModLoader/tModLoader/issues/1956)

#### MCreator alternatives (excluding MCreator itself)
- What a 2026 search surfaces are prompt-to-mod AI services (CreativeMode, Orca Client and others), mostly described by vendors themselves; I found nothing about a tool named "Nova-Creator". (search summary) — [CreativeMode](https://creativemode.net/blog/top-ai-minecraft-modding-tools-in-2026), [Orca Client](https://orcaclient.com/minecraft-mod-maker-no-coding)

### Inferences
Summary built from the findings above (cells marked "?" were not verified):

| Tool | Where | No-code creation | Preview / reload | Errors | Logic |
|---|---|---|---|---|---|
| Bedrock Editor | in-game (PC) | worlds | live world | ? | ? (extensions exist) |
| Add-on files + bridge. | web / desktop | definitions via files and tree editor | partial `/reload`; art needs restart | editor diagnostics + game Content Log | named components (code writes them) + JS |
| Blockbench / Snowstorm | web + desktop / web + VS Code | models, particles | preview inside the tool | ? | none |
| Hytale | in-game forms; node editor standalone + in-game | blocks, items, NPC stats, loot, particles | sources conflict | load validation, logs | visual scripting planned |
| Vintage Story | external tools + in-game `.tfedit` | shapes, JSON patches | `.tfedit` live; JSON reload ? | logs, in-game reporter | named behaviours + properties; C# |
| Roblox Studio | desktop | worlds, parts, assets | ? (not researched) | ? | Luau text |
| UEFN | desktop | worlds, device wiring | ? | ? | event-to-function binding; Verse text |
| Factorio | in-game map editor | maps | ? | ? | Lua |
| tModLoader | IDE + in-game build menu | none | Build + Reload | log (`client.log`) | C# |

- A web or external tool can do authoring well (schemas, forms, diagnostics) but its preview stops at its own renderer; seeing behaviour requires a deploy step into the game (folder linking, compile, reload). The tools with truthful previews of placement and behaviour are those inside the game or sharing its runtime.
- "In-game" and "separate app" are not exclusive: Hytale runs the same node editing both standalone and in-game.
- The reload loop depends more on the game runtime than on the editor's location: Bedrock's external tools are limited by what the game can reload (definitions partial, art not at all).
- A recurring two-tier design: programmers write typed, parameterised behaviours; non-programmers attach and configure them by name in data (Bedrock custom components, Vintage Story behaviors, UEFN devices). A form editor can be generated from the parameter schemas.

### Gaps
- Trove and Cube World tooling: not researched.
- Error display inside Hytale's Asset Editor, UEFN, Bedrock Editor extensions and Roblox Studio: no reliable source read.
- Preview/test loops of UEFN and Roblox Studio: not researched.
- How tModLoader shows compile errors in-game was not verified on an official page.

## Evidence about which approach succeeds or fails

### Takeaway
I found no study or official statement comparing in-game, standalone and web mod editors. The notable shutdowns of in-game creation platforms are attributed by their owners to money and staffing, not to the editor's form; the one clear form-factor move is Meta replacing in-headset creation with a desktop editor, without a published reason.

### Cited Findings
- Meta (2025-02-20, older): the public early-access Desktop Editor deprecated the in-VR creation tools, which would "no longer be maintained or updated"; it added asset import and TypeScript. The article records no official reason (the author suggests higher-fidelity worlds, as interpretation). — [UploadVR](https://www.uploadvr.com/horizon-worlds-desktop-editor-now-publicly-available-in-early-access/)
- Meta's developer resources, as quoted on 2025-02-25, call the VR creation tools "legacy tools" and say "We strongly recommended moving your development process to the Desktop editor"; no detailed rationale is given. — [Road to VR](https://roadtovr.com/meta-vr-desktop-editor-horizon-worlds-growth-expectations/)
- Community members asked for codeblocks (in-VR visual scripting) to remain editable on desktop, and built a converter from codeblocks to TypeScript. (search summary, older) — [Meta forum](https://communityforums.atmeta.com/discussions/General_Development_Discussion/using-horizonhub-info-to-move-from-codeblocks-to-typescript/1297730)
- Project Spark (in-game creation with behaviour "brains", evolved from Kodu; older): online services ended 2016-08-12; reviews mixed, IGN calling it a "strange mixture of complex and rudimentary". — [Wikipedia](https://en.wikipedia.org/wiki/Project_Spark)
- Microsoft's reason: the team lacked people and resources; "it's simply no longer feasible to continue the behind-the-scenes work". — [SiliconANGLE, 2016](https://siliconangle.com/2016/05/14/microsoft-shuts-down-project-spark-sandbox-game-maker/)
- Dreams (in-game creation suite, older): Media Molecule ended live support on 2023-09-01 to "shift our focus to an exciting new project"; the game stayed on sale. — [VGC](https://www.videogameschronicle.com/news/media-molecule-is-ending-support-for-dreams-in-september/)
- Rec Room (in-game creation) closed 2026-06-01: it "never quite figured out how to make Rec Room a sustainably profitable business"; users could download their room and invention data. — [Road to VR](https://roadtovr.com/rec-room-shutdown-snap-acquisition-2026/)
- Hytale's own admission of the cost of in-house tools: prototype-grade features, crashes with data loss, three UI frameworks. — [Hytale blog, 2025-11-20](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Visual scripting promised in that post is not listed in the December 2026 release notes read, about a year later. — [Update 8 notes](https://hytale.com/news/2026/12/update-8-patch-notes)

### Inferences
- Shutdowns do not discriminate between editor designs; they show that a creation platform that is itself the product carries a continuing service cost. An editor working on local files that the game loads has less to lose if maintenance stops.
- Building a full editor inside a game engine is expensive: the games surveyed reuse external tools for art (Blockbench for Hytale; Blockbench and Snowstorm for Bedrock) and concentrate their own editor on data that only the game can validate.
- Where the official tooling is weak, community tools fill it (bridge., Snowstorm, NodeBox editors, Roblox block plugins), which argues for documented file formats with schemas whatever the official editor is.

### Gaps
- No usage or adoption figures comparing any of these editors.
- No postmortem read that blames a creation tool's in-game, desktop or web form. Crayta (shut down) was not verified.
- Community complaints about the Hytale Asset Editor specifically were not collected.

## Logic without code: blocks, node graphs, event/condition/action lists, parameterised behaviour components

### Takeaway
The controlled evidence favours block-style representations over node graphs for novices' success and comprehension, even though users often say graphs look nicer; simple trigger-action rules are learnable by non-programmers, but the event-versus-state distinction is a proven source of errors. None of the studies is about game modding.

### Cited Findings
- Ritschel et al. 2025 (Interacting with Computers), 113 end-users, robot programming, all-blocks vs blocks plus a data-flow graph for triggers: task 1 solved by 71% (blocks) vs 54% (hybrid), significant (p=.03); task 2 51% vs 37%, not significant (p=.08). Comprehension of triggers: 85% and 78% correct with blocks vs 65% and 62% with graphs (p=.01, .04). Trigger usability ratings were higher for blocks. — [paper](https://www.cs.ubc.ca/~rtholmes/papers/iwc_2025_ritschel.pdf)
- Same study: in direct comparison of screenshots, participants nonetheless leaned towards the graph representation; comments called graph arrows confusing to read; authors conclude consistency matters more than fitness of each notation, and that block tools suit imperative tasks while data-flow better supports nested expressions. — [paper](https://www.cs.ubc.ca/~rtholmes/papers/iwc_2025_ritschel.pdf)
- EPFL/Logitech master's thesis (2021, older; small, qualitative, low-fidelity prototypes), 5 programmers + 5 non-programmers: 6 of 10 preferred blocks over nodes, 3 of 5 in each group. Blocks were liked as compact and readable "like a story"; the main complaint about blocks was not knowing what fits where; nodes became tangled with 3-4 branches, though one participant said nodes felt less like programming. Participants asked for worked examples. — [thesis](https://www.epfl.ch/labs/gr-pu/wp-content/uploads/2022/07/Visual-Programming-for-Gaming-Device-Customization.pdf)
- Ur et al., CHI 2014 (older), trigger-action ("if, then"), usability test with 226 participants: non-programmers quickly learned rules with several triggers or actions; no significant difference in performance or satisfaction between the one-trigger/one-action interface and the multiple one; programming experience gave no significant advantage. About a quarter of the behaviours people wanted needed a conjunction of triggers. — [paper](https://www.blaseur.com/papers/TriggerActionCHI14.pdf)
- Huang & Cakmak, UbiComp 2015 (older): users confuse event triggers ("when") with state triggers ("while/if") and instantaneous with sustained actions. With one event trigger 75.8% expected the rule to fire at the event; with one state trigger only 36.7% expected it to fire as the state became true. People wrote different programs for the same request. — [paper](https://hcrlab.cs.washington.edu/assets/pdfs/2015/huang2015ubicomp.pdf)
- Industry counter-position: Hytale chooses node-style visual scripting over text on the strength of Blueprints experience with designers (professional team experience, not a study of hobby modders). — [Hytale blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Meta moved its desktop creation path to TypeScript; creators made their own codeblocks-to-TypeScript converter. (search summary) — [Meta forum](https://communityforums.atmeta.com/discussions/General_Development_Discussion/using-horizonhub-info-to-move-from-codeblocks-to-typescript/1297730)
- Shipping component-attachment examples: [Bedrock custom components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components), [Vintage Story behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors).

### Inferences
- A defensible order for non-programmers: (1) parameterised behaviour components with a generated form; (2) "When [event] / If [state] / Then [action]" lists, with events and states typed, worded and placed differently; (3) blocks only where sequencing and loops are needed; (4) node graphs reserved for data-flow domains (world generation, animation, value expressions), where Hytale uses them.
- Components and event lists are also the easiest to validate and to bound on an authoritative server, since the set of actions is closed; free-form graphs or scripts need execution budgets.
- Stated preference is a poor guide: test with task success and comprehension, not "which looks better".

### Gaps
- No study found comparing parameterised components with blocks, graphs or rule lists.
- No controlled study on game modding or on children/hobby modders was read.
- No quantitative data on Blueprints comprehension by non-programmers was found.
- Whether Horizon's desktop editor later gained codeblock editing is unknown (a forum thread announcing it as "coming soon" appeared in search results but returned 404).

## How tools that edit hand-written files avoid destroying them (round-tripping, comments, generated-file ownership)

### Takeaway
Few tools preserve a hand-written file faithfully. The safer patterns are separating source from generated output, merging at the granularity of one named entry, or applying minimal text edits; regenerating a whole file from the editor's model silently drops comments and anything the model does not represent.

### Cited Findings
- bridge. tree editor: parses with `jsonc-parser`, then saves `JSON.stringify(tree.toJson(), null, 2)`, so comments and original formatting are lost on a tree-mode save. It reloads on external change only when the tab has no unsaved edits. — [source: TreeEditorTab.ts](https://github.com/bridge-core/editor/blob/main/src/components/Tabs/TreeEditor/TreeEditorTab.ts)
- bridge. keeps the project (source) outside the game folder and compiles into it. — [bridge. guide](https://bridge-core.app/guide/misc/com-mojang-syncing)
- Blockbench JSON loading: if strict parsing fails it strips comments and retries; it detects git merge-conflict markers and otherwise shows the offending line with a "<-- HERE" marker. Files are re-serialised from data, so comments cannot survive. — [source: json.ts](https://github.com/JannisX11/blockbench/blob/master/js/util/json.ts)
- Blockbench saves into shared files by entry: saving an animation re-reads the file and replaces only that animation's key (handling renames); saving a Bedrock geometry re-reads the file and replaces only the model with the matching identifier (or appends). If the existing file cannot be read it asks before overwriting. — [source: bedrock_animation.js](https://github.com/JannisX11/blockbench/blob/master/js/formats/bedrock/bedrock_animation.js), [bedrock.js](https://github.com/JannisX11/blockbench/blob/master/js/formats/bedrock/bedrock.js)
- Snowstorm builds a new object from editor state on export (`generateFile()`, hard-coded `format_version`). Import stashes some sections in `Config.unsupported_fields`, but no other file under `src/` reads that variable, so content the UI does not model appears to be dropped (code reading, not tested). — [export.js](https://github.com/JannisX11/snowstorm/blob/master/src/export.js), [import.js](https://github.com/JannisX11/snowstorm/blob/master/src/import.js)
- Bedrock Editor keeps an editable project distinct from the exported playable world (one-way derivation). — [Editor overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/bedrockeditor/editoroverview)
- Hytale: base-game assets are read-only; changes are overrides in the user's pack. — [CurseForge guide](https://blog.curseforge.com/hytale-asset-editor-guide/); Update 8 also stops commands and editor tools from modifying read-only packs — [notes](https://hytale.com/news/2026/12/update-8-patch-notes)
- Roblox Script Sync (two-way): scripts with attributes or tags are not supported, ignoring them "can lead to data loss"; so can syncing against an older disk copy; concurrent editing of one script by several people should be avoided. — [Roblox docs](https://create.roblox.com/docs/en-us/scripting/sync.md)
- Godot (older proposal): comments can be written in `.tscn` files but are deleted when the editor saves the scene. (search summary) — [godot-proposals #3509](https://github.com/godotengine/godot-proposals/issues/3509)
- MakeCode (text to blocks): code it cannot represent is kept in grey blocks that cannot be edited but convert back to the original JavaScript. (search summary) — [MakeCode: JavaScript block](https://makecode.microbit.org/blocks/javascript-blocks); forum reports show conversion back can still fail — [thread](https://forum.makecode.com/t/oops-something-went-wrong-when-trying-to-convert-your-code/23161)
- `jsonc-parser` offers targeted editing: `modify(text, path, value)` computes edit operations `{offset, length, content}` and `applyEdits` applies them to the original string. — [microsoft/node-jsonc-parser](https://github.com/microsoft/node-jsonc-parser)

### Inferences
- Targeted edits (offset/length replacement on a lossless parse) leave untouched text, including comments, as it was; bridge. depends on that very library but uses only its parser in the tree editor.
- Options from safest to riskiest for a mod editor: (1) editor owns its files, hand-written files are separate and never rewritten, both merged at load; (2) minimal edits on a lossless syntax tree, preserving unknown keys and comments; (3) merge by named entry; (4) full regeneration, acceptable only for files marked as generated.
- Whichever is used: keep unknown data opaque instead of dropping it, detect external changes before saving (compare with what was loaded), and add a round-trip test (open, save without edits, expect identical bytes).
- A visual-logic editor over hand-written text needs either a one-way rule (graph generates text, text is not edited) or an opaque-node escape like MakeCode's grey blocks.

### Gaps
- No official policy found from Hytale on whether the Asset Editor preserves key order, comments or unknown keys when saving JSON.
- Mojang Creator Tools' and Vintage Story ModMaker's handling of comments was not examined.
- UEFN's and Roblox's editor-owned binary formats were not examined (they avoid the problem rather than solve it, as far as I know; unverified).
