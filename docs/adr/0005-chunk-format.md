---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0005 : Chunks de 32³ à palette (Uniform / Paletted / Direct)

## Contexte et problème

La taille et la représentation des chunks conditionnent la mémoire, la bande passante, le coût du remesh et le format disque. Une fois des mondes sauvegardés, on ne peut plus en changer facilement.

## Facteurs de décision

- Mémoire par chunk chargé, octets par chunk envoyé.
- Coût d'une édition (remesh local).
- Compatibilité avec un mesher rapide.
- Simplicité.

## Options envisagées

1. 16³ : beaucoup de chunks, beaucoup de métadonnées.
2. **32³** : 32 768 voxels, 64 Kio en `u16` bruts. C'est la taille de Roblox, et celle de Veloren en largeur.
3. 62³ utiles (64³ avec bordure) : imposé par le crate `binary-greedy-meshing` 0.6 (environ 0,6 ms par chunk avec transparence, à peu près 7 fois plus rapide que block-mesh). *Out of date: see the note of 2026-12-09 below.*
4. Octree / DAG (SVO) : adapté au ray-marching, plus complexe pour un monde éditable rastérisé.

## Décision

**32³ pour le stockage, le réseau et la persistance**, avec la représentation :

```text
enum ChunkStorage {
    Uniform(BlockId),                                   // chunk rempli d'un seul bloc
    Paletted { palette: Vec<BlockId>, bits: u8, data: Vec<u64> }, // bits ∈ {1,2,4,8}
    Direct(Box<[BlockId; 32768]>),                      // palette > 256 entrées
}
```

