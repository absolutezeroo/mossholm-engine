# Declarative "event -> condition -> action" behaviour for blocks: history, limits, safety, and where scripts take over

Scope: data-only behaviour systems (Minecraft Bedrock block/entity events, Minecraft Java enchantment effect components, Hytale Interactions, Vintage Story block behaviors, Factorio data vs control stage, Luanti), what they could express, why some were abandoned, how they are bounded, and design principles for a possible Mossholm trigger/action layer. Research date: 2026-12-22. Lines marked **[unverified]** come from background knowledge or from search-result summaries that I could not open, and must be checked before being cited in an ADR.

## 1. Minecraft Bedrock's former block events system (Holiday Creator Features): capabilities, timeline, reasons for removal

### Takeaway
Bedrock had a full JSON trigger -> event -> response system for blocks and items from 1.16.100. It never left the "Holiday Creator Features" experiment. It was removed from new format versions at 1.20.80 and replaced by **custom components**: JSON parameters on the block that are handled by Script API (JavaScript) callbacks. The custom-component hooks map one to one onto the old triggers. Mojang did not publish a removal rationale that I could find. The official framing is that scripting now "handle[s] the block event scenarios that were originally part of Holiday Creator Features". Bedrock *entity* events (component groups plus add/remove/sequence/randomize/filters) still exist and are documented as current.

