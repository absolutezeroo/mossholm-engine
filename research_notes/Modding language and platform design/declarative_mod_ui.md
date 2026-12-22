# Declarative, server-driven mod UI and visuals for a Bevy 0.20 client (survey, December 2026)

Scope: how a client can show mod-defined screens and visuals when the server never sends code; what platforms do; which Bevy 0.20 crates can carry it; security limits. Research date: 2026-12-22. Crate versions and Bevy requirements below were read from the crates.io API (`/api/v1/crates/<name>` and `/<version>/dependencies`) on that date, not from memory.

## 1. How established platforms do mod UI without client code

### Takeaway
Every platform that refuses client code converges on the same split: the client owns a fixed vocabulary of widgets (including a native inventory-slot widget), the server or a pack ships a declarative tree that references those widgets by id, and interaction comes back as named events or bound values that the server validates. Platforms differ mainly in whether layout lives in client-side asset files (Hytale `.ui`, Bedrock JSON UI) or is built per-open by server code (Luanti formspec strings, Bedrock `CustomForm`, Factorio `LuaGuiElement`), and every one of them that grew big has had to rewrite or replace its first format.

### Cited Findings

**Luanti (ex-Minetest) formspecs**
- A formspec is a single string of `name[args]` elements, e.g. `size[8,9] list[context;main;0,0;8,4;]`; versioned by `formspec_version[n]`; latest listed is v12 (Luanti 5.18.0). Notable versions: v2 (5.1.0) forced real coordinates, v3 (5.2.0) definition-order drawing and `scroll_container[]`, v6 (5.6.0) nine-slice and `animated_image`, v9 (5.12.0) `allow_close[]`, v11 (5.17.0) `hypertip[]` — [Luanti formspec docs](https://api.luanti.org/formspec/)
- Inventory slots are a native element: `list[<inventory location>;<list name>;X,Y;W,H;start]` with locations `current_player`, `context`, `player:<name>`; `listring[]` defines the shift-click ring between lists. Slot moves are handled by the engine's inventory system, not by the formspec — [Luanti formspec docs](https://api.luanti.org/formspec/)
- Interaction: field values are sent to the server on button click and "returned in fields to `on_receive_fields`"; `_exit` suffix closes the form; hypertext actions arrive with an `action:` prefix — [Luanti formspec docs](https://api.luanti.org/formspec/)
- Styling via `style[selector;prop=value]` and `style_type[type;...]` with states `hovered`, `pressed`, `focused` combined by `+`; styles apply only to elements that follow them — [Luanti formspec docs](https://api.luanti.org/formspec/)
- Escaping is the mod's job: `core.formspec_escape` must be used for player-supplied text, names/values cannot contain control characters; no documented max length or element count — [Luanti formspec docs](https://api.luanti.org/formspec/)
- The replacement effort has stalled: the long-running "Formspec replacement" issue ruled out HTML/CSS and asked for a complete spec, the ability to modify existing forms and error detection — [luanti#6527](https://github.com/luanti-org/luanti/issues/6527). v-rob's new UI API (Lua tables, `ui.Window`/`ui.Flex`/`ui.Grid`, CSS-like selectors, `ui.open`/`ui.update`, binary network serialization) was closed unmerged on 2026-01-25 with label "Adoption needed"; it had no text editing — [luanti#14263](https://github.com/luanti-org/luanti/pull/14263)
- Community library `flow` is a Lua layout manager that generates formspecs (described as experimental) — [minetest-flow](https://github.com/luk3yx/minetest-flow)

**Minecraft Bedrock**
- JSON UI (resource-pack files under `RP/ui/`, `_ui_defs.json`, namespaces, `@` inheritance, `$variables`, `#bindings`, element types `panel`, `stack_panel`, `label`, `image`, `button`, `grid`, `factory`, `custom`, `screen`, a `modifications` array with `insert_back`/`replace`/`remove` to patch vanilla screens) — [Bedrock Wiki JSON UI intro](https://wiki.bedrock.dev/json-ui/json-ui-intro)
- Addons pass data to JSON UI via hacks on engine strings such as `$actionbar_text` / `#hud_title_text_string` (conditional visibility when the title text equals a magic string) — [Bedrock Wiki JSON UI intro](https://wiki.bedrock.dev/json-ui/json-ui-intro)
- JSON UI is being deprecated: "any add-ons using JSON UI will eventually break in the coming years"; its successor Ore UI "is hardcoded and cannot be modified by resource packs" — [Bedrock Wiki JSON UI intro](https://wiki.bedrock.dev/json-ui/json-ui-intro). UI-pack creators report screens (Play, Create World, Achievements) are now impossible to modify — [Minecraft feedback thread](https://feedback.minecraft.net/hc/en-us/community/posts/48184100415245-ore-ui-ore-json-ui); petition for a toggle — [change.org](https://www.change.org/p/minecraft-bedrock-stop-enforcing-the-ore-ui) (community opinion)
- Server-side forms: `@minecraft/server-ui` 2.4.0 stable (2.6.0-beta for 1.27 preview). Classic `ActionFormData` (button list with images), `MessageFormData` (two buttons), `ModalFormData` (questionnaire of controls) — [server-ui module](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server-ui/minecraft-server-ui)
- New "data driven (DDUI)" `CustomForm`: built server-side with chained `button`, `toggle`, `slider`, `dropdown`, `textField`, `label`, `header`, `divider`, `spacer`, `image(src, pack)`, `multiButtonRow` (max 3), `closeButton`; `show()` returns `Promise<DataDrivenScreenClosedReason>`. Values are `ObservableString/Number/Boolean`: "Any Observable values bound to form components will automatically update the UI when their values change", and player edits update the observable — i.e. two-way binding to a live open form. Images must be a relative path inside a named resource pack (no arbitrary URLs) — [CustomForm](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server-ui/customform)

**Minecraft Java container menus**
- Menus are a fixed registry of ~25 window types (`generic_9x1`..`generic_9x6`, `generic_3x3`, `crafter_3x3`, `anvil`, `furnace`, `crafting`…); slots are numbered container-first then player inventory; slot `-999` = click outside — [Minecraft Wiki, Java protocol/Inventory](https://minecraft.wiki/w/Java_Edition_protocol/Inventory)
- The click packet is an intent: container id, state id, slot, button, click mode, changed slots and the carried item (now as a hashed stack, CRC32 of components) — [azalea s_container_click.rs](https://azalea.matdoes.dev/src/azalea_protocol/packets/game/s_container_click.rs.html). The state id changes only when the server sends a container update, so a stale click is detectable — [azalea-entity inventory.rs](https://docs.rs/azalea-entity/latest/src/azalea_entity/inventory.rs.html). Desync on close is an open bug/proposal — [MC-267145](https://bugs-legacy.mojang.com/browse/MC-267145)

**Hytale (Early Access since January 2026)**
- Official stance (2025-11-20): no client mods, "The client should remain stable, secure, and consistent"; Hytale "currently uses three UI frameworks", is removing two and consolidating on NoesisGUI; asset-driven UIs are "incomplete and limited"; no timeline. Text scripting (Lua) ruled out in favour of visual scripting; Blockbench plugin for models/textures/animations — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Current custom UI (community docs, unofficial): layouts are `.ui` files in a plugin's asset pack (`Common/UI/Custom/`, manifest `"IncludesAssetPack": true`); markup like `$Common = "Common.ui"; Group #MyPanel { LayoutMode: ...; Anchor: ...; }` with named styles `@MyTex = PatchStyle(TexturePath: ...)`. Server Java `CustomUIPage.build(ref, UICommandBuilder, UIEventBuilder, store)`; `UICommandBuilder` has `append`, `appendInline`, `insertBefore`, `clear(selector)`, `remove(selector)`, `set("#CoinsLabel.Text", value)`; `sendUpdate` sends only the delta commands, `rebuild()` redoes the page. `UIEventBuilder.addEventBinding(type, selector, EventData, locksInterface)`; `EventData` values are String/Enum only; keys prefixed `@` make the client send that element's current value; server decodes via a codec and must validate. No client scripting — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)
- Inline UI markup is sent without server validation, so community docs recommend `.ui` files for complex layouts; one community guide says `.ui` is "deprecated" pending NoesisGUI but still the only way — [hytalemodding.dev Custom UI](https://hytalemodding.dev/es-ES/docs/guides/plugin/ui) (community; single source for the deprecation wording)
- Page lifetimes: `CustomPageLifetime` `CantClose`, `CanDismiss`, `CanDismissOrCloseThroughInteraction` — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)

**Factorio**
- `LuaGuiElement` (runtime API 2.1.28): server-side mod scripts call `add{type=...}` under `player.gui.top/left/center/screen` (and relative GUIs anchored with `GuiAnchor`); types include `frame`, `flow`, `table`, `scroll-pane`, `button`, `sprite-button`, `label`, `textfield`, `slider`, `choose-elem-button`, `camera`, `minimap`, `entity-preview`, `inventory`; `style` names a style prototype; per-element `tags`; events `on_gui_click`, `on_gui_closed`, `on_gui_text_changed`… — [LuaGuiElement](https://lua-api.factorio.com/latest/classes/LuaGuiElement.html)
- Factorio mod code runs identically on every peer (lockstep): anything in `on_load` beyond three allowed tasks "will lead to desyncs, breaking both multiplayer and replays"; prototypes (data stage) are frozen before the game starts — [Data lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)

**Roblox**
- Server is "the ultimate authority"; each client receives a copy of the runtime data model and then "begins running any applicable scripts" — i.e. Roblox ships client code (LocalScripts) with the place — [Roblox client-server runtime](https://create.roblox.com/docs/projects/client-server)
- ScreenGuis in StarterGui are cloned into each player's PlayerGui on (re)spawn (`ResetOnSpawn`), and client-side UI changes do not replicate to the server — [Roblox on-screen containers](https://create.roblox.com/docs/ui/on-screen-containers.md); [DevForum](https://devforum.roblox.com/t/screenguis-with-resetonspawn-enabled-are-deleted-after-respawn/3840846) (community)

**Vintage Story**
- Code mods (C#) are downloaded to the client on join: the game prompts players to fetch a server's mods, stored per server in `ModsByServer/<server>`; mods not on the official ModDB fail to auto-download — [VS forum](https://www.vintagestory.at/forums/topic/15902-players-cant-download-mods-on-server-join/); [Adding mods (wiki)](https://wiki.vintagestory.at/Adding_mods/en). So VS GUI dialogs are client code, the opposite model to Mossholm's.

### Inferences
- Two families: (a) **form builders** (Bedrock `CustomForm`, Factorio, Luanti formspec, Hytale `UICommandBuilder`) where the server describes the tree each time it opens; (b) **pack-shipped layouts** (Hytale `.ui`, Bedrock JSON UI) that live in client assets and are referenced by id, with the server only sending deltas. Hytale combines both — static layout in the pack, dynamic values and inserts by selector — which is the closest match to Mossholm's existing "packs in RON + content hash" model.
- Inventory is always special-cased: Luanti `list[]`, Factorio `inventory` element, Minecraft fixed menu types. No platform asks mods to implement slot logic in UI markup; the slot widget points at a server-owned inventory and the engine handles click semantics.
- Recurring failure modes to design out from day one: string concatenation formats needing escaping (Luanti), no data-binding channel so mods hack title strings (Bedrock JSON UI), a closed fixed menu set (Java: plugins fake custom GUIs using chest menus — widely known practice, not verified in a source here), and a first-party UI rewrite that breaks or locks out mod UI (Bedrock Ore UI, Hytale NoesisGUI). A versioned schema with a format version field (like `formspec_version`) and additive evolution is the mitigation.
- Bedrock's 2025-2026 DDUI `CustomForm` with observables is the newest design by a large vendor and shows where the industry went: server-built tree + reactive bound values pushed to an open screen, images only from installed packs.

### Gaps
- Garry's Mod (client Lua sent by server via `AddCSLuaFile`) was not re-verified this session; it is the "send code" opposite and only useful as a contrast.
- Hytale: no official documentation of the `.ui` grammar or wire protocol; all API names come from community docs that read the (unobfuscated) server. NoesisGUI migration timing unknown.
- Factorio: no official page found stating that GUI element state is part of the deterministic game state (it follows from lockstep scripting, but is an inference).
- Vintage Story `GuiDialog` API details were not fetched (irrelevant given it is client code).
- Exact vanilla Java server validation logic for container clicks not found in a primary source.

## 2. Generic patterns: SDUI, slot/container abstraction, authority, bandwidth

### Takeaway
Server-driven UI in mobile apps (Airbnb Ghost Platform) uses a closed, client-known catalogue of typed sections, screen layouts and actions; the server only chooses and fills them. For games the same shape plus two game-specific pieces is the norm: a server-owned slot/container model where the client sends click intents carrying a state id, and per-value bindings so updates are small deltas instead of whole trees.

### Cited Findings
- Airbnb SDUI: "SDUI passes both the data and its UI representation to the client"; Ghost Platform has sections ("independent groups of related UI components", wrapped in a `SectionContainer` with a `SectionComponentType` so one section can render in several ways), screens (`ScreenContainer`: presentation such as popup/sheet, `SingleColumnLayout`/`MultiColumnLayout` per form factor) and actions (e.g. `onTitleClickAction`), over a typed GraphQL schema (Viaduct) — [InfoQ, 2021-07-15](https://www.infoq.com/news/2021/07/airbnb-server-driven-ui)
- Airbnb extended the same server-driven screen model to signup/login in 2026: server-defined screens, clients render them and return user actions — [InfoQ 2026-09](https://infoq.com/news/2026/09/airbnb-server-driven-login) (search snippet only)
- Yelp built a server-driven foundation for its mobile apps — [Yelp engineering, 2021-11](https://engineeringblog.yelp.com/2021/11/building-a-server-driven-foundation-for-mobile-app-development.html) (not read in full)
- Slot intents with optimistic concurrency: Java's click packet carries a state id and the changed slots; the server answers with container content/slot updates and a new state id — [azalea s_container_click.rs](https://azalea.matdoes.dev/src/azalea_protocol/packets/game/s_container_click.rs.html); [azalea-entity inventory.rs](https://docs.rs/azalea-entity/latest/src/azalea_entity/inventory.rs.html)
- Delta updates by selector: Hytale `sendUpdate` sends only the given `set`/`append`/`remove` commands, `rebuild()` resends the page — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)
- Bound values: Bedrock `CustomForm` observables push value changes to an open form and receive player edits — [CustomForm](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server-ui/customform)
- `locksInterface` flag on Hytale event bindings (lock the UI until the server answers) — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)
- Server must validate returned values: Hytale docs warn clients can send unexpected values — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)

### Inferences
- For Mossholm, "screen" = a pack-defined layout id (content-hashed, already on the client), "section/widget" = a closed engine catalogue (panel, row/column/grid, label, image/sprite, button, progress bar, slot grid, item icon, text field, slider, toggle, scroll, tooltip), "action" = a named event id declared in the layout. The server sends `OpenScreen { session, layout_id, bindings }`, then `ScreenDelta { session, rev, changes }`, then `CloseScreen`; the client sends `ScreenEvent { session, rev, element_id, event_id, value }` and inventory `SlotClick { container, state_id, slot, kind }` intents. This fits invariants 1-2 (intents only) and 6 (enums append-only).
- Bandwidth: sending layout once per pack (already covered by the content hash) and only typed value deltas per open screen keeps per-update traffic in the tens of bytes (a furnace progress bar = one `u16` per change, throttled to e.g. 4-10 Hz). Slot contents reuse the inventory replication path, not the UI channel.
- Optimistic client prediction of slot clicks (move the stack locally, reconcile on the server's state id) is what makes inventory feel instant at 100 ms RTT; Minecraft's state id is the reconciliation key. Non-inventory widgets can stay non-predicted (round-trip), with `locksInterface`-style pending states for buttons that must not double-fire.
- Rate limiting and bounds (invariant 2) apply per open screen: unknown session id, stale `rev`, element not in layout, event not declared on that element, value outside the widget's declared range/length -> typed error.

### Gaps
- The original Airbnb deep-dive post (Medium) returned HTTP 403; details on unknown-section fallback/versioning come only from secondary coverage, which does not describe them.
- No measured bandwidth figures for UI updates found for any game platform.

## 3. Bevy options compatible with Bevy 0.20 (released 2026-10-08; latest 0.20.1, 2026-10-28)

### Takeaway
Only bevy_ui core, bevy_ui_widgets/feathers (first-party), bevy_flair (CSS), bevy_hui (HTML-like templates), bevy_egui and a few very young crates support Bevy 0.20 today. BSN landed in 0.19 but is macro-only in 0.20 (no `.bsn` asset loader, no hot reload). The archived/old crates (cobweb_ui, sickle_ui, i-cant-believe-its-not-bsn, quill) are out. None of the third-party crates is designed for untrusted, network-delivered trees, so the robust path is a project-owned RON schema (validated in `game_content`) interpreted into plain bevy_ui entities, optionally styled with bevy_flair-like ideas.

### Cited Findings

**First party**
- Bevy 0.20 posted 2026-10-08. BSN "landed ... in our last release" (0.19); 0.20 changes syntax (`@` scene references, `--` list separators) and adds a `Ready` event; the `.bsn` file format is under "What's Next": "time to bring BSN to the file system, creating a human-readable, hot-reloadable file format". New bevy_ui: `Val::Em`/`Val::Rem` (default font size now `rem(1)`), `FixedNode`, elliptical `CornerRadius`, `InlineBox`/`InlineImage` in text. Feathers ("Bevy's opinionated editor-centric UI toolkit") gained Color Input, List View, Dropdown, Lazy Menu; headless `TabList`/`Tab` in bevy_ui_widgets; "Assets as Entities" in progress — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- Bevy 0.19 (2026-06-19): `bsn!` macro, `Template`/`FromTemplate`, patch layering; "we aren't yet shipping a first-party `.bsn` asset loader". `EditableText` gives basic text entry (cursor, selection, clipboard, IME, multiline, scrolling) but "Many important features are currently unimplemented (placeholder text, undo-redo, password masking...)". Feathers widgets ported to BSN — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- `bevy_feathers` 0.20.1 published with Bevy (2026-10-28) — crates.io API

**Third party, verified Bevy requirement (crates.io dependency data, 2026-12-22)**

| Crate | Latest | Released | Bevy req | What it is | Loads UI from files | Hot reload | Status |
|---|---|---|---|---|---|---|---|
| bevy_hui | 0.8.0 | 2026-10-11 | `bevy ^0.20` | "pseudo Html templating ui crate" | Yes, `.html` assets via AssetServer | Yes, core focus | Active (push 2026-11-30, 222 stars) |
| bevy_flair | 0.9.0 | 2026-10-14 | `bevy_app/ecs ^0.20` | CSS styling for bevy_ui | `.css` assets (style only, not tree) | Yes | Active (push 2026-11-16) |
| bevy_egui | 0.43.2 | 2026-12-11 | `bevy_app/ecs ^0.20` | egui immediate-mode integration | No (code) | n/a | Very active, 3.3 M downloads |
| bevy_immediate | 0.9.0 | 2026-10-09 | via sub-crates (not checked) | immediate-mode UI over bevy_ui | No | n/a | Active |
| bevy_pf | 0.5.5 | 2026-12-21 | `bevy ^0.20` | XAML/WPF-like, "XAML in macros or files" | Yes (XAML) | unverified | Young: 574 downloads |
| bevy_mmo_ui | 0.2.0 | 2026-12-20 | `bevy ^0.20` | atlas slicing, skins, "XML layout interpretation" | Yes (XML) | unverified | Brand new: 114 downloads |
| bevy_lunex | 0.7.0 | 2026-08-31 | `bevy_app/ecs ^0.19` | retained layout engine | No | n/a | Not yet on 0.20 |
| haalka | 0.7.1 | 2026-02-11 | `^0.18` | FRP-signals reactive UI | No | n/a | Repo pushed 2026-11-15, no 0.20 release |
| bevy_cobweb_ui | 0.22.2 | 2026-01-14 | `bevy ^0.17` | COB scene files | Yes | Yes | "No longer maintained as of 01/13/2026", archived |
| sickle_ui | 0.4.0 | 2024-10-03 | `bevy ^0.14` | widget library | — | — | Dead; GitHub repo no longer resolves via API |
| i-cant-believe-its-not-bsn | 0.3.0 | 2024-12-18 | `bevy_ecs ^0.15` | BSN stopgap | — | — | Superseded by BSN |
| bevy_quill | 0.1.7 | 2024-08-13 | `bevy ^0.14.0` | reactive UI | — | — | Dead |

Sources: crates.io API (`https://crates.io/api/v1/crates/<name>`), [bevy_hui README](https://github.com/Lommix/bevy_hui), [bevy_flair README](https://github.com/eckz/bevy_flair), [bevy_cobweb_ui README](https://github.com/UkoeHB/bevy_cobweb_ui), [bevy_pf](https://github.com/edgarhsanchez/bevy_pf), [bevy-mmo-kit](https://github.com/zhuchuanjing/bevy-mmo-kit)

- bevy_hui details: `<template>` root with `<node>`, `<button>`, `<text>`, `<image>`; `<property>` defaults and `{name}` injection; custom tags `<my_button text=".."/>`; events bound by name to Rust systems registered in `html_funcs.register(...)` (`on_press="start_game"`, system gets `In<Entity>`); conditional `hover:` styles and transitions. Known limits: manual style edits get overwritten, recursive imports buggy, child reload can break parent logic — [bevy_hui README](https://github.com/Lommix/bevy_hui)
- bevy_flair details: `Styled::new(asset_server.load("x.css"))`, `ClassList`; selectors incl. `:has()/:is()/:not()`, nesting, attribute selectors; `var()`, limited `calc()`, `transition`, `@keyframes`, `@import`, `@font-face`, `@layer`, subset of `@media`; no pseudo-elements; "does not define layout or the entity hierarchy" — [bevy_flair README](https://github.com/eckz/bevy_flair)
- bevy_cobweb_ui could parse raw COB bytes via `CobValue::try_parse`, but network loading was never documented — [bevy_cobweb_ui README](https://github.com/UkoeHB/bevy_cobweb_ui)

### Inferences
- Do not build on BSN files yet: they do not exist in 0.20, and when they arrive they will be a Rust-flavoured scene format whose templates can name arbitrary reflected components — fine for first-party content, too powerful for untrusted servers. Use BSN (`bsn!`) internally to write the engine's widget implementations; keep the mod-facing format a closed RON schema.
- bevy_hui is the closest ready-made "templates from assets + named callbacks" crate on 0.20, but its model (arbitrary Bevy style attributes, recursive includes, callbacks to registered systems) is designed for trusted local assets; its own README admits reload/import bugs. Useful as a reference for the template/property/injection design, risky as the mod format (its grammar would become Mossholm's protocol and be tied to one maintainer's Bevy upgrade cadence — note the dead-crate list above).
- bevy_flair is a good fit for the engine's own theming (and possibly a pack-level theme file) because it only styles a tree the engine spawned; a mod CSS file is lower risk than mod markup, but its selector engine still needs bounds (stylesheet size, rule count) if packs can supply CSS.
- egui is excellent for debug/admin tools but its look and immediate-mode model do not match a styled game UI; not a candidate for the moddable layer.
- Writing the interpreter on plain bevy_ui + bevy_ui_widgets (headless buttons, sliders, tabs, scroll) + `EditableText` keeps the dependency surface to first-party crates that move in lockstep with Bevy upgrades (the project's `bevy-upgrade` skill). Mossholm already validates RON packs in `game_content` (no Bevy, no I/O), which is exactly where a UI layout schema and its validation belong.
- Text input gaps in `EditableText` (no placeholder, no password masking, no undo) matter for shop/quest screens; plan for a thin wrapper.

### Gaps
- bevy_immediate sub-crate Bevy requirement not checked; bevy_pf and bevy_mmo_ui hot-reload and maturity not verified (both under 600 downloads, the latter created 2026-12-19).
- haalka main branch may already target 0.19/0.20 (pushed 2026-11-15) but no release; not verified.
- No Bevy UI crate found that explicitly targets untrusted/remote UI trees or documents resource limits.
- Dioxus-on-Bevy: no maintained crate found (`bevy_dioxus` last release 2022).

## 4. Other mod visuals as data (models, animations, particles, sounds, block entity renderers)

### Takeaway
Bedrock is the reference for "visuals without code": geometry + textures + materials selected by render controllers, animations driven by animation-controller state machines, all parameterised by Molang expressions (a small, sandboxed, float-valued expression language over entity queries). Hytale is converging on Blockbench-authored models/animations as data. A Mossholm equivalent is a pack-defined model (glTF/Blockbench), clips, and a declarative state machine whose conditions read server-replicated properties, evaluated by a tiny bounded expression evaluator — no general scripting.

### Cited Findings
- Bedrock render controllers set geometry, materials, textures and part visibility, and are the only place Molang can reference materials, textures and geometries; short names are declared in the client entity file — [MS Learn render controllers](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/animationsreference/examples/animationrendercontroller); [Bedrock Wiki render controllers](https://wiki.bedrock.dev/entities/render-controllers) (search snippets, pages not opened)
- Animation controllers hold a list of states; each state blends animations with a Molang expression and transitions are Molang expressions — [Bedrock Animations docs](https://bedrock.dev/docs/stable/Animations); [Mojang bedrock-samples Animations](https://mojang.github.io/bedrock-samples/Animations.html) (snippets)
- Molang expression values are floats; some render-controller expressions return a texture or material; Molang is used in animations, particles, render controllers and behaviour — [bedrock.dev MoLang](https://bedrock.dev/docs/1.9.0.0/1.9.0.10/MoLang); [Bedrock Wiki Molang](https://wiki.bedrock.dev/concepts/molang)
- Hytale: Blockbench plugin for models, textures and animations replaces in-house tools; content as "assets" alongside Java server plugins — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Bedrock `CustomForm.image(src, pack)` only accepts a relative path inside an installed resource pack — [CustomForm](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server-ui/customform)

### Inferences
- For block entities with visuals (furnace glow, chest lid, machine wheel): pack declares model + named clips + a state machine `{ states, transitions: when <expr over replicated props> }`; the server replicates a few typed properties per block entity (e.g. `lit: bool`, `progress: u8`), the client evaluates. This keeps ADR 0029's cost model (server sends a property change event, not frames) and invariant 10 (no code to the client).
- The expression language should be smaller than Molang: pure, no loops, no user functions, bounded AST depth/node count, integer or fixed-point where it feeds deterministic sim (client-only visuals may use floats). Validate at pack load in `game_content`.
- Particles and sounds fit the same shape: pack-defined emitter/sound-event definitions referenced by id from the state machine or from server events.

### Gaps
- Bedrock render-controller and animation-controller pages were only seen as search snippets this session (one MS Learn URL 404'd); exact JSON schemas not quoted.
- Hytale's block-entity/model state system (how a server-side plugin drives client animations) not documented in any source found.
- Vintage Story's JSON asset model (shapes, `attributes`, animations) not researched.

## 5. Security of client-side data from untrusted servers

### Takeaway
A declarative UI received from a server is an input like any packet: platforms mostly rely on "no scripting + images only from installed packs", and document escaping problems rather than resource limits. Mossholm should set explicit, validated caps (tree size, depth, text, bindings, update rate) and treat any server-sent UI as untrusted even on official servers, especially because Mossholm plans third-party servers after the X1 security gate.

### Cited Findings
- Hytale: inline UI markup "is sent to the client without server validation" (community docs) — [hytalemodding.dev Custom UI](https://hytalemodding.dev/es-ES/docs/guides/plugin/ui)
- Hytale event values are restricted to String and Enum; server must validate client values — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)
- Luanti: names/values cannot contain control characters; mods must `core.formspec_escape` player-supplied text, i.e. injection through string concatenation is a known class of bug; no documented size limits — [Luanti formspec docs](https://api.luanti.org/formspec/)
- Bedrock: images restricted to a relative path in a named installed pack; `multiButtonRow` capped at 3 buttons; GIFs "extremely slow to load" — [CustomForm](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server-ui/customform)
- Client-side scripting is where real exploits happened: Luanti 5.15.2 fixed CVE-2026-41196, a LuaJIT sandbox escape letting a malicious mod "execute arbitrary code and gain full filesystem access" (vendor says local-mod attack vector only; Mend rates it network — conflicting) — [OSV CVE-2026-41196](https://osv.dev/vulnerability/CVE-2026-41196); [GamingOnLinux 2026-04](https://www.gamingonlinux.com/2026/04/luanti-formerly-minetest-v5-15-2-brings-critical-security-updates/)
- Hytale gives client security as a reason for refusing client mods — [Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- No published Luanti advisory found where a malicious server crashes clients via formspecs (search of CVE databases) — [Luanti changelog](https://docs.luanti.org/about/changelog/)

### Inferences
- Recommended client-side caps (to be tuned and placed in `client.ron`/protocol constants per invariant 11): max nodes per screen (e.g. 512), max depth (e.g. 16), max text per label (e.g. 1 KiB, UTF-8 validated, no control chars), max total screen payload (e.g. 64 KiB), max bindings per screen, max open screens per player (1 modal + N HUD panels), max delta messages per second, max image references per screen; images, fonts and models only by id from content-hashed packs (no URLs, no raw bytes in UI messages). Rich text as a tiny tagged span list (colour, bold, item link), never HTML.
- Layout must be computed by the client with bounded cost: refuse percentages/flex settings that create pathological trees? In practice cap node count and depth and rely on Taffy; also cap scroll content size and grid cell counts (a `slot_grid` of 10 000 slots is a DoS).
- Validation happens twice: at pack load (`game_content`, also checked by the content hash) for layouts, and on every `OpenScreen`/`ScreenDelta` message for the dynamic part (decode errors -> typed error, ignore + log, disconnect on repeat), mirroring invariant 3 on the client.
- Server-side: every `ScreenEvent` validated against the open session's layout (element exists, event declared, value in declared range), rate-limited per player; inventory clicks go through the existing item transaction path (invariant 7).

### Gaps
- No platform publishes concrete numeric limits for server-sent UI trees; the numbers above are proposals, not sourced.

## 6. Recommended shape for Mossholm (synthesis)

### Takeaway
Adopt the Hytale-style split on Mossholm's existing pack pipeline: pack-shipped, RON-defined, validated layouts (closed widget catalogue, ids, named events, typed bindings) rendered by an engine-owned interpreter on plain bevy_ui; server mods only open a layout by id, push typed binding deltas, and receive validated intents. Build the engine's own inventory, hotbar, chest and furnace screens with this same system before any mod screen, so the format is proven by first-party content (as Factorio and Luanti do for vanilla GUIs).

### Cited Findings
- Hytale pairs pack `.ui` layouts with server `set`/`append`/`remove` by selector and event bindings returning `@`-referenced values — [Hytale Server Docs (unofficial)](https://hytale-docs.pages.dev/gui/pages/)
- Bedrock's newest server UI is a server-built tree with observable two-way bindings and pack-only images — [CustomForm](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server-ui/customform)
- Inventory slots are always an engine widget bound to a server inventory (`list[]` + `listring[]`) — [Luanti formspec docs](https://api.luanti.org/formspec/); Factorio `inventory` element — [LuaGuiElement](https://lua-api.factorio.com/latest/classes/LuaGuiElement.html); Java fixed window types + state-id clicks — [Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_protocol/Inventory), [azalea](https://azalea.matdoes.dev/src/azalea_protocol/packets/game/s_container_click.rs.html)
- BSN file format not in Bevy 0.20 — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/); cobweb_ui archived — [README](https://github.com/UkoeHB/bevy_cobweb_ui)

### Inferences
Proposed components (for an ADR):
1. **`game_content` (no Bevy, no I/O)**: `ui/<name>.ron` layouts in packs: `Layout { format: u16, root: Node, bindings: [BindingDecl], events: [EventDecl] }`; `Node` is a closed enum (`Panel`, `Row`, `Column`, `Grid`, `Label`, `Image`, `ItemIcon`, `SlotGrid { container: ContainerRef, rows, cols, start }`, `Button`, `Toggle`, `Slider`, `TextField`, `ProgressBar`, `Scroll`, `Tooltip`, `Include(LayoutId)` with bounded depth); styling via named theme classes from a pack theme file (bevy_flair-like semantics, or a small owned subset), sizes in rem/percent. Validation: ids unique, references resolve, caps respected. Included in the content hash, so the server knows the client has the exact layout.
2. **`game_protocol`**: `OpenScreen { screen: ScreenSessionId, layout: LayoutId, anchor: Option<BlockPos/EntityRef>, initial: Vec<BindingValue> }`, `ScreenDelta { screen, rev: u32, changes: Vec<(BindingIdx, BindingValue)> }`, `CloseScreen`; client `ScreenEvent { screen, rev, element: ElementIdx, event: EventIdx, value: Option<BoundedValue> }`, `SlotClick { container, state_id, slot, kind }`, `ScreenClosed`. All bounded, indices not strings on the wire, new variants appended (invariant 6), new channel = ADR.
3. **`game_server`**: screen sessions per player with reach/ownership checks (a chest screen closes when the player walks away), rate limits, and the mod API (`open_screen(player, layout, anchor)`, `set(binding, value)`, `on_event(...)`) exposed to the Wasm/script runtime; inventory moves through the single-transaction item path.
4. **`game_client`**: one interpreter plugin turning a `Layout` into bevy_ui entities via engine widget implementations (may use `bsn!` internally), binding updates applied to marked components, slot prediction with state-id reconciliation; hot reload of layouts in dev via the existing pack reload path.
5. **Visuals**: same principle — pack models/clips + declarative state machines over replicated block-entity properties + bounded expression evaluator; no client scripting.
6. **Phasing**: (a) schema + validation + interpreter with hotbar/inventory/chest/furnace as first users; (b) mod API for opening pack layouts; (c) server-built ad-hoc forms (Bedrock `CustomForm`-like) generated from a builder into the same `Layout` type for quick mod dialogs; (d) revisit BSN files when Bevy ships them (possible authoring front-end compiled to the same validated schema).

### Gaps
- Whether the future Wasm/script runtime choice constrains the mod-side builder API was out of scope.
- No user study or modder feedback on RON as a UI authoring format; tooling (preview window, live reload in a dev client) will decide adoption more than syntax.
