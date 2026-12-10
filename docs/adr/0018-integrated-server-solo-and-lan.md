---
status: Proposé
date: 2026-12-08
decision-makers: <toi>
consulted: agent Claude (notes `research_notes/Integrated server solo and LAN/integrated_server.md`)
---

# ADR-0018 : Serveur intégré pour le solo et le LAN, dans un nouveau binaire `game` qui assemble `game_client` et `game_server`

> Décision de l'utilisateur le 2026-12-08 : un **nouveau crate binaire `game`** assemble `game_client` et `game_server` en bibliothèques ; le binaire dédié `game_server` reste ; seul `game` peut dépendre des deux. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

Le solo doit tourner sans lancer de serveur à part, et une partie solo doit pouvoir s'« ouvrir au LAN » comme dans Minecraft. Le modèle de Minecraft Java : un `IntegratedServer` sur son propre thread dans le processus du client, une connexion locale qui passe par le même pipeline de paquets, et « Open to LAN » qui publie ce même serveur sur un vrai port et annonce la partie en multicast (224.0.2.60:4445, toutes les 1,5 s) (minecraft.wiki *Multiplayer*, Yarn `IntegratedServer`, lus par les notes le 2026-12-07). Aujourd'hui, `game_client` n'a qu'un `main.rs`, ne joue qu'en réseau, et n'a pas le droit de dépendre de `game_server` (qui tire `game_persistence`). Il faut décider où vit l'exécutable, comment les deux `App` Bevy cohabitent, comment le LAN s'ouvre et s'annonce, et comment le solo se met en pause. Créer un crate et changer les règles de dépendances demande un ADR.

## Facteurs de décision

- Un seul chemin de code client : le solo doit jouer exactement comme contre un serveur distant (prédiction, validation serveur, même protocole).
- Règles de dépendances strictes et vérifiées (INV-11) : le client ne dépend ni de la persistance ni du serveur.
- Pas d'`unsafe` (INV-04), rien de bloquant dans le tick (INV-09).
- Sécurité du LAN : barrière X1 (INV-20), pas de clé netcode publique sur le réseau.
- Simplicité pour un développeur solo, et peu de dépendance aux zones instables de lightyear 0.31.0.

## Options envisagées

Topologie :
1. **Deux `App` Bevy dans un processus** : l'`App` serveur sur son propre thread, reliée à l'`App` client par le transport en mémoire `CrossbeamIo` de lightyear.
2. Mode `HostClient` de lightyear : client et serveur dans le même `App` et le même `World`.
3. Serveur en `SubApp` du client.
4. Lancer le binaire `game_server` comme processus fils.

Emplacement de l'exécutable :
- a. **Nouveau crate binaire `game`**, qui dépend de `game_client` (bibliothèque) et de `game_server` (bibliothèque).
- b. Rendre la persistance optionnelle (feature) dans `game_server` et laisser `game_client` en dépendre.

## Décision

Options retenues : **1 et a**.

**Le crate `game`.**
- `crates/game`, binaire seulement : il construit l'`App` client, démarre au besoin le serveur intégré, et porte le menu solo / LAN. C'est **le seul crate** qui peut dépendre à la fois de `game_client` et de `game_server`.
- `game_client` gagne une cible bibliothèque : le contenu de son `main.rs` passe derrière un plugin ou une fonction d'entrée (`ClientPlugin` ou `game_client::run` *(prévus)*). Il garde un `main.rs` mince qui l'appelle, pour la boucle de dev réseau sans compiler le serveur ni `sqlx` (point à confirmer).
- `game_server` est déjà bibliothèque + binaire ; il expose de quoi construire l'`App` serveur **sans** `LogPlugin` et avec un transport fourni par l'appelant. Le binaire dédié `game_server` reste.
- Règles de `cargo xtask deps-check` (`FORBIDDEN_DEPS` de `crates/xtask/src/main.rs`, à étendre par la PR qui crée le crate, **pas par cet ADR**) : `game_client` interdit `game_server` (en plus de `game_persistence`, `sqlx` et `game_worldgen`) ; `game_server` interdit `game_client`. `deps-check` vérifie chaque paquet séparément : le binaire `game` contient bien `sqlx` et le rendu, c'est voulu.
- Dans `game`, les features Bevy sont unifiées (rendu compris) : le code du serveur ne doit pas supposer qu'il est compilé sans rendu, mais l'`App` serveur n'ajoute que `MinimalPlugins`.

