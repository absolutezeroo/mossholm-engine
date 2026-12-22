# Windowless client and pacing (Bevy 0.20.1, lightyear 0.31.0)

## 1. Can the Bevy 0.20 client run without a window and still produce pictures?

### Takeaway
Yes: disable `WinitPlugin`, drive the app with `ScheduleRunnerPlugin`, point the camera at an `Image`, and screenshot that image; Bevy ships official examples and this repository already does it in GPU tests for terrain. The whole client (UI, characters, menus) has never been updated this way, so that is what the prototype must prove.

### Cited Findings

Status of everything in this note: read in source or official docs as of 2026-12-22; nothing was compiled or run. Paths starting with `crates/` or `docs/` are relative to `D:/Developpment/voxel-mmo/.claude/worktrees/ai-control/`; `<reg>` is `C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.

**What Bevy offers**
- Official example with a manual loop: no primary window, `exit_condition: DontExit`, `WinitPlugin` disabled, `WindowPlugin` kept "because a lot of bevy expects it to be there", `synchronous_pipeline_compilation: true`, then `finish()`/`cleanup()`/`update()` by hand. (`<reg>bevy-0.20.1/examples/app/externally_driven_headless_renderer.rs` l.45-73)
- It renders to `Image::new_target_texture(..)` through `RenderTarget`, captures with `Screenshot::image(handle)`, polls the device after the update, and needs two extra updates for the readback. (same file, l.31-33, 96-109)
- Official example with a runner: `ScheduleRunnerPlugin::run_loop(1/60 s)` with `WinitPlugin` disabled; it says `WinitPlugin` panics without a display server, and that `Screenshot` is simpler for a single picture. (`<reg>bevy-0.20.1/examples/app/headless_renderer.rs` l.11-13, 84-108)
- `ScheduleRunnerPlugin` is only in `DefaultPlugins` when `bevy_window` is off, so we must add it ourselves. (`<reg>bevy_internal-0.20.1/src/default_plugins.rs` l.19-20)
- The runner finishes the plugins, updates, sleeps the rest of the period, and returns on `AppExit`. (`<reg>bevy_app-0.20.1/src/schedule_runner.rs` l.73-170)
- The GPU adapter is requested with an optional surface, so no window is needed to get a device. (`<reg>bevy_render-0.20.1/src/renderer/mod.rs` ~l.243-275)

**What breaks or changes**
- *Window extraction*: the renderer only extracts windows holding a `RawHandleWrapper`; a plain `Window` entity without winit is ignored, not an error. (`<reg>bevy_render-0.20.1/src/view/window/mod.rs` l.119-157)
- *Window screenshot*: a window target without surface data logs "Unknown window for screenshot, skipping" and is never captured. (`<reg>bevy_render-0.20.1/src/view/window/screenshot.rs` l.337-343)
- *Duplicate screenshots*: a second capture of the same target in one frame is despawned and never captured. (same file, l.305-312)
- *UI*: `DefaultUiCamera` takes a camera marked `IsDefaultUiCamera`, otherwise only a camera whose target is the primary window. An image camera therefore shows no UI unless marked. (`<reg>bevy_ui-0.20.1/src/ui_node.rs` l.3453-3478)
- *Picking*: the mouse pointer location is always a window, and UI picking requires the pointer target to equal the camera target, so mouse picking on an image camera hits nothing. (`<reg>bevy_picking-0.20.1/src/input.rs` l.121-201; `<reg>bevy_ui-0.20.1/src/picking_backend.rs` l.115-131)
- *Frame pacing*: `bevy_framepace` in `Auto` finds no refresh rate without a winit window and returns. (`<reg>bevy_framepace-0.23.0/src/lib.rs`, `detect_frametime`)
- *Audio*: without an output device Bevy logs "No audio device found." (`<reg>bevy_audio-0.20.1/src/audio_output.rs` l.24)

**What our code does today**
- `build_app` builds `DefaultPlugins` with a window from the settings, then calls the private `assemble`, which accepts any `PluginGroupBuilder`: this is the seam for another platform. (`crates/game_client/src/lib.rs` l.121-165)
- `spawn_camera` is the only non-test `Camera3d` spawn and sets no `RenderTarget`. (`crates/game_client/src/lib.rs` l.238-252)
- `game/screenshot` hard-codes `Screenshot::primary_window()`, so it would never write a file in an offscreen run. (`crates/game_client/src/debug/remote/screenshot.rs` l.90)
- Terrain GPU tests already render windowless: no primary window, `WinitPlugin` and `PipelinedRenderingPlugin` disabled, image target, `Screenshot::image`. They are `#[ignore = "needs a GPU"]` and load terrain materials only. (`crates/game_client/src/terrain/gpu_tests.rs` l.148-276; `fluid_gpu_tests.rs` l.36-130)
- Chunk sight and the far mask follow the first active `Camera3d`, whatever its target. (`crates/game_client/src/terrain/sight.rs` l.152-168; `terrain/far/mask.rs` l.259-270)

