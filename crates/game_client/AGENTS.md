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
- Lancer en dev avec `cargo run -p game_server` puis `cargo run -p game_client --features dev` (dynamic linking Bevy, jamais en release). Variables : `VOXEL_SERVER_ADDR` (`ip:port`, défaut `127.0.0.1:5000`), `VOXEL_CLIENT_ID` (`u64`, défaut aléatoire).
- **Réseau** (`src/net/`) : le monde vient du serveur, le client n'en génère aucun.
  - La feature `dev` est la seule à pouvoir se connecter (`Authentication::Manual` avec `game_net::DEV_PRIVATE_KEY`) ; sans elle, le client refuse de démarrer tant que les connect tokens n'existent pas. Ne jamais faire entrer la clé de dev dans une build sans `dev`.
  - Le transport est un paramètre de `net::connection::spawn_client` : chunks, joueurs et input n'en dépendent pas (serveur intégré en mémoire prévu).
  - Chaque `ChunkData` est vérifié (`is_in_world`, `ChunkStorage::decode` borné, ids connus du registre) ; invalide = log + abandon, jamais de panique.
  - Éditions prédites (`src/net/edits.rs`, ADR 0014) : `player::control::predict_edit` applique l'édition (règles de `game_sim::try_edit`), remaille, l'envoie en `EditRequest { seq }` et l'inscrit dans `PredictedEdits`. Un `BlockChanged` sur une case prédite est retenu sans être affiché ; à l'`EditAck`, les cases sans prédiction restante reprennent le bloc du serveur (refus = bloc restauré). `ChunkRevisions` vérifie que chaque `BlockChanged` vaut révision + 1 ; un trou est journalisé et le chunk marqué périmé (sans redemande, INV-18). Hors `FixedMain` (rollback).
  - Le joueur local est l'entité `Predicted` (observer `Add<Predicted>`), les autres joueurs sont affichés à leur `SimPos` répliqué. L'input s'écrit dans `MoveActionState` (set `WriteMoveInput`, hors rollback), jamais directement dans `PlayerInput`.
- Tout changement visuel est accompagné, dans la PR, d'une capture avant/après.
- Les API Bevy changent à chaque version mineure. Vérifie les noms dans la doc de Bevy 0.20 ou les exemples du dépôt à la bonne version, pas de mémoire.
- **Contenu** : aucun bloc, couleur ou propriété codé en dur. Le client charge le pack `core` (`src/content.rs`, dossier `content/`, surchargeable par `VOXEL_CONTENT_DIR`) en attendant de recevoir l'instantané du registre du serveur (ADR 0012). Les couleurs viennent de `BlockRegistry::color`, la barre de blocs liste les blocs `PLACEABLE` dans l'ordre du registre (touches 1 à 9).
- **Debug** : F3 affiche/masque l'overlay de debug (`src/debug/overlay.rs`) ; masqué, il ne coûte rien.
