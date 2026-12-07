---
name: voxel-chunk-work
description: Décrit le travail sur les voxels et les chunks du MMO. Couvre les coordonnées (BlockPos, ChunkPos, LocalPos, avec les pièges des négatifs), le stockage 32³ à palette (Uniform, Paletted, Direct, bit-packing, compaction), le meshing (face culling, greedy, bordure 34³), l'ambient occlusion par sommet, le remesh des chunks voisins après une édition, le meshing asynchrone avec budget, la compression lz4/zstd et le streaming de chunks. À utiliser pour modifier crates/game_voxel, le format de chunk, le mesher, l'AO, la génération de terrain, l'édition de blocs, le chargement ou déchargement de chunks, ou pour corriger des trous, des coutures ou un AO faux aux bords des chunks.
---

# Travailler sur les voxels et les chunks

Le format est fixé par `docs/adr/0005-chunk-format.md`, et les règles locales sont dans `crates/game_voxel/AGENTS.md`. `game_voxel` est **sans Bevy** : écris des fonctions pures testables, et la conversion en `Mesh` Bevy se fait dans `game_client`. Les détails de l'AO et des quads sont dans `references/meshing-ao.md`.

## 1. Coordonnées : la source de bugs n° 1

| Type | Contenu | Conversion |
|---|---|---|
| `BlockPos` | i32 monde | — |
| `ChunkPos` | i32, `BlockPos` divisé par 32 | `b.div_euclid(32)` ou `b >> 5` |
| `LocalPos` | 0..32 dans le chunk | `b.rem_euclid(32)` ou `b & 31` |
| index | `u16`, `x + z*32 + y*1024` | `LocalPos::index()` |

- **Jamais `/` ni `%`** sur des coordonnées : `-1 / 32 == 0` et `-1 % 32 == -1` en Rust. Le bloc -1 appartient au chunk -1, à la position locale 31.
- Toute nouvelle conversion a un test avec des valeurs négatives et des bornes (-33, -32, -1, 0, 31, 32).
- Positions d'entités en `f32` : le monde v1 est limité à ±65 536 blocs horizontalement (ADR 0005).

## 2. Stockage

```text
ChunkStorage::Uniform(BlockId)                    // tout le chunk = un bloc (air, pierre…)
ChunkStorage::Paletted { palette, bits, data }    // bits ∈ {1,2,4,8}, data : Vec<u64> bit-packé
ChunkStorage::Direct(Box<[BlockId; 32768]>)       // > 256 blocs distincts
```

Procédure pour modifier `set(pos, block)` ou le stockage :
1. `Uniform(a)` et `block != a` : passer en `Paletted` avec la palette `[a, block]` sur 1 bit.
2. Bloc absent de la palette : l'ajouter. Si la palette dépasse 2^bits, ré-empaqueter à la largeur suivante. Au-delà de 256 entrées : `Direct`.
3. Les entrées de palette deviennent orphelines au fil des éditions. Compacte (recalcule la palette et réempaquette) quand c'est rentable, par exemple à la sauvegarde ou à l'envoi, jamais à chaque `set`.
4. Repasser en `Uniform` quand un seul bloc reste (typiquement à la compaction).
5. Incrémente `ChunkRevision` à chaque modification effective (pas si le bloc est inchangé).

Les bits d'un index ne doivent pas chevaucher deux `u64` : avec des largeurs puissances de deux (1, 2, 4, 8), c'est garanti.

## 3. Meshing

