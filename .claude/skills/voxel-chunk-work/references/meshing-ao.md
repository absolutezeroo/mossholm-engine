# Reference: per-vertex AO and quad format

## "0fps" AO (Mikola Lysenko, 2013)

For each vertex of a visible face, look at three voxels in the layer **in front of** the face: the two side neighbors of the vertex (`side1`, `side2`) and the diagonal neighbor (`corner`). Each is 1 if opaque, 0 otherwise.

```text
fn vertex_ao(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 { 0 } else { 3 - (side1 as u8 + side2 as u8 + corner as u8) }
}
// 0 = very dark, 3 = not occluded. Only 4 cases up to symmetry.
```

### Diagonal flip (anisotropy)

A quad has two possible triangulations. To avoid an asymmetric gradient:

```text
// a00, a01, a10, a11: brightness of the 4 vertices, (AO + 1) × (brightest light channel + 1)
if a00 + a11 > a01 + a10 { triangulation (00,10,11) + (00,11,01) }
else                     { triangulation (00,10,01) + (10,11,01) }
```

Apply this rule to quads merged by the greedy pass too.

### Greedy and AO

Two faces only merge if their **four** AO values are identical, in addition to the texture layer, flags, tint and light. This is exact, not an approximation: two coplanar visible faces compute the same AO at every vertex they share, so equal patterns force the AO to be constant along the merge direction. A quad wider and taller than one cell therefore has uniform AO, uneven AO only merges into 1-wide strips, and on a merged quad `a00 + a11 == a01 + a10`, so the diagonal flip changes nothing there.

### Softened AO

Strong AO looks harsh on the base game's plain shading (ADR 0044): the shader remaps it to a softer curve, `mix(ao_min, 1, (ao / 3)^ao_exponent)` (`ShadingSettings`, skill `voxel-shading`), never black.

## Compact quad format (inspired by binary-greedy-meshing)

The `binary-greedy-meshing` crate produces `[Vec<u64>; 6]`, one list per direction (Up, Down, Right, Left, Front, Back; right-handed frame, Y up), with:

```text
quad = (v_type << 32) | (h << 24) | (w << 18) | (z << 12) | (y << 6) | x
```

Its README says that instancing (vertex pulling: 6 vertices generated from `vertex_index`) is the fastest way to display them.

For our 32³ mesher, an equivalent format fits in a `u64`: position 5 bits × 3, w/h 5 bits × 2, block 16 bits, AO 2 bits × 4. Keep the per-direction split, which lets you skip faces turned away from the camera.

The terrain packs each vertex in 12 bytes (`game_client` `terrain/vertex.rs`), unpacked by `vertex.wesl`, or in 8 in a mesh no lamp reaches (`terrain/vertex/looks.rs`, ADR 0090). A vertex-pulling pipeline is an optimization that deserves an ADR and a bench.

## Remesh: which neighbors?

For a block at local position `(x, y, z)`:

```text
dx ∈ {-1 if x == 0, +1 if x == 31} ∪ {0}
dy ∈ {-1 if y == 0, +1 if y == 31} ∪ {0}
dz ∈ {-1 if z == 0, +1 if z == 31} ∪ {0}
chunks to remesh = { chunk + (dx, dy, dz) } for all combinations
```

This gives 1 (center), 2 (face), 4 (edge) or 8 (corner) chunks, i.e. the block's chunk and up to 7 neighbors.

## Reference figures (research of 2026-12-07)

- binary-greedy-meshing: about 600 µs per 64³ chunk with transparency (Xeon E5-1650 v3). block-mesh "simple": about 4.5 ms.
- Roblox: 32³; in memory, about 0.49 byte per voxel "row-packed"; on disk, 0.04 to 0.07 byte per voxel with RLE and zstd/LZ4.
- Veloren: samples the chunk plus a one-block border, remeshes the 3×3 neighborhood, upload capped at 240 chunks per second.
