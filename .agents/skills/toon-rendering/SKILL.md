---
name: toon-rendering
description: Décrit la mise en place et la modification du rendu cartoon du client Bevy 0.20. Couvre le matériau toon en ExtendedMaterial sur StandardMaterial (bandes de lumière quantifiées, ombre teintée, rim light, AO adouci), la palette de couleurs par voxel, les contours (post-process profondeur/normales pour le terrain, bevy_mod_outline pour les personnages et les objets), le brouillard coloré, le matériau unique bindless pour le batching GPU et la vérification visuelle. À utiliser pour toucher aux shaders WGSL/WESL, aux matériaux, aux couleurs, aux contours, au ciel, au brouillard, à l'éclairage ou au style visuel, ou en cas de chute de performance de rendu liée aux matériaux.
---

# Rendu cartoon (toon)

Le code vit dans `game_client`. Les crates de toon dédiés sont tous obsolètes (bevy_toon_shader : 2023 ; bevy_toon_material : Bevy 0.15). On écrit notre propre matériau à partir de l'exemple officiel **Extended Material** de Bevy, **à la version 0.20**.

Bevy 0.20 a remplacé son dialecte WGSL maison par **WESL** : les imports de shader des tutoriels plus anciens ne compilent plus. Copie les imports depuis l'exemple `shaders/extended_material` du dépôt Bevy au tag `v0.20.x`, jamais de mémoire.

## 1. Direction artistique (cible)

1. Couleurs plates par voxel tirées d'une **palette limitée** (16 à 64 teintes), avec une légère variation de teinte ou de valeur par voxel pour donner de la vie.
2. Lumière en **2 ou 3 bandes** (N·L quantifié avec des bords adoucis par `smoothstep`). L'ombre est teintée froid (bleu/violet), jamais noire.
3. **AO** voxel conservé mais remappé vers une courbe douce (voir la section AO de la skill `voxel-chunk-work`).
4. **Contours** :
   - terrain : post-process de détection d'arêtes sur les prepasses de profondeur et de normales. L'extrusion de sommets rend mal sur les quads greedy aux normales dures ;
   - personnages, objets et surbrillance de sélection : `bevy_mod_outline` 0.14 (extrusion de sommets ou jump flood).
5. **Brouillard** coloré (`DistanceFog`) et ciel en dégradé : ils servent le style et masquent la limite de distance de vue et de LOD.

## 2. Procédure : créer ou modifier le matériau toon

1. Définis l'extension :
   ```rust
   #[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
   #[bindless] // nécessaire pour profiter du rendu GPU-driven (vérifier la syntaxe en 0.20)
   pub struct ToonExt {
       #[uniform(100)] pub bands: u32,          // 2 ou 3
       #[uniform(100)] pub shadow_tint: LinearRgba,
       #[uniform(100)] pub rim_strength: f32,
   }
   impl MaterialExtension for ToonExt {
       fn fragment_shader() -> ShaderRef { "shaders/toon.wesl".into() } // extension selon l'exemple 0.20
   }
   pub type ToonMaterial = ExtendedMaterial<StandardMaterial, ToonExt>;
   ```
   Les numéros de binding (`100`) et la forme exacte des attributs viennent de l'exemple 0.20.
2. Fragment shader : reprends le squelette de l'exemple, qui calcule l'entrée PBR, puis :
   - calcule `ndl = dot(N, L)` pour la lumière principale ;
   - quantifie avec `floor(ndl * bands) / bands`, adouci par `smoothstep` sur une bande étroite ;
   - mélange vers `shadow_tint` dans les bandes sombres ;
   - ajoute le rim : `pow(1 - dot(N, V), k) * rim_strength`, seulement côté éclairé ;
   - multiplie par le facteur d'AO remappé (attribut de sommet).
   - Une esquisse est dans `references/toon-shader-sketch.md`.
3. Enregistre le plugin : `MaterialPlugin::<ToonMaterial>::default()`.
4. Utilise **un seul** `Handle<ToonMaterial>` pour tous les chunks (ressource partagée). La couleur vient de la palette, via un attribut de sommet ou un index dans une texture de palette 1D. Pas de matériau par chunk.
5. Pour les personnages ou objets MagicaVoxel : `bevy_vox_scene` 0.24. Remplace leurs matériaux par le toon, ou applique-leur la même palette.

## 3. Contours

- **Terrain** : active `DepthPrepass` et `NormalPrepass` sur la caméra. Le post-process (nœud de rendu ou effet plein écran, selon l'exemple `post_processing` de la 0.20) compare profondeur et normale aux pixels voisins et dessine une ligne sombre teintée.
  - Paramètres : épaisseur en pixels, seuils de profondeur (relatifs à la distance) et de normale.
  - Fondre le contour avec le brouillard au loin.
- **Entités** : `bevy_mod_outline`, avec des normales de contour pré-calculées pour les maillages aux arêtes dures (voir ses exemples).
- Vérifie s'il existe désormais un post-process de contour intégré à Bevy 0.20 (non confirmé par la veille) avant d'écrire le tien.

## 4. Performance

- Le rendu GPU-driven (multi-draw indirect, culling GPU) n'est actif pour un matériau personnalisé que s'il est `#[bindless]`. Il ne fonctionne que sous Windows et Linux/Vulkan, **pas** sous Metal (macOS) ni WebGPU : teste aussi le chemin non GPU-driven.
- Un matériau par chunk, ou des `Handle` différents, empêche le batching : il faut un handle partagé.
- L'occlusion culling en deux phases (`DepthPrepass` + `OcclusionCulling`) est expérimentale. Mesure avant de l'activer (skill `performance-profiling`).
- Les prepasses coûtent un peu. Mesure le coût du post-process de contour à 1080p et à 1440p.

## 5. Vérification

1. `cargo run -p game_client --features dev`, puis charge la scène de démonstration (par exemple une commande ou un état `ToonShowcase`) qui montre terrain, eau, personnage, ombre et brouillard.
2. Capture d'écran avant/après dans la PR, même position de caméra et même heure du jour.
3. Vérifie au moins : une face à l'ombre (teinte froide, pas noire), une arête de chunk (pas de couture d'AO ni de contour dédoublé), au loin (le contour se fond dans le brouillard), une sélection d'objet (contour `bevy_mod_outline`).
4. Les erreurs de compilation de shader apparaissent **à l'exécution** dans les logs du client : lance-le et lis les logs, `cargo check` ne les voit pas.
5. `cargo clippy -p game_client --all-targets -- -D warnings`.

## Pièges

- Imports de shader d'avant WESL copiés d'un tutoriel : erreur au chargement du shader.
- Ombre noire et AO fort : le rendu bascule vers le « réaliste ».
- Contour par extrusion sur le terrain greedy : trous et artefacts aux coins.
- Couleur passée par matériau plutôt que par sommet ou palette : explosion du nombre de draw calls.
- Oublier macOS : pas de MDI ni de culling GPU, ce qui donne un profil de performance différent.
- Valeurs de bandes ou de seuils codées en dur dans le shader : passe-les en uniform pour pouvoir les régler en jeu.
