# game_client: local rules

The client displays and predicts. It decides nothing: everything it computes can be overwritten
by the server. This file holds the crate's **rules**. How each module works, and the tests that
pin it, is in its `//!` doc and in [`DESIGN.md`](DESIGN.md): read the module's section first (it
is not loaded automatically), and update it in the same commit when the behaviour changes.

Run: single player `cargo run -p game`; network dev `cargo run -p game_server` then
`cargo run -p game_client --features dev` (Bevy dynamic linking, never in release). After
touching a shader: `cargo nextest run --workspace -E 'test(shader_tests)'` compiles every one as the
game does, without a graphics card; how it looks still needs the game. After touching `src/debug/`
(the default runs do not build `debug_remote`), also run:

```sh
cargo clippy -p game_client -p game --features game_client/debug_remote,game/debug_remote \
  --all-targets --locked -- -D warnings
cargo nextest run -p game_client --features debug_remote --locked
```

## Authority and prediction

- The client predicts only the local player, with the `game_sim` code; the other players
  are drawn a little in the past between the states received (`net/players/smoothing.rs`): their
  `SimPos` is what the server sent and is never written; what is drawn of them (heading, clips,
  a name) reads `OtherPlayer::drawn` or the `Transform`. Never "fix" a divergence by modifying the received server state: find the source
  of non-determinism (skill `netcode-prediction`). The world comes from the server (the client
  generates none of it); flying and the view distance are the server's to grant.
- Input goes into `MoveActionState` (set `WriteMoveInput`, outside rollback), never directly into
  `PlayerInput`. Clips are picked from `SimVel`/`MoveState`, never from input.
- A placement names the aimed cell (`against` = the hit block, never rewritten);
  `game_sim::resolve_place` decides where the block goes, in the prediction as on the server.
- A `BlockChanged` revision gap is logged and the chunk marked stale: no re-request (INV-18).
- The player's chunk comes from its `SimPos`, never from its interpolated `Transform`.

## Server data, content and the network (ADR 0012, ADR 0014, ADR 0039)

- The client never builds a block registry: it plays with the server's, installed by the
  handshake. `Blocks` is not a resource before it: a system reading `Blocks` runs
  `run_if(resource_exists::<Blocks>)` (a missing resource panics). Every pre-game message is
  read every frame.
- No hard-coded block, colour or property. The content folder gives only looks; block looks come
  from appearance files and textures, never from `BlockRegistry::color` (the map colour) except
  for a block without a local appearance file. A block texture is
  32×32; with a `.mossmeta`, a vertical strip of 32×32 frames or tiles.
- Code defaults name no game content (`AppearanceSettings` is empty by default). A world
  missing content is never played "anyway" (ADR 0037). The client never touches world
  files: the `game` binary answers every `SoloRequest`.
- Invalid server data is logged and dropped, never a panic; a block id outside the installed
  registry writes nothing, applies nothing after it, and the client disconnects itself.
