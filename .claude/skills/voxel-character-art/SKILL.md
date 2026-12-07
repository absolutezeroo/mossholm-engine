---
name: voxel-character-art
description: Décrit la création et la revue des personnages et accessoires voxel low poly du MMO. Couvre le corps humanoïde modulaire, le visage, les coiffures, les vêtements, les couvre-chefs, les capes, les ailes, les sacs, les armes et les outils. Traite de la grille de 1/32 de bloc, de la silhouette, des couleurs-clés teintables, des pièces qui masquent des régions du corps, des ancres et de la convention de prise, des pivots et des clips d'animation, de l'export Blockbench vers glTF et de la checklist de qualité. À utiliser pour créer ou modifier un modèle de personnage, de PNJ, une pièce d'équipement ou un objet tenu, pour ajouter une coiffure ou une tenue, pour régler une animation de personnage, ou pour relire la qualité d'un modèle voxel.
---

# Personnages et accessoires voxel

**Direction artistique** :
- **Style des modèles** : low poly voxel. Le toon est l'affaire du shader, pas du modèle.
- **Niveau de détail visé** : celui d'un personnage voxel « pro ». La silhouette est sculptée en voxels (cheveux, nez, oreilles, poings, chaussures). Les plis et les coutures sont portés par la couleur. Comptez environ 1 000 triangles par personnage habillé.
- **Personnage de base** : il ne porte que l'essentiel. L'équipement passe par des pièces et des ancres.

Le détail et les sources sont dans deux rapports :
- `reports/Créer personnages voxel professionnels.md` : l'artisanat, avec les règles [D]/[I]/[P].
- `reports/Personnages modulaires voxel optimisés.md` : la teinte, le batching, le LOD et l'animation dans Bevy 0.20.
- `references/workshop-studies.md` : fiches d'étude de modèles du Blockbench Workshop (mesures, observations, règles), alimentées par `tools/voxel_models/study.py`.

## Où sont les choses

| Quoi | Où |
|---|---|
| Générateur (source de vérité des voxels) | `tools/voxel_models/humanoid.py` |
| Squelette, corps nu, clips | `content/core/models/humanoid/body.{bbmodel,glb}` |
| Pièces | `content/core/models/humanoid/<catégorie>/<nom>.{bbmodel,glb}` |
| Données (slots, couleurs-clés, palettes, pièces, `hides`) | `content/core/characters/humanoid.ron` (généré, ne pas éditer à la main) |
| Aperçu assemblé et recoloré | `target/voxel_models/humanoid_preview.bbmodel` (ignoré par git) |

## Démarche

1. **Brief** : une ligne de concept et 2 ou 3 références réelles. Jamais l'asset d'un autre jeu.
2. **Lire le squelette.** Il y a 11 os : `root`, `body`, `head`, `arm_r`, `forearm_r`, `arm_l`, `forearm_l`, `leg_r`, `shin_r`, `leg_l` et `shin_l`. S'y ajoutent l'os secondaire `hair_tail` et 4 ancres : `head_slot`, `back_slot`, `item_r` et `item_l`. Ne jamais renommer ni reparenter un os, car les noms sont un contrat d'API : les clips et les masques de Bevy les adressent par chemin de noms.
3. **Écrire la pièce dans le générateur.** Il faut une fonction `build_<nom>()` avec `Model(nom, catégorie, hides=[...])`. On bloque d'abord les grandes boîtes (silhouette), puis les couleurs, puis les détails.
4. **Lancer le générateur** avec `python tools/voxel_models/humanoid.py`. Les asserts vérifient les collisions de couleurs-clés et les palettes ≤ 219.
5. **Ajouter la pièce à `LOOKS`** dans l'aperçu, avec au moins une palette non par défaut.
6. **Regarder.** Ouvrir l'aperçu dans Blockbench (MCP `blockbench` : `risky_eval` + `loadModelFile`, puis `set_camera_angle`) et faire des captures de face, de dos, de 3/4 et de profil. Vérifier aussi les poses `walk`, `run` et `break` sur `body.bbmodel`. Critiquer avec la checklist, corriger, puis recommencer : au moins deux passes avant de montrer quoi que ce soit.
7. **Exporter chaque `.bbmodel` modifié en `.glb`** (codec `gltf`, binaire, textures embarquées). Les animations ne sont exportées que pour `body`, et l'option `armature` reste décochée.
8. **Vérifier chaque `.glb`** avec un script : nom de chaque mesh = sa région, parent = l'os de la région, sampler NEAREST (9728), triangles dans le budget, clips présents uniquement dans `body.glb`.

