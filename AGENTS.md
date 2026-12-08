<!-- Note mainteneur : ce fichier est lu par Codex, Copilot, Cursor, etc. et importé par CLAUDE.md.
Garder < 150 lignes. N'y mettre que ce qu'un agent ne peut pas deviner en lisant le code.
Chaque règle « toujours » importante doit aussi être appliquée par un lint, un test, la CI ou un hook. -->

# AGENTS.md

## Le projet en 5 lignes

- MMORPG voxel au style cartoon, en Rust (edition 2024, toolchain 1.100 épinglée dans `rust-toolchain.toml`).
- Client Bevy 0.20 (`game_client`) et serveur Bevy headless autoritaire (`game_server`), simulation partagée (`game_sim`).
- Réseau : lightyear 0.31 (prédiction, interpolation) ; postcard sur le fil. Les choix sont des ADR au statut « Proposé ».
- Développeur solo, francophone, venant de C#/.NET + Orleans : explique les idiomes Rust non évidents dans la PR, en français.
- **Langue** : code, identifiants, commentaires, doc comments et messages de log/erreur en **anglais**. Conversation et explications en français.
- Docs : `docs/ARCHITECTURE.md` (carte du code), `docs/INVARIANTS.md`, `docs/GLOSSARY.md`, `docs/adr/`.

## Commandes

Montre la commande exécutée et sa sortie avant de dire « ça passe ».

| But | Commande |
|---|---|
| Boucle rapide (un crate) | `cargo check -p game_voxel` |
| Tout vérifier vite | `cargo xtask check` |
| Format | `cargo fmt --all` (vérif : `cargo fmt --all --check`) |
| Lint (bloquant en CI) | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Tests | `cargo nextest run --workspace --locked` puis `cargo test --doc --workspace` (nextest ignore les doctests) |
| Un seul test | `cargo nextest run -p game_voxel palette::` (filtre par chemin de module/nom) |
| Snapshots insta | `cargo insta test --check` ; ne jamais lancer `cargo insta accept` : la revue est humaine |
| Règles de dépendances | `cargo xtask deps-check` |
| Protocole versionné | `cargo xtask protocol-check origin/main` |
| Licences / CVE | `cargo deny check` |
| CI complète en local | `cargo xtask ci` |
| Run | Single player (client + integrated server): `cargo run -p game`. Network: `cargo run -p game_server` then `cargo run -p game_client --features dev` (the client retries until the server answers) |

Préfère `cargo xtask …` aux scripts shell : c'est le point d'entrée du dépôt.

## Carte du workspace

Dépendances autorisées : uniquement vers la gauche du tableau (vérifié par `cargo xtask deps-check`).

| Crate | Rôle | Peut dépendre de | Interdit |
|---|---|---|---|
| `game_voxel` | coordonnées, `BlockId`, registre de blocs, chunks à palette, meshing, AO | — | Bevy |
| `game_protocol` | messages, `PROTOCOL_VERSION`, codec | `game_voxel` | Bevy, I/O |
| `game_content` | packs, manifestes, validation, attribution des ids, hash de contenu | `game_voxel` | Bevy, I/O |
| `game_worldgen` | génération du monde, pure et seedée (ADR 0015) | `game_voxel`, `game_content` | Bevy, I/O ; seul `game_server` l'utilise |
| `game_sim` | simulation déterministe `FixedUpdate` | `game_voxel`, `game_protocol`, `game_content` | réseau, rendu, horloge murale |
| `game_net` | enregistrement channels/messages/réplication | `game_protocol`, `game_sim` | rendu |
| `game_persistence` | SQL, migrations, objets transactionnels | `game_protocol`, `game_voxel` | Bevy |
| `game_server` (lib + bin) | autorité, validation, AOI, streaming de chunks | tous sauf client | rendu (`wgpu`, `bevy_render`), `game_client` |
| `game_client` (lib + bin, ADR 0018) | rendu toon, input, prédiction | tous sauf persistence/server/worldgen | `sqlx`, `game_persistence`, `game_worldgen`, `game_server` |
| `game` (bin, ADR 0018) | player executable: client + integrated server on its own thread (single player; open to LAN planned) | `game_client`, `game_server` (the only crate allowed to depend on both) | being a dependency (binary only) |
| `xtask` (bin) | automatisation | std seulement | — |

Chaque crate a son propre `AGENTS.md` avec ses règles : lis-le avant de modifier le crate.

**Organisation des fichiers** : dans chaque crate, les modules sont rangés par domaine dans des sous-dossiers (`game_sim/src/physics/`, `game_voxel/src/chunk/`…), au style Rust 2018 : `physics.rs` déclare les sous-modules de `physics/` (jamais de `mod.rs`, imposé par `clippy::mod_module_files`). Un domaine qui gagne un deuxième fichier devient un dossier ; pas de dossier vide « pour plus tard ». Côté Bevy, un plugin par fichier.

## Invariants non négociables

Le détail et la manière dont chaque règle est vérifiée sont dans `docs/INVARIANTS.md`.

