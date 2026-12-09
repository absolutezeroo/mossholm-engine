# game: local rules

The player's executable (ADR 0018). Run: `cargo run -p game` (single player). The only crate that depends on both `game_client` and `game_server`; being binary-only, nothing can depend on it.

- Assembly only: no gameplay, network or world logic here. The client is `game_client::build_app`, the server is the dedicated server's code (`game_server::add_server_plugins`, `generate_world`, `start_netcode`). If the integrated server needs something the dedicated one does not have, add it to `game_server` behind a function both can call.
- Threads (`src/integrated.rs`): the client app is built first, on the main thread (window, the only `LogPlugin`, Bevy's process-wide task pools). The server app is built **inside** its thread (`App` is not `Send`; no `unsafe impl Send`, INV-04): only `Send` data crosses (settings, content, the server half of `CrossbeamIo::new_pair()`, the key, the stop flag).
- The client connects only once the server thread reports its netcode server started, which is after the spawn area is generated (netcode gives up after 3 s; the first player spawns on generated terrain). The rest of the world is generated on demand while playing. If the thread ends first, the client exits with an error.
- Shutdown: when the client app returns (window closed), `IntegratedServer::stop` raises the flag (the server app writes `AppExit`) and joins the thread. Never join from the server thread.
- netcode: a random key per session (`lightyear::netcode::try_generate_key`), passed in memory to both apps; never `DEV_PRIVATE_KEY`. `server_addr_check: false` only while the server has no UDP socket ("open to LAN" will need it on, ADR 0018).
- Fly (ADR 0026): the integrated server inserts `game_server::FlightPolicy` with `host` = the local client id, so the single player may always fly (double tap Space), at every fly speed level (mouse wheel, `game_sim::FLY_SPEED_MAX`); `allow_flight` and `max_fly_speed` still decide for anyone else.
- Configuration: `game_server::load_integrated` (defaults and `VOXEL_*` overrides; the file named by `VOXEL_SERVER_CONFIG` if set, never created). Its bind address and netcode key are unused (in-memory link, per-session key); `max_clients` stays 1.
- Content (`content/`, `content_dir` / `VOXEL_CONTENT_DIR`) is read once in `main` (`game_server::load_core_pack`) and handed to both apps. The seed and the worldgen settings stay in the server app (INV-21).
- Tests: `src/integrated/tests.rs`, headless client (`ClientCorePlugin` + `MinimalPlugins`) against the integrated server thread, real time, bounded by a deadline.
