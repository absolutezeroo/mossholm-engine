# Notes sur lightyear 0.31 (veille du 2026-12-07)

## Ce qui est établi (crates.io et docs.rs)

- lightyear 0.31.0, publié le 2026-10-21. Il dépend de `bevy_app`/`bevy_ecs` ^0.20 et cible « Bevy 0.20 (Rust 1.97.1 or newer) ».
- La réplication repose sur **bevy_replicon** (réplication, gestion de l'intérêt, pré-spawn), et les entrées-sorties sur **aeronet** (WebSocket, WebTransport, Steam), plus UDP brut. Le crate `lightyear_aeronet` est publié avec la 0.31.
- Fonctionnalités annoncées :
  - prédiction client avec rollback ;
  - interpolation par snapshots ;
  - inputs mis en tampon à chaque tick (le tick serveur N traite l'input du tick N), protection contre la perte d'inputs, intégrations leafwing-input-manager et bevy-enhanced-input ;
  - délai d'input configurable ;
  - lag compensation (entités prédites contre entités interpolées) ;
  - plafond de bande passante avec envoi par accumulation de priorité ;
  - fragmentation au-delà d'environ 1200 octets ;
  - postcard par défaut ;
  - topologies client-serveur, P2P et hôte-client ; wasm via WebTransport.
- **La build docs.rs de la 0.31.0 a échoué** : docs.rs affiche la 0.30.1.

## Ce qui n'est pas vérifié

- Le chiffrement et l'authentification de la couche netcode de lightyear.
- La présence d'un conditionneur réseau intégré (latence/perte) en 0.31. Les versions antérieures en avaient un.
- La forme actuelle de l'API des « rooms » ou de la visibilité, depuis le passage à replicon.
- Les noms exacts des méthodes d'enregistrement (composants, messages, channels, inputs).

## Méthode pour obtenir l'API exacte

1. Avec la dépendance activée dans `game_net` : `cargo doc -p lightyear --no-deps --open`. C'est la doc de la version **exacte** résolue dans `Cargo.lock`.
2. Exemples du dépôt lightyear au tag correspondant à la version (`git checkout <tag>` dans un clone à part) : chercher l'exemple client-serveur le plus simple et l'exemple qui utilise la prédiction.
3. Le code source local : `~/.cargo/registry/src/*/lightyear-0.31.*/`.
4. Ne jamais compléter de mémoire une signature venant d'une ancienne version : lightyear a été restructuré au-dessus de replicon et d'aeronet.

## Alternative (option B de l'ADR 0003)

bevy_replicon 0.45 avec `bevy_replicon_renet` 0.21 (UDP + netcode) ou `aeronet_replicon` 0.22. La réplication va du serveur vers les clients seulement, et les clients envoient des messages. Visibilité par client (`AppVisibilityExt`). Priorités (`ReplicatePriority`, `PriorityMap`). Tick serveur en `FixedPostUpdate`, à 64 Hz par défaut (à ramener à 30 Hz via `Time<Fixed>`). **Pas** de prédiction ni d'interpolation intégrées (`bevy_replicon_snap` est abandonné depuis décembre 2024) : il faudrait les écrire dans `game_net`.
