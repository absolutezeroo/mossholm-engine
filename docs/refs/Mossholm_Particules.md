# Mossholm · Particules et retours visuels

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Rendre un mécanisme lisible à distance sans imposer un effet par cellule modifiée. Une lampe peut signaler son état par sa lumière. Une gerbe d’étincelles marque plutôt un incident ou la première activation d’un réseau.

## 1. Ce que le pack sait déjà faire

Le fichier `assets/particles/<nom>.ron` décrit un effet. Le client peut le lancer depuis les événements de blocs, les personnages et les conditions du lieu. Luau dispose également de `particles.emit(effect, at)` pour les événements décidés par le serveur.

| Groupe de champs | Utilisation |
|---|---|
| `emitters`, `count`, `per_s`, `lasts_s` | Combiner une impulsion et une émission continue. Jusqu’à 256 particules initiales et 200 par seconde sur 60 secondes par émetteur selon la référence |
| `from`, `offset`, `toward`, `spread_degrees` | Origine et direction de sortie |
| `speed`, `gravity`, `drag`, `sway` | Trajectoire, freinage et oscillation |
| `look`, `color`, `glow`, `facing` | Apparence et orientation |
| `life_s`, `size_over_life`, `color_over_life`, `opacity_over_life` | Évolution au cours de la vie, jusqu’à huit points par courbe |
| `at_blocks`, `at_fluids`, `at_contact`, `at_end` | Réactions et effets secondaires. Vérifier les cascades |
| `appears`, `seen_from` | Apparition ambiante et distance de visibilité. Portée par défaut de 32 blocs, réglable de 4 à 128 |

## 2. Exemple existant · Étincelles

Exemple de la référence, à placer dans `assets/particles/sparks.ron`.

```ron
(
    emitters: [(
        count: (2, 3),
        color: ["#ffd27a"],
        glow: 1.0,
        speed: (1.0, 3.0),
        gravity: 14.0,
        life_s: (0.3, 0.8),
        size: 0.05,
    )],
)
```

Une activation crée deux ou trois étincelles. Mille activations au même instant demanderaient donc 2 000 à 3 000 particules avant application des limites. Compter séparément les demandes, les particules acceptées et les effets encore visibles.

## 3. Direction artistique proposée

| Situation | Déclencheur | Rendu attendu |
|---|---|---|
| Porte de temple | Début et fin de mouvement | Poussière au contact du sol, quelques éclats au verrouillage |
| Cristal gravitationnel | Activation puis maintien proche | Impulsion brève puis faible émission. Une trajectoire courbe vers le centre demande de vérifier le support du moteur |
| Atelier | Travail réellement engagé | Étincelles au choc et fumée liée à la chauffe |
| Eau | Première collision avec un corps | Éclaboussure proportionnée, sans émission continue par cellule |
| Statut | Début, maintien, fin | Silhouette et icône distinctes pour rester compréhensible sans couleur |

## 4. Extensions et tests proposés

- **P0 · Diagnostic.** Attribuer à chaque effet ses émissions, naissances, refus et temps de simulation. Une source unique doit pouvoir être isolée depuis le débogueur.
- **P0 · Budget de lisibilité.** Réserver une part des effets proches aux avertissements de danger. Réduire les effets décoratifs lointains avant de masquer un impact.
- **P1 · Regroupement spatial.** Tester une émission par zone et par intervalle pour un réseau de lampes. Comparer la perception et le temps d’image à caméra fixe.
- **P1 · Accessibilité.** Prévoir une réduction des éclats intenses et une alternative visuelle stable. Aucune règle de dégâts ne doit dépendre de l’apparition d’une particule.

### Contrôle de charge

Utiliser la scène `lamps` comme support dans une copie de test. Comparer la scène de base, un effet par commutation et un effet par groupe. Conserver la même résolution et la même caméra. Mesurer P99, particules actives et délai de disparition après coupure. Vérifier qu’un effet qui vient de `particles.emit` ne déclenche pas aussi la même émission locale.

## Références du dépôt

- [docs/pack-reference/particles.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/particles.md)
- [crates/game_client/src/particles.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_client/src/particles.rs)
- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/script-api/README.md)
- [perf/scenes/lamps.ron](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/perf/scenes/lamps.ron)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
