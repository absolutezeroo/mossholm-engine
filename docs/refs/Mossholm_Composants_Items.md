# Mossholm · Composants des items

**Guide de conception pour les objets et les packs** · 27 décembre 2026 · [Révision 31c57e0](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/items.md)

**Décision recommandée.** Conserver les sept sections RON actuelles et leurs noms. Les prochaines capacités les plus utiles sont les actions ciblées des outils, la gestion explicite de leur coût et l’équipement. Une houe, une hache et une clé mécanique doivent pouvoir partager le même système de ciblage et d’usure.

Ce document distingue les capacités **existantes**, les travaux **prévus** et les **propositions**. Les noms de champs proposés sont provisoires. Les exemples tirés du dépôt sont séparés du pseudo-RON.

## 1. Les sept sections existantes

La référence de compatibilité est le [chargeur ItemFile](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_content/src/items/load.rs). Lire uniquement `ItemType` ferait oublier des règles gérées séparément, notamment `lies`.

| Section RON | Capacité actuelle | Décision |
|---|---|---|
| `stack` | `max` limite la pile, 99 par défaut, jusqu’à 999. Une pièce qui s’use ou contient des piles se limite à un exemplaire | Garder les règles de quantité dans cette section |
| `durability` | `max` fixe la durée d’usage. L’absence de section signifie qu’il n’y a pas d’usure | Étendre les coûts par action. Écarter le doublon `durable` |
| `places` | Référence le bloc posé. Un bloc plaçable génère normalement son objet | Conserver la forme texte et la résolution actuelle du placement |
| `tool` | `class`, `tier` et `speed` déterminent la spécialité, le niveau et la vitesse en pourcentage | Ajouter éventuellement des spécialités secondaires |
| `consumed` | Durée, seuils de jauges, effets, retraits d’effets et objet restitué | Réutiliser pour nourriture, boissons, remèdes et consommables à plusieurs usages |
| `holds` | `slots` de 1 à 1 024, `per_slot` jusqu’à 65 535. Les piles internes conservent leurs données | Étendre les filtres et l’approvisionnement |
| `lies` | `lasts` règle la durée de présence au sol, `survives` les types de dégâts auxquels la pile résiste | Ajouter des paramètres physiques lorsque le gameplay le demande |

### Exemples existants dans le pack Survival

[Pioche en bois](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/content/mossholm_survival/items/wooden_pickaxe.ron) · 60 utilisations, classe pioche, niveau 1, vitesse de 200 %.

```ron
(
    durability: (max: 60),
    tool: (class: "mossholm_survival:pickaxe", tier: 1, speed: 200),
)
```

[Pomme](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/content/mossholm_survival/items/apple.ron) · La jauge de faim conditionne l’usage et reçoit quatre points à la consommation.

```ron
(
    stack: (max: 64),
    consumed: (
        takes_s: 1.6,
        while_under: [(gauge: "mossholm_survival:hunger", value: 19.5)],
        gauges: [(gauge: "mossholm_survival:hunger", by: 4)],
    ),
)
```

## 2. Capacités déjà disponibles ailleurs

| Besoin | Système à réutiliser | Ce qui reste éventuellement à ajouter |
|---|---|---|
| Modèle 3D, image, main, vue subjective, icône, rendu au sol | `assets/items` avec `model`, `picture`, `hand`, `first_person`, `icon`, `ground` | Apparence d’une pièce portée sur un emplacement du corps |
| Animation d’outil | `assets/animations` avec `mine`, `use`, `hold` et `consume`, sélection par objet ou classe | Des phases d’attaque et de parade si le combat les exige |
| Nourriture, potion et antidote | `consumed.gauges`, `gives`, `ends`, `ends_all`, `leaves` | Une gourde peut déjà rendre son contenant à la dernière utilisation |
| Dégâts et résistances | `harms` et `statuses.resists` | Attribution d’un effet à une source équipée |
| Données de mod | `items.data` et `items.set_data` en Luau | Schéma natif pour les valeurs que le moteur doit valider lui-même |
| Utilisation spéciale | `items.on_used` quand la pose, la consommation et le bloc ne répondent pas | Paramètres déclaratifs et priorité explicite selon la cible |
| Délai d’usage | Limiteur serveur `BETWEEN_USES` et temporisateurs Luau | Recharge de gameplay propre à un objet ou partagée entre plusieurs objets |
| Jet et ramassage | Piles au sol, mouvement et persistance gérés par le serveur | Un projectile de combat aurait des règles de collision et d’impact distinctes |

Un délai réseau protège le serveur. Une recharge de gameplay décide quand l’action est disponible. Les deux contrôles doivent rester indépendants.

## 3. Ce que la feuille de route couvre déjà

