# Mossholm · Butin, récolte et tables de récompenses

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Garantir qu’une disparition de bloc donne exactement une fois le résultat prévu, y compris si le chunk attend encore ses données. L’ADR 0092 identifie une fenêtre de perte lors d’un arrêt serveur pendant cette attente.

## 1. Capacités présentes et limites

L’étape L2 est indiquée comme écrite et en attente de validation. Les données de butin sont décidées côté serveur. Les définitions de recettes, elles, doivent aussi permettre au client de calculer son aperçu.

| Déclaration | Comportement |
|---|---|
| `drops: itself` | Comportement par défaut pour un bloc ayant un objet associé |
| `drops: nothing` | Aucune récompense |
| `drops: table("pack:nom")` | Référence vers `loot/nom.ron` du pack |
| `drops: [...]` | Liste locale évaluée dans l’ordre |
| `item`, `table` ou `itself: true` | Choix de la source d’une entrée |
| `count`, `chance`, `last` | Quantité fixe ou intervalle, probabilité en millièmes, arrêt si l’entrée a produit un résultat |
| `when` | Conditions sur outil, état, cause de disparition, biome ou négation |

Les tags d’objets sont définis par les fichiers `item_tags` et les déclarations des objets. Vérifier les tags hérités des blocs plaçables lors du remplacement d’un pack. Un tag vide peut rendre une recette ou une récompense inaccessible.

## 2. Exemple commenté

Extrait de la référence de table. Les identifiants sont illustratifs.

```ron
(entries: [
    (itself: true, when: (tool: "#mymod:cutters"), last: true),
    (item: "mymod:seed", chance: 50),
])
```

Avec un outil du tag `cutters`, la première entrée rend le bloc et interrompt la lecture. Sinon la graine a une probabilité de 50 sur 1 000, soit 5 %. Sur 10 000 essais indépendants sans cet outil, l’espérance est de 500 graines. Ne pas exiger exactement 500 résultats dans un test aléatoire.

**Piège de format.** Le champ `chance` du butin est en millièmes, tandis que celui d’un statut accordé par `consumed.gives` est en pourcentage. Une valeur de 50 signifie respectivement 5 % et 50 %. Montrer l’unité dans les diagnostics et les outils d’édition.

## 3. Valider chaque cause

| Cause | Cas à reproduire | Invariant |
|---|---|---|
| `broken` | Miner avec puis sans l’outil requis | Le serveur utilise l’outil constaté au travail |
| `unsupported` | Retirer le support d’une plante | Le retrait indirect possède sa propre règle |
| `washed` | Faire passer un fluide | La même disparition ne doit pas produire aussi le cas du minage |
| `landed` | Bloquer la réception d’un bloc qui tombe | Une seule résolution de chute |
| `crushed` | Écraser par piston | Aucun double paiement avec le remplacement |
| Transformation programmée | Changer un état puis remplacer le bloc | Exiger un déclenchement de butin explicite lorsque la règle le prévoit |

## 4. Évolutions proposées

1. **P0 · Reprise après interruption.** Enregistrer une intention de récompense avec la modification du bloc, puis la solder une seule fois. Simuler un arrêt après chaque étape en vérifiant le registre des piles. Éviter de relancer le tirage lors de la reprise.
2. **P0 · Inspecteur de butin.** Entrer une graine, un bloc, ses propriétés, l’outil, le biome et la cause. Afficher les entrées écartées, les tirages, la clause d’arrêt et la quantité finale.
3. **P1 · Choix pondéré exclusif.** Ajouter un groupe seulement pour les tables qui doivent garantir exactement un résultat. Trois entrées indépendantes à 33 % peuvent donner zéro ou plusieurs récompenses.
4. **P1 · Données transmises.** Le plan réserve `with_data` et `items.on_block_gives` à un travail ultérieur. Définir les données transmissibles par propriétaire avant de permettre la récupération d’une machine configurée.

**Essai final.** Détruire un coffre chargé à cheval sur une phase de sauvegarde. Séparer la récompense du bloc des piles qu’il contenait. Comparer les identifiants, quantités, usures et données de mods avant et après redémarrage.

## Références du dépôt

- [docs/pack-reference/loot.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/loot.md)
- [docs/pack-reference/blocks.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/blocks.md)
- [docs/pack-reference/item-tags.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/item-tags.md)
- [docs/pack-reference/items.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/items.md)
- [docs/specs/items-in-the-world.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/specs/items-in-the-world.md)
- [docs/adr/0092-drops-and-recipes-are-pack-data-and-recipes-name-a-kind-of-place.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/adr/0092-drops-and-recipes-are-pack-data-and-recipes-name-a-kind-of-place.md)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