## Règles

**Grille et silhouette**
- 1 voxel = 1/32 de bloc = 0,5 unité Blockbench, avec un texel par face de voxel. Pas d'étirement, pas d'inflate, pas de rotation d'élément, pas de cube par voxel : le générateur fait un maillage glouton par région.
- La symétrie se fait autour du plan x = 0 : les pièces symétriques ont une largeur **paire**, et le côté gauche est le miroir `x → -1 - x` du droit (`mirror(s)`). L'avant du personnage est −Z et son côté droit est +X.
- Le personnage mesure environ 58 voxels, soit 4,5 à 5 têtes de haut (tête de 12 voxels). On différencie les morphologies par les grands rapports, jamais par des détails de moins de 2 voxels.
- Garder au moins 1 voxel de vide entre le bras et le torse, et entre les jambes ou les bottes, dans la pose de repos. La silhouette en aplat noir doit se lire de face, de profil et de 3/4.

**Visage et couleur**
- Le visage est la zone la plus détaillée (pièce `face/*`). Les yeux sont un peu au-dessus de la mi-hauteur, avec un blanc, un iris et une paupière ; les sourcils sont épais ; le nez est en relief ; les oreilles sont en volume.
- **Aucune lumière peinte.** Les nuances-clés s'emploient par rôle :
  - 0,72 pour les creux (bouche, pupille, sourcils) ;
  - 0,85 pour les plis et coutures ;
  - 0,97 ou 1,03 pour une micro-variation **structurée** (mèches dans le sens des cheveux, environ 15 % des voxels au plus, jamais des pois) ;
  - 1,16 pour les bords hauts de pli.
- Ni `#000000` ni `#FFFFFF`. Chaque canal d'une couleur de palette reste ≤ 219, sinon la nuance 1,16 sature (le générateur le vérifie).
- Est teintable tout ce qui est un choix du joueur : `skin`, `hair` (sourcils compris), `eyes`, `shirt`, `pants`, `boots`. Le reste est fixe : blanc des yeux, lacets, boucles, semelles, cuir des ceintures et des bracelets. Entre deux zones teintables, poser un séparateur fixe contrasté (ceinture, col, revers).
- Concentrer le détail sur le visage, le buste, la ceinture et les mains, et laisser des zones calmes ailleurs.