- **L2** prévoit les tags d’objets et les tables de butin. Les propositions qui utilisent `#survival:arrows` ou `#survival:logs` en dépendent.
- **L3** prévoit les recettes, les catégories de fabrication, les ingrédients réutilisés avec usure et les récipients restitués.
- **L4** prévoit `fuel` et les transformations avec durée. Le combustible ne nécessite donc pas une seconde définition.
- **Données de mods, étape 6** prévoit les projectiles avant les créatures. Le lanceur décrit ci-dessous s’intégrerait à ce chantier.

Ces étapes sont des intentions de conception. Dans le [traitement serveur des actions](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_server/src/inventory/actions.rs), `Drop` est traité et `Craft` ainsi que `QuickStack` renvoient encore `NotYet` à cette révision.

## 4. Extensions recommandées

| Priorité | Section | Extension proposée | Exemple et limite |
|---|---|---|---|
| P0 | `durability` | Coût selon l’action et devenir de l’objet cassé | Une épée perd une unité par frappe et deux en minant. Débiter une seule fois après validation |
| P0 | `tool` | Plusieurs profils classe, niveau, vitesse | Une pioche-pelle peut être meilleure sur la pierre. Conserver la syntaxe actuelle pour une seule classe |
| P1 | `holds` | Filtre d’entrée, collecte et fourniture automatiques facultatives | Un carquois accepte les flèches et fournit la munition à l’arc. Contrôler aussi les transferts Luau |
| P1 | `places` | Conditions supplémentaires propres à l’objet et quantité consommée | Deux objets peuvent poser le même bloc selon des règles différentes. Le serveur vérifie toujours la pose |
| P2 | `lies` | Flottabilité, rebond, friction et délai de ramassage par type | Une plume et une pierre se comportent différemment. Garder la suspension physique au repos |

### Pseudo-RON proposé · Usure par action

Ce format n’est pas chargé actuellement. L’ancienne syntaxe `durability: (max: 60)` doit conserver exactement son comportement.

```ron
durability: (
    max: 750,
    costs: (mining: 2, attack: 1, blocking: 1),
    on_break: (becomes: "survival:broken_sword"),
)
```

Décider du coût des actions multiples avant de les introduire. Une attaque de zone facture-t-elle une frappe ou chaque cible ? Une foreuse s’arrête-t-elle dès que la charge est épuisée ? Les règles doivent être reproductibles côté serveur.

## 5. Nouvelles capacités prioritaires

Les noms servent à préciser une responsabilité. Une ligne peut devenir un champ d’un autre composant si elle n’a pas de comportement autonome.

| Ordre | Nom proposé | Responsabilité | Première application |
|---|---|---|---|
| 1 | `actions` | Sélectionner une action primaire, secondaire ou alternative selon la cible | Utiliser un outil sur une surface ou dans le vide |
| 2 | `block_actions` | Appliquer une transformation autorisée en préservant les propriétés compatibles | Labourer, écorcer, créer un chemin, tourner une machine |
| 3 | `costs` | Regrouper les dépenses de jauge, d’énergie, de munition et d’usure | Cristal utilisant du mana |
| 4 | `cooldown` | Recharge par action et groupe avec portée explicite, joueur ou exemplaire | Deux bâtons partagent un délai, même après échange de slot |
| 5 | `equipment` | Déclarer les emplacements et exclusions | Casque, cape, bague, main secondaire |
| 6 | `grants` | Accorder un statut tant que sa source est équipée | Bottes résistantes au feu |
| 7 | `modifiers` | Modifier des attributs par une règle de cumul déterministe | Bonus de vie maximale ou de puissance |
| 8 | `weapon` | Type de dégâts, puissance, portée, recul et récupération | Épée, masse ou hache utilisable au combat |
| 9 | `attack_pattern` | Géométrie du coup et nombre de cibles | Estoc, balayage, frappe au sol |
| 10 | `blocking` | Fenêtre de protection, angle et dépense à l’impact | Bouclier frontal |
| 11 | `charge` | Maintien, seuil, relâchement et annulation | Arc ou marteau chargé |
| 12 | `launcher` et `ammunition` | Sélection de la munition puis création du projectile serveur | Arc, arbalète et carquois |
| 13 | `fluid_container` | Prélever et restituer un volume validé | Seau ou gourde |
| 14 | `area_mining` | Plan ou volume de minage borné, avec contrôle de chaque cellule | Marteau 3 × 3 |
| 15 | `repair` | Indiquer les matériaux compatibles et la quantité restaurée | Enclume utilisant le futur moteur de recettes |
| 16 | `script` | Associer un script et des paramètres réutilisables à un type | Plusieurs cristaux pilotés par le même script Luau |

### Pseudo-RON proposé · Hache à écorcer

Exemple de conception. Les identifiants sont illustratifs. Cette section demanderait un nouveau schéma et une résolution serveur.

