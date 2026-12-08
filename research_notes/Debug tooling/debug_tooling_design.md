# Debug tooling: design and practice

Research note, 2026-12-08. Scope: design and practice for developer debug tooling (free camera,
fly/noclip, in-game graphs, debug views, an agent-usable channel). Bevy and lightyear APIs are out
of scope. Claims taken from a source carry its URL inline. Claims marked **[unverified]** come
from general knowledge and were not confirmed in a source during this research. **[repo]** marks a
fact read in this repository.

Starting point **[repo]**: `crates/game_client/src/debug/overlay.rs` is a Minecraft-style F3 text
panel (FPS + smoothed frame time, position/block/chunk/local, velocity, `MoveState`, facing,
targeted block, loaded/meshed chunks, mesh queue counts, tick, protocol version, connection state +
RTT). Hidden it costs one key check. Movement is a deterministic integer simulation in `game_sim`
(`physics/player.rs`, `step_player`) run by both the server and the predicting client from a
`MoveInput { yaw: u16, buttons: u8 }` (bit 7 unused, giving it a meaning is a protocol bump).
Current bindings: WASD, Space (jump), Left Shift (sprint), Left Ctrl (sneak), 1 to 9 (block bar),
mouse left/right (edit), Escape (cursor), F3.

---

## 1. Minecraft Java Edition

### F3 screen
- Sections: performance, position, system specs, chunk generation/rendering, entity spawn counts,
  heightmap, memory, "looking at" (block, fluid, entity). Since 1.21.9 (25w31a) each line can be
  set to Off / In Overlay / Always, the default screen shows less, and a configuration menu
  separates "Debug Screen Text" from "Debug Renderers"; it moved to **F3+F6** in 1.21.9-pre4.
  26.4 snapshot 2 redesigned the overlay for readability (FPS first, then position, then server
  and packet info, then a help section listing debug controls).
  https://minecraft.wiki/w/Debug_screen ,
  https://www.minecraft.net/en-us/article/minecraft-26-4-snapshot-2 ,
  https://beebom.com/minecraft-26-4-snapshot-2-adds-a-cleaner-f3-debug-screen-and-improves-fog/
- The `reducedDebugInfo` game rule hides position, looking-at, chunk status, light, biome...
  but keeps FPS, TPS, memory, render stats. Server tick time (MST) is shown only in singleplayer;
  the server tick chart only in singleplayer or to operators. https://minecraft.wiki/w/Debug_screen
  Lesson: server-side diagnostics are a privilege, client-side ones are not.

### F3 + key combos (https://minecraft.wiki/w/Debug_hotkey)
| Combo | Effect |
|---|---|
| F3+A | reload all chunks (remesh) |
| F3+B | entity hitboxes |
| F3+C | copy position as a `/tp` command; hold 10 s = forced debug crash |
| F3+D | clear chat |
| F3+G | chunk borders |
| F3+H | advanced item tooltips (ids, durability) |
| F3+I | copy targeted block/entity data as a command (server copy is operator only) |
| F3+L | start/stop a profiling capture |
| F3+N | toggle Spectator <-> previous game mode (needs `/gamemode` permission) |
| F3+P | toggle pause on focus loss |
| F3+S | dump dynamic textures |
| F3+T | reload resource packs |
| F3+1 / 2 / 3 / 4 | profiler chart / FPS (+ TPS) charts / network charts (bandwidth + ping) / lightmap (26.1) |
| F3+F4 | game mode switcher |
| F3+F6 | debug options screen |
| F3+Esc | pause without menu (singleplayer) |

Disabled by default behind a JVM debug property: F3+W wireframe, F3+F fog, F3+E chunk section
paths, F3+O frustum-culling octree, F3+U freeze and show the view frustum, F3+V section visibility.
Same page. Lesson: the rendering-internals views exist but are not in the player build.

