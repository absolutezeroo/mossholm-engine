---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Design génération procédurale voxel.md`, notes `research_notes/Design génération procédurale voxel/water_caves_erosion.md`)
---

# ADR-0017 : Eau statique, bloc `core:water` non solide posé par la génération, drapeau `LIQUID`

> Décision de l'utilisateur le 2026-12-07 : **eau statique** plutôt qu'un écoulement simulé par le serveur. Statut laissé à « Proposé » : à passer en « Accepté » après relecture. Complète la liste des drapeaux de l'ADR 0009.

## Contexte et problème

Le pack `core` n'a aucun bloc d'eau, alors que le plan de génération en a besoin : mer sous le niveau de la mer (étape E1), lacs et rivières de la carte globale (ADR 0016, étape R2). Une eau ne touche pas que le générateur. Le contrôleur (`game_sim`) ne doit pas la heurter. Le mailleur ne doit pas dessiner ses faces internes. Le client doit la rendre translucide, et la visée doit la traverser. Il faut aussi choisir une sémantique : eau statique, ou écoulement simulé par le serveur. Le moteur ne lit d'un bloc que ses drapeaux (INV-16, ADR 0009), et ceux d'aujourd'hui (`SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, dans `crates/game_voxel/src/registry.rs`) ne distinguent pas l'eau du verre.

## Facteurs de décision

- Coût : pas de simulation de fluide dans le tick, pas de trafic `BlockChanged` en cascade.
- Prédiction : le client et le serveur doivent rester d'accord sur la collision (ADR 0008, 0012).
- Aucun bloc codé en dur (INV-16) : tout ce que le moteur sait de l'eau passe par des drapeaux.
- Format de chunk et protocole inchangés si possible (ADR 0005, INV-06).
- Ouvert à la nage et à l'écoulement plus tard, sans tout refaire.

## Options envisagées

Sémantique :
1. **Eau statique** : un bloc ordinaire posé par la génération, qui ne coule jamais.
2. Écoulement simulé par le serveur (cellulaire, à la Minecraft : mises à jour programmées et diffusées).
3. Pas de bloc : un plan d'eau visuel au niveau de la mer, côté client.
4. Couche de fluide séparée par voxel (niveau, « waterlogging ») : change le format de chunk (ADR 0005).

Représentation dans le registre :
- a. `OPAQUE` désactivé, sans nouveau drapeau.
- b. **Nouveau drapeau `LIQUID`.**
- c. Nouveau drapeau de rendu seulement, `TRANSLUCENT`.
- d. Champ « couche de rendu » (opaque, découpe, translucide) dans `BlockDef`.

## Décision

Options retenues : **1 et b**.

**Le bloc.** `core:water` dans `content/core/blocks/water.ron` (ADR 0011 amendment: one file per block) : `solid: false`, `opaque: false`, `breakable: false`, `placeable: false`, `liquid: true`, couleur bleue. Il est posé **uniquement par la génération** et ne coule jamais. Aucun joueur ne le crée ni ne le détruit en v1.