- Never apply world messages out of order, never ack on receipt: every `ChunkData`, valid or
  not, is acknowledged exactly once, when applied (else the server's window leaks).
- Never let `game_net::DEV_PRIVATE_KEY` into a build without the `dev` feature. A session
  started with an invitation is never retried.
- LAN peers may be anything: replies and announcements are bounded and decoded strictly, the
  world list never grows past its caps, and a LAN world is listed address first (a name proves
  nothing). The device id is never logged nor shown; a damaged file is an error, never replaced.
- Each place where the client disconnects itself names its cause first (`session::notify`).
- Network tests under link conditions never assert an exact step count or a lower bound, and
  space edits past the cooldown.

## The frame

- Every `Update` system goes in a stage of the frame, `schedule::ClientSet` (`Session`,
  `Controls`, `Receive`, `Send`, `Terrain`, `Scene`, `Ui`, `Motion`, `Debug`, chained once in
  `src/schedule.rs`): what runs in another stage is ordered by the stage alone, never by naming
  its systems. Inside a stage and in the other schedules, two of our systems touching the same
  data, or one of ours and a library's, are ordered, or `ambiguous_with` with the reason.
  `src/schedule/tests.rs` fails on an unstaged system or an unordered pair of the whole client, but
  cannot see conflicts on `Assets<T>` or through `Commands`: order those by hand, and what
  writes an asset in `PostUpdate` runs `.before(AssetEventSystems)` (else drawn a frame late).
- Nothing blocks the frame: chunks are meshed on `meshing::MeshThreads`, the other background
  work runs on `AsyncComputeTaskPool` tasks (never on the chunks' threads), what lasts more than a
  millisecond only while it has a place (`terrain::places::WorkPlaces`, ADR 0089), integrated-server
  mailboxes use `try_lock` and never wait, `LeavingWork` is polled, no name lookup in
  `parse_address`.
- On the main thread, never sample 34³ blocks via `VoxelWorld::block` nor convert vertex colours.
- Code that inserts a chunk calls `MeshQueue::chunk_loaded` right after; removal goes through
  `ChunkMeshes::unload`. Never sort every pending chunk per frame.
- Only the local player's edits (and their refusals) are remeshed in the frame
  (`LightWorker::show_now`, at most 8 chunks each), and again when their light lands. What the
  server changes goes through the queue (`show_together`), whatever its size. One exception: the
  blocks whose copies leave or get there (`terrain/fall/columns.rs`, `LightWorker::show_copies`), at
  most `MAX_DROP_CHUNKS` in a frame, their light off it. Both ways the chunks one change shows on
  are shown in one frame, never one before the other.
- Every write of `VoxelWorld` goes through `light::LightWorker`, which tells the moving parts what
  changed. A chunk is queued for meshing only once its arrival's light is published; no light
  event is dropped nor a send blocked.
- No per-frame diagnostic may walk every loaded chunk or chunk entity. Never use a chunk
  entity's `ViewVisibility` as "on screen".
- A new resource a session fills must be reset in `SessionReset` (`session::reset_on_leave`); one that holds something of
  the land shown, with the land (`session::land::reset_with_land`), and its entities carry `OfLand`: the player may go
  to another realm in the session (ADR 0109).

## Rendering and shading (ADR 0022, ADR 0042, ADR 0044)

- One shared `TerrainMaterial` per bucket (`ChunkMaterial` opaque, `CutoutMaterial` cutout,
  `TranslucentMaterial` fluids and translucent blocks, `FarMaterial` far tiles), else no batching. Every chunk mesh has the packed vertex
  layout or the lighter one (`vertex::looks`, ADR 0090: whole meshes only), its indices in 2 bytes where
  they fit: never Bevy's `compress_mesh`. A mesh that may change layout has both pipelines kept ready
  (`terrain::ready`), else it is gone until the new one is made.
- The card's memory is taken in blocks the size of the largest mesh slab, and slabs are trimmed
  to fit them (`terrain::slabs`): change neither alone. `game/memory` tells what is taken, what
  is used and by what.
- A mesh its shader draws outside its `Aabb` goes missing behind a hill (`terrain::covered`): give it
  bounds that hold all it may reach, or `NoFrustumCulling`.
- What is blended (`chunks::Blended`) is never `NoCpuCulling`: Bevy sorts and draws one by one all that
  it lists, seen or not (`terrain::culling`).
- An opaque or cutout chunk mesh may have its indices in runs (`terrain::facing`): its triangles are
  its vertices halved, never its indices over three, and its `Sides` go with it in the same frame.
- Shaders are embedded in the binary, never loaded from the content folder. `BlockTints`,
  `FrameLightBuffer`, `MovingTables` and `ModelCorners` are written in place, never through a material, never
  resized.
- A moving part (ADR 0059) is never an entity nor meshed again while it moves; a slot of
  `terrain::moving::passages` is given back only once no mesh drawn names it.
- A free model (ADR 0076) is quads in its chunk's `Bucket::Models`, never an entity a block;
  that bucket never counts as the chunk's land (`ChunkEntities::columns`).
- `random_quarter_turns` (mirrors `game_voxel`) and the skin shader (mirrors `SkinData::texel`)
  change together with their mirror. Turned UVs use `textureSampleGrad`, never implicit
  derivatives; an overlay layer's alpha is never coverage.
- Every lit material lights through `shade_lit` (`shading/lighting.wesl`), with no prepass and
  no shadow pass; never call `apply_pbr_lighting` nor sample a shadow map. Toon looks and cast
  shadows are shader pack content, never a base-game effect. What changes with the frame or the
  hour goes in `FrameLight` (binding 111), never in `ShadingLook`.
- One skin material for every player; one `CharacterMaterial` per source material, never per
  player (`LitMaterials::lit_of`, also for anything attached to a bone); per-player colour
  through a `MeshTag`, never the material. Clips, strides and contacts are the packs'
  (`assets/animations/`), never named in the code.
- `NoFrustumCulling` on a mesh of a character, an item or a part means "placed from the eyes" to
  `character/vertex.wesl`: only `character/from_eyes.rs` gives it.
- A new shader or material gets something drawn with it in `draw_everything`
  (`src/shading/shader_tests.rs`), or its test fails: no pipeline, so nothing compiled it.
- Every visual change comes with a before/after screenshot, shown to the owner.

## Sounds (ADR 0084)

- What starts a sound writes in `sounds::voices::Plays`; only `sounds/engine.rs` names Kira, and only `sounds/speaker.rs` opens a card, never in a test nor without a window.
- What the player does or a block becomes is watched in `happened` alone, for the eye and the ear.
- A recording is a pack's or a server's file: bounded and decoded through `sounds/recordings.rs`, never by Kira directly. No Bevy audio.

## Input and UI

- Every system reading the keys, mouse or cursor for the player runs under
  `run_if(player::input_gate::player_controls_active)`; a new wheel user also checks
  `control::wheel_sets_fly_speed`.
- What is drawn over the game and takes its keys carries `input_gate::KeysTaken` on its root (`#[require]`
  on the root's component), or `MouseTaken` when the player walks on: the gate names no screen.
- A key read for the player is an action of `src/input/action.rs`, read through
  `input::Actions` by its name, never a `KeyCode` (ADR 0049); Escape, F4, the F3 chords and the
  menus' own keys stay keys. A plugin whose systems read `Actions` calls `input::ensure`.
- Never read a controller for the interface: it presses the interface's keys (`player::pad`). In the game its buttons
  are actions (`input::Device::Pad`).
- Never read keys before the F3 chord system (`PreUpdate` after `InputSystems`). Bind by
  physical `KeyCode`.
- `ClientPhase` exists only in `AppState::Session`: run conditions take it as `Option`.
- Never the deprecated `bevy_ui::Interaction`/`bevy_ui::Button`; buttons are named by
  `UiButton { name }`. A menu action is sent once per press (its flag written at once). A screen's
  Back or Cancel carries `EscapePresses`: never a screen of its own reading Escape.
- What edits a value is a widget of `src/ui/` (switch, slider, cycler, text field), read from its
  `ValueChange<T>`. A hidden panel is despawned, never `Display::None` (Tab would stop in it);
  only a decoration is, by a `responsive` rule.
- The size of a text a player reads is a `ui::scale::text_size`, never a `FontSize::Px`; a background behind words goes through
  `ui::look::behind_words` or `framed`.
- What a player reads is a key of `content/mossholm/assets/lang/en.ron`, found through
  `texts::Texts` (or carried as a `Said`), never English in the code (ADR 0073); a new setting,
  choice, section or action has its entries there (`src/texts/tests.rs` names the missing ones).
  Logs, the F3 tools and `client.ron`'s comments stay English, written in place.
- A setting's row in the options comes from its `section!` metadata: never a row by hand. A
  slider whose changes are sent to the server says `on_release: true`.
- Test apps adding `menu::plugin` register `ClientPhase` and `ButtonInput<KeyCode>`.

## Settings (ADR 0020, INV-22)

- Every client tunable is a field of a settings resource whose `Default` is the code default,
  and of its `section!` (`src/settings/sections.rs`); a new section is also a line of the
  `sections!` table (`src/settings/layer.rs`). Never a tunable `const` or a `std::env` read
  outside `src/settings/`.
- `ClientSettings::insert_into` runs before any plugin; plugins only `init_resource`.
- The file recovers: never make a file error fatal, never write environment overrides into it.
- In game, `client.ron` is written only through `SettingsStore` (ADR 0048): one writer thread,
  never a write on the main thread, never a file the start-up found read-only, unreadable or
  newer; the `.bak` is made once a session. A faulty file is kept as `.faulty`, told on the title.
- In game, a setting changes only through `settings::change_setting`; a field read once at
  start-up says `apply: Apply::Restart` in its `section!`.
- Paired range bounds: section ranges never overlap, code uses `max` then `min`, never `clamp`.
- `config/client.ron.example` (the repository's) is generated: `cargo xtask config-template`.

## Structure (ADR 0018)

- No dependency on `game_persistence` or `sqlx`; never a normal dependency on `game_server`
  (dev-dependency allowed). No secret in the binary.
- The top-level modules have an order, `crates/xtask/src/deps_check/domain_order.txt`: one uses only those
  before it (`cargo xtask deps-check`). A new one gets its line there. Before listing a link that goes up,
  pass the value as an argument, or move what is needed to the lower one. No link goes up today. What
  runs before or after a system of a higher module names a step (`SystemSet`) the lower one declares.
- `net` and the other modules are private: a new item a binary needs gets a targeted `pub use`
  at the root; `pub(super)` only for a parent and its tests.
- Grid and fixed-point conversions live in `src/coords.rs` and `src/units.rs`: never inline.
- With `StopRequests::Flag`, Bevy's Ctrl+C handler stays disabled (two handlers would fight).
  Bevy APIs change with every minor version: check names in the Bevy 0.20 docs, not memory.

## Debug tools and the agent channel (ADR 0027, INV-20)

- Debug tunables live in `DebugSettings`, the channel's in `RemoteSettings`: never a new
  tunable `const`. Hidden tools cost nothing but a visibility or config check.
- A new overlay value goes into `status::StatusSource::gather` first, then `overlay::lines::status_lines`
  and `StatusJson`. Never present a client hypothesis as a confirmed edit refusal reason.
- The channel binds `remote::http::ADDRESS` (127.0.0.1), never configurable; its request checks
  are never weakened, its token never logged; `debug_remote` never in default or player builds.
- A new method goes through `remote::add_method`; never re-add a mutating built-in. Handlers
  never block; parameters `deny_unknown_fields`, bad input a typed error.
- **Without a window** (`remote.offscreen`, ADR 0054, `src/debug/remote/offscreen.rs`): winit is
  absent and the primary `Window` is data only. Player code reads that entity (`PrimaryWindow`),
  never winit, and works in both cases. Only the `Camera3d` of `Startup` is pointed at the image:
  a second camera that draws to the screen has to be too. Proof on the real game, nothing opens:
  `cargo xtask menu-check <game> --offscreen`.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| App, run, stop, units | `src/lib.rs`, `src/main.rs`, `src/stop.rs`, `src/coords.rs`, `src/units.rs` | Structure and running |
| `client.ron`, sections, environment; what a setting is; the picture's settings and what applies them | `src/settings/`, `src/fields.rs`, `src/video_options.rs`, `src/video.rs` | Settings |
| App states, leaving, notices | `src/app_state.rs`, `src/session.rs` | App states and session |
| Title, solo, multiplayer, pause, console | `src/ui/`, `src/menu/`, `src/looks.rs`, `src/console.rs` | Menus and console |
| Pictures of what a menu lists: asked for, held, shown | `src/previews.rs` | Menus and console |
| Searching a list, its field and its keys; the worlds found and their order | `src/search.rs`, `src/ui/search.rs`, `src/menu/solo/view.rs` | Menus and console |
| A long list: which rows are built, their heights, its keys, `reach` | `src/ui/long.rs`, `src/ui/window.rs` | Menus and console |
| A choice in a list that opens or in radio buttons; what is open over a menu; what is said beside an element | `src/ui/choice.rs`, `src/ui/popup.rs`, `src/looks/choices.rs`, `src/looks/tips.rs` | Menus and console |
| What may be done with an item, in a list that opens (`Actions`) | `src/looks/actions.rs` | Menus and console |
| Gradients, shadows, tints; what breathes in a menu | `src/ui/look.rs`, `src/ui/breathing.rs` | Menus and console |
| Larger words, contrast, the opacity of what is over the game | `src/ui/scale.rs`, `src/ui/theme.rs`, `src/ui/fade.rs` | Menus and console |
| What an element of the interface is and where it comes from (F3+I) | `src/debug/interface.rs`, `src/ui/origin.rs`; noted by `game_content`'s `screens::provenance` | Debug |
| The menus read again (F3+R): each look drawn again, the player where they were | `src/menu/again.rs`, `src/looks/again.rs` | Menus and console |
| What just happened, told for a few seconds (`Tell`) | `src/messages.rs` | Menus and console |
| The picture of a world, taken as the pause opens | `src/world_picture.rs`, `src/world_picture/` | Menus and console |
| Displays of the player's gauges (ADR 0086) and of what scripts say | `src/hud.rs`, `src/looks.rs`, `src/looks/gauges.rs` | Menus and console, "Gauges on the screen" |
| Which place each has over the game, and the screen where the player arranges them | `src/ui/places.rs`, `src/ui/places/`, `src/looks/sizes.rs`, `src/menu/displays.rs` | Menus and console, "Who has which place over the game" |
| Stacks lying in the world: followed, drawn, heard (ADR 0091) | `src/lying.rs`, `src/character/held/lying.rs` | Characters, "Stacks lying in the world" |
| What flies near the player, what is drawn (ADR 0106) | `src/flying.rs`, `src/player/control/consuming.rs`, `src/character/held/lying.rs` | Characters, "What is drawn and what flies" |
| Creatures near the player: followed, drawn (ADR 0096) | `src/creatures.rs`, `src/creatures/`, `src/character/creatures.rs`, `src/character/animation/creature.rs` | Characters, "Creatures" |
| Critters, the small life each client has for itself (ADR 0103) | `src/critters.rs`, `src/critters/`, `src/character/creatures/critters.rs` | Characters, "Creatures" |
| How statuses and harms are seen: list, colours, lean (ADR 0086) | `src/statuses.rs`, `src/statuses/`, `src/character/statuses.rs`, `src/shading/tints.rs` | Characters, "Statuses and harms" |
| Death: its screen, the dead hidden (ADR 0086) | `src/menu/death.rs`, `src/net/death.rs`, `src/character/own_view.rs` | Menus and console, "The death screen" |
| The words shown, the language | `src/texts.rs` | Texts |
| Roles and pictures of items in a text | `src/ui/rich.rs`, `src/screens/pictures.rs` | Texts, "Roles and pictures" |
| Mod screens (ADR 0071) | `src/screens.rs`, `src/screens/` | Mod screens |
| The keyboard on the slots of a screen | `src/screens/keys.rs` | Mod screens, "The keyboard on the slots" |
| Connection, pre-game, chunks, edits, LAN | `src/net/` | Network |
| A session drawn from the server's files | `src/server_content.rs`; fetched by `src/net/server_files.rs` | Network, "A server's files" |
| Meshing, materials, culling, falls | `src/terrain/` | Terrain meshing and rendering |
| Far view: tiles, meshing, drawn mask, far plane, request | `src/terrain/far.rs`, `src/terrain/far/`, `src/net/far_view.rs` | Far view |
| The hour here, what the sky looks like | `src/skies.rs`, `src/skies/` | Light and shading, "The hour" |
| Particles (ADR 0083) | `src/particle_options.rs`, `src/particles.rs`, `src/particles/`, `src/shading/particles.rs`, `src/character/particles.rs` | Particles |
| What happens to blocks, what players do: seen and heard | `src/happened.rs`, `src/happened/`, `src/cells.rs` | What happens in the world |
| Sounds (ADR 0084) | `src/sounds.rs`, `src/sounds/`, `src/character/sounds.rs` | Sounds |
| Light thread, shading, fog; what they follow each frame | `src/terrain/light/`, `src/shading/`, `src/scene_light/` | Light and shading |
| Looks and textures from packs | `src/content.rs`, `src/block_textures.rs`, `src/block_textures/` | Content |
| Actions and their keys | `src/input.rs`, `src/input/` | Player: camera, aiming and edits |
| A controller: the keys it presses in the interface, its look | `src/player/pad.rs`, `src/input/pad.rs` | Player: camera, aiming and edits, "A controller" |
| Camera, crosshair, aim, fly; what marks the local player | `src/player/`, `src/local_player.rs` | Player: camera, aiming and edits |
| Player model, skins, looks | `src/character/` | Characters |
| The player's character in a screen (`Figure`) | `src/character/portrait.rs`, `src/character/pieces.rs`, `src/character/raster.rs`, `src/screens/figure.rs` | Characters, "The character in a screen" |
| F3, F4, metrics, inspector | `src/debug/` | Debug tools |
| `debug_remote` JSON-RPC | `src/debug/remote.rs`, `src/debug/remote/` | Agent debug channel |
