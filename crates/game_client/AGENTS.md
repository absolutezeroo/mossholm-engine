# game_client : règles locales

Le client affiche et prédit. Il ne décide de rien : tout ce qu'il calcule peut être écrasé par le serveur.

- Le client prédit seulement le joueur local, avec le code de `game_sim`. Les autres entités sont interpolées. Ne jamais « réparer » une divergence côté client en modifiant l'état serveur reçu : il faut trouver la source de non-déterminisme (skill `netcode-prediction`).
- Les mises à jour de chunks sont bornées par frame (`src/terrain/meshing.rs`) :
  - le meshing passe par `AsyncComputeTaskPool`, au plus « cœurs − 1 » tâches en vol, le plus proche du joueur d'abord, et `UPLOAD_BUDGET` maillages téléversés par frame ;
  - un résultat périmé est jeté : une nouvelle tâche ou un remaillage synchrone du même chunk annule l'ancienne tâche (lâcher une `Task` l'annule) et efface son résultat non téléversé ;
  - un chunk n'est maillé qu'une fois ses 26 voisins chargés (ou hors du monde) : la couronne extérieure de la zone chargée ne l'est jamais. Le code qui insère un chunk appelle `MeshQueue::chunk_loaded`.
  - Les éditions restent synchrones (`ChunkMeshes::remesh_now`), pour que le chunk et ses voisins changent dans la même frame.
- Rendu : un **seul** matériau toon partagé par tous les chunks (sinon il n'y a plus de batching). Les contours du terrain sont faits en post-process et ceux des personnages avec `bevy_mod_outline`. Détails : skill `toon-rendering`.
- Pas de dépendance à `game_persistence` ni à `sqlx`. Pas de secret dans le binaire.
- **Structure** (ADR 0018): library + thin binary. `build_app(registry)` builds the windowed app, `ClientCorePlugin` holds everything that runs headless (network, prediction, chunks, meshing). The binary (`src/main.rs`) is the standalone UDP client; the `game` binary uses the library with its integrated server. Never depend on `game_server` (only `game` assembles both, `cargo xtask deps-check`).
- Run: single player with `cargo run -p game`; network dev with `cargo run -p game_server` then `cargo run -p game_client --features dev` (Bevy dynamic linking, never in release). Until its first connection the UDP client retries (2 s, doubling, capped at 15 s; one `warn` per failure). Variables: `VOXEL_SERVER_ADDR` (`ip:port`, default `127.0.0.1:5000`), `VOXEL_CLIENT_ID` (`u64`, default random).
- **Réseau** (`src/net/`) : le monde vient du serveur, le client n'en génère aucun.
  - La feature `dev` est la seule à pouvoir se connecter (`Authentication::Manual` avec `game_net::DEV_PRIVATE_KEY`) ; sans elle, le client refuse de démarrer tant que les connect tokens n'existent pas. Ne jamais faire entrer la clé de dev dans une build sans `dev`.
  - Inserting a `ServerConnection { auth, transport }` resource starts the connection (`Transport::Udp`, or `Transport::InProcess(CrossbeamIo)` for the integrated server, authenticated with a per-session key that never leaves the process). The transport is a parameter of `net::connection::spawn_client`: chunks, players and input do not depend on it.
  - Chaque `ChunkData` est vérifié (`is_in_world`, `ChunkStorage::decode` borné, ids connus du registre) ; invalide = log + abandon, jamais de panique.
  - Le joueur local est l'entité `Predicted` (observer `Add<Predicted>`), les autres joueurs sont affichés à leur `SimPos` répliqué. L'input s'écrit dans `MoveActionState` (set `WriteMoveInput`, hors rollback), jamais directement dans `PlayerInput`.
- Tout changement visuel est accompagné, dans la PR, d'une capture avant/après.
- Les API Bevy changent à chaque version mineure. Vérifie les noms dans la doc de Bevy 0.20 ou les exemples du dépôt à la bonne version, pas de mémoire.
- **Contenu** : aucun bloc, couleur ou propriété codé en dur. Le client charge le pack `core` (`src/content.rs`, dossier `content/`, surchargeable par `VOXEL_CONTENT_DIR`) en attendant de recevoir l'instantané du registre du serveur (ADR 0012). Les couleurs viennent de `BlockRegistry::color`, la barre de blocs liste les blocs `PLACEABLE` dans l'ordre du registre (touches 1 à 9).
- **Debug** : F3 affiche/masque l'overlay de debug (`src/debug/overlay.rs`) ; masqué, il ne coûte rien.