**Deux `App`, deux threads, sans `unsafe`.**
- `App` n'est pas `Send` dans Bevy 0.20.1 (`RunnerFn = Box<dyn FnOnce(App) -> AppExit>`, sans borne `Send`, lu dans `bevy_app-0.20.1/src/app.rs`). L'`App` serveur est donc **construite à l'intérieur** du thread qu'on lance (`std::thread::Builder::new().name("server")`) ; seuls passent la frontière la configuration (`Send`) et la moitié serveur de `CrossbeamIo::new_pair()`. L'astuce `unsafe impl Send for SendApp` des exemples de lightyear est interdite ici (INV-04).
- Le thread serveur fait tourner sa propre boucle (`update()` puis attente du reste de `TICK_DURATION`), ou `ScheduleRunnerPlugin` avec un système qui émet `AppExit` quand le drapeau d'arrêt est levé. Le serveur garde sa propre horloge (`Time` est une ressource par `World`).
- L'`App` client reste sur le thread principal (fenêtre). Elle est construite **en premier** : les pools de tâches de Bevy sont des statiques globales (`OnceLock`, `bevy_tasks` 0.20), si bien que les `TaskPoolOptions` du premier `App` s'appliquent aux deux. Génération du serveur et maillage du client se partagent donc les mêmes pools ; à mesurer.
- `LogPlugin` n'est ajouté **qu'une fois**, dans l'`App` client (un second appel journalise « *Could not set global logger…* »).
- Connexion locale : le client utilise `spawn_client(auth, transport)` avec la moitié client du `CrossbeamIo`, comme les tests existants (`crates/game_net/tests/client_server.rs`). La prédiction reste active : le trajet en mémoire coûte jusqu'à une frame serveur plus une frame client, et le solo garde ainsi le même chemin de code que le réseau.
- Démarrage : le thread serveur charge le monde (SQLite, ADR 0006 amendé le 2026-12-08), la carte globale (ADR 0016) et génère ce qu'il faut ; le client affiche un écran de chargement jusqu'à ce que le serveur soit `Started`, puis se connecte.
- Arrêt : drapeau d'arrêt partagé (`Arc<AtomicBool>`) levé par le client à `AppExit` ou à la fermeture de la fenêtre, puis `join()` du thread serveur depuis le thread client. Le serveur sauvegarde avant de sortir, hors tick (INV-09). On ne joint **jamais** depuis le thread serveur (même piège que le `stop(waitForShutdown)` de Minecraft).

**Clé netcode par session, jamais la clé de dev.**
- Le serveur intégré génère une clé aléatoire par session (`lightyear_netcode::crypto::generate_key()`, vu dans le code source 0.31.0). Le client local s'authentifie en `Authentication::Manual` avec cette clé, qui ne quitte jamais le processus. Ce n'est pas `DEV_PRIVATE_KEY` : le solo fonctionne sans la feature `dev`, et la règle « la clé de dev n'entre jamais dans une build sans `dev` » est inchangée.
- Un joueur du LAN reçoit un `ConnectToken` signé avec cette clé, délivré par l'hôte (modèle de l'exemple `auth` de lightyear : petit service TCP qui remet des jetons). Le `client_id` est choisi par l'hôte, jamais par le demandeur (pas d'usurpation de l'id de l'hôte). Ce service est un nouveau chemin d'entrée : lectures bornées, délai, débit limité par adresse source, sources privées ou de lien local seulement, revue `server-authority-review`. Un code d'accès affiché par l'hôte peut conditionner la remise du jeton (point à confirmer).

