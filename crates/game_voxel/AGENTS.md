# game_voxel : règles locales

Données voxel pures, sans Bevy : c'est ce qui permet des tests et benchs rapides. Le format est fixé par `docs/adr/0005-chunk-format.md`.

- **Coordonnées** : `BlockPos` (i32, monde), `ChunkPos` (i32, monde / 32), `LocalPos` (0..32). Les conversions passent **toujours** par `div_euclid`/`rem_euclid` (ou `>> 5` / `& 31`), jamais par `/` et `%`, qui sont faux pour les négatifs (-1 / 32 == 0). Ces conversions sont confinées à `BlockPos::split` et `ChunkPos::block` (`src/spatial/coords.rs`) : ailleurs, appelle-les. Toute conversion a un test sur des coordonnées négatives. Bornes du monde : `is_in_world` (ADR 0005).
- **Sous-bloc** : `SubBlockPos` (i32, 1/4096 de bloc, `SUB_BLOCK_SHIFT = 12`) pour les positions de la simulation. La conversion vers un bloc est `>> 12` (plancher, correct en négatif), confinée à `SubBlockPos::block`/`from_block` et `Aabb::cells` (`src/spatial/fixed.rs`). `Aabb` a des bornes max exclusives : le chevauchement est strict, et la dernière cellule couverte est `(max - 1) >> 12`.
- **Raycast** (`src/spatial/raycast.rs`) : DDA Amanatides & Woo en `f32` (visée côté client uniquement), égalités départagées X puis Y puis Z. Une cellule inconnue (`None`) arrête le rayon sans touche. La case de pose se calcule en entiers : `face.neighbor(hit.block)`. Chaque piège a son test, plus un proptest contre une marche brute.
- **Ordre d'index** dans un chunk : `x + z * 32 + y * 32 * 32`, en `u16` (32³ = 32768 valeurs). Ne pas changer sans ADR (format disque et réseau).
- **Stockage** : enum `ChunkStorage { Uniform, Paletted, Direct }`. La largeur en bits suit la taille de la palette. `set` ne fait que grandir la représentation ; `compact()` la réduit (palette triée, largeur minimale, retour en `Uniform`) et son résultat ne dépend que des blocs, pas de l'historique. Les crates appelants le lancent avant sauvegarde ou envoi, jamais à chaque `set`. Les invariants sont testés par proptest contre un tableau modèle (`src/chunk/storage.rs`).
- **Encodage** (`src/chunk/codec.rs`) : format disque et réseau, versionné par `CHUNK_FORMAT_VERSION` (distinct de `PROTOCOL_VERSION`). Toute modification des octets incrémente cette version et met à jour les snapshots golden (revue humaine). `decode` reçoit des octets non fiables : pas de panique, pas d'indexation sur les octets, erreur typée.
- **Meshing** : on échantillonne le chunk avec une bordure d'un voxel (34³), donc il faut que les voisins soient chargés. L'AO suit la formule 0fps. On ne fusionne en greedy que les faces dont l'AO est identique à chaque sommet. Le diagonal est inversé selon l'AO.
- Une édition sur une bordure invalide aussi les maillages des voisins concernés (jusqu'à 7 en coin). Testé.
- Fonctions pures et déterministes : pas de RNG, pas d'horloge, pas d'allocation dans les boucles internes si on peut l'éviter.
- Toute optimisation de meshing ou de stockage s'accompagne d'un bench (`benches/`, divan) avant/après, chiffres dans la PR.

Procédure : skill `voxel-chunk-work`.
