# UI options for a small title menu in Bevy 0.20.1 (December 2026)

Method note: the strongest evidence here comes from the published crate sources of Bevy 0.20.1 and bevy_egui 0.43.1 in the local cargo registry (`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`). They are byte-identical to what crates.io serves. Links point to the matching docs.rs / crates.io pages. Versions and dependency ranges for third-party crates come from the crates.io API (`/api/v1/crates/<name>` and `/<version>/dependencies`), queried 2026-12-12. The repository's `Cargo.lock` already resolves `bevy 0.20.1`, `bevy_ui 0.20.1`, `bevy_ui_widgets 0.20.1`, `bevy_input_focus 0.20.1`, `bevy_text 0.20.1`, `bevy_feathers 0.20.1`, `parley 0.11.1`, `accesskit 0.24.1` and `arboard 3.7.0`. No cargo command was run.

## What Bevy 0.20.1 itself ships for UI (nodes, headless widgets, Feathers, text input, focus, buttons) and their status / feature flags

### Takeaway
Bevy 0.20.1 ships everything a basic title menu needs as first-party code. It has `bevy_ui` layout, headless `bevy_ui_widgets` (Button, ListBox, TextInput, Dialog/Modal, Menu, Slider, Tabs, Scrollbar…) and `bevy_input_focus` (focus, Tab and directional navigation). All of it is in the default `ui` cargo feature (no `experimental_` flag), and the game client already enables it through `default-features = true`. The old `bevy_ui::Button` and `Interaction` are deprecated in 0.20. Feathers is explicitly "not intended" for game UI. The first-party text input (`EditableText` + `TextInput`) works but has no placeholder text, no password masking and no submit handling.

