# Mossholm · Crafting et machines de transformation

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Valider la conservation des ingrédients, de l’usure et des données lors des fabrications multiples. Le projet dispose déjà d’une grille extensible. Ajouter un établi plus grand ne demande pas un second moteur de recettes.

## 1. État de la fabrication

À cette révision, le serveur traite `SlotAction::Craft` et `FillGrid`. L’ancienne réponse `NotYet` concerne encore `QuickStack`. Le plan L3 indique que le code vient d’être écrit et que sa compilation et ses essais restent à confirmer. L’étape L4 décrit les machines futures.

| Élément existant | Rôle et limites |
|---|---|
| `recipe_kinds/<nom>.ron` et `at` | Une catégorie de fabrication est utilisable par plusieurs stations ou packs |
| `recipes/<nom>.ron` | Limites du code de contenu de 8 192 recettes, 256 catégories et 16 Kio par fichier de recette |
| `pattern`, `keys`, `mirrored` | Forme décalable dans la grille, miroir permis par défaut. Désactiver le miroir si le sens a une signification |
| `takes` | Ingrédients sans forme, par identifiant ou ensemble `#tag` |
| `count`, `wears`, `leaves` | Quantité, usure d’un outil réutilisable ou retour d’un récipient |
| `keeps_data` | Un ingrédient transmet son usure et ses données au premier résultat. Le serveur borne la fabrication à une opération dans ce cas |
| `gives` | Jusqu’à neuf piles de sortie. Chaque sortie de grille porte un identifiant et une quantité |
| `group`, `replaces` | Classement du livre et substitution de recettes. Un fichier contenant uniquement `replaces` peut supprimer une recette |

## 2. Exemple de référence

Recette de la spécification L3. Les références du pack doivent être présentes pour la charger. Les espaces de la forme sont significatifs.

```ron
(
    at: ["mossholm_survival:crafting"],
    pattern: ["PPP", " S ", " S "],
    keys: {
        "P": (item: "#mossholm_survival:planks"),
        "S": (item: "mossholm_survival:stick"),
    },
    gives: [(item: "mossholm_survival:wooden_pickaxe")],
    group: "tools",
)
```

Pour une recette sans forme, remplacer ensemble `pattern` et `keys` par `takes`. Éviter de faire correspondre un tag générique et une essence précise au même emplacement sans tester les deux ordres de dépôt.

## 3. Relier une recette à son établi

1. Déclarer une catégorie et la référencer dans `at`. Un établi alternatif peut annoncer la même catégorie.
2. Prévoir sur l’écran un groupe `from: Grid` avec `count`, `columns` et `makes`. La grille va jusqu’à 9 × 9. L’inventaire 2 × 2 et l’établi 3 × 3 sont deux configurations.
3. Pour une station personnelle, le plan utilise `opens` et `interact(action: use)`. Les cases appartiennent au joueur. Une grille commune stockée dans la machine reste une évolution distincte.
4. Afficher l’aperçu avec `Made()`. Les éléments `Recipes`, `RecipeSearch` et `RecipeTabs` composent le livre. Le remplissage déplace des ingrédients. La prise du résultat lance la fabrication.
5. Contrôler les références et les recettes sans station compatible avec `cargo xtask content-report`. Vérifier également l’accès au résultat dans le jeu.

## 4. Ce que fait le serveur

La fonction `craft` vérifie la station et reconstruit la grille. Elle refuse une quantité nulle ou une destination située dans la grille. Elle calcule ensuite le maximum réalisable selon les ingrédients et la place disponible avant d’émettre les opérations d’inventaire. Une demande de huit exemplaires peut donc en produire moins de huit. L’interface doit afficher le nombre effectivement créé.

## 5. Machines et extensions

**Prévu en L4.** `works` associe une catégorie de recettes, des groupes d’entrée et de sortie, un combustible éventuel, une vitesse et un état de fonctionnement. `fuel`, `takes_s` et les sorties probabilistes relèvent de ce plan. Ne pas les injecter dans le schéma actuel de `GivenFile`. Pour éviter un travail permanent, le plan prévoit des échéances et une reprise après déchargement.

| Priorité proposée | Évolution | Critère de décision |
|---|---|---|
| P0 | Explication du refus dans le livre | Distinguer station incompatible, outil épuisé, résultat sans place et recette remplacée |
| P0 | Détection de recettes concurrentes | Produire une grille témoin et identifier la recette gagnante, y compris par miroir et tags |
| P1 | Catalyseur conservé sans usure | Tester un moule qui reste en place. Ne pas utiliser `wears: 0` qui consomme l’ingrédient |
| P1 | Recettes de réparation | Conserver les données de l’outil et plafonner les usages restaurés à sa durabilité |
| P2 | Fabrication depuis des coffres autorisés | Valider ensemble les réservations et les permissions, y compris si deux joueurs visent la dernière ressource |

## 6. Tests de livraison

- Demander huit fabrications avec de la place pour trois. Comparer les coûts au résultat réel et aux récipients restitués.
- Essayer deux recettes dont les tags se recouvrent, puis modifier le pack dépendant. Vérifier client et serveur.
- Fermer l’établi, mourir puis se reconnecter avec une grille remplie. Chaque pile doit avoir un seul propriétaire.
- Présenter la dernière utilisation d’un outil et une sortie pleine. Aucun ingrédient ne doit disparaître si rien ne peut être produit.
- Pour L4, comparer deux fours identiques, dont un déchargé pendant la cuisson. Vérifier le combustible consommé, les sorties et le temps restant.

## Références du dépôt

- [crates/game_content/src/recipes.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_content/src/recipes.rs)
- [crates/game_content/src/recipes/load.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_content/src/recipes/load.rs)
- [crates/game_content/src/recipes/fits.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_content/src/recipes/fits.rs)
- [crates/game_server/src/inventory/actions.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_server/src/inventory/actions.rs)
- [crates/game_server/src/inventory/actions/crafting.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_server/src/inventory/actions/crafting.rs)
- [docs/specs/items-in-the-world.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/specs/items-in-the-world.md)
- [docs/adr/0092-drops-and-recipes-are-pack-data-and-recipes-name-a-kind-of-place.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/adr/0092-drops-and-recipes-are-pack-data-and-recipes-name-a-kind-of-place.md)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
