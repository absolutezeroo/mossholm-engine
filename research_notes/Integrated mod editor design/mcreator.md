# MCreator as a product and design reference for an integrated mod editor

Source notes (read first):
- State as of December 2026. Primary evidence is the MCreator source tree, `master` at commit `8bfd1cec` (2026-12-20), GitHub releases, issues and one pull request. Counts come from my own file counts in that clone.
- `mcreator.net` returned HTTP 403 to page fetches. Every claim citing an mcreator.net page (and the other pages marked **[search summary]**) comes from the search tool's summary of that page, not from the page itself. Treat its exact wording as unverified.

## 1. Mod element types and editing flow

### Takeaway
MCreator is a form-based editor over a "workspace" of typed "mod elements" (37 Java/datapack types plus 5 Bedrock types in the current source), each edited through a multi-page form with validation, contextual help and a code viewer. It bundles a texture editor, resource panels and a WYSIWYG GUI editor, but I found no live 3D block viewport in its sources.

### Cited Findings

Product and version
- MCreator makes Minecraft Java mods, Bedrock add-ons and data packs through "an intuitive easy-to-learn interface or with an integrated code editor"; it is GPL-3.0 (with section 7 exceptions), owned by Pylo, and used in education and STEM workshops. — [README](https://github.com/MCreator/MCreator#readme)
- Latest releases: 2026.3.51715 (2026-12-20); 2026.3 first stable 2026.3.48716 (2026-11-29); 2026.2 stable 2026.2.27711 (2026-07-05); 2026.1 2026.1.14619 (2026-04-04). — [GitHub releases](https://github.com/MCreator/MCreator/releases)
- 2026.3 targets NeoForge 26.3 and 1.21.1, data packs and resource packs 26.3.x and 1.21.1, and Bedrock 26.5x. No Forge generator is listed. — [2026.3 release](https://github.com/MCreator/MCreator/releases/tag/2026.3.48716)

Element types registered in code — [ModElementTypeLoader.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/ModElementTypeLoader.java)
- Content: Block, Item, Item extension, Tool, Armor, Armor trim, Plant, Fluid, Creative tab, Painting, Banner pattern, Particle, Potion item, Potion effect, Enchantment, Attribute, Damage type, Game rule.
- Entities: Living entity, Projectile, Special entity, Villager profession, Villager trade.
- World: Biome, Dimension, Feature, Structure.
- Data: Recipe, Loot table, Advancement (internal id `achievement`), Function.
- UI and input: GUI, Overlay, Key binding, Command.
- Logic and escape hatch: Procedure, Custom element (`code`, hand-written Java).
- Bedrock only: Block, Biome, Entity, Item, Script.
- One-line descriptions of each type are UI strings, e.g. "Special entity is an entity with special behavior (such as boats)", "Item extension is a set of extra properties that can be added to an item". — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- Each type is one registry entry binding: id, keyboard shortcut, editor class, storage class, and the generator "flavors" expected to cover it. — [ModElementTypeLoader.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/ModElementTypeLoader.java)
- Recent additions: armor trims as a new element type in 2026.2. **[search summary]** — [2026.2 news](https://mcreator.net/news/123730/minecraft-mod-maker-mcreator-20262-armor-trims-custom-skyboxes-bedrock-edition)

Editing flow
- The editor of a type is a sequence of pages with per-page validation. The Block editor has 11: visual, bounding boxes, state properties, states, animations, properties, advanced properties, block entity ("tile entity"), energy/fluid storage, triggers, world generation. — [BlockGUI.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/modgui/BlockGUI.java)
- The common editor base validates all pages and shows aggregated errors. It also has a code viewer for the element being edited. — [ModElementGUI.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/modgui/ModElementGUI.java), [codeviewer](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/modgui/codeviewer)
- Contextual help is data: 729 Markdown files under `help/default`, in one folder per element type (example, `block/hardness.md`: "This parameter controls how long it takes to mine the block. A higher value means it takes longer to mine this block."), with translated folders. — [help folder](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/help/default)
- Empty workspace hint: press one key to add mod elements, one to playtest, one to export. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)

Built-in asset tools
- Texture editor with layers, animation support, undo versioning and tools: pencil, line, shapes, flood fill, eraser, stamp, selection, move, resize/canvas, flip, colorize, desaturate, HSV noise, color picker. — [image editor](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/views/editor/image)
- Separate armor texture maker, animation maker and NBT editor views. — [views](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/views)
- Resource panels: textures, models, sounds, structures, animations, screenshots. The workspace also has panels for tags, variables and localizations. — [workspace/resources UI](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/workspace/resources), [workspace UI](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/workspace)

Workspace model
- Each element is saved as `elements/<Name>.mod.json`; "Custom element" has no definition file because it is only code. — [ModElementManager.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/workspace/elements/ModElementManager.java)
- Workspace autosave (default every 30 s), automated backups (default interval 5, keeps 10) and a git-backed "local history" with named checkpoints (enabled by default, default interval 5). — [BackupsSection.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/preferences/data/BackupsSection.java), [HistoryManager.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/workspace/localhistory/HistoryManager.java)
- A references finder tracks element, texture and resource references. — [references](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/workspace/references)
- 2026.3 added a broken-reference finder, flags on fields pointing at missing elements, and recovery of elements missing from the workspace file. **[search summary]** — [2026.3 news](https://mcreator.net/news/125455/mcreator-20263-tons-new-features-and-minecraft-263)
- 2026.3 added an optional local MCP server (localhost only, disabled by default, default port 3025) so AI agents can create and edit elements "backed by generated JSON schemas, with validation errors and warnings reported back", query the workspace and console, manage textures, tags and variables; a local history checkpoint is created at each session start so changes can be reverted. — [PR #6557](https://github.com/MCreator/MCreator/pull/6557), [IntegrationsSection.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/preferences/data/IntegrationsSection.java)

### Inferences
- "Wizard" is a slight misnomer: it is a paged form that can be reopened at any time, with defaults, so a beginner can create an element by filling only the first page(s).
- Feature breadth is MCreator's main asset and cost: every type needs its own editor class, storage class, templates, help pages and translations, kept up to date across versions.
- I found no 3D viewport or model-preview class in the UI sources (only 2D previews such as the armor preview, the GUI canvas and the code viewer), so a live 3D preview would be a differentiator for a new tool rather than parity.

### Gaps
- Exact behaviour of the block/item preview in the running application (I did not run MCreator; absence of a 3D viewport is from a name-based source search only).
- The official wiki "Mod element types" page could not be read (403). The list above is from code and may include types that a given generator does not support.

## 2. Procedure system (Blockly), GUI editor, model support

### Takeaway
Procedures are Blockly graphs, started by a global trigger or attached to an element hook, whose blocks each have a Java/JS code template; the typed "dependencies" a trigger provides decide which blocks are usable. Limits are no list/map variables, a non-blocking "wait", silent fallbacks for incomplete blocks, and a raw-code block as the escape hatch.

### Cited Findings

Structure
- 528 procedure block definitions and 65 global trigger definitions ship in the core plugin; the NeoForge 26.3 generator has 65 trigger templates. — [core procedures](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/procedures), [core triggers](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/triggers), [NeoForge triggers](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/triggers)
- A block is a JSON file: standard Blockly inputs plus an `mcreator` section (toolbox category, default values pre-filled, inputs, required dependencies, warnings). The code for it lives per generator in a template. — [wait.json](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/procedures/wait.json)
- A trigger is a JSON file listing `dependencies_provided` with types and a `cancelable` flag; `block_break` provides world, entity, blockstate, x, y, z, px, py, pz. — [block_break.json](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/triggers/block_break.json)
- Triggers include player, entity, block, item and world events, including per-tick ones (`player_ticks`, `entity_ticks`, `world_ticks`). — [core triggers](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/triggers)
- Multi-block procedure "templates" (presets) ship for procedures, AI tasks, commands, features and more. — [templates](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/templates)
- The procedure toolbox includes a debug marker block, and the IDE has a debugger UI (frames, threads, markers). — [toolbox_procedure.xml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/blockly/toolboxes/toolbox_procedure.xml), [ui/debug](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/debug)

Where it bites
- Dependency mismatches are a user-visible concept: "You have selected external trigger that does not provide the following dependencies: {0}", and "The procedure you are calling ({0}) requires the following dependencies that are not provided: {1}". — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- Generated code adds automatic null checks for nullable dependencies; a procedure can turn them off, with the warning that "the game may unexpectedly crash". — [procedure.java.ftl](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/templates/procedure.java.ftl), [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- Variable types are: action result, blockstate, damage source, direction, entity, itemstack, logic, number, string, vector. There is no list, array or map type in the core plugin. — [variables](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/variables)
- Iteration is offered through fixed "for each" blocks (entities in range, players, inventory slots, directions, loot tables) plus repeat/while loops. — [core procedures](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/procedures)
- "Wait block will not pause procedure execution. Avoid nesting wait blocks and calling them too often. In most cases, you should use tick counting timer approach instead." It compiles to `queueServerWork(ticks, closure)` and disables local variables inside its body. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties), [wait.json](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/procedures/wait.json), [wait.java.ftl](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/procedures/wait.java.ftl)
- Incomplete or unsupported blocks produce warnings and a fallback instead of failing: missing condition becomes `true`, missing number `0`, missing direction `DOWN`; "Block {0} is not supported by the selected generator. It will be skipped."; unknown block types are skipped. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties), [BlocklyCompileNote.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/blockly/BlocklyCompileNote.java)
- Escape hatch: the advanced category has "Custom code snippet" blocks (`java_code`, `java_code_get`). — [toolbox_procedure.xml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core/blockly/toolboxes/toolbox_procedure.xml)
- Performance: the official wiki advises not calling procedures from tick triggers unless needed, avoiding nested loops and commands there, and caching expensive lookups. **[search summary]** — [wiki: high performance mods](https://mcreator.net/wiki/how-make-high-performance-minecraft-mods)
- Forum reports of lag from tick procedures, e.g. pathfinding on entity tick. **[search summary]** — [thread 105259](https://mcreator.net/forum/105259/extreme-lag-when-using-find-path-entity-tick-update), [thread 70704](https://mcreator.net/forum/70704/horrible-horrible-lag)

GUI editor
- Canvas is 427x240 (Minecraft's scaled coordinate space) with a 9 px grid and snapping; components have absolute x/y plus an optional anchor point. — [WYSIWYG.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/ui/wysiwyg/WYSIWYG.java), [GUIComponent.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/parts/gui/GUIComponent.java)
- Component set: label, image, sprite, button, image button, text field, checkbox, slider, input slot, output slot, entity model, tooltip. — [GUIComponent.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/parts/gui/GUIComponent.java)
- A GUI is 176x166 by default (max 512), with or without slots, and can run procedures on open, tick and close. — [GUI.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/types/GUI.java)
- Users have long requested scrollable lists/panels, and one proposal notes resizing buttons/tooltips required locking and editing code (older requests, around 2023). **[search summary]** — [More GUI Support](https://mcreator.net/forum/78506/more-gui-support-please-would-be-so-beneficial), [GUI professional use](https://mcreator.net/node/61015)

Models
- Model formats recognised: JSON, OBJ, Java (entity models), Bedrock, MCreator, built-in. OBJ without MTL and JSON without textures are rejected. — [Model.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/workspace/resources/Model.java)
- Java models must match the generator's mappings (Mojmap; `ModelPart`, not the old `ModelRenderer`); Java animations are converted through templates. — [generator.yaml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/generator.yaml)

### Inferences
- MCreator does not have its own 3D modeler of note: it imports exported model files (the Blockbench route) and lets elements pick them.
- "Dependencies" is the most exposed abstraction leak: it is really the typed context of an event. A new tool can filter the block palette by the chosen trigger's context, so the mismatch cannot be authored at all.
- Warning-plus-fallback keeps the build green for beginners but creates "it runs but does nothing / does the wrong thing" bugs, the hardest kind for a non-programmer.
- Heavy per-tick logic is easy to author and hard to diagnose, since nothing in the triggers shows their cost.

### Gaps
- No systematic data on which procedure limits users hit most; GitHub issue searches for lists/arrays and dependency crashes returned little.
- I did not verify whether user-defined loops have any iteration bound in generated code, or how recursion between procedures is handled.
- No official Blockbench integration guide was read (wiki 403).

## 3. From elements to a mod: generators, testing, errors, locking, migration, plugins

### Takeaway
MCreator is a code generator: element JSON goes through generator plugins (YAML definitions plus FreeMarker templates) into a normal Gradle mod project that is compiled and run. Most of its complex machinery (locking, user code blocks, regeneration, compile-error dialogs, converters) exists because of that generation step and Minecraft's moving API.

### Cited Findings

Generators and outputs
- Generators are plugins: `generator-26.3.x` (NeoForge, data pack, resource pack), `generator-1.21.1`, `generator-addon-26.5x` (Bedrock). The NeoForge generator imports the data pack one. — [plugins folder](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins), [generator.yaml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/generator.yaml)
- A `<type>.definition.yaml` lists the files one element produces, with conditions. A single block can yield Java classes (block, block entity, renderer) and many JSON files (blockstate, models, item model, loot table, worldgen features, biome modifier). — [block.definition.yaml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/block.definition.yaml)
- `generator.yaml` also declares source/resource roots, Gradle tasks (`run_client: runClient`, `run_server: runServer`, export to jar), base templates, tag and language file layout, and compatible model mappings. — [generator.yaml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/generator.yaml)
- The generator selector shows status (stable, experimental, LTS, legacy, deprecated, in development) and a feature coverage table per element type and data list. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- Community generator plugins fill gaps: a Fabric generator (supports 2026.2 and a 2026.3 EAP, reported as less complete) and an unofficial Forge 1.20.1 generator. **[search summary]** — [Fabric generator comment](https://mcreator.net/comment/235175), [Forge 1.20.1 generator](https://mcreator.net/comment/299824/)

Testing and errors
- "Run client" runs the Gradle task and launches the game; export produces the mod jar; the workspace can be exported as a shareable ZIP (optionally with the run directory) to attach to bug reports. — [generator.yaml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/generator.yaml), [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- Compile failures are mapped back to elements: "Your workspace contains mod elements that don't compile properly... This was most likely caused by the last mod element you added or edited. Try altering the settings...", with buttons regenerate code, show in workspace, show build log, ignore; the last resort is sending the workspace to the GitHub tracker. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)

Locked code and custom code
- Locking an element stops regeneration, so it is edited only as code; the lock dialog warns that "bug fixes and Minecraft version upgrades won't be applied to the elements that are locked", and unlocking overwrites custom code. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- "User code blocks": regions delimited by `Start of user code block <name>` / `End of user code block <name>` comments are read from the old file and reinjected into the regenerated one (matched by name). — [UserCodeProcessor.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/generator/usercode/UserCodeProcessor.java), [mod.java.ftl](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/templates/modbase/mod.java.ftl)
- MCreator 2024.1 replaced base-file locking with these blocks (existing code had to be migrated by hand); a later request "Bringing back core files locking" (dated 02/08/2026, day/month order not established) says the replacement allows far less customisation. **[search summary]** — [thread 121769](https://mcreator.net/forum/121769/bringing-back-core-files-locking)
- If code is edited but the element is not locked, saving it in the form editor removes the edits. **[search summary]** — [wiki: code editor](https://mcreator.net/wiki/mcreators-code-editor)

Version migration
- Element JSON carries a format version (`formatVersion = 92` today). — [GeneratableElement.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/GeneratableElement.java)
- Converters are kept per release from `v2019_5` to `v2026_3` (107 Java files in those folders, helpers included), including ones that convert or remove removed types. — [converters](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/converter)
- "Regenerate code and build" removes generated code, reloads elements, regenerates, reorganises imports and rebuilds; it can skip elements that fail to import, and warns that locked elements may no longer compile after a Minecraft version change. — [texts.properties](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-localization/lang/texts.properties)
- Removed types are masked by an `unknown` type ("This mod element type no longer exists") instead of breaking load. — [ModElementTypeLoader.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/ModElementTypeLoader.java)

Plugin system
- Plugins have an id, a weight and dependencies; data plugins add or override files (the core, localization, theme and generator parts are themselves plugins); Java plugins get their own class loader and can listen to MCreator events; load failures are reported in a dialog. — [PluginLoader.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/plugin/PluginLoader.java), [core plugin](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core)

### Inferences
- The source of truth is the element JSON; generated code is a disposable projection. Every pain point around locking and custom code is the cost of letting users edit the projection, with no way back into the model.
- There is no visible reverse path (code or jar to elements), so a mod that outgrows the forms becomes a hand-maintained code project for the locked parts.
- Lock-in of the output is low (it is a standard Gradle project and MCreator is open source); lock-in of the workflow is real (leave the forms and you lose upgrades).

### Gaps
- Whether Java plugins need an explicit user opt-in in current versions, and how they are sandboxed (the loader code shown applies no sandbox).
- Whether MCreator hot-reloads anything into a running client (nothing found either way).
- No measurement of build or run-client times.

## 4. What users praise and complain about

### Takeaway
Praise is about the low barrier (free, visual, fast first result, education); complaints are about generated-code quality and lag, breakage or effort on version changes, and a ceiling where users must lock code or learn Java. Independent evidence is thin and mostly anecdotal.

### Cited Findings

Praise
- Used worldwide by players, aspiring developers, online classes and STEM workshops (vendor claim). — [README](https://github.com/MCreator/MCreator#readme), [education page](https://mcreator.net/education)
- A third-party teacher guide says it became popular in STEM workshops for teaching kids programming (no outcome data). **[search summary]** — [Tynker blog](https://www.tynker.com/blog/?p=44246)
- Forum users: a good introduction to Java if you read the generated code and write custom code; best for beginners. **[search summary]** — [how to start custom code](https://mcreator.net/forum/92362/how-do-i-start-learning-custom-code), [best way to learn](https://mcreator.net/forum/107013/what-best-way-start-learning-code)

Complaints
- Code quality: a Scratch forum poster calls MCreator's Java output poorly formatted and breaking a lot (single anecdote). **[search summary]** — [post](https://scratch.mit.edu/discuss/post/7857502)
- Lag: forum threads on tick-driven procedures; one user traced lag to enchantment logic that MCreator put in the tick event (single diagnosis, not confirmed). **[search summary]** — [thread 105259](https://mcreator.net/forum/105259/extreme-lag-when-using-find-path-entity-tick-update), [thread 57538](https://mcreator.net/forum/57538/lag-and-crash-procedures)
- Version changes (issue titles only; each is one report, several may be user error): "Everything is broken because of a version change" — [#4866](https://github.com/MCreator/MCreator/issues/4866); "Unable to port from 1.19.2 to 1.19.4" — [#3828](https://github.com/MCreator/MCreator/issues/3828); "2025.3 gradle fails to build on 2 NeoForge workspaces on Linux" — [#5876](https://github.com/MCreator/MCreator/issues/5876); "Project stuck on 'Preparing world creation' after updating" (2026) — [#6409](https://github.com/MCreator/MCreator/issues/6409).
- "Lost" workspaces after updates are sometimes a cleared recent list or a missing generator plugin rather than deleted files. **[search summary]** — [lost workspaces](https://mcreator.net/forum/83019/lost-all-workspace-when-updated), [deletion bug thread](https://mcreator.net/forum/112759/workspace-deletion-bug)
- Ceiling: loss of customisation after the move to user code blocks. **[search summary]** — [thread 121769](https://mcreator.net/forum/121769/bringing-back-core-files-locking)

### Inferences
- The project's recent work (broken-reference finder, element recovery, local history, MCP with schemas) targets exactly robustness and debuggability, which suggests these were real weak spots.
- "Minecraft moves, workspaces must follow" is structural: much complaint volume comes from the host game, not the editor. A first-party editor shipped and versioned with its engine removes most of it.

### Gaps
- Reddit (r/MCreator, r/feedthebeast) did not surface in search, so the widely repeated community stigma against "MCreator mods" is **not** substantiated here; do not state it as fact without another source.
- No independent, recent (2026) review or user survey found. The one wiki article tried elsewhere (Fandom) refused the fetch (HTTP 402).
- No benchmarks comparing MCreator-generated mods with hand-written ones.

## 5. Design lessons for a data-driven engine (no code generation, no compile step)

### Takeaway
Copy MCreator's authoring ergonomics (typed elements, paged forms with defaults and help, presets, references, one-click test) and drop its generation machinery: if the editor reads and writes the very files the engine loads and validates with the engine's own loader, there is no locking, regeneration or compile-error layer to build.

### Cited Findings
- MCreator already separates a typed, versioned data model (element JSON, `formatVersion`) from output projections. — [GeneratableElement.java](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/GeneratableElement.java), [block.definition.yaml](https://github.com/MCreator/MCreator/blob/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/generator-26.3.x/neoforge-26.3/block.definition.yaml)
- Much of the editor's vocabulary is data: Blockly blocks and triggers as JSON, data lists, templates, help as Markdown, generator coverage in YAML. — [core plugin](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/plugins/mcreator-core)
- Its machine interface was built on generated JSON schemas with validation errors and warnings returned, plus a checkpoint before edits. — [PR #6557](https://github.com/MCreator/MCreator/pull/6557)
- Version upgrades are a chain of per-release converters over element data. — [converters](https://github.com/MCreator/MCreator/tree/8bfd1cec66c086e2c1d72ce174b087fbe966cdc4/src/main/java/net/mcreator/element/converter)

### Inferences (recommendations)
Keep
1. **One element, one document; the editor is a view.** Offer element types that match the player's concept ("a block that falls", "an item you can eat"), even when one element writes several pack files. MCreator's one-element-to-many-files fan-out is what saves beginners most work.
2. **Progressive disclosure.** A valid element from name plus texture; the rest on optional pages with defaults; per-field help as data files; presets and "duplicate an existing element".
3. **Schema-driven forms.** Derive fields, ranges, pickers and help from one schema per element type that the engine also validates against, so a new engine mechanism does not need a hand-written editor class (MCreator pays one GUI class per type).
4. **References as first-class.** Pickers instead of typed ids, find-usages, broken-reference report, safe rename.
5. **Built-in pixel editor, imported models.** A small texture editor covers beginners; rely on an external modeler (Blockbench-like) for models, with precise rejection messages at import. A live 3D preview using the game renderer is cheap to justify when the editor is inside the game, and goes beyond what MCreator's sources show.
6. **History and recovery.** Autosave, undo/checkpoints, a checkpoint before any bulk or agent edit, and never drop an element the loader cannot read (keep it, mark it unknown).
7. **Versioned content with converters** from the first release, tested on old packs.

Change
8. **Validate with the engine's loader, live.** Errors point at element, page and field. The "compiles but does not work" and "most likely your last edit" messages disappear when the same code validates and loads.
9. **Never substitute silently.** Refuse or clearly mark an incomplete rule instead of defaulting to `true`/`0`/`DOWN` or skipping a step.
10. **Test loop in seconds.** Without compilation, "Test" can reload the pack into a sandbox world and place the element in the player's hand. State plainly what needs a world restart (for example id assignment).
11. **No second source of truth.** If hand-editing files is allowed, the editor must round-trip them (preserve unknown fields, detect external changes), avoiding MCreator's lock/unlock dilemma.

Visual logic, if any
12. **Prefer declarative mechanisms to a general scripting graph.** Most element pages can express behaviour as parameters. If rules are needed, use "when <event> if <conditions> do <actions>": the event's typed context filters the available actions (no "missing dependencies"), the engine interprets data server-side with hard budgets, and there is no per-tick free loop to author.
13. **Show cost where it is authored**, and offer event or timer triggers rather than tick triggers.
14. **The escape hatch is engine code, not snippets.** A data-only target cannot copy MCreator's raw-code block; say what is out of scope and collect those requests as candidate engine mechanisms.

Platform
15. **Explicit coverage.** As with MCreator's generator coverage table, the editor should know which mechanisms the running engine version supports and hide or flag the rest.
16. **Scope discipline.** MCreator's 40-odd types grew over seven-plus years of releases; start with the few types the engine already loads from data, and add a type only once the engine supports it.

### Gaps
- No source compares form-based and visual-scripting editors for data-only modding; recommendations 1-16 are reasoning from MCreator's design, not measured results.
- Comparable data-driven tools (for example Bedrock add-on editors or datapack web generators) were outside this note's scope and were not researched.
