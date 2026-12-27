# Mossholm · Composants des blocs

**Guide de conception pour les packs et le moteur** · 27 décembre 2026 · [Révision 31c57e0](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/blocks.md)

**Décision recommandée.** Conserver les 43 entrées de la liste `components`. Pour les mécanismes complexes, commencer par améliorer la lecture des états et le diagnostic des signaux. Une porte qui s’ouvre mal doit pouvoir expliquer quel signal l’a commandée, quelle règle a changé son état et quelle collision en résulte.

Ce document distingue les capacités **existantes**, les travaux **prévus** dans les spécifications et les **propositions** de conception. Les priorités sont des recommandations. Les propositions ne sont pas acceptées par le chargeur actuel.

## 1. Comment décrire un bloc aujourd’hui

La définition de jeu se trouve dans `blocks/<nom>.ron`. L’apparence vient de `assets/blocks/<nom>.ron`. La couleur `color` sert à la carte. Pour changer le rendu d’un bloc avec le pack de textures, conserver les références visuelles dans les assets.

| Niveau | Champs existants | Rôle |
|---|---|---|
| Définition | `solid`, `opaque`, `breakable`, `placeable`, `item`, `mining` | Règles par défaut de collision, d’occlusion, de pose et de minage |
| Rendu | `render`, `color` | Catégorie de rendu et couleur sur la carte |
| État | `properties`, `permutations` | Valeurs booléennes, entières bornées ou énumérées et variantes conditionnelles |
| Composition | `tags`, `components` | Groupes de blocs et comportements combinés |

Une propriété convient à un état discret comme `open`. Une permutation associe cet état à une forme ou à un comportement. Éviter de multiplier les états pour enregistrer un historique, une liste de joueurs ou un réseau entier.

## 2. Catalogue existant

Chaque identifiant ci-dessous reprend l’orthographe de la [référence générée](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/blocks.md). Certains composants créent des propriétés réservées, d’autres s’appliquent à un état ou dérivent leur résultat des voisins.

| Famille | Composants existants | Utilisation |
|---|---|---|
| Pose | `orientable`, `mount`, `placed` | Orientation, face d’attache, mémoire d’une pose par un joueur |
| Occupation | `half`, `half_cell`, `replaceable` | Moitié haute ou basse, combinaison de demi-cellules, couvert remplaçable |
| Volumes | `shape`, `support`, `requires_support` | Distinguer sélection, collision, support offert et support exigé |
| Connexions | `connects`, `connected`, `corners`, `joins` | Groupes compatibles, géométrie des raccords, angles, jonction d’un portail |
| Formes naturelles | `tapered`, `branching` | Pointe constituée de plusieurs étages, branches d’épaisseurs variables |
| Interaction | `interact`, `swing` | Changement d’état à l’usage, ouverture d’un battant selon le côté |
| Lumière | `light`, `sky_cap`, `dampens` | Émission, plafonnement de la lumière du ciel, atténuation de celle des blocs |
| Structures | `multi_cell`, `collapse`, `falls` | Structure placée d’un seul tenant, effondrement collectif, chute verticale |
| Fluides | `fluid`, `holds_fluid`, `floodable` | Fluide simulé, cohabitation dans une cellule, disparition sous un flux |
| Remplacement | `becomes` | Bloc restant après une disparition selon sa cause |
| Poussée | `pushes`, `push` | Action d’un piston et réaction du bloc poussé |
| Mouvement | `surface`, `climbable`, `drag`, `carries`, `lift` | Glisse et saut, escalade, ralentissement, convoyage, déplacement vertical |
| Évolution | `responds`, `timed`, `spreads` | Réaction à un événement, évolution temporelle, propagation aux voisins |
| Circuits | `signal` | Émission, transport et lecture de puissance, réactions aux changements |
| Dangers | `hurts`, `cushions`, `destroys_items` | Dégâts au contact, réduction des dégâts de chute, destruction des piles au sol |
| Intégration | `script`, `container` | Logique Luau paramétrée, stockage associé à la cellule avec écran |

## 3. Mécanismes à composer dès maintenant

