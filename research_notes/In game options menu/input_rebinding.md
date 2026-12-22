# Input action layers and key rebinding for a Bevy 0.20 game

Research date: 2026-12-22. All crates.io versions, dates and dependency requirements below were read from the crates.io API (`/api/v1/crates/<name>/versions` and `/api/v1/crates/<name>/<version>/dependencies`) on that date, and from the published `.crate` sources of `bevy_enhanced_input` 0.27.2, `leafwing-input-manager` 0.22.0, `bevy_winit` 0.20.1 and `bevy_input` 0.20.1. Nothing was compiled.

Project context checked read-only: the client already uses lightyear 0.31 with the `input_native` feature (`crates/game_net/Cargo.toml`) and its own `MoveInput` bitflags written by `write_move_input` in `crates/game_client/src/player/control.rs` (WASD, Space, ShiftLeft, ControlLeft as hard-coded `KeyCode`s; digits 1-9, Q/E for the block bar; mouse Left/Right for break/place). `crates/game_client/src/settings.rs` says "Key bindings, colours and graph scales stay code values". `debug/chord.rs` removes keys held under F3 from `ButtonInput<KeyCode>` in `PreUpdate`; `console.rs` already matches both `key_code` and `logical_key` (for "/" and Enter/Tab/arrows).

## 1. leafwing-input-manager (LIM): version, Bevy 0.20 support, model, maintenance

### Takeaway
LIM 0.22.0 (2026-10-15) supports Bevy 0.20 (`bevy ^0.20.0`). Its model is a typed action enum plus a serde-serializable `InputMap` component; it binds physical `KeyCode`s only, has chords and a two-variant clash strategy, handles `FixedUpdate`, and ships no rebinding-menu example.

