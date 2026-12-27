# Mossholm · IA animale et créatures

**Guide de conception et de validation** · 27 décembre 2026 · [Révision 61d1ca4](https://github.com/absolutezeroo/mossholm-engine/commit/61d1ca40f9697aff3a6dfb9b265d9d371ea08148)

**Décision recommandée.** Conserver les dix étapes et le système actuel de décisions par rang et poids. Avant V3, vérifier qu’une biche distingue un danger visible d’un souvenir et qu’elle reprend une activité normale après sa fuite. Ce cas donne une référence pour distinguer, plus tard, une mauvaise décision d’un échec de navigation.

**Lecture du guide.** « Écrit » indique du code présent dans le dépôt. « Prévu » renvoie à la feuille de route. « Proposition » désigne une évolution ou un test à arbitrer. Les objectifs de charge restent à mesurer. Cette revue est statique, sans compilation ni exécution du jeu.

## 1. Les dix étapes et leurs critères de passage

Les critères ci-dessous sont proposés pour décider quand passer à la suite. Ils complètent les cas de la [spécification animale][0].

| Étape | État et dépendances | Critère observable proposé |
|---|---|---|
| V1 · Locomotion | Écrite | Deux clients observent le même animal franchir une marche et s’arrêter devant une falaise |
| V2 · Comportements | Écrite, test en attente | Une biche interrompt son repas, fuit un danger puis revient au calme. `/why` explique les transitions |
| V3 · Navigation | Prévue après V1 | Une destination derrière un mur reste accessible. Une fermeture en chemin déclenche une correction bornée |
| V4 · Monde vivant | Prévue après V2 et V3 | Après un passage de frontière et un arrêt brutal, chaque animal sauvegardé existe une seule fois |
| V5 · Troupeaux | Prévue après V2 | Une alerte atteint les voisins à portée. Un individu isolé continue son activité |
| V6 · Combat | Prévue après C6 des objets | Deux coups mortels simultanés donnent une mort et un seul lot de butin |
| V7 · Élevage | Prévue après V4 et V5 | Le jeune garde ses parents, son âge et sa confiance après reconnexion |
| V8 · Scripts | Prévue après V2 | Un pack ajoute un comportement de marchand sans recalcul Luau à chaque tick |
| V9 · Eau et air | Prévue après V3 | Un oiseau rejoint un perchoir, un poisson contourne une zone sèche |
| V10 · Populations | Prévue après V4 et V7 | Une zone surexploitée se vide puis se repeuple, sans recréer les animaux domestiques |

Pour organiser plusieurs agents, V3 et la conception de V5 peuvent avancer en parallèle après validation de V2. Avant V4, fixer le contrat de sauvegarde. Avant V6, vérifier que les joueurs disposent des moyens de défense du [chantier C6][12].

## 2. Ce que fait déjà le moteur

Le [serveur][2] conserve les créatures par chunk. Leur décision produit un `MoveInput` que la physique commune applique au corps. Le client reconstruit le déplacement entre les messages reçus. Une créature immobile peut encore avoir besoin de réfléchir. Distinguer le nombre de corps déplacés du nombre de décisions prises.

| Champ RON existant | Rôle | Conseil de réglage |
|---|---|---|
| `body`, `tags` | Corps et groupes comme `hunters` ou `prey` | Vérifier les dimensions physiques avant de régler la vitesse |
| `gauges` | Besoins bornés et variations temporelles | Documenter le sens de chaque jauge. Chez le loup, une valeur de faim plus basse renforce la traque |
| `senses` | Vision, ouïe et odorat | Tester chaque canal séparément. Un mur coupe la vue mais peut laisser passer un autre indice |
| `feels` | Effet d’une perception sur une jauge | Distinguer l’impulsion `at_once` et la variation `each_s` |
| `does`, `when`, `while` | Actions possibles et conditions de début et de maintien | Séparer le seuil de départ du seuil d’arrêt pour éviter les oscillations |
| `rank`, `weight`, `by` | Priorité puis tirage pondéré entre candidats du même rang | Réserver les rangs élevés aux interruptions nécessaires |
| `do`, `then`, `again_s` | Étapes et délai de répétition | Vérifier le comportement si la cible disparaît entre deux étapes |

Le [décideur][3] laisse une action de même rang se terminer, sauf si sa condition de maintien échoue. Une priorité supérieure peut l’interrompre. Après un échec, il met l’action au repos au moins deux secondes et limite les essais à trois par décision. Conserver cette borne lors de l’ajout de la recherche de chemin.

### Exemple existant · Fuite de la biche

Extrait de la liste `does` de [doe.ron][6]. Il s’agit d’une entrée de liste à intégrer dans une définition complète.

```ron
(name: "flee", rank: 20, when: gauge(name: "fear", at_least: 50), while: gauge(name: "fear", at_least: 15),
    do: flee(from: cause("fear"), to: 40)),
```

À 50 de peur, la fuite devient possible. Une fois engagée, elle reste admissible jusqu’à ce que la peur tombe sous 15. Le comportement observé dépend aussi de la cible et de la réussite du déplacement. Afficher ces motifs séparément dans le diagnostic.

Le [loup][7] approche sa proie jusqu’à neuf blocs, observe une à trois secondes puis court jusqu’à deux blocs. La séquence V2 permet de tester la poursuite. Les attaques et la mort relèvent de V6.

## 3. Valider V2 maintenant

### Essai reproductible en jeu

Utiliser un monde de test autorisant les commandes et un joueur en survie. Le mode de construction gratuite risque de fausser l’observation de la peur. Préparer une prairie, un mur opaque, une zone dégagée et un repère de distance.

```text
/creature cow 4
/creature doe 3
/creature hen 4
```

1. Observer au calme. Viser une biche et exécuter `/why`. Relever son activité, sa peur, sa faim, les individus connus et les motifs de refus des autres actions.
2. Approcher normalement puis en discrétion depuis le même repère. La discrétion réduit la portée visuelle. Contrôler que l’odorat ou un bruit n’explique pas la réaction.
3. Briser un bloc hors du champ de vision. Contrôler l’orientation de la tête et la réaction. Comparer à une période sans bruit.
4. Sortir de portée de tous les sens et attendre au moins dix secondes. Vérifier la disparition du souvenir. Mesurer séparément la durée de retour au calme, qui dépend de la jauge.
5. Au crépuscule, introduire `/creature wolf 1` puis s’écarter. Vérifier que la biche identifie le prédateur et que le loup peut interrompre sa traque si le joueur revient.
6. Refaire le test près d’une frontière de chunk à deux clients. Noter les écarts entre décision serveur, déplacement affiché et animation.

### Laboratoire sans rendu

```bash
cargo xtask creature-lab cow
cargo xtask creature-lab doe=6 wolf=1 --days 3
cargo xtask creature-lab cow=10 hen=10 --days 7
```

Le [laboratoire][8] simule un terrain plat. Comparer le temps par activité, les jauges extrêmes, la fréquence des actions et celles qui ne se produisent jamais. Une action absente peut simplement manquer de cible ou de terrain compatible. Le [code du laboratoire][9] borne le total à 1 000 créatures. Garder les essais de réplication et de relief dans le jeu.

| Symptôme | Vérification à faire avant de modifier les poids |
|---|---|
| L’animal reste affamé | Le sol possède-t-il le tag attendu et l’action termine-t-elle son gain de jauge ? |
| Il fuit derrière un mur | Examiner le dernier contact, l’odorat, l’ouïe et la mémoire restante |
| Il alterne sans cesse entre deux actions | Comparer les rangs et les seuils de `when` et `while` |
| Il regarde sa cible sans avancer | Distinguer une action d’observation, un obstacle et une destination impossible |
| Le troupeau bouge au même instant | Observer la répartition des prochaines décisions et des délais après échec |

## 4. V3 · Construire une navigation adaptée au voxel

**Existant.** [way.rs][5] inspecte le terrain à quelques pas avec le volume du corps. Cette anticipation locale sait distinguer un passage libre, un saut et un obstacle. Une impasse en U est le cas de référence où elle atteint ses limites.

**Prévu.** Garder la marche directe quand elle suffit. Sinon, lancer A* hors du tick sur un instantané du terrain, avec une recherche limitée à 48 blocs et 4 000 positions examinées. Tenir compte du gabarit, du saut, de la chute acceptée et des dangers. La spécification prévoit une nouvelle tentative après modification de la route ou une seconde sans progrès, puis l’échec après trois reprises.

**Propositions de conception**

- Partager un chemin uniquement si les corps, les capacités et les coûts de terrain sont compatibles. Une destination commune ne suffit pas pour une poule et un cerf.
- Identifier la demande par créature, intention et génération. Ignorer une route terminée après le passage de la traque à la fuite.
- Vérifier les prochains segments à l’exécution. Une porte fermée exige une réaction immédiate. Une modification sans rapport au fond du chunk ne devrait pas annuler toutes les recherches.
- Mesurer séparément attente en file, durée du calcul, nœuds explorés, demandes abandonnées et temps sans progression.

**Parcours de validation.** Construire une impasse en U avec deux sorties de largeurs différentes. Fermer la sortie choisie pendant la marche, puis enlever une dalle. Rejouer avec deux gabarits et avec une destination inaccessible. L’action doit se terminer ou échouer proprement, sans téléportation visible ni recalcul infini.

## 5. V4 · Apparition, mémoire et sauvegarde

**Existant.** Le [module de perception][4] retient jusqu’à huit individus pendant dix secondes et examine au plus seize candidats proches. Cette mémoire courte suffit pour continuer à fuir une menace momentanément cachée. Le code serveur consulté indique que les créatures disparaissent encore au déchargement du chunk.

**Prévu.** Un propriétaire par chunk et une identité durable. La première population d’une colonne dépend de la graine et de sa position. Une marque évite une nouvelle génération après chaque chargement. Les tentatives ultérieures sont prévues autour des joueurs, hors de leur vue et sous des plafonds locaux.

**Proposition.** Séparer les données selon leur durée de vie, dès la première migration.

| Donnée | Durée recommandée | Pourquoi |
|---|---|---|
| Identifiant durable, espèce, position, chunk et version de données | Sauvegarde | Garantit une seule identité après transfert ou redémarrage |
| Jauges, âge, date de calcul, état reproductif | Sauvegarde à introduire par étape | Autorise une reprise bornée sans rejouer les ticks |
| Traits, parenté, lien de confiance | Prévoir une extension versionnée | Un animal domestique ne doit pas changer de caractère à chaque chargement |
| Refuge, dernier lieu de danger, dernier pâturage | Proposition de mémoire spatiale bornée | Conserver seulement les lieux utiles, avec date de péremption et vérification du terrain |
| Cibles visibles, route, résultats de recherche | Mémoire temporaire | Ces références peuvent devenir obsolètes pendant l’absence |

**Test bloquant.** Sauvegarder la biche dans le chunk A, la faire entrer dans B, puis interrompre le serveur avant et après validation de l’écriture. Contrôler qu’il reste exactement un enregistrement cohérent. Retirer ensuite le pack sur une copie de la sauvegarde, puis le restaurer. Le plan prévoit une créature dormante quand sa définition manque.

## 6. V5 à V7 · Troupeaux, combat et élevage

### V5 · Des groupes qui réagissent localement

**Prévu.** Groupes, cris, sons, variations physiques, baisse de vision nocturne et atténuation par les murs. Garder la distinction entre le son du client et le signal de perception serveur. Couper le volume du jeu ne doit pas neutraliser une alerte.

**Proposition.** Chaque alerte transporte une origine, une menace, une date et un identifiant. Un relais déjà entendu ne repart pas dans le troupeau. Tester deux groupes séparés par un relief et mesurer les individus alertés à tort. Ajouter ensuite une cohésion souple, un point de regroupement et une protection des petits. Vérifier la reprise après disparition du meneur.

### V6 · Chasser puis être chassé

**Prévu.** D’abord permettre au joueur de frapper, puis traiter mort et butin, enfin autoriser le prédateur à attaquer. Respecter les zones sûres et la politique de danger du monde. Le plan prévoit cinq secondes de protection à l’arrivée ou au retour à la vie.

**Proposition.** Découper une attaque en préparation visible, contact validé par le serveur et récupération. Recontrôler portée et obstacle au contact. Si la proie traverse une porte qui se ferme, la frappe ne doit pas traverser le mur. Définir une fin de poursuite par perte de piste ou distance au territoire.

**Cas critique.** Deux frappes au même tick et un arrêt juste après la mort. La suppression de l’animal et la création du butin doivent être enregistrées ensemble.

### V7 · Confiance et transmission de traits

**Prévu.** Alimentation, confiance par individu, apprivoisement, naissance, croissance, traite et tonte. Conserver l’identité de la personne qui a nourri ou blessé l’animal.

**Proposition.** Commencer par trois traits mesurables, par exemple taille, prudence et production. Distinguer une apparence agrandie d’un gabarit physique différent. Le second exige de revérifier collision, itinéraire et espace disponible à la croissance. Enregistrer les traits obtenus à la naissance pour éviter tout nouveau tirage au rechargement.

Pour une première génétique, borner chaque valeur dans l’intervalle de l’espèce. Tester les deux parents aux limites puis plusieurs générations. Pour la production, deux joueurs qui tentent de traire simultanément doivent recevoir au total une seule récolte par période.

## 7. V8 · Contrat Luau pour les mods

La [référence publique 0.8.0][13] de cette révision ne publie pas encore de module `creatures`. Les noms ci-dessous proviennent du **plan V8**. Aucun de ces appels ne doit être présenté comme utilisable aujourd’hui.

| Famille prévue | API envisagée | Usage |
|---|---|---|
| Événements | `on_came`, `on_harmed`, `on_died`, `on_used`, `on_deed`, `on_born` | Déclencher une réaction de quête ou de métier |
| Lecture | `near`, `kind`, `position`, `gauge`, `has_status`, `trust`, `data` | Consulter un individu et ses alentours |
| Commandes | `spawn`, `remove`, `do`, `set_gauge`, `give_status`, `harm`, `set_trust`, `set_data`, `name` | Demander une action déclarée et contrôlée par le serveur |

**Point à corriger avant de figer l’API.** `do` est un mot-clé Luau. Préférer un nom accessible naturellement, comme `creatures.request_deed`. Documenter séparément une demande acceptée, une action commencée et une action terminée. Une demande acceptée peut être interrompue par une fuite.

**Cas pilote proposé.** Un marchand accueille le joueur, rejoint son comptoir puis ouvre son interface. Si un danger intervient, il fuit et l’interface se ferme. Aucun échange ne doit aboutir à distance. Le script demande les objectifs, la simulation native décide du mouvement. Valider aussi la disparition du marchand pendant une commande différée.

## 8. V9 et V10 · Déplacements en volume et populations

### Eau et air

Préparer en V3 une interface qui demande au mode de locomotion quelles positions sont praticables. Éviter de supposer qu’une position valide exige toujours un sol. En V9, utiliser des voisins propres à la nage et au vol.

| Animal | Essai | Échec à détecter |
|---|---|---|
| Poisson | Fermer une vanne entre deux bassins et vider le canal | Trajet à travers une cellule devenue sèche |
| Oiseau | Retirer le perchoir pendant l’approche | Oscillation ou traversée de la paroi |
| Animal amphibie, extension | Déplacer le niveau d’eau pendant la sortie | Alternance sans fin entre nage et marche |

### Population régionale

La migration et la recolonisation figurent déjà dans V10. **Proposition.** Tenir un compte par espèce et par région des animaux sauvages matérialisés et des individus représentés statistiquement. Chaque passage entre les deux représentations fait une sortie et une entrée liées. Les animaux nommés ou domestiqués gardent leur identité et restent hors du réservoir anonyme.

Pour contrôler chaque période, vérifier l’égalité suivante sur les effectifs sauvages.

**Effectif final = effectif initial + naissances + arrivées − morts − départs − domestications + retours à l’état sauvage.**

Alterner des chargements rapides entre deux régions voisines sans naissance ni mortalité. Le total global doit rester constant. Ensuite, réduire les ressources ou chasser dans une zone et observer la recolonisation. Le passage d’un joueur à une frontière ne doit jamais recréer à lui seul un troupeau.

## 9. Budgets et scénarios de charge

Le [modèle de configuration serveur][10] expose les valeurs suivantes. Elles ne constituent pas une capacité garantie.

| Paramètre | Valeur de référence | Interprétation |
|---|---:|---|
| `creatures_most` | 2 000 | Plafond du monde, configurable jusqu’à 20 000 |
| `creatures_moved_per_tick` | 1 000 | Budget des déplacements et des décisions. Surveiller le délai entre deux services |
| `creatures_told_radius` | 4 | Rayon d’information du client en chunks |
| `creatures_alive_radius` | 5 | Rayon actif, maintenu au moins un chunk au-delà du rayon d’information |

**Repère de l’[ADR 0096][14].** Scénario de 1 500 créatures dont 600 en déplacement et 100 bots. Le document vise 4 ms au P99 pour la part des créatures dans le tick et un trafic au plus égal au quart de celui des joueurs. Reprendre cette référence avec l’IA activée. Aucun résultat de performance V2 n’est déduit de ces objectifs.

### Scènes supplémentaires proposées

| Scène | Charge à provoquer | Mesure qui tranche |
|---|---|---|
| Prairies | Même population répartie puis concentrée autour d’un joueur | P99 du tick, candidats examinés et âge de la dernière décision |
| Panique | 20 groupes de 50 individus, une alerte au centre | Portée réelle, relais en double et délai de retour au calme |
| Labyrinthe | 1 000 destinations demandées ensemble, moitié partagées | P99 de l’attente, part des chemins réutilisés et échecs |
| Frontière | Deux joueurs séparés par une limite de chunk, 200 passages | Doublons, pertes, corrections client et volume réseau |
| Ferme | 500 animaux au repos puis alimentation simultanée | Réveils, durée du pic et quantité totale consommée |
| Monde lointain | 100 000 individus statistiques après V10 | Coût par région active, cohérence du décompte et temps de réactivation |

Pour chaque scène, figer le commit, le pack, la graine, les rayons et la durée. Faire une chauffe puis trois passages, conserver chaque résultat et comparer la médiane. Mesurer aussi la phase de retour au repos. Une baisse du coût par tick qui laisse des animaux attendre indéfiniment doit être signalée comme une régression.

## 10. Première livraison recommandée

- [ ] **P0 · V2** — Compiler la révision, jouer le scénario biche et loup et archiver trois relevés `/why` avant, pendant et après la fuite.
- [ ] **P0 · V2** — Comparer une prairie calme et une prairie avec prédateur. Contrôler que la faim, le sommeil et la peur restent explicables.
- [ ] **P1 · V3** — Valider l’impasse dynamique avec deux gabarits et l’annulation des recherches périmées.
- [ ] **P1 · V4** — Fixer l’identité et le format de sauvegarde avant de rendre les premières populations persistantes.
- [ ] **P2 · V5 à V10** — Introduire la mémoire spatiale, les personnalités et la génétique par petites expériences mesurables. Conserver les étapes prévues pour les groupes et les populations.

**Décision à différer.** Ne pas ouvrir deux étapes supplémentaires pour l’écologie et la domestication. Elles enrichissent déjà V7 et V10. Réserver un chantier distinct aux montures pilotées, qui posent une question de prédiction réseau spécifique.

## Références techniques

Les liens correspondent à la révision analysée. Les fichiers de plans décrivent aussi des fonctionnalités futures.

[0]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/specs/creatures.md
[1]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/pack-reference/creatures.md
[2]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/crates/game_server/src/creatures.rs
[3]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/crates/game_server/src/creatures/mind.rs
[4]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/crates/game_server/src/creatures/senses.rs
[5]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/crates/game_server/src/creatures/way.rs
[6]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/content/mossholm_survival/creatures/doe.ron
[7]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/content/mossholm_survival/creatures/wolf.ron
[8]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/crates/xtask/src/creature_lab.rs
[9]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/crates/game_server/src/creatures/lab.rs
[10]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/config/server.ron.example
[11]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/OWNER_CHECKS.md
[12]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/specs/item-components.md
[13]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/script-api/README.md
[14]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/adr/0096-a-creature-belongs-to-its-chunk-moves-by-a-player-s-inputs-and-is-told-by-messages.md
[15]: https://github.com/absolutezeroo/mossholm-engine/blob/61d1ca40f9697aff3a6dfb9b265d9d371ea08148/docs/adr/0097-a-creature-picks-among-the-deeds-of-its-file-by-rank-then-by-weight.md

- [docs/specs/creatures.md][0]
- [docs/pack-reference/creatures.md][1]
- [crates/game_server/src/creatures.rs][2]
- [crates/game_server/src/creatures/mind.rs][3]
- [crates/game_server/src/creatures/senses.rs][4]
- [crates/game_server/src/creatures/way.rs][5]
- [content/mossholm_survival/creatures/doe.ron][6]
- [content/mossholm_survival/creatures/wolf.ron][7]
- [crates/xtask/src/creature_lab.rs][8]
- [crates/game_server/src/creatures/lab.rs][9]
- [config/server.ron.example][10]
- [docs/OWNER_CHECKS.md][11]
- [docs/specs/item-components.md][12]
- [docs/script-api/README.md][13]
- [docs/adr/0096-a-creature-belongs-to-its-chunk-moves-by-a-player-s-inputs-and-is-told-by-messages.md][14]
- [docs/adr/0097-a-creature-picks-among-the-deeds-of-its-file-by-rank-then-by-weight.md][15]