| Besoin | Composition à essayer | Vérification essentielle |
|---|---|---|
| Porte de temple | `multi_cell` + `orientable` + `interact` + `signal` + permutations de `shape` | Ouvrir depuis les deux parties et vérifier la collision des deux cases |
| Compteur d’impulsions | `signal` + entier de 0 à 15 + deux mémoires booléennes | Un signal maintenu ne compte qu’une fois. Une entrée latérale remet le compteur à zéro |
| Lampe commandée | `signal` + booléen + permutation de `light` | La lumière revient à sa valeur initiale à la coupure |
| Cristal ascendant | `lift` + `light` + activation par état | Tester un corps dans la cellule. Un champ à distance demande une autre capacité |
| Convoyeur | `orientable` + `carries` | Vérifier le sens après rotation et la sortie en bord de chunk |
| Plante évolutive | `requires_support` + `timed` + permutations de `shape` | Décharger puis recharger le chunk pendant la croissance |

### Exemple existant · Compteur du pack Survival

La [définition d’origine](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/content/mossholm_survival/blocks/signal_counter.ron) utilise trois propriétés. `held` mémorise l’entrée avant, `cleared` la remise à zéro et `count` la valeur émise à l’arrière. L’extrait complet ci-dessous reprend le RON du dépôt sans ses commentaires.

```ron
(
    mining: (ticks: 10),
    color: (125, 125, 125),
    opaque: false,
    properties: { "cleared": bool, "count": int(0, 15), "held": bool },
    tags: ["mossholm_survival:signals"],
    components: [
        orientable(family: horizontal),
        requires_support(side: below),
        shape(collision: boxes([(0, 0, 0, 16, 2, 16)]), selection: boxes([(0, 0, 0, 16, 2, 16)])),
        signal(
            gives: [(shows: "count", sides: [back], through: [back])],
            reads: [
                (
                    when: { "cleared": false },
                    remembers: "held", sides: [front],
                    rises: [change(property: "count", action: cycle(wraps: true))],
                ),
                (
                    remembers: "cleared", sides: [left, right],
                    rises: [change(property: "count", action: set(value: "0"))],
                ),
            ],
        ),
    ],
)
```

Le compteur atteint déjà la limite d’états indiquée par le pack. Avant d’ajouter une propriété à ce modèle, calculer le produit des valeurs possibles, orientation comprise. Un état déductible des voisins peut parfois être calculé à la lecture.

## 4. Travaux déjà prévus

| Sujet | Périmètre décrit | Conséquence pour la conception |
|---|---|---|
| `drops`, étape L2 | Butin conditionnel selon la cause, l’état et l’outil | Conserver `mining` pour la difficulté de récolte. Laisser les tables décider du résultat |
| `works`, étape L4 | Entrées, sorties, combustible éventuel, durée, état de fonctionnement | Partager un moteur de transformation entre four, scierie et broyeur |
| Événements de cycle de vie | Pose, retrait, déplacement et changements voisins dans le plan des données de mods | Compléter `script` et les événements disponibles au lieu de créer un second moteur de règles |
| Réseaux, étape 3 des données de mods | Connexions, câbles, tuyaux et arbres mécaniques | Distinguer la topologie du transport de ressources et de la puissance logique de `signal` |

Le plan est détaillé dans [objets dans le monde, L2 et L4](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/specs/items-in-the-world.md) et [données de mods](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/specs/mod-data.md).

## 5. Extensions proposées aux composants existants

| Priorité | Point d’extension | Modification concrète | Critère d’acceptation |
|---|---|---|---|
| P0 | `script` et `signal` | Fournir à Luau les propriétés modifiées avant et après l’événement, la position de référence et une révision | Deux bascules rapides restent distinguables même si le script est retardé |
| P0 | `responds` | Ajouter une trace de diagnostic filtrée par position, cause et règle | Expliquer une boucle de réactivation sans journaliser tout le monde |
| P0 | `multi_cell` | Donner aux scripts une adresse canonique de la structure et l’indice de la partie visée | Une interaction en haut de porte déclenche une seule opération sur la structure |
| P1 | `container` | Déclarer par face et groupe de cases les droits d’entrée ou de sortie automatisée | Le dessus accepte le minerai, le côté le combustible et le dessous extrait le produit |
| P1 | `timed` | Exposer la prochaine échéance et la politique de rattrapage dans l’inspecteur | Une absence prolongée conserve le résultat attendu sans rejouer chaque tick |
| P1 | `push` et `pushes` | Expliquer pourquoi une chaîne de poussée échoue et quelle cellule bloque | Un conteneur immobilisé conserve son contenu après une tentative refusée |