1. **Le serveur fait autorité.** Le client envoie des *intentions* (inputs, « casser le bloc X »), jamais un état (« je suis en (10,10) », « j'ai 50 or »).
2. **Ne jamais faire confiance au client.** Chaque message entrant est borné (taille, plage, NaN), soumis à un débit maximal, et vérifié (propriété, portée, cooldown) côté serveur. Voir la skill `server-authority-review`.
3. **Pas de `unwrap`/`expect`/`panic!`** dans `game_protocol`, `game_server`, `game_persistence` hors tests, et pas d'indexation `[i]` sur des données venues du réseau (`.get(i)`). Une entrée invalide donne une erreur typée et, si besoin, une déconnexion.
4. **Pas de `unsafe`** (`unsafe_code = "forbid"` dans le workspace). Exception seulement dans un crate dédié créé via un ADR.
5. **Simulation déterministe** dans `game_sim` : pas d'horloge murale, pas de RNG non seedé, pas d'itération de `HashMap`, pas d'I/O. Même entrée + même seed = même état. Positions en `i32` à 1/4096 de bloc, pas de `sin`/`cos`/`atan2`/`powf`/`exp`/`mul_add` (ADR 0007).
6. **Changement de format réseau = `PROTOCOL_VERSION` + 1, entrée dans `PROTOCOL_CHANGELOG.md`, test golden mis à jour.** Pour un nouveau channel ou un changement de sémantique, il faut en plus un ADR. Variantes d'enum ajoutées **à la fin** uniquement (postcard encode l'index).
7. **Opérations d'objets/monnaie = une seule transaction SQL.** Jamais « retirer de A » puis « ajouter à B » en deux écritures.
8. **Rien de bloquant dans le tick** (DB, fichiers, compression lourde) : passer par des tâches async ou des channels.
9. **Identifiants réseau/persistés = nos newtypes** (`PlayerId`, `ItemId`, `ChunkPos`…), jamais `bevy::Entity`.
10. **Contenu en données, code de mod côté serveur.** Blocs et objets viennent des packs (`core` compris) ; seul `BlockId::AIR` est figé et un id du monde n'est jamais réutilisé. Le serveur n'envoie jamais de code au client (ADR 0009 à 0013).

## Definition of done

- `cargo fmt --all --check`, `cargo clippy … -D warnings` et `cargo nextest run --workspace` passent, sortie montrée.
- Un bug corrigé arrive avec un test qui échouait avant. Toute nouvelle logique arrive avec des tests (unitaires, proptest, ou App Bevy headless).
- Snapshots modifiés : le signaler explicitement pour revue humaine.
- Docs à jour : `ARCHITECTURE.md` si la carte change, ADR si une décision change, `GLOSSARY.md` si un nouveau terme apparaît, `AGENTS.md` du crate si une règle change.
- PR petite et ciblée (un sujet, idéalement < 400 lignes). Explique le « pourquoi » et les idiomes Rust utilisés.

## À ne pas faire

- Modifier `Cargo.lock` à la main (utiliser `cargo add` / `cargo update -p <crate>`), une migration SQL déjà commitée, ou `.github/workflows/` sans demande explicite.
- Ajouter une dépendance hors `[workspace.dependencies]`, ou réactiver les features par défaut de Bevy côté serveur.
- Utiliser `bincode` (non maintenu), `laminar` (abandonné) ou un crate qui cible une autre version de Bevy.
- Marquer les enums du protocole `#[non_exhaustive]` : ça forcerait des bras `_ =>` et masquerait les nouvelles variantes non traitées.
- Désactiver un lint sans `#[expect(clippy::…, reason = "…")]`, affaiblir un test pour le faire passer, relancer un test instable jusqu'au vert.
- Lire ou afficher `.env`, `secrets/`, des jetons ou des mots de passe ; journaliser des données personnelles.
- `git push --force`, réécrire l'historique, publier des crates.
- Rendre un serveur joignable au-delà de la machine locale ou du réseau local avant la barrière de sécurité X1 (lightyear 0.31.0 a des failles connues, ADR 0003, INV-20).
- Faire de grosses refontes non demandées. En cas de doute sur une règle, demander plutôt que deviner.

## Skills (procédures détaillées)

Dans `.agents/skills/<nom>/SKILL.md`, avec une copie identique dans `.claude/skills/`. Après avoir modifié `.agents/skills`, lance `cargo xtask sync-skills`.

- `rust-workspace-conventions` : crates, dépendances, erreurs, lints, idiomes (repères C#).
- `add-network-message` : nouveau message client/serveur de bout en bout.
- `add-gameplay-system` : système ECS déterministe dans `game_sim`.
- `voxel-chunk-work` : stockage, palette, meshing, AO, remesh des voisins.
- `toon-rendering` : matériau toon, contours, palette, brouillard.
- `server-authority-review` : checklist anti-triche pour tout chemin d'entrée client.
- `persistence-change` : migrations, transactions d'objets, anti-duplication.
- `netcode-prediction` : prédiction, réconciliation, interpolation.
- `write-adr` : rédiger ou remplacer un ADR.
- `bevy-upgrade` : montée de version de Bevy et de l'écosystème.
- `performance-profiling` : budgets, tracy/puffin, benchs.
- `testing-strategy` : quel test écrire, nextest, proptest, insta, headless, bots, netem.
