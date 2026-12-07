# game_net : règles locales

Seul crate qui connaît la bibliothèque réseau (lightyear 0.31 proposé, ADR 0003). Changer de bibliothèque ne doit toucher que ce crate et le câblage des plugins client/serveur.

- Ce crate enregistre les channels, les messages, les composants répliqués, prédits ou interpolés, et le type d'input. Il ne contient **aucune** logique de gameplay.
- Channels (ADR 0003, amendement du 2026-12-07) :
  - inputs : `InputPlugin::<MoveInput>` (channel interne de lightyear) ;
  - pré-jeu, fiable ordonné, dans les deux sens (ADR 0012) ;
  - `World`, serveur → client, fiable ordonné, priorité basse : chunks, déchargements, `BlockChanged`, `EditAck` (ADR 0014) ;
  - intentions client, fiable ordonné : `EditRequest`, `ChunkAck`…
- Un enum de messages par couple (channel, sens), enregistrés **dans un ordre fixe** : lightyear numérote les messages dans l'ordre d'enregistrement. On ajoute à la fin.
- Un nouveau channel ou un changement de fiabilité demande un ADR.
- Sécurité de lightyear 0.31.0 (ADR 0003) : enregistrer `authorize_controlled_targets` (désactivé par défaut) ; garder `compression_lz4` désactivé ; aucun serveur joignable hors machine/LAN avant la barrière X1 (INV-20).
- Le tick : `LocalTimeline` est la source de vérité ; ce crate la recopie dans `game_sim::Tick` en `FixedFirst` et passe `tick_duration` dérivé de `TICK_HZ` aux plugins client et serveur (défaut de lightyear : 60 Hz). Ses réglages en ticks doublent en temps réel à 30 Hz (ADR 0002).
- Tout type enregistré vient de `game_protocol` (messages) ou de `game_sim` (composants). On ne crée pas de type réseau ici.
- Répliquer un composant, c'est l'envoyer à tous les clients qui voient l'entité. Vérifie qu'il ne contient pas de donnée privée (inventaire d'un autre joueur, position cachée).
- La doc docs.rs de lightyear 0.31 n'a pas été générée : vérifie les noms d'API avec `cargo doc -p lightyear --open` ou dans les exemples du dépôt lightyear à la version exacte.

Procédures : skills `add-network-message` et `netcode-prediction`.
