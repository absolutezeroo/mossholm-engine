# game_server : règles locales

Lancer : `cargo run -p game_server` (écoute `127.0.0.1:5000`). Réglages par variables d'environnement (`src/config.rs`) : `VOXEL_SERVER_ADDR`, `VOXEL_SEED`, `VOXEL_WORLD_RADIUS` (1 à 16, défaut 4), `VOXEL_NETCODE_KEY` (64 chiffres hexa, défaut `game_net::DEV_PRIVATE_KEY`), `VOXEL_CONTENT_DIR`, `VOXEL_ALLOW_LAN=1` (adresse privée explicite du LAN ; `0.0.0.0`, `::` et les adresses publiques sont toujours refusés avant la barrière X1). Au plus 16 clients simultanés.
Structure: library (`ServerPlugin`, `ServerWorld`, config, `startup.rs`) + `main.rs` (settings, UDP socket, `LogPlugin`). `startup.rs` is shared with the integrated server of the `game` binary (ADR 0018): `add_server_plugins` (error handler, `MinimalPlugins` at one frame per tick, `ServerPlugin`; **no** `LogPlugin`, the integrated server logs through the client's), `load_core_pack`, `generate_world`, `start_netcode(app, config, transport)`. Keep both binaries on these functions so the integrated server runs exactly the dedicated server's code. Never depend on `game_client`. In-memory client + server tests: `tests/connection.rs`.

Binaire headless exposé à Internet. Il fait autorité sur tout l'état du monde.

- **Chaque message client passe par une validation** avant de toucher l'état. Il faut vérifier :
  - la session liée à la connexion (jamais un identifiant fourni par le client) ;
  - la propriété ;
  - la portée et la ligne de vue ;
  - les cooldowns, mesurés côté serveur ;
  - l'état (mort, en échange…) ;
  - le débit (token bucket par connexion et par type de message).
  - Checklist : skill `server-authority-review`.
- Un message invalide entraîne un rejet typé, un compteur et un log `debug` (pas de log `warn` à chaque paquet : c'est un vecteur de DoS). Au-delà d'un seuil, le client est déconnecté. Jamais de panique.
- Aucun travail non borné déclenché par un client : le client ne demande **jamais** un chunk, le serveur les pousse dans le cylindre d'intérêt (INV-18, ADR 0014) ; `ChunkAck` borné au nombre de chunks en vol et limité en débit ; files par client bornées (on lâche ou on déconnecte en cas de débordement).
- Streaming (`src/streaming.rs`, logique pure, sans Bevy) :
  - `Interest` est la région **envoyée** : cylindre `dx² + dz² <= R²`, `|dy| <= H`, coupé aux bornes du monde (défaut R = 8, H = 4, soit 1 773 chunks) ;
  - le client ne dessine que `Interest::drawn()` (R − 2, H − 1), car il lui faut les 26 voisins ; on décharge seulement hors de `retained()` (R + 2, H + 2) ;
  - ordre : distance au carré puis `ChunkPos`, jamais d'itération de `HashMap` ;
  - `ClientChunks` : la file est reconstruite (pas allongée) à chaque changement de chunk, et la fenêtre en vol n'est jamais dépassée.
- Pré-jeu (ADR 0012) : l'entité joueur n'est créée qu'après `Ready` ; avant, tout message hors pré-jeu est rejeté et compté.
- Aucun serveur joignable hors de la machine ou du réseau local avant la barrière X1 (INV-20).
- Le tick (30 Hz proposé, ADR 0002) ne bloque jamais :
  - la DB, la compression de chunks et la génération de monde passent par `AsyncComputeTaskPool` ou des tâches tokio, avec des channels drainés une fois par tick ;
  - on sérialise chaque chunk une fois par révision, puis on réutilise le résultat pour tous les clients.
- Pas de dépendance de rendu (`cargo xtask deps-check`). Bevy sans features par défaut.
- Fournir un gestionnaire d'erreurs Bevy explicite (log avec contexte + métrique) : une panique dans un système ne doit pas tuer le serveur.
- Logs via `tracing` avec des champs structurés (`player_id`, `tick`). Jamais de mot de passe, de jeton ni d'IP en clair dans les logs `info`.
