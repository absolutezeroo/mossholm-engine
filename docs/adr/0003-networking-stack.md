---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0003 : Pile réseau lightyear 0.31 (bevy_replicon 0.45 en alternative)

## Contexte et problème

Le client et le serveur sont des apps Bevy 0.20. Il faut : réplication serveur vers client, filtrage par zone d'intérêt, prédiction et réconciliation du joueur local, interpolation des autres entités, budget de bande passante, et un transport chiffré et authentifié. Écrire tout cela soi-même représente des mois de travail.

## Facteurs de décision

- Compatibilité avec Bevy 0.20 et maintenance active.
- Fonctionnalités de netcode incluses, pour un dev solo.
- Contrôle de la bande passante à l'échelle d'un MMO.
- Possibilité de changer d'avis plus tard (isolation dans `game_net`).

## Options envisagées

État vérifié sur crates.io le 2026-12-07 :

1. **lightyear 0.31.0** (2026-10-21, Bevy ^0.20).
   - Construit sur bevy_replicon (réplication, visibilité) et aeronet (UDP, WebTransport, WebSocket, Steam).
   - Prédiction avec rollback, interpolation par snapshots, buffer d'inputs par tick, délai d'input, lag compensation, plafonds de bande passante avec accumulation de priorité, fragmentation au-delà d'environ 1200 octets, postcard par défaut.
2. **bevy_replicon 0.45.11** (2026-12-06, Bevy ^0.20) avec un backend : `bevy_replicon_renet` 0.21 (UDP + netcode) ou `aeronet_replicon` 0.22 (WebTransport/WebSocket/Steam).
   - Réplication serveur-autoritaire, visibilité par client, priorités.
   - Pas de prédiction ni d'interpolation intégrées : à écrire, `bevy_replicon_snap` semble abandonné.
3. naia 0.25 : cible Bevy ^0.18, en retard de deux versions. Écarté.
4. laminar : dernière version en 2021. Écarté.
5. matchbox : pair à pair WebRTC, inadapté à un serveur autoritaire.

## Décision

Option retenue : **lightyear 0.31**, isolé dans `game_net`.
- Transport : UDP avec jetons de connexion de type netcode.io pour le client natif. WebTransport plus tard si un client navigateur devient un objectif.
- Channels :
  - non fiable : inputs (redondants) et état répliqué ;
  - fiable ordonné : chat, inventaire, éditions de blocs (avec `ChunkRevision`) ;
  - fiable séparé : données de chunk, pour qu'un téléchargement ne bloque pas le mouvement.
- Intérêt (AOI) : visibilité par grille de régions autour du joueur, plus un budget de bande passante par client (priorité selon distance et pertinence).

> Résumé : dans le contexte d'un client et d'un serveur Bevy 0.20 développés en solo, face au coût d'un netcode complet, nous choisissons lightyear pour obtenir prédiction, interpolation et gestion de bande passante prêtes à l'emploi, en acceptant une dépendance forte à un crate qui suit le rythme de Bevy.

### Conséquences

- Seul `game_net` importe lightyear. Les messages restent dans `game_protocol` et les composants dans `game_sim`.
- **La build docs.rs de lightyear 0.31.0 a échoué** (la dernière doc générée est la 0.30.1). Les agents doivent vérifier les noms d'API avec `cargo doc -p lightyear --open` ou dans les exemples du dépôt au tag 0.31, jamais de mémoire.
- Le défaut de « tout renvoyer à chaque tick » de replicon ne passe pas à l'échelle d'un MMO : visibilité et budget de bande passante sont à configurer dès le départ.
- Chaque montée de Bevy attend la version compatible de lightyear (skill `bevy-upgrade`).

### Confirmation

- Test d'intégration client + serveur dans le même processus (transport mémoire).
- Test de charge avec bots : octets par client et par seconde sous le budget fixé (à définir, par exemple 256 kbit/s).
- Revenir à l'option 2 si lightyear bloque une montée de Bevy plus d'un cycle, ou si son modèle de prédiction ne convient pas.

## Avantages et inconvénients des options

### 1. lightyear
- Pour : netcode complet, s'appuie sur replicon, compatible wasm via WebTransport.
- Contre : couche plus épaisse, documentation 0.31 manquante sur docs.rs, informations sur son conditionneur réseau intégré non vérifiées.

### 2. replicon + backend
- Pour : plus bas niveau, plus de contrôle, très actif.
- Contre : prédiction et interpolation à écrire et à maintenir soi-même.

## Points à confirmer et références

- La couche netcode de lightyear chiffre-t-elle et authentifie-t-elle ? Vérifier avant toute exposition publique.
- Le conditionneur réseau intégré (latence/perte) existe-t-il encore en 0.31 ? Sinon, `tc netem` ou clumsy.
- Notes de veille : `rust_networking.md` (crates.io, docs.rs, Gaffer On Games, Gambetta).
