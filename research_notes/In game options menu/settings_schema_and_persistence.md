# Settings schema, generated settings UI and cheap atomic persistence (Mossholm client)

Scope: what the existing `client.ron` settings layer (`crates/game_client/src/settings/`) already knows about each setting, what is missing to generate menu rows from it, apply changes live and mark restart-required settings, and sourced practices for schema-driven settings UIs and for persisting frequent changes (slider drags) safely on Windows. Repository facts are cited as `path:line` (paths relative to `crates/game_client/src/` unless stated otherwise); external facts carry URLs. Nothing was compiled.

## Inventory: every section and field today, and whether it can apply live

### Takeaway
The layer has 3 top-level settings plus 11 sections (about 75 fields); every field has a key, a Rust type, a rule (range or `Any`) and doc lines, but no label, unit, step, page, "advanced" or "restart required" metadata. Most player-relevant fields are already read every frame through `Res<...>` and would apply live with no change; a handful are read once (plugin build, `Startup`, component insertion) and need either a small change or a "restart required" mark; two sections (`appearance`, `remote`) are not generic rows at all.

### Cited Findings

How the layer is built (repository):
- One `section!` per resource declares, from a single field list, the layer struct (every field `Option<T>`), lenient reading, `apply` onto the resource, the template lines and the start-up log — `settings/read.rs:247-325`. Its grammar per field is only `/// doc` lines then `field: Type = rule,` — `settings/read.rs:251-254`.
- A rule is `RangeInclusive<T>` (checked with `contains`, so NaN is refused, described as `Range: a to b.`) or `Any` — `settings/read.rs:20-59`.
- The `sections!` table lists the sections in file order and generates `ClientSettingsLayer`, `Sections`, reading, writing, logging and insertion (`, inserted if <cfg>` for build-specific resources) — `settings/layer.rs:42-134`.
- Top-level fields are hand-written outside the macro: `version`, `connect_addr`, `view_distance`, `content_dir` — `settings/layer.rs:50-54`, read at `settings/layer.rs:209-227`, written at `settings/layer.rs:250-284`.
- `fly` is a hand-written `Section` impl because the file holds milliseconds and the resource a `Duration` — `settings/sections.rs:237-289`.
- `ClientSettings::insert_into` inserts `ViewDistance` and every section resource, consuming the `Sourced` origins — `settings.rs:240-244`.

Top-level settings:

| Key | Type | Range / rule | Env override | Read where | Live? |
|---|---|---|---|---|---|
| `view_distance` | `u32` chunks (`ViewDistance`) | 2..=32 (`settings/view.rs:25`) | `VOXEL_VIEW_DISTANCE` (`settings.rs:67`) | sent to the server when the resource changes (`net/view_distance.rs:48`); fog every frame (`shading/fog.rs:57-62`); F3+F/N already change it live (`debug/views.rs:90`) | **live today** |
| `connect_addr` | `SocketAddr` | `Any` | `VOXEL_CONNECT_ADDR`, deprecated `VOXEL_SERVER_ADDR` (`settings.rs:58-62`) | copied into `JoinDefaults` when the app is built (`lib.rs:127`); standalone auto-join | read at build: Multiplayer screen prefill only; not a menu row candidate (the Multiplayer screen edits it) |
| `content_dir` | `PathBuf` | `Any` (empty refused from env, `settings.rs:96-106`) | `VOXEL_CONTENT_DIR` | asset server root at build (`lib.rs:136`, `lib.rs:179-183`) | **restart**; developer setting, single player ignores it (`settings/layer.rs:244-246`) |
| `client_id` | `u64` | env only, never in the file (`settings.rs:63-65`) | `VOXEL_CLIENT_ID` | connection | not a setting row |

`debug` → `DebugSettings` (`settings/sections.rs:27-47`):

| Field | Type, range | Read where | Live? |
|---|---|---|---|
| `graph_history` | usize 16..=4096 | plugin build: `FrameTimeDiagnosticsPlugin::max_history_length` (`debug.rs:197`), `debug/diagnostics.rs:56`; graph spawn (`debug/graph.rs:67`) | **restart** (doc already says "read at start-up") |
| `graph_font_size` | f32 4.0..=64.0, logical px | `Startup` system `spawn_graphs` (`debug/graph.rs:94`, `debug/graph.rs:172`) | **read once** although its doc does not say "read at start-up" (doc/behaviour mismatch); small change: a system restyling labels on `DebugSettings` change |
| `overlay_font_size` | f32 4.0..=64.0, logical px | `Startup` `spawn_panel` (`debug/overlay.rs:38`, `debug/overlay.rs:56`) | read once (doc says so); small change as above |
| `chunk_border_radius` | i32 0..=8, chunks | every frame in `draw_chunk_borders` (`debug/views.rs:105`) | live |
| `gpu_timings` | bool | plugin build, adds `RenderDiagnosticsPlugin` (`debug.rs:205-212`) | **restart** (plugins cannot be removed) |
| `visible_chunks_frames` | u32 1..=240, frames | every frame (`debug/diagnostics.rs:137`) | live |
| `edit_trace` | usize 0..=256, edits | `EditTrace::from_world`, capacity kept across sessions (`net/edit_trace.rs:73-80`) | read once; small change (rebuild `EditTrace` on change) or restart |