Pipeline d'un chunk :
1. **Échantillonner avec bordure** : construire un `PaddedChunk` de 34³ (le chunk plus un voxel de chaque voisin, y compris les diagonales pour l'AO).
   - Si un voisin n'est pas chargé, **ne pas mailler**. Remettre en file et réessayer plus tard. Sinon des faces fantômes apparaissent en bordure, puis disparaissent.
2. **Face culling** : une face n'existe que si le voisin dans cette direction est transparent ou de l'air (règles par paire de matériaux pour l'eau et le verre).
3. **AO par sommet** (formule 0fps, 4 niveaux, voir `references/meshing-ao.md`).
4. **Greedy** : fusionner les faces coplanaires adjacentes **uniquement si** elles ont même bloc, même AO aux quatre sommets et même éclairage.
5. **Triangulation** : inverser la diagonale du quad selon l'AO, contre l'anisotropie.
6. Sortie : quads groupés par direction (six listes), ce qui permet d'écarter côté client les faces tournées dos à la caméra.

Le mesher maison opère sur 34³ avec des masques `u64` par colonne. Le crate `binary-greedy-meshing` 0.6 n'accepte que du 62³ (64³ avec bordure) : ne l'utilise pas tel quel sans ADR (voir ADR 0005).

## 4. Édition de bloc et remesh des voisins

Quand le bloc `p` change (côté serveur : validé ; côté client : reçu ou prédit) :
1. Appliquer `set`, incrémenter la révision.
2. Calculer les chunks dont le maillage dépend de `p` :
   - toujours le chunk de `p` ;
   - si `p.local.x == 0`, aussi le voisin -X ; si `== 31`, le voisin +X. Même chose en Y et Z ;
   - les combinaisons (arêtes et coins) sont nécessaires à cause de l'AO : un coin touche 8 chunks (le sien et 7 voisins).
3. Marquer ces chunks « à remailler », avec la révision attendue.
4. Test obligatoire : une édition en coin invalide exactement les 8 bons chunks, une édition sur une face 2, sur une arête 4, au centre 1.

## 5. Meshing asynchrone (client)

- Les jobs tournent sur `AsyncComputeTaskPool` (vérifie l'API 0.20 dans l'exemple officiel `async_compute`).
- Nombre de jobs en vol : environ le nombre de cœurs moins une réserve. File priorisée par distance au joueur (les plus proches d'abord).
- **Résultat périmé** : si la révision du chunk a changé pendant le job, jeter le résultat.
- **Budget d'upload** : N chunks par frame au maximum (Veloren : environ 240 par seconde, mis à l'échelle par le temps de frame). Le reliquat passe à la frame suivante.
- Un seul matériau partagé par tous les chunks, sans quoi le batching est perdu (skill `toon-rendering`).

## 6. Réseau et disque

- Sérialisation : `ChunkStorage::encode` (`palette + data`, les bits se déduisent de la taille de la palette ; disposition exacte dans `src/chunk/codec.rs` et l'ADR 0005), après `compact()` pour des octets canoniques. Un chunk uniforme part en `ChunkPayload::Uniform`, sans compression. Sinon un seul codec (choisi par le bench de l'étape S4, ADR 0005 amendé), identifié par un octet de codec ; la décompression est toujours bornée à 65 538 octets avant d'allouer (INV-19).
- Le serveur sérialise et compresse **une fois** par `(ChunkPos, ChunkRevision)` et réutilise les octets pour tous les clients. Le travail se fait hors du tick.
- Le serveur **pousse** les chunks (cylindre d'intérêt avec hystérésis, fenêtre en vol, `ChunkAck` cumulatif) : le client ne nomme jamais un chunk (INV-18, ADR 0014).
- Éditions : `EditRequest { seq }` → `EditAck`, puis `BlockChanged { pos, block, revision }` diffusé sur le channel `World` fiable ordonné, le même que les chunks : une édition n'arrive jamais avant son chunk. Un trou de révision signale un bug ; le serveur renvoie alors le chunk complet (ADR 0014).
- Le format disque a sa propre version, distincte de `PROTOCOL_VERSION`.

## 7. Tests et benchs

```sh
cargo nextest run -p game_voxel
cargo nextest run -p game_voxel coords::        # conversions
cargo bench -p game_voxel                        # benches/ (divan)
```

- proptest : `get(set(s, p, b), p) == b` ; aller-retour de sérialisation ; la compaction ne change aucun bloc ; les conversions monde ↔ chunk ↔ local sont inverses l'une de l'autre, y compris en négatif.
- Snapshots insta de petits maillages connus (un cube seul, un escalier, deux cubes accolés en bordure de chunk) : nombre de quads et AO.
- Bench avant/après toute optimisation (meshing d'un chunk de terrain typique, d'un chunk plein, d'un damier en pire cas). Chiffres dans la PR.

## Pièges

- `/` et `%` sur des coordonnées négatives (voir section 1).
- AO calculé sans les voisins diagonaux : coutures sombres aux arêtes des chunks.
- Greedy qui fusionne des faces d'AO différents : dégradés étirés et faux.
- Remesh du seul chunk édité : trou ou AO périmé chez le voisin.
- Mailler avant que les voisins soient là : faces internes visibles qui « clignotent ».
- Allocation d'un `Vec` par voxel ou par face dans la boucle interne : réutilise des buffers.
- Changer l'ordre d'index ou la taille du chunk : c'est un changement de format disque et réseau, donc il faut un ADR.
