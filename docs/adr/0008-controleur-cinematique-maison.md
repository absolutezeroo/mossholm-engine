---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Boucle jouable voxel locale.md`)
---

# ADR-0008 : Contrôleur de personnage cinématique maison, sans moteur physique

> Direction approuvée par l'utilisateur le 2026-12-07. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

Le joueur doit marcher, sauter et glisser le long des murs d'un monde de cubes, avec une logique prédite par le client et rejouée par le serveur (ADR 0002, INV-05). Il faut décider si ce mouvement s'appuie sur un moteur physique de l'écosystème Bevy ou sur un contrôleur écrit à la main dans `game_sim`, avant d'écrire le mouvement.

## Facteurs de décision

- Déterminisme et coût du rollback : l'état à rejouer doit être petit et exact.
- Coût d'une édition du monde : une case cassée doit compter dès le tick suivant.
- Compatibilité avec la virgule fixe de l'ADR 0007.
- Indépendance vis-à-vis des montées de version de Bevy.
- Simplicité pour un développeur solo.

## Options envisagées

1. **Contrôleur cinématique maison dans `game_sim`, balayage AABB axe par axe (méthode Minecraft).**
2. avian 0.8 (`move_and_slide` cinématique, feature `enhanced-determinism`).
3. bevy-tnua 0.33 sur avian ou bevy_rapier (contrôleur flottant et dynamique).
4. bevy_ahoy (construit sur le `move_and_slide` d'avian).

Versions relevées le 2026-12-07 dans le rapport, non revérifiées sur crates.io.

## Décision

Option retenue : **1, contrôleur cinématique maison**.

- Le joueur est une AABB (0,6 × 1,8 × 0,6 bloc) en virgule fixe (ADR 0007). À chaque tick : `delta = vel`, collecte des blocs solides dans l'AABB étendue du delta (boucles sur des plages d'entiers, jamais de `HashMap`), réduction du delta sur Y, puis sur l'axe horizontal dominant, puis sur l'autre. Chaque axe est testé sur toute la distance : pas d'effet tunnel, pas de sous-pas.
- Seule la composante bloquée de la vitesse est annulée (glissement naturel). Le chevauchement sur les autres axes est **strict** (`a.min < b.max && a.max > b.min`).
- La gravité s'applique même au sol ; `on_ground = hit_y && dy_original < 0`.
- **Entité dans un chunk non chargé = gelée** : l'accesseur du monde de la simulation renvoie `Option<BlockId>` (`None` = inconnu, jamais air). Si une cellule de la zone collectée est inconnue, le tick ne déplace pas l'entité. *(Precision of 2026-12-09, ADR 0026 amendment: the frozen tick also zeroes the velocity, position and movement state unchanged, so the next input can move away at once; and a cell outside the world is solid, a border wall, never unknown.)*
- **Aucun moteur physique** dans l'état prédit ou autoritaire. avian reste envisageable plus tard **côté client uniquement**, pour du cosmétique (débris), jamais dans l'état prédit.
- Sémantique de l'input (`MoveInput` de `game_protocol`, `yaw: u16`, `buttons: u8`) : le saut est transmis **maintenu**, et la simulation dérive le front en comparant au `prev_buttons` stocké dans l'état. Coyote time et tampon de saut sont des compteurs de l'état rejoué, jamais des minuteries ni des `Local<T>`.

> Résumé : dans le contexte d'un monde de cubes à mouvement prédit et rejoué, face au coût des colliders par chunk et du rollback d'un monde physique entier, nous choisissons un contrôleur cinématique maison à balayage par axe pour obtenir un état à rejouer minimal (`SimPos`, `SimVel`, `MoveState`) et exact, en acceptant d'écrire à la main la poussée entre entités, les plateformes mobiles et les montures.

### Conséquences

- Positif : le contrôleur lit directement la palette des chunks ; une édition compte dès le tick suivant ; rien à reconstruire.
- Positif : aucune dépendance physique à suivre lors d'une montée de Bevy.
- Négatif : poussée entre entités, plateformes mobiles, montures et auto-step seront écrits à la main. Pas de step-up pour l'instant (code mort avec des cubes pleins) ; à trancher après avoir joué.
- Négatif : le client se fige le temps qu'un chunk arrive, puis reçoit une correction.
- Code : `move_aabb` et `step_player` sont des fonctions pures de `game_sim`, testables sans Bevy ; le monde de simulation est un `BTreeMap<ChunkPos, ChunkStorage>` (ordre déterministe).

### Confirmation

- Tests purs de `move_aabb` : chute exacte sur le sol, glissement le long d'un mur, coin, plafond, pas d'effet tunnel à vitesse terminale, frontière de chunk en coordonnées négatives, borne `(max − 1) >> 12`, gel dans un chunk absent.
- `cargo xtask deps-check` et revue : ni avian, ni rapier, ni tnua dans `game_sim`, `game_server` ou l'état prédit.
- À remettre en cause si le jeu a besoin de formes non cubiques nombreuses (pentes, demi-blocs) ou de physique entre entités que le contrôleur ne peut pas couvrir simplement.

## Avantages et inconvénients des options

### 1. Contrôleur maison
- Pour : méthode éprouvée des jeux voxel (Minecraft, Luanti), exact en virgule fixe, état de rollback minimal.
- Contre : fonctionnalités physiques avancées à écrire soi-même.

### 2. avian
- Pour : `move_and_slide` prêt à l'emploi, écosystème Bevy.
- Contre : colliders par chunk à reconstruire à chaque édition ; rollback de tout le monde physique (solveur, caches de contacts) ; son README range encore le « vrai déterminisme multiplateforme » dans les travaux futurs ; attente d'une version compatible à chaque montée de Bevy.

### 3. bevy-tnua
- Pour : contrôleur riche (saut, pentes, accroupi).
- Contre : contrôleur flottant et dynamique ; son README ne parle ni de réseau, ni de rollback, ni de déterminisme ; mêmes coûts qu'avian dessous.

### 4. bevy_ahoy
- Pour : contrôleur cinématique au-dessus d'avian.
- Contre : pas de ligne de compatibilité publiée pour Bevy 0.20 ; hérite des coûts d'avian.

## Points à confirmer et références

- Auto-step d'un bloc entier ou rien : après avoir joué (étape 11 du plan).
- Combinaisons contradictoires de `MoveInput` (AVANT + ARRIÈRE, GAUCHE + DROITE, SPRINT + ACCROUPI) : règle à fixer et tester dans `step_player`. Proposition : les axes opposés s'annulent, ACCROUPI prime sur SPRINT. Le bit 7 est masqué (`MoveInput::ALL_BUTTONS`) avant tout calcul de front.
- Dimensions entières de l'AABB : 0,6 bloc vaut 2 457,6 unités, non représentable. Proposition : demi-largeur 1 229 u (largeur 2 458 u), hauteur 1,8 bloc ≈ 7 373 u, figées comme constantes de `game_sim`.
- API d'input de lightyear 0.31 (tick manquant, redondance) : **non vérifiée**, peut faire évoluer la forme de `MoveInput`.
- Rapport `reports/Boucle jouable voxel locale.md` ; mcpk.wiki *Collisions* et *Vertical Movement Formulas* ; TrueCraft wiki *Entity Movement And Physics* ; Luanti `collision.cpp` ; Veloren `phys/mod.rs` ; README de bevy-tnua et d'avian.
