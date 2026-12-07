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
  - *Remplacé par la carte des channels de l'amendement du 2026-12-07 ci-dessous.*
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

## Amendement du 2026-12-07 : version confirmée, barrière de sécurité X1, carte des channels

> Direction approuvée par l'utilisateur le 2026-12-07 : il a demandé le serveur, le réseau et la génération procédurale, et fait confiance à la recherche (`reports/Serveur réseau et génération procédurale.md`, notes `research_notes/Serveur réseau et génération procédurale/lightyear.md`). Statut toujours « Proposé ».

### Version confirmée

Vérifié le 2026-12-07 sur crates.io et dans le code source du tag `0.31.0` :
- **lightyear 0.31.0** (2026-10-21) reste la dernière version publiée, et la seule qui cible Bevy 0.20 ; MSRV 1.97.1 (la toolchain épinglée est 1.100) ; licence MIT OR Apache-2.0.
- Sa réplication est **construite sur bevy_replicon 0.45** (`bevy_replicon = "0.45.2"` dans le `Cargo.toml` du tag). lightyear y ajoute inputs, prédiction, interpolation, synchronisation d'horloge et channels. L'option 2 (replicon seul) obligerait à réécrire tout cela : elle reste le repli si la maintenance de lightyear s'arrête.
- Sérialisation par défaut : **postcard via serde**. Nos types de `game_protocol` s'enregistrent tels quels ; nos goldens couvrent le corps du message, pas l'en-tête de lightyear.
- Pas de doc docs.rs pour 0.31.0 et pas de notes de version (issue #1811, ouverte).
- lightyear contient de l'`unsafe` en interne (par exemple une transmutation de pointeurs de fonction dans le registre de prédiction). INV-04 ne vise que nos crates : ce n'est pas une violation, mais c'est noté.
- Le conditionneur de lien existe toujours (`LinkConditionerConfig` : latence, gigue, perte), ce qui lève un point à confirmer ci-dessous.

### Quatre problèmes de sécurité dans 0.31.0

| Problème dans 0.31.0 | Gravité | Correctif amont | Ce qu'on fait sur 0.31.0 |
|---|---|---|---|
| Allocation de fragments sans plafond : le récepteur lit le nombre de fragments sur le fil et alloue d'avance ; un seul fragment peut demander une allocation arbitraire ou faire avorter le processus. | Critique (DoS par un client connecté) | PR #1808, fusionnée sur `main` le 2026-10-27 : plafond par défaut de 16 Mio, réglable par `Transport::with_max_fragmented_message_size`. **Résiduel** : issue #1815 (ouverte au 2026-12-07), environ 32 000 messages fragmentés inachevés par channel fiable, jamais libérés. | Rien possible dans notre code (l'allocation précède nos systèmes) : barrière X1. |
| Un client peut envoyer des inputs pour **n'importe quelle entité** : le validateur `authorize_controlled_targets` est optionnel ; le code dit « *lightyear does **not** enable this by default* ». | Critique (piloter le joueur d'un autre) | Aucun : choix de conception. | Enregistrer `authorize_controlled_targets` dès la première PR réseau, avec un test de rejet. |
| `ProtocolCheckPlugin` ne fait que renvoyer une erreur côté client, sans déconnecter, et son hash de composants est une constante. | Moyenne | PR #1818, fusionnée sur `main` le 2026-11-24 (compare le `ProtocolHash` de replicon). | `PROTOCOL_VERSION` dans le `protocol_id` de netcode, plus notre handshake (ADR 0012). |
| Le `Disconnect` déclenché côté serveur ne visait pas correctement un seul client. | Moyenne (notre handshake doit couper le fautif) | PR #1812, fusionnée sur `main` le 2026-11-05. | Inconnu : un test d'intégration rejette un client et vérifie que l'autre reste connecté (étape N7). |

D'autres bugs ouverts ne sont pas des failles, mais à surveiller : panique `debug_assert` après plusieurs secondes de blocage du client (#1813), rollbacks qui gardent une valeur courante ou marquent à tort des composants comme modifiés (#1827, #1828), mode hôte instable depuis Bevy 0.20 (#1816).

### Décision