### Charts (F3+1/2/3)
- 23w33a (1.20.2) replaced Shift/Alt/Ctrl+F3 by **F3+1 (profiler), F3+2 (FPS and TPS), F3+3
  (bandwidth and ping)**; several charts can be shown at once; the layout is kept when F3 is
  reopened. https://minecraft.wiki/w/Java_Edition_23w33a
- FPS chart: last 240 frames, bar height = frame time, min/avg/max above, colour from green to
  yellow to red by frame time. https://minecraft.wiki/w/Debug_screen . An older wiki copy says the
  chart has reference lines at 1/60 and 1/30 s per frame (the copy renders them as "160 and 130",
  fractions lost). https://minecraft.miraheze.org/wiki/Chunk_updates
- TPS chart (redesigned 24w04a, 1.20.5): last 240 ticks, **stacked** bars: dark red = main tick
  logic, light brown = scheduled tasks, purple = everything else, top = idle time until the next
  tick (green/yellow/red with lag). min/avg/max computed on the busy part only.
  https://minecraft.wiki/w/Java_Edition_24w04a
- Ping chart: last 240 pings. Bandwidth chart: last 240 packets, small packets cyan, large light
  purple, min/avg/max in KiB. https://minecraft.wiki/w/Debug_screen

### `/tick` (1.20.3, 23w43a, permission level 3) https://minecraft.wiki/w/Commands/tick
`query` (rate, average tick time), `rate <tps>` (1 to 10000), `freeze`/`unfreeze`,
`step [n]` (only while frozen), `step stop`, `sprint [time]` (run as fast as possible, then
report timings), `sprint stop`. While frozen, **players keep moving** (and what they ride).

### Profiling
- `/debug start|stop` (level 3): profiler session; stop reports average TPS. `/debug function`
  traces a function to a text file. https://minecraft.wiki/w/Commands/debug
- `/perf start|stop` (level 4, dedicated server only; F3+L in singleplayer): 10 s capture to a ZIP
  with `profiling.txt`, JVM/CPU/tick metrics as CSV, per-dimension entity/chunk data, server
  config. https://minecraft.wiki/w/Commands/perf

### Spectator and flying
- Spectator: always flying, passes through blocks, cannot interact, invisible to mobs; scroll wheel
  and sprint change flight speed; can "possess" an entity's view. Granted by `/gamemode spectator`
  or F3+N / F3+F4 (permission needed). https://minecraft.wiki/w/Spectator
- Abilities are **server-granted**: the clientbound Player Abilities packet carries the flags
  `invulnerable`, `flying`, `can_fly`, `instant_break`, plus `flying_speed` and a walking speed;
  the serverbound packet carries only `is_flying`.
  https://azalea.rs/src/azalea_protocol/packets/game/c_player_abilities.rs.html ,
  https://azalea.matdoes.dev/src/azalea_protocol/packets/game/s_player_abilities.rs.html .
  The server kicks a survival player who flies without `allow-flight` ("Flying is not enabled on
  this server"). https://minecraft.wiki/w/Server.properties ,
  https://xgamingserver.com/docs/minecraft/fix-kicked-for-flying
- Agent-relevant: the **Minecraft Server Management Protocol** (1.21.9, 25w35a): JSON-RPC 2.0 over
  WebSocket, off by default, bearer-token secret, TLS on by default, binds `localhost` by default,
  `rpc.discover` returns the method schema. https://minecraft.wiki/w/Minecraft_Server_Management_Protocol .
  RCON (TCP, refuses to start with a blank password). https://minecraft.wiki/w/Server.properties

**What makes it useful**: one modifier key (F3) that namespaces every tool and never collides with
gameplay; toggles that persist; graphs that are *time series of the last N samples* with
min/avg/max, not a single smoothed number; stacked tick bars that say *where* the time went;
copy-position-as-command for reproducible bug reports; server data gated by permission; `/tick
freeze/step` to inspect a state frame by frame.

---

## 2. Open-source voxel games

### Veloren (Rust)
Source: GitLab `veloren/veloren` master, read on 2026-12-08.
- Default bindings (`voxygen/src/settings/control.rs`): F3 `ToggleDebug`, **F7 `ToggleEguiDebug`**
  (behind the `egui-ui` cargo feature), H `Fly`, L free look, 0 `CycleCamera`.
  https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/settings/control.rs ;
  player-facing list: https://wiki.veloren.net/wiki/Controls (F1 help, F2 hide UI, F3 FPS and
  debug info, F4 screenshot, F6 nametags).