### Inferences

**Smallest correct design (offscreen with GPU)**
1. A platform choice (window or offscreen, with a size) read through the config layers (INV-22), used by `build_app`.
2. Offscreen: disable `WinitPlugin`, add `ScheduleRunnerPlugin::run_loop`, and *keep* the primary `Window` entity from `WindowPlugin`. Nothing opens on screen, and the code that queries `PrimaryWindow` (focus, grab, UI scale) still finds one.
3. `spawn_camera` adds `RenderTarget::Image` and `IsDefaultUiCamera` when offscreen.
4. `game/screenshot` captures the camera's own target instead of the primary window.
5. The image size and the fake window's size must match, or UI and code reading the window size will disagree.

**Prototype must prove**: the whole client updates for minutes without a panic; terrain, character, HUD and menus all appear in the image; colours match a window screenshot (the target format can differ from a window surface); the process shows no window and never takes focus; frame time compared with the window build.

### Gaps
- The full client has never been updated without winit. The schedule test only calls `finish()`/`cleanup()` (`crates/game_client/src/schedule/tests.rs` l.19-46).
- Pipelined rendering with an image target and our whole client: not checked; the repository's GPU tests disable it.
- Whether the game's window-placement saving (`crates/game_client/src/video/placement.rs` l.194-232) would write a fake window's position into `client.ron`: not checked. An agent run should use its own settings file.
- Gamepad (`bevy_gilrs`) behaviour without winit: not checked.
- A web search found no upstream discussion of UI on an image camera; the UI finding rests on source only.

## 2. Is a hidden, minimised or unfocused window a good alternative?

### Takeaway
Unfocused works at about 60 updates per second by default, hidden should keep updating on Windows but its pictures are unverified, and minimised is unsuitable. All keep a real window in the process, so offscreen is the better answer to "do not block my computer".

### Cited Findings

**Update rate**
- Bevy's default `WinitSettings::game()` runs continuously when focused and `reactive_low_power(1/60 s)` when unfocused. (`<reg>bevy_winit-0.20.1/src/winit_config.rs` l.18-23)
- Our crates never set `WinitSettings`, so this default applies. (grep of `crates/**/*.rs` for `WinitSettings|UpdateMode`: no result)
- On Windows, when no window is visible, Bevy runs updates directly from `about_to_wait`. (`<reg>bevy_winit-0.20.1/src/state.rs` l.491-512, 629-645)
- Continuous mode with an invisible window sets `ControlFlow::Poll`. (same file, l.689-717)

**Focus**
- Bevy creates the window invisible, then shows it; `Window.focused` is passed to winit as `with_active`, and `skip_taskbar` is supported. (`<reg>bevy_winit-0.20.1/src/winit_windows.rs` l.69-71, 124, 130, 307)
- With `with_active(false)`, winit shows the window with `SW_SHOWNOACTIVATE` instead of `SW_SHOW`. (`<reg>winit-0.30.13/src/platform_impl/windows/window_state.rs` l.327-337)
- Microsoft: with `SW_SHOWNOACTIVATE` "the window is not activated"; `SW_SHOW` activates it. (https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindow)
- Microsoft: the first `ShowWindow` call ignores its argument if the launching program supplied a `STARTUPINFO`. (same page)
- A **fullscreen** winit window forces activation: a synthetic Alt key, then `SetForegroundWindow`. (`<reg>winit-0.30.13/src/platform_impl/windows/window.rs` l.1399-1401, 1537-1575)
- Microsoft: a process may take the foreground only in listed cases, one being that the foreground process started it. (https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow)
- The cursor is clipped only while the window is focused. (`<reg>winit-0.30.13/src/platform_impl/windows/window_state.rs` l.483-515)