`free_camera` → `FreeCameraSettings` (`settings/sections.rs:49-65`): `walk_speed` f32 0.1..=1000 blocks/s, `run_speed` f32 0.1..=5000 blocks/s, `scroll_factor` f32 0..=2, `sensitivity` f32 0.01..=10 are copied into Bevy's `FreeCamera` component when the orbit camera appears (`debug/free_camera.rs:103-114`) and again each time F4 enables it (`debug/free_camera.rs:180`) — so a change applies at the next F4 toggle (small change: re-copy on `is_changed`). `min_speed_scale` 0.001..=1 and `max_speed_scale` 1..=1000 are read every frame (`debug/free_camera.rs:217-227`) — live.

`meshing` → `MeshingSettings` (`settings/sections.rs:67-101`):
- Live (resource read each frame): `upload_budget_ms` f32 0..=100 ms, `min_uploads_per_frame` usize 1..=1024, `max_uploads_per_frame` usize 1..=4096 (`UploadPacing::new` per frame, `terrain/meshing.rs:197`, `terrain/meshing/pacing.rs:87-94`); `view_bonus` f32 0..=`MAX_VIEW_BONUS` (`terrain/meshing.rs:194`) and `rerank_degrees` f32 0..=180 degrees (`terrain/meshing.rs:224`) — a new value ranks chunks only at the next re-rank (unverified detail); `arrival_budget_ms` f32 0..=100 ms, `min_arrivals_per_frame` 1..=4096, `max_unloads_per_frame` 1..=65536, `max_light_backlog` u32 1..=1,000,000 (`ArrivalPacing::new` per frame, `net/world_sync.rs:300`, `terrain/meshing/pacing.rs:122-130`); `sight_rewalk_ms` u32 0..=5000 ms (`terrain/sight.rs:171`).
- **Restart**: `mesh_slab_min_mib` u32 1..=256 MiB, `mesh_slab_max_mib` u32 8..=512 MiB, `mesh_slab_growth` f32 1.1..=4.0 — copied into the render world's `MeshAllocatorSettings` when the plugin is built (`terrain/slabs.rs:33-45`). The debug graph's upload scale is also copied at `Startup` (`debug/graph.rs:132`).
- All `meshing` fields are engine tuning, not player options.

`fly` → `FlyControls` (`settings/sections.rs:237-289`): `double_tap_window_ms` u64 100..=1000 ms, stored as a `Duration`; read every frame (`player/control.rs:283`, `player/control.rs:289`) — live.

`orbit_camera` → `OrbitCameraSettings` (`settings/sections.rs:103-130`): `mouse_sensitivity` f32 0.0001..=0.1 radians per count, `zoom_min` 0.5..=10 blocks, `zoom_max` 10..=100 blocks, `zoom_per_line` 0.1..=10 blocks, `distance_lambda` 0.1..=100 per second, `collision_margin` 0..=1 block, `collision_spread` 0..=1 block, `hide_target_distance` 0..=5 blocks, `step_smoothing_rate` 0..=20 blocks/s, `step_smoothing_max` 0..=1 block — all read every frame in `mouse_look` (`player/camera.rs:221-248`) and `follow_target` (`player/camera.rs:257-343`): live. `first_person` (bool) is read once per camera through `get_or_insert` (`player/camera.rs:275`): by design "the view a session starts in", so a change applies at the next session (label it so, not "restart").

`animation` → `AnimationSettings` (`settings/sections.rs:132-152`): `idle_max_speed` 0..=5 blocks/s, `fall_min_speed` 0..=50 blocks/s, `playback_min` 0.1..=1 (multiplier), `playback_max` 1..=4, `face_min_speed` 0..=5 blocks/s, `turn_rate` 0.1..=100 per second, `fade_ms` u64 0..=2000 ms, `jump_fade_ms` u64 0..=2000 ms — read every frame by `animate` (`character/animation.rs:216-233`): live.

`appearance` → `AppearanceSettings` (`settings/sections.rs:154-165`): `shape: String` (rule `ShapeName`), `layers: BTreeMap<String,String>` (`LayerChoices`), `colors: BTreeMap<String,u8>` (`ColorChoices`). Live: `declare_look` re-runs on `settings.is_changed()` (`character/looks.rs:267-288`) and `send_appearance` resends on change (`net/appearance.rs:27-36`). Not a generic row: needs a look picker fed by the pack's choices.

`fog` → `FogSettings` (`settings/sections.rs:167-175`): `start_fraction` f32 0..=1 (fraction), `min_end` f32 1..=1024 blocks — read every frame by `fit_fog` (`shading/fog.rs:57-75`): live.

`fall` → `FallSettings` (`settings/sections.rs:177-185`): `fall_ms` u64 100..=10,000 ms, `rest_ms` u64 0..=10,000 ms — read every frame (`terrain/fall.rs:255-262`): live.