**Pièces et couches**
- Une pièce = un `Model` dont chaque voxel appartient à une **région**. La région décide de l'os, et un mesh ne couvre jamais deux os.
- **Masquer plutôt qu'empiler.** La pièce liste dans `hides` les régions du corps qu'elle remplace, et reprend leur volume à +0 ou +1 voxel.
- **Pas de z-fighting.** Deux pièces ne doivent jamais avoir de faces coplanaires de même orientation. Un volume peut :
  - en contenir un autre avec 1 voxel de retrait ;
  - le traverser de part en part, comme une poignée dans le poing ;
  - le toucher par des faces opposées.

  Pour vérifier, faire l'intersection des ensembles de voxels des pièces d'une même tenue : il ne doit rester que les recouvrements voulus (noyaux d'articulation, poignée).
- Les cheveux ne pénètrent jamais le volume de la tête : ils l'enveloppent, à 3 voxels au plus sur les côtés et à l'arrière, et à 2 au plus au-dessus. Sous le pivot du cou (y = 43), rien n'est attaché à `head`. Ce qui pend (queue de cheval, longueurs, nattes) va dans la région `hair_tail`, que le client anime avec un ressort.
- **Couvre-chefs.** Région `hat` sur l'os `head_slot` (y = 55, la surface du crâne). Un casque dépasse de 3 voxels au plus autour de la tête, un bord de chapeau de 4 au plus. Le couvre-chef déclare `hair_state`, l'état de cheveux qu'il impose :
  - `covered_half` (chapeau) : les voxels `hair` à y ≥ 54 (`HAT_LINE`) sont retirés ;
  - `covered_full` (casque fermé) : toute la région `hair` est retirée.

  Dans les deux cas, `hair_tail` reste. Chaque coiffure produit ses variantes `hair/<nom>@<état>` (fonction `hair_variant`), listées dans `states` de sa pièce dans le RON. On ne crée `covered_full` qu'à l'arrivée du premier casque.
- **Capes, ailes et sacs.** Ils pivotent sur `back_slot`, à la surface de la couche de torse la plus épaisse. Une cape se fait en 2 ou 3 segments et s'arrête au-dessus du genou ; les ailes se font en sous-os miroirs. Un sac reste dans la largeur du corps et sous le sommet de la tête.
- **Jupes et robes** : un morceau de hanche plus des pans par jambe, sinon les cuisses les transpercent.
- **Budget de triangles** (régions masquées déduites, tenue la plus lourde ≤ 1 000) :

  | Pièce | Triangles |
  |---|---|
  | Visage | ≈ 100 |
  | Cheveux | ≈ 150 à 230 |
  | Haut | ≈ 250 |
  | Bas | ≈ 80 à 130 |
  | Bottes | ≈ 80 |
  | Couvre-chef | ≈ 120 |
  | Objet tenu | ≈ 120 |
  | Dos | ≈ 100 |

  Les objets tenus comptent dans le budget. Le maillage glouton fusionne les quads sans tenir compte de la couleur : les détails de couleur sont donc gratuits, et seules les marches de géométrie coûtent. Un voxel isolé coûte une dizaine de triangles ; préférer des touffes de 2 × 2 ou plus.

**Objets tenus**
- Ce sont des objets, pas des options d'apparence. On les range dans `content/core/models/items/<nom>.{bbmodel,glb}`, en dehors des `parts`, et l'équipement les accroche.
- On les modélise dans l'espace du personnage, en région `item_r`, autour du pivot `item_r` (10, 19.5, −1.5). Le client accroche le même mesh à `item_l` : on le garde symétrique autour de x = 10.
- L'origine est au centre de la prise. L'axe long pointe vers −Z quand le bras pend, et la tête ou le tranchant vers −Y. Le manche fait 2 à 3 voxels ; il est logé 1 voxel en retrait dans le poing et le traverse en Z.
- Même densité que le personnage, jamais de mise à l'échelle, et pas de volume vide autour de l'objet. Longueur maximale : 0,6 × la taille du personnage à une main, 1,0 × à deux mains, 1,3 × pour une arme d'hast.
- **Couleurs** : celles de l'équipement sont fixes, car une autre apparence est un autre objet. Les nuances d'une couleur fixe se calculent avec `shade(couleur, DARK)` (mêmes rôles 0,72, 0,85 et 1,16), jamais au jugé.

**Rig et animation**
- Les pivots sont au centre des articulations. Coudes et genoux ne tournent qu'en X, et ont un noyau de recouvrement côté enfant : 1 voxel de retrait par face, caché dans le parent au repos (voir `calf()` et `lower_arm()`). La pose de repos est à zéro.
- Les clips se jouent sur place : aucune translation X/Z sur `root`. Le rebond vertical va sur `root`, parce que les jambes en sont les enfants. Il suit deux fois la fréquence de la foulée, le torse et la tête contre-tournent, et la vitesse de lecture se cale sur la vitesse réelle.
- **Signes des rotations** : un +X sur un membre qui pend le porte vers l'avant (−Z), et un −X sur `body` le penche vers l'avant.
- Anticipation courte, suivi plus long. L'image de contact de `break` doit coïncider avec le tick de cassage du serveur.
- Le saut se compose de trois clips : `jump_start` (une fois), `jump_loop` (en boucle) et `land` (une fois). `break` ne touche que `arm_r` et `forearm_r`, et se superpose à la locomotion par des masques disjoints : un os n'est animé que par un seul clip actif à la fois.
- Le mouvement secondaire (`hair_tail`, capes, objets pendants) est un ressort du second ordre côté client, appliqué après l'`AnimationGraph`. Il n'apparaît jamais dans les clips ni dans `game_sim`.

**Export Blockbench vers glTF**
- Le mode de boucle n'est pas exporté : chaque canal d'un clip en boucle doit avoir des clés identiques à t = 0 et t = durée.
- Pas plus de 180° entre deux clés, pas de Molang, `snapping` égal au taux d'échantillonnage. Les clés non linéaires sont rééchantillonnées à 24 images par seconde.
- Option `armature` décochée tant que la mesure n'a pas justifié le passage au skinning (voir le rapport sur l'optimisation).

