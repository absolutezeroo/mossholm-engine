---
name: performance-profiling
description: Décrit la démarche de mesure et d'optimisation des performances du MMO voxel. Couvre les budgets de temps (tick serveur, frame client), le profil cargo profiling, les spans tracing, Tracy et puffin, cargo flamegraph et perf, l'analyse d'allocations, les benchmarks divan ou criterion avec comparaison avant/après, les métriques serveur (durée du tick, octets par client) et les pièges propres à Bevy et aux voxels (remesh en rafale, matériaux par chunk, allocations dans les boucles chaudes). À utiliser pour un ralentissement, des saccades, une chute de FPS, un tick serveur trop long, une consommation mémoire ou de bande passante excessive, avant ou après une optimisation, ou pour ajouter un benchmark.
---

# Mesurer et optimiser les performances

Règle d'or : **pas d'optimisation sans mesure avant et après**, chiffres dans la PR. Une seule modification à la fois.

## 1. Budgets (à confirmer par l'utilisateur)

| Cible | Budget | Pourquoi |
|---|---|---|
| Tick serveur à 30 Hz | 33,3 ms au maximum ; **p99 < 16 ms** avec la charge cible | marge pour les pics, la GC des chunks et la persistance |
| Frame client à 60 FPS | 16,6 ms ; p99 < 20 ms | fluidité |
| Meshing d'un chunk 32³ typique (release) | < 1 ms | streaming fluide |
| Bande passante par client | à fixer (par exemple 256 kbit/s) | coût d'hébergement, joueurs à faible débit |

## 2. Construire pour mesurer

- **Jamais de mesure en debug.** Le profil dev compile notre code sans optimisation (seules les dépendances sont en `opt-level = 3`).
- Profil dédié, déjà défini dans le `Cargo.toml` racine : `--profile profiling` (release + symboles).
  ```sh
  cargo build -p game_server --profile profiling
  ```
- Désactive `--features dev` (dynamic linking) pour les mesures du client.

## 3. Outils (du plus simple au plus fin)

1. **Spans `tracing`** sur les zones suspectes :
   ```rust
   let _span = tracing::info_span!("mesh_chunk", ?chunk_pos).entered();
   ```
   Bevy instrumente déjà ses systèmes. Il expose les spans à Tracy via une feature (`trace_tracy` d'après la veille, non vérifié pour la 0.20 : regarde la liste des features de Bevy 0.20).
2. **Tracy** : capture de frames ou de ticks, durées par système, zones, allocations. C'est l'outil de base pour Bevy.
3. **puffin** : profileur intégré à l'application, affichable dans une UI egui. Pratique en jeu.
4. **`cargo flamegraph`** ou **`perf`** (Linux) : vue d'ensemble du CPU sur un scénario. Sous Windows : Superluminal ou le profileur de Visual Studio.
5. **Allocations** : dhat (crate `dhat`, en build de profilage) ou heaptrack (Linux).
6. **Diagnostics Bevy** : `FrameTimeDiagnosticsPlugin` côté client. Métriques maison côté serveur : histogramme de durée du tick, entités par région, octets par client et par seconde, file de chunks.

Ces outils et leurs noms de features n'ont pas été vérifiés par la veille pour Bevy 0.20 : contrôle dans la doc avant d'ajouter une feature au `Cargo.toml`.

## 4. Procédure

1. **Reproduire** : un scénario déterministe et rejouable. Côté serveur : N bots qui marchent, cassent des blocs et discutent (skill `testing-strategy`). Côté client : trajet de caméra scripté sur une seed fixe.
2. **Mesurer la base** : p50, p99 et maximum sur au moins 30 s, avec la machine et le build notés.
3. **Localiser** avec Tracy ou un flamegraph : quel système, quelle fonction, quelles allocations ?
4. **Formuler une hypothèse** et ne changer **qu'une** chose.
5. **Re-mesurer** dans les mêmes conditions. Garde le changement seulement si le gain dépasse le bruit (refais la mesure 3 fois).
6. **Fixer le gain** : ajoute ou complète un bench (section 5) pour éviter les régressions. Mets les chiffres avant/après dans la PR.

## 5. Benchmarks

- Dans les crates purs (`game_voxel`, `game_protocol`) : `benches/<nom>.rs` avec divan (ou criterion si on veut des statistiques poussées), en dev-dependency.
- Exemples à avoir : meshing (terrain typique, chunk plein, damier pire cas), `set` et `get` de palette, sérialisation et compression d'un chunk, encodage des messages d'état.
- Lancer :
  ```sh
  cargo bench -p game_voxel
  cargo bench -p game_voxel -- mesh        # filtre
  ```
- Les benchs sont bruités en CI partagée : compare en local, sur la même machine.

## 6. Pistes connues (voxel + Bevy)

- **Remesh en rafale** : une édition remaille jusqu'à 8 chunks. Il faut une file avec déduplication, un plafond de jobs en vol et un budget d'upload par frame. Jette les résultats périmés.
- **Matériaux** : un matériau ou un handle par chunk casse le batching. Il faut un seul matériau toon `#[bindless]` (skill `toon-rendering`).
- **Changements ECS** : Bevy 0.20 apporte les ticks de changement par colonne (`#[component(summary_tick)]`), utiles pour sauter les chunks inchangés. Il y a aussi `despawn_all` pour les despawns en masse.
- **Allocations** dans les boucles internes (meshing, sérialisation) : réutilise des buffers. Le trait `Allocator` stabilisé en Rust 1.100 permet des arènes pour `Vec`/`Box`.
- **Serveur** : sérialiser et compresser chaque chunk une fois par révision, pas une fois par client. Génération de monde et compression hors du tick.
- **Bande passante** : visibilité (AOI) et accumulateur de priorité. Quantification des positions.
- **Culling** : les quads par direction permettent d'écarter les faces tournées dos à la caméra. L'occlusion culling de Bevy est expérimental : mesure avant de l'activer.

## Pièges

- Mesurer en debug, ou avec `--features dev`.
- Conclure sur une seule mesure, ou sur la moyenne au lieu du p99.
- Optimiser à l'aveugle sans profil : on optimise rarement le vrai goulot.
- Micro-optimiser une fonction qui pèse 1 % du tick.
- Introduire de l'`unsafe` pour gagner en vitesse : interdit (INV-04). Il faudrait un ADR et un crate dédié.
- Ajouter un cache sans invalidation par révision : bugs visuels ou désynchronisations.