`connection` → `ConnectionSettings` (`settings/sections.rs:187-202`): `first_retry_ms` 100..=60,000 ms and `max_retry_ms` 1,000..=600,000 ms per failure (`net/connection.rs:131-136`); `pre_game_timeout_ms` 1,000..=600,000 ms at each phase change (`net/pre_game.rs:134`); `invitation_timeout_ms` 500..=30,000 ms per request (`menu/multiplayer.rs:321-324`); `lan_world_expiry_ms` 6,000..=60,000 ms per frame (`menu/multiplayer.rs:404-411`). All effectively live (next use). Network tuning, not player options.

`remote` → `RemoteSettings` (`settings/sections.rs:204-235`, 13 fields: port, folders, telemetry and key limits, body size, timeouts): only `debug_remote` builds read it (`settings/layer.rs:132-133`); the listener's port, token file and timeouts are read once at `Startup` (`debug/remote/http.rs:47`, `debug/remote/http.rs:74-110`). Never shown in a player menu.

Not in the file at all (code values): key bindings, colours, graph scales (`settings/sections.rs:1-4`), `ShadingSettings` (no section, ADR 0044; crate AGENTS "Shading" bullet), `FlySpeed` (memory only, crate AGENTS "Fly" bullet).

### Inferences
- A first player menu has few rows that matter to a player: `view_distance`, `orbit_camera.mouse_sensitivity`, `first_person`, zoom, `fog.start_fraction`, `fly.double_tap_window_ms`, perhaps `free_camera` speeds; the rest is engine/debug tuning best put on an "Advanced"/"Developer" page or hidden. All the player rows are already live except `first_person` (next session by meaning).
- "Restart required" today: `debug.graph_history`, `debug.gpu_timings`, the three `meshing.mesh_slab_*`, `content_dir`, the `remote` listener fields. "Next use / next toggle": `free_camera` speeds, `first_person`, `edit_trace`. "Read once, cheap to make live": `graph_font_size`, `overlay_font_size`, `free_camera` speeds, `edit_trace`.
- Range pairs (`zoom_min`/`zoom_max`, `playback_min`/`playback_max`, `min/max_uploads_per_frame`) are made non-overlapping or are `max`-ed in code (crate `AGENTS.md`, "Settings" bullet), so independent sliders cannot create an invalid pair.
- Several ranges span four orders of magnitude (`mouse_sensitivity` 0.0001..=0.1, `free_camera.min_speed_scale` 0.001..=1, `max_light_backlog` 1..=1,000,000): a linear slider is unusable there; they need an exponential/log hint (Godot's `exp`, below) or a number field.

### Gaps
- Not checked whether changing `view_bonus` takes effect before the next re-rank of the ready heap (crate AGENTS describes re-ranking only on chunk change or camera turn).
- Not checked whether the F3+F/N view distance change is meant to be saved (today it is not: nothing writes `client.ron` after start-up).

## Metadata the `section!` macro would need, and how to add it without duplicating the field list

### Takeaway
Each field needs, beyond key/type/rule/doc: a display label, a unit, a step (and linear vs exponential scale), a page/category, a visibility level (player/advanced/developer), an apply mode (live / next session / restart), and, for strings, enum choices. These can be added inside the existing `section!` grammar as one optional attribute per field, generating a `const` metadata table plus typed get/set/reset accessors, so the list stays single-sourced; environment-forced values must be carried into the app as a resource because `insert_into` drops their origins today.

### Cited Findings
- ADR 0020 already requires "Every field has a documented default, a range where it applies, and a scope (`world_creation`, `restart`, `runtime`)" — `docs/adr/0020-layered-configuration.md:47`; the client `section!` grammar has no scope (`settings/read.rs:250-254`), and the ADR's client row says the client file is "Changed … in game" — `docs/adr/0020-layered-configuration.md:43`. ADR 0020's open points put hot reload out of scope (`docs/adr/0020-layered-configuration.md:108`).
- The file header still says "Read at start-up." — `settings/layer.rs:241`; the module doc says "read once at start-up, never in the tick" — `settings.rs:1-2`.
- Field docs already exist as `#[doc]` literals captured by the macro (`settings/read.rs:252`) and are turned into template comments with the rule appended (`settings/read.rs:63-73`); several docs embed the unit in prose ("in ms", "in blocks") and some carry the "(read at start-up)" mark (`settings/sections.rs:30-45`, `settings/sections.rs:88-93`).
- Only the three top-level settings have environment overrides (`settings.rs:55-70`); their origin is kept as `Sourced<T>` in `ClientSettings` (`settings.rs:79-90`) but `insert_into` inserts only the values (`settings.rs:240-244`). The file writer never writes environment values: it writes `ClientSettingsLayer`, the file's own values (`settings.rs:148-153`), and only values the file set, the others as commented defaults (`docs/adr/0020-layered-configuration.md:65`).
- Godot attaches per-property hints: `PROPERTY_HINT_RANGE` with a hint string `min,max,step` plus optional `or_greater`, `or_less`, `exp` (exponential editing), `radians_as_degrees`, `hide_control`, `suffix:px/s` (unit); `PROPERTY_HINT_ENUM` with a comma-separated list of names; `PROPERTY_HINT_FLAGS` for bitmasks — [Godot @GlobalScope](https://docs.godotengine.org/en/stable/classes/class_%40globalscope.html).
- Godot's `ProjectSettings.add_property_info` takes a dictionary with `name`, `type`, `hint`, `hint_string`; usage flags are set separately with `set_as_basic`, `set_restart_if_changed`, `set_as_internal`; `set_restart_if_changed` is "just a hint to display to the user that the editor must be restarted" and "does not delay the setting being set" — [Godot ProjectSettings (latest)](https://godot.readthedocs.io:443/en/latest/classes/class_projectsettings.html) (from search-result excerpts of that page; the full method section was not fetched).
- Unreal property metadata: `ClampMin`/`ClampMax` ("the minimum value N that may be entered"), `DisplayName` ("The name to display for this property, instead of the code-generated name"), `EditCondition` (a boolean property disabling editing), `DisplayPriority` — [Unreal metadata specifiers](https://dev.epicgames.com/documentation/en-us/unreal-engine/metadata-specifiers-in-unreal-engine). `UIMin`/`UIMax` (slider range distinct from the clamp), `Units`, and `ConfigRestartRequired=true` on config-backed editor settings appear in Epic's API pages ([UM_3](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/CoreUObject/UM_3), [UEditorExperimentalSettings](https://dev.epicgames.com/documentation/unreal-engine/API/Editor/UnrealEd/UEditorExperimentalSettings), [UEditorProjectAppearanceSettings](https://dev.epicgames.com/documentation/unreal-engine/API/Editor/UnrealEd/UEditorProjectAppearanceSettings)) — seen through search summaries only, not fetched (unverified wording).

### Inferences
Proposed metadata per field (each item mapped to a source idea):
- `label` (Unreal `DisplayName`, VS Code title from the key): required for player-visible rows; the key stays the file name.
- `unit` (Godot `suffix:`, Unreal `Units`): `ms`, `blocks`, `blocks/s`, `chunks`, `px`, `°`, `%`, `×`; display only, the file keeps raw values.
- `step` and `scale: Linear | Exponential` (Godot `min,max,step` and `exp`): integers default to step 1; floats need an explicit step or a display precision (Bevy's `SliderPrecision`, below).
- `page`/`category` and `order` (VS Code categories and `order`, Unreal `Category`/`DisplayPriority`): e.g. `Video`, `Controls`, `Camera`, `Network`, `Debug`; default order = declaration order (already the file order).
- `level: Player | Advanced | Developer` (Godot `set_as_basic`/internal, Unreal `AdvancedDisplay`): unannotated fields default to `Developer` (hidden from players), so the whole existing table is safe before any annotation.
- `apply: Live | NextSession | Restart` (ADR 0020's `runtime`/`restart` scope, Godot `set_restart_if_changed`, Unreal `ConfigRestartRequired`): drives the "takes effect after restart" badge; a test can check that every `Restart` field is really read only at build (hard to automate) and, conversely, the doc's "(read at start-up)" text should be derived from it instead of written by hand.
- `choices` for enum-like strings (Godot `PROPERTY_HINT_ENUM`, VS Code `enum` + `enumItemLabels`): today only `appearance` has name-valued fields and their choices come from the pack at run time, so they need a dynamic choice provider, not a static list.

Macro design, reflection-free (no `bevy_reflect`):
- Extend the field grammar with an optional attribute after the doc lines, e.g. `#[ui(label = "Mouse sensitivity", unit = "rad/count", step = 0.0001, scale = exp, page = Controls, level = Player, apply = Live)]` matched by `macro_rules` as `$(#[ui($($key:ident = $val:expr),* $(,)?)])?` (key-value pairs folded into a `FieldUi { ..FieldUi::DEFAULT }` struct literal so omitted keys take defaults). Doc and `ui` attributes must come in a fixed order for `macro_rules` to parse (unverified: needs a trial compile).
- Generate a `const FIELDS: &[FieldMeta]` per section (key, label, doc, unit, rule bounds as `f64`, step, kind, page, level, apply) plus `fn get(&Resource, index) -> SettingValue`, `fn set(&mut Resource, &mut Layer, index, SettingValue) -> Result<(), String>` (checked by the same `Rule::check` as the file reader, `settings/read.rs:21-46`), and `fn reset(&mut Resource, &mut Layer, defaults, index)`. `SettingValue` is a small closed enum (`Bool`, `Int(i64)`, `Float(f64)`, `Text(String)`), converted to the field type with `TryFrom`, so the UI never needs `Reflect`.
- `fly` (hand-written, ms ↔ `Duration`, `settings/sections.rs:237-289`) either gets its metadata hand-written too, or the resource stores `u64` milliseconds so it can join the macro.
- Top-level `view_distance` needs a hand-written `FieldMeta` (it is not in a section); it is the one most important row.
- Environment overrides: keep the origins after start-up, e.g. a `SettingsOrigins` resource built from the `Sourced` values before `insert_into` consumes them (`settings.rs:240-244`). A row whose origin is `Env` is shown read-only with "set by VOXEL_VIEW_DISTANCE", and the writer keeps the file's own value for it (it already writes from the layer, not the resource). Today no section field is environment-overridable, so only `view_distance` (and the non-menu `connect_addr`, `content_dir`) are concerned. F3+F/N currently changes `ViewDistance` even when the environment forced it (`debug/views.rs:90`); the menu should follow one rule for both.

### Gaps
- Whether `macro_rules` can parse doc comments and an optional `#[ui(...)]` in this order without ambiguity was not tried (no compile allowed).
- No source fetched for how VS Code shows a setting overridden at another level ("Also modified in" indicator); not cited.

## Schema-driven settings UI practices in Rust and other engines

### Takeaway
All surveyed systems separate the stored key from presentation metadata (label, range, step, unit, enum labels, category, order, restart flag) and generate standard widgets from the value type plus hints; Bevy's own inspector route depends on `Reflect`, which this project avoids, but Bevy 0.20.1's headless `bevy_ui_widgets` (Slider, Checkbox, RadioGroup, `ValueChange`) gives exactly the widgets a generated menu needs.

### Cited Findings
- bevy-inspector-egui displays values through `Reflect`; types must derive `Reflect` and be registered; optional `InspectorOptions` derive with field attributes like `#[inspector(min = 0.0, max = 1.0)]`; `ResourceInspectorPlugin::<T>` shows one resource in an egui window; Bevy 0.20 maps to bevy-inspector-egui 0.38 — [bevy-inspector-egui README](https://github.com/jakobhellermann/bevy-inspector-egui).
- VS Code `contributes.configuration`: `title` names a category (several configuration objects become a submenu in the table of contents), `order` sorts categories and settings (otherwise lexicographic), `description`/`markdownDescription`, `enum` renders a dropdown with `enumDescriptions` and `enumItemLabels`, `minimum`/`maximum` restrict numbers, `pattern`/`patternErrorMessage` for strings, `scope` (`application`, `machine`, `window`, `resource`, `language-overridable`) decides where a setting may be set, `deprecationMessage` hides a setting unless configured, `ignoreSync`, `editPresentation: multilineText` — [VS Code contribution points](https://code.visualstudio.com/api/references/contribution-points).
- Godot editor hints (range/step/exp/suffix, enum, flags) and restart hint — see previous section's sources ([Godot @GlobalScope](https://docs.godotengine.org/en/stable/classes/class_%40globalscope.html), [Godot ProjectSettings](https://godot.readthedocs.io:443/en/latest/classes/class_projectsettings.html)). Godot's `override.cfg` overrides any project setting at run time, in the same format as `project.godot` — [Godot ProjectSettings (stable)](https://docs.godotengine.org/en/stable/classes/class_projectsettings.html).
- Unreal: `ClampMin/Max`, `DisplayName`, `EditCondition`, `DisplayPriority` — [Unreal metadata specifiers](https://dev.epicgames.com/documentation/en-us/unreal-engine/metadata-specifiers-in-unreal-engine). The `UGameUserSettings` API page (ApplySettings / ConfirmVideoMode / RevertVideoMode / SaveSettings) could not be read (the fetch returned only a table of contents) — [UGameUserSettings](https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Runtime/Engine/GameFramework/UGameUserSettings).
- Bevy 0.20.1 `bevy_ui_widgets` provides headless `Slider` with components `SliderValue`, `SliderRange` (default 0..=1), `SliderStep` (default 1.0), `SliderPrecision` (rounding while dragging), `SliderDragState`, events `SetSliderValue` and `ValueChange`, plus `Checkbox` (`SetChecked`, `ToggleChecked`) and `RadioGroup`/`RadioButton` — [docs.rs bevy_ui_widgets 0.20.1](https://docs.rs/bevy_ui_widgets/latest/bevy_ui_widgets/).
- In 0.20.1's slider source: `slider_on_drag` triggers `ValueChange` with `is_final: false` on every `PointerDrag`; `slider_on_drag_end` emits one last `ValueChange` with `is_final: true`; arrow keys step by `SliderStep`, Home/End jump to the range ends, each with `is_final: true`; the slider does not write its own `SliderValue` — the app (or the provided `slider_self_update` observer) must, and `SliderValue` is immutable, updated by inserting a new one — [slider.rs source](https://docs.rs/bevy_ui_widgets/0.20.1/src/bevy_ui_widgets/slider.rs.html).
- The game's UI kit already wraps `bevy_ui_widgets::Button` with a theme and a `UiButton { name }` for tests and tools, and uses `TextInput` fields named by `UiField` — crate `AGENTS.md` "Menus" bullet; `menu/create.rs:32`, `menu/create.rs:93`.

### Inferences
- Map type + metadata to widgets: `bool` → `Checkbox`; integer or float with a `RangeInclusive` → `Slider` (`SliderRange` from the rule, `SliderStep` from `step`, `SliderPrecision` from the step's decimals) with a numeric readout and unit; `Exponential` scale → slider over `ln(value)` mapped back on change, or a number field; `Any` path/address → text field (developer level only); enum choices → `RadioGroup` or a cycling button.
- Name each generated widget `<section>.<field>` (like `UiButton { name }`) so tests, `cargo xtask menu-check` and `game/menu` can address rows the same way they address buttons.
- `is_final` is the hook for "persist on release": live-apply on every `ValueChange`, persist only when `is_final` (plus a debounce for keyboard steps, which are all final).
- Because the slider is "controlled" (app writes `SliderValue`), the resource can stay the single source of truth: a system writes `SliderValue` from the resource when it changes (also covering F3+F/N or env), so widgets never drift.

### Gaps
- Unreal's `UGameUserSettings` apply/confirm/revert flow could not be verified from Epic's site (page body not returned); only general knowledge, not cited.
- No first-party source found on how Minecraft or other voxel games time their `options.txt` writes.

## Persisting while dragging: debounce, atomic write on Windows, `.bak`, off-thread ordering

### Takeaway
The existing writer is already the right primitive (same-folder temporary file, `sync_all`, `rename`, `.bak` copy), but it is a start-up-only, synchronous, process-id-named routine: for a menu it should be fed by a single coalescing writer (latest value wins, one write in flight) that writes on slider release (`is_final`) or after a short idle debounce, never on every drag event, never on the main thread, with `.bak` made once per session rather than on every save, and the "never rewrite" guards (newer version, read-only, unreadable path) carried into the running game.

### Cited Findings
Existing writer (repository):
- `write_atomically` creates the folder, optionally `fs::copy`s the current file to `<path>.bak`, writes `<path>.<pid>.tmp`, `sync_all`s it, then `fs::rename`s it over the target; on failure the temporary file is removed best-effort — `settings/disk.rs:197-222`. The process id in the temporary name only separates two processes (`settings/disk.rs:209`): two concurrent writes from one process would share it.
- It runs only from `load` at start-up, synchronously, before the window exists — `settings/disk.rs:130-195`, module doc "Start-up only, never in the tick" `settings/disk.rs:1-3`.
- Guards: an unreadable path is never replaced (`settings/disk.rs:146-157`); a read-only file is respected with one warning (`settings/disk.rs:163-172`); a file written by a newer game is never rewritten (`settings/layer.rs:228-233`, ADR `docs/adr/0020-layered-configuration.md:64`). These flags are not kept after start-up (`LoadedClientSettings` keeps only `settings` and `report`, `settings/disk.rs:104-109`).
- The file text is generated from the layer by `write_file` (`settings/layer.rs:248-284`); a rewrite loses the player's own comments (`docs/adr/0020-layered-configuration.md:65`).
- Existing in-repo precedents for off-thread writes: the debug screenshot is encoded on `AsyncComputeTaskPool` and written as `.png.tmp` then renamed; telemetry goes to a writer thread through a bounded channel (crate `AGENTS.md`, "Agent debug channel" bullet); the device id is written under a temporary name then hard-linked (crate `AGENTS.md`, `net::invitation::device_id`).

Windows semantics (external):
- `std::fs::rename` "Renames a file or directory to a new name, replacing the original file if `to` already exists"; on Windows it uses `MoveFileExW` with a fallback to `SetFileInformationByHandle`; "On Windows 10 version 1607 and above, the behavior is the same as Unix if the filesystem supports `FileRenameInfoEx`"; it does not work across mount points; the page states nothing about atomicity — [std::fs::rename](https://doc.rust-lang.org/std/fs/fn.rename.html).
- `MoveFileExW` `MOVEFILE_REPLACE_EXISTING` replaces an existing destination file (error if it is a directory); `MOVEFILE_WRITE_THROUGH` "does not return until the file is actually moved on the disk", the flush guarantee being stated for a move done as copy+delete — [MoveFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw).
- `ReplaceFileW` replaces a file with another, optionally creating a backup of the original in the same call (`lpBackupFileName`), preserving creation time, ACLs, object id, encryption, compression and named streams; all three files must be on the same volume; `REPLACEFILE_WRITE_THROUGH` "is not supported"; on `ERROR_UNABLE_TO_REMOVE_REPLACED` both files keep their names; on `ERROR_UNABLE_TO_MOVE_REPLACEMENT` with a backup name, both keep their names, without one "the replaced file no longer exists" — [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew).
- Practice: Windows replace/rename can fail transiently with access denied when another process (antivirus, indexer) holds the file; Chromium's luci-go retries "Access denied" on replace; GN retries `ReplaceFile` on `ERROR_UNABLE_TO_REMOVE_REPLACED` for up to half a second and not on other errors; the `esl01-atomicfile` crate retries up to 5 times on Windows only with exponential backoff; an rclone report shows a rename over an open handle failing on Windows and data loss when the error was not surfaced; whether Win32 renames are truly atomic is contested in Go's issue tracker — [luci-go file.go](https://chromium.googlesource.com/infra/luci/luci-go/+/b00442272dfc/tokenserver/cmd/luci_machine_tokend/file.go), [GN ReplaceFile retry](https://gn.googlesource.com/gn/+/c97a86a72105f3328a540f5a5ab17d11989ab7dd%5E%21/), [esl01-atomicfile source](https://docs.rs/crate/esl01-atomicfile/latest/source/src/lib.rs), [rclone forum](https://forum.rclone.org/t/windows-vfscache-failed-cache-rename-over-an-open-handle-returns-errc-0-success-silently-losing-atomic-temp-rename-saves/54004), [Go issue 8914](https://golang.org/issue/8914), [MS blog: atomic writes](https://learn.microsoft.com/en-us/archive/blogs/adioltean/how-to-do-atomic-writes-in-a-file) (from search summaries; individual pages not fetched).
- Bevy 0.20.1 slider marks the end of a drag with `is_final: true` — [slider.rs source](https://docs.rs/bevy_ui_widgets/0.20.1/src/bevy_ui_widgets/slider.rs.html).

### Inferences
- **When to write**: apply to the resource on every `ValueChange`; mark the layer dirty; save when `is_final` (drag released, key step, checkbox) **and** at most once per debounce window (e.g. 500 ms of no further change; a `Time<Real>` deadline, so it also fires while paused), plus a forced flush when the options screen closes and on `AppExit`. A drag of N events then costs one write.
- **Coalescing and ordering**: one writer, at most one write in flight, and one "pending" slot holding the latest full text (`write_file(&layer)` is generated on the main thread: a few KB of strings, cheap; the disk part — create, write, `sync_all` (FlushFileBuffers), rename — goes off-thread). Spawning an independent `IoTaskPool` task per save could run two writes concurrently and reorder them (and they would share the `<pid>.tmp` name); a single task that loops "take pending, write, repeat until empty", or a dedicated thread fed by a channel that drains to the newest message, keeps order by construction. Pattern precedent: `InvitationInFlight` (one request at a time) and the telemetry writer thread.
- **Temporary name**: keep it in the same folder (same volume, required by rename and `ReplaceFile`), and unique per write within the process (pid + counter, like `device_id`'s temporary file), or rely on the single-writer rule.
- **Retry**: on Windows, retry the rename a few times with short backoff on `PermissionDenied`/sharing errors only (antivirus), then report the failure in the menu ("settings not saved: ...") — never silently.
- **`.bak` meaning**: copying `.bak` before every save would make it "one slider step ago", which defeats its purpose (recovering the player's last good file). Keep `.bak` for repairs at start-up (today's meaning, `settings/disk.rs:174-178`) and, for menu saves, make it at most once per session before the first save (the file as the game found it). `ReplaceFileW`'s backup argument would do backup+replace in one call, but needs a Windows-only FFI path (`unsafe` is forbidden in the workspace, AGENTS invariant 4, so only through a safe crate); std `rename` plus `fs::copy` is adequate here.
- **Guards at run time**: keep a `SettingsFile { path, writable, reason }` resource from start-up (newer version, read-only, unreadable path → not writable) so the menu shows "changes apply but are not saved: <reason>" instead of overwriting a newer game's file.
- **Concurrent external edits**: a player editing `client.ron` by hand while the game runs is overwritten on the next save (last writer wins); acceptable per ADR (the game owns the file), but worth one line in the header comment.

### Gaps
- No measured cost of `sync_all` + rename on this machine; whether to keep `sync_all` for every menu save (durability) or only flush on exit is a trade-off left to measurement.
- Directory fsync after rename (needed on Linux for durability) has no std equivalent that works on Windows directories; not researched further.
- The individual retry sources (luci-go, GN, esl01-atomicfile, rclone) were seen through search summaries, not read in full.

## Live apply design: one source of truth, change detection, validation, revert

### Takeaway
The resource is already the source of truth for every live field; the menu should write the resource through the generated, rule-checked setter and the layer (file state) in the same call, let systems react through `Res`/`is_changed` as they do today, and offer per-field "reset to default" (layer field back to `None`) and screen-level "revert" (snapshot taken on opening).

### Cited Findings
- Each resource's `Default` is the code default and the file only overrides it (`settings.rs:21-23`, `settings/read.rs:290-296`); plugins only `init_resource`, so the inserted value is kept (`settings.rs:237-244`).
- Systems that react to change already exist: `ViewDistance` is resent when changed (`net/view_distance.rs:48`); appearance is re-declared on `settings.is_changed()` (`character/looks.rs:276`) and resent on change (`net/appearance.rs:36`); the fog is refitted every frame but writes only when the range differs (`shading/fog.rs:55-75`).
- The writer must keep "only values the file set" and leave defaults commented so a later code default change reaches the player (`docs/adr/0020-layered-configuration.md:65`); the layer is the struct of `Option`s that encodes exactly that (`settings/read.rs:258-265`), but it is not kept after start-up (`settings.rs:154-156` builds `sections` from it and keeps only the log lines).
- Values are also clamped where used, so an out-of-range value never panics (e.g. `terrain/slabs.rs:48-56`, `debug/free_camera.rs:222-226`, `shading/fog.rs:51-52`).
- Godot's restart flag does not delay applying the value ([Godot ProjectSettings](https://godot.readthedocs.io:443/en/latest/classes/class_projectsettings.html), search excerpt).

### Inferences
- Keep the start-up `ClientSettingsLayer` as a resource (e.g. `SettingsFileState { layer, writable, origins }`). The generated setter does: check with the field's rule → write `resource.field` → write `layer.section.field = Some(value)` → mark dirty. "Reset to default" sets the layer field to `None` and the resource field to `Resource::default().field`. The file text is always `write_file(&layer)` (`settings/layer.rs:250`), so env overrides and defaults behave exactly as at start-up.
- Writing a resource through `ResMut` marks it changed for every field; systems that do expensive work on change (none found for the live fields above except appearance, which re-resolves a look) should compare values (`set_if_neq` pattern, as `debug/views.rs:90` does).
- Restart-required fields: write the layer (saved) but do not touch the running resource, or touch it and show "applies after restart"; the first is safer for values copied at build (mesh slabs), because the resource would then lie about the running state.
- Revert: snapshot the layer when the options screen opens; "Cancel" restores it and the affected resources; for a few dangerous fields (view distance at 32, later video modes) a confirm-or-revert timeout like Unreal's `ConfirmVideoMode`/`RevertVideoMode` could be considered (not verified from Epic's docs, see gaps above).
- Validation: one rule for file and UI (the same `Rule::check`), so a value the menu accepts always reads back without a warning; a round-trip test can assert that for every field at its range ends.

### Gaps
- Whether any live field's change triggers a costly rebuild (e.g. remeshing) was only checked for the fields above; `meshing` fields only change pacing.

## Testing a generated settings UI headlessly

### Takeaway
The repository already tests menus in a headless `App` (`MinimalPlugins`, `InputFocusPlugin`, state plugins, the UI theme, menus) by finding widgets by name and triggering the same events a click would; generated rows can be tested the same way by triggering `ValueChange { is_final }` on named sliders and asserting the resource, the layer and the number of writes through an injected writer.

### Cited Findings
- `menu_app` builds the headless menus with `MinimalPlugins`, `InputFocusPlugin`, `app_state::plugin`, `ui::theme::plugin`, `menu::plugin`, `lan::plugin`, registers the `ClientPhase` sub-state and `ButtonInput<KeyCode>`, and records requests through an observer — `menu/title/tests.rs:14-45`. `button` finds an entity by `UiButton` name, `press` triggers `Activate` then updates, `texts` lists every `Text` — `menu/title/tests.rs:51-77`.
- Text fields are tested with real `InputPlugin`/`InputDispatchPlugin`/`TextInputPlugin` and a `PrimaryWindow`, and texts set with a helper because `apply_text_edits` needs fonts (`console/tests.rs:286`; crate `AGENTS.md` console bullet); Enter in a field needs a real `Window` entity (`menu/create/tests.rs`, crate `AGENTS.md`).
- The settings disk side is tested in temporary folders: create then repair with a backup, syntax error keeps the original bytes in `.bak`, newer version keeps its bytes, unreadable path never replaced, read-only respected — `settings/tests.rs:435-758`; template round trips — `settings/tests.rs:69-108`, `settings/tests.rs:639-667`.
- The slider emits `ValueChange` with `source`, `value`, `is_final` (`slider_on_drag` false, `slider_on_drag_end` and keys true) — [slider.rs source](https://docs.rs/bevy_ui_widgets/0.20.1/src/bevy_ui_widgets/slider.rs.html).

### Inferences
Tests worth writing first (failure modes: twice in one frame, failing half way, interrupted, concurrent):
- Metadata completeness: every field of every section has metadata; `Player`-level fields have a label; numeric rows' slider range equals the rule's range; a step divides the range (or is documented not to).
- Row generation: opening the options screen spawns one row per visible field, named `<section>.<field>`, showing the current resource value and unit; `Developer` fields absent from the player page.
- Live apply: triggering `ValueChange { is_final: false }` on `orbit_camera.mouse_sensitivity` changes `OrbitCameraSettings` the same frame; an out-of-range value is refused (rule check) and the resource unchanged.
- Coalescing: 50 drag events then one final event → exactly one save request with the final value (writer injected as a fake sink resource, or a counter); two final events in one frame → one save.
- Debounce: keyboard steps every frame for 1 s → saves only after the idle window (drive `Time<Real>`/manual time).
- Env-forced row: with `view_distance` from the environment, the row is disabled and a save leaves the file's own value (assert on `write_file` output, no disk).
- Reset/revert: reset sets the layer to `None` and the template shows the commented default; cancel restores the snapshot.
- Guards: newer-version or read-only state → no write, notice text shown.
- Disk: the background writer under the existing temp-dir pattern writes the latest text, keeps `.bak` from the first save of the session only, and leaves no `.tmp` behind on failure.
- Exit flush: `AppExit` with a pending change writes it.
- Agent driving: extend `game/menu` (`debug/remote/menu.rs`) to set a slider by name, so `cargo xtask menu-check` can prove the real binary saves `client.ron`.

### Gaps
- Not verified whether `slider_self_update` or the slider's observers need `bevy_picking` plugins in a headless test; triggering `ValueChange` directly avoids them but does not test the drag path itself.
