# Client UI for an in-game command line (and later chat) in Bevy 0.20.1, and how to test the command system headless

Scope: the command input, its feedback and its tests on the client (`game_client`), grounded in
Bevy 0.20.1's sources and this repository. The server side (parser, permissions, protocol) is
covered by other notes; it appears here only where the UI or the tests depend on it.

Source paths used below:

- `REG` = `C:\Users\Ctuto\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\`
- `REPO` = `D:\Developpment\voxel-mmo\`

Nothing was compiled or run; every Bevy behaviour below is read from the 0.20.1 sources, with
the line numbers given. Statements marked "Inference" are design reasoning, not facts read in a
source.

## 1. How Bevy 0.20.1's `TextInput` / `EditableText` handle keys, focus, programmatic text and IME, and how to intercept keys before (or after) the widget

### Takeaway
The widget's keyboard handler is a **global** observer of `FocusedInput<KeyboardInput>`; global
observers always run before entity-scoped ones at each hop, and their order among themselves is
unspecified (an `EntityHashMap`). So you cannot reliably run "before" the widget; instead attach
an **entity observer on the console field**, which deterministically runs after the widget at the
same hop and still sees every key (Enter, Tab, Up/Down, Escape), then override what the widget
queued (clear `pending_edits`, set the text). Enter and Tab are not consumed by a one-line field;
Up/Down are consumed (propagation stopped, but the same-hop entity observer still runs); Escape
blurs the field and keeps bubbling.

### Cited Findings

**Key mapping in the widget (`bevy_ui_widgets` 0.20.1, `text_input.rs`)**
- The handler `on_focused_keyboard_input` is an observer of `On<FocusedInput<KeyboardInput>>` that acts only when the hop's `focused_entity` is a `TextInput` with `EditableText` — [REG/bevy_ui_widgets-0.20.1/src/text_input.rs:114-130](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- It is registered with `app.add_observer(on_focused_keyboard_input)`, i.e. a global observer — [text_input.rs:767-768](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- Any key that queues an edit sets `should_propagate = false` (the `queue_edit` closure), then `keyboard_input.propagate(should_propagate)` at the end — [text_input.rs:162-172, 263](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- **Up/Down** without modifiers queue `TextEdit::Up(shift)` / `TextEdit::Down(shift)` (consumed); Ctrl+Up/Down queue `ScrollByLines` on non-Mac — [text_input.rs:223-226](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- **Escape** queues `CollapseSelection`, calls `input_focus.clear()` on press, and deliberately keeps propagating: "Escape belongs to the surrounding context (close a dialog, cancel, back out) -- collapse and blur, but do NOT consume … `InputFocus` is already cleared by the time ancestors see it; check `original_event_target()`" — [text_input.rs:237-247](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs); Bevy's own test `escape_blurs_field_and_propagates_to_window` checks both — [text_input.rs:1125-1177](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- **Characters**: `(NONE | SHIFT, Key::Character(_) | Key::Unidentified(_)) | (NONE, Key::Space)` insert `KeyboardInput::text` only when it is `Some` and non-empty — [text_input.rs:248-254](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- **Enter** inserts `"\n"` only when `allow_newlines`; otherwise it falls to `_ => { // Ignore and propagate to allow for tab navigation and submit actions. }` — [text_input.rs:255-261](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs). `allow_newlines` defaults to `false`, `visible_lines` to `Some(1.)` — [REG/bevy_text-0.20.1/src/editing.rs:159-176](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs)
- **Tab** is not matched by the widget (falls to `_`, propagates) — [text_input.rs:174-261](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs). At the window, `TabNavigationPlugin` installs `handle_tab_navigation` as an **entity observer on the window** (`commands.entity(window).observe(handle_tab_navigation)`); on Tab it moves focus to the next `TabIndex` and, when the focused entity has no `TabGroup`, logs `warn!("Tab navigation error: {e}")` and still moves focus — [REG/bevy_input_focus-0.20.1/src/tab_navigation.rs:417, 427-462](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input_focus-0.20.1/src/tab_navigation.rs). This repository adds `TabNavigationPlugin` because `DefaultPlugins` lacks it — [REPO/crates/game_client/src/ui.rs:15-19](file:///D:/Developpment/voxel-mmo/crates/game_client/src/ui.rs)
- Modifiers are read from `ButtonInput<Key>` (logical), not `ButtonInput<KeyCode>` — [text_input.rs:125, 145-148](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- **IME**: while `editable_text.is_composing()`, the handler calls `propagate(false)` and returns, so "all keyboard input (including Tab) belongs to the IME" — [text_input.rs:132-139](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs). `is_composing` is documented for exactly this: "Some behavior (e.g. "submit on Enter") may want to be suppressed while the IME is active" — [editing.rs:295-301](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs). IME `Preedit`/`Commit` messages become `ImeSetCompose`/`ImeCommit` edits in `PreUpdate`; the window's `ime_enabled` follows the focused editable field; the candidate window follows the caret — [text_input.rs:506-650, 773-803](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs). Focus loss clears the composition and collapses the selection — [text_input.rs:667-675](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)

**Observer order and propagation (`bevy_ecs` 0.20.1)**
- For an entity event, `trigger_entity_internal` runs **all global observers first**, then the observers scoped to the target entity — [REG/bevy_ecs-0.20.1/src/event/trigger.rs:179-226](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ecs-0.20.1/src/event/trigger.rs)
- Propagating events call `trigger_entity_internal` again at **every hop**, so global observers run once per hop; `propagate` is checked only **between** hops — [trigger.rs:280-330](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ecs-0.20.1/src/event/trigger.rs)
- Global observers are stored in `ObserverMap = EntityHashMap<ObserverRunner>`, i.e. no defined order between two global observers — [REG/bevy_ecs-0.20.1/src/observer/centralized_storage.rs:119-127, 148](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ecs-0.20.1/src/observer/centralized_storage.rs)
- `FocusedInput` is `#[entity_event(propagate = WindowTraversal, auto_propagate)]`; it bubbles up `ChildOf` and then to the window — [REG/bevy_input_focus-0.20.1/src/lib.rs:187-275](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input_focus-0.20.1/src/lib.rs). The hop's `focused_entity` is rewritten at each hop, the origin stays in `original_event_target()` — [text_input.rs:1152-1156](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- `dispatch_focused_input::<KeyboardInput>` runs in `PreUpdate`, set `InputFocusSystems::Dispatch`, after `InputSystems`, and triggers through `commands.trigger(...)` (so the observers run when those commands apply); with no focused entity the event goes to the primary window; a despawned focus is cleared — [lib.rs:335-358, 394-433](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input_focus-0.20.1/src/lib.rs)

**Focus**
- `InputFocus::set(entity, cause)` and `clear()` take effect immediately and record the change; `from_entity` drops buffered changes ("mostly useful for tests") — [lib.rs:109-160](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input_focus-0.20.1/src/lib.rs)
- `AutoFocus` sets focus in its `on_add` hook (`FocusCause::Auto`), i.e. when the spawn command applies — [REG/bevy_input_focus-0.20.1/src/autofocus.rs:23-30](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input_focus-0.20.1/src/autofocus.rs)
- `PointerFocusPlugin` triggers a bubbling `AcquireFocus` on the pressed entity; only `acquire_focus_tab_index` takes it (a `TabIndex` entity), otherwise it reaches the window, which clears the focus ("click outside to unfocus") — [REG/bevy_input_focus-0.20.1/src/pointer_focus.rs:24-105](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input_focus-0.20.1/src/pointer_focus.rs). `PointerFocusPlugin` and `TextInputPlugin` are in `UiWidgetsPlugins`, which `DefaultPlugins` includes — [REG/bevy_ui_widgets-0.20.1/src/lib.rs:89-108](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/lib.rs); [REG/bevy_internal-0.20.1/src/default_plugins.rs:16-18, 100](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_internal-0.20.1/src/default_plugins.rs)
- The repository's pitfall: "A click focuses only a `TabIndex` entity … Text fields without `TabIndex` could never be typed into (found by the owner on the real game, 2026-12-12)" — [REPO/docs/PITFALLS.md:42-44](file:///D:/Developpment/voxel-mmo/docs/PITFALLS.md); the form fields carry `TabIndex(0)` for that reason — [REPO/crates/game_client/src/menu/create.rs:79-81](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/create.rs)

**Setting text programmatically (history recall)**
- `EditableText::new(text)` does `editor.set_text(...)` then queues `TextEdit::TextEnd(false)`; `clear()` does `set_text("")`, clears `pending_edits` and `pending_paste`, queues `TextStart(false)` — [editing.rs:181-186, 284-293](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs). There is no "set text" `TextEdit` variant (variants listed at [REG/bevy_text-0.20.1/src/text_edit.rs:30-213](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/text_edit.rs)).
- `max_characters` is not enforced by `set_text` ("Does not stop setting a string longer than the maximum using `set_text`") — [editing.rs:145-149](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs)
- Edits apply in `PostUpdate` (`apply_text_edits`), which triggers `TextEditChange` when the editor's generation changed (also for cursor moves) — [editing.rs:337-377](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs)
- The repo's `game/menu fill` already uses `editable.editor.set_text(&fill.text)` after a length check — [REPO/crates/game_client/src/debug/remote/menu.rs:135-150](file:///D:/Developpment/voxel-mmo/crates/game_client/src/debug/remote/menu.rs)

### Inferences
- **Intercepting**: put the console's key handler as an **entity observer on the field** (`commands.entity(field).observe(...)`), not as another global observer. It runs after the widget's global observer at the first hop (deterministic per trigger.rs:191-226), sees Up/Down although the widget stopped propagation (propagation is checked only between hops), and sees Enter/Tab/Escape. For history recall, do what `clear()` does: `editor.set_text(entry)`, `pending_edits.clear()` (drops the `TextEdit::Up/Down` the widget just queued), `queue_edit(TextEdit::TextEnd(false))`. Because it clears what the widget queued, it is correct whichever ran first. A second **global** observer (the `submit_on_enter` style of create.rs:219-246, guarded by `event_target() == focused_entity`) is fine for Enter (not consumed) but not for Up/Down: if it ran before the widget, the widget's `Up` would apply after the recalled text and move the caret to the start.
- **Enter**: submit only when `!editable_text.is_composing()` (the widget stops propagation while composing, but a same-hop entity observer still runs), `state == Pressed`, `!repeat`. Match `KeyCode::Enter | KeyCode::NumpadEnter` (or `Key::Enter`): `create.rs:232` checks only `KeyCode::Enter`, so the numpad's Enter does not submit the form today (worth a note for the console).
- **Tab**: handle completion in the field's entity observer and call `propagate(false)`, otherwise `handle_tab_navigation` at the window moves the focus out of the console (and, without a `TabGroup` ancestor, logs a warning on every Tab, tab_navigation.rs:451-460).
- **Escape**: do not rely on `InputFocus` to know the console was open in the frame of the Escape: the widget clears it during dispatch. Track the console's state explicitly (PITFALLS §3) and consume Escape for the pause (see question 2).
- **Opening key not typed**: run the opener after `InputFocusSystems::Dispatch` (an `.after` edge gets an automatic sync point, so this frame's `FocusedInput` already went to the window) and set the initial text explicitly (`""` for T, `"/"` for slash). Then the opening key is never inserted by the widget, whatever the layout. OS key repeats of a held T after opening would still be typed (`repeat` presses carry `text`); inference: acceptable, or ignore inserts while the opening key is still held.
- **Bound**: give the field `max_characters` (the server's command length bound), and also bound recalled history entries, since `set_text` bypasses `max_characters`.

### Gaps
- Whether parley's `PlainEditor` (used through `EditableText::editor`) exposes a byte-range selection that could highlight the failing argument inside the field was not verified (parley sources not read).
- `TextInputPlugin` needs `bevy_text`'s `FontCx`/`LayoutCx`/`Clipboard` resources for `apply_text_edits` (editing.rs:338-348); which plugin set a headless test must add to see `value()` change (rather than `pending_edits`) was not verified. Bevy's own tests avoid it by asserting on `pending_edits` (text_input.rs:838-875).

## 2. How this repository builds text fields and gates player input; where the command line opens and how it interacts with pause, F4 free camera and F3 chords

### Takeaway
The repo already has the pieces: `UiField` + `TextInput` + `TabIndex(0)` + `EditableText` fields,
Enter submission through `FocusedInput<KeyboardInput>` with a once-per-visit guard, a
`PlayerControls` run condition that turns gameplay input off while a text field is focused, and
an Escape order (chords → pause → free camera). The console is the **first text field in game**,
and the current pause test does not exercise the real Escape path through `TextInput`: the
console must own its state, consume its Escape before `toggle_pause`, keep controls off while
open (focused or not), and not open while the F4 free camera is on.

### Cited Findings

**Text fields**
- `field()` spawns `Node` + `UiField { name }` + `TextInput` + `TabIndex(0)` + `EditableText { max_characters, ..EditableText::new(initial) }` + `TextCursorStyle` + font/colours; `AutoFocus` on the first field; `EditableTextFilter` for digits — [REPO/crates/game_client/src/menu/create.rs:58-137](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/create.rs). Same pattern for the multiplayer fields — [REPO/crates/game_client/src/menu/multiplayer.rs:160-162](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/multiplayer.rs)
- Enter submits via a global observer of `FocusedInput<KeyboardInput>`, run "once, at the field itself" (`input.event_target() != input.focused_entity` returns), `KeyCode::Enter`, pressed, not a repeat — [create.rs:218-246](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/create.rs); multiplayer the same — [multiplayer.rs:537](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/multiplayer.rs)
- Once-per-visit guard written at once in the observer (`Submitted`), because "Enter and a click in one frame create one world, not two" — [create.rs:35-38, 173-181](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/create.rs); rule in [REPO/docs/PITFALLS.md:31-33](file:///D:/Developpment/voxel-mmo/docs/PITFALLS.md)

**Input gate**
- `PlayerControls::active() = camera_attached() && !paused() && !typing()`, where `typing()` is "the focused entity has `EditableText`"; the doc says a `TextInput` "consumes its keys for the text, but Bevy's `ButtonInput<KeyCode>` still sees them pressed, so typing "w" would also walk" — [REPO/crates/game_client/src/player/input_gate.rs:1-67](file:///D:/Developpment/voxel-mmo/crates/game_client/src/player/input_gate.rs). Every gameplay key/mouse reader must run under `player_controls_active` — [REPO/crates/game_client/AGENTS.md:41](file:///D:/Developpment/voxel-mmo/crates/game_client/AGENTS.md)

**Pause and Escape**
- `toggle_pause` runs in `PreUpdate` `.after(InputSystems).after(crate::debug::chord::read_chords)`, reads `ButtonInput<KeyCode>::just_pressed(Escape)`, and does nothing if the free camera is on or `controls.typing()` — [REPO/crates/game_client/src/menu/pause.rs:69-115](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/pause.rs). It has no ordering edge with `InputFocusSystems::Dispatch` (same lines).
- The pause test of "while typing" inserts `InputFocus::from_entity(field)` on a bare `EditableText` with no `TextInputPlugin`, no dispatch and no window, and presses Escape on `ButtonInput` only — [REPO/crates/game_client/src/menu/pause/tests.rs:107-147](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/pause/tests.rs)
- `Pause` is a `SubStates` of `ClientPhase::InGame`; opening it releases the cursor and forgets the aimed block — [pause.rs:38-48, 83-90](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/pause.rs)

**F3 chords and F4 free camera**
- `read_chords` reads `KeyboardInput` messages in `PreUpdate` after `InputSystems` and `reset`s in `ButtonInput<KeyCode>` every key pressed while F3 is held ("swallowing") so gameplay needs no check; it does not look at text focus — [REPO/crates/game_client/src/debug/chord.rs:1-84](file:///D:/Developpment/voxel-mmo/crates/game_client/src/debug/chord.rs). F3+T is the toon preset chord — [REPO/crates/game_client/src/debug.rs:145](file:///D:/Developpment/voxel-mmo/crates/game_client/src/debug.rs)
- The free camera's `toggle` reads `ButtonInput<KeyCode>` (F4, and Escape when on); Bevy's `FreeCameraPlugin` moves with W/A/S/D/E/Q read from the keys, and nothing in `free_camera.rs` gates it on text focus — [REPO/crates/game_client/src/debug/free_camera.rs:1-13, 116-124](file:///D:/Developpment/voxel-mmo/crates/game_client/src/debug/free_camera.rs)
- `ButtonInput` has `reset(input)` and `reset_all()` (clear pressed and just-pressed without a release) — [REG/bevy_input-0.20.1/src/button_input.rs:234-250](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_input-0.20.1/src/button_input.rs)

**Reference behaviour (Minecraft)**
- "By default, players can press T … By default, the / key opens the chat with a `/` already present"; Up/Down recall recently sent messages; Tab autocompletes and cycles through a list; "The last 100 chat messages are stored"; recent messages show on the HUD "for 3 seconds by default" — [Minecraft Wiki, Chat](https://minecraft.wiki/w/Chat)

### Inferences
- **Console state, explicit**: a `Console { Closed, Open }` sub-state of `ClientPhase::InGame` (like `Pause`), so it exists only in game and closes with the session. `PlayerControls::active()` gains `&& !console_open()`: a click on the 3D view while the console is open sends `AcquireFocus` to the window, which clears the focus (pointer_focus.rs), and `typing()` alone would then give the keys back while the console is still on screen. Either refocus the field on that `FocusLost` or close the console; Minecraft keeps chat open (inference: refocus).
- **Opening**: T (physical `KeyCode::KeyT`, like the rest of the client's bindings) opens empty; `/` opens with `"/"`. Match `/` on the **logical** key (`Key::Character("/")`): on AZERTY (the owner's layout per the `game/key` doc) `/` is Shift+`:` on another physical key, so a `KeyCode::Slash` binding would not be where the label is. Bindings belong in `client.ron` (INV-22), not as `const`s. Open only when `Pause::Running`, camera attached (no free camera: it reads W/A/S/D from `ButtonInput` regardless of focus) and F3 not held (F3+T is a chord; `read_chords` already resets T while F3 is held, so an opener reading `ButtonInput<KeyCode>` after `read_chords` never sees it). Opening releases the cursor (as `OnEnter(Pause::Paused)` does), so typing never fights the grab.
- **Swallow keys while open**: a `PreUpdate` system after `read_chords` and before `toggle_pause` that, while `Console::Open`, does `ButtonInput<KeyCode>::reset_all()` after reading Escape. This follows the chord reader's pattern and also protects readers outside `PlayerControls` (the free camera's F4/Escape toggle, F-key tools). Reset only `ButtonInput<KeyCode>`, never `ButtonInput<Key>`: the widget reads Shift/Ctrl from the latter (text_input.rs:145-148). F3 chords would still fire from `KeyboardInput` messages; inference: harmless (no text key), or skip chords while the console is open.
- **Escape order**: Escape with the console open closes the console and nothing else. The console's system must run `.before(toggle_pause)` and reset Escape; `toggle_pause` should also return when `Console::Open` (defence in depth). Otherwise, since the widget clears `InputFocus` during dispatch and `toggle_pause` has no edge with `InputFocusSystems::Dispatch`, whether `typing()` is still true when `toggle_pause` runs depends on system order: the same Escape could close the console and open the pause. A test with the real `TextInputPlugin` + `InputDispatchPlugin` + a real `PrimaryWindow` + a `KeyboardInput` Escape must prove it (the existing pause test does not).
- **Pause while open**: Escape closes the console first; a second Escape pauses. The console does not open while paused.
- **Chat later**: the same field and log; a line not starting with `/` would be chat, one with `/` a command (Minecraft's model). The log panel is shared.

### Gaps
- Not verified whether Bevy's `FreeCameraPlugin` itself offers a run condition or an "enabled" gate that could honour text focus; the repo's module only toggles `FreeCameraState::enabled`.
- Whether winit delivers `/` on AZERTY as `Key::Character("/")` with `text: Some("/")` was not tested on the real machine (manual checklist item).

## 3. Rendering the feedback: reply log, error highlighting at the failing argument, suggestions popup, without per-frame rebuilds

### Takeaway
Use one `Text` entity per log line (spawned when a reply arrives, oldest despawned past a bound)
inside a `Node` with `Overflow::scroll_y()` + `ScrollArea`; colour segments with `TextSpan`
children carrying `TextColor`/`Underline`/`UnderlineColor`/`TextBackgroundColor`. The input field
itself cannot show coloured ranges (`EditableText` formatting is uniform), so show the failing
argument in an echo line under or above the input (Brigadier-style), not inside the field.
Suggestions are an absolutely positioned list rebuilt only when the suggestion set changes,
keyed by a request id so stale server answers are dropped.

### Cited Findings
- `EditableText` limitation: "The formatting of the text is uniform throughout the entire input field. As a result, rich text-editing is out-of-scope" — [REG/bevy_text-0.20.1/src/editing.rs:46-50](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs). Placeholder text is listed as "planned but currently not implemented" — [editing.rs:57-67](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs)
- Rich text building blocks in `bevy_text` 0.20.1: `TextSpan(pub String)` (text.rs:194), `TextBackgroundColor` (text.rs:1429), `Strikethrough` (1473), `Underline` (1495), `UnderlineColor` (1500) — [REG/bevy_text-0.20.1/src/text.rs](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/text.rs). The selection colours of a field are in `TextCursorStyle` (`selection_color`, `unfocused_selection_color`, `selected_text_color`) — [REG/bevy_text-0.20.1/src/cursor.rs:14-26](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/cursor.rs)
- Scrolling: `Overflow::scroll_y()` — [REG/bevy_ui-0.20.1/src/ui_node.rs:1635](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui-0.20.1/src/ui_node.rs); `ScrollPosition(pub Vec2)` — [ui_node.rs:411](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui-0.20.1/src/ui_node.rs); layout clamps the scroll position to `[0, scroll_width/height]` when it uses it (the component is not rewritten) — [REG/bevy_ui-0.20.1/src/layout/mod.rs:493-502](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui-0.20.1/src/layout/mod.rs). `ScrollArea` (requires `ScrollPosition`) scrolls with the wheel on an `overflow: scroll` node and stops the event's propagation — [REG/bevy_ui_widgets-0.20.1/src/scrollarea.rs:18-40](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/scrollarea.rs)
- The repo's own no-rebuild rule: the LAN list "is marked changed only when it changed, and at most every 250 ms (`LanWorlds::take_change`: a peer renaming worlds cannot rebuild the rows every frame, which also swallowed clicks)" — [REPO/crates/game_client/AGENTS.md:24](file:///D:/Developpment/voxel-mmo/crates/game_client/AGENTS.md); the pause's LAN line updates `run_if(lan_line_stale)` — [pause.rs:92-96](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/pause.rs)
- Brigadier's error context: `CONTEXT_AMOUNT = 10`; `getContext()` returns up to 10 characters before the error cursor (prefixed `...` when cut) followed by `<--[HERE]` — [Mojang/brigadier CommandSyntaxException.java](https://github.com/Mojang/brigadier/blob/master/src/main/java/com/mojang/brigadier/exceptions/CommandSyntaxException.java)
- Minecraft's suggestion answer carries a transaction id, the start and length of the text to replace, the matches and an optional tooltip; "The client sorts these alphabetically before listing them"; the server also sends the whole command graph (`commands` packet: nodes and a root index) — [Minecraft Wiki, Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

### Inferences
- **Log**: `ConsoleLog` root (bottom-left, `Overflow::scroll_y()`, `ScrollArea`), one child `Text` per line with `TextSpan` children per coloured segment; a system with `run_if(on_message::<…>)` (or reading a `MessageReader` of replies) appends lines and despawns the oldest past a bound from `client.ron` (Minecraft keeps 100). Pin to the bottom by setting `ScrollPosition.y` to a large finite value when a line is added and the user had not scrolled up (layout clamps it). When closed, show only lines younger than a configurable time (Minecraft: 3 s by default) by toggling `Visibility` from one timer system, not by respawning.
- **Error at the argument**: the server's refusal carries a span (byte offsets into the submitted line, bounded by the line length) and a message. The client renders an echo line: prefix normal, failing span red and underlined (`TextColor` + `Underline` + `UnderlineColor`), then the message; or Brigadier's `…context<--[HERE]` form when the span is empty (end of input). Slice with `str::get(range)` (returns `None` off a char boundary or out of range), never `&s[a..b]`, since the span comes from the network. Optionally also select the failing range in the field (selection colour) — unverified API (see gaps).
- **Suggestions**: an absolutely positioned (`PositionType::Absolute`) column above the input; rebuilt only when the suggestion list or the highlighted index changes; requests carry an id and the client drops answers whose id is not the latest (Minecraft's transaction id), and requests are debounced and bounded per second (the server rate-limits them as any intent). Tab inserts the highlighted match (replace `[start, start+len)` of the current text via `set_text` + `TextEnd`), Tab again cycles. Whether suggestions come from a command graph sent once at join (Minecraft's approach, no round trip per keystroke) or per request is a protocol decision for the server-side notes.
- **Not every frame**: no system should rebuild the log or the popup unconditionally; gate with change detection (`Changed<…>`, `on_message`, a "dirty" resource) as the LAN list does.

### Gaps
- No primary source found for Minecraft's client-side red highlighting of a failing argument in the input box itself (the Chat wiki page does not cover it); only Brigadier's `<--[HERE]` text form is sourced.
- The `Minecraft Wiki` protocol page excerpt read did not include the serverbound "Command Suggestions Request" fields (text length bound, when it is sent).

## 4. Existing Bevy console crates and whether to use one

### Takeaway
Only `bevy_console` 0.19.0 (and `bevy_minibuffer` 0.8.0, an Emacs-style prompt) target Bevy 0.20,
and both pull in `bevy_egui` 0.43 (a second UI stack next to `bevy_ui`); `bevy_dev_console` is
on Bevy 0.14 via git only; the text-input crates are obsolete or behind (0.18/0.19). For a
server-authoritative game, the client console is a thin input/history/feedback view over intents
the server parses and checks, which fits the existing `bevy_ui_widgets` kit; building it in-house
is small and avoids egui.

### Cited Findings
- `bevy_console` 0.19.0 (updated 2026-10-10) depends on `bevy ^0.20`, `bevy_console_derive ^0.6.0` and `bevy_egui ^0.43` — [crates.io API, bevy_console](https://crates.io/api/v1/crates/bevy_console) (dependencies of 0.19.0 queried at `https://crates.io/api/v1/crates/bevy_console/0.19.0/dependencies`)
- `bevy_console`: "A simple _Half-Life_ inspired console"; commands are "created like `clap` commands with an additional `CommandName` trait derived via the `ConsoleCommand` derive"; features include command history and completion ("Tab: Line completion", "Ctrl + L: Clear history") and customizable key bindings — [GitHub RichoDemus/bevy-console](https://github.com/RichoDemus/bevy-console)
- `bevy_dev_console`: crates.io max version `0.0.0` (2024-02-09) — [crates.io API](https://crates.io/api/v1/crates/bevy_dev_console); README maps Bevy 0.14 to "git (master)", "early development stages", git-only, its own parser language — [GitHub doonv/bevy_dev_console](https://github.com/doonv/bevy_dev_console)
- `bevy_minibuffer` 0.8.0 (2026-10-19): `bevy ^0.20.0`, `bevy_egui ^0.43`, `bevy-inspector-egui ^0.37`, `bevy_asky ^0.7` — [crates.io API](https://crates.io/api/v1/crates/bevy_minibuffer)
- `bevy_simple_text_input` 0.15.0 requires `bevy ^0.19.0`; `bevy_ui_text_input` 0.7.0 requires `bevy ^0.18` — [crates.io API](https://crates.io/api/v1/crates/bevy_simple_text_input), [crates.io API](https://crates.io/api/v1/crates/bevy_ui_text_input)
- Bevy 0.20.1 ships its own `EditableText` / `TextInput` with IME, clipboard, selection and filters (feature list) — [editing.rs:10-29](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_text-0.20.1/src/editing.rs)
- Project rules: no dependency outside `[workspace.dependencies]`, no crate targeting another Bevy version; the menus use `bevy_ui_widgets`, never the deprecated `bevy_ui::Interaction` — [REPO/AGENTS.md "Do not"](file:///D:/Developpment/voxel-mmo/AGENTS.md); [REPO/crates/game_client/AGENTS.md:24](file:///D:/Developpment/voxel-mmo/crates/game_client/AGENTS.md)

### Inferences
- `bevy_console` runs `clap` parsing and the command's system in the **client** world; here the client must only send the line (an intent, INV "the client sends intents") and show the server's answer. Its parsing, permission model and execution would be unused or duplicated, and egui would bring a second input-focus model next to `InputFocus` (the gate in `input_gate.rs` knows only `EditableText`).
- Owning the console keeps one UI kit, one focus model, the `UiTheme` styling, the `debug_remote` hooks and the headless test harnesses already in place.

### Gaps
- `bevy_console`'s docs.rs page for 0.19.0 was not read; whether it can run without its built-in executor (as a pure input widget) is unverified.

## 5. Testing the whole command system headless (and once on the real binary)

### Takeaway
Layered tests: pure parser/permission tests with proptests; server handler tests "one per
refusal" on the `edit/tests.rs` fixture pattern; client UI tests on a `menu_app`-style harness
that **adds the real `TextInputPlugin`, `InputDispatchPlugin` and a `PrimaryWindow` and writes
`KeyboardInput` messages** (PITFALLS §6); an end-to-end command over the in-memory crossbeam link;
and a real-binary run. That last one needs `game/key` extended: today it injects
`logical_key: Key::Unidentified(NativeKey::Unidentified)` with `text: None`, which the widget
types as nothing and whose Escape does not blur the field.

### Cited Findings

**Repository rules**
- "A proof that bypasses the input path does not prove it. `game/menu fill` and tests that set a field's text directly never typed a key nor clicked … For each kind of widget, at least one test or scripted run goes through the real events (a pointer press's `AcquireFocus`, a `KeyboardInput`)"; "Every new rule gets a mutation check" — [REPO/docs/PITFALLS.md:70-80](file:///D:/Developpment/voxel-mmo/docs/PITFALLS.md)
- "Event propagation (`FocusedInput`) bubbles up to a `Window`; a test with a fake window entity loops for ever" — [PITFALLS.md:38-39](file:///D:/Developpment/voxel-mmo/docs/PITFALLS.md)
- Test kinds: pure function → unit + proptest; server handler → "headless server App: nominal case + **one test per rejection**"; client and server in one process over an in-memory transport — [REPO/.agents/skills/testing-strategy/SKILL.md:14-26, 59-78](file:///D:/Developpment/voxel-mmo/.agents/skills/testing-strategy/SKILL.md)

**Existing harnesses**
- `menu_app(solo, notice)`: `MinimalPlugins`, `InputFocusPlugin`, app state, theme, menu and LAN plugins, `ClientPhase` sub-state, `ButtonInput<KeyCode>`, a request recorder; helpers `button`, `press` (triggers `Activate`), `texts` — [REPO/crates/game_client/src/menu/title/tests.rs:14-70](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/title/tests.rs)
- Enter test triggers `FocusedInput::new(field, KeyboardInput{…}, window)` with a real `Window` entity "the event bubbles up to it and stops there"; `type_in` sets `editor.set_text` directly; `clicking_a_field_focuses_it` adds `PointerFocusPlugin`, a `PrimaryWindow`, triggers `AcquireFocus` and checks `InputFocus` — [REPO/crates/game_client/src/menu/create/tests.rs:34-41, 89-118, 152-185](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/create/tests.rs)
- Pause tests: `pause_app`, `enter_session`, `tap(key)` on `ButtonInput<KeyCode>` — [REPO/crates/game_client/src/menu/pause/tests.rs:19-78](file:///D:/Developpment/voxel-mmo/crates/game_client/src/menu/pause/tests.rs); input gate tests (`keys_typed_in_a_focused_text_field_move_nothing`) — [REPO/crates/game_client/src/player/input_gate/tests.rs:17-94](file:///D:/Developpment/voxel-mmo/crates/game_client/src/player/input_gate/tests.rs)
- Bevy's own pattern for real key events into a field: `App` with `InputPlugin`, `InputDispatchPlugin`, `InputFocus`, the observer, a `(Window, PrimaryWindow)` entity, `write_message(KeyboardInput{ text: Some(..), .. })`, `update()`, assert `pending_edits` — [text_input.rs:838-875, 1125-1177](file:///C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/bevy_ui_widgets-0.20.1/src/text_input.rs)
- Server refusal fixture: "One rejection test per handler rule (INV-02)", `assert_rejected(edit, expected)` checks the error, that the world is unchanged and the cooldown not armed — [REPO/crates/game_server/src/edit/tests.rs:1-3, 108-115](file:///D:/Developpment/voxel-mmo/crates/game_server/src/edit/tests.rs)
- Client+server in one process: `Net` harness, real server plugin and a lightyear client over crossbeam with manual time, `step()` = one tick, `NetOptions` — [REPO/crates/game_server/tests/connection.rs:1-110](file:///D:/Developpment/voxel-mmo/crates/game_server/tests/connection.rs); the client side's `client_app` (`ClientCorePlugin` on `MinimalPlugins`) and helpers (`step_until`, `server_link`, `condition_links`, `extra_client`) — [REPO/crates/game_client/src/net/tests/harness.rs:1-66](file:///D:/Developpment/voxel-mmo/crates/game_client/src/net/tests/harness.rs), [REPO/crates/game_client/src/net/tests.rs](file:///D:/Developpment/voxel-mmo/crates/game_client/src/net/tests.rs)

**Real binary**
- `game/key` injects `KeyboardInput` before `InputSystems`; its builder sets `logical_key: Key::Unidentified(NativeKey::Unidentified)`, `text: None`, `repeat: false` — [REPO/crates/game_client/src/debug/remote/key.rs:1-17, 208-217](file:///D:/Developpment/voxel-mmo/crates/game_client/src/debug/remote/key.rs). With those values the widget inserts nothing (`text` is `None`, text_input.rs:248-254), Backspace/arrows/Escape do not match their `Key::` arms (text_input.rs:199-247), so Escape does not blur the field.
- `game/menu fill` replaces a field's text through `editor.set_text`; `activate` triggers `Activate` — [REPO/crates/game_client/src/debug/remote/menu.rs:1-15, 135-150](file:///D:/Developpment/voxel-mmo/crates/game_client/src/debug/remote/menu.rs)
- `cargo xtask menu-check` fills the world form with `game/menu fill`, then uses `game/key {"key":"Escape"}` for the pause — [REPO/crates/xtask/src/menu_check.rs:110-140](file:///D:/Developpment/voxel-mmo/crates/xtask/src/menu_check.rs)

### Inferences — proposed tests

**A. Parser and permissions (shared, pure)**
- Unit: each command's grammar; each error kind with its exact span (`assert_eq!` the whole error, PITFALLS §6).
- Proptest: `parse(any string up to the bound)` never panics; an error span lies within `0..=len` and on char boundaries (`s.is_char_boundary`); for generated valid commands `parse(format(cmd)) == cmd`; input past the bound is refused before parsing.
- Permission table: for each role × command, allowed or `NoPermission` (table-driven, exact values); mutation check: remove one rule, a test fails.

**B. Server handler (headless, `edit/tests.rs` style)**
- Nominal: an allowed command is applied and answered once.
- One test per refusal, each asserting the exact refusal and that world/player/roles are unchanged: unknown command, no permission, malformed argument (span), too long line, rate limited (burst then refill, as `rate_limit_rejects_past_the_burst_then_refills`), sender without a player yet, target player absent, command disabled by config; and "twice in one tick" (two identical requests → two answers, one effect where idempotence matters).
- Suggestion requests: bounded per second, bounded answer size, stale id answered but ignored by the client.

**C. Client UI headless (`console_app` built like `menu_app` + `pause_app`)**
- Plugins: `MinimalPlugins`, `InputPlugin` (real `keyboard_input_system`), `InputFocusPlugin`, `InputDispatchPlugin`, `TextInputPlugin`, `TabNavigationPlugin` (as the game), the console plugin, `ClientPhase`/`Pause` states; a `(Window, PrimaryWindow)` entity (never a fake: PITFALLS §2). Write `KeyboardInput` messages with `logical_key` **and** `text` as a real keyboard would (helper `type_text(app, "…")` producing `Key::Character(c)` + `text: Some(c)` press/release pairs; `press_named(app, Key::Enter, KeyCode::Enter)`).
- Tests (each seen failing first, PITFALLS §1/§6):
  1. T opens the console, focuses the field, and the field is empty (the `t` is not typed); `/` (logical) opens with `"/"`.
  2. Typing "help" then Enter sends exactly one `CommandRequest("help")`; Enter and a second Enter in the same frame send one (guard written at once); Enter while `is_composing()` sends nothing (queue an `ImeSetCompose` edit first).
  3. Up/Down recall history (exact text after each press; the draft is restored after the newest; bounded history; consecutive duplicates collapsed) — asserts that the widget's queued `TextEdit::Up` was discarded.
  4. Tab with a suggestion inserts it and **keeps focus on the field** (with `TabNavigationPlugin` and another `TabIndex` entity present): mutation check by removing `propagate(false)`.
  5. Escape with the console open closes it and the pause stays `Running`; a second Escape opens the pause. Run with the real `TextInputPlugin` so its `input_focus.clear()` happens; mutation check by removing the Escape reset.
  6. Keys typed in the console move nothing (`keys_typed_in_a_focused_text_field_move_nothing` pattern) and, after a click on the world (`AcquireFocus` on a non-`TabIndex` entity reaching the window), controls stay off while the console is open.
  7. The console does not open with the free camera on, while paused, or with F3 held (F3+T stays the toon chord).
  8. A reply appends one log line; a refusal with a span renders three segments (prefix, red span, rest); a span off a char boundary or past the end renders without highlight and without panic; past the bound the oldest line is despawned; no rebuild when nothing arrives (count spawned entities over N frames).
  9. Leaving the session closes the console and drops its pending request; a reply arriving after the session ended is ignored.

**D. End to end over the in-memory link (`net/tests` + real server plugin)**
- Client sends a command typed through the UI path (or the request message directly), server answers, the reply is in the client's log; an admin-only command from a guest is refused with the right message; with `condition_links` (loss/latency) the reply arrives exactly once (reliable channel); two clients: a command's effect visible to the other client where relevant (e.g. time of day).

**E. Real binary (`debug_remote`)**
- Extend `game/key` with a `text` parameter (`{"text": "/time set day"}`): per character, a press with `logical_key: Key::Character(c)`, `text: Some(c)` and the physical `KeyCode` when known, then a release; and give named keys their logical `Key` (`Enter`, `Escape`, `Backspace`, `Tab`, `ArrowUp`/`ArrowDown`) instead of `Unidentified`. This is the only way a script goes through the widget's insert path (text_input.rs:248-254) and its Escape blur (237-247).
- Add a read-only `game/console` method (open/closed, field text, last N log lines with their segment colours) for assertions, like `game/menu`'s view.
- A `cargo xtask menu-check` extension (or a sibling `console-check`): in game, `game/key {"key":"KeyT"}` → console open, `game/key {"text":"/help"}` (or type `help` after `/`), Enter → a reply line, screenshot; Up → recalled text; Escape → closed and pause not open; second Escape → pause. Ask the owner before running (opens the window about a minute).
- Manual checklist for what no script drives: IME composition (Japanese/Chinese input) with Enter not submitting mid-composition, AZERTY `/` and accented characters, clipboard paste, mouse wheel over the log, click on the world while typing.

### Gaps
- The exact headless plugin set needed for `apply_text_edits` to run (so tests can assert `value()` instead of `pending_edits`) was not verified; Bevy's own tests assert on `pending_edits`.
- Whether `InputPlugin` in a `MinimalPlugins` app plus injected `KeyboardInput` also needs `KeyboardFocusLost` registration or a `Window` component with specific fields was not checked beyond Bevy's tests, which spawn `Window::default()` with `PrimaryWindow`.
- The protocol shapes (`CommandRequest`, reply with span, suggestion request/answer, channel) are assumed here and belong to the server/protocol notes.