- `BlockId(u16)` : registre global, `BlockId(0)` = air (`BlockId::AIR`).
  - Précisé par l'ADR 0009 (2026-12-07) : « registre global » signifie l'id du bloc dans la **table nom→id du monde**, persistée et en ajout seulement (jamais d'id réutilisé, `core:air` = 0). Le codec et les palettes ne changent pas.
- Compaction : `set` ne fait que grandir la représentation ; `compact()` reconstruit la forme minimale et canonique (palette triée par `BlockId`, largeur minimale, `Uniform` si un seul bloc). Appelée avant sauvegarde et avant envoi, jamais à chaque édition. Index local en `u16`, ordre `x + z*32 + y*32*32`.
- `ChunkRevision(u32)` : incrémentée à chaque modification.
- Encodage (`ChunkStorage::encode`/`decode`, `crates/game_voxel/src/chunk/codec.rs`), entiers little-endian : `u8 CHUNK_FORMAT_VERSION`, `u8` tag (0 Uniform, 1 Paletted, 2 Direct), puis `u16` bloc (Uniform), ou `u16` longueur de palette n ∈ 2..=256 + n × `u16` + 512 × bits × `u64` (bits déduits de n, pas transmis), ou 32 768 × `u16` (Direct). Le décodage valide tout (version, tag, longueur exacte, doublons de palette, index < n) et renvoie une erreur typée, jamais de panique. Après `compact()`, l'encodage est canonique : mêmes blocs, mêmes octets. Golden : snapshots insta de `chunk/codec.rs`.
- Réseau : chunk encodé, compressé en lz4 pour l'anneau proche et en zstd pour le lointain. Le serveur met en cache les octets compressés par `(ChunkPos, ChunkRevision)`. Les éditions passent par de petits messages fiables qui portent la révision. En cas de désynchronisation, on renvoie le chunk complet.
  - Remis en cause par la note du 2026-12-07 ci-dessous (codec unique choisi par un bench).
- Disque : même encodage + zstd, avec une version de format de sauvegarde propre. Conteneur : fichier de régions façon Anvil (32×32 chunks) ou table `(x, y, z) -> blob` (ADR 0006).
- Meshing : on échantillonne le chunk avec une bordure d'un voxel (34³). On commence avec un greedy mesher maison (masques `u64`) sur 34³, car `binary-greedy-meshing` n'accepte **que** du 62³. Le crate sera évalué plus tard en maillant des blocs de 2×2×2 chunks, si un bench le justifie.
  - *Corrected by the note of 2026-12-09 below: the crate accepts 32³ since 0.5.0; the in-house mesher stays, for its merge key.*

> Résumé : dans le contexte d'un monde éditable et répliqué, face aux contraintes mémoire et réseau, nous choisissons des chunks de 32³ à palette pour une granularité d'édition et d'envoi fine, en acceptant de ne pas utiliser tel quel le mesher binaire le plus rapide.

### Conséquences

- Mémoire : environ 0,5 octet par voxel en paletté. 1000 chunks chargés représentent environ 16 Mo de voxels. Ce sont les maillages qui dominent. (Extrapolation des chiffres Roblox, à mesurer.)
- Une édition en bordure oblige à remailler jusqu'à 8 chunks (le sien et 7 voisins, en coin). Une édition au milieu, 1 seul.
- Les coordonnées négatives exigent `div_euclid`/`rem_euclid` partout.
- **Précision des positions** : Bevy utilise des `f32`. À 32 768 blocs du centre, la précision est d'environ 0,004 bloc. Le monde v1 est borné à X, Z ∈ [−32 768, 32 768) et Y ∈ [−512, 512) (32 chunks de haut), constantes `WORLD_HALF_EXTENT`, `WORLD_MIN_Y`, `WORLD_MAX_Y` de `game_voxel` (décidé le 2026-12-07 ; ±65 536 était pile au plafond recommandé pour du `f32`, sans marge). Toute position venue du réseau ou du disque est vérifiée par `is_in_world`. Au-delà, il faudra un recentrage d'origine (*origin rebasing*) via un nouvel ADR.
  - Nuancé par l'ADR 0007 (2026-12-07) : la simulation est en entiers (1/4096 de bloc), donc cette justification `f32` ne vaut plus que pour le **rendu**. La borne du monde reste inchangée.

### Note du 2026-12-07 : un seul codec, choisi par la mesure ; décompression bornée

> Rapport `reports/Network server and procedural generation.md` ; direction approuvée par l'utilisateur le 2026-12-07 (il a demandé le serveur, le réseau et la génération procédurale, et fait confiance à la recherche). Le choix du codec reste ouvert jusqu'au bench de l'étape S4, qui amendera de nouveau cet ADR.

- **Un seul codec, pas de partage lz4 (proche) / zstd (lointain).** Le serveur compresse une fois par `(ChunkPos, ChunkRevision)` et partage les mêmes octets entre tous les destinataires : le ratio compte plus que le coût CPU, et deux codecs doublent la surface de test et de fuzz pour un gain non démontré. Aucun benchmark public ne porte sur des chunks 32³ à palette. Le choix se fera par un **bench divan (étape S4)** sur la sortie réelle de `encode()` : lz4 (`lz4_flex` 0.14.2, Rust pur), zstd (`zstd` 0.14.5, libzstd en C), zstd avec dictionnaire (versions vérifiées sur crates.io le 2026-12-07). zstd niveau 1 à 3 est le défaut probable (sur Silesia, zstd −1 a un ratio de 2,896 contre 2,101 pour lz4, selon le README de zstd ; « *dictionary gains are mostly effective in the first few KB* »).
- **Octet de codec** en tête de `ChunkPayload::Encoded` *(prévu ; abandonné par la note du 2026-12-10)* : il garde la porte ouverte à un autre codec ou à un dictionnaire. Un dictionnaire, s'il est retenu, se versionne comme un format.
- **Chunks uniformes jamais compressés** : `ChunkPayload::Uniform(BlockId)` (ADR 0014).
- **Décompression toujours bornée.** La taille maximale d'un chunk encodé se déduit du codec : **65 538 octets** pour `Direct` (version, tag, 32 768 × `u16`), qui majore `Paletted` (2 + 2 + 256 × 2 + 512 × 8 × 8 = 33 284). Le client refuse toute taille déclarée supérieure **avant d'allouer**, décompresse dans un tampon de cette capacité (`zstd::bulk::decompress(data, capacity)` ou `lz4_flex::block::decompress_into(input, output)`, signatures vérifiées sur docs.rs le 2026-12-07 ; comportement exact au-delà de la capacité à confirmer par un test), puis passe par `ChunkStorage::decode`, qui valide déjà tout. Une cible de fuzz couvre la chaîne complète (décompression puis décodage).
- **`ChunkRevision`** existe depuis l'étape N2 (`game_voxel::ChunkRevision`, sans `Ord` car elle reboucle : comparer avec `wrapping_sub`) ; son incrémentation arrive avec le protocole d'édition (ADR 0014, étape N6).
- La compression intégrée de lightyear reste désactivée (ADR 0003, amendement du même jour).

### Note of 2026-12-09: `binary-greedy-meshing` accepts 32³; the in-house greedy mesher exists

> Research note `research_notes/Rendering performance/meshing.md` (section 4), step P5 of `reports/Rendering performance.md`. Corrects facts, not the decision.

- `binary-greedy-meshing` has been generic over the chunk size (`Mesher<const CS: usize>`) since 0.5.0, so it accepts 32³ chunks; its README's "62³ only" and the remarks above are out of date. It is still not used: it merges faces on a `u16` voxel value only, while our merge key is per face (texture layer, flags, tint, 4-corner AO, ADR 0022). At most a bench baseline (dev-dependency, with its own `[workspace.dependencies]` entry if ever added).
- The in-house binary greedy mesher on 34³ is `game_voxel::mesh_greedy` (`crates/game_voxel/src/mesher/greedy.rs`), proven face by face against `mesh_naive` and benched in `crates/game_voxel/benches/greedy.rs`. Meshing 2×2×2 chunk blocks is no longer needed to use a fast mesher.

### Note of 2026-12-10: zstd level 1, chosen by the bench; on the wire since protocol v8

> Bench `cargo bench -p game_worldgen --bench chunk_codec` (step S4, as the note of 2026-12-07 planned), run on 2026-12-10 after a Chrome trace at view distance 32 showed chunk streaming spending most of its time fragmenting, encrypting and reassembling lightyear packets of uncompressed chunks. Settles the codec left open above.

- **Measured** on 403 generated non-uniform surface chunks (seed 42, the core worldgen, 16×16 columns × 6 heights around the origin), `encode()` averages 8,344 bytes:

  | Codec | Bytes per chunk | Ratio | Compress | Decompress |
  |---|---|---|---|---|
  | lz4 (`lz4_flex` 0.14.2, block) | 861 | 9.7 | 4.7 µs | 3.1 µs |
  | **zstd level 1** (`zstd` 0.14.5, libzstd 1.6.0) | **430** | **19.4** | 13 µs | 6.4 µs |
  | zstd level 3 | 428 | 19.5 | 21 µs | 6.4 µs |

- **Decision: zstd level 1** (`game_voxel::CHUNK_ZSTD_LEVEL`), `ChunkStorage::encode_compressed` / `decode_compressed` in `crates/game_voxel/src/chunk/compression.rs`. Half lz4's bytes for a cost the server pays once per chunk revision, in its generation tasks (the message is cached in `ChunkMessages`), and the client pays 6.4 µs per chunk received. Level 3 gains nothing on chunks. A dictionary is not tried yet: at 430 bytes a chunk, it may still gain (the zstd README's remark above); bench it before the disk format of S4b is frozen.
- **No codec byte on the wire** (the "planned" item above is dropped): a zstd frame starts with its own magic number and records a dictionary id if one is used, and changing the wire codec is a protocol change anyway (`PROTOCOL_VERSION` + 1). The disk rows keep their own `codec` column (ADR 0006 amendment of 2026-12-10).
- **Bounds**: decompression is capped at `MAX_ENCODED_CHUNK_LEN` (65,538 bytes) through `zstd::bulk::decompress(data, capacity)`, which refuses a frame that declares more before allocating and stops at the capacity otherwise (tested with a frame of 65,539 zeros, about 20 bytes compressed). The wire bound `MAX_CHUNK_PAYLOAD_LEN` becomes `MAX_COMPRESSED_CHUNK_LEN`, zstd's worst case for the largest encoded chunk (`ZSTD_COMPRESSBOUND`, 65,825 bytes; a `const fn` copy checked against libzstd by a test). The fuzz target of the whole chain stays planned.
- **lightyear's own compression** stays off (ADR 0003): chunks are compressed once and shared by every recipient, and other messages are tiny.
- `lz4_flex` stays a dev-dependency of the bench only, so the comparison can be rerun.