- The F3 text (`voxygen/src/hud/mod.rs`) shows TPS, frame time **and frame variance**, ping,
  coordinates, velocity and glide ratio, orientation, look direction, chunk counts (total /
  visible / shadow), figures, particles, lights, audio channels.
  https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/hud/mod.rs
- The egui "Debug Control" window (`voxygen/egui/src/lib.rs`) has checkboxes for: Admin Commands,
  ECS Entities (table: id, pos, vel, name, body, poise, character state), Frame Time (an
  `egui_plot` line chart), Experimental Shaders, Show Debug Vectors, plus egui's own inspection
  windows; selecting an entity opens collapsible sections (General, Stats, Body, Pos, Poise,
  Buffs). https://gitlab.com/veloren/veloren/-/raw/master/voxygen/egui/src/lib.rs
- **Free camera** = `CameraMode::Freefly`, a client-side camera mode (50 u/s, x5 boost). The
  cycle to it is gated on `is_moderator`, with the comment: "This is an easily bypassed
  clientside check. The server should do its own filtering of which entities are sent to clients
  to prevent abuse." https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/session/mod.rs ,
  https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/camera.rs
- Fly (`GameInput::Fly`) is sent to the server as an input (`InputKind::Fly`), i.e. movement
  stays simulated with the same input path. Build mode is a server component (`CanBuild`) toggled
  by `/build`. https://gitlab.com/veloren/veloren/-/raw/master/server/src/cmd.rs
- Commands carry a required role (Admin/Moderator); dev-useful ones: `/goto`, `/jump`, `/site`,
  `/tp`, `/time`, `/time_scale`, `/reload_chunks`, `/spawn`, `/debug_column`, `/kit`,
  `/server_physics` ("Set/unset server-authoritative physics for an account"), `/sudo`.
  Client commands (`/experimental_shader`, `/clear`) live in the same chat box.
  https://book.veloren.net/players/commands.html

### Luanti (Minetest)
- Keys: F5 cycles debug display (off / info / info + profiler graph / info + wireframe), F6
  profiler, F10 console, K fly, J fast, H noclip (only works with fly on), F3 fog, F1 HUD.
  Since 5.12.0 bindings are by physical key location.
  https://docs.luanti.org/for-players/controls/ , https://docs.luanti.org/for-creators/debug/
- First debug row: version, FPS, drawtime, dtime jitter, view range, RTT; second: position, yaw,
  pitch, pointed node. Wireframe needs the `debug` privilege; a game can restrict the debug view
  and the `debug` privilege overrides it. https://docs.luanti.org/for-creators/debug/
- **fly / fast / noclip / teleport / debug are server privileges**, granted with `/grant`.
  https://docs.luanti.org/for-players/privileges/
- But **movement is client-authoritative**: "The server's design allows the client to handle the
  physics"; noclip detection is an open problem. https://wiki.minetest.org/Anticheat . The engine
  check `PlayerSAO::checkMovementCheat` is only a speed heuristic (considers `fast`, not `fly` or
  `noclip`, no collision check, downward motion not checked) and rolls back to the last good
  position. https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/player_sao.cpp
  Lesson for us: privileges are the right *UX model*, but Luanti's enforcement is not; ours
  must be the simulation itself.

