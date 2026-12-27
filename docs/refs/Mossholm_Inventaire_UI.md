# Mossholm · Inventaire, conteneurs et interfaces

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Une interface affiche une opération possible. Le serveur vérifie les piles réelles au moment de la réaliser. Ce principe concerne autant l’établi que le transfert depuis un sac ou une machine.

## 1. Séparer les responsabilités

| Source | Responsabilité |
|---|---|
| `screens/<nom>.ron` | Groupes de cases, valeurs et actions connues du serveur |
| `assets/screens/<nom>.ron` | Placement visuel, panneaux, défilement, textes, boutons, onglets et grilles |
| `inventory/actions.rs` | Déplacements, séparation, fusion, échange, tri, sélection, déplacement rapide, jet et fabrication |
| `inventory/sync.rs` | État initial, puis changements des cases avec révision |
| API Luau `screens` | Ouvrir ou fermer, traiter les boutons, publier des nombres, textes, indicateurs et représentations d’objets |

**Écart de documentation à corriger.** La référence générée consultée décrit les groupes `Player` et `Block`. La spécification L3 et le serveur comportent aussi le travail sur la grille. Vérifier la génération des pages et des exemples avant de déclarer les packs compatibles. `QuickMove` est disponible. `QuickStack` reçoit encore `NotYet`.

## 2. Cas pilote · Établi personnel

Le résultat affiché est une prévisualisation. Le serveur vérifie à nouveau la grille lorsque le joueur récupère le résultat.

| Étape | Comportement à conserver |
|---|---|
| Ouverture | Vérifier le poste et l’accès. Deux joueurs au même établi ont des ingrédients séparés |
| Consultation | `Recipes`, `RecipeSearch` et `RecipeTabs` guident le joueur. Le survol montre les emplacements nécessaires |
| Remplissage | `FillGrid` restitue le contenu précédent puis propose les ingrédients. Refuser si la restitution est impossible |
| Fabrication | `Craft` relit la grille et borne la quantité. Une cellule d’ingrédient ne peut servir de destination |
| Fermeture et retour | Tester la restitution, la sauvegarde après interruption et la politique de mort du monde |

Pour une machine dont les ingrédients restent accessibles à plusieurs joueurs, utiliser la notion de stockage partagé. Une grille personnelle de neuf cases ne suffit pas à définir le partage.

## 3. Améliorations proposées

| Priorité | Fonction | Règle de conception |
|---|---|---|
| P0 | Explication du refus | Afficher un motif exploitable et rafraîchir uniquement les valeurs périmées |
| P0 | Réservation des cases | Distinguer une action en attente d’une confirmation. Un double clic ne doit jamais dupliquer une pile |
| P1 | `QuickStack` | Déposer en priorité dans les piles compatibles, ignorer la grille et les cases protégées, préserver les données |
| P1 | Favoris et verrouillage | Séparer la préférence locale du contrôle serveur. Un tri ou dépôt automatique doit respecter le verrou |
| P1 | Équipement modulaire | Identifiant stable de groupe, filtre, règle de migration si le mod est retiré |
| P2 | Recherche transversale | Indexer uniquement les conteneurs auxquels le joueur a accès. N’exposer aucun contenu d’un coffre privé |

## 4. Maquette fonctionnelle à implémenter

Sur grand écran, placer le livre à gauche, la grille et le résultat au centre, puis l’inventaire et la barre rapide sous l’action. Sur petite largeur, ouvrir le livre dans un panneau repliable en conservant la sélection. Présenter en toutes lettres les ingrédients manquants et le nombre réalisable. Une couleur seule ne permet pas de distinguer une case bloquée d’une case vide.

## 5. Recette de validation

1. Ouvrir le même coffre avec deux joueurs et prendre la dernière pile au même tick. Un seul transfert doit aboutir.
2. Lancer un remplissage avec un inventaire plein et une grille non vide. Vérifier les identifiants avant et après refus.
3. Trier une pile usée, une pile avec métadonnées et un sac rempli. Comparer contenu, usure et propriétaire.
4. Fermer puis rouvrir l’écran avec un délai réseau pendant un clic. Le résultat de la session précédente ne doit pas modifier la suivante.
5. Contrôler au clavier et à plusieurs échelles d’interface que l’aide et le résultat restent lisibles.

## Références du dépôt

- [docs/pack-reference/screens.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/screens.md)
- [docs/pack-reference/screen-looks.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/screen-looks.md)
- [crates/game_server/src/inventory/actions.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_server/src/inventory/actions.rs)
- [crates/game_server/src/inventory/actions/crafting.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_server/src/inventory/actions/crafting.rs)
- [crates/game_server/src/inventory/sync.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_server/src/inventory/sync.rs)
- [docs/specs/items-in-the-world.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/specs/items-in-the-world.md)
- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/script-api/README.md)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