**Le drapeau `LIQUID`** (`BlockFlags`, bit 5, `1 << 5` ; les bits 5 à 7 sont libres).
- Pourquoi pas `OPAQUE` désactivé seul (a) : c'est déjà le cas du verre (bloc `test:glass` des tests du mailleur). Désactiver `OPAQUE` dit seulement « ne cache pas ses voisins et n'assombrit pas l'AO ». Cela ne dit ni « passe de rendu translucide », ni « la visée traverse », ni, plus tard, « on y nage » ou « un bloc posé le remplace ». Le moteur ne pourrait répondre qu'en testant le nom ou l'id `core:water`, ce qu'interdit INV-16.
- Pourquoi pas `TRANSLUCENT` (c) : il répond à la question du rendu, mais pas à celles du jeu (visée, nage, remplacement). Il faudrait un second drapeau dès la nage. Un seul bit `LIQUID` répond à tout aujourd'hui. Si un bloc translucide non liquide arrive (vitrail, glace), on ajoutera `TRANSLUCENT` à ce moment-là.
- Pourquoi pas un champ de couche de rendu (d) : plus général, mais il change `BlockDef`, le RON et l'instantané du registre pour un seul bloc. On y viendra si les cas se multiplient.
- Combinaisons : `game_content` refuse `liquid` avec `solid` ou `opaque` (erreur collectée, comme les autres validations de l'ADR 0009).

**Ce que chaque crate en fait.**
- `game_voxel` :
  - nouveau drapeau `LIQUID` ;
  - mailleur : nouvelle règle générale, **une face entre deux blocs identiques non opaques n'est pas dessinée** (eau-eau, verre-verre ; elle remplace le `ponytail:` de `mesh_naive`). Une face d'eau contre un bloc opaque est déjà masquée (règle actuelle). Une face opaque contre de l'eau reste dessinée, car on la voit à travers ;
  - les faces des blocs `LIQUID` sortent **à part** (seconde liste d'indices ou second maillage, au choix de l'implémentation), pour que le client les rende dans une autre passe ;
  - snapshots du mailleur modifiés : revue humaine (INV-15).
- `game_content` : champ `liquid` (défaut `false`) dans l'entrée de bloc, la validation des combinaisons, et `core:water` dans le pack `core`.
- `game_worldgen` : pose l'eau dans l'air sous un niveau d'eau. En v1, c'est `SEA_LEVEL` dans les colonnes dont la surface préliminaire est sous la mer, pour éviter les puits inondés à l'intérieur des terres (étape E1). Ensuite viennent les lacs et les rivières, d'après le niveau d'eau par colonne de la carte globale (ADR 0016). Bloc résolu par nom, comme les autres.
- `game_sim` : aucun code nouveau en v1. L'eau n'est pas `SOLID`, donc le contrôleur la traverse comme de l'air : le joueur coule jusqu'au fond, sans nage ni noyade. Règles d'édition actuelles de `try_edit` : casser de l'eau est refusé (`Unbreakable`), poser **dans** une case d'eau est refusé (`Occupied`, la case n'est pas de l'air) et poser **contre** de l'eau aussi (`NoSupport`). On ne construit donc pas dans l'eau en v1.
- `game_client` :
  - la visée traverse les blocs `LIQUID` (`is_targetable`), pour qu'on puisse casser le fond d'un lac. La caméra et la collision lisent déjà `SOLID` ;
  - les faces liquides utilisent un second matériau partagé, avec `AlphaMode::Blend` sur le `StandardMaterial` actuel ;
  - le futur `ToonMaterial` aura besoin d'une variante translucide (note pour la skill `toon-rendering`).
- `game_protocol` et format de chunk : **inchangés**. L'eau n'est qu'un `BlockId` dans la palette (ADR 0005). Le hash de contenu (ADR 0012) change de lui-même, puisqu'un bloc s'ajoute. Si l'instantané du registre est déjà sur le fil quand ce drapeau arrive, un nouveau bit change la sémantique des drapeaux transmis : `PROTOCOL_VERSION` + 1 et une entrée au changelog (INV-06).

> Résumé : dans le contexte d'un monde généré qui a besoin de mers, de lacs et de rivières, face au coût d'une simulation de fluide et à l'interdiction de reconnaître un bloc par son id, nous choisissons une eau statique, `core:water`, posée par la génération seule et décrite par un nouveau drapeau `LIQUID`, pour obtenir de l'eau visible, traversable et sans coût de tick, avec un format de chunk et un protocole inchangés, en acceptant une eau qui ne coule pas, ni nage ni construction dans l'eau en v1.

### Conséquences

- Positif : aucun coût dans le tick, aucun message réseau en cascade, aucune divergence de prédiction possible (l'eau ne change jamais).
- Positif : la règle « deux blocs identiques non opaques ne montrent pas leur face commune » corrige aussi le verre.
- Négatif : casser un bloc au bord de l'eau laisse un « mur d'eau » immobile contre de l'air. C'est un artefact accepté en v1.
- Négatif : pas de nage ni de construction dans l'eau tant que `game_sim` n'en tient pas compte. La nage change le contrôleur prédit (ADR 0008) : elle demandera son propre changement, testé en rejeu. Rendre une case liquide « remplaçable » à la pose change `try_edit`, partagé par le client et le serveur.
- Négatif : en v1, les faces translucides sont triées par entité (par chunk) et non par face. Des artefacts de tri sont possibles là où des surfaces d'eau se superposent à l'écran (non vérifié, à juger en jeu).
- **ADR 0009** : la liste des drapeaux devient `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, `LIQUID`. Une note est ajoutée dans l'ADR 0009. `UNKNOWN_BLOCK` ne change pas : un bloc inconnu n'est jamais liquide.
- Code et agents (PR de l'étape E1, pas cet ADR) : `crates/game_voxel/AGENTS.md` (drapeau et règle de culling) ; `docs/GLOSSARY.md` (mis à jour avec cet ADR). Aucun invariant ne change : INV-16 couvre déjà « le moteur ne lit que des drapeaux ».
- L'écoulement (option 2) reste possible plus tard, avec un nouvel ADR (simulation serveur, budget par tick, diffusion des changements).

### Confirmation

- Test du mailleur : un cube d'eau 2×2×2 dans l'air ne produit que ses 24 faces extérieures. De l'eau sur de la pierre : la face supérieure de la pierre est dessinée, la face inférieure de l'eau ne l'est pas. Les faces liquides sortent dans la liste à part.
- Test de `game_content` : `liquid` avec `solid` ou `opaque` est refusé ; `core:water` a les drapeaux attendus.
- Test de `game_sim` (App headless ou `move_aabb`) : un joueur au-dessus de l'eau tombe à travers jusqu'au fond ; `try_edit` refuse de casser l'eau ou de poser dedans.
- Balayage de `game_worldgen` : aucun bloc d'eau au-dessus d'un bloc d'air (pas d'eau flottante), aucune eau dans une colonne dont la surface préliminaire est au-dessus de la mer (pas de puits inondé). Goldens mis à jour, revue humaine.
- À remettre en cause si le jeu exige que l'eau réagisse aux éditions (barrages, seaux), ou si le mur d'eau devient un problème de jeu réel.

## Avantages et inconvénients des options

### 2. Écoulement simulé par le serveur
- Pour : l'eau réagit aux éditions (cascades, inondations), comme dans Minecraft.
- Contre : simulation dans le tick avec un budget, cascades de `BlockChanged` sur le channel `World`, chunks modifiés à persister. Le client ne peut pas prédire un écoulement qu'il ne simule pas.

### 3. Plan d'eau visuel côté client
- Pour : rien à changer au registre, au mailleur ou à la simulation.
- Contre : pas de lacs ni de rivières au-dessus du niveau de la mer, ou alors le client doit connaître les niveaux d'eau, ce qui change le protocole. Le plan traverse les grottes sous le niveau de la mer.

### 4. Couche de fluide par voxel
- Pour : eau et bloc dans la même case (algues, barrières immergées), niveaux partiels.
- Contre : change le format de chunk, le codec et ses goldens (ADR 0005), pour un besoin qui n'existe pas encore.

### a. `OPAQUE` désactivé seul / c. `TRANSLUCENT` / d. couche de rendu
- Voir la décision : (a) ne distingue pas l'eau du verre sans reconnaître le bloc par son id ; (c) ne couvre que le rendu ; (d) est plus général que nécessaire.

## Points à confirmer et références

- Couleur et opacité de l'eau (valeur alpha), et une face supérieure abaissée (par exemple à 7/8 de bloc) pour le style : à juger en jeu.
- Nage, flottaison et noyade : hors de cet ADR. À traiter avec le contrôleur (ADR 0008).
- Bord des rivières et des lacs quand le niveau d'eau change d'une colonne à l'autre (murs d'eau générés) : à traiter à l'étape R2 (ADR 0016).
- Tri des faces translucides par Bevy 0.20 (par entité ou plus fin) : **non vérifié**.
- Références : rapport `reports/Design génération procédurale voxel.md` (section « L'eau ») ; minecraft.wiki *Aquifer*, *Noise caves*, *River* (via les notes `water_caves_erosion.md`) ; code actuel : `crates/game_voxel/src/registry.rs`, `crates/game_voxel/src/mesher.rs`, `crates/game_sim/src/edit.rs`, `crates/game_client/src/terrain/chunks.rs`.
