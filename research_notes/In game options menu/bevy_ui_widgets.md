# Bevy 0.20 UI building blocks for an options screen, and Bevy 0.20 UI crates

Scope: Bevy 0.20.1 (released 2026-10-28; 0.20.0 released 2026-10-08, per the GitHub releases API: https://api.github.com/repos/bevyengine/bevy/releases). Research date: 2026-12-22.

Method: the main source is the published 0.20.1 source of `bevy_ui_widgets`, `bevy_input_focus`, `bevy_ui`, `bevy_text` and `bevy_feathers`. I read it from the local cargo registry copy, which is byte-for-byte the crates.io package. The same files are on docs.rs at `https://docs.rs/crate/<crate>/0.20.1/source/src/<file>.rs`, so the citations below use those URLs. I listed the example files from the v0.20.1 git tree (GitHub API). For the ecosystem crates I read the version, date, licence and `bevy` dependency from the crates.io API (`/api/v1/crates/<name>/<version>/dependencies`). I compiled nothing.

Orientation, from reading the game's code: `game_client` already uses `bevy::ui_widgets::{Button, Activate, TextInput}`, `bevy::input_focus::{InputFocus, AutoFocus, FocusedInput, AcquireFocus, FocusCause}`, `tab_navigation::TabNavigationPlugin`, `bevy::text::{EditableText, EditableTextFilter, TextCursorStyle}` and `bevy::ui::{InteractionDisabled, Pressed}`. It adds `TabNavigationPlugin` itself in `crates/game_client/src/ui.rs`. `UiScale`, `RemSize`, `ScrollArea` and directional navigation do not appear anywhere in `game_client/src`. The client enables Bevy with `default-features = true` (crates/game_client/Cargo.toml line 47), so the `ui` profile, which includes `bevy_ui_widgets`, is on.

## Q1. Headless widgets in Bevy 0.20 (`bevy_ui_widgets` 0.20.1)

### Takeaway
`bevy_ui_widgets` 0.20.1 ships unstyled widgets that cover almost every control an options screen needs:
- Button
- Checkbox (and toggle switches)
- RadioGroup/RadioButton
- Slider
- ScrollArea and Scrollbar
- ListBox
- Menu with MenuButton and MenuPopup
- Popover positioning
- Dialog and ModalDialog
- TabList/Tab
- TextInput (over `bevy_text::EditableText`)

Nearly all are "controlled": they emit `ValueChange<T>` or `Activate` and the app writes the state back. Three things are missing: a headless number input or stepper, a headless dropdown (combo) widget, and any built-in gamepad handling.

### Cited Findings
**Crate-wide model**
- The crate describes itself as "Unstyled common widgets for Bevy Engine". `UiWidgetsPlugins` is a plugin group: Button, Checkbox, TextInput, ListBox, Menu, Dialog, ModalDialog, Popover, RadioGroup, ScrollArea, Scrollbar, Slider, Tab and PointerFocus plugins. Each plugin can also be added on its own. — [bevy_ui_widgets 0.20.1 lib.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/lib.rs)
- State management is external, "MVC / React controlled" style. A widget emits `ValueChange<T>` with fields `source: Entity`, `value: T` and `is_final: bool`. `is_final` is false while dragging or typing and true when the drag ends, the mouse button is released or the field loses focus. The app updates its model and re-inserts the state component. Exceptions:
  - Buttons and menu items emit `Activate { entity }`.
  - Text inputs manage their own state.
  - Scrollbars write `ScrollPosition` directly and emit nothing.
  - "Self update" observers (`checkbox_self_update`, `slider_self_update`, `radio_self_update`, `tablist_self_update`) turn a widget into an uncontrolled one.
  — [lib.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/lib.rs)

**Stability**
- The crate docs of 0.20.1 no longer contain the word "experimental": no occurrence in bevy_ui_widgets, bevy_input_focus or the bevy_feathers lib.rs.
- The Bevy cargo feature is plain `bevy_ui_widgets`, described as "Headless widget collection for Bevy UI". It is part of the default `ui` profile, which pulls in `bevy_ui_widgets`, `bevy_input_focus` and `bevy_ui`. — [bevy 0.20.1 Cargo.toml / docs/cargo_features.md](https://docs.rs/crate/bevy/0.20.1/source/Cargo.toml)
- The v0.20.1 examples still open with: "This experimental example illustrates how to create widgets using the `bevy_ui_widgets` widget set… The patterns shown here are likely to change substantially as the `bevy_ui_widgets` crate matures… there are still 'user experience' issues with this API." — [examples/ui/widgets/standard_widgets.rs @ v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/ui/widgets/standard_widgets.rs)
- Contradiction: docs.rs for 0.18.1 called the crate experimental, with an API "likely to change substantially" (per a search-result summary of [docs.rs bevy_ui_widgets](https://docs.rs/crate/bevy_ui_widgets/latest), which indexed 0.18.1). 0.20.1 has dropped that wording from the crate but kept it in the examples.

**Button**
- `Button` emits `Activate` on click, or on Enter/Space while focused. `ActivateOnPress` is an alternative trigger. — [button.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/button.rs)

**Checkbox**
- `Checkbox` requires `AccessibilityNode(Role::CheckBox)` and `Checkable`. The `Checked` marker component (from `bevy_ui`) holds the state.
- It emits `ValueChange<bool>` on click or on Enter/Space; key repeat is ignored.
- Remote control: `SetChecked { entity, checked }` and `ToggleChecked { entity }`.
- The docs say a toggle switch is a `Checkbox` with the `Switch` accessibility role.
- `InteractionDisabled` blocks input.
— [checkbox.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/checkbox.rs)

**RadioGroup / RadioButton**
- `RadioGroup` has no state of its own. It emits `ValueChange<Entity>`, carrying the selected button's entity, on click or on arrow keys (Up/Down/Left/Right) and Home/End while the group is focused.
- Following WAI-ARIA, the group is focusable and the buttons are not.
- `RadioButton` emits `ValueChange<bool>` when checked. If it is focusable, Enter/Space also check it.
- The app sets `Checked` itself.
— [radio.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/radio.rs)

**Slider**
- `Slider { track_click: TrackClick, orientation: SliderOrientation }` requires `AccessibilityNode(Role::Slider)`, `SliderDragState`, `SliderValue`, `SliderRange` and `SliderStep`.
- Supporting components:
  - `SliderValue(f32)` is immutable; replace it to update the value.
  - `SliderRange::new(start, end)` or `SliderRange::from_range(..)`; the default is 0..=1.
  - `SliderStep(f32)` is the keyboard step, default 1.0.
  - `SliderPrecision(i32)` sets the number of decimal places of rounding while dragging.
  - `SliderThumb` marks the thumb entity.
- `TrackClick` decides what a click on the track does: `Drag` (default), `Step` or `Snap`.
- The core slider does not move the thumb visually; the stylist positions it, with travel reduced by the thumb size.
— [slider.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/slider.rs)
- Slider keys when focused (through `FocusedInput<KeyboardInput>`):
  - ArrowLeft/ArrowRight step by `SliderStep`.
  - Home/End jump to the range ends.
  - The slider ignores ArrowUp/ArrowDown and PageUp/PageDown.
  - It stops propagation of the keys it handles and emits `ValueChange { is_final: true }`.
  — [slider.rs `slider_on_key_input`](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/slider.rs)
- Remote or gamepad control: trigger `SetSliderValue { entity, change }` where `change` is a `SliderValueChange`: `Absolute(f32)`, `Relative(f32)` or `RelativeStep(f32)`. The docs suggest it "for controlling the value [with] gamepad inputs". — [slider.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/slider.rs)

**ScrollArea and Scrollbar**
- `ScrollArea` is a marker that requires `ScrollPosition`. It goes on a node with `overflow: scroll` and enables mouse wheel and trackpad scrolling: it observes `PointerScroll`, converts lines to pixels with the `MouseScrollPixelsPerLine` resource and clamps to the content size. — [scrollarea.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/scrollarea.rs)
- `ScrollIntoView { entity }` adjusts the nearest ancestor that has a `ScrollArea`, by the minimum amount. In 0.20.1 only `ListBox` triggers it, on keyboard moves. Tab or directional focus changes do not scroll a focused control into view. — [scrollarea.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/scrollarea.rs), [list.rs line 198](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/list.rs)
- `Scrollbar { target, orientation: ControlOrientation, min_thumb_length }` uses a `ScrollbarThumb { border_radius, border }` child.
  - The scrollbar is not focusable, has no accessibility node and emits no events.
  - It writes the target's scroll position.
  - Keyboard scrolling is the container's job.
  — [scrollbar.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/scrollbar.rs)

**ListBox**
- Components: `ListBox`, `ListBoxMultiSelect`, `ListItem` and `ActiveDescendant(Option<Entity>)`. Rows are not individually focusable.
- It emits `ValueChange` with entity payloads; `SetSelected` and `ReselectListRow` are its events.
- Keys: arrows, Home/End, Space/Enter.
— [list.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/list.rs)

**Menu**
- Parts:
  - `MenuButton` and `MenuPopup` (the popup has `MenuLayout` `Column`/`Row`/`Grid` for arrow-key navigation).
  - `MenuItem` emits `Activate`.
  - `MenuEvent { source, action: MenuAction }`, where `MenuAction` includes `Toggle`, `CloseAll` and `FocusRoot`.
  - `MenuFocusState` focuses the first or last item once the popup has spawned.
- A popup stays open only while one of its descendants has focus: loss of focus closes it, and Escape closes it and returns focus to the button. A popup must therefore contain a focusable entity.
- Two menus cannot be open at once unless one is the ancestor of the other.
— [menu.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/menu.rs)

**Popover**
- `popover` module: `Popover` positions popups and tooltips relative to an anchor. It takes a list of `PopoverPlacement { side: PopoverSide, align: PopoverAlign, .. }` and picks the first one that is not clipped by the window, otherwise "the least bad one". — [popover.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/popover.rs)

**Dialog and ModalDialog**
- `Dialog` with `ModalDialog` traps focus and is backed by a `ModalDialogBarrier`. Without `ModalDialog` it is a movable floating window, dragged by its `DialogDragHandle`.
- `RequestClose` propagates when the user clicks the barrier, presses Escape or clicks the close box.
- `DialogStack` orders the open dialogs.
— [dialog.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/dialog.rs), [modal.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/modal.rs)

**Tabs (new in 0.20)**
- `TabList`, `Tab` and `SelectedTab(Option<Entity>)`. It emits `ValueChange<Option<Entity>>`.
- `TabActivation::Manual` selects the focused tab on Enter/Space; `Automatic` selects it as soon as a navigation key moves focus.
- Arrow keys follow the orientation, plus Home/End. `InteractionDisabled` works on the whole strip or on single tabs.
— [tabs.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/tabs.rs), [Bevy 0.20 release notes "Headless Tab Widgets"](https://bevy.org/news/bevy-0-20/)

**TextInput**
- `TextInput` is "Editable text widget". It drives `bevy_text::EditableText` and supports:
  - selection, word and line movement, Home/End;
  - copy, cut and paste, with Cmd shortcuts on macOS;
  - `SelectAllOnFocus`;
  - IME through the `ImeSystems` sets (the IME candidate window follows the cursor).
  — [text_input.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/text_input.rs)
- `bevy_text` 0.20.1 provides `EditableText` (with `max_characters: Option<usize>`), `EditableTextFilter` (a per-character predicate) and `TextEditChange`, plus a readonly/static editability mode.
  - I found no placeholder, undo/redo or password-masking API (grep of bevy_text 0.20.1 src).
  - The 0.19 release notes listed these three as "currently unimplemented".
  — [bevy_text editing.rs](https://docs.rs/crate/bevy_text/0.20.1/source/src/editing.rs), [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- The OS clipboard requires the `system_clipboard` cargo feature; without it the clipboard is in-app only. — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/), [bevy docs/cargo_features.md](https://docs.rs/crate/bevy/0.20.1/source/docs/cargo_features.md)

**What is not in `bevy_ui_widgets` 0.20.1**
- No number input or stepper widget. The file list is button, checkbox, dialog, list, menu, modal, observe, popover, radio, scrollarea, scrollbar, slider, tabs and text_input.
  - The number input exists only in feathers (`FeathersNumberInput`).
  - Issue #25860 "Migrate `NumberInputValue` and `NumberInputRange` from feathers to bevy_ui_widgets" is closed (after the 0.20 cut, not in 0.20.1).
  - A "Stepper Widget" is still requested in issue #25706 (open).
  — [bevy_ui_widgets 0.20.1 src](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/), [#25860](https://github.com/bevyengine/bevy/issues/25860), [#25706](https://github.com/bevyengine/bevy/issues/25706)
- No gamepad code: no reference to `Gamepad` anywhere in the `bevy_ui_widgets` 0.20.1 sources. — [bevy_ui_widgets 0.20.1 src](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/)

**Example files at v0.20.1** (examples/ui/…)
- widgets/standard_widgets.rs ("Demonstrates use of core (headless) widgets in Bevy UI")
- widgets/standard_widgets_observers.rs
- widgets/vertical_slider.rs (vertical and horizontal sliders with snap behaviour and value labels)
- widgets/headless_tabs.rs
- widgets/tab_navigation.rs
- widgets/button.rs
- widgets/virtual_keyboard.rs
- widgets/feathers_gallery.rs, feathers_counter.rs and feathers_number_input.rs (these need the `bevy_feathers` feature)
- scroll_and_overflow/scroll.rs and scrollbars.rs ("Demonstrations of scrolling and scrollbars"), plus drag_to_scroll.rs, overflow*.rs
- navigation/directional_navigation.rs and directional_navigation_overrides.rs
- text/text_input.rs, multiple_text_inputs.rs, multiline_text_input.rs, editable_text_filter.rs and ime_support.rs
- ui_scaling.rs

There is no popover example: [#26865 "Headless Widgets: Popover Example"](https://github.com/bevyengine/bevy/issues/26865) is open.
— [GitHub tree v0.20.1](https://github.com/bevyengine/bevy/tree/v0.20.1/examples/ui), [bevy Cargo.toml example metadata](https://github.com/bevyengine/bevy/blob/v0.20.1/Cargo.toml)

### Inferences
- Most of an options screen comes straight from these widgets:
  - boolean settings: Checkbox styled as a switch;
  - enumerations of 2 to 5 values: RadioGroup, or a custom "◀ value ▶" cycler built from two `Button`s;
  - continuous values: Slider with `SliderStep`/`SliderPrecision`;
  - sections: TabList;
  - the "unsaved changes" prompt: ModalDialog;
  - the long page: ScrollArea plus Scrollbar.
- A dropdown (combo box) has to be assembled from MenuButton, MenuPopup and ListBox (or MenuItem) plus Popover. Because a popup stays open only while it holds focus, gamepad navigation inside it needs care.
- Every widget except text input expects the app to write state back, which suits a "settings model, then view" design: one `ValueChange` observer per setting writes to the settings resource, and a sync system re-inserts `SliderValue`/`Checked`. `is_final` separates live preview from committing, for example applying volume while dragging but saving on release.
- The game will have to build its own focus-follows-scroll (trigger `ScrollIntoView` on `FocusGained`) and its own gamepad mapping.

### Gaps
- I did not run the examples, so I have not checked their visual behaviour or confirmed that they build at the tag. The file list and headers were verified.
- I did not find whether the "experimental example" header is deliberate or a leftover; the 0.20 release notes do not state the crate's stability.

## Q2. bevy_feathers in 0.20

### Takeaway
`bevy_feathers` 0.20.1 is Bevy's styled, editor-oriented widget set, built on `bevy_ui_widgets` and BSN scenes. Its own docs say it is "deliberately not intended" for game UI and recommend copying and restyling it instead. It is behind the non-default `bevy_feathers` feature.

### Cited Findings
- Crate docs: "`bevy_feathers` is a collection of styled and themed widgets for building editors and inspectors… designed with a future Bevy Editor in mind… While it may be tempting to use this crate for your game's UI, it's deliberately not intended for that. We've opted for a clean, functional style, and prioritized consistency over customization… Consider copying this code into your own project, and refining the styles." — [bevy_feathers 0.20.1 lib.rs](https://docs.rs/crate/bevy_feathers/0.20.1/source/src/lib.rs)
- Controls in 0.20.1:
  - button, checkbox, radio, slider, toggle_switch
  - text_input and number_input (f32/f64/i32/i64 with drag-scrubbing, emitting `ValueChange<T>`)
  - select (a dropdown emitting `ValueChange<Entity>`), menu and a lazy menu
  - listview, scrollbar, dialog (modal and floating), disclosure_toggle
  - color_input, color_plane, color_slider, color_swatch, color_swatch_grid, color_wheel
  - virtual_keyboard
  - Containers: pane, subpane, group, flex_spacer.
  - Theme modules: `dark_theme`, `palette`, `tokens` and `theme`.
  — [bevy_feathers 0.20.1 src/controls](https://docs.rs/crate/bevy_feathers/0.20.1/source/src/controls/)
- Feathers widgets are "spawnable by inheriting [them] as a 'scene component'", meaning BSN. They were migrated to BSN in 0.19. — [toggle_switch.rs](https://docs.rs/crate/bevy_feathers/0.20.1/source/src/controls/toggle_switch.rs), [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- 0.20 added to feathers: Color Input, List View/Scrollbar, Dropdown Selection, Lazy Menu and number-input scrubbing. It also added contextual theming: `ThemeContext`, `SurfaceLevel::{Base, Higher, Highest, Floating}` and `SemanticToken` between `ThemeToken` and the colour lookup. — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- The 0.19 notes call BSN "hot off the presses… expect some rough edges and missing features". — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- Cargo feature: `bevy_feathers = ["bevy_internal/bevy_feathers", "bevy_ui_widgets"]`, described as "Feathers widget collection". It is not in the `ui` profile. — [bevy 0.20.1 Cargo.toml](https://docs.rs/crate/bevy/0.20.1/source/Cargo.toml)
- Development is active and editor-focused: "Feathers Testbed" tracking issues #26752, #26753, #26848–#26850, #26977 and #26978 were opened in Dec 2026. — [bevy issues, label A-UI](https://github.com/bevyengine/bevy/issues?q=label%3AA-UI)

### Inferences
- Feathers is not a fit as the shipped look of a game with its own art direction. It is a useful reference implementation: its number_input, select, toggle_switch and slider show how to style the headless widgets and are worth reading before building the game's own versions.
- Feathers' API is tied to BSN; a game kit written with `children![]` bundles cannot mix it in cleanly.

### Gaps
- I did not verify whether feathers widgets can be restyled enough for a game. The docs say customization was deprioritised.

## Q3. Focus and navigation in 0.20

### Takeaway
Bevy 0.20 has three navigation layers:
- **Focus:** `InputFocus`, `FocusGained`/`FocusLost`, `FocusedInput<M>` dispatch, `InputFocusVisible` and `AutoFocus`.
- **Tab order:** `TabGroup`/`TabIndex`/`TabNavigationPlugin`, with modal groups.
- **Directional (arrow keys / d-pad):** `DirectionalNavigationPlugin` plus `bevy_ui`'s `AutoDirectionalNavigation` and `AutoDirectionalNavigator`, which compute neighbours from screen positions.

The app must map arrow keys and the d-pad to directional navigation itself, and must map the gamepad "confirm" button to `Activate` or to a value change: the widgets only react to keyboard events.

### Cited Findings
**Focus**
- `bevy_input_focus` provides:
  - the `InputFocus` resource, with `set(entity, FocusCause)`, `clear()` and `from_entity`;
  - `IsFocusedHelper`;
  - the `FocusGained` and `FocusLost` events, with `FocusCause`;
  - the bubbling `FocusedInput<M>` event that delivers input to the focused entity;
  - `AcquireFocus`.
  The crate does not integrate with widgets itself. — [bevy_input_focus 0.20.1 lib.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/lib.rs), [gained_and_lost.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/gained_and_lost.rs)
- `InputDispatchPlugin` dispatches `KeyboardInput` and, with the `gamepad` feature, `GamepadButtonChangedEvent` to the focused entity as `FocusedInput<…>`. — [lib.rs lines ~335–360](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/lib.rs)
- `InputFocusVisible(pub bool)` decides whether to show the focus ring. Its docs note that "a console-style UI intended to be navigated with a gamepad may always have the focus indicator visible". `InputFocusPlugin` initialises it. — [lib.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/lib.rs)
- `AutoFocus` is a component that focuses an entity when it spawns. — [autofocus.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/autofocus.rs)

**Tab order**
- `TabIndex(i32)`: values ≥ 0 are tabbable in order, with ties broken by hierarchy order; values < 0 can only be focused directly.
- Tabbables must be descendants of a `TabGroup { order, modal }`. `TabGroup::new(order)` and `TabGroup::modal()` exist, and modal groups only tab within themselves.
- `NavAction` (Next, Previous, First, Last). The `TabNavigation` system parameter can be driven from an input-mapping framework.
- `TabNavigationPlugin` together with `InputDispatchPlugin` installs a Tab-key observer on the primary window.
— [tab_navigation.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/tab_navigation.rs)

**Directional navigation**
- `DirectionalNavigationMap` is a graph with up to 8 neighbours per entity, one per `CompassOctant`. Edges are set with `add_edge`, `add_symmetrical_edge`, `add_edges`, `add_looping_edges` and `block_edge`. The `DirectionalNavigation` system parameter navigates by octant. The module docs reject virtual cursors as "slow and frustrating". — [directional_navigation.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/directional_navigation.rs)
- `bevy_ui::auto_directional_navigation::AutoDirectionalNavigation` is a marker component. Its `respect_tab_order` field is "currently unused". The `AutoDirectionalNavigator` system parameter uses the manual map's override edges first, then automatic screen-position navigation. `AutoNavigationConfig { min_alignment_factor, .. }` tunes it; the docs suggest 0.5 or more for grids. — [bevy_ui auto_directional_navigation.rs](https://docs.rs/crate/bevy_ui/0.20.1/source/src/auto_directional_navigation.rs), [directional_navigation.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/directional_navigation.rs)
- The v0.20.1 example `navigation/directional_navigation.rs`:
  - adds `DirectionalNavigationPlugin` and sets `InputFocusVisible(true)` and `AutoNavigationConfig`;
  - defines its own `ActionState`, mapping ArrowUp/Down/Left/Right and Enter, and the gamepad DPadUp/Down/Left/Right and South buttons, to navigation actions;
  - applies those actions itself.
  — [examples/ui/navigation/directional_navigation.rs @ v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/ui/navigation/directional_navigation.rs)

**How widgets react to keys**
- Widgets consume keys through `FocusedInput<KeyboardInput>` and stop propagation for the keys they handle:
  - Slider: Left/Right/Home/End.
  - RadioGroup: all four arrows, Home and End.
  - Menu and ListBox: arrows, Home/End, Enter/Space.
  - Tabs: arrows on their axis.
  - TextInput: all four arrows and many other keys.
  — [slider.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/slider.rs), [radio.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/radio.rs), [menu.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/menu.rs), [tabs.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/tabs.rs), [text_input.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/text_input.rs)

### Inferences
- How keyboard-only and gamepad users move through a settings form:
  - Tab/Shift-Tab moves linearly through `TabIndex` order. This already works in the game's kit.
  - Up/Down move between rows through directional navigation, which the app must wire. Driving it from a global key system would conflict with widgets that consume arrows: the slider's Left/Right, the radio group's four arrows and the text input. The navigation input must therefore go through `FocusedInput` bubbling, so a widget that consumed the key stops it, or must skip arrows the focused widget owns.
  - On a gamepad, the d-pad or left stick drives `AutoDirectionalNavigator::navigate`. Left/Right on a focused slider should trigger `SetSliderValue { change: RelativeStep(±1) }`, and South should trigger `Activate` or a toggle.
  - Since the slider ignores Up/Down, a vertical settings list can use Up/Down for row navigation and Left/Right for changing values without conflict, as long as radio groups are replaced by a Left/Right "cycler" (radio groups also consume Up/Down).
- A modal "discard changes?" dialog should use `TabGroup::modal()`. Inactive tab panels should be despawned or excluded rather than set to `Display::None`; see the pitfall below.

### Gaps
- I did not verify whether `AutoDirectionalNavigation` skips nodes that are clipped out of a scroll area or hidden with `Display::None`.
- I did not verify whether stick deadzone or repeat handling exists in 0.20; the example handles only the d-pad.

## Q4. Text size and global UI scaling (accessibility)

### Takeaway
0.20 has two global knobs, both live resources:
- `UiScale(f32)` multiplies every fixed `Val::Px` value and the font sizes.
- `RemSize(f32)`, the root font size, drives `FontSize::Rem`, `Val::Rem` and `LetterSpacing::Rem`. Since 0.20 the default font size is `rem(1)`.

A "text size" accessibility slider can therefore change `RemSize` and leave layout `Px` alone, and a "UI scale" slider can change `UiScale`. Both apply when the resource is written.

### Cited Findings
- `UiScale(pub f32)` is a resource, default 1.0, described as "A multiplier to fixed-sized UI values. **Note:** This will only affect fixed UI values like `Val::Px`." — [bevy_ui 0.20.1 lib.rs](https://docs.rs/crate/bevy_ui/0.20.1/source/src/lib.rs)
- `TextFont::font_size` "is multiplied by the window scale factor and `UiScale`… then rounded to the nearest pixel." The docs warn: "A new font atlas is generated for every combination of font handle and scaled font size which can have a strong performance impact." — [bevy_text 0.20.1 text.rs](https://docs.rs/crate/bevy_text/0.20.1/source/src/text.rs)
- `FontSize` variants: `Px`, `Vw`, `Vh`, `VMin`, `VMax` and `Rem`. `RemSize(pub f32)` is "The root font size, in logical pixels. `Rem` units always resolve against this one global resource, including `FontSize::Rem`, `LetterSpacing::Rem` and `Val::Rem`." — [bevy_text 0.20.1 text.rs](https://docs.rs/crate/bevy_text/0.20.1/source/src/text.rs)
- 0.20 added `Val::Em` (resolved from an `EmSize` component, derived from `TextFont`; propagating it down the hierarchy is left to the app) and `Val::Rem`. The default font size changed from `px(20)` to `rem(1)`, "so text scales when `RemSize` changes". — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- The `ui_scaling.rs` example (v0.20.1) changes `UiScale` at runtime with ArrowUp/ArrowDown, through a small interpolating `TargetScale` helper. That shows live changes work. — [examples/ui/ui_scaling.rs @ v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/ui/ui_scaling.rs)
- Text is laid out with Parley since 0.19, replacing cosmic_text. — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)

### Inferences
- Recommended split for the options screen: "Interface scale" writes `UiScale`, scaling everything sized in `Px`; "Text size" writes `RemSize`, which only affects things sized in `Rem` or `Em`.
- The theme should express font sizes, and the row heights that must grow with text, in `Rem`, because the current kit uses code values in px (theme.rs).
- Each distinct scaled font size creates a font atlas, so a continuous slider that is dragged creates many. Use discrete steps, for example 90–150 % in 10 % steps, and apply the change when `is_final` is true.

### Gaps
- I did not verify whether `UiScale` and window scale factor changes trigger a re-layout of `Rem`-based sizes in the same frame, or whether old font atlases are freed.

## Q5. Ecosystem UI crates and Bevy 0.20 (crates.io API, checked 2026-12-22)

### Takeaway
Of the crates named in the brief, only these support Bevy 0.20:
- **bevy_egui 0.43.x**: an immediate-mode debug or tool UI.
- **bevy-inspector-egui 0.38.0**: an inspector.
- **bevy_hui 0.8.0**: HTML-like templates.

These do not support 0.20:
- **bevy_lunex**: latest supports 0.19.
- **bevy_cobweb_ui**: latest supports 0.17.
- **haalka**: latest supports 0.18.
- **sickle_ui** and **bevy_quill**: latest support 0.14; both are abandoned.
- **quill**: an unrelated crate with no Bevy dependency.

Notable 0.20 crates outside the list:
- bevy_flair (CSS styling of bevy_ui)
- bevy_gooey (game widgets and gamepad navigation on the headless widgets; self-declared "vibe coded")
- bevy-egui-kbgp (keyboard and gamepad navigation for egui)
- a long tail of crates with little adoption

### Cited Findings
| Crate | Latest (date) | Bevy dependency of latest | Licence | Kind | Source |
|---|---|---|---|---|---|
| bevy_egui | 0.43.2 (2026-12-11); 0.43.0 on 2026-10-09 | bevy_app/bevy_ecs ^0.20.0, egui ^0.36 | MIT | egui integration; immediate mode; debug/tools | [crates.io](https://crates.io/crates/bevy_egui) |
| bevy-inspector-egui | 0.38.0 (2026-10-17) | bevy ^0.20.0, bevy_egui ^0.43.0 | MIT OR Apache-2.0 | debug inspector | [crates.io](https://crates.io/crates/bevy-inspector-egui) |
| bevy_hui | 0.8.0 (2026-10-11) | bevy ^0.20 | MIT OR Apache-2.0 | pseudo-HTML templates for bevy_ui, hot reload; "No widgets, no themes" | [crates.io](https://crates.io/crates/bevy_hui) |
| bevy_lunex | 0.7.0 (2026-08-31) | bevy_app/bevy_ecs ^0.19 → **no 0.20 release** | MIT OR Apache-2.0 | retained layout engine | [crates.io](https://crates.io/crates/bevy_lunex) |
| bevy_cobweb_ui | 0.22.2 (2026-01-14) | bevy ^0.17 → **no 0.20** | MIT OR Apache-2.0 | COB scene files and widgets | [crates.io](https://crates.io/crates/bevy_cobweb_ui) |
| haalka | 0.7.1 (2026-02-11) | bevy_ui ^0.18 → **no 0.20** | MIT OR Apache-2.0 | signals-based reactive UI | [crates.io](https://crates.io/crates/haalka) |
| sickle_ui | 0.4.0 (2024-10-03) | bevy ^0.14 → **abandoned** | MIT OR Apache-2.0 | widget library | [crates.io](https://crates.io/crates/sickle_ui) |
| bevy_quill | 0.1.7 (2024-08-13) | bevy ^0.14 → **abandoned**; its author's ideas went into bevy_ui_widgets and feathers (not verified) | MIT OR Apache-2.0 | reactive UI | [crates.io](https://crates.io/crates/bevy_quill) |
| quill | 0.2.0 (2025-08-04) | no Bevy dependency (an unrelated crate) | Apache-2.0 | — | [crates.io](https://crates.io/crates/quill) |
| bevy_flair | 0.9.0 (2026-10-14) | bevy_app/bevy_ecs ^0.20.0 | MIT OR Apache-2.0 | CSS stylesheets for bevy_ui (hover/active, transitions); has a "game_menu" example; about 7.3k downloads in 90 days | [crates.io](https://crates.io/crates/bevy_flair) |
| bevy_gooey | 0.66.0 (2026-11-28) | bevy ^0.20.0 | MIT OR Apache-2.0 | "a skin, ready-made game widgets… and keyboard and gamepad navigation, on Bevy's own headless widgets"; gallery has "settings in tabs, a list that scrolls to follow focus"; README warns "Vibe Coded… covered by tests rather than a line-by-line human review" | [crates.io](https://crates.io/crates/bevy_gooey) |
| bevy-egui-kbgp | 0.31.0 (2026-10-09) | bevy ^0.20, bevy_egui ^0.43 | MIT/Apache-2.0 | keyboard and gamepad navigation for egui | [crates.io](https://crates.io/crates/bevy-egui-kbgp) |
| bevy_immediate | 0.9.0 (2026-10-09) | dev-dep bevy ^0.20.0; runtime via bevy_immediate_core/_ui (not inspected) | MIT | immediate-mode API over bevy_ui | [crates.io](https://crates.io/crates/bevy_immediate) |
| bevy_simple_text_input | 0.15.0 (2026-06-19) | bevy ^0.19.0 → no 0.20 | MIT OR Apache-2.0 | text input (superseded by the built-in) | [crates.io](https://crates.io/crates/bevy_simple_text_input) |
| bevy_ui_text_input | 0.7.0 (2026-01-29) | bevy ^0.18 → no 0.20 | MIT OR Apache-2.0 | text input | [crates.io](https://crates.io/crates/bevy_ui_text_input) |
| bevy_pretty_nice_menus | 0.8.0 (2026-12-20) | bevy ^0.20 | MIT OR Apache-2.0 | menu-stack abstraction; 41 downloads in 90 days | [crates.io](https://crates.io/crates/bevy_pretty_nice_menus) |
| bevy_ui_kit | 0.2.0 (2026-10-22) | bevy_ui =0.20.0 (exact pin) | MIT OR Apache-2.0 | style-free scroll areas with draggable scrollbar | [crates.io](https://crates.io/crates/bevy_ui_kit) |

- bevy_egui's README lists desktop and web, clipboard, multiple windows and AccessKit support. Its usage example pins `bevy = "0.20.0"`, `bevy_egui = "0.43.2"`. — [bevy_egui README on crates.io](https://crates.io/crates/bevy_egui)
- bevy_hui's compatibility table: bevy 0.20 → bevy_hui 0.8, 0.19 → 0.7, 0.18 → 0.6. Interaction styles need its `picking` feature. — [bevy_hui README](https://crates.io/crates/bevy_hui)
- A crates.io search (updated since 2026-09, depends on bevy 0.20) also turned up many small or new UI crates with tens to a few hundred downloads in 90 days: bevy_pf (XAML-like), neko-maid (HTML/CSS templates), bevy_markup, bevue, bevy-react, superui, solite, dodai-bevy, bevy_rui, bevy_hammer_ui and bevy_wings. The game already has `bevy_egui-0.43.1` in its cargo registry cache, presumably as a dependency of something else. I did not check what. — [crates.io search API](https://crates.io/search?q=bevy%20ui)

### Inferences
- For a shipped, art-directed game UI, no mature third-party crate supports 0.20 and offers more than the built-in headless widgets.
  - bevy_egui and the inspector are debug and tool UI (immediate mode, egui look, separate render pass). They suit the debug overlay, not the options screen.
  - bevy_flair is the most adopted 0.20 option for a styled game UI, but it solves styling (CSS files) rather than widgets or navigation, and it adds a stylesheet layer next to the kit's `UiTheme`.
  - bevy_gooey targets this exact problem (settings tabs, focus-following scroll, gamepad legend) on the same headless widgets. It is young, its releases are very frequent (0.51 → 0.66 within November) and its README says it is AI-generated without line-by-line human review: read it, do not depend on it.
- The ecosystem's lag of one or two Bevy versions (lunex, cobweb, haalka) makes any UI framework dependency a risk to Bevy upgrades. The built-in widgets move with Bevy.
- All the 0.20-compatible crates listed are MIT or Apache-2.0 (or both), compatible with a private or future open-source repo.

### Gaps
- I did not check bevy_immediate's runtime crates (bevy_immediate_core and bevy_immediate_ui) for their bevy requirement.
- I did not verify GitHub main branches of lunex, cobweb_ui or haalka for unreleased 0.20 ports; this table covers crates.io releases only.

## Q6. Pitfalls reported for 0.20 UI (github.com/bevyengine/bevy issues)

### Takeaway
Known 0.20 problems that matter for an options screen:
- Tab navigation stops on controls inside a `Display::None` subtree, such as hidden tab panels.
- `ScrollIntoView` only reaches the nearest `ScrollArea`, and focus changes do not trigger it.
- Text in `EditableText` jumps vertically on each key (0.20.1).
- `TextEditChange` has no `is_final`.
- Drag capture is incomplete for scrollbars.
- Readonly text inputs hide their selection.

### Cited Findings
- **#26268 (open)** "Tab navigation stops on focusable entities inside a Display::None subtree". Reported on 0.20.0 and main on 2026-10-21; labelled C-Bug and S-Ready-For-Implementation. The 0.20.1 `tab_navigation.rs` checks `InheritedVisibility` but not `Display::None`. — [#26268](https://github.com/bevyengine/bevy/issues/26268), [tab_navigation.rs](https://docs.rs/crate/bevy_input_focus/0.20.1/source/src/tab_navigation.rs)
- **#26133 (closed 2026-10-26)** "ScrollIntoView should act on any overflow: scroll ancestor, all of them, not only the nearest ScrollArea". It also notes that `ScrollArea` is "effectively an opt-in for wheel events". The 0.20.1 source still looks only for the nearest `ScrollArea` ancestor, so the change is on main and not in 0.20.1 (inferred from the source). — [#26133](https://github.com/bevyengine/bevy/issues/26133), [scrollarea.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/scrollarea.rs)
- **#26718 (closed 2026-12-02)** "UI text jumps up and down at every key". Reported against 0.20.1 on Windows with an `EditableText` + `TextInput`. The earlier fix (#25948) only added a 0.001 tolerance. The fix is on main; I could not verify whether it is in a 0.20.x release. — [#26718](https://github.com/bevyengine/bevy/issues/26718)
- **#26500 (open)** "`TextEditChange` should have an `is_final` field like `ValueChange` does". The current workaround is your own Enter-key and focus-loss observers. — [#26500](https://github.com/bevyengine/bevy/issues/26500)
- **#25705 (closed 2026-09-15)** "Update slider / scrollbar / number_input to use pointer capture". Only the Slider box is ticked; Scrollbar and FeathersNumberInput are not. — [#25705](https://github.com/bevyengine/bevy/issues/25705)
- **#27086 (open, 2026-12-18)** "Readonly text inputs don't show selection range". Readonly mode uses the unfocused colour. — [#27086](https://github.com/bevyengine/bevy/issues/27086)
- Other text input issues:
  - #25041 (open): `EditableText` stops accepting keyboard input after a screenshot or screen recording on macOS.
  - #25341 (open): no soft keyboard on Android web.
  - #25340 (closed): copy and paste on web.
  - #24997 (closed): select-all/copy shortcuts with non-Latin keyboard layouts.
  - #24894 (open): more powerful filters.
  - #26123 (open): a number input given its value twice shows the text twice.
  — [#25041](https://github.com/bevyengine/bevy/issues/25041), [#25341](https://github.com/bevyengine/bevy/issues/25341), [#25340](https://github.com/bevyengine/bevy/issues/25340), [#24997](https://github.com/bevyengine/bevy/issues/24997), [#24894](https://github.com/bevyengine/bevy/issues/24894), [#26123](https://github.com/bevyengine/bevy/issues/26123)
- **#25365 (open)** "UI leaves stale rendered content after despawning and replacing a Feathers UI scene". — [#25365](https://github.com/bevyengine/bevy/issues/25365)
- **#26218 (open)** "Linear alpha blending in bevy_ui makes things look incorrect". Relevant to semi-transparent menu panels. — [#26218](https://github.com/bevyengine/bevy/issues/26218)
- 80 A-UI issues were opened between 2026-09-15 and 2026-12-22, many of them for the Feathers testbed. — [GitHub search](https://github.com/bevyengine/bevy/issues?q=is%3Aissue+label%3AA-UI+created%3A%3E2026-09-15)

### Inferences
- For a tabbed settings screen: spawn only the active panel (despawn the others on tab change), or give hidden controls a negative `TabIndex`. Do not rely on `Display::None`.
- For a long scrolling page: add a `FocusGained` observer that triggers `ScrollIntoView` on the newly focused row, with `ScrollArea` on the scroll container. Without it, keyboard and gamepad users tab past the visible area.
- For numeric text fields (FOV, render distance typed by hand): commit on Enter or focus loss yourself, because of #26500.

### Gaps
- Searching for issues about directional navigation, UiScale or IME after 0.20 found nothing beyond the items above; there may be issues that use other wording.
- I did not check which of the closed fixes, if any, were backported into 0.20.1. Only #26133 was compared against the source.
