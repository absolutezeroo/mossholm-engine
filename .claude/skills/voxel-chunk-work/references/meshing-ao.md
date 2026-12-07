# Référence : AO par sommet et format des quads

## AO « 0fps » (Mikola Lysenko, 2013)

Pour chaque sommet d'une face visible, on regarde trois voxels dans la couche **devant** la face : les deux voisins latéraux du sommet (`side1`, `side2`) et le voisin en diagonale (`corner`). Chacun vaut 1 s'il est opaque, 0 sinon.

```text
fn vertex_ao(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 { 0 } else { 3 - (side1 as u8 + side2 as u8 + corner as u8) }
}
// 0 = très sombre, 3 = non occlus. Seulement 4 cas à symétrie près.
```

### Inversion de la diagonale (anisotropie)

Un quad a deux triangulations possibles. Pour éviter un dégradé asymétrique :

```text
// a00, a01, a10, a11 : AO des 4 sommets
if a00 + a11 > a01 + a10 { triangulation (00,10,11) + (00,11,01) }
else                     { triangulation (00,10,01) + (10,11,01) }
```

Applique cette règle aussi aux quads fusionnés par le greedy.

### Greedy et AO

Deux faces ne fusionnent que si leurs **quatre** valeurs d'AO sont identiques, en plus du bloc et de l'éclairage. C'est le seul changement par rapport à un greedy sans AO.

### Style cartoon

Un AO fort donne un rendu « réaliste ». Pour le style toon, remappe vers une courbe plus douce dans le shader, par exemple `ao_factor = mix(0.55, 1.0, ao / 3.0)`, et teinte légèrement l'ombre en froid plutôt qu'en noir (skill `toon-rendering`).

## Format de quad compact (inspiré de binary-greedy-meshing)

Le crate `binary-greedy-meshing` produit `[Vec<u64>; 6]`, une liste par direction (Up, Down, Right, Left, Front, Back ; repère droit, Y vers le haut), avec :

```text
quad = (v_type << 32) | (h << 24) | (w << 18) | (z << 12) | (y << 6) | x
```

Son README indique que l'instancing (vertex pulling : 6 sommets générés depuis `vertex_index`) est le moyen le plus rapide de les afficher.

Pour notre mesher 32³, un format équivalent tient en `u64` : position 5 bits × 3, w/h 5 bits × 2, bloc 16 bits, AO 2 bits × 4. Garde la séparation par direction, qui permet de sauter les faces tournées dos à la caméra.

Le chemin standard `Mesh` de Bevy oblige à décompresser en sommets (plus de mémoire). C'est acceptable pour commencer. Un pipeline à vertex pulling est une optimisation qui mérite un ADR et un bench.

## Remesh : quels voisins ?

Pour un bloc en position locale `(x, y, z)` :

```text
dx ∈ {-1 si x == 0, +1 si x == 31} ∪ {0}
dy ∈ {-1 si y == 0, +1 si y == 31} ∪ {0}
dz ∈ {-1 si z == 0, +1 si z == 31} ∪ {0}
chunks à remailler = { chunk + (dx, dy, dz) } pour toutes les combinaisons
```

Cela donne 1 (centre), 2 (face), 4 (arête) ou 8 (coin) chunks, soit le chunk du bloc et jusqu'à 7 voisins.

## Chiffres de référence (veille du 2026-12-07)

- binary-greedy-meshing : environ 600 µs par chunk 64³ avec transparence (Xeon E5-1650 v3). block-mesh « simple » : environ 4,5 ms.
- Roblox : 32³ ; en mémoire, environ 0,49 octet par voxel en « row-packed » ; sur disque, 0,04 à 0,07 octet par voxel avec RLE et zstd/LZ4.
- Veloren : échantillonne le chunk plus une bordure d'un bloc, remaille le voisinage 3×3, upload plafonné à 240 chunks par seconde.
