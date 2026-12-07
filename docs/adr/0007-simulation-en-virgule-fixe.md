---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Boucle jouable voxel locale.md`)
---

# ADR-0007 : Simulation en virgule fixe à 1/4096 de bloc, sans fonctions transcendantes

> Direction approuvée par l'utilisateur le 2026-12-07. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

La première boucle jouable (mouvement, collisions, saut) va écrire l'état prédit et rejoué de `game_sim` (INV-05). Il faut choisir la représentation des positions et des vitesses avant la première ligne de code, car elle conditionne la collision, le format sur le fil et le déterminisme entre plateformes (serveur Windows x64, client ARM). L'ADR 0004 impose déjà des positions quantifiées que le serveur simule telles quelles, mais son exemple (« 1/256 de bloc ») est trop grossier pour une simulation à 30 Hz. Cet ADR **précise l'ADR 0004** et **nuance l'ADR 0005**.

## Facteurs de décision

- Déterminisme bit à bit entre la prédiction client et le serveur, quelle que soit la plateforme.
- Collision exacte contre des faces de blocs entières, sans epsilon.
- Égalité entre l'état simulé et l'état envoyé : pas de fausse erreur de prédiction due à la quantification.
- Précision suffisante pour des constantes par tick (gravité, traînée) à 30 Hz (ADR 0002).
- Simplicité pour un développeur solo.

## Options envisagées

1. `f32` partout dans `game_sim`, quantifiés seulement à l'envoi.
2. `f32` avec discipline Box2D (pas de fast-math, pas de FMA, approximations maison de `sin`/`cos`/`atan2`).
3. **Entiers en virgule fixe : `i32` en 1/4096 de bloc.**
4. Virgule fixe plus grossière, 1/256 de bloc (l'exemple de l'ADR 0004).

## Décision

Option retenue : **3, `i32` en 1/4096 de bloc**.

- Les positions (`SubBlockPos`, dans `game_voxel` à côté de `BlockPos`) et les vitesses de `game_sim` sont des `i32` en 1/4096 de bloc (vitesse : unités par tick). `SUB_BLOCK_SHIFT = 12` ; la conversion vers un bloc est `>> 12`, qui arrondit vers −∞ comme le `>> 5` de `BlockPos` vers `ChunkPos`.
- Plage : un `i32` couvre ±524 288 blocs, 16 fois la borne du monde de l'ADR 0005.
- Sur le fil, ces `i32` sont transmis **tels quels** (varint postcard, sans perte) : l'état envoyé est l'état simulé.
- Les facteurs (traînée, élan, diagonale 1/√2) sont des entiers Q16 (×65 536). Les produits se calculent en `i64` avant le décalage.
- **Aucune fonction transcendante** `f32`/`f64` dans `game_sim` : `sin`, `cos`, `tan`, `atan2`, `powf`, `powi`, `exp`, `ln`, `mul_add`, etc. Le yaw `u16` se convertit en direction par une **table de sinus entière** (générée à la compilation ou commitée, testée contre `f64::sin`).
- `f32` reste réservé au **rendu** côté client (conversion `as f32 / 4096.0` pour l'interpolation et les `Transform`).

> Résumé : dans le contexte d'une simulation partagée, prédite côté client et rejouée par le serveur, face au non-déterminisme des fonctions mathématiques de la libm et aux epsilons de collision des flottants, nous choisissons des entiers `i32` en 1/4096 de bloc et une table de sinus entière pour obtenir un déterminisme et une collision exacts sans effort, en acceptant d'écrire nous-mêmes l'arithmétique à virgule fixe et ses pièges d'arrondi.

### Conséquences

- Positif : collision exacte (la boîte se recale sur la face entière), comparaison prédiction/serveur bit à bit, aucune dérive loin de l'origine dans la simulation.
- Positif : `>> 12` et le `>> 5` existant partagent la même convention pour les négatifs.
- Négatif : deux pièges d'arithmétique entière à tester. (1) Traînée asymétrique : `(v * f) >> 16` arrondit vers −∞, une vitesse négative ne revient jamais à zéro ; on applique la traînée sur la valeur absolue (ou avec `/`) et on ajoute un seuil d'annulation. (2) Débordement : produits en `i64`, vitesse bornée par une vitesse terminale.
- Négatif : la borne d'une boîte est exclusive ; la dernière cellule couverte par un max `m` est `(m - 1) >> 12`, pas `m >> 12`.
- ADR 0004 : la précision des positions quantifiées est 1/4096 de bloc, pas 1/256, et les positions ne sont pas relatives au chunk.
- ADR 0005 : la justification `f32` de la borne du monde (±32 768 blocs) ne vaut plus que pour le **rendu**. La simulation n'en dépend plus ; la borne reste (rendu, `is_in_world`).
- Code et agents : `INV-05` interdit les fonctions transcendantes dans `game_sim`. Les `disallowed-methods` correspondants s'ajoutent à `crates/game_sim/clippy.toml` (étape 5 du plan). Ne jamais activer `clippy::suboptimal_flops`, qui pousse vers `mul_add`.

### Confirmation

- proptest : `SubBlockPos::block()` est un `floor` exact, y compris en négatif, cohérent avec `BlockPos::split`.
- Test de la table de sinus contre `f64::sin` à 1 LSB près.
- Golden du hash d'une trajectoire de 300 ticks (déterminisme).
- `crates/game_sim/clippy.toml` refuse les fonctions transcendantes (`cargo clippy -D warnings` en CI).
- À remettre en cause si une mécanique exige une précision sous 1/4096 de bloc ou une plage au-delà de ±524 288 blocs (recentrage d'origine).

## Avantages et inconvénients des options

### 1. `f32` partout
- Pour : naturel avec Bevy, aucune conversion.
- Contre : `sin`, `powf`, `exp`, `atan2` dépendent de la libm de la plateforme ; une prédiction non quantifiée ne correspond jamais exactement à l'état serveur quantifié ; précision dégradée près des bords du monde (≈ 0,004 bloc à 32 768).

### 2. `f32` avec discipline Box2D
- Pour : déterminisme multiplateforme démontré par Box2D v3.
- Contre : disciplines coûteuses et fragiles (contraction FMA, approximations maison), le problème de quantification reste entier.

### 4. 1/256 de bloc
- Pour : valeurs plus petites sur le fil.
- Contre : trop grossier à 30 Hz ; la gravité vaudrait environ 7,9 unités/tick², et arrondir à 7 ou 8 la fausse d'environ 12 %.

## Points à confirmer et références

- Table de sinus : `const fn` évaluée à la compilation (arithmétique flottante stable en `const fn` : **de mémoire, non vérifié**) ou table commitée avec test.
- Taille réelle des positions sur le fil (varint de grands `i32`) : à mesurer quand la réplication arrivera.
- Rapport `reports/Boucle jouable voxel locale.md` ; Box2D, *Determinism* (2024) ; Gaffer on Games, *Floating Point Determinism* ; users.rust-lang.org, *On getting floating points deterministic*.