### Vintage Story
Client commands start with `.`, server commands with `/` (client page verified for 1.15, marked
outdated). https://wiki.vintagestory.at/List_of_client_commands
- `.debug wireframe entity|chunk|serverchunk|region|blockentity|ambsounds` (entity: selection
  boxes blue, collision boxes red), `.debug normalview` (normals instead of textures),
  `.debug renderers`, `.debug find`, `.reload shapes|textures|lang` (hot reload), `.tfedit`
  (transform editor), `.gui` (hide all GUI), `.logticks`.
- Server `/debug`: `logticks [ms]` (log a tick breakdown when a tick exceeds the threshold),
  `chunk stats|queue|printmap|here|resend|relight`, `sendchunks 0|1`, `netbench`, `tickhandlers`.
  https://wiki.vintagestory.at/index.php/List_of_server_commands/debug
- Lesson: the **client/server prefix split** (`.` vs `/`) makes it obvious which side runs a
  command; "log a tick only when it exceeds N ms" is cheap and very effective.

---

## 3. Industry practice

- **Source `net_graph`**: fps, ping, in/out rates, loss, choke, lerp (interpolation delay) whose
  colour changes when it is wrong. Secondary sources only (the Valve wiki refused automated
  fetches): https://blog.cs.money/en/esports/how-to-use-net_graph/ ,
  https://skinport.com/blog/csgo-netgraph-guide . Cheats: `sv_cheats` is a server-side switch;
  `FCVAR_CHEAT` commands/variables cannot be used in multiplayer unless the server enables it, and
  a client joining a server without cheats has its cheat variables reset (search snippet of
  https://developer.valvesoftware.com/wiki/Console_command_flags and
  https://developer.valvesoftware.com/wiki/Sv_cheats). Exact net_graph line layout **[unverified]**.
- **Unreal**: `stat unit` shows Frame / Game / Draw / GPU / RHIT times, "Frame close to Game =
  game thread bound, close to Draw = render bound"; `stat unitgraph` plots it; `stat net`,
  `stat game` (gameplay tick timings).
  https://dev.epicgames.com/documentation/en-us/unreal-engine/stat-commands-in-unreal-engine .
  Network emulation: `NetEmulation.PktLag / PktLagVariance / PktJitter / PktLoss /
  PktIncomingLoss / PktDup / PktOrder / PktIncomingLagMin|Max / PktEmulationProfile`, settable
  from console, command line, ini, or editor checkbox with "Average"/"Bad" profiles.
  https://dev.epicgames.com/documentation/en-us/unreal-engine/using-network-emulation-in-unreal-engine ,
  https://dev.epicgames.com/documentation/en-us/unreal-engine/console-commands-for-network-debugging-in-unreal-engine .
  `p.NetShowCorrections` draws the client's wrong position (red) and the server-corrected one
  (green) on each movement correction; `p.NetCorrectionLifetime` keeps them on screen (unofficial
  cvar wiki: https://indxzero.github.io/ue544cvarwiki/articles/p.netshowcorrections ; engine API:
  https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Engine/UCharacterMovementComponent/OnClientCorrectionReceived).
  `UCheatManager` is "not instanced in shipping builds"; cheats are gated by
  `AGameModeBase::AllowCheats` on the server. https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Engine/UCheatManager ,
  https://forums.unrealengine.com/t/cheat-manager-is-working-in-shipping-build/479255
- **Overwatch (Tim Ford, GDC 2017)**, via a transcript: fixed 16 ms command frames (7 ms in
  esports); client/server views drawn side by side (green = client view, yellow = server view)
  to explain hits; tests at 0/150/250/300/1000 ms; a rare misprediction reproduced by setting
  **60 % packet loss** and trying for 20 minutes; killcam replays fed into a second ECS world as
  if live. Talk: https://gdcvault.com/play/1024001 ; transcript (Chinese):
  https://juejin.cn/post/6844903635864780813
- **Frame time, not FPS**: frame time is linear, FPS is not (20 to 30 FPS costs the same 16.7 ms
  as 30 to 60), rates of sub-systems cannot be summed. https://cgvr.cs.ut.ee/frame-rate-vs-frame-time/ ,
  https://uucidl.github.io/use-frame-time-not-frame-rate-when-working-on-performance.html .
  Averages hide stutter; use percentiles (99th percentile frame time, "1 % lows"), an approach
  popularised by The Tech Report's "Inside the second" (2011).
  https://developer.nvidia.com/content/analysing-stutter-%E2%80%93-mining-more-percentiles-0 ,
  https://rog.asus.com/ea/articles/guides/what-are-1-lows-how-to-monitor-and-fix-stutters-in-your-pc-games/ .
  Note the two definitions differ: the 99th percentile *threshold* vs the *mean of the slowest
  1 %*; label which one is shown.
- **Budget lines**: Unity's Profiler "Highlights" marks frames exceeding the target frame time and
  draws CPU/GPU time relative to it. https://docs.unity3d.com/Manual/ProfilerHighlights.html .
  Minecraft's 1/60 and 1/30 s lines (above). For a 30 Hz server tick the line is 33.3 ms.
- **Dev tools out of shipped builds**: Unreal strips the cheat manager from Shipping and forum
  answers advise a custom allowlisted console rather than shipping the stock one (links above).
  Minecraft keeps wireframe/frustum views behind a JVM debug property (above). This repo already
  has the pattern: the `dev` cargo feature is the only build able to connect with the dev key
  **[repo]**.

---

## 4. Fly / noclip with an authoritative server and client prediction

Two different features that are often conflated:

| | Free camera (detached) | Fly / noclip movement |
|---|---|---|
| What moves | only the render camera | the player entity (`SimPos`) |
| Who decides | client only | server (capability), client predicts |
| Network | nothing sent; the player stands still (zero input) | `MoveInput` as today + a replicated mode flag |
| Chunks visible | only those the server already streams around the **player** (INV-18: the client never names a chunk) | streaming follows the player, so new terrain loads |
| Cheat risk | wall-hack/ESP-style viewing of what is already replicated; mitigated by server-side interest management, as Veloren's comment says | none if the server grants and simulates it |
| Cost here | small: client camera system only | `game_sim` movement mode, replicated component, server command + permission, protocol bump |

Precedents:
- **Veloren**: free camera is client-side, gated only by an admitted "easily bypassed" client
  check; protection comes from what the server replicates. Fly is an input to the simulation.
- **Minecraft**: flight and spectator are **server-granted abilities**; the client only reports
  `is_flying`; unauthorised flight gets kicked.
- **Luanti**: fly/noclip/fast are server **privileges** (good UX), but physics is client-side, so
  enforcement is weak (bad model for us).

Why fly must be server-granted here **[repo + reasoning]**: the server runs `step_player` on the
same `MoveInput`. If the client flies and the server does not, every tick is a misprediction and
the client is rubber-banded to the ground; if the client could declare "I am flying" the server
would accept a state from the client (violates INV-01). So the mode must be (a) decided by the
server, (b) part of the predicted state so prediction and replay agree, (c) a rule known to both
sides (INV-22: simulation rules the prediction depends on are never server-only). Fly speed must be
capped server-side so streaming (interest cylinder, byte budget) keeps up.

**Recommendation**
1. **Build the free camera first** (client-only, F4-style toggle). It needs no protocol change, no
   server work, no sim change, and covers most "look at the meshing/AO/chunk border from outside"
   needs. While detached, keep sending a neutral `MoveInput` (yaw kept, no buttons) so the player
   stays still and prediction stays trivial. Allow it freely in `dev` builds; in non-dev builds
   either remove it or gate it on a server-granted `debug` capability (visible-only of already
   replicated data). Show a clear "FREE CAMERA" banner so nobody thinks the game froze.
2. **Defer fly/noclip** until there is a permission model (server commands with roles) and the
   integrated-server single player grants the host all capabilities, like Minecraft's "cheats
   allowed". Then implement it as a `game_sim` movement mode (`Walk | Fly | Noclip`) in a
   replicated, predicted component set only by a server command; reuse the existing buttons
   (Space = up, Ctrl = down while flying; Shift = faster), which means *no new input bit*, but the
   semantics of SNEAK change in fly mode, so it is still a protocol semantic change (ADR + bump,
   INV-06). Noclip = same mode with collision skipped; keep it admin-only.
3. Teleport (`/tp x y z`) is the cheap companion to both and should come with the command system.

---

## 5. Debug views for a voxel engine

| View | Precedent | Notes for this project |
|---|---|---|
| Chunk borders (current chunk highlighted, neighbours dimmer, section boundaries) | MC F3+G, VS `.debug wireframe chunk` / `serverchunk` | Our chunks are cubic 32³ **[repo]**: draw the 12 edges of the current chunk and its neighbours, plus a 1-block grid on the faces of the current one. Cheap with line gizmos. |
| Chunk state colouring | MC `chunk_section_status` (26.4 snapshot 3, "rendering status of chunks around the player", costly at high view distance), `chunk_load_status` (split from `visualize_chunks_on_server`), https://minecraft.wiki/w/Debug_screen ; VS `/debug chunk printmap` | One coloured box/outline per loaded chunk by client state: received-not-meshed (waiting for neighbours), queued, meshing in flight, meshed, stale (revision gap) **[repo states: `MeshQueue` pending/in flight/finished, `ChunkRevisions` stale]**. A top-down 2D minimap variant is cheaper and readable. |
| Wireframe | MC F3+W (hidden), Luanti F5 (needs `debug` priv), VS `.debug wireframe` | Shows greedy-meshing quality and T-junctions. |
| Normals / AO | VS `.debug normalview`; per-face AO debug colouring in shader (devlog: https://teknologicus.itch.io/vorxel/devlog/768711/update2-ambient-occlusions-optimizations) | We store AO in `COLOR.a` **[repo, ADR 0022]**: a shader debug mode "output AO only" / "output tint only" / "output layer index" is a uniform switch, no new pipeline. |
| Collision boxes | MC F3+B, VS entity (blue selection, red collision) | Draw the player AABB from `SimPos` (`PLAYER_HALF_WIDTH`, `PLAYER_HEIGHT`) and the targeted block's box. |
| Server vs predicted ghost | Unreal `p.NetShowCorrections` (red wrong / green corrected, with a lifetime), Overwatch client/server side-by-side colours | Draw the last confirmed server position (lightyear confirmed state) as a wire box next to the predicted one; flash on each rollback with the correction distance; count rollbacks per second in the overlay. Most valuable netcode view for us. |
| Remote player interpolation | Source `lerp` value | Show interpolation delay and buffer depth for remote players; draw raw received positions as dots. |
| Occlusion/culling efficiency | Boundless debug view: per-cell counts of culled chunks, blue/green/red by magnitude, https://forum.playboundless.com/t/debug-view-explanation/2600 ; MC F3+U frustum freeze | Later, when culling exists. "Freeze frustum" is a cheap, high-value trick. |

---

## 6. Graphs

Must-have, in this order:
1. **Client frame time** (ms, last ~240 frames, bars, min/avg/max + p99 over the window, budget
   lines at 16.7 ms and 33.3 ms, colour by budget). Not FPS.
2. **Server tick time** (ms per tick, budget line at 33.3 ms for 30 Hz **[repo: `TICK_HZ` = 30]**),
   stacked if possible (sim / streaming / persistence handoff / idle). In single player the
   integrated server is in-process; in network mode it must come from the server, which is
   server data: gate it (operator), like Minecraft. Also log a tick breakdown only when a tick
   exceeds a threshold (Vintage Story `logticks`).
3. **Network**: RTT and jitter, bytes in/out per second, chunk bytes vs other, rollbacks /
   mispredictions per second, input buffer depth.
4. **Mesh pipeline**: chunks meshed and uploaded per frame, queue lengths (pending / in flight).
Graph rules: fixed time window, fixed vertical scale with a visible max (Minecraft's charts
overflowing the window when performance is bad is a reported bug, one of https://bugs-legacy.mojang.com/browse/MC-270270 or https://bugs.mojang.com/browse/MC-262104 **[exact ticket unverified]**),
keep the toggles across F3 close/open (Minecraft 23w33a), several graphs at once.

---

## 7. Commands, console and the agent channel

- **One command registry, several front ends**: chat/console line, the F3 key chords (each chord
  is just a command), and a local machine channel for an AI agent. Minecraft converges the same
  way: F3+C copies a command, F3+N runs `/gamemode`, the management protocol exposes commands as
  JSON-RPC.
- **Prefix split**: `/cmd` runs on the server (permission-checked, validated like any intent,
  INV-02), `.cmd` runs on the client only (Vintage Story convention). Removes ambiguity about who
  executes and who must check.
- Essential first commands: `/tp x y z`, `/fly`, `/noclip` (later), `/tick freeze|step [n]|rate`
  (on the integrated server first), `/time`, `.cam free`, `.debug <view>`, `.copypos` (MC F3+C).
- **Agent channel**: structured (JSON lines or JSON-RPC), not scraping the overlay text; methods
  mirroring the overlay data (`state.get` returning position, chunk, tick, RTT, queue counts),
  `command.run` for the same registry, `screenshot.capture`, `input.inject` (hold keys for N
  ticks). Follow the Minecraft management protocol defaults: off by default, `localhost` bind,
  random/explicit port, secret token, method discovery. INV-20 forbids anything reachable beyond
  the local machine/LAN; keep it on 127.0.0.1 and in `dev` builds only. Never log the token
  (INV-13).
- `/tick freeze|step` caveat: in our model the *client predicts* from the shared sim; freezing
  the server tick while the client keeps predicting will diverge. A freeze must freeze the client
  tick too (single player: same process) or simply stop input. Design it on the integrated server
  first. **[reasoning, unverified in a source]**

---

## 8. Prioritized feature list

### Must-have now (no protocol change, client only or `dev` only)
1. **F3 chord system**: F3 held = modifier; F3 released with no chord = toggle overlay (as today).
   Chords swallow the key so F3+1 does not also select hotbar slot 1.
2. **Frame-time graph** with budget lines and p99, replacing "FPS (ms)" as the headline number.
3. **Chunk borders** (F3+G) and **collision boxes** (F3+B: player AABB + target block).
4. **Free camera** (F4 toggle, client only, dev build or debug capability), with speed on scroll.
5. **Chunk state colouring** (F3+K, client states only).
6. **Wireframe** and **AO/tint/normal shader debug modes** (dev build).
7. **Copy position** to clipboard as a `/tp` command line for bug reports.
8. **Server vs predicted ghost + rollback counter** (needs lightyear's confirmed state; client
   only, no protocol change).
9. **Network graph** (RTT, bytes in/out, rollbacks/s) from what the client already measures.

### Later
- Command registry and chat/console (`/` server, `.` client) with roles; integrated server host =
  all capabilities.
- Server tick graph and threshold-triggered tick logs (operator-gated in network play).
- **Fly / noclip** as a server-granted `game_sim` movement mode (ADR + protocol bump).
- `/tick freeze|step|rate` on the integrated server.
- Local agent channel (JSON-RPC/JSON lines, localhost, token, `dev` only).
- Network emulation (lag, jitter, loss, duplication, reorder) as a dev setting of the in-process
  or UDP transport, with presets like Unreal's "Average"/"Bad" (see skill `testing-strategy` for
  tc netem/clumsy until then).
- Egui-style inspector panel (entity table, selected entity details) like Veloren F7.
- Capture-to-file profiling (MC `/perf`, F3+L) on top of the existing tracy/puffin plan (skill
  `performance-profiling`).
- Frustum freeze, occlusion/culling efficiency view.

---

## 9. Proposed key layout

Principle: everything behind **F3 as a modifier** (Minecraft), plus a few bare function keys
for whole modes. Use physical `KeyCode`s (as Luanti 5.12): the developer types on AZERTY, where
physical WASD = ZQSD and the digit row needs Shift for characters, but physical `Digit1` is still
the same key. Nothing below uses WASD, Space, Shift, Ctrl, 1 to 9 alone, or the mouse buttons.

| Key | Action | Precedent |
|---|---|---|
| F3 (tap) | toggle text overlay | MC, Veloren, Luanti F5 |
| F3+1 | frame-time graph | MC F3+2 (FPS chart) |
| F3+2 | server tick graph | MC F3+2 (TPS) |
| F3+3 | network graph (RTT, bandwidth, rollbacks) | MC F3+3 |
| F3+4 | mesh pipeline graph | (new) |
| F3+G | chunk borders | MC F3+G |
| F3+B | collision boxes | MC F3+B |
| F3+K | chunk state colouring | (new; MC uses F3+F6 menu) |
| F3+W | wireframe | MC F3+W (hidden by default) |
| F3+V | cycle shader debug view (normal, AO, tint, texture layer, off) | VS `.debug normalview` |
| F3+P | server vs predicted ghost | (new; Unreal p.NetShowCorrections) |
| F3+C | copy position as `/tp` command | MC F3+C |
| F3+A | remesh all chunks | MC F3+A |
| F3+H | help: list of chords in the overlay | MC F3+Q |
| F4 | free camera on/off (scroll = speed, Ctrl = slow, Shift = fast while detached) | Veloren CycleCamera/Freefly, MC F3+N |
| F6 | debug options / inspector panel (toggles persisted) | MC F3+F6, Veloren F7 |
| `²` (physical Backquote) or Enter + `/` | console / command line | Quake/Source tradition **[unverified]**, Luanti F10 |
| F3+N (later) | request fly toggle from the server | MC F3+N |

Avoid F1/F2 (commonly hide HUD / screenshot), F11 (fullscreen), F12 (screenshot in Luanti and
Steam overlay screenshot **[unverified]**), Alt+F4, Escape (cursor release here).

---

## 10. Anti-patterns to avoid

- **Client-decided fly/noclip/teleport** (Luanti model): movement state chosen by the client
  violates INV-01 and makes prediction diverge; grant on the server, simulate in `game_sim`.
- **Trusting a client-side gate as security** (Veloren says so itself): any free camera is
  bypassable; the real protection is what the server replicates (INV-18 interest management).
- **FPS as the headline metric** and **averages only**: show frame time, percentiles, budget lines.
- **Auto-scaling graphs** that hide spikes or let bars overflow; unlabeled scales.
- **Debug code in the hot path when hidden**: keep the overlay's "hidden costs one key check"
  rule **[repo]**; gate expensive views (MC warns chunk section status costs at high view
  distance).
- **Iterating every loaded chunk every frame** for counts as the world grows (the overlay
  already notes this as a ponytail **[repo]**).
- **Key chords leaking into gameplay** (F3+1 also selecting slot 1) and **bindings by
  character** (breaks on AZERTY).
- **Two command systems** (chat cheats vs debug menu vs agent API) that drift apart; one
  registry.
- **Server diagnostics shown to everyone** in network play (tick time, other players' data):
  gate like Minecraft's operator-only TPS chart and reduced debug info.
- **Shipping dev tools in player builds**: keep them behind the `dev` feature or server-granted
  capabilities; never ship the dev key (already a rule **[repo]**).
- **Agent channel bound beyond localhost, without a token, or logging the token** (INV-13,
  INV-20).
- **Freezing only one side** of a predicted simulation (`/tick freeze` on the server while the
  client keeps predicting).
- **Editing received server state to hide a desync** (crate rule **[repo]**): the ghost view is
  for finding non-determinism, not for papering over it.