### Cited Findings
- **Triggers.** `minecraft:on_fall_on`, `on_interact`, `on_placed`, `on_player_destroyed`, `on_player_placing`, `on_step_off`, `on_step_on` and `random_ticking` were added in 1.16.100 and removed in 1.20.80. All were under Holiday Creator Features, and an experiment had to be enabled for them to work — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- **Timers.** `minecraft:ticking` was added in 1.16.100 and renamed `minecraft:queued_ticking` in 1.19.10. In 1.20.80 (Beta APIs) it became `minecraft:tick` with its `on_tick` parameter removed, so the tick no longer names a JSON event and calls the script's `onTick` instead. `minecraft:tick` left experimental in 1.21.10 — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- **The `events` object.** Added in 1.16.100 and removed in 1.20.80. `set_block_property` was renamed `set_block_state` in 1.20.10. All event responses added in 1.16.100 were removed in 1.20.80 — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- **The response vocabulary,** as listed by the community migration guide: Add Mob Effect, Damage (entities), Damage (items), Decrement Stack, Die (blocks), Die (entities), Play Effect, Play Sound, Remove Mob Effect, Run Command, Set Block, Set Block at Pos, Set Block State, Spawn Loot, Teleport, Transform Item. Each comes with its Script API equivalent — [Bedrock Wiki, Block Event Migration](https://wiki.bedrock.dev/blocks/block-event-migration)
- **Control nodes.** The 1.16.100 response list ran from `add_mob_effect` to `trigger` — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history). **[unverified detail]** Block events also had `sequence` and `randomize` nodes with Molang `condition` strings. Triggers had the shape `{ "event": "...", "target": "self", "condition": "<molang>" }`, and a `trigger` response could call another event. This matches the entity-event structure documented below. The official block event-response reference page now returns HTTP 404 (`learn.microsoft.com/.../blockevents/blockeventlist`, fetched 2026-12-22), so it has been taken down.
- **A conditions bug.** In a block event, a `randomize` `trigger` with a `condition` ran even when the condition was false (reported in 1.16.201) — [MCPE-119469 via search summary](https://bugs-legacy.mojang.com/browse/MCPE-119469) **[only the search snippet was seen]**
- **The official replacement.** The 1.21.20 notes say: "Block Custom Components — Scripting APIs to handle the block event scenarios that were originally part of 'Holiday Creator Features'". They map `random_tick` -> `onRandomTick`, `on_step_on` -> `onStepOn`, `on_player_interact` -> `onPlayerInteract`, `queued_tick` -> `onTick`, `on_step_off` -> `onStepOff`, `on_player_destroyed` -> `onPlayerDestroy`, `on_fall_on` -> `onEntityFallOn`, `on_player_placing` -> `beforeOnPlayerPlace`, `on_placed` -> `onPlace`. Item events were treated the same way (`on_use`, `on_use_on`, `on_mine_block`, `on_complete_use`, `on_consume`, `on_hit_entity`) — [Microsoft Learn, 1.21.20 Update Notes](https://learn.microsoft.com/en-us/minecraft/creator/documents/update1.21.20)
- **What custom components are.** "Custom components combine JSON-driven configuration of blocks and items with the power of targeted scripting… composable and reuseable script functionality… ensuring your scripts only run for the specific blocks and items they're intended to control." Components are registered in `system.beforeEvents.startup`. "All the event notifications are stateless." When several custom components are on one block, "the event is sent to the custom components in the order they are listed." A component on a permutation overrides the one on the base block — [Microsoft Learn, Introducing Custom Components](https://learn.microsoft.com/minecraft/creator/Documents/CustomComponents)
- **Custom Components V2 (Script API 2.0)** passes the block JSON's parameters to the script, for example `"content:turn_to": { "into": "minecraft:dirt" }`, and different permutations can carry different parameters. In V1, components were listed in a `minecraft:custom_components` array. In V2 they sit in `components` like native ones — [Microsoft Learn, Introducing Custom Components](https://learn.microsoft.com/minecraft/creator/Documents/CustomComponents). The format history records `minecraft:custom_components`: added in 1.20.80 (Beta APIs), released in 1.21.10, and removed in 1.21.80/1.21.90 in favour of entries in `components` — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- **Community impact.** The removal of the experiment (around 1.21.20, August 2024) broke many add-ons, and add-on authors published "no longer requires Holiday Creator Features" updates. Players filed "Bring back Holiday Creator Features" requests on the feedback site — [itch.io devlog](https://tac-onite.itch.io/tacos-critters/devlog/783602/no-longer-requires-holiday-creator-features), [Minecraft Feedback post](https://feedback.minecraft.net/hc/en-us/community/posts/31211642664205-Bring-Back-the-Holiday-Creator-Feature), [Reddit thread on 1.21.20 (mirror)](https://axebps-redlib.hf.space/r/Minecraft/comments/1eregwe/minecraft_12120_bedrock/li2arwv/?context=3)
- **A conflicting date.** One search summary said the item format history lists item `events` as removed in 1.21.0 — [Bedrock Wiki, Item Format History](https://wiki.bedrock.dev/items/item-format-history) **[not opened; the block page says 1.20.80]**. The likely reconciliation is that format_version 1.20.80+ dropped the fields and the experiment toggle itself went away around 1.21.20. **[inference]**
- **Entity events are still current.** "Events are used to add and remove component groups from an entity." They have `randomize` (weighted), `sequence`, `filters` (`all_of`/`any_of`/`none_of`, with `test`/`subject`/`operator`/`value`/`domain`) and `trigger`. "Sequences and randomizers can be nested indefinitely." "An event can run another event." Events can also be sent to other entities, for example the Evoker's `send_event` "wololo" — [Microsoft Learn, Entity Events](https://learn.microsoft.com/en-us/minecraft/creator/documents/entityevents)
- **Entity events execute lazily.** "The effects of that event are determined immediately, but those changes are not applied to the entity until the entity ticks… filters in later entries in a sequence array won't see changes from earlier in that array." Mojang also warns that calling events in unexpected ways produces "strange entity states" that "aren't intentionally supported" — [Microsoft Learn, Entity Events](https://learn.microsoft.com/en-us/minecraft/creator/documents/entityevents)

### Inferences
- Mojang dropped the data-only *action* layer, but **not** the declarative *configuration* layer. Triggers survived as script hooks with the same names, while conditions and responses moved into code. The declarative layer that remains is "which component, with which parameters, on which permutation".
- Bedrock's experience points to three failure modes for a data-only action layer: (a) the vocabulary is never complete, so `run_command` became the escape hatch and with it a second, untyped language inside JSON; (b) conditions were Molang strings, an expression language with its own semantics and bugs (MCPE-119469); (c) the system stayed experimental for about 8 years (1.16.100 to 1.20.80) and its removal broke content. Keeping both a JSON action language and a script API doubled the surface Mojang had to keep stable. **[inference: Mojang states no rationale]**
- Entity events survived because they do one narrow thing: they swap declared component sets. This is close to Mossholm's "block-state property -> per-state permutation" model. Bedrock's own lesson is that "set a state, and let state-dependent components do the work" is the part that lasts.
- The "deferred apply" semantics of entity events, where filters cannot see changes made earlier in the same sequence, is a determinism choice worth copying deliberately, but documenting loudly.

### Gaps
- No official Mojang text explaining *why* block events were removed rather than graduated. I searched the Learn changelogs and the feedback site.
- I could not retrieve the exact parameters and limits of the old event responses (for example whether `trigger` recursion was bounded), because the official reference page is gone (404).

## 2. Hytale's Interactions system: what content can express without Java plugins

### Takeaway
Hytale (early access from January 2026; modding post of 20 November 2025) puts gameplay behaviour into JSON "data assets", including **interactions**: chains of typed interaction nodes started by "root interactions" per input. The chains have control-flow nodes (Condition, Serial, Parallel, Repeat, Select, Replace, CancelChain, Interrupt) and a fixed set of action and condition types. New *types* of nodes need Java server plugins. Hypixel says interactions are "painful to configure in raw JSON", rejects text scripting as "a false compromise", and plans node-based visual scripting as the sandboxed layer. All modding is server-side and there are no client mods.

### Cited Findings
- **Official.** "Hytale Modding Strategy and Status", by Slikey (Kevin Carstens, Technical Director), 20 November 2025. JSON data assets "Drive gameplay behaviour and define core content" (blocks, items, NPCs, world generation, drop tables). The Asset Editor "Supports most asset types, with notable limitations around NPCs, world generation, and interactions". NPCs, interactions and world generation are "painful to configure in raw JSON", which motivates node-graph editors — [Hytale official blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- **Official.** On text scripting: script languages like Lua are still programming languages, so adding one is "a false compromise". Hypixel wants to "avoid fragmenting logic across multiple 'half-languages'". Visual scripting is a "core pillar", meant to "Provide a sandboxed, safe environment for sharing logic", and programmers would "extend it with performance-critical nodes". Java plugins "come with safety concerns" — [Hytale official blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- **Official.** "All modding in Hytale is based on the host of the server"; "we don't intend to support any client mods"; the client should "remain stable, secure, and consistent" — [Hytale official blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- **Community docs ("Hytale Server Docs (Unofficial)", vulpeslab).** A root interaction is the entry point for an input type. It lists interaction IDs run in sequence, with an optional cooldown and rules such as blocking roots or allowed game modes, under `Item/RootInteractions/`. Interaction types:
  - Control flow: `Condition`, `Serial`, `Parallel`, `Repeat`, `Select`, `Replace`, `CancelChain`, `Interrupt`.
  - Server-side actions: `DamageEntity`, `ApplyEffect`, `ClearEntityEffect`, `ChangeStat`, `LaunchProjectile`, `SpawnPrefab`, `OpenContainer`, `ModifyInventory`, `SendMessage`, `Door`, `LaunchPad`.
  - "Client-validated" actions: `PlaceBlock`, `BreakBlock`, `UseBlock`, `UseEntity`, `Charging`, `Chaining`, `ChangeBlock`, `ChangeState`, `FirstClick`, `ApplyForce`.
  - Conditions: `BlockCondition`, `CooldownCondition`, `EffectCondition`, `StatsCondition`, `MovementCondition`, `DestroyCondition`, `PlacementCountCondition`.
  - Cooldowns are per ID, with multiple charges and an `InterruptRecharge` setting.
  - Custom interaction classes are Java (override `firstRun`).
  - The page gives **no numeric bounds** on chain length or depth.

  — [hytale-docs.pages.dev (community)](https://hytale-docs.pages.dev/modding/systems/interactions)
- **Community.** Each interaction has a `Type` and an optional `Next`, forming sequential pipelines. `InterruptedBy`, `Rules` and `RunTime` fields control cancellation and minimum duration — [nevesb Hytale modding docs, Interaction Chaining (community)](https://nevesb.github.io/hytale-modding-docs/reference/concepts/interaction-chaining); [hytalemodding.dev interaction reference (community)](https://hytalemodding.dev/en/docs/server/interaction-reference) **[seen only through search summaries; field names may vary by version]**

### Inferences
- Hytale's split between client-validated and server-side interactions is the closest public analogue to the prediction question Mossholm faces. Some actions (place, break, use, change block state) are predicted by the client and then validated. Others (damage, effects, inventory, spawning) are server-only.
- Hytale's position is that a data-only action graph is *useful* but needs a dedicated editor to be bearable. Its sandboxed extension story is visual scripting plus Java-authored nodes, not more JSON vocabulary. Mossholm's analogue would be RON nodes plus engine-authored (Rust) node types now, and Luau scripts later.
- Hytale has `Repeat` and chain-to-chain references with no documented bounds. If Mossholm copies the node model, it must add explicit limits that Hytale's public docs do not show.

### Gaps
- No official Hytale reference documents the interaction schema. All field and type names above come from community docs reverse-engineered from the server jar and assets, so they may change.
- I found no information on how Hytale bounds chain execution (depth, loops, per-tick budget).

## 3. The other models: configurable components (Vintage Story), data vs control stage (Factorio), all-script (Luanti), and Minecraft Java's declarative effect components

### Takeaway
Three stable designs exist besides Bedrock's abandoned one:
1. **Fixed, parameterised behaviours in data, with logic in code.** Vintage Story has about 45 C# block behaviors configured by JSON. Factorio has immutable prototypes plus Lua control-stage events.
2. **Everything in script.** Luanti.
3. **A narrow, typed, declarative effect vocabulary with predicate conditions, bound to fixed engine hooks.** Minecraft Java's 1.21 enchantment effect components, a strong recent example that Mojang *added* rather than removed.

Java's design succeeds because hooks are engine-chosen, effects are a closed typed list with numeric ranges, and `run_function` is the explicit escape hatch to the command language.

### Cited Findings
- **Vintage Story.** Block behaviors "are added through the `behaviors` field at the top level (same level as the `code` field) of a block json file". Each is `{ name, properties? }`. The wiki table lists 45 behaviors as of game 1.18.14, among them BreakIfFloating, CanAttach, Container, Door, ExchangeOnInteract, FiniteSpreadingLiquid, Harvestable, HeatSource, HorizontalOrientable, Ladder, Lockable, Multiblock, OmniAttachable, Pillar, PushEventOnBlockBroken, RightClickPickup, Unstable, UnstableFalling and WrenchOrientable. Separate `entityBehaviors` exist for block entities. The page is marked outdated (last edited 21 November 2024) — [Vintage Story wiki, Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- **[unverified]** In Vintage Story, behaviors are C# classes whose hooks return an `EnumHandling` (PassThrough / Handled / PreventDefault / PreventSubsequent) to compose with the block class and with each other. New behaviors require a C# code mod. *(Background knowledge; the fetched page does not explain it.)*
- **Factorio, data stage.** Mods add or change prototypes through `data`. "No game instance exists". Unrecognised properties are ignored. At the end "all prototypes are constructed". In the control stage "prototypes can no longer be modified". Runtime behaviour lives in `control.lua` event handlers. Deviating from the `on_load` rules "will lead to desyncs, breaking both multiplayer and replays", and joining players' Lua state must be "identical" to that of existing players — [Factorio Lua API, Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html). The page does not state *why* prototypes are frozen.
- **Minecraft Java enchantment effect components.** Introduced in 1.21 (snapshot 24w18a) as data-pack enchantments.
  - Value-effect components (`damage`, `knockback`, `item_damage`, `projectile_count`…) take value effects (`set`, `add`, `multiply`, `remove_binomial`, `all_of`) with level-based values (`linear`, `levels_squared`, `clamped`, `fraction`, `lookup`, `exponent`).
  - Entity-effect components (`hit_block`, `tick`, `projectile_spawned`, `post_attack`, `post_piercing_attack`) and `location_changed` run entity effects: `all_of`, `apply_exhaustion`, `apply_impulse`, `apply_mob_effect`, `change_item_damage`, `damage_entity`, `explode`, `ignite`, `play_sound`, `replace_block`, `replace_disk`, `run_function`, `set_block_properties`, `spawn_particles`, `summon_entity`.
  - Each component has an optional `requirements` predicate, which "Cannot be of type `minecraft:reference`; all predicates must be in-lined". Each component defines its own loot context.
  - Numeric bounds are set by the schema: `max_level` 1–255, `weight` 1–1024, `play_sound` volume 0.00001–10 and pitch 0.00001–2, `damage_protection` capped at 80%.
  - The vocabulary keeps growing release by release: `projectile_spawned` (1.21.2), `apply_impulse` and `post_piercing_attack` (1.21.11), `apply_exhaustion` (25w43a).

  — [Minecraft Wiki, Enchantment definition](https://minecraft.wiki/w/Enchantment_definition)
- **The Java command escape hatch.** Command-block chains are capped by `maxCommandChainLength` (default 65536). Because chain blocks added during a tick also execute, "by cloning themselves they can ensure that the chain never ends" before the cap. Functions spend a command quota from the same gamerule, and a fixed bug let functions with redirect modifiers "ignore the limit and can even recurse infinitely". Setting the gamerule to 0 stopped all command execution, `/stop` included, until the world was edited externally (MC-265778, fixed) — [Mojira MC-124447](https://bugs.mojang.com/browse/MC-124447), [MC-143265](https://bugs.mojang.com/browse/MC-143265), [MC-265778](https://bugs-legacy.mojang.com/browse/MC-265778) **[seen through search-result summaries]**
- **Control flow in data packs.** It is achieved "only… by executing other functions via the `function` command" (with `execute` for conditions) — [Esolangs, Minecraft Commands](https://esolangs.org/wiki/Minecraft_Commands). The page does **not** claim Turing completeness.
- **Luanti.** Everything is Lua. **[unverified: the API page I tried returned 404.]** ABMs (Active Block Modifiers) run on loaded map blocks by `interval` and `chance` over `nodenames`. Node timers and LBMs (on load) exist. ABMs are exactly the "sweep over loaded blocks" pattern that Mossholm's ADR 0029 forbids.

### Inferences
- The Java enchantment system shows that a declarative effect system can be rich *and* lasting when:
  - the engine owns the hook points (`post_attack`, `hit_block`, `tick`), and data cannot invent new events;
  - conditions reuse one existing, typed predicate language (loot predicates), with references banned in this context, which removes indirect recursion through shared definitions;
  - effects are a closed typed set with schema-level numeric ranges;
  - composition is limited to `all_of` (a list), with no loops or jumps.

  Its unbounded part is `run_function`, which crosses into the command language with its own quota.
- Across all systems, the line sits in the same place. Data chooses **which engine behaviour** runs, **with which parameters**, **under which simple predicate**. Code (C#, Lua, JS, Java, Wasm) is needed for **new behaviour kinds, state beyond the declared properties, loops, and anything that searches or iterates the world**.
- Factorio's freeze (prototypes immutable once the game runs, all mutation through deterministic event handlers) matches Mossholm's content-hash and registry-locked model well. It argues for any trigger layer to be resolved and validated at pack load into an immutable compiled form, never interpreted from raw RON at runtime.

### Gaps
- No source found on why Factorio freezes prototypes (I assume determinism and performance, unverified).
- The Luanti ABM, LBM and node timer docs were not retrieved (404). The claims above are background knowledge.
- I found no GDC talk or postmortem specifically on data-driven trigger systems within the call budget.

## 4. Design: vocabulary, bounds, Turing-completeness, prediction, debuggability, versioning

### Takeaway
A safe trigger layer for Mossholm is **a typed, closed, non-recursive rule table compiled at pack load**:
- engine-defined events;
- conditions that are pure predicates over the event's local context;
- actions from a closed list, each with a static cost;
- any follow-up behaviour goes through the existing budgeted event queue, as a new event on a *later* tick, with depth, fan-out and per-tick budgets.

This keeps the layer strictly less powerful than the scripts. Turing-completeness then only appears through world feedback loops that cross ticks, the same way Minecraft redstone does, and the budgeted queue already bounds those per tick.

### Cited Findings (design evidence from the systems above)
- **Recursion and chaining are where the danger lies.** Bedrock entity events allow "An event can run another event", and "Sequences and randomizers can be nested indefinitely" — [Microsoft Learn, Entity Events](https://learn.microsoft.com/en-us/minecraft/creator/documents/entityevents). Java command chains needed a 65536 cap, and self-cloning chains and function redirects escaped it — [Mojira MC-124447](https://bugs.mojang.com/browse/MC-124447), [MC-143265](https://bugs.mojang.com/browse/MC-143265). A limit of 0 froze the server — [MC-265778](https://bugs-legacy.mojang.com/browse/MC-265778)
- **Inlined conditions without references remove indirect recursion.** Java enchantment `requirements` "Cannot be of type `minecraft:reference`" — [Minecraft Wiki, Enchantment definition](https://minecraft.wiki/w/Enchantment_definition)
- **Deferred application gives clean semantics but surprises authors.** In Bedrock entity events, "filters in later entries in a sequence array won't see changes from earlier in that array" — [Microsoft Learn, Entity Events](https://learn.microsoft.com/en-us/minecraft/creator/documents/entityevents)
- **Handler ordering must be defined.** With Bedrock custom components, "the event is sent to the custom components in the order they are listed" — [Microsoft Learn, Custom Components](https://learn.microsoft.com/minecraft/creator/Documents/CustomComponents)
- **Prediction split.** Hytale separates client-validated interactions (place, break, use, change block or state) from server-only ones (damage, effects, inventory, spawn) — [hytale-docs (community)](https://hytale-docs.pages.dev/modding/systems/interactions)
- **Authoring pain.** Hytale says interactions are painful "in raw JSON" and plans node-graph tooling — [Hytale official blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status). Bedrock's Molang condition bug — [MCPE-119469](https://bugs-legacy.mojang.com/browse/MCPE-119469) **[snippet only]**
- **Versioning cost.** Bedrock removed the whole response vocabulary in one format version (1.20.80) and kept old formats behind an experiment, which broke add-ons on toggle removal — [Bedrock Wiki, Block Format History](https://wiki.bedrock.dev/blocks/block-format-history), [Minecraft Feedback](https://feedback.minecraft.net/hc/en-us/community/posts/31211642664205-Bring-Back-the-Holiday-Creator-Feature)

### Inferences: a candidate vocabulary for Mossholm (proposal, not sourced fact)
- **Events** (all engine-emitted; packs cannot define new events):
  - `interacted` (with hand or held-item context);
  - `stepped_on`, `stepped_off`, `fell_on` (with fall distance);
  - `placed`, `broken` (by whom: player, explosion, support loss);
  - `neighbour_changed` (face plus new block tag), already event-driven in ADR 0029 terms;
  - `timer_elapsed` (only a timer the block itself scheduled);
  - `loaded` (the catch-up hook required by ADR 0029 for lasting processes).

  No `random_tick` and no `every_n_ticks`, because both are sweeps.
- **Conditions** (pure, constant-cost, no world search):
  - a property equality or range on this cell's state;
  - the held item's tag or id;
  - the actor's kind (player or other);
  - one specific neighbour face's block tag;
  - a seeded chance (`chance: 0.25`, hashed from world seed, position, tick and rule index);
  - `all`, `any` and `not` combinators, with a depth cap (say 4) and a node cap (say 16).

  Ban any condition that scans (for example "any block of tag X within N"); that is script territory.
- **Actions** (closed list, each with a fixed cost unit):
  - `set_property`, `cycle_property` (with wrap or clamp);
  - `replace_self` (with the property mapping);
  - `schedule_timer` (one shot, delay bounded to [1, N] ticks, at most one pending per cell per rule — this replaces `queued_ticking`);
  - `emit` to one adjacent cell (a new `neighbour_changed`-style event, queued for the next tick, never the same tick);
  - `drop_loot` (a loot table id);
  - `damage_actor` / `heal_actor` (amount capped);
  - `consume_held` (count capped);
  - `play_sound` / `spawn_particles` (client-side only, cosmetic);
  - `cancel` (veto the default behaviour, like `beforeOnPlayerPlace` or VS `PreventDefault`).

  No `run_command`, no teleport, no arbitrary set-block-at-offset beyond the 6 or 26 neighbours, no spawning of entities with their own behaviour (script territory).
- **Bounds** (all validated at pack load, with errors that name the pack, file, block, rule index and field):
  - rules per block-state permutation at most R (say 8);
  - actions per rule at most A (say 8);
  - condition tree depth and size capped;
  - follow-up events only through the existing budgeted block-update queue, at least 1 tick later;
  - a per-origin "generation" counter carried on queued events, with a cap (say 16): reaching it drops the event and logs a counter, never panics;
  - a per-tick global budget, already present in the queue design;
  - a per-chunk cap on pending timers.

  These numbers are placeholders and belong in the validated config (INV-22), not as constants.
- **Static loop detection.** At load, build the graph "rule emits event E at a neighbour, whose block has a rule on E". Cycles are allowed (they are how clocks and redstone work), but they are bounded at run time by the generation cap and the 1-tick delay, so each tick's work stays O(budget). Warn the author about zero-condition cycles.
- **Turing-completeness.** A layer with properties, timers and neighbour emission is, as a whole *world*, Turing-complete in the same sense as redstone. That is acceptable because each tick is bounded and cost follows activity (ADR 0029). What must never exist is *intra-tick* unbounded work: no same-tick re-entry, no loops inside a rule, no references between condition definitions.
- **Prediction.** Mark each action `predictable` or `server_only` in the engine, not in the pack.
  - Predictable: `set_property`, `cycle_property` and `replace_self` when the rule's conditions only read data the client has (cell state, held item, neighbour tags), plus sounds and particles.
  - Server-only: loot, damage and heal, timers, emit.
  - A seeded chance is predictable only if the RNG inputs are all replicated (world seed, position, server tick, rule index). Otherwise mark it server-only.
  - This matches the Hytale split and Mossholm's deterministic `game_sim` (INV-05).
- **Debuggability.**
  - Compile rules into a numbered, inspectable form.
  - Give the debug channel a "why did this cell change" trace (event -> rule index -> conditions true/false -> actions), with per-rule counters for fired, dropped by budget and dropped by generation cap.
  - Make `cargo xtask content-report` list each block's rules and their static cost.
- **Versioning.**
  - Version the rule schema with the pack format.
  - Make actions and conditions RON enums (add variants at the end, the same as the protocol rule).
  - Unknown fields are errors (unlike Factorio, which ignores them), so typos surface.
  - Never remove a vocabulary entry without a migration path. Bedrock's lesson is that removing a whole layer in one version breaks every pack.

### Gaps
- No published numbers from any engine for "rules per block" or "actions per event" limits. The numbers above are design placeholders.
- No source measured server cost per declarative rule compared with a script call (for example Bedrock events against custom components).

## 5. Where experienced developers draw the line between declarative components/actions and scripts, and design principles for Mossholm

### Takeaway
Every system studied converges on the same layering:
1. typed engine components with parameters;
2. *optionally* a small, closed, typed declarative effect vocabulary on engine-chosen hooks with predicate conditions (Java enchantments, Bedrock entity events, Hytale interactions);
3. code for everything else.

The data-only *action language* that tried to be general (Bedrock block events with `run_command`) was the one removed. Mojang replaced it with "data parameters + script handler". Hypixel explicitly refuses "half-languages" and puts the general layer in visual scripting.

For Mossholm, a trigger/action layer is worth adding only as a thin layer. It is a way to wire existing engine components and block-state properties to engine events, never a mini programming language. Its vocabulary should grow by adding engine-implemented action kinds, not by adding control flow.

### Cited Findings
- **Bedrock.** Data parameters plus script handlers replaced JSON events: "Custom components combine JSON-driven configuration… with the power of targeted scripting" — [Microsoft Learn, Custom Components](https://learn.microsoft.com/minecraft/creator/Documents/CustomComponents); [Microsoft Learn, 1.21.20 Update Notes](https://learn.microsoft.com/en-us/minecraft/creator/documents/update1.21.20)
- **Hytale.** "A false compromise"; "avoid fragmenting logic across multiple 'half-languages'"; visual scripting for "a sandboxed, safe environment for sharing logic", extended by programmers "with performance-critical nodes" — [Hytale official blog](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- **Minecraft Java.** In 2024–2025 it *added* a declarative effect system with predicate conditions and keeps extending its effect list, with `run_function` as the declared escape hatch — [Minecraft Wiki, Enchantment definition](https://minecraft.wiki/w/Enchantment_definition)
- **Vintage Story.** About 45 named, parameterised behaviors cover doors, ladders, containers, falling blocks, liquids, orientation and harvesting without per-block code — [Vintage Story wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- **Factorio.** Declarative prototypes, frozen at runtime, with all dynamic logic in deterministic Lua event handlers — [Factorio Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)

### Inferences: design principles for a Mossholm trigger/action layer
1. **Data-level state machines, not programs.** The main declarative tool stays "block-state properties + per-permutation components" (the part of Bedrock that survived: entity component groups and block permutations). A trigger should mostly *change a property*, and the components bound to the new permutation do the rest. Prefer adding a parameterised engine component (Vintage Story style) over expressing a behaviour as a chain of actions.
2. **Engine-owned hooks only.** Packs attach rules to a closed `BlockEvent` enum. No pack-defined events, no `random_tick`, no periodic hooks (ADR 0029). Lasting processes use `schedule_timer` or `loaded` catch-up.
3. **Closed, typed vocabularies, with no escape hatch.** Conditions and actions are Rust enums with validated parameters. There is no `run_command` or string expression language (no Molang equivalent): Bedrock's escape hatch and string conditions were the weak points. The escape hatch is *ADR 0013 scripts*, reached by a named custom component (`"ns:my_component": { params }`), exactly like Bedrock custom components V2.
4. **No control flow inside a rule.** A rule is `on <event> if <predicate tree> do <action list>`, plus at most a weighted `choose_one` with a seeded RNG. No `Repeat`, no jumps, no rule-to-rule calls, no condition references (Java bans `reference` in requirements).
5. **Follow-ups are deferred and budgeted.** Every follow-up (emit, timer) goes into the existing budgeted queue and runs at least 1 tick later. A generation counter caps causal chains, and per-tick and per-chunk caps bound the work. This makes world-level Turing-completeness harmless and each tick bounded.
6. **Static cost.** Each action kind has an engine-declared cost. Validation rejects a permutation whose worst-case rule cost exceeds a config bound, and `content-report` prints it.
7. **Prediction is an engine property.** Each action and condition kind is tagged predictable or server-only. A rule is client-predicted only if all of its parts are predictable and its RNG inputs are replicated. Otherwise the client waits for the server.
8. **Hostile-pack hardening.** Caps on rule counts, tree depth and sizes, delays and amounts, all checked at load with precise errors (pack, file, block, rule, field). The runtime fails soft (dropped events counted, never a panic, INV-03). Rules compile into a frozen form that enters the content hash (Factorio-style freeze).
9. **Engine/game boundary.** Action and condition names describe mechanisms (`set_property`, `cycle_property`, `replace_self`, `consume_held`), never game nouns (INV-10, ADR 0039).
10. **Grow by vocabulary, never by expressiveness.** When authors hit the wall (searching an area, inventories, multi-step state, entity AI), the answer is a script custom component, not a new control-flow construct. Write this boundary into the ADR, so the trigger layer does not become a "half-language" (Hytale's word).
11. **When to delay.** If the scripts (ADR 0013) are far off and the owner "does not want to be limited", the trigger layer covers the common 80%: doors, levers, toggles, pressure plates, crop stages via timers, consumable interactions, simple neighbour reactions. Only if it is built on (1)–(10) can it later be kept unchanged next to the scripts rather than removed as Bedrock's was. **[inference]**

### Gaps
- No primary source in which Mojang, Hypixel or Anthropic-unrelated engine developers state the line between declarative and scripted behaviour in exactly these terms. The principles above are synthesised from the systems' observable designs and the Hytale blog's stated philosophy.
- No GDC talk on data-driven trigger systems was found within the research budget. A follow-up could search "GDC data-driven gameplay events Bungie/Insomniac" or "Unreal Gameplay Ability System gameplay cues/effects" (GAS is a relevant typed effect/tag model), which were not covered here.