**Rendering**
- Microsoft: `DXGI_STATUS_OCCLUDED` is not received with a flip-model swap chain. (https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-status)
- In wgpu-hal 30, only the Metal backend returns `Occluded`; the DX12 acquire path does not. (`<reg>` wgpu-hal 30, `metal/surface.rs` l.369; `dx12/mod.rs` l.1726-1763)
- A resize event sets the Bevy resolution, and the renderer clamps the surface to at least 1x1. (`<reg>bevy_winit-0.20.1/src/state.rs` l.1061-1075; `<reg>bevy_render-0.20.1/src/view/window/mod.rs` l.133-136)
- Our skill says being unfocused is fine and that a minimised window "probably stops rendering, not verified". (`.agents/skills/debug-running-game/SKILL.md`)

### Inferences

| Option | Keeps updating | Useful picture | Can disturb the owner |
|---|---|---|---|
| Unfocused, `focused: false`, `skip_taskbar` | Yes, about 60/s | Yes | Visible window; no focus at start |
| Hidden, `visible: false` | Yes by source, likely a busy loop when continuous | Not verified | Little; a real window still exists |
| Minimised | Probably | No: probably a 1x1 surface | Taskbar entry |
| Offscreen (section 1) | Yes | Yes | None expected |

- Use an unfocused window only when someone wants to *watch* the agent. Set windowed mode explicitly: a player's `client.ron` in fullscreen would steal focus.
- `Window.focused` starting as `false` breaks click-to-grab (section 3), so this option also needs the input change.

