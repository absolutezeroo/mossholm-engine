# game_net : règles locales

Seul crate qui connaît la bibliothèque réseau (lightyear 0.31 proposé, ADR 0003). Changer de bibliothèque ne doit toucher que ce crate et le câblage des plugins client/serveur.

- Ce crate enregistre les channels, les messages, les composants répliqués, prédits ou interpolés, et le type d'input. Il ne contient **aucune** logique de gameplay.
- Channels (ADR 0003) :
  - non fiable pour les inputs et l'état temps réel ;
  - fiable ordonné pour le chat, l'inventaire et les éditions de blocs ;
  - fiable séparé pour les données de chunk, afin qu'un téléchargement ne bloque pas le mouvement.
- Un nouveau channel ou un changement de fiabilité demande un ADR.
- Tout type enregistré vient de `game_protocol` (messages) ou de `game_sim` (composants). On ne crée pas de type réseau ici.
- Répliquer un composant, c'est l'envoyer à tous les clients qui voient l'entité. Vérifie qu'il ne contient pas de donnée privée (inventaire d'un autre joueur, position cachée).
- La doc docs.rs de lightyear 0.31 n'a pas été générée : vérifie les noms d'API avec `cargo doc -p lightyear --open` ou dans les exemples du dépôt lightyear à la version exacte.

Procédures : skills `add-network-message` et `netcode-prediction`.