### Cited Findings
- Bevy's `default` feature is `["2d", "3d", "ui", "audio"]`. `ui` = `default_app, default_platform, ui_api, ui_bevy_render, scene, picking, bevy_ui_widgets`. `ui_api` adds `bevy_input_focus` and `bevy_ui`. `bevy_ui_widgets` adds `bevy_internal/bevy_ui_widgets`, `bevy_input_focus` and `bevy_ui`. The only `experimental_*` feature in 0.20.1's manifest is `experimental_pbr_pcss`, so no UI feature is flagged experimental at the cargo level. — [bevy 0.20.1 Cargo.toml (features)](https://docs.rs/crate/bevy/0.20.1/source/Cargo.toml)
- `bevy_feathers` is a separate opt-in feature (`bevy_feathers = ["bevy_internal/bevy_feathers", "bevy_ui_widgets"]`), not in `default`. Its examples (`feathers_gallery`, `feathers_counter`, `feathers_number_input`) have `required-features = ["bevy_feathers"]`. — [bevy 0.20.1 Cargo.toml](https://docs.rs/crate/bevy/0.20.1/source/Cargo.toml)
- `DefaultPlugins` adds `bevy_input_focus::InputFocusPlugin` and `InputDispatchPlugin` (under the `bevy_input_focus` feature) and `bevy_ui_widgets::UiWidgetsPlugins` (under `bevy_ui_widgets`). — [bevy_internal 0.20.1 src/default_plugins.rs](https://docs.rs/crate/bevy_internal/0.20.1/source/src/default_plugins.rs)
- `UiWidgetsPlugins` registers ButtonPlugin, CheckboxPlugin, TextInputPlugin, ListBoxPlugin, MenuPlugin, DialogPlugin, ModalDialogPlugin, PopoverPlugin, RadioGroupPlugin, ScrollAreaPlugin, ScrollbarPlugin, SliderPlugin, TabPlugin and PointerFocusPlugin. The crate doc says: "These widgets have no inherent styling, it's the responsibility of the user to add styling appropriate for their game or application." — [bevy_ui_widgets 0.20.1 lib.rs](https://docs.rs/bevy_ui_widgets/0.20.1/bevy_ui_widgets/)
- State model of the widgets: most use "external" state (they emit `ValueChange<T>` and the app updates the state component). Exceptions: "Buttons and menu items don't have any state, so they emit an [`Activate`] event instead", "Text input widgets have a large and expensive state, so they handle their own state updates", and scrollbars change the scroll position directly. Self-update observers (e.g. `checkbox_self_update`) exist for "uncontrolled" use. — [bevy_ui_widgets 0.20.1 lib.rs](https://docs.rs/bevy_ui_widgets/0.20.1/bevy_ui_widgets/)
- Headless `bevy_ui_widgets::Button`: a marker component that requires an `AccessibilityNode` with `Role::Button`. It keeps a `Pressed` state and triggers `Activate { entity }` on pointer click, or when Enter/Space is pressed while it has focus (observer on `FocusedInput<KeyboardInput>`). `InteractionDisabled` blocks it. `ActivateOnPress` activates on pointer down. — [bevy_ui_widgets 0.20.1 src/button.rs](https://docs.rs/bevy_ui_widgets/0.20.1/bevy_ui_widgets/struct.Button.html)
- The 0.20.1 `examples/ui/widgets/button.rs` builds a button from `ui_widgets::{observe, Activate, Button}`, `picking::hover::Hovered` and `ui::Pressed`, with `observe(|_activate: On<Activate>| …)` on the entity. The docs say "insert the `bevy::ui::InteractionDisabled` marker to stop it from activating". — [Bevy v0.20.1 examples/ui/widgets/button.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/ui/widgets/button.rs)
- Deprecations in 0.20: `bevy_ui::Interaction` is `#[deprecated(since = "0.20.0", note = "Use picking::hover::Hovered and ui::Pressed.")]`. `bevy_ui::Button` is `#[deprecated(since = "0.20.0", note = "Use ui_widgets::Button.")]`. Internal comments say "Should be removed after 0.20 is released when Interaction is removed." — [bevy_ui 0.20.1 src/focus.rs and src/widget/button.rs](https://docs.rs/crate/bevy_ui/0.20.1/source/src/focus.rs)
- Text input: Bevy 0.19 (released 2026-06-19) added "upstream support for text entry via the new `EditableText` component", and the release notes say "Many important features are currently unimplemented" (placeholder text, undo-redo, password masking). — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- In 0.20.1, the `bevy_text::editing` module doc lists what is supported: text entry, cursor and word navigation, selection, clipboard (OS clipboard only with the `system_clipboard` feature), click/drag/multi-click selection, `SelectAllOnFocus`, `EditableTextFilter` (per-character filter `Fn(char) -> bool`), `EditableText::max_characters`, cursor blink, multi-line, scrolling, IME, bidi, and "Input consumption". It lists as "planned but currently not implemented": placeholder text, undo/redo, text validation, password masking, mobile pop-up keyboard, overwrite mode, AccessKit integration, world-space text input, and "Text form submission handling". — [bevy_text 0.20.1 editing.rs](https://docs.rs/bevy_text/0.20.1/bevy_text/struct.EditableText.html)
- `bevy_ui_widgets::TextInput` is the input-handling widget: `#[require(EditableText, AccessibilityNode(Role::TextInput))]`. Keyboard handling lives in `bevy_ui_widgets` so that `bevy_text` does not depend on `bevy_input`. Read the value with `EditableText::value()` and change it with `EditableText::queue_edit(TextEdit)`. — [bevy_ui_widgets 0.20.1 src/text_input.rs](https://docs.rs/bevy_ui_widgets/0.20.1/bevy_ui_widgets/struct.TextInput.html); [bevy_text 0.20.1 EditableText](https://docs.rs/bevy_text/0.20.1/bevy_text/struct.EditableText.html)
- The 0.20.1 `text_input.rs` example spawns `(Node, TextInput, EditableText { visible_width: Some(10.), allow_newlines: false, .. }, TextLayout::no_wrap(), TextFont, TextCursorStyle::default(), TabIndex(n), BackgroundColor)` under a parent with `AutoFocus` and `TabGroup::new(0)`, adds `TabNavigationPlugin`, and implements submission itself: a system reads `Res<InputFocus>` and `ButtonInput<KeyCode>` to detect Enter. Other text examples: `multiple_text_inputs.rs`, `editable_text_filter.rs`, `ime_support.rs`, `multiline_text_input.rs`. — [Bevy v0.20.1 examples/ui/text/text_input.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/ui/text/text_input.rs)
- "Input consumption" in `TextInput` means the focused-input observer calls `keyboard_input.propagate(false)` on the `FocusedInput<KeyboardInput>` entity event. It does not clear the `ButtonInput<KeyCode>` resource (no `ButtonInput` reset call in `text_input.rs`). — [bevy_ui_widgets 0.20.1 src/text_input.rs, line 137](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/text_input.rs)
- `bevy_ui_widgets::ListBox` is a "headless widget implementation for a list box", with `ListItem` children, tab navigation and keyboard shortcuts. It "acts much like a radio group, emitting [`ValueChange`] events which contain the entity id of the selected item". `ListBoxMultiSelect`, `ActiveDescendant` and `SetSelected` are also exported. `ModalDialog`, `ModalDialogBarrier`, `Dialog` and `RequestClose` exist for modals. — [bevy_ui_widgets 0.20.1 list.rs / modal.rs / dialog.rs](https://docs.rs/bevy_ui_widgets/0.20.1/bevy_ui_widgets/struct.ListBox.html)
- `bevy_input_focus` 0.20.1 modules: `autofocus`, `directional_navigation`, `gained_and_lost`, `navigator`, `pointer_focus`, `tab_navigation`. The 0.20.1 examples include `examples/ui/navigation/directional_navigation.rs` and `directional_navigation_overrides.rs` (gamepad/arrow-key navigation). — [bevy_input_focus 0.20.1 docs](https://docs.rs/bevy_input_focus/0.20.1/bevy_input_focus/); [Bevy v0.20.1 examples/ui/navigation](https://github.com/bevyengine/bevy/tree/v0.20.1/examples/ui/navigation)
- Feathers crate doc: "a collection of styled and themed widgets for building editors and inspectors… While it may be tempting to use this crate for your game's UI, it's deliberately not intended for that… Consider copying this code into your own project, and refining the styles and abstractions provided to meet your needs." It has its own `text_input`, `button`, `listview`, `dialog`, `menu` and other controls. — [bevy_feathers 0.20.1 lib.rs](https://docs.rs/bevy_feathers/0.20.1/bevy_feathers/)
- The Bevy 0.20 release notes (posted 2026-10-08) cover Feathers additions (Color Input, list view, dropdown, lazy menu, number input, `ThemeContext`/`SemanticToken`), headless tabs (`TabList`, `Tab`, `SelectedTab`), BSN syntax ("should largely be nailed down"), `Val::Em/Rem`, `FixedNode` and `CornerRadius`. They give no stability label for UI widgets. — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- The project already uses `bevy_ui` (`Text`, `Node`) for the debug overlay (`crates/game_client/src/debug/overlay.rs`), and `game_client` depends on `bevy = { workspace = true, default-features = true, features = ["free_camera"] }`. — local file `D:/Developpment/voxel-mmo/crates/game_client/Cargo.toml`

### Inferences
- No new dependency is needed for the bevy_ui route: `bevy_ui_widgets`, `bevy_input_focus` and `TextInput` are already compiled into the client (they are in `Cargo.lock` and in the default `ui` feature).
- Because `Interaction`/`bevy_ui::Button` are deprecated and slated for removal "after 0.20", new menu code should use `bevy_ui_widgets::Button` + `Activate`, `Hovered` and `Pressed` from the start. This avoids a forced migration at 0.21 and needs no `#[expect(deprecated)]`.
- Placeholder ("World name…"), Enter-to-submit and validation of the world name, seed or address must be written by us. Placeholder: a sibling `Text` shown when `value()` is empty. Submission: an observer on `FocusedInput<KeyboardInput>` for Enter, or a "Create" button. Validation: an `EditableTextFilter` for characters, plus parsing on submit. For a seed field, an `EditableTextFilter` restricting to digits/hex fits.
- `TextInput` input consumption stops only entity-event propagation, not `ButtonInput<KeyCode>`. So the free camera (F4) and movement systems that read `ButtonInput` must be gated by app state (menu vs in-game) or by "focused entity has `TextInput`". Otherwise typing "w" in a field will also move the camera. This is inferred from the source; no doc states it.
- Feathers' text input and list view are tempting, but the crate doc tells games not to depend on it. Its look is an editor style that clashes with the cartoon art style. Copying patterns from it into a small in-house `menu/widgets` module matches its own guidance.

### Gaps
- No official Bevy page states whether `bevy_ui_widgets` is "stable" or "experimental" in 0.20. The only evidence is the absence of an `experimental_` cargo feature and its inclusion in `default`. Its API changed in each of 0.17 → 0.20 (from memory of earlier releases; not verified here), so churn at 0.21 should be expected.
- The 0.20 migration guide page on bevyengine.org was not fetched. The `Interaction` deprecation is verified from source, not from the guide.

## bevy_egui: version for Bevy 0.20, integration, cost, coexistence with custom Core3d passes and the free camera

### Takeaway
bevy_egui 0.43.x (latest 0.43.2, 2026-12-11) targets Bevy `^0.20.0` and egui `^0.36`. It renders its own pass after `Core3dSystems::PostProcess`, so it does not interfere with a post-process outline. It is mature and very widely used (690k recent downloads), but it adds egui, a second UI system, a second text stack and an extra render pass to the client, and the result looks like a tool UI unless it is heavily styled.

### Cited Findings
- crates.io: `bevy_egui` max stable 0.43.2, published 2026-12-11. Versions: 0.43.0-rc.1 (2026-09-28), 0.43.0 (2026-10-09), 0.43.1 (2026-10-10), 0.43.2 (2026-12-11). Recent downloads: 690,600. — [crates.io bevy_egui](https://crates.io/crates/bevy_egui)
- bevy_egui 0.43.2 normal dependencies: `bevy_app/ecs/input/window/winit/camera/... ^0.20.0`, `egui ^0.36`, plus optional `bevy_render`, `bevy_core_pipeline`, `bevy_picking`, `bevy_ui_render`, `bevy_a11y` (all `^0.20.0`). — [crates.io bevy_egui 0.43.2 dependencies](https://crates.io/crates/bevy_egui/0.43.2/dependencies)
- Changelog: 0.43.0 (9-Oct-2026) "Update to Bevy 0.20". 0.42.0 "Update to egui 0.36", "Remove the deprecated egui single-pass mode support". 0.41.1 "Schedule egui 3d render pass after `PostProcess` to prevent tonemapping race". 0.40.1 "Schedule 3D egui pass after TAA". 0.43.1 "Fix the egui shader in Wasm". `rust-version = "1.95.0"`. — [bevy_egui CHANGELOG (v0.43.1)](https://github.com/vladbat00/bevy_egui/blob/v0.43.1/CHANGELOG.md)
- Integration model (0.43.1): UI systems go in the `EguiPrimaryContextPass` schedule (`.add_systems(EguiPrimaryContextPass, ui_example_system)`). `PrimaryEguiContext` requires `EguiContext` and `EguiSchedule::new(EguiPrimaryContextPass)`. This is the multi-pass mode; the single-pass mode was removed in 0.42. — [bevy_egui 0.43.1 src/lib.rs](https://docs.rs/bevy_egui/0.43.1/bevy_egui/)
- Render placement: `egui_pass_3d = render::egui_pass.after(bevy_core_pipeline::Core3dSystems::PostProcess)` and `.before(upscaling)`. With the `bevy_ui` feature, a `ui_render_order` setting (`EguiAboveBevyUi` / `BevyUiAboveEgui`) orders it against `bevy_ui_render::ui_pass`. — [bevy_egui 0.43.1 src/lib.rs, lines ~1217-1243](https://docs.rs/crate/bevy_egui/0.43.1/source/src/lib.rs)
- Default features: `manage_clipboard` (arboard, smithay-clipboard), `open_url` (webbrowser), `default_fonts`, `render`, `bevy_ui`, `picking`. — [bevy_egui 0.43.1 Cargo.toml](https://docs.rs/crate/bevy_egui/0.43.1/source/Cargo.toml)
- Input: `EguiWantsInput` exposes `is_pointer_over_area()`, `wants_pointer_input()` and `wants_keyboard_input()`. `absorb_bevy_input_system` "isn't run by default"; it is enabled through `EguiGlobalSettings::enable_absorb_bevy_input_system`. — [bevy_egui 0.43.1 src/input.rs](https://docs.rs/bevy_egui/0.43.1/bevy_egui/input/struct.EguiWantsInput.html)
- Our outline pass is in `Core3d`'s post-process set, before tonemapping. — local file `crates/game_client/src/toon/outline/render.rs` (module doc)
- `bevy-inspector-egui 0.38.0` depends on `bevy_egui ^0.43.0` (useful as a dev-only inspector). — [crates.io bevy-inspector-egui 0.38.0 dependencies](https://crates.io/crates/bevy-inspector-egui/0.38.0/dependencies)
- In this repository's `Cargo.lock`, `egui`, `epaint` and `webbrowser` are absent (new crates if bevy_egui is added). `arboard 3.7.0` is already present. — local file `D:/Developpment/voxel-mmo/Cargo.lock`

### Inferences
- Coexistence with the toon outline is fine: egui draws after `Core3dSystems::PostProcess`, after our outline, so menus are not outlined or tonemapped. The free camera needs gating on `EguiWantsInput` (or on app state), because absorption is off by default.
- Cost: one more UI paradigm (immediate mode, outside the ECS) next to the existing `bevy_ui` overlay, plus egui/epaint and an extra render pass and texture upload. Adding it also goes through `[workspace.dependencies]` and `cargo deny`. Binary-size and compile-time numbers for 0.43 were not found.
- egui's default look is a tool UI. Making it match a cartoon art style means a custom `egui::Style`/`Visuals` and fonts, which is real work for a player-facing menu.

### Gaps
- No measured binary-size or compile-time delta for bevy_egui 0.43 was found.
- I did not verify whether bevy_egui can run its context pass in a `MinimalPlugins` app with `default-features = false` (no `render`). The `render` feature is optional in the manifest, which suggests it is possible, but no doc confirms a headless mode.

## Other crates for menus / text input with Bevy 0.20

### Takeaway
Few third-party UI crates support Bevy 0.20 as of 2026-12-12. Those that do are `bevy_egui`, `bevy_flair` (CSS styling over bevy_ui), `bevy_hui` (HTML-like templates) and `bevy_text_edit` (`bevy >=0.20`, small). The text-input crates people used before upstream text input (`bevy_simple_text_input`, `bevy_ui_text_input`, `bevy_cosmic_edit`) have not been updated to 0.20. `sickle_ui`, `bevy_quill`, `bevy_iced` and `bevy_ui_navigation` are stale. `bevy_lunex` (0.19) and `haalka` (0.18) are behind.

### Cited Findings
(crates.io API, queried 2026-12-12: latest stable version, last update date, required Bevy range.)
- `bevy_simple_text_input` 0.15.0 (2026-06-19) → `bevy ^0.19.0`. Not 0.20. Repository: rparrett/bevy_simple_text_input. — [crates.io](https://crates.io/crates/bevy_simple_text_input)
- `bevy_ui_text_input` 0.7.0 (2026-01-29) → `bevy ^0.18`. — [crates.io](https://crates.io/crates/bevy_ui_text_input)
- `bevy_cosmic_edit` 0.26.0 (2024-12-07) → `bevy ^0.15`. Stale. — [crates.io](https://crates.io/crates/bevy_cosmic_edit)
- `sickle_ui` 0.4.0 (2024-10-03) → `bevy ^0.14`. Stale. — [crates.io](https://crates.io/crates/sickle_ui)
- `bevy_lunex` 0.7.0 (2026-08-31) → `bevy_* ^0.19`. — [crates.io](https://crates.io/crates/bevy_lunex)
- `haalka` 0.7.1 (2026-02-11) → `bevy_* ^0.18` (depends on `bevy_ui_text_input ^0.7`). — [crates.io](https://crates.io/crates/haalka)
- `bevy_quill` 0.1.7 (2024-08-13), 18 recent downloads. `bevy_reactor` is not on crates.io. — [crates.io bevy_quill](https://crates.io/crates/bevy_quill)
- `bevy_flair` 0.9.0 (2026-10-14) → `bevy_app/bevy_ecs ^0.20.0` (CSS-like styling for bevy_ui). — [crates.io](https://crates.io/crates/bevy_flair)
- `bevy_hui` 0.8.0 (2026-10-11) → `bevy ^0.20`, `bevy_picking ^0.20`. — [crates.io](https://crates.io/crates/bevy_hui)
- `bevy_text_edit` 0.10.1 (2026-10-28) → `bevy >=0.20` (open-ended range), 284 recent downloads. — [crates.io](https://crates.io/crates/bevy_text_edit)
- `bevy_iced` 0.5.0 (2024-07-01) and `bevy_ui_navigation` 0.33.1 (2023-11-15) are stale. — [crates.io bevy_iced](https://crates.io/crates/bevy_iced); [crates.io bevy_ui_navigation](https://crates.io/crates/bevy_ui_navigation)
- `bevy_quickmenu` is a menu crate built on bevy_ui. Its author notes that menus in bevy_ui are "a cumbersome process especially if nested menus are needed". No 0.20 support was checked. — [bevy_quickmenu GitHub](https://github.com/terhechte/bevy_quickmenu)

### Inferences
- With first-party `TextInput`/`EditableText` in 0.19+, the reason for the third-party text-input crates is gone, which likely explains why they have not moved to 0.20.
- `bevy_text_edit`'s `bevy >=0.20` range is open-ended (it would accept 0.21 without testing) and has a small user base: not a good fit under the project's quality bar.
- `bevy_flair`/`bevy_hui` are 0.20-ready but add a styling DSL. For three or four screens that is more abstraction than needed.

### Gaps
- Maintenance quality (issue response, test coverage) of bevy_flair, bevy_hui and bevy_text_edit was not assessed.

## Testing menu flows headless (no window, no renderer)

### Takeaway
bevy_ui_widgets can be tested headless: Bevy's own tests drive buttons, checkboxes and text inputs in a bare `App` with only `InputPlugin`, `InputFocusPlugin`, `InputDispatchPlugin`, `TabNavigationPlugin` and the widget plugin. They spawn a `Window` + `PrimaryWindow` entity as plain data, then trigger synthetic picking events or write `KeyboardInput` messages. egui code can be unit-tested with `egui_kittest`, but the version matching bevy_egui's egui 0.36 is `egui_kittest 0.36.x`, and that tests the egui closure, not the Bevy integration.

### Cited Findings
- `bevy_ui_widgets` checkbox tests build `App::new().add_plugins((InputPlugin, InputFocusPlugin, InputDispatchPlugin, TabNavigationPlugin, CheckboxPlugin))`, spawn `(Window::default(), PrimaryWindow)`, then call `click_entity`. That helper does `world.trigger(PointerPress { .. })`, `trigger(PointerRelease { .. })`, `trigger(PointerClick { .. })` with a stub `HitData`, then `app.update()`. The comment says "these tests drive the widget observers directly rather than through hit-testing". Tests include "click toggles and focuses checkbox" and "space key toggles focused checkbox". — [bevy_ui_widgets 0.20.1 src/checkbox.rs tests](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/checkbox.rs)
- A `bevy_ui_widgets` text_input test: `App` with `(InputPlugin, InputDispatchPlugin)`, `init_resource::<InputFocus>()`, `add_observer(on_focused_keyboard_input)`, an `(EditableText::default(), TextInput)` entity set as `InputFocus`, then `write_message(KeyboardInput { .. text: Some("J".into()) .. })` and `app.update()`. It asserts `pending_edits == [TextEdit::Insert("J"), …]`. — [bevy_ui_widgets 0.20.1 src/text_input.rs tests](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/text_input.rs)
- `bevy_input_focus` tests show keyboard dispatch to the focused entity with `(InputPlugin, InputFocusPlugin, InputDispatchPlugin)`, `AutoFocus`, `InputFocus::from_entity`, and `world.write_message(KeyboardInput)`. — [bevy_input_focus 0.20.1 src/lib.rs tests](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/lib.rs)
- `egui_kittest` latest 0.38.0 (2026-12-01) depends on `egui ^0.38.0`. The 0.36 line exists: 0.36.0 (2026-08-05), 0.36.1 (2026-08-07), 0.36.2 (2026-09-08). — [crates.io egui_kittest](https://crates.io/crates/egui_kittest)

### Inferences
- A sound pattern for the bevy_ui route: keep the menu's logic (state transitions on `Activate`, validation of world name/seed/address, "Open to LAN" toggling) in observers and systems. Test them in a headless `App` with `MinimalPlugins` + `InputPlugin` + `InputFocusPlugin` + `InputDispatchPlugin` + `ButtonPlugin`/`TextInputPlugin` + `StatesPlugin`, triggering `Activate { entity }` directly or synthesizing `PointerClick`/`KeyboardInput` as Bevy's own tests do. Layout and rendering are not needed. Whether `TextInputPlugin` alone (without `bevy_ui`/`bevy_text` layout plugins) applies `pending_edits` to the value was not verified: the Bevy test asserts on `pending_edits` only.
- For egui, testing in Bevy means either factoring menus into pure `fn(&mut egui::Ui, &mut MenuModel)` and testing them with `egui_kittest 0.36.x` (a dev-dependency pinned to bevy_egui's egui minor), or running bevy_egui headless (not verified). Either way, a second test technique on top of the project's existing headless-Bevy-App strategy.

### Gaps
- Not verified: whether `TextInputPlugin` needs `bevy_ui`/text layout plugins in a test App for `apply_text_edits` to update `EditableText::value()`.
- Not verified: a bevy_egui headless example or doc.

## What shipped Bevy games use for menus, and the late-2026 community recommendation

### Takeaway
I found no reliable primary source saying which UI library shipped Bevy games (Tiny Glade, Jarl, others) use for their menus. Tiny Glade is reported to use only Bevy's ECS with its own renderer. Late-2026 secondary sources describe a split: first-party bevy_ui widgets for game UI, egui for tools and debug interfaces.

### Cited Findings
- Hacker News commenters say Tiny Glade "doesn't even use Bevy's renderer, but their own: the devs mostly just care about its ECS" (debugnik) and "Only the ECS" (the__alchemist). Nothing said about UI. — [HN thread 45719004](https://hn.svelte.dev/item/45719004)
- A Bevy UI tutorial page (dated October 2026 per the search result) describes the built-in widget crate (buttons, checkboxes, sliders, radio, scrollbars, menus, popovers, lists, tabs, text inputs) and a themed editor-oriented set behind a feature flag. — [Tainted Coders: Bevy UI](https://taintedcoders.com/bevy/ui) (secondary source; content seen through a search summary only)
- Feathers' own doc points game developers to copy and adapt rather than depend on it (see section 1). — [bevy_feathers 0.20.1](https://docs.rs/bevy_feathers/0.20.1/bevy_feathers/)

### Inferences
- Ecosystem signal: bevy_egui is the dominant third-party UI crate by downloads (690k recent, vs. a few thousand for the others). That is driven mostly by tools and inspectors (`bevy-inspector-egui` alone depends on it), not evidence about player-facing menus.

### Gaps
- No primary source on Tiny Glade's, Jarl's or other shipped Bevy games' menu UI was found in the time budget.
- No community survey or official recommendation from late 2026 comparing bevy_ui and egui for menus was found.

## Recommendation (synthesis for the report writer; based on the cited findings above)

### Takeaway
Build the title menu, world list, text fields and pause menu "Open to LAN" button with first-party `bevy_ui` + `bevy_ui_widgets` + `bevy_input_focus` from Bevy 0.20.1, styled by a small in-house widget module that borrows patterns from Feathers. Do not depend on Feathers or egui. Do not use the deprecated `bevy_ui::Button`/`Interaction`.

### Cited Findings
- Already compiled and in the default `ui` feature, no new dependency (section 1). It matches the existing `bevy_ui` overlay, and Bevy's own tests show a headless test pattern (section 4).
- The text input has known gaps (placeholder, password masking, submit, validation) that the menu must handle itself (section 1). bevy_egui 0.43.2 is the only mature 0.20-ready alternative (section 2).

### Inferences
- Concretely, with APIs verified in 0.20.1:
  - Buttons: `(Node, bevy::ui_widgets::Button, Hovered::default(), TabIndex(n))`, plus `observe(|a: On<Activate>| …)` or a global observer. `InteractionDisabled` greys out unavailable entries.
  - Fields: `(Node, TextInput, EditableText { allow_newlines: false, max_characters: Some(..), .. }, EditableTextFilter, TabIndex)` inside a `TabGroup`, with `AutoFocus` on the first field. Placeholder and submit are ours.
  - World list: `ListBox` + `ListItem` (emits `ValueChange<Entity>`) inside a scroll area. The pause menu can use `ModalDialog`.
  - Navigation: `TabNavigationPlugin`. Directional navigation is available for a gamepad later.
  - Screens: `bevy_state` states for the client phases. Gate gameplay/free-camera input on state, because `TextInput` does not clear `ButtonInput<KeyCode>`.
- Keep egui as a possible later dev-only tool (`bevy-inspector-egui`) behind a dev feature, not for the player-facing menu.
- Risk to accept: `bevy_ui_widgets` APIs will probably change at 0.21 (`Interaction` removal is announced). Keeping widget wrappers in one module limits the blast radius.

### Gaps
- See the gaps above (text edit application in a minimal test App, bevy_egui headless, shipped-game evidence).
