# game_client: local rules

The client displays and predicts. It decides nothing: everything it computes can be overwritten by the server.

- The client predicts only the local player, using the `game_sim` code. Other entities are interpolated. Never "fix" a divergence on the client by modifying the received server state: find the source of non-determinism (skill `netcode-prediction`).
- Chunk updates are bounded per frame (`src/terrain/meshing.rs`):
  - meshing goes through `AsyncComputeTaskPool`, with at most "cores − 1" tasks in flight, nearest to the player first, and `UPLOAD_BUDGET` meshes uploaded per frame;
  - a stale result is discarded: a new task or a synchronous remesh of the same chunk cancels the old task (dropping a `Task` cancels it) and clears its non-uploaded result;
  - a chunk is meshed only once its 26 neighbors are loaded (or outside the world): the outer ring of the loaded area never is. The code that inserts a chunk calls `MeshQueue::chunk_loaded`.
  - Edits stay synchronous (`ChunkMeshes::remesh_now`), so that the chunk and its neighbors change in the same frame.
- Rendering: a **single** toon material shared by all chunks (otherwise there is no more batching). Terrain outlines are done in post-process and character outlines with `bevy_mod_outline`. Details: skill `toon-rendering`.
- No dependency on `game_persistence` or `sqlx`. No secret in the binary.
- **Structure** (ADR 0018): library + thin binary. `build_app(registry)` builds the windowed app, `ClientCorePlugin` holds everything that runs headless (network, prediction, chunks, meshing). The binary (`src/main.rs`) is the standalone UDP client; the `game` binary uses the library with its integrated server. Never a normal dependency on `game_server` (only `game` assembles both, `cargo xtask deps-check`; the dev-dependency for end-to-end tests is allowed).
- Run: single player with `cargo run -p game`; network dev with `cargo run -p game_server` then `cargo run -p game_client --features dev` (Bevy dynamic linking, never in release). Until its first connection the UDP client retries (2 s, doubling, capped at 15 s; one `warn` per failure). Variables: `VOXEL_SERVER_ADDR` (`ip:port`, default `127.0.0.1:5000`), `VOXEL_CLIENT_ID` (`u64`, random by default).
- **Network** (`src/net/`): the world comes from the server, the client generates none of it.
  - The `dev` feature is the only one able to connect (`Authentication::Manual` with `game_net::DEV_PRIVATE_KEY`); without it, the client refuses to start as long as connect tokens do not exist. Never let the dev key into a build without `dev`.
  - Inserting a `ServerConnection { auth, transport }` resource starts the connection (`Transport::Udp`, or `Transport::InProcess(CrossbeamIo)` for the integrated server, authenticated with a per-session key that never leaves the process). The transport is a parameter of `net::connection::spawn_client`: chunks, players and input do not depend on it.
  - Each `ChunkData` is checked (`is_in_world`, bounded `ChunkStorage::decode`, ids known to the registry); invalid = log + drop, never a panic.
  - Predicted edits (`src/net/edits.rs`, ADR 0014): `player::control::predict_edit` applies the edit (rules of `game_sim::try_edit`), remeshes, sends it as `EditRequest { seq }` and records it in `PredictedEdits`. A `BlockChanged` on a predicted cell is held without being displayed; on `EditAck`, cells with no remaining prediction take the server's block back (rejection = block restored). `ChunkRevisions` checks that each `BlockChanged` is revision + 1; a gap is logged and the chunk marked stale (no re-request, INV-18). Outside `FixedMain` (rollback).
  - The local player is the `Predicted` entity (observer `Add<Predicted>`), other players are displayed at their replicated `SimPos`. Input is written into `MoveActionState` (set `WriteMoveInput`, outside rollback), never directly into `PlayerInput`.
- Every visual change comes with a before/after screenshot in the PR.
- Bevy APIs change with every minor version. Check names in the Bevy 0.20 docs or in the repository examples at the right version, not from memory.
- **Content**: no hard-coded block, color or property. The client loads the `core` pack (`src/content.rs`, `content/` folder, overridable with `VOXEL_CONTENT_DIR`) until it receives the registry snapshot from the server (ADR 0012). Colors come from `BlockRegistry::color`, the block bar lists `PLACEABLE` blocks in registry order (keys 1 to 9).
- **Debug**: F3 shows/hides the debug overlay (`src/debug/overlay.rs`); hidden, it costs nothing.
