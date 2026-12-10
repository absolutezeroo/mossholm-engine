# In-engine debug tooling for the Bevy 0.20 client: free camera, graphs, gizmos

Scope: (a) fly / free camera and (b) in-game graphs (frame time, server tick time, bandwidth,
chunk queues), using the Bevy 0.20 ecosystem. The machine-readable channel for an AI agent (c)
is out of scope here.

Date of research: 2026-12-08. Workspace state: `bevy = "0.20"` resolved to **0.20.1**,
`lightyear = "0.31"` resolved to 0.31.0 (root `Cargo.lock`).

How it was checked: unless a line says otherwise, every Bevy and lightyear API below was read in
the **published 0.20.1 / 0.31.0 sources** in the local cargo registry
(`~/.cargo/registry/src/index.crates.io-*/<crate>-<version>/`). These are the exact files our
build compiles. Crate versions, dates, licences and dependency requirements come from the
crates.io API (`https://crates.io/api/v1/crates/<name>` and `.../<name>/<version>/dependencies`).
Dependency weight was measured with `cargo tree` in a throwaway project outside the repository.
Anything not checked this way is marked **not verified**.

---

## 1. Summary and recommendation

| Need | Use | New crates |
|---|---|---|
| Free / fly camera | `bevy::camera_controller::free_camera::{FreeCameraPlugin, FreeCamera, FreeCameraState}`, Cargo feature `bevy/free_camera` | 0 (the lockfile already resolves it) |
| Metric store with history | `bevy::diagnostic` (`DiagnosticsStore`, `Diagnostic`, `DiagnosticPath`, `Diagnostics`, `RegisterDiagnostic`) | 0 (always built) |
| GPU / render-pass timings | `bevy::render::diagnostic::RenderDiagnosticsPlugin` | 0 |
| Entity count, CPU/RAM | `EntityCountDiagnosticsPlugin`, `SystemInformationDiagnosticsPlugin` (feature `sysinfo_plugin`, already in Bevy's default features) | 0 |
| FPS text + frame-time bar graph | `bevy::dev_tools::fps_overlay::FpsOverlayPlugin`, Cargo features `bevy/bevy_dev_tools` + `bevy/render_dev_tools` | 0 (the lockfile already resolves it) |
| Panels listing any diagnostic (text only) | `bevy::dev_tools::diagnostics_overlay::{DiagnosticsOverlayPlugin, DiagnosticsOverlay}`, same features | 0 |
| Real plots (several series, axes, hover, zoom) | **Option A (recommended):** a generic `UiMaterial` graph built in-house, adapted from Bevy's frame-time graph (about 200 lines of Rust and WESL). **Option B:** `bevy_egui 0.43` + `egui_plot 0.37` | A: 0. B: 18 crates with minimal features |
| Chunk borders, AABBs, ray hits | `Gizmos` (immediate mode) plus `GizmoAsset` + `Gizmo` (retained), with a custom `GizmoConfigGroup` per toggle | 0 |

**Minimal dependency set:** no new crate. Add the Bevy features `free_camera`,
`bevy_dev_tools` and `render_dev_tools` to `game_client` behind the existing `dev` feature (or a
new `debug_tools` feature). I checked that `cargo tree --locked --offline -p game_client -F
"bevy/free_camera bevy/bevy_dev_tools bevy/render_dev_tools bevy/sysinfo_plugin
lightyear/metrics"` resolves **without changing `Cargo.lock`**: every crate involved is already
in the lockfile.

**Build in-house:**
1. Our own diagnostics, registered with `register_diagnostic`: `client/mesh_queue/*`,
   `client/chunks_loaded`, `net/rtt`, `net/bytes_in`, `net/bytes_out`; then, fed from the server,
   `server/tick_ms` and `server/bytes_out`.
2. A generic `GraphMaterial: UiMaterial`. Start from `bevy_dev_tools/src/frame_time_graph/`
   (`mod.rs` 128 lines plus `frame_time_graph.wesl` 67 lines, MIT OR Apache-2.0). Bevy's version
   always reads `FRAME_TIME`; ours would take a `DiagnosticPath` per graph node, a min/max (or
   auto) scale and a target line.
3. Gizmo groups: `ChunkBorderGizmos`, `HitboxGizmos`, `RayGizmos`. Each is toggled with a key
   through `GizmoConfigStore`.
4. Wiring between the free camera and the game's own camera, input and cursor grab (section 2.3).

**Escape hatch:** if we later want an entity/resource inspector or interactive plots, add
`bevy_egui 0.43` (`default-features = false, features = ["render", "default_fonts"]`) +
`egui_plot 0.37` + optionally `bevy-inspector-egui 0.38`, all dev-only. Their versions match Bevy
0.20 today (section 4).

---

## 2. Free / fly camera

### 2.1 What Bevy ships

- Crate `bevy_camera_controller` 0.20.1, re-exported as `bevy::camera_controller` (`bevy_internal/src/lib.rs`: `#[cfg(feature = "bevy_camera_controller")] pub use bevy_camera_controller as camera_controller;`).
  First-party controllers arrived in Bevy 0.18 ("First-Party Camera Controllers": `FreeCamera`, `PanCamera`; https://bevy.org/news/bevy-0-18/). 0.20 adds `PanOrbitCamera`, upstreamed from `bevy_editor_cam` (https://bevy.org/news/bevy-0-20/).
- Cargo features. These come from the `bevy` 0.20.1 `[features]` table and **none of them is in `default`**:
  - `free_camera = ["bevy_internal/free_camera"]`, which maps to `bevy_camera_controller/free_camera`. `cargo tree -e features` confirms it also turns on `bevy_internal`'s `bevy_camera_controller` feature, so the `bevy::camera_controller` path exists. Bevy's own example `free_camera_controller` declares `required-features = ["free_camera"]` only.
  - `pan_camera` (2D), `pan_orbit_camera` (CAD-style orbit, uses `MeshPickingPlugin`), `pan_orbit_gizmo`.
  - Bevy's own `dev` feature collection is `["debug", "bevy_dev_tools", "render_dev_tools", "file_watcher"]`. It does **not** include `free_camera`.
- API (`bevy_camera_controller-0.20.1/src/free_camera.rs`):
  - `FreeCameraPlugin` (unit struct). It adds `(run_freecamera_controller, rotate_freecam_to).chain()` to schedule `RunFixedMainLoop`, in `RunFixedMainLoopSystems::BeforeFixedMainLoop`, and uses `Time<Real>`.
  - `FreeCamera` (component, settings): `sensitivity` 0.2, `key_forward/back/left/right` = W/S/A/D, `key_up` = E, `key_down` = Q, `key_run` = ShiftLeft, `mouse_key_cursor_grab` = right mouse button (hold), `keyboard_key_toggle_cursor_grab` = M, `key_snap_reverse` = ControlLeft, `axis_top/right/front` = Numpad7/3/1, `walk_speed` 5.0, `run_speed` 15.0, `scroll_factor` ≈ ln(1.05) (the scroll wheel changes speed exponentially), `friction` 40.0, `rotation_speed`, `vertical_movement_axis: VerticalMovementAxis::{World (default), Local}`.
  - `FreeCameraState` (required component, added automatically): `pub enabled`, `pub pitch`, `pub yaw`, `pub speed_multiplier`, `pub velocity`, `pub rotation_curve`, and a **private** `initialized`.
  - The systems use `query.single_mut()` on `(&mut Transform, &mut FreeCameraState, &FreeCamera), With<Camera>`. With **two** `FreeCamera` cameras they silently do nothing.
  - The controller writes `CursorOptions::grab_mode` / `visible` on every `Window` itself (`Locked` while grabbing, `None` when disabled).
- The module documentation says: "do not hesitate to copy-paste the camera controller code into your own project". The file is about 480 lines, under MIT OR Apache-2.0.

### 2.2 Third-party alternatives (not needed)

| Crate | Latest | Released | Bevy | Licence | Note |
|---|---|---|---|---|---|
| `bevy_flycam` | 0.19.0 | 2026-07-17 | ^0.19 | ISC | no 0.20 release |
| `bevy_editor_cam` | 0.10.6 | 2026-11-10 | ^0.19 | MIT/Apache | upstreamed into Bevy 0.20 as `PanOrbitCamera` |
| `bevy_panorbit_camera` | 0.36.0 | 2026-10-20 | ^0.20 | MIT/Apache | orbit only, not a fly camera |
| `smooth-bevy-cameras` | 0.14.0 | 2025-05-03 | old | MIT | unmaintained for 0.20 |

### 2.3 Integration hazards in our client (from reading `crates/game_client/src/player/camera.rs` and `control.rs`)

- `OrbitCamera` / `follow_target` writes the camera `Transform` every frame, and `camera.rs` manages the cursor grab itself (Escape / focus loss). Both fight `FreeCamera`. While the free camera is on, gate `follow_target` and the grab system with a run condition, or use a second camera and toggle `Camera::is_active`. A second camera means duplicating the terrain material view settings and post-process components; one camera is simpler.
- The free camera's keys (WASD, E/Q, ShiftLeft) are the player's movement keys (`control.rs` reads `KeyCode::ShiftLeft` for sprint). While the free camera is on, stop writing `MoveActionState` (set `WriteMoveInput`). Otherwise the predicted player walks and the server moves it.
- On re-enable, the controller keeps stale `yaw`/`pitch`. `initialized` is private, so it only reads them from the `Transform` the first time. Set `FreeCameraState::{yaw, pitch}` from `transform.rotation.to_euler(EulerRot::YXZ)` when toggling on; `pitch` and `yaw` are public.
- Default speeds (5 and 15 units/s) are slow for a voxel world: scroll to scale, or set `walk_speed`/`run_speed`. Per INV-22 (every tunable in config), these belong in the client `client.ron` (done at C5: `free_camera` section).
- **Server-driven world:** chunk streaming and AOI are centred on the player on the server (AGENTS.md: the client generates no world). A free camera can only look at chunks already streamed around the player; it cannot "scout". A real spectator mode would need a server-side intent and validation, outside this scope.
- `FreeCameraPlugin` runs before `FixedMain`, but nothing in `game_sim` reads the camera `Transform`, so prediction is not affected. **Not verified at runtime.**

---

## 3. Diagnostics (data source for every graph)

All of this is in `bevy_diagnostic` 0.20.1, re-exported unconditionally as `bevy::diagnostic`.
The 0.19 → 0.20 migration guide has no diagnostics entry
(https://bevy.org/learn/migration-guides/0-19-to-0-20/, both halves of the page read).

### 3.1 Core API

- `DiagnosticPath`: `const fn const_new(&'static str)`, `new(impl Into<Cow<str>>)`, `from_components(iter)`, `as_str()`, `components()`. Segments are separated by `/` (for example `"system/cpu_usage"`).
- `Diagnostic`:
  - Constructor and builders: `Diagnostic::new(path)`, `.with_max_history_length(n)`, `.with_suffix(" ms")`, `.with_smoothing_factor(f64)`.
  - Read methods: `value()` (latest), `average()` (over the history), `smoothed()` (EMA), `history_len()`, `duration()`, `get_max_history_length()`, `values() -> impl Iterator<Item=&f64>` (oldest to newest), `measurements() -> impl Iterator<Item=&DiagnosticMeasurement>` (each has `time: Instant` and `value: f64`), `clear_history()`.
  - Public fields: `suffix`, `is_enabled`.
  - Smoothing: the EMA weight is `alpha = clamp(delta_secs / smoothing_factor, 0, 1)`, so it depends on elapsed time, not on sample count. NaN values are kept in the history but skipped by the EMA and the sum.
- `DEFAULT_MAX_HISTORY_LENGTH = 120`. With `max_history_length <= 1` only the last value is kept. At 144 FPS, 120 samples are 0.8 s: plots need `FrameTimeDiagnosticsPlugin::new(len)` (its smoothing factor is `2 / (len + 1)`) or our own diagnostics with a longer history.
- `DiagnosticsStore` (resource): `add`, `get`, `get_mut`, `get_measurement` (enabled only), `iter`, `iter_mut`. Internally it is a `HashMap<DiagnosticPath, Diagnostic, PassHash>`, so **`iter()` order is unspecified**. Sort by path before displaying or exporting. This also matters for anything that feeds the AI channel.
- `Diagnostics<'w, 's>` (system param): `add_measurement(&path, || value)`. The closure is evaluated only if the diagnostic exists and is enabled. Measurements go into a deferred buffer keyed by path and are applied at the system's sync point, so **one value per path per system run (the last one wins)**. Each value is timestamped with `Instant::now()`. That is fine on client and server, never in `game_sim` (INV-5).
- `RegisterDiagnostic` trait for `App` and `SubApp`: `app.register_diagnostic(Diagnostic::new(PATH).with_suffix(" ms"))`. It calls `init_resource::<DiagnosticsStore>()` itself. `DiagnosticsPlugin` (in `DefaultPlugins`) only initialises the store, plus `SystemInfo` when `sysinfo_plugin` is on.
- `LogDiagnosticsPlugin` / `LogDiagnosticsState` (`add_filter`, `set_timer_duration`, …) log diagnostics to the console periodically. They are useful headless on the server.
- Reference example: `bevy-0.20.1/examples/diagnostics/custom_diagnostic.rs` (`register_diagnostic` + `Diagnostics::add_measurement`).

### 3.2 Built-in diagnostic plugins (paths are the `DiagnosticPath` strings)

| Plugin | Paths | Feature / note |
|---|---|---|
| `FrameTimeDiagnosticsPlugin { max_history_length, smoothing_factor }` | `fps`, `frame_time` (ms), `frame_count` (history 0) | always available; our overlay already adds it |
| `EntityCountDiagnosticsPlugin { max_history_length }` | `entity_count` | always available |
| `SystemInformationDiagnosticsPlugin` | `system/cpu_usage` (%), `system/mem_usage` (%), `process/cpu_usage` (%), `process/mem_usage` (GiB) | Cargo feature `sysinfo_plugin` (in `default_platform`, so on in our client; `sysinfo 0.39.6` is already in the lockfile). Sampling runs as an async task. |
| `RenderDiagnosticsPlugin` (`bevy::render::diagnostic`) | `render/<span path>/elapsed_cpu`, `.../elapsed_gpu`, and with pipeline statistics `.../vertex_shader_invocations`, `clipper_invocations`, `clipper_primitives_out`, `fragment_shader_invocations`, `compute_shader_invocations` | GPU timestamps **only on Vulkan and DX12** (doc comment); elsewhere CPU time only. Needs the wgpu features `TIMESTAMP_QUERY` / `PIPELINE_STATISTICS_QUERY`; with the default `WgpuSettingsPriority::Functionality`, Bevy requests all adapter features (`settings.rs`, `renderer/mod.rs`). Custom passes record spans with `render_context.diagnostic_recorder()` → `time_span(encoder, "name")` / `pass_span(pass, "name")`; the guard **panics on drop unless `.end()` is called**. At most 256 timestamp queries per frame (`MAX_TIMESTAMP_QUERIES`). |
| `MeshAllocatorDiagnosticPlugin` | `mesh_allocator_slabs`, `mesh_allocator_slabs_size`, `mesh_allocator_allocations` | `bevy_render`; relevant for chunk meshes |
| `RenderAssetDiagnosticPlugin::<A>::new(suffix)` | `render_asset/<type name>` | count of GPU render assets |
| `MaterialAllocatorDiagnosticPlugin::<M>` | slabs, slab size, allocations for material `M` | `bevy_pbr`; usable with our `TerrainMaterial` (the generic parameter accepts it per its signature; **not verified** by compiling) |

### 3.3 Where our custom series come from

- **Client:** mesh queue counts (`MeshQueue::counts()`), loaded/meshed chunk counts (already computed in `overlay.rs`), RTT (`PingManager::rtt()`). The time spent in our own systems needs a `std::time::Instant` around the work, or tracing spans (skill `performance-profiling`).
- **Bandwidth:** lightyear 0.31 has a `metrics` feature (`lightyear_metrics`, built on the `metrics 0.24` / `metrics-util 0.20` crates; both already in the lockfile). It emits gauges `transport/send_bytes`, `transport/recv_bytes`, `channel/send_bytes{channel}`, `channel/recv_bytes{channel}`, `channel/send_messages`, `channel/recv_messages`, and counters `packets/send`, `packets/lost`, `packets/acked`, `transport/compression_saved_bytes`, … (found by grepping `lightyear_transport-0.31.0/src`). The registry is read through `MetricsRegistry::get_gauge_value / get_counter_value / get_histogram_mean / all_metrics`. **Gotcha:** `MetricsPlugin` calls `metrics::set_global_recorder`, which is **process-global**. In the `game` binary (client and integrated server in one process) both sides would write the same keys into one recorder, and a second `MetricsPlugin` logs "Failed to set global recorder". Either install it on the client only, or count bytes ourselves. `LinkStats` (per `Link`, no feature needed) has only `rtt` and `jitter`. Bridging lightyear metrics into `DiagnosticsStore` is a small system that copies gauges each frame.
- **Server tick time:** the server uses `MinimalPlugins` (`game_server/src/startup.rs`), which does not include `DiagnosticsPlugin`, but `register_diagnostic` creates the store anyway. The integrated server runs its own `App` on its own thread, so its `DiagnosticsStore` is **not** the client's. Getting `server/tick_ms` onto a client graph means sending it over the network (a debug-only message, with a `PROTOCOL_VERSION` bump) or using an in-process channel only in the `game` binary. This is a design decision for the wider effort (and for scope (c)).

---

## 4. Graph / plot UI options

### 4.1 Built into Bevy 0.20 (`bevy_dev_tools`, features `bevy_dev_tools` + `render_dev_tools`)

Modules in `bevy_dev_tools-0.20.1/src/lib.rs`. Those marked "render" are gated by the
`render_dev_tools` feature, which maps to `bevy_dev_tools/render`:

- `fps_overlay` (render): `FpsOverlayPlugin { config: FpsOverlayConfig }`.
  - `FpsOverlayConfig` (resource) fields: `text_config: TextFont`, `text_color`, `enabled`, `refresh_interval` (default 100 ms; below 50 ms it warns), `frame_time_graph_config: FrameTimeGraphConfig { enabled, min_fps (30), target_fps (60) }`.
  - System sets: `FpsOverlaySystems::{Customize, UpdateText}`. Constant: `FPS_OVERLAY_ZINDEX`.
  - It adds `FrameTimeDiagnosticsPlugin` and `FrameTimeGraphPlugin` if missing.
  - Its doc comment recommends a native overlay (for example `MTL_HUD_ENABLED=1` on Metal) for lower overhead.
- `frame_time_graph` (render): `FrameTimeGraphPlugin`, `FrametimeGraphMaterial { values: Handle<ShaderBuffer>, config: FrameTimeGraphConfigUniform }`, a `UiMaterial` drawn on a `MaterialNode`, with a WESL fragment shader.
  - **Hard-wired to `FRAME_TIME`.** `update_frame_time_values` rewrites every `FrametimeGraphMaterial` asset from `FRAME_TIME` each frame and draws bars on a log scale. It is not usable for other series as-is.
  - It panics ("Requires FrameTimeDiagnosticsPlugin") if `FrameTimeDiagnosticsPlugin` is not added first.
  - It is the template for our generic graph.
- `diagnostics_overlay` (render), new in 0.19 ("Diagnostics Overlay", https://bevy.org/news/bevy-0-19/):
  - Types: `DiagnosticsOverlayPlugin`, `DiagnosticsOverlay { title, items: Vec<DiagnosticsOverlayItem> }`, `DiagnosticsOverlayItem { statistic, path, precision }`, `DiagnosticsOverlayStatistic::{Value, Average, Smoothed (default)}`, `DiagnosticsOverlayStyle`, `DiagnosticsOverlayPlane`.
  - Presets: `DiagnosticsOverlay::fps()`, `::mesh_and_standard_material()`.
  - It draws draggable, collapsible bevy_ui windows (it needs `bevy_picking`, which our default features include).
  - It is **text only, no graphs**, and rebuilds the rows **once per second** (`on_timer(1 s)`) by despawning and respawning children.
  - It **panics** if someone reparents its content node.
  - Good for a quick "all diagnostics" panel, not for plots.
- `render_debug` (render): `RenderDebugOverlayPlugin`, `RenderDebugOverlay` / `GlobalRenderDebugOverlay { enabled, mode, opacity }`, and `RenderDebugMode::{Depth, Normal, MotionVectors, Deferred, DeferredBaseColor, DeferredEmissive, DeferredMetallicRoughness, DepthPyramid { mip_level }}`.
  - Keybindings are off by default: `RenderDebugOverlayKeybindings { enable_keybindings, cycle_mode: F1, cycle_opacity: F2 }`.
  - Useful later to debug the planned depth/normal outline post-process (skill `toon-rendering`). The camera must have the matching prepass (**not verified** which ones are required).
- `infinite_grid` (render, 0.19): `InfiniteGridPlugin`, `InfiniteGrid`, `InfiniteGridSettings`. Of little use in a voxel world.
- Always compiled with `bevy_dev_tools`: `picking_debug`, `states` (state transition logging), `inspection`, `EasyCameraMovementPlugin` / `CameraMovement` (scripted camera motion for screenshots, not a fly camera), `world_asset_helpers`. Behind other features: `easy_screenshot` (render), `schedule_data` (feature `schedule_data`), `ci_testing`.
- The 0.18 release notes mention `EasyScreenshotPlugin` / `EasyScreenRecordPlugin`. Screen recording (`screenrecording` feature, `x264`) is "currently not supported on Windows" (https://bevy.org/news/bevy-0-18/).

### 4.2 Third-party crates (crates.io API, checked 2026-12-08)

| Crate | Latest | Released | Bevy / egui requirement | Licence | Verdict |
|---|---|---|---|---|---|
| `bevy_egui` | 0.43.1 | 2026-10-10 | `bevy_* ^0.20.0`, `egui ^0.36`, rust-version 1.95 | MIT | **Compatible** (README table: bevy 0.20 → bevy_egui 0.43; the README on `main` already shows `0.43.2`, which is **not on crates.io yet**) |
| `egui_plot` | **0.37.0** for egui 0.36 (latest 0.39.0 needs egui 0.38) | 2026-08-05 | `egui ^0.36.0` | MIT OR Apache-2.0 | Use **0.37**, not the latest |
| `bevy-inspector-egui` | 0.38.0 | 2026-10-17 | `bevy_* ^0.20.0`, `bevy_egui ^0.43.0`, `egui ^0.36` | MIT OR Apache-2.0 | **Exists for 0.20** |
| `egui_dock` | 0.23.0 | 2026-12-02 | `egui ^0.38` | MIT | not compatible with bevy_egui 0.43 |
| `iyes_perf_ui` | 0.5.0 | 2025-05-20 | `bevy ^0.16` | MIT OR Apache-2.0 | **Dead for 0.20** (repo last pushed 2025-05-20, `main` still on 0.16) |
| `bevy_screen_diagnostics` | 0.8.1 | 2025-04-26 | `bevy ^0.16.0` | MIT OR Apache-2.0 | **Dead for 0.20** (repo last pushed 2025-04-26) |
| `bevy_mod_debugdump` | 0.17.0 | 2026-10-17 | `bevy_* ^0.20.0` | MIT OR Apache-2.0 | schedule graph to `.dot`; useful for (c), not for graphs |
| `bevy_vector_shapes` | 0.14.0 | 2026-10-12 | `bevy ^0.20`, `wgpu ^30` | MIT OR Apache-2.0 | 2D/3D shapes, could draw graphs, but is a whole renderer for little benefit |
| `bevy_polyline` | 0.14.1 | 2026-10-02 | not checked | MIT OR Apache-2.0 | not needed (gizmos cover it) |

**Weight measured with `cargo tree -e normal`** in a scratch project with `bevy = "=0.20.1"`
(default features), which has 373 crates on its own:
- `bevy_egui` default features + `egui_plot 0.37` add 26 crates: `egui/epaint/emath/ecolor 0.36.2`, `epaint_default_fonts`, `vello_cpu`/`vello_common`/`peniko`/`kurbo`/`fearless_simd` (egui's CPU rasteriser), `arboard` + `clipboard-win` (clipboard), `webbrowser` + `url`/`idna` (open_url), …
- `bevy_egui` with `default-features = false, features = ["render", "default_fonts"]` + `egui_plot` add **18 crates** (no clipboard, no URL opening).
- `bevy-inspector-egui 0.38` adds 5 more (`bevy-inspector-egui-derive` proc macro, `fuzzy-matcher`, `normpath`, `opener`).
- Compile time was **not measured**, because that would need a full build. egui is a large crate; expect tens of seconds of cold build and little impact on incremental builds, since it does not change. **Not verified.**
- `dynamic_linking`: bevy_egui depends on the individual `bevy_*` crates (not on `bevy`), which unify with the ones `bevy_dylib` links. I found no reported incompatibility (one web search, nothing relevant). **Not verified by a build.**

bevy_egui 0.43 usage (README on `main`, https://github.com/vladbat00/bevy_egui): add
`EguiPlugin::default()`, run UI systems in the `EguiPrimaryContextPass` schedule, and call
`contexts.ctx_mut()?`, which returns a `Result`, so the system returns `Result`.

### 4.3 Drawing graphs ourselves: options and cost

1. **`UiMaterial` + `ShaderBuffer` (recommended).** This is the same technique as Bevy's frame-time graph.
   - Cost: one UI node per graph and one storage buffer of N `f32` per graph, rewritten each frame. That is ≈ a few KB per frame on the bus, with no layout churn.
   - Work: about 200 lines (fork `frame_time_graph/mod.rs` and `.wesl`), plus a few text nodes for labels (min/max/current).
   - Note: in 0.20, `ShaderBuffer` stores its CPU data in an `AlignedVec` ("ShaderBuffer stores typed data in an AlignedVec…", 0.19 → 0.20 migration guide). Bevy's own code uses `buffer.clear()` / `buffer.extend(...)`; copy that.
   - Storage buffers are unavailable on WebGL2; irrelevant for a desktop client.
2. **bevy_ui bars (one `Node` per sample).** 120 samples × 4 graphs = 480 nodes whose `height` changes each frame means taffy relayout every frame. It works but is the most expensive and the ugliest; avoid it.
3. **2D gizmos on a dedicated overlay `Camera2d` + `RenderLayers`.** Line strips (`gizmos.linestrip_2d`) are cheap, but they need a second camera and screen-space coordinate handling. It is a reasonable fallback if the shader path is unwanted.
4. **egui_plot** (section 4.2): most features (axes, legends, hover, zoom, several series per plot) for the least code, at the price of 18 crates and a second UI system.

---

## 5. Gizmos for debug visuals

`bevy_gizmos` 0.20.1 (logic) + `bevy_gizmos_render` 0.20.1 (rendering). Both are already on in
our client through Bevy's `3d` → `3d_bevy_render` default features. Bevy re-exports them as
`bevy::gizmos` and `bevy::gizmos_render`. The 0.19 → 0.20 migration guide has no gizmo entry.
`Aabb3d` now lives in the new `bevy_shape` crate (0.20 migration guide: "bevy_shape split out
from bevy_math"); the gizmo doc examples import `bevy_shape::Aabb3d`.

- **Immediate mode (`Gizmos` system param).** Redrawn every frame; the cost is proportional to the number of line segments.
  - Methods: `line`, `ray`, `linestrip`, `arrow`, `sphere`, `cube(transform, color)`, `aabb_3d(impl Into<Aabb3d>, transform, color)`, `grid_3d(isometry, cell_count: UVec3, spacing: Vec3, color)` (builder with `.outer_edges()`), primitives.
  - `text(isometry, &str, font_size, anchor, color)` / `text_sections`: built-in stroke font, ASCII 32–126 only, new in 0.19 ("Text Gizmos"). Handy for chunk coordinates or block ids floating in the world.
- **Retained mode (`GizmoAsset` + `Gizmo` component)**, from `bevy_gizmos-0.20.1/src/retained.rs`.
  - `GizmoAsset` dereferences to a `GizmoBuffer`, so it has the same drawing methods.
  - `Gizmo { handle: Handle<GizmoAsset>, line_config: GizmoLineConfig, depth_bias: f32 }` requires `Transform`.
  - The doc comment says: "When drawing a greater number of static lines a `Gizmo` component can have far better performance than the `Gizmos` system parameter, but the system parameter will perform better for smaller lines that update often."
- **Groups and toggles.**
  - Declare a group: `#[derive(Default, Reflect, GizmoConfigGroup)] struct ChunkBorderGizmos;`, register it with `app.init_gizmo_group::<ChunkBorderGizmos>()` (trait `AppGizmoBuilder`, which also has `insert_gizmo_config`), and draw through `Gizmos<ChunkBorderGizmos>`.
  - Toggle at runtime: `GizmoConfigStore::config_mut::<T>().0.enabled`.
  - `GizmoConfig` fields: `enabled`, `line: GizmoLineConfig { width, perspective, style, joints, animation_offset }`, `depth_bias` (−1 = always on top, useful for ray hits behind terrain), `render_layers`.
- **Built-in helpers.**
  - `AabbGizmoConfigGroup { draw_all, default_color }` plus a per-entity `ShowAabbGizmo { color }`. It draws Bevy's render `Aabb` (mesh bounds), **not** our simulation hitbox. Draw hitboxes from `SimPos` + the `game_sim` collider size with `aabb_3d`.
  - `FrustumGizmoConfigGroup` / `ShowFrustumGizmo`, useful to debug culling once the free camera can leave the player camera.
  - `TransformGizmoPlugin` (0.19), for editors; not needed.

**Cost estimates for our cases** (reasoned from the code, **not benchmarked**):
- Chunk border of the current chunk + neighbours: 27 boxes × 12 edges = 324 segments in immediate mode, which is negligible.
- All loaded chunks: for example 2,000 chunks × 12 edges = 24,000 segments.
  - Use a retained `GizmoAsset` rebuilt only when the loaded set changes.
  - Better, draw only the chunk outlines on one horizontal layer, or only the column under the player. Minecraft's F3+G shows the current chunk's borders only.
- Targeted block outline and ray: a handful of segments per frame, immediate mode.
- Hitboxes: one `aabb_3d` per visible character, immediate mode.

---

## 6. Suggested shape (for the planning step, not implemented)

- `game_client` feature `debug_tools` (or reuse `dev`): `["bevy/free_camera", "bevy/bevy_dev_tools", "bevy/render_dev_tools"]`. Release builds keep the existing F3 text overlay. Decide whether gizmos and our own graphs should also ship in release. They cost nothing when hidden if their systems are gated with `run_if`, as the F3 overlay already is.
- Plugins, one per file under `crates/game_client/src/debug/` (repo rule):
  - `free_camera.rs`: wraps `FreeCameraPlugin`, toggles with a key, and gates the orbit camera and movement input.
  - `diagnostics.rs`: registers `client/*` paths and copies values each frame.
  - `graphs.rs`: generic `UiMaterial` graph.
  - `gizmos.rs`: gizmo groups and toggles.
- Key bindings: F3 is already taken by the overlay. The free camera's own defaults (M, right mouse button, Numpad 1/3/7) collide with nothing in the client today; a grep for `KeyCode::` found only F3 and ShiftLeft. Bevy's `RenderDebugOverlay` uses F1/F2 when enabled.
- `DiagnosticsStore::iter()` order is unspecified: sort by path for display and for any machine-readable export (scope (c)).

---

## 7. Sources

- Local sources, exact published versions: `bevy-0.20.1/Cargo.toml` (features), `bevy_internal-0.20.1/{Cargo.toml,src/lib.rs,src/default_plugins.rs}`, `bevy_camera_controller-0.20.1/src/{lib.rs,free_camera.rs}`, `bevy_dev_tools-0.20.1/src/{lib.rs,fps_overlay.rs,frame_time_graph/mod.rs,diagnostics_overlay.rs,render_debug.rs}`, `bevy_diagnostic-0.20.1/src/{lib.rs,diagnostic.rs,frame_time_diagnostics_plugin.rs,entity_count_diagnostics_plugin.rs,system_information_diagnostics_plugin.rs}`, `bevy_render-0.20.1/src/{diagnostic/mod.rs,diagnostic/internal.rs,settings.rs}`, `bevy_gizmos-0.20.1/src/{lib.rs,retained.rs,gizmos.rs,aabb.rs,grid.rs,stroke_text.rs,config.rs}`, `lightyear_metrics-0.31.0/src/{plugin.rs,registry.rs}`, `lightyear_link-0.31.0/src/lib.rs`, `lightyear_transport-0.31.0/src/{plugin.rs,channel/registry.rs,packet/stats_manager.rs}`.
- Bevy release notes: https://bevy.org/news/bevy-0-18/ (First-Party Camera Controllers, Easy Screenshot), https://bevy.org/news/bevy-0-19/ (Diagnostics Overlay, Text Gizmos, Interactive Transform Gizmo, Infinite Grid), https://bevy.org/news/bevy-0-20/ (Pan Orbit Camera; nothing on diagnostics or dev tools).
- Migration guide: https://bevy.org/learn/migration-guides/0-19-to-0-20/ (ShaderBuffer `AlignedVec`, `bevy_shape` split; no diagnostics, gizmo or camera-controller entries).
- crates.io API: https://crates.io/api/v1/crates/bevy_egui, `/egui_plot`, `/egui`, `/bevy-inspector-egui`, `/iyes_perf_ui`, `/bevy_screen_diagnostics`, `/bevy_flycam`, `/bevy_editor_cam`, `/bevy_panorbit_camera`, `/smooth-bevy-cameras`, `/bevy_mod_debugdump`, `/egui_dock`, `/bevy_vector_shapes`, `/bevy_polyline`, `/bevy_infinite_grid`, `/bevy_debug_grid`, and their `/<version>/dependencies` endpoints.
- bevy_egui README (compatibility table, usage): https://github.com/vladbat00/bevy_egui (raw `main` README).
- GitHub API for repository activity: https://api.github.com/repos/IyesGames/iyes_perf_ui, https://api.github.com/repos/laundmo/bevy_screen_diagnostics.

## 8. Not verified / open risks

- Nothing here was compiled or run inside the game. In particular:
  - the free camera's interaction with lightyear prediction and our cursor-grab system;
  - `MaterialAllocatorDiagnosticPlugin::<TerrainMaterial>` accepting an `ExtendedMaterial`;
  - which prepasses `RenderDebugOverlay` needs.
- GPU timings (`elapsed_gpu`) depend on the adapter exposing `TIMESTAMP_QUERY`. Per Bevy's doc comment they work only on Vulkan/DX12, and inside passes they need `TIMESTAMP_QUERY_INSIDE_PASSES`. Not tested on the developer's GPU.
- bevy_egui with `bevy/dynamic_linking` on Windows: no known issue found, not built.
- egui compile-time cost: not measured.
- lightyear `metrics` in the single-process `game` binary: the global-recorder collision is inferred from the code (`set_global_recorder` in `MetricsPlugin::build`), not observed.