- **On développe sur lightyear 0.31.0 depuis crates.io**, sans toucher `deny.toml`.
- **Dès la première PR réseau** : `authorize_controlled_targets` enregistré ; notre propre validateur d'inputs (`add_input_validator` : débit par client, rejet compté) ; notre handshake de session (ADR 0012).
- **`PROTOCOL_VERSION` alimente le `protocol_id: u64` de netcode** : un client d'une autre version est refusé avant même la connexion. **Non vérifié** : si le client voit une raison ou un simple délai expiré (test dès la PR réseau).
- `Authentication::Manual` (clé privée côté client, « *only useful for testing purposes* ») reste derrière la feature `dev` du client. En production, jetons de connexion émis par un service de login ; leurs 256 octets de données utilisateur porteront plus tard l'identité de compte, convertie en `PlayerId` (INV-10).
- **Barrière de sécurité X1** : **aucun serveur n'est joignable au-delà de la machine locale ou du réseau local** tant que la version de lightyear utilisée ne contient pas #1808, #1812 et #1818. Pour la lever (étape X1) : passer à une 0.31.1 si elle existe ; sinon épingler une révision git de `main` qui contient ces correctifs, déclarée dans `[workspace.dependencies]` (INV-14), avec une entrée **`allow-git` limitée au dépôt lightyear** dans `deny.toml` (aujourd'hui `unknown-git = "deny"`). Dans les deux cas : régler le plafond de fragments, vérifier l'état de #1815, et tester qu'un message fragmenté surdimensionné est refusé sans allocation. Le résiduel #1815 reste un risque connu à suivre en amont.

### Carte des channels

Elle remplace les puces « Channels » de la décision initiale. **Un enum par couple (channel, sens)**, enregistré dans un ordre fixe : lightyear attribue les identifiants réseau des messages dans l'ordre d'enregistrement, donc la règle « variantes ajoutées à la fin » (INV-06) s'applique aussi à l'ordre d'enregistrement.

| Voie | Sens | Mode | Contenu |
|---|---|---|---|
| Inputs | client → serveur | channel interne d'`InputPlugin::<MoveInput>` (feature `input_native`) | `MoveInput` par tick ; chaque envoi répète les 5 derniers ; un input manquant est remplacé par le dernier reçu (sans danger : le saut est un bouton maintenu, ADR 0008). |
| Pré-jeu | les deux | `OrderedReliable` | Annonce du hash de contenu, instantané du registre, `Ready`, refus typé (ADR 0012). |
| `World` | serveur → client | `OrderedReliable`, priorité basse | `ChunkData`, `ChunkUnload`, `BlockChanged`, `EditAck` (ADR 0014). |
| Intentions client | client → serveur | `OrderedReliable` | `EditRequest`, `ChunkAck`, plus tard les autres intentions. |
| Réplication d'entités | serveur → client | chemin propre de lightyear/replicon | `SimPos`, `SimVel`, `MoveState` en `.replicate().predict()` pour le joueur local ; les autres joueurs interpolés ou lissés au rendu. |

- La priorité effective d'un message est « *`MessagePriority * ChannelPriority`* » ; la priorité basse de `World` laisse passer mouvements et accusés devant le gros du streaming.
- Fragmentation automatique au-delà d'environ 1 200 octets (`DEFAULT_MTU = 1200`).
- **Compression de lightyear (`compression_lz4`) désactivée** : son plafond de 64 Kio décompressés se superposerait à notre propre compression des chunks (ADR 0005).
- Tests : recopier dans `game_net` le motif du banc de lightyear (`CrossbeamIo::new_pair()`, temps manuel `TimeUpdateStrategy::ManualInstant`, apps client et serveur séparées) plutôt que dépendre de `lightyear_tests` ; éviter le mode hôte (#1816). **Non vérifié** : le RNG de `LinkConditionerConfig` se seede-t-il ? D'ici là, les tests sous perte affirment des propriétés robustes (« converge en moins de N ticks »), pas des états exacts.

Confirmation de l'amendement : un input visant l'entité d'un autre joueur est rejeté (test, étape N4) ; `cargo deny check` vert au passage de X1 ; revue `server-authority-review` sur chaque PR réseau.

## Avantages et inconvénients des options

### 1. lightyear
- Pour : netcode complet, s'appuie sur replicon, compatible wasm via WebTransport.
- Contre : couche plus épaisse, documentation 0.31 manquante sur docs.rs, informations sur son conditionneur réseau intégré non vérifiées.

### 2. replicon + backend
- Pour : plus bas niveau, plus de contrôle, très actif.
- Contre : prédiction et interpolation à écrire et à maintenir soi-même.

## Points à confirmer et références

- La couche netcode de lightyear chiffre-t-elle et authentifie-t-elle ? Vérifier avant toute exposition publique.
- ~~Le conditionneur réseau intégré (latence/perte) existe-t-il encore en 0.31 ?~~ Oui : `LinkConditionerConfig` (amendement du 2026-12-07).
- Notes de veille : `rust_networking.md` (crates.io, docs.rs, Gaffer On Games, Gambetta).