**« Ouvrir au LAN ».**
- On ajoute `ServerUdpIo` et `LocalAddr(ip_lan:port)` **sur la même entité serveur** que le lien crossbeam : un seul serveur démarré par `App` est obligatoire (au-delà, lightyear classe la topologie `MultipleStartedServers`, invalide). Les liens UDP sont marqués `UdpLinkOfIO`, ce qui les distingue des liens crossbeam du même serveur ; netcode traite tous les `LinkOf` quel que soit le transport.
- Le socket de jeu est lié à **l'adresse IP de l'interface LAN**, jamais à `0.0.0.0` ni à une adresse publique : la règle `check_exposure` de `crates/game_server/src/config.rs` s'applique telle quelle, et le clic « Ouvrir au LAN » tient lieu du `VOXEL_ALLOW_LAN=1` du serveur dédié.
- `NetcodeConfig.server_addr_check` reste `true` (UDP en a besoin) : le jeton ou l'authentification manuelle du client local doit viser l'adresse attendue, ou l'adresse fictive du crossbeam s'ajoute à `additional_expected_addresses`.
- INV-20 et la barrière X1 sont **inchangés** : LAN seulement, réseau de confiance. Avec lightyear 0.31.0, un client connecté peut encore épuiser la mémoire (#1808, #1815) et l'hôte ne sait pas expulser un seul client (#1812).

**Découverte LAN par multicast UDP.**
- Groupe et port à nous, pas ceux de Minecraft : **`239.255.86.79:45860`** (constantes `LAN_DISCOVERY_GROUP` et `LAN_DISCOVERY_PORT` *(prévues)* à côté de `DEFAULT_SERVER_PORT`, dans `game_net`). 239.0.0.0/8 est la plage à portée administrative et 239.255.0.0/16 la portée locale (RFC 2365, de mémoire, **non vérifié**) ; collision du port avec le registre IANA **non vérifiée**.
- Annonceur (thread serveur, seulement tant que la partie est ouverte) : un datagramme toutes les 1,5 s, TTL 1 (`set_multicast_ttl_v4(1)` : ne traverse pas les routeurs). Contenu fixe et versionné : magie, `PROTOCOL_VERSION`, port de jeu, nom de partie borné (UTF-8, longueur plafonnée). Ni clé ni jeton. L'adresse de l'hôte est la source du datagramme. Ce format est sur le fil : sa création et chaque changement suivent INV-06 (`PROTOCOL_VERSION` + 1, changelog, golden).
- Écouteur (client, seulement sur l'écran de recherche de parties) : `std::net::UdpSocket` (`join_multicast_v4`, lectures non bloquantes vidées une fois par frame). `socket2` 0.6.5, déjà dans `Cargo.lock` en dépendance transitive, sert seulement si plusieurs clients d'une même machine doivent écouter le port (`set_reuse_address`) ; l'ajouter en direct passe par `[workspace.dependencies]` (INV-14). Le datagramme est décodé avec bornes, sans panique ; source non privée rejetée ; 32 entrées au plus ; une annonce par seconde et par source ; expiration après 5 s de silence ; nom assaini avant affichage.

**Pause du solo.**
- Quand le menu est ouvert et qu'**aucun joueur du LAN n'est connecté**, on met en pause la **simulation** du serveur seulement (condition d'exécution sur ses ensembles `FixedUpdate`, ou `Time<Virtual>::pause()`), et le client cesse d'envoyer des inputs. Le réseau continue de tourner : netcode coupe un client après `client_timeout_secs` (3 s par défaut) sans paquets.
- Dès qu'un joueur du LAN est connecté, plus de pause (règle de Minecraft).
- À la mise en pause et à la sortie, le serveur sauvegarde, hors tick (INV-09).

> Résumé : dans le contexte d'un jeu qui doit se jouer seul et s'ouvrir au réseau local sans serveur à lancer, face au risque de deux chemins de code client et de règles de dépendances affaiblies, nous choisissons un binaire `game` qui fait tourner l'`App` serveur sur son propre thread, reliée au client par crossbeam, avec une clé netcode par session, un socket UDP ajouté au même serveur pour le LAN et une annonce multicast, pour obtenir un solo identique au jeu en réseau et des frontières de crates intactes, en acceptant deux copies du monde en mémoire et plusieurs points de lightyear non démontrés.

### Conséquences

- Positif : un seul chemin de code client (prédiction, protocole, validation serveur) testé par le solo comme par le réseau ; le serveur intégré exécute exactement le code du serveur dédié.
- Positif : `game_client` et `game_server` restent indépendants ; la règle « seul `game` assemble » se vérifie mécaniquement.
- Négatif : deux mondes en mémoire (le `ServerWorld` avec ses messages encodés, et le `VoxelWorld` du client), comme Minecraft ; à mesurer avant d'optimiser (partage par `Arc` écarté pour l'instant : il contournerait le chemin réseau pour l'hôte seul).
- Négatif : un crate de plus, et le binaire du joueur embarque `sqlx` et SQLite.
- Négatif : nouveaux chemins d'entrée (remise de jetons, écoute des annonces), à borner et à relire.
- Code et agents :
  - carte du workspace dans `AGENTS.md` et `docs/ARCHITECTURE.md` : ligne `game` (mis à jour avec cet ADR) ;
  - `FORBIDDEN_DEPS` : entrées `game_client → game_server` et `game_server → game_client` (PR de création du crate) ;
  - `crates/game/AGENTS.md` à écrire avec le crate ; `crates/game_client/AGENTS.md` (cible bibliothèque, clé de session du solo, commande de lancement) et `crates/game_server/AGENTS.md` (construction de l'`App` sans `LogPlugin`, annonceur) mis à jour par les PR d'implémentation ;
  - commande « Lancer » de `AGENTS.md` : `cargo run -p game` pour le solo, quand le crate existera ;
  - termes ajoutés à `docs/GLOSSARY.md` (serveur intégré, ouvrir au LAN, découverte LAN, clé de session) ;
  - nouvel invariant INV-21 dans `docs/INVARIANTS.md` (le client ne génère pas de terrain et ne reçoit ni la seed ni la carte globale) ; INV-11 précise « client sans serveur ».

### Confirmation

- `cargo xtask deps-check` : `game_client` sans `game_server`, `game_persistence`, `sqlx`, `game_worldgen` ; `game_server` sans `game_client`.
- Test d'intégration dans `game` (ou `game_server/tests`) : serveur sur un thread, client sur un autre, connexion crossbeam, arrêt par drapeau puis `join()` sans blocage ni panique.
- Test : un serveur avec un lien crossbeam **et** un lien UDP sur `127.0.0.1` accepte les deux clients, qui se voient.
- Test de pause : simulation figée plus de 3 s sans déconnexion du client local ; aucune pause dès qu'un second client est connecté.
- Tests du format d'annonce (golden, proptest aller-retour, taille maximale) et de l'écouteur (source publique, flood, nom trop long refusés).
- Revue `server-authority-review` du service de jetons et de l'écouteur.
- À remettre en cause si crossbeam + UDP sur un même serveur ne fonctionne pas avec lightyear 0.31 (repli : relancer l'`App` serveur avec l'UDP à l'ouverture au LAN), ou si la mémoire du solo dépasse un budget à fixer.

## Avantages et inconvénients des options

### 2. `HostClient`
- Pour : un seul `App`, pas de transport pour l'hôte, montré par les exemples de lightyear.
- Contre : la prédiction est désactivée pour l'hôte (`should_run` exclut `HostClient`, `lightyear_prediction-0.31.0/src/plugin.rs`), d'où un second chemin de jeu ; ressources client et serveur dans le même `World` (deux `VoxelWorld`, `SimPlugin` enregistré deux fois) ; tick serveur lié au rythme des frames ; bugs ouverts sur les inputs de l'hôte (#1816 en 0.31, #1348) et longue liste de bugs fermés au même endroit.

### 3. `SubApp`
- Pour : `World` séparé, prévu par Bevy.
- Contre : mise à jour depuis la boucle de frames du client : le tick serveur dépend du framerate et s'arrête si la fenêtre est réduite ou bloquée par la vsync.

### 4. Processus fils
- Pour : isolation totale, aucun changement aux crates.
- Contre : deux exécutables à livrer et à synchroniser, transport UDP sur la boucle locale même en solo, arrêt et erreurs plus difficiles à coordonner, pas de mode « ouvrir au LAN » sans redémarrer.

### b. Persistance optionnelle dans `game_server`
- Pour : pas de crate de plus.
- Contre : `game_client` dépendrait du serveur ; la règle « client sans serveur » ne serait plus vérifiable, et les features additives de Cargo finiraient par réactiver la persistance.

## Points à confirmer et références

- **Non vérifié** : un serveur lightyear 0.31 avec des liens crossbeam et UDP en même temps (déduit de la doc de `UdpLinkOfIO` et de la requête netcode, sans exemple ni test amont). Premier test à écrire.
- **Non vérifié** : ajouter `ServerUdpIo` à un serveur déjà `Started`. Repli : sauvegarder et relancer l'`App` serveur avec l'UDP, le client local se reconnecte.
- **Non vérifié** : comportement de la synchronisation de tick et de la timeline de lightyear quand la simulation du serveur est en pause (risque de long rollback à la reprise). Repli : laisser tourner le tick et ignorer les inputs pendant la pause.
- **Non vérifié** : invite du pare-feu Windows au premier `bind`, réception multicast et boucle locale multicast sous Windows.
- **Non vérifié** : aucun plugin client (winit, audio, gilrs) ne gêne un second `App` sur un thread secondaire (l'`App` serveur n'a que `MinimalPlugins`).
- Choix de l'interface LAN : la bibliothèque standard n'énumère pas les interfaces ; `if-addrs` 0.16.0 (crates.io, 2026-12-07) serait une nouvelle dépendance, à éviter si une astuce std suffit.
- **Identity of the host before "open to LAN" (added 2026-12-09, ADR 0026 amendment)**: the integrated server grants the host its abilities (flight) by `PeerId::Netcode(1)`, and under `Authentication::Manual` a client picks its own `client_id`. Safe while the only link is the in-memory one; before LAN opens, identify the host by the server-side entity of its in-memory link, or require host-issued connect tokens (ids assigned by the host), so a LAN player cannot claim id 1.
- Code d'accès obligatoire ou non pour la remise de jetons ; transport de la remise (TCP dédié ou requête/réponse sur le socket de découverte).
- Garder ou supprimer le `main.rs` mince de `game_client`.
- Mesures : mémoire du solo, aller-retour crossbeam réel (RTT de lightyear dans les tests), concurrence des pools de tâches.
- Sources : notes `research_notes/Integrated server solo and LAN/integrated_server.md` (code source de lightyear 0.31.0, bevy_app 0.20.1, bevy_tasks et bevy_log 0.20, socket2 0.6.5 dans le registre cargo ; exemples lightyear au tag 0.31.0 ; minecraft.wiki ; Yarn ; issues lightyear #1348, #1808, #1812, #1815, #1816, #1818).