## Checklist de revue

**Automatique** (générateur et vérification des `.glb`)
- [ ] Les 11 os, `hair_tail` et les 4 ancres existent, avec les bons parents, et aucun groupe inconnu.
- [ ] Les `hides` ne citent que des régions de `humanoid.ron`, et chaque mesh porte le nom d'une région placée sous son os.
- [ ] Chaque texel est une couleur-clé ou une couleur fixe. Les couleurs-clés sont uniques et les palettes ≤ 219.
- [ ] Les triangles restent dans le budget de la catégorie et la tenue la plus lourde ≤ 1 000.
- [ ] Rien sous y = 43 sur `head`, et `back_slot` est hors du torse le plus épais.
- [ ] Intersection des voxels des pièces d'une même tenue : rien d'autre que les recouvrements voulus (noyaux d'articulation, poignée).
- [ ] Les clips en boucle ont des clés égales aux deux bouts, sans translation X/Z sur `root`, et les clips n'existent que dans `body.glb`.

**Visuelle** (captures Blockbench, puis en jeu)
- [ ] En aplat noir, de face, de profil et de 3/4 : le personnage se reconnaît, avec du vide entre bras et torse et entre les jambes.
- [ ] En niveaux de gris, la peau, les cheveux, le haut, le bas et les bottes se distinguent, même avec les palettes les plus proches.
- [ ] À 5 m, l'expression du visage se lit. À 10 et 20 m, les mains, les pieds, la coiffure et l'objet tenu se lisent, sans scintillement.
- [ ] Ni pois ni bruit aléatoire : les variations suivent la matière (mèches, plis, coutures).
- [ ] En `walk`, `run`, `jump_*` et `break` : pas de coin vide au coude ou au genou, pas de pièce transpercée, pas de cheveux dans le corps, pas de pieds qui glissent.
- [ ] Chaque couvre-chef a été essayé avec chaque coiffure, et chaque haut avec et sans cape.
- [ ] La pièce est cohérente avec les autres : même densité, mêmes rôles de nuances, même niveau de détail.

## Erreurs déjà commises sur ce projet

| Symptôme | Cause | Règle |
|---|---|---|
| « Un truc de gamin de 2 ans » | Chibi à 2,5 têtes, aplats unis, visage en 4 pixels | 4,5 à 5 têtes, visage détaillé |
| « Trop simple, manque de détails » | 22 grosses boîtes alignées sur une grille de 1/16 | Voxels de 1/32, silhouette sculptée, maillage glouton |
| Rejet de la version peinte | Dégradés et reflets peints, alors qu'un shader éclaire | Aucune lumière peinte, les nuances ont un rôle |
| « Pas d'armures » | Épaulettes et brassards sur le personnage de base | Le personnage de base reste basique, l'équipement passe par des pièces |
| Taches « pépites de chocolat » | Motif pseudo-aléatoire de voxels sombres | Variation structurée en mèches |
| Bras et bottes collés | Pas de vide dans la silhouette | Au moins 1 voxel de vide |
| Casque flottant, cape dans le dos | Ancres posées au mauvais endroit | `head_slot` sur le crâne, `back_slot` hors du torse |
| Cheveux longs dans le dos quand la tête bascule | Longueurs attachées à `head` sous le cou | Région `hair_tail` |
| Highlights blancs sur les cheveux clairs | Couleur de palette > 219 | Canaux ≤ 219 |