### Confirmation

- Proptests du stockage (aller-retour, `get(set(p, b), p) == b`, compaction de palette).
- Bench divan du meshing (cible : moins de 1 ms par chunk 32³ typique en release).
- Mesure de la part de chunks uniformes et du nombre moyen de blocs distincts par chunk sur une worldgen réelle.

## Avantages et inconvénients des options

### 32³
- Pour : bon compromis éprouvé, granularité fine pour le réseau et les éditions.
- Contre : incompatible tel quel avec `binary-greedy-meshing`. *(Out of date since its 0.5.0: see the note of 2026-12-09.)*

### 62³ / 64³
- Pour : mesher le plus rapide disponible, prêt à l'emploi.
- Contre : chunks huit fois plus gros (remesh et envoi plus coûteux), taille non puissance de deux pour les coordonnées.

## Points à confirmer et références

- Hauteur du monde : chunks 3D (32³ empilés) ou colonnes ? Proposition : 3D, pour des grottes et des îles flottantes illimitées.
- Mesher maison ou crate à 64³ : trancher après un bench. *(Settled by the note of 2026-12-09: in-house mesher at 32³.)*
- zeux.io, *Voxel terrain: storage* (Roblox) ; OgyrecDev, *Efficient block storage: palettes* ; lib.rs `binary-greedy-meshing` ; 0fps, *Ambient occlusion for Minecraft-like worlds* ; code de Veloren (`voxygen` terrain).