## 6. Nouvelles capacités proposées

Ces noms restent provisoires. N’ajouter un composant autonome que si plusieurs packs réutilisent la même règle et si les outils existants ne l’expriment pas simplement.

| Priorité | Identifiant proposé | Fonction et exemple | Frontière à respecter |
|---|---|---|---|
| P1 | `sensor` | Détecter, dans un volume borné, un nombre de corps ou une masse et publier une valeur de 0 à 15 | Réutiliser `responds` pour un simple contact et `signal` pour la sortie |
| P1 | `field` | Attraction ou répulsion radiale, force décroissante et vitesse plafonnée pour le cristal gravitationnel | Garder `lift` pour la poussée verticale locale |
| P1 | `structure_match` | Vérifier qu’une construction assemblée bloc par bloc forme un portail ou un haut-fourneau | Garder `multi_cell` pour le bloc unique posé en plusieurs cellules |
| P2 | `reservoir` | Mémoriser une quantité mesurable de fluide, une capacité et des entrées contrôlées | `holds_fluid` gère la présence physique dans une cellule |
| P2 | `mechanical_drive` | Transmettre vitesse, sens et couple entre machines à travers le futur réseau | Une force de signal ne constitue pas un couple mécanique |
| P2 | `access` | Appliquer une politique commune de droits à une serrure, un coffre ou une machine | Composer les protections de zone et les refus Luau avant de créer une nouvelle règle native |

### Cas pilote proposé · Champ gravitationnel

**Pseudo-RON de conception, non reconnu par le chargeur actuel.** Ce fragment décrit le comportement à valider avant de définir le schéma final.

```ron
field(
    mode: attract,
    radius_blocks: 6,
    strength: 8.0,
    falloff: linear,
    max_speed: 4.0,
    targets: [lying_stacks],
    when: { "powered": true },
)
```

La propriété `powered` serait alimentée par `signal`. Le serveur rechercherait uniquement les cibles des chunks recoupés par le champ. À l’activation, réveiller les piles concernées, puis interrompre le travail quand le champ est éteint. Définir un ordre déterministe pour les champs superposés et plafonner la vitesse après addition des forces. Vérifier qu’un mur arrête toujours les piles.

## 7. Ordre de réalisation et validation

1. **Rendre les mécanismes observables.** Inspecter une porte, afficher la partie visée, ses propriétés, la règle appliquée et la dernière transition de signal.
2. **Tester les changements rapides.** Activer puis désactiver la porte dans deux ticks successifs. Retarder le script et comparer les états transmis. Décharger ensuite la structure en bord de chunk.
3. **Prototyper un seul mécanisme inédit.** Le cristal permet de tester les frontières entre signaux, physique et objets au repos. Mesurer son coût seul puis par groupes.
4. **Valider en charge.** Comparer 1 000 et 10 000 cellules d’eau réellement modifiées, puis autant de récepteurs de signaux et de lampes. Séparer une commutation simultanée d’une commutation étalée. Compter les changements acceptés, ceux encore en attente, le retard maximal, le P99 du tick et le temps de retour au repos. Ces volumes sont des scénarios proposés.

### Références de mise en œuvre

- [Schéma des blocs](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/blocks.md) et [apparences des blocs](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/pack-reference/block-looks.md)
- [Porte en chêne du pack Survival](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/content/mossholm_survival/blocks/oak_door.ron) et [compteur de signaux](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/content/mossholm_survival/blocks/signal_counter.ron)
- [API serveur des scripts](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/script-api/README.md) et [plan de développement](https://github.com/absolutezeroo/mossholm-engine/blob/31c57e0ee5e64d451d8ad8c1aac61629472b42a5/docs/ROADMAP.md)

