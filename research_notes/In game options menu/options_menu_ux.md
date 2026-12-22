# UX and accessibility of in-game options menus (for Mossholm's v1 options screen)

Scope: structure, controls, feedback, persistence, keyboard/gamepad navigation and readability of an options menu, from shipped games (Minecraft Java/Bedrock, Sodium, Vintage Story, Factorio, Hytale) and accessibility guidelines (Game Accessibility Guidelines, Xbox Accessibility Guidelines). Researched 2026-12-22.

Source-quality legend: **[primary]** official wiki/guideline/release notes; **[secondary]** blog, third-party guide, AI-generated code wiki; **[unverified]** from memory or not confirmed by a fetched page during this research, to be checked before being cited as fact.

Note on fetch limits: wiki.factorio.com returned HTTP 502 twice and deepwiki.com returned 429; the Sodium GitHub/Modrinth changelogs that were reachable (recent pages only) do not describe the GUI itself. Gaps are listed per section.

## 1. Structure: how shipped games organise categories, tabs and pages

### Takeaway
Every game studied uses a shallow two-level structure: a small set of named categories (6 to 12) each opening one scrolling page of settings, with the most-used setting (FOV in Minecraft, essentials in Vintage Story) surfaced first and advanced or developer settings hidden behind an explicit switch (Vintage Story "show only essential settings", Vintage Story Developer mode, Factorio's CTRL+ALT "The rest"). Accessibility is its own category in Minecraft Java and Vintage Story (since 1.19.0), and both still duplicate key items (Controls link, toggle sprint, view bobbing) there.

### Cited Findings
**Minecraft Java Edition** [primary]
- Top-level Options screen sections: Online, Skin Customization, Music & Sounds, Video Settings, Controls, Language (with Font Settings), Chat Settings, Resource Packs, Accessibility Settings, Server Options, Telemetry Data, Credits & Attribution; FOV sits directly on the main Options page (30 to 110 degrees, "Normal" at 70, "Quake Pro" at 110) — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- Video Settings is split into three groups: **Display** (Exclusive Fullscreen Mode, Max Framerate default 120 fps, VSync, "Reduce FPS when: AFK or Minimized", GUI Scale "Auto or a number" also changeable with Ctrl+scroll, Fullscreen with F11, Brightness default 50, Graphics API), **Quality & Performance** (Preset Fast/Fancy/Fabulous!/Custom defaulting to Fancy, Biome Blend, Render Distance 2 to 32 chunks, Chunk Builder, Simulation Distance, Smooth Lighting, Clouds, Particles All/Decreased/Minimal, Mipmap Levels, Entity Shadows, Entity Distance 75/100/125%, Cloud Distance, Texture Filtering, Improved Fog/Transparency) and **Preferences** (Autosave Indicator, Show Vignette, Attack Indicator, Chunk Fade 0.75 s) — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- Controls page holds "Mouse Settings...", "Key Binds...", and the toggle options: Sneak, Sprint, Attack/Destroy, Use Item are "Hold" by default and can be switched to "Toggle"; Auto-Jump OFF; Sprint Window 7 ticks — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- Mouse Settings: Sensitivity 100%, Scroll Sensitivity 1.00, Discrete Scrolling, Invert Mouse X, Invert Mouse Y, Allow Cursor Changes — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- Accessibility Settings lists 25 items, including Narrator, a "Controls..." shortcut, Closed Captions, High Contrast, Menu Background Blur, Text Background Opacity, Chat Text Opacity, Line Spacing, Notification Time, View Bobbing, Distortion Effects, FOV Effects, Darkness Pulsing, Damage Tilt, Glint Speed/Strength, Hide Sky Flashes, Monochrome Logo, Panorama Scroll Speed, Hide Splash Texts, High Contrast Block Outlines — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- Some options are reachable only by editing `options.txt` in a text editor (the Snooper setting is given as an example) — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- The pause menu has a separate "World Options" (General/Multiplayer) that replaced "Open to LAN" — [minecraft.wiki Options](https://minecraft.wiki/w/Options). [unverified] The pause menu also has an "Options..." button opening the same Options screen as the title screen (common knowledge; not stated on the fetched page).

**Minecraft Bedrock** [primary, partial]
- Bedrock calls the menu "Settings"; the Options page only points to a separate article — [minecraft.wiki Options](https://minecraft.wiki/w/Options). "Most keybinds can be changed in the settings"; on controller "All of these controls, except the control sticks and menu controls, can be changed" — [minecraft.wiki Controls](https://minecraft.wiki/w/Controls)
- [unverified] Bedrock uses a left sidebar of sections (General / Accessibility / Keyboard & Mouse / Controller / Touch / Video / Audio ...) with the selected page on the right; not confirmed by a fetched page.

**Vintage Story** [primary, wiki verified for 1.19.7]
- Sections in order: Graphics, Mouse, Controls, Accessibility, Sound, Interface, Debug — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- Graphics shows only **essential** settings (Quality preset, View distance, Gamma, FOV, Full screen) unless the player unticks "show only essential settings"; the advanced block is grouped into "Graphics quality" and "Appearance/other" — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- Quality preset dropdown runs from "Pathetic" to "Absolute Maximum" — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- Accessibility tab added in 1.19.0; View Bobbing and Toggle Sprint were moved into it; it also has Camera shake strength (0-100%), Wireframe thickness (0.5x-8x), Glitch strength waviness — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings); [Vintage Story wiki Accessibility](https://wiki.vintagestory.at/index.php/Accessibility)
- Debug section only appears when Developer mode is on, and Developer mode "Requires a confirmation to activate"; several debug options are flagged "Reduce game performance" — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)

**Factorio** [primary via search snippet; page itself returned 502]
- Hidden settings: holding CTRL+ALT while clicking "Settings" in the pause menu makes a button "The rest" appear; it holds options not shown in the normal GUI (example: `main-menu-simulation-selector`); the wiki marks the list as a stub — [Factorio wiki Settings](https://wiki.factorio.com/Settings) (content via search result, page fetch failed)
- Factorio mod settings come in three scopes (startup, runtime-global/map, runtime-per-user) — [Factorio wiki Tutorial:Mod settings](https://wiki.factorio.com/Tutorial:Mod_settings) (title only seen in search; [unverified] detail from memory: startup settings require a restart, runtime settings apply live).

**Sodium (Minecraft mod)**
- Sodium's options have side-effect flags; `OptionFlag.REQUIRES_RENDERER_RELOAD` makes the renderer rebuild chunks when changed — [DeepWiki: Sodium configuration system](https://deepwiki.com/CaffeineMC/sodium/5-configuration-system) [secondary, AI-generated from source]
- Recent Sodium releases import vanilla graphics options automatically and "Source vanilla option defaults and ranges directly from vanilla options" (0.9.4, PR #3947) — [Sodium GitHub releases](https://github.com/CaffeineMC/sodium/releases) [primary]
- [unverified, from memory of the Sodium UI] Sodium's Video Settings screen uses page tabs (General / Quality / Performance / Advanced), shows a description box for the hovered option that ends with "Performance Impact: Low / Medium / High / Varies", and has **Apply / Undo / Done** buttons with pending (unapplied) changes marked. Newer Sodium versions reportedly added a config API with a sidebar listing other mods' pages. None of this was confirmed by a fetched primary page.
- The ecosystem of third-party replacements shows what players felt was missing: Reese's Sodium Options adds a **search bar**, compact layout, collapsible groups, **per-option undo and reset-to-default overlays** and Shift+scroll slider adjustment — [Reese's Sodium Options on CurseForge](https://www.curseforge.com/minecraft/mc-mods/reeses-sodium-options), [minecraft.how listing](https://minecraft.how/mod/reeses-sodium-options) [secondary]; "Sodium Options Mod" adds a vertical tab list, search bar and scrollable pages — [9minecraft](https://www.9minecraft.net/?p=328769) [secondary]; PrismPanel shows "animated option explanations with Sodium's native performance-impact information" and keeps interface state when the screen is reopened — [modpackindex PrismPanel](https://www.modpackindex.com/mod/176343/prismpanel-a-better-ui-for-sodium) [secondary]

**Hytale** (all third-party early-access guides; **unverified against official sources**, no official hytale.com post on the settings menu was found)
- Settings opened from Escape (pause) > Settings — [gamer-guides.com Hytale settings](https://gamer-guides.com/hytale/hytale-settings/)
- Tabs reported: General (contains a User Interface section with chat message limit 16 to 256, HUD hiding of the whole HUD / hotbar / compass / held item), Mouse (sensitivity default 3.5, range 0 to 10), Controls (click a binding, it waits for the new key or mouse button), Gameplay (View Bobbing Effect, Camera Shake Effect, Sprint FOV Effect toggles) — [nerdschalk UI settings](https://nerdschalk.com/how-to-change-user-interface-settings-in-hytale/), [nerdschalk mouse sensitivity](https://nerdschalk.com/how-to-change-mouse-sensitivity-in-hytale/), [gamer-guides.com](https://gamer-guides.com/hytale/hytale-settings/)
- Settings reportedly stored in `Settings.json` in the UserData folder — [gamer-guides.com](https://gamer-guides.com/hytale/hytale-settings/)

**Terraria**: not researched within the call budget (gap).

### Inferences
- A category list for Mossholm v1 consistent with these games: Video (with Display / Quality / Preferences groups like Minecraft), Controls (mouse settings + toggles + "Key binds" sub-page), Accessibility (duplicating comfort items: view bobbing, FOV effects, toggle sprint/sneak), and Advanced (every config key), with Advanced behind an explicit entry like Vintage Story's essentials switch or Factorio's "The rest", rather than mixed into Video.
- Minecraft's "some options only in options.txt" is the anti-pattern Mossholm's Advanced tab is designed to remove: every config key reachable in the UI.
- Grouping inside a page (Minecraft's three Video groups, Vintage Story's "Graphics quality" vs "Appearance/other") matters more than many tabs.

### Gaps
- Factorio's actual tab list (Graphics, Sound, Interface, Controls, Other, Mod settings) and keybinding behaviour could not be verified (wiki 502).
- Sodium's own GUI (page names, impact labels, Apply/Undo, the newer config API sidebar) not confirmed from a primary source; check the Sodium source (`OptionImpact`, `OptionFlag`) or a current screenshot before citing.
- Bedrock sidebar layout and Terraria not verified.
- No official Hytale source.

## 2. Controls: sliders, toggles, cycle buttons, reset, search, descriptions, impact and restart markers, live preview vs apply

### Takeaway
Shipped voxel games show the value with its unit in or next to the control (Minecraft "N chunks", percentages, "ON/OFF"; Vintage Story ranges with steps), use cycle buttons/dropdowns for short enums, and mark performance cost per option (Vintage Story "High FPS cost", Sodium impact labels). Players and mod authors repeatedly add what vanilla lacks: search, per-option reset/undo, descriptions. Guidance converges on "apply live where possible, confirm-or-revert with a countdown for risky display changes, warn before a restart is needed, reset per tab and globally".

### Cited Findings
- Minecraft values are shown as labels or units: "ON"/"OFF", percentages, "N chunks" — [minecraft.wiki Options](https://minecraft.wiki/w/Options). [unverified] The exact in-button format "Render Distance: 12 chunks" (label and value inside the slider) is the familiar vanilla layout but was not confirmed by the fetched page.
- Vintage Story values appear as sliders with defined ranges and steps (FOV 20-160 degrees step 1 default 70; Gamma 30-300 step 5; mouse sensitivity 0-200 default 50; GUI scale 4-16 default 8), checkboxes, or dropdowns — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- Vintage Story lists a performance impact per graphics option, e.g. "High FPS cost" for Bloom and "Very high FPS cost" for God rays — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- Vintage Story marks restart requirements in text: Optimize RAM "Must restart the game world for this setting to take effect" — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- Sodium flags options whose change has side effects (REQUIRES_RENDERER_RELOAD triggers a chunk rebuild) — [DeepWiki Sodium config](https://deepwiki.com/CaffeineMC/sodium/5-configuration-system) [secondary]. A third-party Sodium options mod changelog states that options which "previously required the video settings menu to be closed and re-opened to apply will now apply as soon as you press the apply button" — i.e. an explicit Apply step commits deferred changes — reported via [Enchanted's Sodium Options](https://modrinth.com/project/enchanteds-sodium-options) [secondary]
- Search, per-option undo, per-option reset-to-default overlays and Shift+scroll fine adjustment are the features players install mods to get — [Reese's Sodium Options](https://www.curseforge.com/minecraft/mc-mods/reeses-sodium-options) [secondary]; RSO 2.2.3 added configurable search-result limits and Shift+Enter to cycle backward through results [secondary, via search summary of RSO listings]
- Guidance (2026 blog, secondary): apply immediately or preview live where possible (volume while dragging, brightness against a reference image); put risky changes such as resolution behind a **confirm-or-revert prompt with a 15-second countdown**; warn before a change that requires a restart; offer reset-to-defaults **per tab and globally** — [Bugnet: How to design a good options menu (Holger Brandt, 2026-06-08)](https://bugnet.io/blog/how-to-design-a-good-options-menu)
- Graphics presets with at least four tiers plus individual controls; gamma adjustment; a confirmation before backing out of options without saving; see the effect of screen filters in the menu (live preview) — [Game Developer: Create better game settings options (Kevin Giguere, 2018)](https://gamedeveloper.com/design/create-better-game-settings-options-handy-checklist-) [secondary]
- "Revert" and "Reset" labels look similar enough to cause mis-clicks; a prominent Save button misleads when changes apply automatically — Blender developer discussion, summarised via search [secondary]: [developer.blender.org T64591](https://developer.blender.org/T64591)
- Toggle switches for on/off settings — [Microsoft app settings guidelines](https://msdn.microsoft.com/EN-US/library/hh770544.aspx) [primary, desktop apps not games]
- Defaults should serve the largest number of people — [Apple HIG Settings](https://developer.apple.com/design/human-interface-guidelines/settings.md) [primary, apps]; most players never open the menu, so defaults shape most of the experience — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu) [secondary]
- XAG 107: settings UIs must be operable with single, non-simultaneous key presses, **including sliders**: Minecraft is the positive example ("tap A once, then D-pad left/right adjusts the slider"; no need to hold a button while dragging) — [XAG 107 Input](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- XAG 107: activation on the **up event** (mouse release), so a mis-click can be cancelled by moving away before release; otherwise provide undo — [XAG 107](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)

### Inferences
- For a live-applied menu over the paused world (Mossholm's design), the Sodium "Apply/Undo" model and the "apply live" model can coexist: apply live for cheap settings, mark the few expensive ones (renderer rebuild: render distance, mesher options) and either debounce them until slider release or apply on release; keep confirm-or-revert only for display mode/resolution/monitor changes that can leave the player with an unusable screen.
- Every slider should show value and unit in text (not only position), with the default visible (a marker on the slider or "(default 12)" in the description) and a per-setting reset that appears only when the value differs from default (the RSO overlay pattern).
- Descriptions for every setting are cheap if they come from the config schema's doc text, which also suits an Advanced tab generated from the config file.
- Impact markers should be qualitative (Low/Medium/High, or VS-style "FPS cost") rather than numbers, unless measured.
- Search becomes worthwhile once the Advanced tab exposes every config key; mods added it to Sodium for exactly this reason.

### Gaps
- No primary data on whether players prefer cycle buttons or dropdowns; Minecraft uses cycle buttons, Vintage Story dropdowns.
- No study quantifying apply-live vs apply/cancel preference; only guidance articles.

## 3. Key binding screens

### Takeaway
The established pattern (Minecraft Java, Hytale reports, XAG example) is a categorised list of actions, click/activate an entry to enter a capture state that accepts the next key or mouse button, a visible way out of capture (Escape, announced on screen), conflict marking, per-binding reset and a global reset. XAG adds: remap every control including Esc, allow mouse buttons, update every on-screen hint after remapping, and make the capture state exit clearly prompted because the input that moved focus there is captured.

### Cited Findings
- Minecraft Java key binds are grouped by category (Movement, Gameplay, Inventory, Creative Mode, Multiplayer, Miscellaneous, Spectator, Debug); each binding has an identifier like `key.jump` — [minecraft.wiki Controls](https://minecraft.wiki/w/Controls) (the article's own grouping; matches the screen per [minecraft.wiki Options](https://minecraft.wiki/w/Options) mentioning Spectator and Debug categories)
- Conflicting keybinds are identified with tooltips (added in 23w06a); since 25w36a / 1.21.6 some bindings may share a key **without being in conflict** (they work together) — [minecraft.wiki Options](https://minecraft.wiki/w/Options); [minecraft.wiki Controls](https://minecraft.wiki/w/Controls)
- Mouse buttons are bindable; 26.3 snapshot 4: "Up to 48 mouse buttons are now supported for controls rebinding"; debug keys became rebindable in 25w41a — [minecraft.wiki Controls](https://minecraft.wiki/w/Controls)
- [unverified, from memory] Minecraft Java capture shows the key as "> key <" in yellow, conflicting keys are drawn red, each row has a "Reset" button, a bottom "Reset Keys" resets all, and Escape during capture leaves the action unbound ("Not Bound"). Not confirmed by the fetched pages.
- Hytale (reported): click a binding, "the entry will wait for new input", press the key or mouse button — [allthings.how Hytale keybinds](https://allthings.how/hytale-keyboard-controls-on-pc-every-default-keybind-and-how-to-change-them/) [secondary, unverified]
- Vintage Story: keyboard controls can be rebound to a mouse button in the Controls tab — [Vintage Story wiki (search summary)](https://wiki.vintagestory.at/index.php/Accessibility)
- XAG 112 example: a remap screen states "Press any key or mouse button to remap" and "Press [ESC] to exit remapping mode", because in capture mode the mouse no longer moves focus — "the game clearly prompts players that they must use the Esc key" — [XAG 112 UI navigation](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- XAG 107: remap **all** controls in-game, including the Esc key on PC; ideally assign an action to any input, not only swap buttons; after remapping, the new key must appear correctly in all hints, tips and tutorials — [XAG 107](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- XAG 107: remappable **actions** rather than chords (if an action needs A+B, allow mapping it to one key); avoid requiring simultaneous presses — [XAG 107](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- XAG 112 / Grounded example: keyboard players can remap mouse-only actions (mouse clicks, look left/right) onto keys — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- GAG (Motor, Basic): "Allow controls to be remapped / reconfigured" — [Game Accessibility Guidelines full list](https://gameaccessibilityguidelines.com/full-list/)
- Checklist: "Can new players easily rebind buttons?", "Can you easily reset keybinding?", sequential rebinding for unusual layouts — [Game Developer checklist](https://gamedeveloper.com/design/create-better-game-settings-options-handy-checklist-) [secondary]

### Inferences
- Escape in capture: two conventions exist (Minecraft: Escape unbinds [unverified]; XAG example: Escape exits/cancels). A clearer v1 is Escape = cancel (keep old binding) with a separate explicit "Unbind" action (e.g. Backspace/Delete or a row button), stated in an on-screen prompt during capture. Note that Escape must itself stay rebindable per XAG 107, so the "cancel capture" key should be fixed/documented independently of the gameplay "pause" binding.
- Conflicts should be shown on both rows (colour plus a non-colour cue such as an icon or text, per GAG "no essential information by colour alone"), with a tooltip naming the other action; allow intentional sharing for actions in non-overlapping contexts (Minecraft 1.21.6 lesson), i.e. conflicts are context-aware.
- Mouse buttons (including side buttons) and the scroll wheel should be bindable from v1; modifiers (Ctrl/Shift/Alt + key) are not confirmed in Minecraft vanilla and can be deferred.

### Gaps
- Exact Minecraft Java capture/reset/unbind behaviour not confirmed from a fetched page.
- Factorio keybinding behaviour (modifiers, alternative bindings) not fetched (502).

## 4. Accessibility: GAG and XAG items relevant to an options menu, and a v1 minimum

### Takeaway
The "Basic" tier of the Game Accessibility Guidelines that touches settings is small and cheap: settings saved/remembered, controls remappable, control sensitivity adjustable, the whole UI usable with the gameplay input method, readable default font size, high contrast text/UI, no information by colour alone, sensible default FOV. Intermediate adds FOV adjustment, hold-to-toggle alternatives, turning off background movement/camera effects, UI resizing, contrast options. XAG gives hard numbers: PC text at least 18 px body height at 1080p (36 px at 4K), scalable to 200%, sensitivity adjustable by at least +/-50% of default.

### Cited Findings
**Game Accessibility Guidelines** — [full list](https://gameaccessibilityguidelines.com/full-list/) [primary]
- General, Basic: "Ensure that all settings are saved/remembered"; General, Advanced: "Allow settings to be saved to different profiles, at either game or platform level"
- Motor, Basic: "Allow controls to be remapped / reconfigured"; "Include an option to adjust the sensitivity of controls"; "Ensure that all areas of the user interface can be accessed using the same input method as the gameplay"
- Motor, Intermediate: "Avoid / provide alternatives to requiring buttons to be held down"; "Allow interfaces to be resized"; "Allow interfaces to be rearranged"
- Vision, Basic: "Use an easily readable default font size"; "Provide high contrast between text/UI and background"; "Ensure no essential information is conveyed by a fixed colour alone"; "If the game uses field of view (3D engine only), set an appropriate default for the expected viewing environment"
- Vision, Intermediate: "allow a means for [FOV] to be adjusted"; "Provide an option to adjust contrast"; "Provide an option to turn off / hide background movement"; "Avoid (or provide option to disable) any difference between controller movement and camera movement"; "Allow interfaces to be resized"
- Vision, Advanced: "Allow the font size to be adjusted"
- Cognitive, Basic: "Allow the game to be started without the need to navigate through multiple levels of menus"; Cognitive, Intermediate: "Provide a choice of text colour, low/high contrast choice as a minimum"; Cognitive, Advanced: "Avoid any sudden unexpected movement or events"
- Hearing (for later): subtitles for important speech (Basic), clear presentation (Basic), customisable presentation (Intermediate), subtitles on before any sound plays (Intermediate)

**Xbox Accessibility Guidelines** [primary; learn.microsoft.com pages are archived, current at docs.xbox.com]
- XAG 101 text size minimum default (body height = ascender + x-height + descender): **PC/VR 18 px at 1080p, 36 px at 4K**; console 26 px at 1080p — [XAG 101 Text display](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/101)
- XAG 101: text resizable **up to 200%** without loss of content or function; headers stay distinguishable when scaled; no two-direction scrolling (one direction is OK); scaling below the minimum is allowed at the player's choice; icons/glyphs (key icons) scale with text and their inner text also meets the minimum — [XAG 101](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/101)
- XAG 101: at least one sans-serif option; a non-stylised font option if a stylised font is used; full character sets for supported languages; for blocks of more than two lines: line width <= 80 characters, line spacing >= 1.5, paragraph spacing >= 2x line spacing, letter spacing >= 0.12 x font size, word spacing >= 0.16 x font size; sentence case available instead of all caps for lines of text (one or two word labels exempt); text left/right aligned per language, not centred or justified — [XAG 101](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/101)
- XAG 101: adjustable text settings must carry over to pop-ups, error dialogs and notifications; outline/background behind world text for legibility — [XAG 101](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/101)
- XAG 107: sensitivity of each analog control (including mouse) adjustable individually at game level, **at least 50% up and down from the default**; toggles/"auto" holds for long holds (Minecraft auto-jump cited); The Long Dark "accessible interactions" converts press-and-hold into press — [XAG 107 Input](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- XAG 107: for keyboard games, everything needed to start, adjust settings, play and exit must be possible with keyboard alone — [XAG 107](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- XAG 112: pathways to accessibility settings must be accessible from first launch, e.g. an accessibility prompt as the first screen (Minecraft Dungeons example) or meeting all XAGs by default — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- Shipped examples: Minecraft Java Accessibility has View Bobbing, Distortion Effects %, FOV Effects %, Damage Tilt %, Darkness Pulsing %, Hide Sky Flashes, High Contrast, Text Background Opacity — [minecraft.wiki Options](https://minecraft.wiki/w/Options); Vintage Story Accessibility has Toggle sprint, View bobbing, Camera shake strength 0-100% — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings); Hytale reportedly has View Bobbing, Camera Shake, Sprint FOV Effect toggles [unverified] — [gamer-guides.com](https://gamer-guides.com/hytale/hytale-settings/)
- Separate X and Y mouse sensitivity is common; separate inverts per context — [Game Developer checklist](https://gamedeveloper.com/design/create-better-game-settings-options-handy-checklist-) [secondary]

### Inferences (a v1 minimum for Mossholm, mapped to the sources)
- Required by Basic-tier GAG/XAG and cheap: settings persisted; full key remapping (including mouse buttons); mouse sensitivity with at least 0.5x to 1.5x of default (wider is better, e.g. Minecraft 0-200%), invert Y (and X); menus fully operable by keyboard alone; readable default text (>= 18 px body height at 1080p) with good contrast; no colour-only cues (conflicts, impact markers, modified-value dots need a shape/text cue too); sensible default FOV plus an FOV slider.
- Intermediate items worth v1 because a voxel first-person game triggers motion sickness: view bobbing toggle, FOV effects (sprint FOV change) scale, camera shake scale, toggle-vs-hold for sprint and sneak, UI scale (Minecraft GUI Scale, Vintage Story 4-16).
- Later: text-size separate from UI scale, contrast/high-contrast theme, colour-blind options, narration, subtitles/captions, settings profiles.
- UI scale changes must reflow the options screen itself without two-direction scrolling (XAG 101/112).

### Gaps
- XAG 102 (contrast ratio numbers, e.g. 4.5:1) and XAG 117/118 (photosensitivity, visual distractions) not fetched within budget; the WCAG-derived 4.5:1 text contrast figure is commonly cited but not verified here.
- No GAG wording found on "present settings at start" beyond XAG 112's first-launch prompt.

## 5. Navigation: keyboard-only and gamepad, focus, Escape/back, long lists

### Takeaway
XAG 112 gives the concrete rules: fully navigable by keyboard and controller digital input alone, logical focus order following the visual layout, wrap-around in linear lists (not in grids), consistent prompts and positions for select/back across screens, a persistent way back, focus movable away with the same input that brought it, and focus order updated when UI scale changes layout. Back should go up exactly one level.

### Cited Findings
- "The UI is fully navigable by keyboard and controller *digital* input alone"; Grounded example: menus navigable with Tab or arrow keys and activated with Space, including Quit, for players who cannot reach a mouse or Esc — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- Focus order logical and consistent, aligned with the meaning of the UI or else with the visual flow; Forza Horizon 4 example (down from "Settings" lands on the tile visually below) — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- Linear menus (only up/down or only left/right) wrap from last to first and vice versa; multi-directional grids do not loop; an option to disable looping is encouraged — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- Consistent interaction mapping across screens (Sea of Thieves: A select, B back, LT/RT pages, LB/RB tabs) and prompts in the same place on every screen — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- Persistent way back to the previous screen/main menu on every submenu — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- If layout changes with UI scaling or resolution, navigation order updates to match; text/UI scaling must not require scrolling in two directions — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112)
- Complex multi-page content needs more than one way to find things (Minecraft creative search tab cited) — [XAG 112](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112) (supports a search field for a large Advanced tab)
- Sliders adjustable by single presses (no hold-to-drag) — [XAG 107](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- "Does the back button only go back one menu option?"; display the menu controls; support both thumbstick and d-pad; mouse support in menus — [Game Developer checklist](https://gamedeveloper.com/design/create-better-game-settings-options-handy-checklist-) [secondary]
- GAG Motor Basic: all UI accessible with the same input method as gameplay — [GAG full list](https://gameaccessibilityguidelines.com/full-list/)

### Inferences
- Focus visibility: XAG 112 implies but the fetched text does not state a numeric focus-indicator rule; a clearly visible focus ring/highlight distinct from hover and from the "modified" marker is needed since mouse hover and keyboard focus can differ.
- Escape: one press = leave capture/close dropdown/close current sub-page (one level), never "discard everything" without prompt; Tab/arrow navigation should scroll the long page to keep the focused row visible.
- Tabs switchable by keys (e.g. Q/E or Ctrl+Tab on keyboard, LB/RB on gamepad) consistently across all option pages.

### Gaps
- No primary numeric guidance on focus indicator thickness/contrast was fetched (WCAG 2.2 "Focus Appearance" would be the reference; not researched here).

## 6. Pitfalls players complain about

### Takeaway
Recurring complaints and guidance-derived pitfalls: settings not persisted or reset by updates, settings reachable only from the title screen or only by editing a file, restart needed without warning, no way back to defaults, unclear values, risky display changes with no revert, Save/Revert/Reset confusion, options buried without search.

### Cited Findings
- Settings lost: GAG Basic "Ensure that all settings are saved/remembered" — [GAG full list](https://gameaccessibilityguidelines.com/full-list/); store settings separately from save files, keep them across updates and migrate when options change; store display options per device — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu) [secondary]
- Settings only changeable outside play: "Can you modify settings while playing the game?" — [Game Developer checklist](https://gamedeveloper.com/design/create-better-game-settings-options-handy-checklist-); options reachable from both main and pause menu so players need not quit — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu) [secondary]
- File-only settings: some Minecraft options can only be changed by editing options.txt — [minecraft.wiki Options](https://minecraft.wiki/w/Options)
- Restart surprises: warn before a change that needs a restart — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu); Vintage Story states restart needs in the option text — [Vintage Story wiki Settings](https://wiki.vintagestory.at/Settings)
- No undo/defaults: reset per tab and globally — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu); players install Reese's Sodium Options partly for per-option undo/reset overlays — [CurseForge RSO](https://www.curseforge.com/minecraft/mc-mods/reeses-sodium-options) [secondary]
- Unusable screen after a display change: confirm-or-revert with 15 s countdown — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu) [secondary]
- Losing changes by backing out: confirmation before leaving options without saving (only relevant to apply/cancel models) — [Game Developer checklist](https://gamedeveloper.com/design/create-better-game-settings-options-handy-checklist-) [secondary]
- Label confusion Revert vs Reset; misleading Save button when changes apply automatically — [Blender T64591](https://developer.blender.org/T64591) [secondary, via search summary]
- Too-thin audio/graphics options: a single master volume slider is the minimum players criticise — [Bugnet](https://bugnet.io/blog/how-to-design-a-good-options-menu) [secondary]
- PC Gamer's long-running "features PC gamers want" open letter (FOV slider, rebinding, etc.) exists as a reference — [PC Gamer open letter](https://www.pcgamer.com/the-features-pc-gamers-wantan-open-letter-to-developers-and-gamers/3) [secondary; not fetched, content unverified]
- Third-party UI mods for Sodium break when they target an old internal option API and can crash the Video Settings screen — reported via search summary of [craftmc.net crash fix](https://www.craftmc.net/minecraft-crash-fix/sodium-video-settings-crash) [secondary] (lesson: if mods can add option pages, give them a stable declared schema, not internal classes)
- Game UX research has limited formal best-practice literature compared with other digital media — [Drexel thesis abstract](https://researchdiscovery.drexel.edu/esploro/outputs/graduate/991020340714604721) [secondary]

### Inferences
- With Mossholm's live-apply model, the main pitfalls to design against are: (1) a slider drag triggering dozens of expensive renderer rebuilds (debounce/apply on release for flagged settings), (2) a display change leaving the player stuck (countdown revert), (3) the file and UI disagreeing (the UI must write the same config file the game reads, and a value edited in the file while the game runs should either be picked up or the UI should not overwrite it silently), (4) a corrupt or out-of-range value in the file (show and reset, never crash), (5) no visible default.
- The "modified from default" marker plus per-setting reset also serves as the "what did I change?" answer players otherwise lack.

### Gaps
- No primary corpus of player complaints (forum/Steam review mining) was gathered within the budget; complaints above come from guidance articles and mod motivations.