```ron
block_actions: [
    (
        trigger: secondary,
        target: "survival:oak_log",
        action: replace(
            block: "survival:stripped_oak_log",
            preserve: ["axis"],
        ),
        wear: 1,
    ),
],
```

**Règle de résolution proposée.** Par défaut, un bloc interactif garde la priorité. Une action alternative explicite permet à l’outil de la prendre. Le serveur relit la cible, la main et les protections. Il contrôle la compatibilité de `axis` avant de remplacer le bloc. Le remplacement et l’usure sont validés ensemble. Un refus ne coûte rien. Une seule règle doit facturer l’usure, même si `durability.costs` définit aussi une valeur par défaut.

## 6. Catalogue complémentaire à arbitrer

| Famille | Noms proposés | Décision de conception |
|---|---|---|
| Combat avancé | `parry`, `on_hit`, `critical`, `combo` | Les rattacher d’abord aux règles de défense et de frappe. Déclencher les effets sur impact confirmé |
| Équipement | `set_bonus`, `requirements`, `binding` | Réévaluer les ensembles au changement d’équipement. Définir les règles de transfert et de mort |
| Personnalisation | `enchantable`, `sockets`, `dyeable`, `appearance_override` | Le type décrit les possibilités. L’exemplaire conserve les choix. Le pack visuel réalise le rendu |
| Entretien | `upgrades`, `quality`, `salvage`, `reforge` | Préférer une recette pour une transformation et une donnée d’exemplaire pour la qualité |
| Récolte | `vein_mining`, `harvest_rules` | Borner la recherche de filon. Confier les récompenses aux futures tables de butin |
| Outils spécialisés | `ignites`, `fertilizes`, `rotates`, `measures`, `copies_state` | Les traiter comme variantes de `block_actions`. Limiter la copie aux propriétés autorisées |
| Industrie | `energy_storage`, `energy_consumer`, `energy_provider` | Définir d’abord une unité, la capacité et une opération de transfert conservant la quantité |
| Logistique | `fluid_storage`, `transfer`, `filter`, `link`, `modules` | Réutiliser le contrat de `holds` pour les piles. Une réserve de fluide exige sa propre unité |
| Magie | `targeting`, `channeling`, `aura`, `teleport`, `summons` | Partager ciblage et coûts. Utiliser Luau pour la téléportation disponible. Attendre les entités pour l’invocation |

## 7. Stockage, Luau et multijoueur

**Séparer trois durées de vie.** Le type porte la capacité maximale. L’exemplaire conserve son usure, sa charge et son contenu. L’action en cours mémorise uniquement ce qui est nécessaire pour valider la cible et la consommation. Un simple numéro de slot ne suffit pas lorsqu’un joueur peut remplacer l’objet avant la réponse du serveur.

**Point de vigilance Luau.** Le [serveur](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_server/src/scripts/run.rs#L392-L435) regroupe les commandes d’objets de certains appels qui écrivent des données. La [condition exacte](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_script/src/script.rs) dépend de `writes_data`. Deux commandes ordinaires `items.take` puis `items.give` ne garantissent donc pas un échange indivisible. Prévoir une opération explicite de transaction pour les marchands, la réparation et les transformations. Une récompense impossible à placer doit laisser le paiement intact.

### Tests d’acceptation recommandés

| Scénario | Résultat attendu |
|---|---|
| Ancienne pioche et ancienne pomme chargées sans migration | Valeurs, comportement et affichage conservés |
| Changement de slot pendant une attaque chargée | Aucun coût imputé au nouvel objet |
| Action interdite sur une zone protégée | Aucun changement de cible, aucune usure |
| Deux joueurs visent la même transformation | Une seule transformation et un seul débit |
| Retrait de bottes avec une potion de même effet | Seule la contribution des bottes disparaît |
| Carquois plein, transfert partiel, reconnexion | Quantité totale et données des piles conservées |
| Dernière utilisation, inventaire plein | Politique de restitution définie et vérifiée avant tout débit |
| 10 000 piles immobiles puis retrait du support | Suivre les réveils, le temps du tick et le retour au repos |

## 8. Première livraison proposée

Commencer par `block_actions` et le coût d’usure. Démontrer le même mécanisme sur une houe, une hache et une clé mécanique. Ensuite seulement, ouvrir les coûts aux jauges et ajouter les recharges communes. Le combat et l’équipement pourront alors partager les validations déjà éprouvées.

### Références de mise en œuvre

- [Objets RON](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/items.md), [types Rust](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_content/src/items.rs) et [utilisation côté serveur](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_server/src/item_use.rs)
- [Apparences](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/item-looks.md), [animations](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/animations.md) et [statuts](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/statuses.md)
- [Stockage imbriqué](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/crates/game_server/src/inventory/inside.rs) et [API Luau](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/script-api/README.md)
- [Butin, recettes et machines](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/specs/items-in-the-world.md) et [données de mods](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/specs/mod-data.md)