### Cited Findings
- Versions and dates: 0.22.0 on 2026-10-15, 0.21.0 on 2026-06-22, 0.20.0 on 2026-01-07, 0.19.0 on 2025-11-02. — [crates.io versions API](https://crates.io/api/v1/crates/leafwing-input-manager/versions)
- Bevy requirement per version: 0.22.0 needs `bevy ^0.20.0`; 0.21.0 `^0.19`; 0.20.0 `^0.18.0-rc.2`; 0.19.0 `^0.17.0`. Other normal deps of 0.22.0: `leafwing_input_manager_macros ^0.17`, `serde ^1.0`, `serde_flexitos ^0.2`, optional `winit ^0.30`. — [crates.io dependencies 0.22.0](https://crates.io/api/v1/crates/leafwing-input-manager/0.22.0/dependencies)
- Feature flags of 0.22.0: `default = [asset, mouse, keyboard, gamepad, picking]`, where `gamepad = bevy/bevy_gilrs`, `picking = bevy/bevy_picking`, `asset = bevy/bevy_asset`; plus `timing` and `docs`. — `Cargo.toml` of the published crate ([crates.io](https://crates.io/crates/leafwing-input-manager/0.22.0))
- Model: `Actionlike` derive on an action enum; `InputMap<A>` component mapping inputs to actions (many to many); `ActionState<A>` component read by systems; one `InputManagerPlugin<A>` per action type; `ButtonlikeChord` for button combinations; virtual D-pads; `ActionDiff` "space-conscious" representation for networking; input mocking for tests; gamepads assigned manually with `InputMap::set_gamepad`. — [docs.rs leafwing_input_manager 0.22.0](https://docs.rs/leafwing-input-manager/0.22.0/leafwing_input_manager/)
- `InputMap` derives `Serialize, Deserialize` (and `Reflect`); inputs are trait objects deserialized through a `serde_flexitos` type-tag registry (`src/typetag.rs`, `src/input_map.rs` line 103 in 0.22.0). Recent fixes concern that registry: "Register gamepad inputs missing from the deserialization registry (#753)" (2026-10-26) and "Release the input registry lock before deserializing nested inputs (#755)" (2026-10-29). — [GitHub commits](https://github.com/leafwing-studios/leafwing-input-manager/commits/main)
- `ClashStrategy` (a `Resource`, `#[non_exhaustive]`) has two variants: `PressAll` and `PrioritizeLongest` (the default: "Only press the action that corresponds to the longest chord"). — `src/clashing_inputs.rs` in 0.22.0 ([docs.rs](https://docs.rs/leafwing-input-manager/0.22.0/leafwing_input_manager/clashing_inputs/index.html))
- Keyboard inputs: `impl Buttonlike for KeyCode` ("a simple physical button"); `ModifierKey` enum with `Alt`, `Control`, `Shift`, `Super` (either side). No binding type for the logical `Key` was found in `src/user_input/keyboard.rs`. — [docs.rs user_input::keyboard](https://docs.rs/leafwing-input-manager/0.22.0/leafwing_input_manager/user_input/keyboard/index.html)
- FixedUpdate: `ActionData` keeps a separate `fixed_update_state` and swaps it in while `FixedUpdate` runs; there is a `tests/fixed_update.rs` integration test. — `src/action_state/action_data.rs` in 0.22.0 ([source on docs.rs](https://docs.rs/crate/leafwing-input-manager/0.22.0/source/src/action_state/action_data.rs))
- Examples in the repository: `arpg_indirection`, `axis_inputs`, `clash_handling`, `default_controls`, `input_processing`, `minimal`, `mouse_motion`, `mouse_wheel`, `multiplayer`, `press_duration`, `register_gamepads`, `send_actions_over_network`, `single_player`, `triggers`, `twin_stick_controller`, `virtual_dpad`; none is a rebinding menu. — [GitHub examples folder](https://github.com/leafwing-studios/leafwing-input-manager/tree/main/examples)
- Maintenance signals (2026-12-22): 977 stars, 41 open issues, last commit 2026-11-26 ("Don't miss inputs that are pressed and released within a single frame (#758)"), 2026-11-10 ("Properly handle mouse scroll units (#757)"); 745,821 total downloads, 195,239 recent. — [GitHub API repo](https://api.github.com/repos/leafwing-studios/leafwing-input-manager); [crates.io](https://crates.io/crates/leafwing-input-manager)

### Inferences
- The `#758` fix (inputs pressed and released within one frame were missed until 2026-11-26) is exactly the class of bug the project solves today with `JumpLatch`; 0.22.0 as published on crates.io predates that fix (no 0.22.1 found on 2026-12-22).
- `InputMap` serialization goes through type tags of trait objects, so its RON shape is library-defined and can change between LIM versions; storing it directly in `client.ron` would tie the settings file format to LIM's internal tags. A game-owned binding enum serialized by the game is more stable.
- `ClashStrategy::PrioritizeLongest` resolves conflicts at runtime (Ctrl+C over C), which is different from the settings-menu notion of a conflict (two actions on the same key), which LIM does not detect for the user.

### Gaps
- The exact RON/serde output shape of an `InputMap<A>` in 0.22.0 was not checked (no compile, no doc example found).
- Whether LIM is still officially "maintained" by Leafwing Studios vs. community-maintained was not stated in the README excerpt read; only commit activity was verified.

## 2. bevy_enhanced_input (BEI): version, Bevy 0.20 support, model, rebinding

### Takeaway
BEI 0.27.2 (2026-10-26) supports Bevy 0.20 (`bevy ^0.20`). Its model is Unreal-style: context components, action entities, binding entities, modifiers and conditions, with input consumption ordered by modifier count. Its `Binding` enum is physical `KeyCode` + `ModKeys`, mouse button, mouse wheel, gamepad, `AnyKey`, `Custom` and `None`; serde is behind an optional `serialize` feature; the repository has a `keybinding_menu` example with conflict detection.

### Cited Findings
- Versions and dates: 0.27.2 on 2026-10-26, 0.27.1 on 2026-10-25, 0.27.0 on 2026-10-14, 0.26.0 on 2026-06-19 (rc.1 on 2026-05-15), 0.24.0 on 2026-02-19, 0.22.0 and 0.21.0 on 2026-01-13 (0.21.0-rc.1 on 2025-12-17), 0.19.0 on 2025-10-02. — [crates.io versions API](https://crates.io/api/v1/crates/bevy_enhanced_input/versions)
- Bevy requirement: 0.27.2 needs `bevy ^0.20`; 0.26.0 `^0.19.0`; 0.24.0, 0.23.2 and 0.22.0 `^0.18.0`. Normal deps of 0.27.2: `bevy`, `bevy_enhanced_input_macros ^0.27.0`, optional `serde ^1.0` (0.22.0 also listed `bitflags`, `log`, `smallvec`, `variadics_please`). — [crates.io dependencies 0.27.2](https://crates.io/api/v1/crates/bevy_enhanced_input/0.27.2/dependencies)
- Features of 0.27.2: `default = [reflect, state]`; `serialize = [bevy/serialize, dep:serde]`; `state = [bevy/bevy_state]`. — `Cargo.toml` of the published crate ([crates.io](https://crates.io/crates/bevy_enhanced_input/0.27.2))
- Model: "observer-based input manager for Bevy, inspired by Unreal Engine Enhanced Input"; actions are types implementing `InputAction` (output `bool`, `f32`, `Vec2`, `Vec3`), stored as entities with `Action<A>` linked by `ActionOf<C>` to a context; bindings are entities with `Binding` linked by `BindingOf`; contexts are components registered with `add_input_context::<C>()` (default schedule `PreUpdate`), toggled by `ContextActivity`, ordered by `ContextPriority`; events `Start<A>`, `Fire<A>`, `Complete<A>`, `Cancel<A>`; pull-style `Action<A>`, `ActionValue`, `TriggerState`, `ActionEvents`, `ActionTime`; `action::mock` module mentions use "as part of replicated network state"; `ActionSources` can stop actions firing during UI interaction; the `actions!`/`bindings!` macros are deprecated in favour of BSN. — [docs.rs bevy_enhanced_input 0.27.2](https://docs.rs/bevy_enhanced_input/0.27.2/bevy_enhanced_input/)
- `Binding` variants (0.27.2 `src/binding.rs`): `Keyboard { key: KeyCode, mod_keys: ModKeys }`, `MouseButton { button, mod_keys }`, `MouseMotion { mod_keys }`, `MouseWheel { mod_keys }` (vertical scroll is the Y axis; use `SwizzleAxis::YXZ` for an `f32` action), `GamepadButton`, `GamepadAxis`, `AnyKey`, `Custom(CustomInput)`, `None` ("Useful for expressing empty bindings in presets"). `ModKeys` is a bitflags type with its own serde impl. — [docs.rs Binding](https://docs.rs/bevy_enhanced_input/0.27.2/bevy_enhanced_input/binding/enum.Binding.html)
- Conditions shipped (files in `src/condition/`): `block_by`, `chord`, `combo`, `cooldown` (deprecated in 0.27.1, commit "Deprecate `Cooldown`"), `down` (default), `flick`, `hold`, `hold_and_release`, `press`, `pulse`, `release`, `tap`, `toggle`. Modifiers (`src/modifier/`): `accumulate_by`, `clamp`, `dead_zone`, `delta_scale`, `exponential_curve`, `linear_step`, `negate`, `scale`, `smooth_nudge`, `swizzle_axis`. Presets (`src/preset/`): `axial`, `bidirectional`, `cardinal`, `ordinal`, `spatial`. — [docs.rs condition module](https://docs.rs/bevy_enhanced_input/0.27.2/bevy_enhanced_input/condition/index.html)
- `ActionSettings` fields: `accumulation`; `require_reset` ("new instances won't react to currently held inputs until they are released", for context switching on the same key); `consume_input`: "Actions are ordered by the maximum number of `ModKeys` in their bindings. For example, an action with a `Ctrl + C` binding is evaluated before one with just a `C` binding"; consuming "does **not** affect the underlying Bevy input". — `src/action.rs` in 0.27.2 ([docs.rs ActionSettings](https://docs.rs/bevy_enhanced_input/0.27.2/bevy_enhanced_input/action/struct.ActionSettings.html))
- Schedules: `add_input_context_to::<S, C>()` lets a context run in another schedule; the doc says that if game logic runs in `FixedMain`, the schedule can be `FixedPreUpdate` so that `Start`/`Complete` fire once per schedule run. Time-based conditions use `ContextTime` (`auto` = schedule's `Time`, or `real`). — `src/context.rs`, `src/context/time.rs` in 0.27.2 ([docs.rs](https://docs.rs/bevy_enhanced_input/0.27.2/bevy_enhanced_input/context/index.html))
- Rebinding example `examples/keybinding_menu.rs` (master branch): settings stored in an `InputSettings` resource with one fixed-size array of `Binding` per action (`BINDINGS_COUNT` columns, defaults such as W + ArrowUp + `Binding::None`); persisted through Bevy's settings framework (`SettingsGroup` derive, `SaveSettingsSync`); capture reads `KeyboardInput.key_code` (physical) and `MouseButtonInput` messages; on capture it searches the other buttons for an equal binding and, if found, opens a conflict dialog offering "replace" (the other binding becomes `Binding::None`) or cancel; a delete button clears a binding; a reset-all clears or restores defaults; its doc comment says "Most games assign bindings for different input sources (keyboard + mouse, gamepads, etc.) separately or even only allow rebinding for keyboard and mouse" and that assigning half of a stick axis needs a custom binding enum, "mostly used in emulators rather than games". — [keybinding_menu.rs on GitHub](https://github.com/simgine/bevy_enhanced_input/blob/master/examples/keybinding_menu.rs)
- Maintenance signals (2026-12-22): repository moved to `simgine/bevy_enhanced_input`; 347 stars, 10 open issues, last push 2026-12-01 (dependabot), last code commits 2026-10-25/26; 304,619 total downloads, 137,927 recent. — [GitHub API repo](https://api.github.com/repos/simgine/bevy_enhanced_input); [crates.io](https://crates.io/crates/bevy_enhanced_input)

### Inferences
- BEI's `Binding` enum is close to what a rebinding menu needs (key + modifiers, mouse button + modifiers, wheel, `None`, `AnyKey` for capture), and its example already shows conflict detection as "equal binding elsewhere -> ask to replace".
- BEI's double tap (the project's Space double-tap fly toggle) is not a dedicated condition; `combo` or `tap` might express it, but this was not verified.
- BEI's per-frame `Start/Fire/Complete` model and observer style differ from the project's pattern (sample in `FixedPreUpdate`, latch taps between ticks, write into `MoveActionState`); using `add_input_context_to::<FixedPreUpdate, _>` would be required to keep tick alignment.

### Gaps
- Whether the `keybinding_menu` example on `master` matches 0.27.2 exactly (the crate package does not include examples) was not checked.
- Exact serialized (RON) shape of `Binding` with the `serialize` feature was not checked.

## 3. Other crates and Bevy itself

### Takeaway
No other maintained action crate supports Bevy 0.20: schminput stops at Bevy 0.18; `bevy_input_mapper` is a 2023 0.0.3; `bevy_input_actionmap` is not on crates.io. Bevy 0.20 has no built-in action/binding layer, but it does expose `ButtonInput<Key>` (logical keys) and an official `bevy_settings` crate (TOML).

### Cited Findings
- schminput 0.5.0 (2026-02-14) requires `bevy ^0.18` (optional `bevy_mod_openxr ^0.5`, `bevy_mod_xr ^0.5`); no 0.20 release. — [crates.io dependencies schminput 0.5.0](https://crates.io/api/v1/crates/schminput/0.5.0/dependencies)
- `bevy_input_mapper` / `bevy-input-mapper`: max version 0.0.3, updated 2023-09-29. `bevy_input_actionmap`: not found on crates.io. — [crates.io bevy_input_mapper](https://crates.io/crates/bevy_input_mapper)
- Bevy 0.20 release post (2026-10-08) excerpt read mentions no input action, keybinding, keyboard layout or `KeyCode`/`Key` change. — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- `bevy_input` 0.20.1 `keyboard_input_system` maintains both `ButtonInput<KeyCode>` and `ButtonInput<Key>` (`init_resource::<ButtonInput<Key>>()` in `lib.rs`). — [bevy_input 0.20.1 source, keyboard.rs](https://docs.rs/crate/bevy_input/0.20.1/source/src/keyboard.rs)
- `bevy::settings` (crate feature `bevy_settings`): "Framework for saving and loading user settings files", `SettingsPlugin`, `SettingsGroup` derive with `#[reflect(SettingsGroup, Default)]`, `SaveSettings`, `SaveSettingsSync`, `SaveSettingsDeferred` (debounced, 1.0 s default). — [docs.rs bevy::settings 0.20.1](https://docs.rs/bevy/0.20.1/bevy/settings/index.html); the `bevy_settings` 0.20.1 crate depends on `toml ^1.1.0` (so the file is TOML) — [crates.io dependencies](https://crates.io/api/v1/crates/bevy_settings/0.20.1/dependencies). It is not mentioned in the release-post excerpt read, so when it first shipped was not established (crates.io lists 0.19.1 on 2026-08-13 and an unrelated-looking 0.0.1 from 2023).

### Inferences
- The project already has its own validated RON settings layer (ADR 0020) with recovery of faulty values; `bevy_settings` (TOML, reflection-based) would be a second settings system and is not a reason to pick BEI.

### Gaps
- No search of GitHub-only (unpublished) action crates for 0.20.

## 4. Version lag after each Bevy release

### Takeaway
Both crates now follow Bevy within about a week; BEI publishes release candidates against Bevy RCs and twice shipped on release day. lightyear itself followed 0.20 in 13 days.

### Cited Findings
| Bevy release | BEI first compatible | LIM first compatible | lightyear |
|---|---|---|---|
| 0.18.0, 2026-01-13 | 0.22.0 (`^0.18.0`) 2026-01-13, same day (0.21.0 also 2026-01-13, rc.1 2025-12-17; their Bevy req not checked) | 0.20.0 2026-01-07, built on `0.18.0-rc.2`, before release | 0.26.0 2026-01-22 |
| 0.19.0, 2026-06-19 | 0.26.0 2026-06-19, same day (rc.1 2026-05-15) | 0.21.0 2026-06-22, +3 days | 0.27.0 2026-06-22 |
| 0.20.0, 2026-10-08 | 0.27.0 2026-10-14, +6 days | 0.22.0 2026-10-15, +7 days | 0.31.0 2026-10-21, +13 days |

Sources: [Bevy versions](https://crates.io/api/v1/crates/bevy/versions), [BEI versions](https://crates.io/api/v1/crates/bevy_enhanced_input/versions), [LIM versions](https://crates.io/api/v1/crates/leafwing-input-manager/versions), [lightyear versions](https://crates.io/api/v1/crates/lightyear/versions).

### Inferences
- Neither crate would have been the bottleneck of the project's Bevy upgrades so far (lightyear was slower each time). Still, every added Bevy-ecosystem crate is one more item in the `bevy-upgrade` checklist.

### Gaps
- Earlier history (Bevy 0.15 to 0.17) not tabulated.

## 5. lightyear 0.31 input integrations and the deterministic pipeline

### Takeaway
lightyear 0.31 offers three input front ends as features: `input_native` (what the project uses), `leafwing` and `input_bei`. `lightyear_inputs_bei` pulls in `bevy_replicon`; `lightyear_inputs_leafwing` pulls LIM 0.22. Switching front end would change what goes on the wire; a client-side rebinding layer that still writes the existing `MoveInput` bitflags through `input_native` changes nothing on the network.

### Cited Findings
- lightyear 0.31.0 features: `input_native = [dep:lightyear_inputs, dep:lightyear_inputs_native]`, `leafwing = [dep:lightyear_inputs, dep:lightyear_inputs_leafwing]`, `input_bei = [dep:lightyear_inputs, dep:lightyear_inputs_bei]`. — [crates.io lightyear 0.31.0](https://crates.io/api/v1/crates/lightyear/0.31.0)
- `lightyear_inputs_bei` 0.31.0 depends on `bevy_enhanced_input ^0.27` and `bevy_replicon ^0.45.2` (plus lightyear connection/messages/replication/serde crates); `lightyear_inputs_leafwing` 0.31.0 depends on `leafwing-input-manager ^0.22`; `lightyear_inputs_native` 0.31.0 depends only on bevy_app/derive/ecs/reflect, lightyear_core, lightyear_inputs, serde, tracing. — [crates.io deps inputs_bei](https://crates.io/api/v1/crates/lightyear_inputs_bei/0.31.0/dependencies), [inputs_leafwing](https://crates.io/api/v1/crates/lightyear_inputs_leafwing/0.31.0/dependencies), [inputs_native](https://crates.io/api/v1/crates/lightyear_inputs_native/0.31.0/dependencies)
- The project enables `input_native` in `crates/game_net/Cargo.toml` and writes `MoveActionState` from hard-coded keys in `write_move_input` (`crates/game_client/src/player/control.rs`). — local repository (read-only)

### Inferences
- The decision "which rebinding layer" is separable from "which lightyear input plugin": the action layer can live purely in `game_client`, resolving bindings into the same `MoveInput` bits; no `PROTOCOL_VERSION` bump, no ADR for the wire. Adopting `lightyear_inputs_bei` or `_leafwing` instead would be a protocol change (INV for protocol changes, ADR) and, for BEI, would bring `bevy_replicon` in beside lightyear's own replication.
- The game server never sees bindings (INV: server authoritative, intents only), so rebinding has no anti-cheat surface; the only network-relevant rule is that the sampled value per tick stays the same intent bits.
- Determinism (INV for `game_sim`) is unaffected as long as resolution of bindings to bits happens before the bits are written, in the client.

### Gaps
- Whether `lightyear_inputs_bei` requires replicon to be actively used (vs. only types) was not checked.

## 6. Physical vs logical keys in Bevy 0.20, and showing a physical key's label

### Takeaway
Bevy 0.20 gives both: `KeyboardInput.key_code: KeyCode` (physical position) and `KeyboardInput.logical_key: Key` (layout meaning, modifiers applied), plus `ButtonInput<KeyCode>` and `ButtonInput<Key>`. Neither Bevy nor winit 0.30 exposes "what does this physical key print on the current layout"; the options are OS calls via scancodes (needs platform FFI) or learning labels from observed key events.

### Cited Findings
- `KeyboardInput` fields: `key_code: KeyCode` ("corresponds to the location of the key independent of the keyboard layout"), `logical_key: Key` ("corresponds to the actual key taking keyboard layout into account"), `state`, `text: Option<SmolStr>` (on Windows a preceding dead key can make it two characters), `repeat`, `window`. No label-lookup function documented. — [docs.rs KeyboardInput 0.20.1](https://docs.rs/bevy/0.20.1/bevy/input/keyboard/struct.KeyboardInput.html)
- `bevy_winit` 0.20.1 depends on `winit ^0.30` and fills `logical_key` from winit's `KeyEvent::logical_key` (`converters.rs` line 25, `convert_logical_key`); it does not call `key_without_modifiers`. — [bevy_winit 0.20.1 converters.rs](https://docs.rs/crate/bevy_winit/0.20.1/source/src/converters.rs)
- winit: the physical key of the Z key on AZERTY is `KeyCode::KeyW`; games with WASD should use the physical key; non-Latin layouts are a known pain point (egui emits physical keys when a non-Latin layout is active). — [winit KeyEvent 0.30 docs](https://docs.rs/winit/0.30.3/winit/event/struct.KeyEvent.html); [egui issue #3653](https://github.com/emilk/egui/issues/3653)
- Bevy design discussion #12569 (March 2024): maniwani proposed physical keys for default bindings and, to show the character, converting the physical key to an OS scancode (winit `PhysicalKeyExtScancode`) and asking the OS (Windows, macOS, xkbcommon APIs) which character it produces; SDL, Steam Input, Unity and Godot 4 prefer physical keys for layout-agnostic defaults; SDL docs say keycodes (logical) suit mnemonic controls such as "I" for inventory; Greek, Cyrillic and Arabic keyboards usually also carry US positions. — [bevy discussion #12569](https://github.com/bevyengine/bevy/discussions/12569)
- GLFW's `glfwGetKeyName` (since 3.2) returns "the layout-specific name of a printable key", typically the character produced without modifiers, intended for displaying bindings; returns NULL for non-printable keys (Enter, Tab, F1-F12), whose names should be localized by the app; on X11 it was reported to only use the primary layout when several are configured. — [GLFW forum: key names for user display](https://discourse.glfw.org/t/getting-key-names-for-user-display/2991); [docs.rs glfw ffi glfwGetKeyName](https://docs.rs/glfw/0.21.0/glfw/ffi/fn.glfwGetKeyName.html)
- Web platform equivalent: `KeyboardEvent.code` is physical ("totally independent of the keyboard layout"), `key` is the character; in 2017 "There is no way to know what the current keyboard layout is". — [Mozilla Hacks, Internationalize your keyboard controls](https://hacks.mozilla.org/2017/03/internationalize-your-keyboard-controls/)

### Inferences
- In this project an OS-level lookup means FFI (`windows` crate `ToUnicodeEx`/`MapVirtualKeyEx`, xkbcommon, macOS TIS), which touches the `unsafe_code = "forbid"` rule (exception only in a dedicated crate through an ADR) unless a safe wrapper crate exists. A cheap, safe alternative: a client-side "label cache" filled from `KeyboardInput` events (`key_code` -> `logical_key` when no modifier is held), with a US-QWERTY fallback name until the key is seen. After a few seconds of play, the WASD row shows Z/Q/S/D on AZERTY; the binding capture screen sees the label directly from the captured event.
- Store bindings as physical `KeyCode` (layout-independent, survives layout switches) and use logical keys only for text entry and for a few mnemonic, text-like actions (the console's "/" already does this); this matches the current console/control split.

### Gaps
- No safe Rust crate for "physical key -> label on current layout" was searched for or verified.
- winit 0.31 status (Bevy 0.20 still uses 0.30) for any new layout API not checked.

## 7. How games store and present bindings

### Takeaway
Games store one textual key name per action (plus optional alternatives), use an explicit "unbound" value, treat mouse buttons and the wheel as keys, and allow modifiers either as plain keys (Minecraft) or as a modifier set plus one main key (Factorio, Vintage Story). Defaults live in code, the file stores the player's mapping.

### Cited Findings
- Minecraft Java `options.txt`: one entry per action `key_key.<action>` with a named key, e.g. forward `key.keyboard.w`, jump `key.keyboard.space`, sneak `key.keyboard.left.shift`, attack `key.mouse.left`, use `key.mouse.right`, pickItem `key.mouse.middle`, chat `key.keyboard.t`, command `key.keyboard.slash`, hotbar.1-9 `key.keyboard.1`..`9`, togglePerspective `key.keyboard.f5`; unbound defaults are `key.keyboard.unknown` (smoothCamera, spectatorOutlines); the F3 debug modifier is itself a binding (`debug.modifier` = `key.keyboard.f3`, `debug.overlay` = `key.keyboard.f3`, with chord keys like `debug.showChunkBorders` = `key.keyboard.g`); modifiers are not a separate field. Pre-1.0 used numeric codes. — [Minecraft Wiki, Options.txt (Java Edition)](https://minecraft.wiki/w/Options.txt_(Java_Edition))
- Minecraft key names historically came from GLFW key tokens named after US positions: Fabric docs warn that `InputConstants.KEY_*` names assume a US layout, "on AZERTY, pressing on A would yield `InputConstants.KEY_Q`"; Mojang bug reports note `glfwGetKeyName` handles keymap changes for display. — [Fabric docs, Key Mappings](https://docs.fabricmc.net/develop/key-mappings); [MC-121278](https://bugs-legacy.mojang.com/browse/MC-121278); [MC-152508](https://bugs-legacy.mojang.com/browse/MC-152508)
- A secondary source says Minecraft Java 26.3 replaced GLFW with SDL3 for windowing and input and now handles AZERTY "correctly", no longer rewriting bindings "behind your back" when switching layouts (unverified: the page returned 403 to direct fetch; search snippet only; no primary Mojang source found). — [PlayNews guide](https://www.playnews.gg/en/guides/minecraft-26-3-azerty-keyboards-finally-handled-correctly-the-guide-to-the-new-pc-settings)
- Factorio custom inputs: `key_sequence` string such as `"ALT + G"`; modifiers `CONTROL`, `SHIFT`, `COMMAND` (loaded as CONTROL on Windows/Linux), `ALT`; any number of modifiers but one normal key or mouse button; mouse names `mouse-button-1`..`9`, `mouse-wheel-up/down/left/right`; `""` for unassigned; `alternative_key_sequence` (second binding); separate `controller_key_sequence` / `controller_alternative_key_sequence` with trigger modifiers (`controller-righttrigger + controller-a`); `consuming` (default `"none"`); `linked_game_control`. — [Factorio Lua API, CustomInputPrototype](https://lua-api.factorio.com/latest/prototypes/CustomInputPrototype.html)
- A Factorio developer: the game supports "modifier-keys (ctrl, shift, alt, and so on) + 1 mouse button OR 1 keyboard key". — [Factorio forum thread](https://forums.factorio.com/viewtopic.php?p=703812) (via search snippet)
- Vintage Story API: `HotKey` has `Code`, `Name`, `CurrentMapping`, `DefaultMapping`, `KeyCombinationType`, `IsGlobalHotkey`, `IsIngameHotkey`, `TriggerOnUpAlso`; `KeyCombination` has `KeyCode` (mouse buttons are codes from `MouseStart = 240`, since 1.19.4), optional `SecondKeyCode` (two-key chord), `Ctrl`/`Alt`/`Shift` flags, `OnKeyUp`. Settings live in `clientsettings.json`; a corrupt file resets everything to defaults. — [vsapi KeyCombination.cs](https://github.com/anegostudios/vsapi/blob/master/Client/Input/KeyCombination.cs); [vsapi HotKey.cs](https://github.com/anegostudios/vsapi/blob/master/Client/Input/HotKey.cs); [VS forum: settings wiped](https://www.vintagestory.at/forums/topic/16429-power-went-out-as-i-was-playing-upon-restart-all-settings-and-server-list-is-wiped-what-to-do)
- Vintage Story players needed mods to clear a binding ("Unbind Key", 1.22.x: the base game has no simple way) and to resolve conflicts ("Resolves Keybind Conflicts"). — [Unbind Key mod](https://mods.vintagestory.at/show/mod/61648); [Resolves Keybind Conflicts mod](https://mods.vintagestory.at/show/mod/18346)
- Game Accessibility Guidelines (Motor, Basic): allow remapping; "ideally offer both – a set of profiles together with a 'custom' option"; in-game remap lets prompts reflect the current mapping and lets different modes (walking/driving) be mapped separately; "System level remap is provided as a safety net, not as a substitute"; remapping does not cause console certification issues. — [Game Accessibility Guidelines](https://gameaccessibilityguidelines.com/allow-controls-to-be-remapped-reconfigured/)
- BEI's rebinding example detects a conflict as "same binding on another action" and asks replace/cancel (see section 2). — [keybinding_menu.rs](https://github.com/simgine/bevy_enhanced_input/blob/master/examples/keybinding_menu.rs)

### Inferences
- Design rules for the plan: (a) defaults in code, only player changes stored (fits ADR 0020: the file overrides code defaults); (b) one entry per action with a stable string id (e.g. `move_forward`) and 1-2 slots; (c) an explicit "none" value distinct from "absent" (absent = default); (d) mouse buttons and wheel directions are bindable inputs like keys; (e) modifiers as a set plus one main input (Factorio/VS) rather than arbitrary chords; (f) a conflict is two actions of the same context on the same input: show it (Minecraft-style highlight; see gaps) and offer replace/keep, but allow it when contexts differ (menu vs. play vs. debug chord); (g) "reset one" and "reset all"; (h) an unknown or malformed binding entry recovers to its default with a warning (the project's client-file recovery rule).
- The F3 chord maps naturally onto Minecraft's model: F3 is a bindable "debug modifier", the chord keys are their own bindings, and the swallowing rule stays.
- Hotbar digits and movement are position-based (physical); console "/" is character-based (logical) and should stay outside the rebinding store or be stored as a logical-key binding variant.

### Gaps
- Minecraft's red conflict highlight in the Controls screen and "Reset Keys" button were not confirmed by a source fetched here (common knowledge, unverified).
- Exact Factorio `config.ini` `[controls]` syntax for stored player bindings (vs. the prototype format) was not found.
- Vintage Story's exact JSON shape of stored mappings was not checked.

## 8. Gamepad later: what the model needs now

### Takeaway
Keep bindings per device family (keyboard+mouse vs. gamepad), actions independent of devices, and axis-valued actions possible; both crates and the surveyed games keep gamepad bindings in separate slots.

### Cited Findings
- Factorio stores gamepad bindings in separate `controller_key_sequence` fields with their own modifier set. — [Factorio CustomInputPrototype](https://lua-api.factorio.com/latest/prototypes/CustomInputPrototype.html)
- BEI's example: games assign bindings per input source separately; sticks are bidirectional so "forward" is not bound to `GamepadAxis::LeftStickX`; half-axis bindings need a custom enum. BEI binds `GamepadButton`/`GamepadAxis` and reads all gamepads by default (`GamepadDevice` to restrict). — [keybinding_menu.rs](https://github.com/simgine/bevy_enhanced_input/blob/master/examples/keybinding_menu.rs); [docs.rs BEI](https://docs.rs/bevy_enhanced_input/0.27.2/bevy_enhanced_input/)
- LIM supports gamepad buttons, axes, dual-axis processing (deadzone, sensitivity) behind its `gamepad` feature (`bevy_gilrs`); gamepads must be assigned with `InputMap::set_gamepad`. — [docs.rs LIM](https://docs.rs/leafwing-input-manager/0.22.0/leafwing_input_manager/)

### Inferences
- Minimum now: an `Action` id enum not named after keys; a `Binding` enum with room for `GamepadButton`/`GamepadAxis` variants added at the end; movement expressed as an action that can later take an analog value (the wire `MoveInput` is digital bits today, so analog would be a protocol decision later); per-device binding tables in the file (`keyboard_mouse: {...}` now, `gamepad: {...}` later).

### Gaps
- None researched about gamepad glyph display.

## 9. Recommendation criteria (crate vs. own layer)

### Takeaway
For this project, a small game-owned action layer in `game_client` (an action enum, a serde `Binding` enum of physical key / mouse button / wheel direction / none with a modifier set, a resolution step that writes the existing `MoveInput` bits and UI-action events, a label cache) fits better than either crate: the wire stays `input_native`, the settings stay in `client.ron` with recovery, and no new Bevy-version-coupled dependency is added. BEI is the closer fit if a crate is preferred (Binding enum already shaped for menus, conflict example, `FixedPreUpdate` support); LIM fits less (trait-object serde format, no rebinding example, fewer conditions, 0.22.0 lacks the same-frame press fix).

### Cited Findings
- Dependency weight: BEI 0.27.2 adds `bevy_enhanced_input_macros` and optional serde on top of Bevy; LIM 0.22.0 adds `leafwing_input_manager_macros`, `serde_flexitos`, and default features enabling `bevy_gilrs`, `bevy_picking`, `bevy_asset`; using either through lightyear adds `lightyear_inputs_*`, and for BEI `bevy_replicon ^0.45.2`. — [crates.io BEI deps](https://crates.io/api/v1/crates/bevy_enhanced_input/0.27.2/dependencies); [crates.io LIM deps](https://crates.io/api/v1/crates/leafwing-input-manager/0.22.0/dependencies); [crates.io lightyear_inputs_bei deps](https://crates.io/api/v1/crates/lightyear_inputs_bei/0.31.0/dependencies)
- Lag: both followed Bevy 0.20 within 6-7 days, faster than lightyear (13 days). — section 4 sources
- Physical-only keyboard binding in both crates (`KeyCode`); neither binds the logical `Key`. — section 1 and 2 sources

### Inferences
- What a crate would save: conditions (hold, tap, toggle, chord), modifiers on axes, context layering and input consumption. The project already has its own tap latch, double-tap toggle, F3 swallowing and a single `player_controls_active` gate, so most of that value is already paid for; what is missing is a data model and a menu, which neither crate provides beyond an example.
- Migration path if a crate is adopted later: keep the game's `Binding`/action ids in `client.ron` and translate to the crate's types at load, so the file format never depends on a crate.

### Gaps
- No benchmark or measurement of either crate's per-frame cost was found or made.
