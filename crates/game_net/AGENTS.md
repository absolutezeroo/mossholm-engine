# game_net : règles locales

Seul crate qui connaît la bibliothèque réseau (lightyear 0.31.0, ADR 0003). Changer de bibliothèque ne doit toucher que ce crate et le câblage des plugins client/serveur.

- Ce crate enregistre les channels, les messages, les composants répliqués, prédits ou interpolés, et le type d'input. Il ne contient **aucune** logique de gameplay.
- **Câblage** : client = `NetClientPlugin`, serveur = `NetServerPlugin` (chacun ajoute les plugins lightyear au pas `TICK_DURATION`, puis le protocole : l'ordre compte). Les deux ajoutent ensuite `SimPlugin.build().disable::<LocalTickPlugin>()` ; garder `LocalTickPlugin` fait paniquer au démarrage (deux horloges).
- **Features lightyear** : `std, client, server, netcode, udp, input_native, replication, prediction` (+ `crossbeam` en dev-dependency). Pas de `compression_lz4`, pas d'`interpolation` tant qu'on lisse au rendu, rien qui rend : `cargo xtask deps-check` interdit `wgpu`/`bevy_render`/`winit` sous `game_net`. La dépendance de workspace est en `default-features = false`.
- Channels (ADR 0003, amendement du 2026-12-07) :
  - inputs : `InputPlugin::<MoveAction>` (channel interne de lightyear) ;
  - `WorldChannel`, serveur → client, fiable ordonné, priorité `WORLD_CHANNEL_PRIORITY` (0,5) : `WorldToClient` (ADR 0014) ;
  - `IntentChannel`, client → serveur, fiable ordonné, priorité 1,0 : `ClientIntent` (`EditRequest`, puis `ChunkAck`) ; enregistré après l'input (v3) ;
  - pré-jeu : enregistré avec ses premiers messages (N7).
- Envoi : `MessageSender<M>::send::<Channel>(msg)` sur l'entité du lien (serveur : le `ClientOf` du client). Réception : `MessageReceiver<M>::receive()` dans la frame (`Update` convient) ; lightyear vide les messages non lus en `Last`.
- Un enum de messages par couple (channel, sens), enregistrés **dans un ordre fixe** dans `protocol.rs` (channels, messages, composants, inputs) : lightyear numérote dans l'ordre d'enregistrement. On ajoute à la fin.
- Un nouveau channel ou un changement de fiabilité demande un ADR.
- `protocol_id` netcode = `PROTOCOL_ID` (« VOXM » + `PROTOCOL_VERSION`) des deux côtés.
- `DEFAULT_SERVER_PORT` et `DEV_PRIVATE_KEY` : valeurs de développement partagées par les deux binaires (clé netcode publique, jamais pour un serveur exposé, INV-20).
- **Tick** : `LocalTimeline` est la source de vérité ; `tick.rs` la recopie dans `game_sim::Tick` en `FixedFirst`, après `TimelineSystems::IncrementLocal`. Les réglages de lightyear en ticks doublent en temps réel à 30 Hz (ADR 0002).
- **Inputs** : `MoveAction` enveloppe `MoveInput` (`serde(transparent)`, mêmes octets) parce que lightyear exige `MapEntities` + `Reflect` (règle d'orphelin). Client : écrire `MoveActionState` de l'entité `With<LocalInputMarker>` dans le set `WriteMoveInput` (`FixedPreUpdate`) ; le marqueur est posé tout seul sur l'entité `Controlled` + `Predicted`. Des deux côtés, `ActionState` est recopié dans `PlayerInput` en `FixedPreUpdate`, donc avant `SimSet::Input` (et rechargé pendant un rollback).
- **Sécurité** (ADR 0003, INV-02) : le protocole enregistre deux validateurs d'inputs (serveur seulement) : le nôtre, `validate_inputs` (au plus `MAX_INPUT_MESSAGES_PER_FRAME` = 16 messages par client et par frame serveur, excédent compté dans `RejectedInputs` sur le lien ; cibles `PreSpawned` retirées, car lightyear les laisse toutes passer), puis `authorize_controlled_targets`. Le serveur **doit** créer chaque joueur avec `replicated_player(lien, RemoteId du lien)` (`ControlledBy`), sinon même ses propres inputs sont jetés. Un `protocol_id` différent n'obtient aucune réponse de netcode : le client finit en `ConnectionRequestTimedOut`, sans raison (vérifié par test). Garder `compression_lz4` désactivé ; aucun serveur joignable hors machine/LAN avant la barrière X1 (allocation de fragments sans plafond en 0.31.0).
- Types enregistrés : messages de `game_protocol`, composants de `game_sim`. Ici seulement des adaptateurs sans format propre (`MoveAction`) et des marqueurs de channel.
- Répliquer un composant, c'est l'envoyer à tous les clients qui voient l'entité. Vérifie qu'il ne contient pas de donnée privée (inventaire d'un autre joueur, position cachée).
- Tests : `tests/client_server.rs` (client + serveur en mémoire via `CrossbeamIo`, temps manuel, un `step()` = un tick). Pas de mode hôte (#1816).
- **Goldens du format** : `tests/wire_format.rs` fige les octets postcard de `SimPos`, `SimVel`, `MoveState`, `MoveAction` (égal à `MoveInput`) et l'ordre d'enregistrement lightyear (channels, messages, composants, lus dans les registres, client = serveur ; les noms de type entrent dans le hash du `ProtocolCheck` de lightyear). Un snapshot modifié ou supprimé dans `tests/snapshots/` (ou ajouté avec un changement de `protocol.rs` ou des composants) = `PROTOCOL_VERSION` + 1 et entrée de changelog (`cargo xtask protocol-check`). Renommer ou déplacer un type enregistré change aussi le format.
- La doc docs.rs de lightyear 0.31 n'a pas été générée : vérifie les API dans les sources du registre cargo (`~/.cargo/registry/src/*/lightyear*-0.31.0`).

Procédures : skills `add-network-message` et `netcode-prediction`.