### Gaps
- Nothing here was observed on the machine: real rate, vsync blocking and screenshots of a hidden window are unverified.
- That a minimised window reports 0x0 is assumed, not verified.
- Bevy issues cited in the winit comments (#1343, #17488, #18027) were not opened; a search did not surface them.

## 3. How is input injected in each mode, and what does our code require?

### Takeaway
Keys and movement already work without focus. Mouse look, breaking and placing need a grabbed cursor, which needs a primary window reporting `focused: true`; a fake `Window` entity satisfies that offscreen, while an unfocused real window does not.

### Cited Findings

**Injection path today**
- `game/key` writes `KeyboardInput` and `MouseButtonInput` in `PreUpdate`, before Bevy's input systems, using the primary window or `Entity::PLACEHOLDER`. (`crates/game_client/src/debug/remote/key.rs` l.43-47, 221-268)
- Its duration holds count `Time<Real>`, so they follow a manual clock. (same file)
- It writes no `WindowEvent` and no text, so Bevy picking never sees its clicks and text fields get no characters. (same file)
- `game/look`, `game/fly`, `game/menu`, `game/status` and `game/camera` need no focus. (`crates/game_client/src/debug/remote/`)
- Handlers run once per frame, after `Last`, on the main thread. (`crates/game_client/src/debug/remote.rs` l.15-17)

**What each action requires**

| Action | Requirement | Where |
|---|---|---|
| Move | `PlayerControls::active()`; no window, focus or grab | `crates/game_client/src/player/control.rs` (`write_move_input`) |
| Controls active | No free camera, pause, console or focused text field | `crates/game_client/src/player/input_gate.rs` l.41-79 |
| Grab cursor | Primary window, `focused`, a left click; lost as soon as focus is lost | `crates/game_client/src/player/camera.rs` l.217-233 |
| Mouse look | Cursor grabbed | `crates/game_client/src/player/camera.rs` l.247-279 |
| Break / place | `CursorOptions.grab_mode != None`; the first click only grabs | `crates/game_client/src/player/control.rs` ~l.488-520 |

- `predict_edit` can be called directly with an edit, as the network tests do. (`crates/game_client/src/net/tests/edits.rs`)

### Inferences
- **Offscreen**: keep the fake `Window` with `focused: true`. `CursorOptions` is only a component there, so the grab has no effect on the real cursor.
- **Unfocused real window**: make grab an intent separate from focus, for example a debug-only "agent holds the controls" resource accepted by `grab_cursor` and `edit_from_mouse`. Do not set `focused: true` on the real window: Bevy would ask the OS for focus.
- **Fully headless core**: there is no input layer, so actions must be semantic (move, look, edit). The same actions should serve the agent in every mode, with raw keys kept for testing key bindings and menus.
- For UI clicks, keep driving menus through `game/menu`; if real clicks are wanted offscreen, write `PointerInput` with an image location.

**Prototype must prove**: click, grab, break and place through `game/key` with a fake window; the pointer of the owner's desktop never moves.

### Gaps
- That Bevy asks for OS focus when `focused` is set to `true` at run time was not re-read in `bevy_winit`; treat as inference.
- Text entry (console, world name) by injection is not possible as written; the cost of adding it was not studied.

## 4. What can run fully headless, without a GPU?

### Takeaway
`ClientCorePlugin` already runs on `MinimalPlugins` with a real integrated server in tests: network, prediction, chunks, light and meshing, but no menus, input, camera or pictures. The full client with `backends: None` would keep menus and the debug channel, but its `update()` is unproven.

### Cited Findings
- `ClientCorePlugin` groups network, prediction, app and session state, chunks, light, meshing, fall, far view and settings. (`crates/game_client/src/lib.rs` l.76-109)
- Input, camera, characters, debug, UI, menus, console and video are added only by `assemble`. (`crates/game_client/src/lib.rs` l.191-215)
- Light is computed inline headless, on its own thread in the game. (`crates/game_client/src/lib.rs` l.177-180)
- Tests run it on `MinimalPlugins` plus `Assets<Mesh>`. (`crates/game_client/src/app_state.rs` l.35-42; `crates/game_client/src/net/tests/harness.rs` l.26-47)
- An integrated test joins the real server thread with this headless client, sleeping real tick durations. (`crates/game/src/integrated/tests.rs` l.63-97)
- The schedule tests assemble the *whole* client with `backends: None` and no `WinitPlugin`, but never call `update()`. (`crates/game_client/src/schedule/tests.rs` l.19-46)
- Without a backend, Bevy creates no `RenderApp` and extracts nothing. (`<reg>bevy_render-0.20.1/src/lib.rs` l.393-403)
- Our frame-pacing plugin is added only when a `RenderApp` exists. (`crates/game_client/src/video.rs` l.182-209)
- UI widgets are tested with a fake `Window` and real key messages. (`crates/game_client/src/ui/test_support.rs`)
- The debug methods work on `MinimalPlugins` without the transport. (`crates/game_client/src/debug/remote.rs` l.74-110, tests l.151-154)
- `game_bots` clients play the protocol headless, without prediction or block content. (`crates/game_bots/src/runner.rs`)
- `WGPU_FORCE_FALLBACK_ADAPTER` selects a software adapter; our comment calls DirectX 12's "far too slow to play". (`<reg>bevy_render-0.20.1/src/renderer/mod.rs` ~l.261; `crates/game_client/src/video/renderer.rs` l.44-54)

### Inferences

| Level | Keeps | Loses | Use |
|---|---|---|---|
| A. `ClientCorePlugin` + debug methods | Prediction, world, meshing | Menus, key bindings, camera, pictures | Fast gameplay checks, many agents |
| B. Full client, `backends: None` | A + menus, input, camera, debug channel | Pictures | Agent without a GPU |
| C. Software adapter | B + pictures | Speed | Rare screenshots only |

- Start with B: it is the same code as offscreen with one setting changed, so one platform choice covers both. A needs semantic actions and an observation (blocks and entities around the player as text) that do not exist yet.
- A screenshot request in B must return an error at once, not a file that never appears.

**Prototype must prove**: B updates for minutes, joins solo, walks and edits; no system panics on a missing render resource; mesh assets do not accumulate in memory, since nothing extracts them.

### Gaps
- B has never been updated; memory behaviour of unextracted mesh assets was not checked.
- Speed of the software adapter was not measured, and its availability on the target machine was not checked.

## 5. Can the integrated server and the predicted client be paused or stepped together?

### Takeaway
Yes in principle, if both apps share one manual clock and *keep updating with zero elapsed time* while frozen; pausing only one side, or only `Time<Virtual>`, makes lightyear's sync drift or leaves server work running. The pause menu does not pause the world today, and nothing about a freeze has been tested.

### Cited Findings

**Today**
- The pause menu does not freeze the simulation; that is planned as step P-1. (`crates/game_client/src/menu/pause.rs` l.1-5; `crates/game_client/src/player/input_gate.rs` l.13-15)
- ADR 0018 plans to pause only the server simulation, keep the network, and never pause with a LAN guest; lightyear's behaviour is marked "Not verified". (`docs/adr/0018-integrated-server-solo-and-lan.md` l.72-73, 98, 125)
- The integrated server is an `App` on its own thread, run by `game_server::shutdown::run`: one `update()` per `TICK_DURATION`, a wall-clock sleep, and a stop flag read after each update. (`crates/game/src/integrated.rs`; `crates/game_server/src/shutdown.rs` l.142-166)
- After a stop it runs `STOP_FRAMES` more updates, then the final save. (`crates/game_server/src/shutdown.rs` l.167-190)

**Most server work is not in `FixedUpdate`**
- Joining, intents, commands, edits, generation, unloading and sending are stages of `Update`. (`crates/game_server/src/schedule.rs` l.13-52)
- Fluids are dated by `Tick` and budgeted per update; block settling is budgeted per update with no date. (`crates/game_server/src/edit/systems.rs` l.194-222)

**Bevy clocks**
- `TimeUpdateStrategy` drives `Time<Real>`, hence every other clock; variants are `Automatic`, `ManualInstant`, `ManualDuration` and `FixedTimesteps(n)`. (`<reg>bevy_time-0.20.1/src/lib.rs` l.113-193)
- Returning from manual to `Automatic` gives one delta equal to the whole gap. (`<reg>bevy_time-0.20.1/src/real.rs` l.88-109)
- `Time<Virtual>` clamps a delta to `max_delta`, 250 ms by default; `Time<Real>` does not. (`<reg>bevy_time-0.20.1/src/virt.rs` l.86, 242-267)

**lightyear**
- The estimate of the server's tick advances with `Time<Real>`, and each packet corrects it by a moving average. (`<reg>lightyear_sync-0.31.0/src/timeline/remote.rs` l.128-156, 252-265)
- Beyond 10 ticks of error it resynchronises by shifting the local timeline; below that it changes speed by a factor of 1.05. (`<reg>lightyear_sync-0.31.0/src/timeline/sync.rs` l.108-111, 210-222, 258-260, 455)
- It overwrites `Time<Virtual>`'s relative speed every frame, without touching the paused flag. (same file, l.326, 375-413)
- Pings are *sent* on `Time<Real>` every 100 ms, but round trips are *measured* with the wall clock; outliers are clamped. (`<reg>lightyear_sync-0.31.0/src/ping/manager.rs` l.27; `ping/plugin.rs` l.60-92; `ping/estimator.rs` l.78-113)
- netcode advances its timers by the `Time<Real>` delta on both sides. (`<reg>lightyear_netcode-0.31.0/src/client_plugin.rs` l.136-159; `server_plugin.rs` l.276-319)
- In-process connections have no timeout (`client_timeout_secs: -1`). (`crates/game_client/src/net/connection.rs` l.182-193)
- A test already covers a client stopped for 4 s while the server runs: the session survives. (`crates/game/src/integrated/tests.rs`, `a_stall_longer_than_the_network_timeout_keeps_the_session`)
- Rollback is limited to 20 ticks. (`crates/game_net/src/lib.rs` l.47-50)

**Lockstep precedent**
- Client tests advance one shared `now` by `TICK_DURATION`, set `ManualInstant(now)` on both apps, and update client then server. (`crates/game_client/src/net/tests.rs`, `step()`; `crates/game_bots/tests/one_bot.rs` l.67-73)

### Inferences

**Smallest correct design**
1. One shared pacing clock with three states: *real time*, *frozen*, *step N*. Both apps always read it through `ManualInstant(base + accumulated)`; never switch back to `Automatic`.
2. **Frozen**: both apps keep updating with an unchanged instant. No fixed step runs, and lightyear's estimate, ping timer and netcode timers stand still. Rendering, the debug channel, chunk arrival and meshing continue, so an agent can look around and take screenshots.
3. **Step N**: N rounds of exactly one tick, client then server. The server loop's sleep in `shutdown::run` becomes "wait for the next permit", which must also wake on the stop flag, or leaving while frozen would hang.
4. Run a few zero-time rounds when freezing, so a ping in flight is answered and does not produce a huge wall-clock round trip.
5. Refuse freeze and step when a LAN guest is connected, and compile them only for development.

**What must stop together**: server ticks, client prediction, `Time<Real>` on both sides. **What may continue**: rendering, debug requests, chunk loading, saving.

**Alternatives rejected**

| Alternative | Problem |
|---|---|
| Block both threads between calls | No debug answers or screenshots while frozen; one round-trip outlier on resume |
| `Time<Virtual>::pause()` on the server only | The client's estimate keeps running against a still server tick, so repeated slowdowns or shifts; server `Update` stages keep running |
| Stop the client only | The server's world goes on; resync on return |

**Risks**
- "Frozen" is not perfectly still: pending block settling and other per-update budgets finish during zero-time updates. Tick-dated work such as fluids should only finish what was already due.
- The player-facing pause (P-1) can reuse the same clock, which would answer ADR 0018's open question.

**Prototype must prove**
- A freeze of more than 60 s, then a resume: no disconnection, no timeline shift, no long rollback.
- `step N` advances the server by exactly N ticks.
- The world's content is identical before and after a freeze, once pending work has settled.
- An edit sent while frozen is applied once, on the next step or during the freeze (decide which, then test it).
- Leaving and quitting while frozen both terminate and save.

### Gaps
- No freeze or step was run; every statement about lightyear under zero elapsed time is reasoning from its source.
- Other wall-clock reads inside lightyear (link receive times) were seen but their effect after a long freeze was not traced.
- The first update of an app whose `Time<Real>` started later than the shared instant was not checked.
- Which other server systems do per-update work without a tick date was not listed exhaustively.

## 6. Is it deterministic, and can it run faster than real time?

### Takeaway
Faster than real time is feasible and already how the lockstep tests work: a manual clock and no sleep. Simulation steps are deterministic, but a whole run is not reproducible tick for tick, because generation, database and meshing finish on other threads at wall-clock times.

### Cited Findings
- Lockstep client and server tests advance the clock by one tick per round without sleeping, except when lightyear's link conditioner is used. (`crates/game_client/src/net/tests.rs`; `crates/game_client/src/net/tests/edits.rs`, `step_with`)
- The production server loop sleeps on the wall clock. (`crates/game_server/src/shutdown.rs` l.149-166)
- `game_sim` must be deterministic: no wall clock, no unseeded randomness. (`AGENTS.md`, invariant 5; `docs/INVARIANTS.md`, INV-05)
- Client budgets for meshing, chunk intake and the far view read `Instant::now()`. (`crates/game_client/src/terrain/meshing.rs` l.205-223; `net/world_sync.rs` l.306; `terrain/far/inbox.rs` l.146-148)
- lightyear overwrites `Time<Virtual>`'s relative speed every frame. (`<reg>lightyear_sync-0.31.0/src/timeline/sync.rs` l.375-413)

### Inferences
- Speed must come from the shared manual clock without sleep. `set_relative_speed` would be overwritten on the client.
- Advance one tick per update. A larger jump is clamped in `Time<Virtual>` but not in `Time<Real>`, which would put the simulation and lightyear's estimate out of step.
- At high speed, more ticks pass while a chunk loads. A "wait until idle" command (no chunk pending, no mesh queued) at zero elapsed time before stepping makes runs far more repeatable.
- Tests should assert on outcomes (block broken, position within a margin), not on the exact tick of streaming events.
- Rendering limits speed when offscreen; for speed, use level A or B of section 4, or render only when a screenshot is asked.

**Prototype must prove**: ticks per second reached with and without rendering, and two runs with the same seed and script giving the same edits and final position when each step waits for idle.

### Gaps
- No speed factor was measured.
- Whether `game/status` exposes every queue needed for "idle" (server generation and saves included) was not checked.
