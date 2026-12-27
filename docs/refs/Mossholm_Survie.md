# Mossholm · Survie, jauges, dégâts et statuts

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Identifier le propriétaire de chaque effet. Un état imposé par une jauge se réapplique selon sa condition. Une potion ou un équipement qui l’efface directement peut produire un comportement incohérent.

## 1. Répartir les règles

| Concept existant | Rôle | Exemple |
|---|---|---|
| `gauges/<nom>.ron` | Bornes, départ, évolution conditionnelle, seuil, comportement après la mort | Vie, souffle, faim, énergie |
| `harms/<nom>.ron` | Source de dégâts avec jauge cible et éventuelle règle de chute | Chute, poison, feu |
| `statuses/<nom>.ron` | Effet persistant ou temporaire, changements sur les jauges, mouvement et résistances | Ralentissement, brûlure, protection |
| `consumed` | Effet immédiat ou statut accordé après usage | Boisson ou antidote |
| API Luau | Lecture, événement et modification contrôlée par le serveur | Défi de survie, région dangereuse |

Les variations de jauge dont les conditions sont simultanément vraies s’additionnent. `gives` associe un statut à une condition de jauge qui garde la main sur ce statut. Éviter qu’un script tente de le retirer en boucle.

## 2. Deux exemples indépendants de la référence

### Souffle

```ron
(
    max: 15,
    changes: [
        (each_s: -1, when: breathless),
        (each_s: 4, when: not(breathless)),
    ],
)
```

La jauge pleine atteint zéro en quinze secondes si la seule variation est de −1 par seconde. Elle remonte de zéro à quinze en 3,75 secondes à +4 par seconde avant les effets d’arrondi de simulation. Une conséquence à zéro doit être définie séparément.

### Poison

```ron
(
    lasts_s: 10,
    gauges: [(gauge: "mymod:life", each_s: -0.5, harm: "mymod:poison")],
    body: (walk: -20),
)
```

Le pack doit définir la jauge et le type de dégâts référencés. Sur dix secondes, le coût nominal est de cinq unités avant résistance et plafonds. Le statut ralentit également la marche.

## 3. Prévenir les erreurs de cumul

| Valeur de `again` | Deuxième application | Usage conseillé |
|---|---|---|
| `replace` | Redémarre la durée | Brûlure entretenue |
| `extend` | Ajoute de la durée | Potion cumulable dans le temps |
| `ignore` | Conserve le statut en cours | Protection contre une répétition |
| `stack(n)` | Redémarre et ajoute une charge jusqu’à la limite | Poison cumulable |

**Proposition P0.** Séparer les contributions de même effet par source quand le gameplay l’exige. Pendant une potion de protection, équiper puis retirer des bottes de résistance. Seule la contribution des bottes doit disparaître. Choisir et documenter une formule pour les résistances qui se chevauchent avant de créer des bonus d’ensemble.

## 4. Fonctions à envisager

- **P1 · Attributs.** Distinguer une valeur courante, une limite et un modificateur d’équipement. Après retrait d’une pièce augmentant la vie maximale, définir explicitement le devenir de l’excédent.
- **P1 · Inspecteur.** Afficher les variations nettes par seconde, les conditions actives, les sources et la résistance appliquée au dernier dégât.
- **P2 · Progression.** Pour un premier métier, conserver le niveau et l’expérience dans un schéma versionné par mod. Tester la cohérence entre récompense et progression avant une généralisation native.

## 5. Contrôles de livraison

1. Rejouer le même trajet sous l’eau avec récupération interrompue. Vérifier bornes, durée et transition au minimum.
2. Appliquer le poison près du seuil de mort avec et sans résistance. Une mort doit produire un seul événement.
3. Vérifier les règles de retour après mort et la conservation des statuts lors d’une reconnexion.
4. Tester avec plusieurs jauges actives et des conditions simultanées. Vérifier les valeurs côté serveur, puis l’affichage du client.
5. Contrôler que l’interface et le son ne se répètent pas à chaque tick lorsque la valeur reste au seuil.

## Références du dépôt

- [docs/pack-reference/gauges.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/gauges.md)
- [docs/pack-reference/statuses.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/statuses.md)
- [docs/pack-reference/harms.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/harms.md)
- [docs/pack-reference/items.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/items.md)
- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/script-api/README.md)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
