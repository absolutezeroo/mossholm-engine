# Mossholm · Audit de conception V5

**21 décembre 2026** · [Révision 933bac0](https://github.com/absolutezeroo/mossholm-engine/tree/933bac03e4b8383b8612121d40897bf4ae9a40d6) · [127 commits depuis la V4](https://github.com/absolutezeroo/mossholm-engine/compare/bd6e3231dc1149820297dfcac5b9c07f7a37810a...933bac03e4b8383b8612121d40897bf4ae9a40d6) · [Cinq derniers commits, 73 chemins](https://github.com/absolutezeroo/mossholm-engine/compare/434ce4bdac0d0cddf381ccff6a74a75c5ac14e3b...933bac03e4b8383b8612121d40897bf4ae9a40d6)

## Mon verdict

Je garderais la séparation entre le moteur et le pack de survie, les règles de blocs compilées et le nouveau format de sommet. **L’avancée la plus importante pour le projet est la séparation moteur et jeu.** Un autre jeu peut commencer à définir son propre contenu et son personnage. Le prochain test de cette promesse est un deuxième pack minimal, avec des noms, des catégories et une silhouette différents.

Les deux défauts que je traiterais en premier concernent ce que voit le joueur. Une galerie ouverte peut être masquée quand deux chemins rejoignent le même chunk. Un profil de personnage venu d’un autre pack peut perdre toutes ses couches visibles. Le premier est reproductible dans un modèle géométrique indépendant. Le second découle de la lecture du chemin complet de résolution, avec un cas limite modélisé. Ils restent à confirmer dans le jeu.

| Ordre | Travail | Critère de réussite |
|---|---|---|
| 1 | Tester les galeries avec plusieurs entrées | Le mur au bout du passage est visible depuis chacune des orientations, et le cas du demi-tour reste bloqué. |
| 2 | Garantir une base visible pour chaque silhouette | Les profils anciens et actuels restent dessinés, même avec des catégories inconnues. |
| 3 | Mesurer à nouveau le vol après correction | Comparer les temps d’image à travail équivalent et vérifier de vrais points de vue souterrains. |
| 4 | Fermer les sujets V4 encore ouverts | Transport à deux couches avec ciel, génération de familles sans écriture partielle, reprise sur fichier et coût des couches vides. |
| 5 | Valider le deuxième pack et les deux silhouettes | Aucune modification du moteur pour charger les données du second jeu. Chaque silhouette instancie le bon modèle et les bonnes couches. |

**Méthode.** Revue ciblée de `voxel/foundation` à `933bac03e4b8383b8612121d40897bf4ae9a40d6`. La comparaison globale renvoie 300 chemins et s’interrompt parmi les ressources. Ce nombre ne représente pas le total du changement. Les sources Rust, les tests, les shaders, le pack, le rapport de performances et les décisions ont été consultés directement à la révision indiquée. Les mesures de vol appartiennent au projet. J’ai exécuté les modèles Python et vérifié que les trois patchs de tests s’appliquent aux fichiers de cette révision. Cargo et rustc sont absents ici. Je n’ai pas exécuté les tests Rust, lancé le client ou mesuré la machine. Aucune exécution GitHub Actions de type poussée ou demande de fusion n’a été renvoyée pour ce SHA lors du contrôle. Aucun fichier du dépôt modifié.

## 1 · Galerie visible écartée par le parcours

### Le problème

Dans `reachable`, le passage à travers un chunk dépend de la face par laquelle on y entre. La file conserve cette face, mais `seen.insert(next)` empêche toute seconde visite de la même position. On peut atteindre un tunnel par son mur plein en premier et ne jamais essayer son entrée ouverte. Le résultat sert ensuite à cacher les entités de terrain.

**Code à relire** · [`crates/game_client/src/terrain/sight.rs · L67–94`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/terrain/sight.rs#L67-L94) · [`crates/game_client/src/terrain/sight.rs · L106–135`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/terrain/sight.rs#L106-L135) · [`crates/game_voxel/src/spatial/raycast.rs · L26–33`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_voxel/src/spatial/raycast.rs#L26-L33) · [`crates/game_voxel/src/chunk/connectivity.rs · L1–17`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_voxel/src/chunk/connectivity.rs#L1-L17)

### Scène minimale

Les coordonnées de ce tableau sont en chunks. Tout ce qui entoure les cinq positions peut être plein.

| Chunk | Contenu | Rôle |
|---|---|---|
| (0,0,0) | Air | Caméra |
| (1,0,0) | Air | Arrive en premier au tunnel par sa face −Z fermée |
| (0,0,1) | Air | Arrive ensuite par la face −X ouverte |
| (1,0,1) | Roche percée uniquement selon X | Les faces −X et +X communiquent |
| (2,0,1) | Roche | Le joueur doit voir la paroi au fond |

Caméra en blocs à **(8,5 / 16,5 / 28,5)**. Viser selon le vecteur (4,0,1). Dans le chunk percé, creuser sur tout X avec Y local de 14 à 18 et Z local de 1 à 12 inclus. Les 1 920 cellules d’air forment une composante qui touche seulement les deux faces X. Le rayon franchit Z=32 lorsque X vaut 22,5. À l’entrée du tunnel, Z vaut 34,375. À la sortie, Z vaut 42,375. Le segment reste entièrement entre les plans Z=33 et Z=45. La paroi finale est réellement dans le champ du rayon.

Le modèle de `verifications.py` reproduit le mécanisme de file avec les six directions dans l’ordre du dépôt. Sur les **24 orientations construites** en changeant les deux axes et leurs signes, la visite par position manque la paroi dans 12 cas. La visite par face d’entrée la retrouve dans les 24. Cette expérience ciblée ne donne aucune fréquence de défaut dans une grotte générée.

### Correction que je recommande

Conserver un ensemble des positions visibles et un masque de six bits par position pour les entrées déjà explorées. Quand une face d’entrée inédite est atteinte, poursuivre depuis elle même si le chunk est déjà visible. Conserver la règle interdisant le retour en sens inverse. Dans le parcours actuel, chaque axe déjà emprunté reste de même signe. L’écart à l’origine suffit donc à déterminer les directions déjà prises pour une position donnée. Si cette règle change, revoir la clé de visite.

Le coût peut augmenter sur les grandes zones à ciel ouvert. Mesurer les positions uniques, les entrées explorées, la taille maximale de la file, le temps du parcours et les entités effectivement masquées. Éviter de payer plusieurs fois le même travail pour les chunks où toutes les faces communiquent si les mesures le justifient. Garder les tests du tube simple et du demi-tour. Ajouter la scène de `galerie.patch`, les rotations puis une ouverture et une fermeture de la galerie sans mouvement de la caméra.

**Conséquence pour les performances.** Le rapport cite 32 chunks visibles sous terre. Tant que la scène ci-dessus n’est pas validée, ce petit nombre à lui seul ne suffit pas à démontrer que l’élimination des surfaces cachées est correcte. Attendre cette validation avant de libérer les maillages jugés invisibles.

## 2 · Personnage et compatibilité des apparences

### Ce qui existe vraiment

Le pack de survie nomme son personnage. Le fichier livré définit une seule silhouette `slim`, un atlas 128 × 64, six catégories, huit couches disponibles au total et sept canaux de teinte. Il y a deux coiffures et deux hauts, un visage, une base, un pantalon et des bottes. Les points d’attache de tête, dos et mains existent. La table `parts` est vide. Les clips pilotés par le déplacement sont repos, marche, course, départ du saut, phase aérienne et réception. Les animations de nage et d’utilisation des outils restent à concevoir pour ce contrôleur.

[`content/mossholm_survival/pack.ron · L1–12`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/content/mossholm_survival/pack.ron#L1-L12) · [`content/mossholm_survival/characters/player.ron · L4–20`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/content/mossholm_survival/characters/player.ron#L4-L20) · [`content/mossholm_survival/characters/player.ron · L89–105`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/content/mossholm_survival/characters/player.ron#L89-L105) · [`crates/game_client/src/character/animation.rs · L66–98`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/animation.rs#L66-L98)

**Le bon choix à garder.** L’apparence voyage par noms. Le serveur résout les choix avec son contenu puis chaque client les adapte à son pack. Les apparences identiques partagent une entrée du tampon de rendu. Le serveur regroupe les changements rapides en conservant la demande la plus récente. Le test à deux clients est un bon point de départ. Le mécanisme actuel utilise les réglages locaux, les profils de compte restent une évolution prévue.

[`crates/game_client/src/net/appearance.rs · L18–43`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/net/appearance.rs#L18-L43) · [`crates/game_server/src/appearance.rs · L44–78`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_server/src/appearance.rs#L44-L78) · [`crates/game_client/src/character/looks.rs · L182–225`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/looks.rs#L182-L225) · [`crates/game_client/src/net/tests/appearance.rs · L40–66`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/net/tests/appearance.rs#L40-L66)

### Cas limite reproductible avec un ancien profil

Le test de limite existant conserve sept catégories étrangères et une coiffure reconnue. Il vérifie que la déclaration tient dans le message. Il faut également observer le personnage après résolution. [`crates/game_client/src/character/looks/tests.rs · L119–146`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/looks/tests.rs#L119-L146)

1. Un profil vient d’un pack utilisant huit catégories dont les noms ont changé. La limite est déjà atteinte avant que le client puisse ajouter les valeurs par défaut. [`crates/game_client/src/character/looks.rs · L117–144`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/looks.rs#L117-L144)
2. Le résolveur laisse volontairement une catégorie absente sans couche. Il ignore les anciennes catégories inconnues. Le résultat peut donc avoir zéro couche. Le contrôle de validité accepte cet ensemble vide. [`crates/game_content/src/skins/resolve.rs · L18–49`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_content/src/skins/resolve.rs#L18-L49) · [`crates/game_content/src/skins/validate.rs · L38–80`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_content/src/skins/validate.rs#L38-L80)
3. Le rendu peut obtenir une ligne valide dont le compteur vaut zéro. La lecture du shader renvoie alors un alpha nul et le fragment est écarté. La voie de secours sur erreur ne s’active pas. [`crates/game_client/src/character/looks.rs · L278–305`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/looks.rs#L278-L305) · [`crates/game_client/src/character/skin.rs · L109–132`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/skin.rs#L109-L132) · [`crates/game_client/src/character/skin.wesl · L56–79`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/skin.wesl#L56-L79) · [`crates/game_client/src/character/skin.wesl · L101–108`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/skin.wesl#L101-L108)

Le modèle indépendant retrouve une liste vide pour huit catégories étrangères. Le test proposé dans `apparence.patch` utilise le personnage livré et les deux résolutions. Il doit être confirmé dans le client, avec une vérification du corps, des ombres et du contour.

**Décision à prendre avant de multiplier les tenues.** Déclarer les couches obligatoires par silhouette dans le pack. Les réserver en premier lors de la résolution, puis appliquer les options connues et compatibles. Conserver le profil original pour qu’un retour au pack précédent restitue les choix. Une tête nue ou une coiffure volontairement retirée doit rester possible. Distinguer une option absente, une option retirée explicitement et un nom inconnu. Ne pas imposer le nom `base` à tous les jeux. Il sert de témoin au test du pack livré.

### Deux silhouettes et des accessoires

Le chargeur actuel lit le modèle et les couches de la silhouette par défaut. La résolution par noms peut reconnaître une deuxième silhouette sans que son modèle soit chargé. Avant de produire une bibliothèque de vêtements, ajouter un essai à deux joueurs avec deux modèles et une seule tenue chacun. Vérifier la scène GLB effectivement instanciée, le jeu de textures, la marche, le changement de tenue à chaud et le retour à l’apparence initiale. [`crates/game_client/src/character/assets.rs · L52–63`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/assets.rs#L52-L63) · [`crates/game_client/src/character/assets.rs · L85–128`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/character/assets.rs#L85-L128)

Pour la direction artistique low poly que tu avais décrite, je ferais un essai sur le menton, l’épaule, la botte et une mèche de cheveux. Le générateur actuel assemble des boîtes et des surcouches agrandies. Quelques faces inclinées sur les contours donneraient une silhouette plus travaillée en gardant les détails en pixels. Tester les deux modèles masculin et féminin avec le même squelette de locomotion et des coupes, visages et tenues propres à chacun. Comparer à la caméra de jeu et en mouvement. [`tools/character_models/blocky.py · L90–109`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/tools/character_models/blocky.py#L90-L109)

Premier accessoire conseillé, un casque qui masque le volume supérieur des cheveux sans effacer la frange. Premier essai d’animation, pioche et pelle sur la même case. Marquer l’instant de contact de chaque clip puis confronter le point de contact visuel à la décision serveur. Garder le résultat de la casse sous l’autorité du serveur.

## 3 · Performances à 32 chunks

**Je garderais le nouveau format.** Un sommet tient dans trois mots de 32 bits. Position au seizième, occlusion, face, attributs de texture, bloc et lumière sont regroupés. Des tests comparent les données aux hypothèses des shaders. [`crates/game_client/src/terrain/vertex.rs · L72–112`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/terrain/vertex.rs#L72-L112) · [`crates/game_client/src/terrain/chunks.rs · L452–490`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/terrain/chunks.rs#L452-L490) · [`crates/game_client/src/terrain/vertex/tests.rs · L8–42`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/terrain/vertex/tests.rs#L8-L42)

Pour un nombre identique de 32,6 millions de sommets, voici le calcul avec les indices u32 du rapport, à raison de six indices pour quatre sommets. Les Mo sont décimaux.

| Données de terrain | Avant | Après | Gain |
|---|---:|---:|---:|
| Sommets | 912,8 Mo | 391,2 Mo | 57,1 % |
| Indices | 195,6 Mo | 195,6 Mo | 0 % |
| Ensemble | 1 108,4 Mo | 586,8 Mo | **47,1 %** |

Le gain théorique est donc de **521,6 Mo** à géométrie identique. Ce calcul exclut les textures, les allocations temporaires, la fragmentation et les autres ressources. Il ne chiffre pas la consommation totale de la carte. Les indices représentent maintenant un tiers de cet ensemble. Je mesurerais la part de maillages compatibles avec des indices 16 bits avant d’envisager une nouvelle compression des sommets. Vérifier également l’impact sur les lots de rendu et les formats d’indices réellement transmis au GPU.

### La fluidité reste à démontrer

Le [rapport du projet](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/reports/Performance%20baseline.md#L49-L62) mesure deux paires de vols alternés. La première termine à 24,1 contre 48,9 millions de sommets. La seconde finit à 32,5 contre 32,6 millions. Même dans la seconde, la charge pendant le trajet peut différer. Le p95 reste à 18,1 ms et le p99 passe de 20,1 à 23,6 ms. Ces quelques essais ne suffisent à établir ni accélération ni régression stable. Le seuil de 16,67 ms correspondant à 60 images par seconde est dépassé au p95.

**Ordre proposé pour les mesures.**

1. Faire passer le cas de la galerie. Capturer ensuite au même endroit une vue depuis la surface, une autre du fond d’une grotte, une sortie de grotte et un survol de la mer. Conserver une référence visuelle avec le masquage désactivé.
2. Alterner cinq fois chaque variante sur la même graine et le même trajet. Distinguer vol à froid et revisite. Relever distance réellement parcourue, temps arrêté dans l’attente des chunks, sommets au cours du temps, files de génération et de maillage, p95/p99 et images au-delà de 33 ms. Isoler les vols interrompus.
3. Profiler le client avec serveur intégré puis séparé. Le parcours de visibilité est déjà conditionné par la caméra, la révision et les entités. Mesurer sa fréquence réelle pendant les arrivées de chunks avant de l’accuser. [`crates/game_client/src/terrain/sight.rs · L106–133`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/terrain/sight.rs#L106-L133)
4. Isoler la génération à froid des arbres, le maillage et l’éclairage dans les essais existants. Le rapport relève de 3,1 à 4,8 ms par premier chunk de colonne en surface et 18,8 ms pour l’arrivée extrême d’un chunk de lampes. Ces coûts ne sont ni sur le même thread ni représentatifs de la même charge. [Mesures du dépôt](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/reports/Performance%20baseline.md#L11-L32).

La profondeur sous le joueur s’adapte désormais au sol connu. L’algorithme utilise des paliers et retarde le rétrécissement pour éviter les oscillations. Tester un trajet mer → falaise → altitude → demi-tour avec une vue lointaine, puis une téléportation vers un terrain encore inconnu. Mesurer séparément le coût des couches supplémentaires et le temps avant apparition du sol. [`crates/game_server/src/streaming/stream.rs · L130–163`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_server/src/streaming/stream.rs#L130-L163) · [`config/server.ron.example · L99–104`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/config/server.ron.example#L99-L104)

Je repousserais la production d’un niveau de détail lointain jusqu’à cette comparaison. En revanche, préparer deux prototypes limités à une seule région permettrait de comparer fidélité des surplombs et des entrées de grottes, coût mémoire et raccord entre niveaux. La capacité à 100 ou 1 000 joueurs reste sans verdict sur cette révision.

## 4 · Suivi des recommandations de la V4

| Sujet | Ce qui a changé | Décision |
|---|---|---|
| Sauvegardes | Contrôle en lecture seule, autorisation liée au contenu absent, sauvegarde vérifiée avant suppression, reprise par lots. Une moitié restante est conservée. [`crates/game_server/src/world/missing_content.rs · L1–16`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_server/src/world/missing_content.rs#L1-L16) · [`crates/game_server/src/world/missing_content/tests.rs · L316–352`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_server/src/world/missing_content/tests.rs#L316-L352) | Conserver. Après suppression autorisée, réinstaller le pack ne recrée pas les blocs effacés. Rappeler la procédure de restauration et tester le manque de place sur une copie. |
| Supports | File de rattrapage, voisins inconnus, plafonds et reprise. Les tests comparent plusieurs budgets et un calcul exhaustif. [`crates/game_server/src/edit/updates/catch_up_tests.rs · L174–213`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_server/src/edit/updates/catch_up_tests.rs#L174-L213) · [`crates/game_server/src/edit/updates/catch_up_tests.rs · L401–446`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_server/src/edit/updates/catch_up_tests.rs#L401-L446) | Acquis dans le code. Compléter avec redémarrage sur fichier et coût du balayage à grande distance. |
| Frontière de deux dalles | Sélection exacte avant tolérance (128 désigne le haut avec l’arrondi inférieur, ce qui corrige le conseil V4) et suppression de la face intérieure couverte entre deux parties opaques. [`crates/game_sim/src/edit/resolve.rs · L349–368`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_sim/src/edit/resolve.rs#L349-L368) · [`crates/game_voxel/src/mesher.rs · L524–572`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_voxel/src/mesher.rs#L524-L572) | Conserver les tests historiques comme références. Éviter de réappliquer les anciens patchs. |
| Interaction | Le portillon utilise l’état attendu et vérifie aussi le volume des voisins. [`crates/game_sim/src/edit/resolve.rs · L251–287`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_sim/src/edit/resolve.rs#L251-L287) | Déjà réalisé. Tester deux joueurs actionnant le même portillon pendant une traversée. |
| Réseau | Le plafond sérialisé atteint maintenant **131 841 octets** avec les 161 octets maximaux du ciel. Le cas de transport utilise 5 000 octets, sans deuxième partie. [`crates/game_protocol/tests/world_to_client.rs · L14–23`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_protocol/tests/world_to_client.rs#L14-L23) · [`crates/game_net/tests/client_server.rs · L303–327`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_net/tests/client_server.rs#L303-L327) | Le patch V4 ne tient pas compte du nouveau champ. Utiliser uniquement le test V5 pour cet essai. Aucune panne de transport établie. |
| Familles | L’écriture peut toujours précéder la validation finale. [`crates/game_content/examples/families.rs · L90–122`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_content/examples/families.rs#L90-L122) | Préparer toutes les sorties, détecter les conflits et valider une copie avant publication. Tester un conflit tardif sans modification des fichiers initiaux. |
| Couche vide | La dernière suppression remet la seconde partie à l’air. L’entrée peut subsister tant que le chunk reste chargé. [`crates/game_sim/src/world.rs · L67–109`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_sim/src/world.rs#L67-L109) | Conserver la mesure A–D de la V4 avant de complexifier ce chemin. |

## 5 · Outils de développement et prochain jalon

**O02, l’inspecteur de blocs, est désormais concret.** La visée, la branche du résolveur, la prédiction et la réponse du serveur sont distinguées. En solo le serveur intégré peut fournir la raison précise. Le serveur distant peut la laisser inconnue. [`crates/game_client/src/debug/inspector.rs · L100–178`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/debug/inspector.rs#L100-L178) · [`crates/game_client/src/debug/inspector.rs · L456–505`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/game_client/src/debug/inspector.rs#L456-L505) · [`docs/ROADMAP.md · L141–144`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/docs/ROADMAP.md#L141-L144)

| Outil | Prochaine extension utile |
|---|---|
| **O01** · Validateur de contenu | Vérifier les couches obligatoires par silhouette et les incompatibilités d’un profil du pack précédent. |
| **O03** · Inspecteur de chunk | Afficher caméra, faces d’entrée déjà traitées, décision de masquage, nombre de sommets et octets d’indices. Permettre de figer un instantané au moment où une galerie disparaît. |
| **O04** · Inspecteur du monde | Partir de la commande existante `cargo xtask world-check` pour présenter l’impact et le coût d’une opération, puis la marche à suivre pour restaurer la copie. [`crates/xtask/src/main.rs · L38–43`](https://github.com/absolutezeroo/mossholm-engine/blob/933bac03e4b8383b8612121d40897bf4ae9a40d6/crates/xtask/src/main.rs#L38-L43) |
| O05 et O06 · Profils simulation et rendu | Mettre en regard chargement, lumière, maillage et temps d’image sur le même trajet. |
| O07 à O09 et E01 à E10 | Leurs fiches historiques sont conservées. Pour le personnage, un aperçu de deux corps avec une tenue et un accessoire serait le premier usage d’E05. |

### Expérience de conception proposée

Créer un pack d’essai indépendant du jeu de survie, avec une seule famille de roche, un portillon, un matériau partageant un tag du pack commun, deux corps et une tenue. Charger chaque monde avec son jeu déclaré. Rejoindre successivement les deux avec le même profil. Sauvegarder une construction sur une frontière de chunks. Modifier le pack sur une copie, relire le diagnostic, puis restaurer l’original. Si le test impose une condition Rust sur un nom de matériau, une catégorie cosmétique particulière ou le nom du jeu, le découplage reste incomplet à cet endroit.

Le dossier agent propose trois tests et un modèle indépendant. Les références aux archives ci-dessous gardent leurs anciennes révisions. Les propositions qui ont déjà été réalisées sont repérées dans le tableau de suivi.

---

# Archive de continuité · V4 et versions précédentes

Le texte qui suit est la V4 intégrale, y compris sa propre archive V3.1. Les priorités de la V5 ci-dessus s’appliquent en premier. Les commandes et patchs archivés correspondent à leur révision d’origine.

# Mossholm · Audit des fondations V4

**19 décembre 2026** · [Dépôt à la révision examinée](https://github.com/absolutezeroo/mossholm-engine/tree/bd6e3231dc1149820297dfcac5b9c07f7a37810a) · Branche `voxel/foundation` · [Comparaison depuis la V3.1](https://github.com/absolutezeroo/mossholm-engine/compare/d59aa75a56c9064001c894bb8d775d78c0b84513...bd6e3231dc1149820297dfcac5b9c07f7a37810a)

**59 commits d’avance, 199 fichiers dans la comparaison, dont 119 en Rust.** Revue ciblée du code des blocs, de la simulation, du client, du réseau, du stockage et des outils. Les nombres décrivent le diff GitHub. Les mesures de performances et la validation visuelle restent à faire.

## Mon avis sur la direction du moteur

Je garderais le système de blocs actuel. Une dalle en pierre et une demi-dalle en bois peuvent partager une cellule, porter une fleur, raccorder un mur et se casser séparément. Ces interactions traversent le registre, la simulation, le réseau et le disque. C’est une bien meilleure preuve de modularité que le simple nombre de composants disponibles.

Le choix le plus intéressant est **de conserver les matériaux et de recalculer la forme selon le voisinage**. Un muret change de silhouette quand on complète la dalle située à côté. Il n’a pas besoin d’être réécrit, de prendre une nouvelle révision ou d’ajouter une ligne dans le journal. Ce choix mérite de devenir une règle explicite du moteur.

La contrepartie est qu’un changement local peut modifier un autre bloc sans écriture sur ce dernier. Et un changement du pack peut rendre une ancienne combinaison illisible alors que ses deux identifiants existent toujours. **Je consacrerais le prochain jalon aux interactions entre systèmes déjà livrés.** Le cas le plus utile est de construire, sauvegarder, changer de pack et restaurer exactement la même construction.

| Priorité | Décision proposée | Condition de clôture |
|---|---|---|
| 1 · Sauvegardes | Détecter les paires devenues incompatibles avant d’ouvrir un monde avec un pack modifié | Un diagnostic cite la cellule et les deux clés. Le pack d’origine rend la construction lisible à l’identique. |
| 2 · Supports | Rattraper les vérifications perdues lors d’un arrêt, d’une limite ou d’une frontière déchargée | À entrées égales, les mêmes blocs subsistent après reprise avec trois budgets différents. |
| 3 · Réseau | Passer un message à deux couches au maximum du format par le transport réel du test d’intégration | Les trois messages arrivent intacts et dans l’ordre. Le test distingue sérialisation, transport et décodage du terrain. |
| 4 · Construction | Choisir la partie réellement visée près du joint et empêcher l’émission des deux faces internes opaques | Même sélection sur les deux machines, aucun triangle au plan intérieur, textures extérieures préservées. |
| 5 · Production | Sécuriser la génération des familles et rapprocher les contrôles locaux de GitHub | Un échec de validation ne modifie aucun fichier. Les sorties dérivées sont vérifiées sur la branche de travail. |

**Périmètre des preuves.** J’ai lu les sources et des tests à la révision `bd6e3231dc1149820297dfcac5b9c07f7a37810a`, exécuté les migrations avec SQLite 3.55.0 en mémoire, vérifié des calculs indépendants en Python et contrôlé l’application de quatre patchs avec Git. Ici, ni Cargo ni rustc ne sont disponibles. Les tests Rust cités ont été lus, ceux fournis restent à compiler. GitHub Actions n’a renvoyé aucune exécution `push` ou `pull_request` pour ce SHA. Des essais locaux ont pu être faits. Aucun changement dans le dépôt, aucune sauvegarde de joueur ouverte.

## 1 · Ce que les changements ont réellement réglé

| Sujet de la V3.1 | État observé et conséquence |
|---|---|
| D01 · Pose | Le résolveur sépare la visée, la position écrite, la partie ajoutée et la cellule complète. Il couvre remplacement, fusion identique et association de matériaux. Conserver ce point d’entrée pour les nouveaux objets. [`crates/game_sim/src/edit/resolve.rs · L62–145`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve.rs#L62-L145) |
| D02 et F02-A · Mutation | Une édition directe est refusée avant mutation si le message du chunk chargé manque. Chaque changement conserve sa révision et les deux parties. Le regroupement de l’encodage mérite une mesure avant de déplacer du travail hors du tick. [`crates/game_server/src/edit.rs · L416–442`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit.rs#L416-L442) · [`crates/game_server/src/edit.rs · L481–500`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit.rs#L481-L500) · [`crates/game_server/src/edit/updates/tests.rs · L298–347`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit/updates/tests.rs#L298-L347) |
| D03 et F03-A · Dépendances | Les conséquences directes sont jugées sur le monde en fin de trame. Les tests couvrent frontière, remplacement, lanterne, fixation murale et fleur sur cellule mixte. Reste la reprise après interruption. [`crates/game_server/src/edit/updates/tests.rs · L417–578`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit/updates/tests.rs#L417-L578) |
| D04 · Formes | Le moteur normalise les demi-blocs, calcule la couverture commune d’une face et choisit les connexions par voisinage. La règle des groupes laisse plusieurs packs coopérer. [`crates/game_voxel/src/cell.rs · L112–159`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/cell.rs#L112-L159) · [`crates/game_voxel/src/cell.rs · L194–205`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/cell.rs#L194-L205) · [`crates/game_voxel/src/registry.rs · L743–786`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/registry.rs#L743-L786) |
| D05 · Familles | Quatre matériaux produisent quatre dalles, trois escaliers, deux murets et une barrière, soit dix membres avec définition et apparence. Les exceptions restent déclaratives. Je conserverais le générateur hors jeu. [`content/mossholm/families/stone_and_wood.ron · L99–117`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/content/mossholm/families/stone_and_wood.ron#L99-L117) |
| D06 · Client | Un changement simple comme un changement mixte passe par la même fonction. En cas de refus, le client contrôle aussi la normalisation avant de rétablir les deux parties. [`crates/game_client/src/net/world_sync.rs · L310–322`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_client/src/net/world_sync.rs#L310-L322) · [`crates/game_client/src/net/world_sync.rs · L531–573`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_client/src/net/world_sync.rs#L531-L573) |
| D09 · Persistance | Le test de restauration combine une paire dans le point de sauvegarde et une autre dans le journal, puis vérifie la suppression de la couche. Les essais d’arrêt brutal comparent aussi les parties. [`crates/game_server/src/world/acquire/tests.rs · L148–221`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/world/acquire/tests.rs#L148-L221) · [`crates/game_persistence/tests/kill.rs · L981–1004`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_persistence/tests/kill.rs#L981-L1004) |
| D11 et D12 · Outillage | Le rapport contrôle notamment la génération du monde et la construction du registre transmis. Son empreinte prend en compte les variantes connectées. O01 a donc une vraie base exploitable. [`crates/game_content/examples/content_report.rs · L109–141`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/examples/content_report.rs#L109-L141) · [`crates/game_content/src/report.rs · L447–479`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/src/report.rs#L447-L479) |

### Le défaut corrigé pendant cette revue

Le premier relevé s’arrêtait à [1317ade](https://github.com/absolutezeroo/mossholm-engine/commit/1317adedecb502c24900943da20e991565c65483). À ce stade, le contrôle du voisin simulait uniquement la moitié ajoutée. Le [commit suivant](https://github.com/absolutezeroo/mossholm-engine/commit/bd6e3231dc1149820297dfcac5b9c07f7a37810a) transmet la cellule finale à la pose et la cellule restante à la casse. J’ai relu les huit fichiers de cette correction. **Aucune réécriture de cette fonction à prévoir pour ce cas.**

Prenons trois murets alignés nord-sud. Le joueur se tient au centre, pieds à 14/16 du bloc. À l’est, une dalle basse en pierre reçoit une moitié haute en chêne. Chaque moitié isolée offre une demi-face au muret. Ensemble elles complètent la face.

| Situation | Masque de connexion | Hauteur au centre | Effet attendu |
|---|---|---|---|
| Avant la pose | 0101 | 14/16 | Pieds en appui |
| Ancienne anticipation avec le chêne seul | 0101 | 14/16 | La simulation laissait passer la pose |
| Cellule complète, code actuel | 0111 | 16/16 | Le poteau empiéterait de 2/16 sur le joueur, donc refus |
| Même pose sans joueur | 0111 | 16/16 | Pose autorisée |

Les dimensions viennent de [`content/mossholm/blocks/stone_wall.ron · L10–16`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/content/mossholm/blocks/stone_wall.ron#L10-L16). Le modèle indépendant contrôle quatre côtés, deux ordres de pose et les deux choix de matériau. Sur ces 16 cas, les huit paires mixtes distinguent l’ancien calcul du calcul complet. Ce modèle ne lance aucune fonction Rust. Le dépôt teste déjà le bras d’une barrière. Le patch `muret.patch` ajoute le retour du poteau sous un joueur de taille normale. Le dernier commit traite aussi les bras trop courts qui ne se touchent pas et le contrôle de cohérence des tables de connexions.

**Sources** · [`crates/game_sim/src/edit/resolve.rs · L134–145`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve.rs#L134-L145) · [`crates/game_sim/src/edit/resolve.rs · L231–258`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve.rs#L231-L258) · [`crates/game_sim/src/edit.rs · L125–158`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit.rs#L125-L158) · [`crates/game_sim/src/edit/resolve/tests.rs · L1439–1496`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve/tests.rs#L1439-L1496) · [`crates/game_content/src/blocks/shapes/tests.rs · L1358–1375`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/src/blocks/shapes/tests.rs#L1358-L1375) · [`crates/game_content/src/snapshot.rs · L430–448`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/src/snapshot.rs#L430-L448)

## 2 · Un matériau absent peut rendre tout un chunk indisponible

**Risque de compatibilité établi par lecture du chemin de restauration.** Le chargement d’un monde dépend du pack utilisé. Je traiterais ce cas avant d’encourager les utilisateurs à changer ou retirer des matériaux. Une modification du pack de base suffit à poser la question, même si les packs externes attendent encore leur chargeur.

1. Sauvegarder une dalle basse A et une dalle haute B dans la même cellule. Supprimer la définition B sans alias dans une copie du pack.
2. Le registre conserve le nom et l’ID de B avec un substitut sans type. Un bloc simple conserve ainsi une identité. [`crates/game_content/src/blocks/ids.rs · L139–165`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/src/blocks/ids.rs#L139-L165) · [`crates/game_voxel/src/registry.rs · L470–478`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/registry.rs#L470-L478)
3. Pour deux parties, la normalisation demande le côté de chaque dalle. Sans type, elle ne peut plus le déduire. Si A et B deviennent le même type après renommage, la forme normale peut aussi devenir un bloc double. [`crates/game_voxel/src/cell.rs · L53–70`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/cell.rs#L53-L70) · [`crates/game_voxel/src/cell.rs · L112–144`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/cell.rs#L112-L144)
4. Si cette paire existe encore après relecture du journal et que le registre du monde est utilisé, la restauration renvoie `InvalidCell`. Le serveur met le chunk en quarantaine. Au point d’apparition, un chunk illisible peut bloquer le démarrage. [`crates/game_server/src/startup.rs · L210–220`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/startup.rs#L210-L220) · [`crates/game_server/src/world/acquire.rs · L81–94`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/world/acquire.rs#L81-L94) · [`crates/game_server/src/world/acquire.rs · L183–201`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/world/acquire.rs#L183-L201) · [`crates/game_server/src/world/acquire.rs · L235–255`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/world/acquire.rs#L235-L255) · [`crates/game_server/src/world/spawn.rs · L69–84`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/world/spawn.rs#L69-L84)

**La protection contre la régénération est bonne.** Le risque est l’indisponibilité des constructions. Je n’ai observé aucun effacement. Le test existant où un bloc de substitution porte encore un autre bloc couvre une situation différente.

### Décision de conception proposée

Commencer O04 par un contrôle de compatibilité sur une copie cohérente du monde, en lecture seule. Réutiliser la construction du registre, le décodage et la relecture du journal du serveur. Séparer la raison « définition absente » de « paire géométriquement invalide ». Retourner coordonnées du chunk et de la cellule, anciennes clés, nouvelles résolutions, action de récupération et compte total. Limiter le nombre d’exemples affichés. Conserver le refus actuel tant que le serveur ignore la géométrie.

| Expérience | Verdict à exiger |
|---|---|
| B seul devenu substitut | ID préservé et retour de B possible |
| A+B encore présente, B retiré | Incompatibilité localisée, aucune écriture de remplacement |
| Même point de sauvegarde, mais B cassé dans le journal | A seule restaurée, aucun faux positif |
| A et B fusionnés par alias | Signaler la conversion potentielle en double, exiger une migration explicite si elle change la construction |
| Pack original rétabli | Deux ID, positions, orientations et révisions identiques |
| Données réellement impossibles | Quarantaine conservée, aucun remplacement par du terrain neuf |

Le patch `sauvegarde.patch` caractérise le comportement actuel avec retrait, bloc simple, paire, suppression dans le journal et retour de la définition. L’assertion `InvalidCell` décrit le point de départ. La remplacer quand le diagnostic spécialisé existe. À plus long terme, n’enregistrer l’orientation historique d’un substitut que si le projet veut rendre ces mondes jouables pendant l’absence du pack. Éviter de déduire une forme arbitraire du texte d’une ancienne clé.

### Ce que j’ai exécuté sur SQLite

J’ai créé les tables d’origine en mémoire avec un ancien point de sauvegarde et une édition, puis appliqué les fichiers du projet. Les contenus binaires sont factices. Ces essais vérifient les contraintes SQL, indépendamment du décodeur des chunks.

| Contrôle | Résultat observé |
|---|---|
| Ancienne ligne après migration | Les deux colonnes facultatives restent nulles, seconde partie du journal à zéro |
| Codec seul, données seules, longueur 0, longueur 65 826, mauvais codec, ID −1 ou 65 536 | Sept refus par les contraintes |
| Longueur 65 825 et ID 65 535 | Acceptés séparément au niveau SQL |
| Retour arrière sans seconde partie | Ancien schéma retrouvé et valeurs initiales préservées |
| Retour arrière avec couche stockée, puis avec journal seul dans une autre base | Les deux tentatives échouent comme prévu, données préservées après annulation de la transaction |

**Migrations** · [`crates/game_persistence/migrations/20261210180000_chunks.up.sql · L10–26`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_persistence/migrations/20261210180000_chunks.up.sql#L10-L26) · [`crates/game_persistence/migrations/20261218120000_mixed_cells.up.sql · L1–14`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_persistence/migrations/20261218120000_mixed_cells.up.sql#L1-L14) · [`crates/game_persistence/migrations/20261218120000_mixed_cells.down.sql · L1–11`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_persistence/migrations/20261218120000_mixed_cells.down.sql#L1-L11)

Avant migration d’un gros monde, chronométrer une copie représentative avec beaucoup de lignes de journal. SQLite peut parcourir les données existantes lors de l’ajout de contraintes. Voir la [documentation SQLite sur ALTER TABLE](https://www.sqlite.org/lang_altertable.html#alter_table_add_column). Les durées sur une base en mémoire contenant deux lignes ne prédisent aucune durée en production.

## 3 · Les supports doivent converger après un redémarrage

Le code reconnaît cette limite. La file réside en mémoire. Un voisin absent, une limite de chunks modifiés, une saturation ou un arrêt peuvent laisser un objet sans appui. La règle qui évite de casser un objet quand le voisin est inconnu est prudente. Le travail manquant consiste à lui donner une nouvelle occasion d’être examiné. [`crates/game_server/src/edit/updates.rs · L15–35`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit/updates.rs#L15-L35)

**Attention au budget de simulation.** Quand la sauvegarde est active, les dépendants directs des modifications sont dédupliqués puis contrôlés avant la boucle de la file. Le budget par défaut de 256 concerne cette boucle. Il ne borne pas le travail total de la trame. Conserver la priorité des conséquences directes et mesurer séparément leurs coûts. [`crates/game_server/src/edit.rs · L524–551`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit.rs#L524-L551) · [`crates/game_server/src/edit.rs · L565–589`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/edit.rs#L565-L589)

**Solution minimale proposée.** À l’acquisition, repérer pendant une passe de décodage les positions dont l’état requiert un support. Pour la première version, un index temporaire par chunk suffit. Réévaluer celles dont le voisin est connu. Lorsqu’une frontière devient complète, traiter ses deux côtés, y compris au démarrage. Si le budget s’épuise, conserver un curseur. Si une insertion est perdue, marquer la zone à reprendre pendant qu’elle reste chargée. Reconstruire cet index au prochain chargement couvre aussi un arrêt sans marqueur écrit. Passer par le chemin normal de casse pour conserver journal, révision et diffusion.

Une reprise limitée aux frontières manquerait une cascade interrompue au milieu d’un chunk. Une vérification répétée de tout le monde à chaque tick annulerait le bénéfice du fonctionnement événementiel. Comparer le temps d’acquisition avec et sans index avant d’en conserver un en permanence.

**Expérience F03-B.** Placer deux colonnes dépendantes, une intérieure et une traversant y=31/32. Retirer leur appui. Sauvegarder la cause, interrompre avant la dernière conséquence puis reprendre. Inverser l’ordre de chargement, remplacer un occupant entre deux contrôles et recommencer avec des budgets 1, 8 et 64. Vérifier l’état final et les révisions par chunk selon les changements réels, la validité du nouvel occupant, zéro casse sur voisin inconnu et zéro visite périodique une fois le monde stable. Comparer les états une fois les files vidées, les ticks intermédiaires peuvent différer.

## 4 · Le réseau doit transporter ce que le format autorise

Le test du protocole sérialise et relit le plus grand message. Le test d’intégration de transport que j’ai trouvé envoie 5 000 octets et aucune seconde couche. C’est une différence de couverture. Je n’ai constaté aucune panne de transport.

| Niveau | Cas correspondant | Ce que cela établit |
|---|---|---|
| Format | 1 + 15 + 5 + 65 829 + 65 830 = **131 680 octets** | Représentation maximale du message sérialisé avant les en-têtes réseau |
| Transport existant | 5 000 octets puis un autre chunk et un déchargement | Ordre et fragmentation sur le transport en mémoire du test |
| Patch proposé | Deux données de 65 825 octets, coordonnées et révision maximales en longueur, puis deux petits messages | Vérifie la reconstruction et l’ordre au plafond théorique, sans décompression |
| Essai suivant | Vrai chunk encodé, seconde couche, modification, déchargement, reconnexion | Comparer les deux couches, les révisions, la durée de blocage des messages suivants et les acquittements |

Dans `reseau.patch`, les octets sont arbitraires. Si le test échoue, relever le point d’arrêt et la limite du banc de test avant de modifier le protocole. S’il réussit, poursuivre avec plusieurs chunks et la pile réseau utilisée en jeu. Le maximum théorique n’est pas une estimation du trafic moyen. [`crates/game_protocol/tests/world_to_client.rs · L12–19`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_protocol/tests/world_to_client.rs#L12-L19) · [`crates/game_protocol/tests/world_to_client.rs · L78–86`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_protocol/tests/world_to_client.rs#L78-L86) · [`crates/game_net/tests/client_server.rs · L303–346`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_net/tests/client_server.rs#L303-L346)

**Numéro de version.** L’ADR 0036 prévoit v15. La constante vaut 14 et le journal incorpore les changements à une v14 annoncée comme non publiée. Si les deux extrémités ont toujours évolué ensemble, corriger la documentation. Si une v14 antérieure circule, donner un numéro distinct au format incompatible et tester le refus de deux binaires de versions différentes. Identifier le dernier format effectivement distribué avant de décider. [`docs/adr/0036-two-part-cells-halves-as-states-a-second-layer-per-chunk.md · L79–84`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/docs/adr/0036-two-part-cells-halves-as-states-a-second-layer-per-chunk.md#L79-L84) · [`crates/game_protocol/src/lib.rs · L45–47`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_protocol/src/lib.rs#L45-L47) · [`crates/game_protocol/PROTOCOL_CHANGELOG.md · L8–17`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_protocol/PROTOCOL_CHANGELOG.md#L8-L17)

## 5 · Ce que le joueur peut percevoir

### La pioche peut prendre la mauvaise moitié près du joint

Sur la face latérale d’une dalle horizontale mixte, le joint se trouve à y=128 sur 256. La tolérance de 4 s’applique aussi aux coordonnées situées sur la face. Les deux parties sont donc admises entre 124 et 132 inclus. La première gagne, ce qui sélectionne encore la partie basse à 129, 130, 131 et 132. Le client et la simulation peuvent être d’accord tout en donnant au joueur l’impression de viser trop haut.

| Coordonnée latérale en hauteur | Choix actuel déduit du code | Choix que je recommande |
|---|---|---|
| 123 à 127 | Bas | Bas |
| 128 exactement | Bas | Bas, règle stable |
| 129 à 132 | Bas | Haut |
| 133 et au-delà, dans la face | Haut | Haut |

Conserver la tolérance sur la profondeur du plan. Sur les deux axes tangents, préférer d’abord une partie contenant exactement le point, puis employer la tolérance si aucune ne convient. Partager le choix entre contour, prédiction et casse serveur. Couvrir les trois axes, les deux sens, les deux matériaux et les extrémités du monde où les arrondis sont plus visibles. Les tests existants passent de 128 à 200 du côté supérieur. [`crates/game_sim/src/edit/resolve.rs · L46–49`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve.rs#L46-L49) · [`crates/game_sim/src/edit/resolve.rs · L192–200`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve.rs#L192-L200) · [`crates/game_sim/src/edit/resolve.rs · L288–306`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve.rs#L288-L306) · [`crates/game_sim/src/edit/resolve/tests.rs · L1099–1116`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/edit/resolve/tests.rs#L1099-L1116) · [`crates/game_client/src/player/aim.rs · L68–82`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_client/src/player/aim.rs#L68-L82)

### Deux générateurs de maillage peuvent partager la même erreur

La décision de conception demande de supprimer la face entre les parties. Les deux chemins de maillage appellent `push_boxes` pour chaque moitié. Cette fonction garde un plan interne pour afficher le dessus d’une dalle seule. Avec deux moitiés opaques complémentaires, ce comportement conserve également les deux faces cachées du joint.

| Cellule isolée, deux matériaux opaques | Faces quadrangulaires | Surface en carrés de 1/16 de côté |
|---|---:|---:|
| Deux boîtes dessinées séparément | 12 | 2 048 |
| Enveloppe externe, matériaux conservés | 10 | 1 536 |
| Différence | 2 | 512 |

Le décompte de surface a été refait sur une grille 16³ pour les trois axes. Les dix faces attendues sont les huit demi-faces latérales et les deux extrémités. Aucun gain de FPS n’est déduit. Le test existant compare aussi les UV, les sommets et l’occlusion ambiante du cube voisin, ce qui reste utile. Il manque une exigence indépendante sur le joint. **Je reclasserais F04-C comme partiellement couvert pour les formes fractionnaires.**

Le patch `joint.patch` ajoute une assertion attendue en échec avant correction. Pour commencer, masquer uniquement les deux faces en contact de deux demi-boîtes opaques qui remplissent la cellule. Garantir qu’une moitié seule garde sa face libre. Pour les formes futures, comparer en test les faces orientées du maillage à une grille d’occupation indépendante par matériau, en contrôlant les doublons. Garder la grille hors du rendu courant. La transparence doit avoir une règle propre.

**Sources** · [`docs/adr/0036-two-part-cells-halves-as-states-a-second-layer-per-chunk.md · L118–126`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/docs/adr/0036-two-part-cells-halves-as-states-a-second-layer-per-chunk.md#L118-L126) · [`crates/game_voxel/src/mesher.rs · L352–393`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/mesher.rs#L352-L393) · [`crates/game_voxel/src/mesher.rs · L506–511`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/mesher.rs#L506-L511) · [`crates/game_voxel/src/mesher/greedy.rs · L78–84`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/mesher/greedy.rs#L78-L84) · [`crates/game_voxel/src/mesher/unit_faces.rs · L28–38`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/mesher/unit_faces.rs#L28-L38) · [`crates/game_content/src/blocks/shapes/tests.rs · L1063–1118`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/src/blocks/shapes/tests.rs#L1063-L1118)

## 6 · Mesurer ce qu’il reste après la destruction

Quand la dernière seconde partie est supprimée, l’entrée de la couche peut rester dans le monde chargé avec de l’air. Le serveur en clone et compacte le stockage avant de décider de ne rien envoyer. Pour le rendu, la présence d’une couche dans les 27 chunks environnants suffit à demander un second échantillonnage. Pour des ID de deux octets, 34³ × 2 représente **78 608 octets de données par échantillon supplémentaire**. Ce chiffre ne décrit ni la mémoire résidente totale ni un coût par joueur.

**Test comparatif F06.** Même monde, même trajectoire de caméra, mêmes modifications et mêmes tâches simultanées. Comparer A sans aucune cellule mixte, B avec une seule paire, C après suppression de la dernière moitié sans décharger le chunk, D après déchargement et rechargement. Comparer C à A et D à A. Relever nombre de couches non vides et présentes, échantillons, temps de compactage, temps de reconstruction p50/p95/p99, mémoire maximale et latence clic-image.

Si C reste sensiblement plus cher que A, maintenir le nombre de secondes parties par chunk et retirer l’entrée au passage à zéro. Tester les deux chemins d’écriture, la restauration, un remplacement mixte vers mixte et un instantané partagé pendant la suppression. Vérifier la validité des anciennes lectures. Si le coût est négligeable, conserver l’implémentation simple. Je ne financerais ni un nouveau format de chunk ni une compression asynchrone sur ce seul calcul.

**Sources** · [`crates/game_sim/src/world.rs · L61–108`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_sim/src/world.rs#L61-L108) · [`crates/game_server/src/world.rs · L255–274`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_server/src/world.rs#L255-L274) · [`crates/game_voxel/src/mesher.rs · L118–128`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_voxel/src/mesher.rs#L118-L128)

## 7 · Outils de développement et contrôle des changements

### Sécuriser le générateur sans changer le format des packs

En mode écriture, le générateur peut déjà avoir modifié des sorties lorsqu’il signale un conflit sur un autre fichier, un ancien membre orphelin ou une erreur de chargement. Les fichiers manuels sont protégés. Le point faible est l’état partiellement mis à jour en cas d’échec. [`crates/game_content/examples/families.rs · L69–122`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/game_content/examples/families.rs#L69-L122)

Calculer tout le plan avant écriture. Si le plan contient un conflit, arrêter avant de toucher aux fichiers. Appliquer ensuite le plan à une copie temporaire et faire charger le résultat par le validateur existant. Une fois la validation passée, publier les sorties avec une stratégie explicite de reprise en cas d’erreur d’E/S. Plusieurs renommages indépendants ne garantissent pas une transaction globale. Tester une première sortie périmée suivie d’un dernier membre en conflit, puis comparer les empreintes avant et après l’échec. Conserver `--check` en lecture seule.

Le contrôle local appelle déjà `families --check`. Le workflow GitHub examiné se déclenche sur les poussées vers `main` et sur les demandes de fusion. Le travail d’architecture n’appelle pas cette vérification directement. Je recommande de couvrir la branche de travail ou de passer systématiquement par une demande de fusion, puis de reprendre le contrôle des familles dans ce travail. Respecter les restrictions du dépôt concernant le workflow. [`crates/xtask/src/main.rs · L463–469`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/crates/xtask/src/main.rs#L463-L469) · [`.github/workflows/ci.yml · L5–9`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/.github/workflows/ci.yml#L5-L9) · [`.github/workflows/ci.yml · L73–89`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/.github/workflows/ci.yml#L73-L89)

### Où en sont les neuf outils de la V3.1

| ID | Outil | État et prochaine utilisation |
|---|---|---|
| O01 | Content Validator | Partiellement disponible via `cargo xtask content-report`. Étendre la comparaison aux textures par face et aux renommages de familles. |
| O02 | Block Inspector | Étude initiale faite, traçage prévu. Montrer la visée, la partie sélectionnée, la cellule finale et la variante du voisin avant/après. Distinguer une prédiction d’une réponse serveur. |
| O03 | Chunk Inspector | À cibler sur couches vides, révisions et causes de reconstruction si l’expérience A–D révèle un surcoût. |
| O04 | World Inspector | Je remonte le contrôle de compatibilité en priorité 1. Le premier livrable peut être un rapport hors jeu sans interface. |
| O05 | Network/Tick Profiler | Séparer coût direct, file différée, compression et attente du canal ordonné. |
| O06 | Render Profiler | Relier clic, travail de maillage et première image visible. |
| O07 | Worldgen Preview | Conserver pour les grottes et structures avec graine fixe et aperçu par coupe. |
| O08 | Replay | Commencer par une construction déterministe réutilisée par les tests de ce rapport. |
| O09 | Mod Profiler | Reporter jusqu’à l’existence du contrat d’exécution des extensions. |

La feuille de route conserve aussi **les dix pistes E01 à E10**. La section D12.4 historique contient le détail. Je commencerais un éventuel éditeur de formes E02 par l’affichage superposé de la sélection, de la collision, de l’appui et de la géométrie visible. Un éditeur de matériaux autonome attendra les limites concrètes des familles. Maintenir les pistes personnage et animation dans leur volet artistique. [`docs/ROADMAP.md · L135–155`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/docs/ROADMAP.md#L135-L155) · [`docs/ROADMAP.md · L163–174`](https://github.com/absolutezeroo/mossholm-engine/blob/bd6e3231dc1149820297dfcac5b9c07f7a37810a/docs/ROADMAP.md#L163-L174)

**Exemple proposé pour O02.** Sur le muret, présenter dans un même historique la moitié ajoutée, la cellule pierre + chêne, la face est devenue complète, le masque passé de 5 à 7 et la collision de 512 unités. En réseau distant, afficher « motif serveur inconnu » si l’acquittement ne contient pas le motif. Le diagnostic peut se construire avec un observateur du résolveur désactivé par défaut. Éviter de refaire les règles dans l’interface.

## 8 · Prochaine expérience de conception

Je construirais **un petit pont à la limite de deux chunks** avec des marches en angle, un sol pierre et chêne, deux murets et une lanterne. Le même décor peut servir de test de simulation, de scène de référence visuelle et de scénario de sauvegarde. Un joueur complète le sol pendant qu’un autre marche sur le mur. On casse ensuite une moitié, on coupe le serveur après l’écriture de la cause et on restaure le monde.

| Étape | Observation qui permet de décider |
|---|---|
| Compléter la dalle occupée par un voisin sensible | Le refus ne change ni révision, ni journal, ni prédiction finale. Sans joueur, la pose réussit. |
| Décharger puis recharger le côté opposé | Muret, marche, sélection et collision convergent quand les voisins sont connus. Examiner aussi une apparition de poteau pendant le chargement, hors du chemin normal de pose. |
| Retirer le support de la lanterne et interrompre | Le chargement ne casse rien par supposition. Après connaissance des voisins, les conséquences se stabilisent. |
| Faire évoluer le pack sur une copie | Identifier précisément les paires incompatibles. Réinstaller les définitions et retrouver la construction. |
| Revoir la scène sur le client | Contrôler le joint des matériaux de près, la silhouette de loin, les UV, le contour de la moitié visée et les pics de temps de trame. |

**Pour la suite des blocs**, une palissade en rondins vérifierait qu’un nouveau matériau et une nouvelle silhouette passent vraiment par les données. Un portillon apporterait un autre problème, celui d’un état commandé par le joueur qui change la collision et les connexions. Avant de le produire, décrire qui décide de l’ouverture, comment refuser une fermeture sur un joueur et comment arbitrer deux actions simultanées. Garder l’ouverture comme état persistant et la connexion latérale comme variante dérivée. Ce serait mon critère pour introduire une règle de transition D04-3. Je garderais la limite à deux parties jusqu’à ce qu’une construction précise impose de la dépasser.

### Sujets conservés et limites

D07, D08, D10 et les campagnes de charge restent ouverts. Cette revue ne valide ni le débit à 100 ou 1 000 joueurs, ni les futurs mods, ni l’intégralité de la génération du monde. Les contrôles visuels de B3 et les tests de bout en bout sur binaire restent à confirmer. Les observations V4 remplacent les anciens statuts sur leur périmètre. Pour les autres sujets, confronter les propositions historiques à la feuille de route du dépôt avant toute intervention.

Le dossier agent contient une version courte limitée à la V4, les chemins comparés, les essais SQL et géométriques, les quatre propositions de tests Rust et les contrôles de continuité. Les patchs visent uniquement les tests. Ils n’ont pas été appliqués au projet.

---

# Archive intégrale de la V3.1

**Lecture historique.** Le texte ci-dessous est repris intégralement pour conserver les décisions, expériences, outils et idées. Les références GitHub qui suivent pointent vers l’ancienne révision. Pour les priorités actuelles, utiliser la V4 ci-dessus.

# Mossholm · Audit de conception des fondations

**V3.1 · 17 décembre 2026** · [D12 · Outils de développement](#d12--outils-de-développement) · [F12 · Vérification et continuité](#f12--vérifier-les-outils-et-conserver-les-décisions)

**Révision documentaire.** Les neuf outils du premier audit sont rétablis dans D12.1. D12.2 précise les modules et les essais proposés. D12.4 distingue dix idées ajoutées après la V3. Les références techniques restent celles du commit ci-dessous. Cette édition ne constitue pas un nouvel audit du dépôt.

**Document de départ**

**Version 3 · 16 décembre 2026**  
[absolutezeroo/mossholm](https://github.com/absolutezeroo/mossholm) · `voxel/foundation` · [d59aa75a56c9064001c894bb8d775d78c0b84513](https://github.com/absolutezeroo/mossholm-engine/commit/d59aa75a56c9064001c894bb8d775d78c0b84513)

## Avis d’architecture

**Conserver le registre compact. Repenser la manière dont un bloc occupe une cellule, s’attache à une face et réagit à son voisinage avant de figer B3.** Le risque principal est de donner à une seule propriété, comme `SOLID`, cinq significations différentes. Une dalle, une fleur et une grille ajourée suffisent à montrer où cette approche cesse de fonctionner.

La première expérience que je financerais est une dalle en deux moitiés. Poser la seconde moitié dans la même cellule oblige à préciser la cible, la collision, le support, le refus si la cellule a changé, la confirmation client et le contenu du monde restauré. L’expérience est petite, mais elle permet d’écarter plusieurs mauvaises directions avant d’écrire une API publique.

La cible du projet reste celle de [`docs/adr/0029-realistic-survival-sandbox-on-large-servers.md · L16–23`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0029-realistic-survival-sandbox-on-large-servers.md#L16-L23). Le monde doit réagir aux actions des joueurs, tenir confortablement 100 joueurs et étudier la possibilité de 1 000. Le coût de la simulation doit suivre l’activité. Les propositions de ce rapport n’autorisent aucun gameplay, aucune migration, aucun changement de protocole et aucune exposition Internet.

### Les choix qui changent par rapport à la V2

| Question | Ma recommandation | Ce qui ferait changer la décision |
|---|---|---|
| Faut-il remplacer le principe d’un ID par état ? | Conserver les ID du monde. Mesurer aussi la place prise par les clés dans le registre transmis. | Un corpus de packs réaliste rencontre une limite malgré la séparation des états dérivés. |
| Le placement doit-il toujours écrire chez le voisin ? | Séparer la cellule visée, la surface d’appui et la cellule écrite. Commencer par une seule écriture. | Si la fusion de formes est exclue du projet, garder le protocole actuel et le test de caractérisation. |
| Faut-il une entité ou un script par bloc ? | Compiler les règles communes. N’allouer des données individuelles que pour les positions qui en ont réellement besoin. | Une règle propre à une position ne peut être reconstruite à partir de l’état, des voisins ou du temps. |
| Faut-il vingt nouveaux composants ? | Commencer par un repère local, des formes distinctes et un contrat d’appui. Déduire les autres besoins d’exemples vérifiables. | Deux usages réels réclament la même primitive indépendante. |
| Faut-il réécrire les sommets du terrain ? | Essayer le format actuel avec conversion fractionnaire et provenance correcte de la cellule. | Échec de précision, d’attribution de texture ou de coût mesuré sur les cibles du jeu. |
| Faut-il sortir la compression du tick immédiatement ? | Découpler la révision du cache. Comparer le regroupement par tick avant de créer des travailleurs supplémentaires. | Le profil attribue encore une part excessive du tick à l’encodage après regroupement. |
| Faut-il diminuer la visibilité de 64 à 32 joueurs ? | Tester d’abord la pertinence en hauteur avec le même nombre de places. | Le gain de charge compense une perte de service explicitement acceptée et mesurée. |
| Le stockage doit-il évoluer ? | Conserver SQLite et l’écriture ordonnée. Clarifier quand un chunk exploré devient durable. | Des essais comparables montrent une saturation persistante du writer malgré des lots bornés. |

### Ordre des décisions

**Maintenant** — Établir la référence F00. Examiner ensemble le contrat de pose D01, l’effet sur le monde D02 et la description de la dalle D04. Caractériser l’erreur d’acquittement F02-A avant d’étendre les mutations. Ce défaut potentiel peut être traité isolément sans attendre une refonte.

**Prochaine livraison de la feuille de route** — Terminer B1-10b avec le seul support inférieur déjà disponible. Vérifier la réconciliation lors du rechargement. Valider ensuite la dalle B3 avec les tests de géométrie et de rendu. La fusion dans la même cellule reste un prototype tant que ses règles de protocole ne sont pas approuvées.

**Ensuite** — Éprouver le modèle avec un bloc orienté, un bloc connecté et deux packs. Progresser selon [`docs/ROADMAP.md · L86–97`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L86-L97). Les essais de charge et de sauvegarde peuvent s’exécuter sur une référence stable séparée. Le runtime Wasm reste en phase 6 et B5 dépend d’I3 ([`docs/ROADMAP.md · L99–116`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L99-L116)). La décision X1 reste indépendante du travail local.

### Comment lire ce document

La première partie contient douze décisions **D00 à D11**. Chaque décision confronte plusieurs approches et donne un moyen de la contredire. La seconde partie conserve et corrige les douze fiches de validation **F00 à F11**. Les deux séries utilisent les mêmes numéros par domaine. Elles complètent les identifiants du dépôt. En cas de divergence, suivre la feuille de route approuvée et soumettre le changement d’ADR au propriétaire.

**Preuves.** « Code » désigne une lecture statique ciblée du commit lié. « Historique » signale les mesures publiées dans le dépôt. « Modèle exécuté » désigne un calcul Python autonome livré dans l’archive. « Proposition » désigne une décision à prendre. Aucun test Rust, rendu Bevy, benchmark réseau ou démarrage du monde n’a été exécuté pendant cette révision. La chaîne Rust est absente de l’environnement utilisé. Aucun fichier du dépôt n’a été modifié.

Les liens techniques sont figés au commit analysé. Les références externes ont été consultées ou reprises de la revue des 15 et 16 décembre 2026. Elles expliquent les mécanismes comparés. Les chiffres de Mossholm proviennent uniquement des sources internes indiquées ou de calculs explicitement décrits.

## Sommaire par domaine

| Choix de conception | Vérifications techniques |
|---|---|
| [D00 — Choisir les garanties que le moteur doit offrir](#d00--choisir-les-garanties-que-le-moteur-doit-offrir) | [F00 — Établir la référence de départ](#f00--établir-la-référence-de-départ) |
| [D01 — Revoir la signification d’un clic avant le protocole B3](#d01--revoir-la-signification-dun-clic-avant-le-protocole-b3) | [F01 — Conserver X1 et préciser la visée serveur](#f01--conserver-x1-et-préciser-la-visée-serveur) |
| [D02 — Donner la propriété de la révision au monde](#d02--donner-la-propriété-de-la-révision-au-monde) | [F02 — Garantir la cohérence avant d’optimiser les chunks](#f02--garantir-la-cohérence-avant-doptimiser-les-chunks) |
| [D03 — Définir le temps d’une réaction avant la file de travail](#d03--définir-le-temps-dune-réaction-avant-la-file-de-travail) | [F03 — Terminer B1-10b avec un cas de support](#f03--terminer-b1-10b-avec-un-cas-de-support) |
| [D04 — Faire des blocs un système de composition cohérent](#d04--faire-des-blocs-un-système-de-composition-cohérent) | [F04 — Prouver la modularité des blocs et les formes B3](#f04--prouver-la-modularité-des-blocs-et-les-formes-b3) |
| [D05 — Permettre à deux packs de composer du contenu sans se remplacer](#d05--permettre-à-deux-packs-de-composer-du-contenu-sans-se-remplacer) | [F05 — Compatibilité interversions et chargement des packs](#f05--compatibilité-interversions-et-chargement-des-packs) |
| [D06 — Vérifier les hypothèses du rendu avant de changer les sommets](#d06--vérifier-les-hypothèses-du-rendu-avant-de-changer-les-sommets) | [F06 — Rendu, lumière et végétation](#f06--rendu-lumière-et-végétation) |
| [D07 — Décider ce que signifie une surface avant de creuser les grottes](#d07--décider-ce-que-signifie-une-surface-avant-de-creuser-les-grottes) | [F07 — Génération, déplacement rapide et terrain lointain](#f07--génération-déplacement-rapide-et-terrain-lointain) |
| [D08 — Mesurer qui doit être visible, puis combien](#d08--mesurer-qui-doit-être-visible-puis-combien) | [F08 — Mesurer la capacité après IM-10](#f08--mesurer-la-capacité-après-im-10) |
| [D09 — Préciser la promesse de conservation du monde](#d09--préciser-la-promesse-de-conservation-du-monde) | [F09 — Restaurer un monde et démontrer la durabilité](#f09--restaurer-un-monde-et-démontrer-la-durabilité) |
| [D10 — Définir ce qu’un mod peut demander au serveur](#d10--définir-ce-quun-mod-peut-demander-au-serveur) | [F10 — Préparer les mods sans déplacer la feuille de route](#f10--préparer-les-mods-sans-déplacer-la-feuille-de-route) |
| [D11 — Rendre les décisions du moteur explicables aux auteurs](#d11--rendre-les-décisions-du-moteur-explicables-aux-auteurs) | [F11 — Budgets, outils et critères de clôture](#f11--budgets-outils-et-critères-de-clôture) |
| [D12 — Outils de développement](#d12--outils-de-développement) | [F12 — Vérifier les outils et conserver les décisions](#f12--vérifier-les-outils-et-conserver-les-décisions) |

## Premier mandat à donner à l’agent

> Lis les instructions locales, ARCHITECTURE, INVARIANTS, ROADMAP, ADR 0021 et 0033. Compare le SHA courant à la référence et signale les parties déjà résolues. Travaille en lecture seule sur le scénario de la dalle. Trace depuis le clic jusqu’à la restauration la cellule visée, la cellule d’appui, la cellule écrite, l’état, les collisions, la révision et les messages. Compare la pose voisine existante et une seconde moitié dans la même cellule. Donne le premier point où chaque option échoue, les tests qui les départagent, le coût de migration et le risque pour les anciens mondes. Examine séparément le chemin exceptionnel de F02-A. Termine par une recommandation argumentée et la plus petite expérience permettant de la réfuter. Ne change aucun contrat ni aucune référence de test automatiquement.

## Expériences de conception exécutées

| Expérience reproductible | Résultat dans le modèle | Portée pour le moteur |
|---|---|---|
| Pas de 1/16 sur 0 à 32 inclus | 513 valeurs exactes en conversion directe vers binary16, 33 via entier non signé de 8 bits | Tester le convertisseur puis le shader. La précision numérique seule est suffisante pour cet échantillon exhaustif. |
| Registre synthétique de 900 types à 64 états, plus l’air | 57 601 ID dans les deux cas. Avec des noms courts, 3 564 018 octets. Avec des noms plus longs, 4 909 518 octets. | Le même nombre d’ID peut tenir ou dépasser 4 Mio. Reproduire sur le vrai encodeur avant un changement de format. |
| Deux empreintes de même aire sur une face | Une couvre l’appui central et l’autre est décalée. 128 carrés visibles sur 256 pour cube contre demi-face. | Une simple quantité de surface ne suffit pas pour décider du support ou du masquage. |
| Six faces, quatre rotations horizontales | 24 allers-retours exacts dans le repère choisi. Quatre combinaisons dirigées sur neuf admettent un flux A vers B pour un même canal. | Vérifier les orientations sur le registre et les UV réels. |
| Retrait puis retour du support | Sur deux ordres d’exécution, un seul conserve le bloc dépendant. | Définir la sémantique du délai avant de choisir une file. |
| Foule répartie sur plusieurs niveaux | Un voisin à deux blocs est classé 65e selon XZ et 1er en tenant compte de Y dans le scénario contrôlé. | Mesurer la correction des interactions sous une foule verticale avant de modifier le rayon. |

Le fichier `experiences/modeles_v3.py` de l’archive contient les hypothèses, les valeurs et les assertions. Les deux registres sont délibérément artificiels. Le classement n’inclut ni historique de visibilité ni latence. Les modèles ne chargent aucune donnée privée de jeu.

## Carte des décisions techniques

```mermaid
flowchart TD
  A["Intention de pose"] --> B["Surface touchée et destination"]
  C["Définition et état compilés"] --> B
  C --> D["Formes et repère local"]
  D --> B
  D --> E["Collision, visée et rendu"]
  B --> F["Mutation autorisée"]
  F --> G["Révision et journal ordonné"]
  F --> H["Notifications ciblées"]
  G --> I["Sauvegarde du monde"]
  G --> J["État initial et changements réseau"]
  H --> K["Réévaluation des appuis"]
  K --> L["Nouvelle mutation si nécessaire"]
  H --> M["Invalidation du rendu"]
  J --> M
```

Ce schéma décrit les responsabilités proposées. La publication d’une mutation doit garantir la disponibilité de son enregistrement et du travail indispensable. Le diagramme ne fixe pas l’ordre des systèmes Bevy. Une conséquence différée repasse par les mêmes contrôles et les mêmes budgets.

## Références de départ

[`docs/ARCHITECTURE.md`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ARCHITECTURE.md) · [`docs/INVARIANTS.md`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/INVARIANTS.md) · [`docs/ROADMAP.md`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md) · [`docs/adr/README.md`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/README.md). L’ADR 0021 est accepté. Les ADR 0029, 0032 et 0033 figurent comme propositions dans l’index. Plusieurs de leurs étapes sont déjà implémentées. Le code et les tests déterminent ce qui est livré.

[`rust-toolchain.toml`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/rust-toolchain.toml) fixe le canal Rust `1.100`. Versions relevées dans [`Cargo.lock`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/Cargo.lock) lors de la revue du même SHA, Bevy et bevy_tasks 0.20.1, Lightyear et lightyear_replication 0.31.0, bevy_replicon 0.45.11, wgpu 30.0.2, RON 0.12.3, zstd 0.14.5, SQLx 0.9.1, libsqlite3-sys 0.40.0, sysinfo 0.39.6 et hdrhistogram 7.6.0. Wasmtime ne figure pas dans le verrou. Les fonctionnalités réellement compilées restent à relever par cible.

---

# Partie I · Décisions de conception

---

## D00 — Choisir les garanties que le moteur doit offrir

**Mon choix** — Garder les frontières de crates et un registre partagé compact. Utiliser un petit corpus commun aux tests de contenu, de simulation, de rendu, de sauvegarde et de réseau. Un moddeur doit pouvoir décrire un nouveau bloc avec les primitives publiées et comprendre pourquoi une définition est rejetée.

La séparation par consommateur est déjà décidée dans [`docs/adr/0021-block-definition-model.md · L35–52`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0021-block-definition-model.md#L35-L52). [`docs/adr/0033-block-states-and-components.md · L34–46`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0033-block-states-and-components.md#L34-L46) prévoit des composants typés, un registre compilé et des scripts serveur. La question ouverte porte sur les garanties vérifiées à chaque frontière. Une définition acceptée en RON peut donner une orientation valide que le rendu ne sait pas encore matérialiser. Un test limité au parseur donnerait une impression de couverture trompeuse.

| Choix de conception | Atout | Coût et limite | Décision |
|---|---|---|---|
| Un type Rust ou une entité Bevy par bloc placé | Logique locale facile à écrire | Les cellules inertes ont un coût et le contenu nécessite du code natif. | Écarter comme représentation générale. |
| Des composants dynamiques relus à chaque requête | Extension immédiate en développement | Le coût de collision et de maillage dépend de la taille des définitions. | Réserver la représentation riche aux outils et à la compilation. |
| Données typées compilées, exceptions individuelles rares | Lectures stables, propriétés partagées vérifiables, sauvegarde compacte | Chaque propriété nouvelle exige un propriétaire et une politique de compatibilité. | Conserver et rendre ces obligations testables. |

### Cinq cas témoins à faire vivre dans le dépôt

| Témoin | Ce qu’il doit prouver | Échec qui remet le choix en question |
|---|---|---|
| T1 · cube orienté | Un même état produit le même devant dans l’apparence, la forme et les connexions. | La texture pivote sans la prise latérale. |
| T2 · dalle | Les règles de pose distinguent le voisin d’une fusion dans la case visée. | Le refus restaure la mauvaise case ou la moitié libre bloque le joueur. |
| T3 · fixation murale | Une empreinte locale s’appuie sur une zone compatible du voisin. | Le bloc reste suspendu après rotation du support. |
| T4 · raccord entre deux packs | Un lien visuel peut exister sans flux logique. Les deux dépendent de règles explicites. | Une texture décorative crée un lien serveur ou une entrée accepte une autre entrée. |
| T5 · plante de frontière | Un état remplaçable, sélectionnable et sans collision peut survivre à une sauvegarde et à un changement de pack. | La disparition d’un pack modifie définitivement le terrain chargé. |

Utiliser les fixtures existantes de [`crates/game_content/src/blocks/components/tests.rs · L390–418`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components/tests.rs#L390-L418), [`crates/game_sim/src/edit.rs · L667–681`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L667-L681) et [`crates/game_content/src/snapshot/tests.rs · L151–168`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/snapshot/tests.rs#L151-L168) avant d’en créer d’autres. Ne livrer aucun de ces cas comme contenu final. Pour chaque changement, remplir une ligne par consommateur, y compris « sans effet » et sa justification.

**Seuil de décision** — Avant de créer une abstraction, exiger un exemple que le système actuel exprime mal et un second qui contredit une solution trop spécialisée. Le cube et la dalle suffisent pour la géométrie. Le câble et la clôture suffisent pour séparer flux et apparence. Un cas isolé peut néanmoins justifier une correction d’intégrité.

**Référence comparative** — [Hytale, stratégie de modding](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status) illustre la volonté de laisser un client commun rejoindre des serveurs personnalisés. Pour Mossholm, INV-17 limite cette idée aux données et ressources admises. L’API de code serveur reste une capacité future.

---

## D01 — Revoir la signification d’un clic avant le protocole B3

**Verdict** — La formule « face touchée → cellule voisine » suffit au cube. Elle devient ambiguë dès qu’un bloc peut être complété dans sa cellule. Définir la sémantique du geste avant d’améliorer la ligne de vue ou de multiplier les variantes de message.

### Ce que fait réellement le code

[`crates/game_client/src/player/aim.rs · L105–139`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/player/aim.rs#L105-L139) transforme déjà un clic sur un bloc remplaçable. Il reconstruit un appui derrière le bloc et mesure le point dans le repère de cet appui. [`crates/game_protocol/src/edit.rs · L50–67`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_protocol/src/edit.rs#L50-L67) considère `against` comme cible de portée et `face.neighbor(against)` comme cellule modifiée. [`crates/game_server/src/edit.rs · L226–249`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L226-L249) utilise ces deux coordonnées avant l’appel à la simulation. [`crates/game_sim/src/edit.rs · L121–140`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L121-L140) réclame un appui solide et teste la cellule entière. À chaque couche, la notion de cible a donc une conséquence différente.

**Contre-exemple concret** — Une plante occupe (0,1,0) au-dessus d’un sol plein (0,0,0). Un clic latéral sur sa face +X reconstruit l’appui en (−1,1,0). Si cette cellule est de l’air, la règle de solidité de `against` peut refuser le remplacement malgré le sol sous la plante. Le test client [`crates/game_client/src/player/aim.rs · L171–204`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/player/aim.rs#L171-L204) couvre le calcul des coordonnées. Il faut traverser aussi la validation de pose. C’est une conséquence des règles présentes, dont le caractère indésirable dépend du geste retenu.

### Les trois coordonnées à distinguer

| Cas témoin | Surface désignée | Condition d’appui | Cellule écrite |
|---|---|---|---|
| Cube au-dessus du sol | Face haute du sol | Surface autorisée du sol | Voisin supérieur |
| Remplacement latéral de T5 | Plante sous le curseur | Selon le bloc entrant, par exemple sol inférieur si nécessaire | Cellule de la plante |
| T2, seconde moitié compatible | Dessus de la dalle basse | Règle de composition avec la dalle présente | Cellule de la dalle |
| T3, fixation murale | Face verticale du mur | Empreinte de l’attache couverte | Voisin de la face |
| Cible devenue pleine entre clic et traitement | Cible initiale | Précondition échouée | Aucune écriture ni report silencieux chez le voisin |

**Options comparées.** Continuer à réécrire `against` préserve le protocole v14 pour les cas existants mais perd la distinction entre la cible vue et l’appui. Ajouter un message par bloc spécial fait croître le protocole avec les packs. Je recommande une fonction partagée qui résout une intention en lecture seule et retourne une destination, des préconditions et un état proposé. Le serveur recalcule et valide. Garder une seule destination pour ce prototype. Si l’intention actuelle ne distingue pas deux gestes, ajouter une variante générique en fin d’énumération après décision INV-06. Le client ne choisit jamais l’ID final.

### Contrat à prouver

- Viser depuis la caméra pour l’interface et valider depuis l’œil autoritaire. Traiter séparément sélection, obstacle et portée. La précision `PlaceAim` quantifie le point sur 256 valeurs par axe. Une subdivision au 1/16 contient 16 codes par axe. Tester les deux codes autour de chaque frontière. Le dernier code 255 représente la tranche haute.
- Décider explicitement du sort de deux demi-formes incompatibles. Ma préférence initiale est de fusionner seulement les deux moitiés complémentaires du même matériau. Refuser les mélanges tant qu’aucun format ne permet de conserver chaque moitié. Le cube résultant doit pouvoir être identifié sans perte de sens selon la règle choisie.
- Vérifier le refus après changement concurrent de cible avec deux clients, puis revenir à la donnée du serveur. Aucun second choix de destination implicite. Éviter qu’un changement éloigné dans le même chunk fasse échouer une pose valide par simple comparaison globale de révision.

**Ce qui me ferait conserver v14** — Le propriétaire limite B3 à des formes non combinables, les remplacements latéraux restent volontairement contraints et les tests prouvent la fidélité du ciblage. Dans ce cas, garder la résolution pure interne et différer l’extension réseau.

**Sources** — [Bedrock, traits de pose](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits?view=minecraft-bedrock-stable) et [filtres de placement](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_placement_filter) montrent comment séparer orientation et faces permises. La séparation cible, appui et destination proposée ici découle des règles propres à Mossholm.

---

## D02 — Donner la propriété de la révision au monde

**Verdict** — Une révision identifie un état logique du chunk. Le cache réseau peut matérialiser cet état pour les clients et pour SQLite. Lui confier en plus l’attribution de la révision rend l’enregistrement d’un changement dépendant d’un encodage réussi.

[`crates/game_server/src/edit.rs · L268–283`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L268-L283) met à jour le contenu compressé puis la révision du message. Le bloc a déjà été écrit par [`crates/game_sim/src/edit.rs · L144–146`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L144-L146). [`crates/game_protocol/src/world.rs · L19–49`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_protocol/src/world.rs#L19-L49) promet l’ordre des changements et des confirmations. [`crates/game_persistence/src/database/chunks.rs · L18–43`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/database/chunks.rs#L18-L43) vérifie la cohérence du dernier changement avec le checkpoint du même lot. [`crates/game_persistence/src/database/chunks.rs · L89–114`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/database/chunks.rs#L89-L114) supprime **toutes les lignes de journal du chunk** lors de son remplacement. Cette dernière contrainte élimine une optimisation séduisante mais dangereuse.

### Options évaluées avec la même trace

Supposons un chunk déjà confirmé à R=10. Deux modifications légales A et B du même tick produisent R=11 et R=12. Le client C détient R=10. Un nouveau client D rejoint pendant le travail. La sauvegarde du tick doit produire un checkpoint.

| Option | Ce que reçoit C | Ce que reçoit D | Risque | Avis |
|---|---|---|---|---|
| Encodage après chaque mutation | 11 puis 12 | Dernier instantané cohérent disponible | Coût répété et dépendance au cache | Témoin indispensable |
| Révision dans le monde, encodage unique à la fin du lot | 11 puis 12 | 12 dès publication, ou état antérieur avec rattrapage garanti | Ordonner les consommateurs avant l’envoi ou le commit | Premier prototype |
| Encodages 11 et 12 asynchrones | 11 puis 12 | La dernière version admissible | Résultats inversés, copies et blocage d’un lot obligatoire | Après mesure uniquement |

**Test qui tranche.** Faire arriver le résultat 11 après la production de 12. Il doit être exclu de la publication courante. Si on le laisse aussi produire un checkpoint tardif dans un lot ultérieur sans nouvelle édition, la vérification du dernier changement du lot ne suffit pas à elle seule à protéger les lignes écrites auparavant. Le modèle actuel repose sur l’ordre de production. Il faut conserver cette garantie en amont ou prouver une nouvelle politique de suppression. Ce scénario concerne une future modification asynchrone.

### Chemin minimal proposé

1. **Résoudre** la modification sans écrire, avec les préconditions de D01. Distinguer action joueur, conséquence mécanique et commande de mod, sans étendre les droits des deux dernières.
2. **Préparer** l’enregistrement logique et la place pour la notification essentielle. Si le chunk doit recevoir sa première base durable, préserver la transaction commune de [`docs/adr/0006-persistence.md · L117–118`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0006-persistence.md#L117-L118). Un test de présence du cache traite une panne préalable et laisse subsister le cas d’erreur tardive.
3. **Appliquer** le changement avec révision et journal en mémoire. La responsabilité peut appartenir à une petite table détenue par le monde serveur, hors de la simulation prédite. Aucun nouvel identifiant durable requis pour le prototype.
4. **Publier** les changements ordonnés et l’instantané admissible. La réponse positive attend l’événement exigé par le protocole pour le client détenteur. Maintenir une distinction explicite entre confirmation de jeu et persistance.
5. **Comparer** nombre d’encodages, coût des copies, latence du nouveau client et temps du tick. Si un seul changement par chunk domine les cas réels, la complexité du regroupement peut dépasser son gain.

**Décision en cas d’erreur** — Avant application, refuser proprement. Après application, garder l’arrêt protecteur, éviter une confirmation contradictoire et définir comment réconcilier la prédiction. Si le protocole ne représente pas ce cas, soumettre le choix entre annulation complète préalable à publication et resynchronisation contrôlée. Un faux refus sur une écriture encore présente serait aussi incohérent.

**Référence** — [Rust, Arc::make_mut](https://doc.rust-lang.org/std/sync/struct.Arc.html#method.make_mut) explique le coût possible des instantanés concurrents. Le critère de correction vient du code de persistance et du contrat réseau du dépôt.

---

## D03 — Définir le temps d’une réaction avant la file de travail

**Verdict** — Les notifications bornées de B1-10b sont pertinentes. Il manque une décision sur ce qui reste vrai quand une réaction attend plusieurs ticks. Un choix de budget ne devrait pas modifier silencieusement le résultat d’un même ensemble de mutations.

### Le contre-exemple

Le support S disparaît. Son bloc dépendant D attend une vérification. S revient avant le traitement de D. Une file qui relit uniquement l’état courant peut laisser D en place. Si elle avait été vidée plus tôt, D aurait été supprimé. Le modèle Python reproduit ces deux ordres. Pour un moteur de construction, le joueur doit pouvoir comprendre lequel est voulu.

| Politique | Résultat et atout | Limite |
|---|---|---|
| Chaque perte de support est irréversible | D disparaît dès la première perte authentifiée, même si S revient. | Garder les transitions et une identité de l’occupant pour ne jamais casser son remplaçant. |
| L’état à la fin du lot fait foi | Retrait et remise au même tick peuvent se neutraliser. | Il faut définir une frontière de lecture stable et conserver les décisions à rejouer. |
| L’état au moment du dépilage fait foi | Coût initial faible, déduplication simple. | La charge du serveur peut décider de la survie d’un bloc. |

**Choix proposé pour B1-10b** — Juger la validité à la fin du lot logique de mutations directes du tick. Pour le premier cas `Below`, réserver le contrôle local de la cellule supérieure à l’admission de la cause. Si, au terme du lot, l’appui manque, retenir la décision pour cet occupant. Une remise à un tick ultérieur ne doit pas annuler rétroactivement une décision déjà prise. Les conséquences plus longues passent dans des vagues ordonnées. Cette distinction entre décision et exécution doit être validée par le propriétaire. Si la sémantique souhaitée est une rupture immédiate, retenir la première option et préserver chaque transition.

### Deux risques à régler dans la conception

**Réutilisation d’une position.** Le bloc A disparaît puis un autre A est replacé avant l’exécution d’un ancien événement. Comparer les seuls `BlockId` laisse croire que l’occupant est le même. Comparer la révision entière du chunk annule aussi des événements légitimes après un changement ailleurs. Première option à étudier, un jeton de génération limité aux positions qui ont du travail en attente, invalidé sur remplacement. Alternative plus simple, interdire les écritures concurrentes sur une position dont la rupture est engagée pendant la courte fenêtre de résolution. Mesurer les refus induits et documenter la reprise.

**Frontière inconnue.** Pour une connexion purement visuelle, le voisin absent peut provisoirement supprimer un bras. Pour une destruction, l’absence d’un chunk ne prouve pas l’absence du support. Réconcilier la frontière à l’acquisition. Un recalcul local restaure la validité actuelle. Il ne reconstitue pas une rupture passée si le support a été remis entre-temps. Pour la politique historique, enregistrer la conséquence obligatoire avec la cause ou terminer l’unité atomique avant son commit. Faire valider toute extension persistante de F09.

**Expérience d’acceptation** — Rejouer la même suite de mutations acceptées avec budgets 1, 8 et 64, deux régions actives, deux frontières et un arrêt juste après la cause. Comparer décisions, occupant visé, révisions et état final après vidage. Séparer différences de délai permises et différences de contenu interdites. Aucun balayage du monde au repos. Une file saturée exige un report explicite ou un refus avant application.

**Références** — [`docs/adr/0029-realistic-survival-sandbox-on-large-servers.md · L46–51`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0029-realistic-survival-sandbox-on-large-servers.md#L46-L51) · [`reports/Grass as plant blocks.md · L73–76`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/reports/Grass%20as%20plant%20blocks.md#L73-L76) · [`docs/adr/0033-block-states-and-components.md · L55–59`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0033-block-states-and-components.md#L55-L59). L’ADR impose un coût lié à l’activité. Le sens d’une rupture différée proposé ici reste une décision de conception.

---

## D04 — Faire des blocs un système de composition cohérent

**Verdict** — Conserver le principe d’un état résolu par ID et les composants typés. Le prochain gain de modularité viendra d’une définition commune des faces, de l’orientation et de l’appui. Ajouter les vingt idées comme vingt variantes indépendantes de l’énumération Rust créerait plusieurs sources de vérité.

### 1 · Ce que l’auteur d’un bloc doit pouvoir décrire

| Besoin du moddeur | Situation au SHA | Extension que je recommande | Lieu de résolution |
|---|---|---|---|
| Orientation et fixation | Trois familles et `half` dans [`crates/game_content/src/blocks/components.rs · L67–106`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components.rs#L67-L106) | Repère local unique, ancrage et décalage explicites | Compilation, puis pose partagée |
| Géométrie, collision, sélection | `SOLID` et cellule complète sur le chemin physique | Références de formes distinctes avec valeurs par défaut communes | Par état, potentiellement dérivées des voisins |
| Appui | `Below` et bloc solide | Surfaces offertes et empreinte exigée sur la face adjacente | Masques compilés, vérification locale |
| Connexions | Comparaison de groupe par type | Connexion visuelle et ports logiques indépendants | Forme dérivée et graphe serveur |
| Matériau, friction, son | Champs et consommateurs prévus dans ADR 0021 | Profils réutilisables, développés en propriétés destinées à chaque consommateur | Compilation du pack |
| Tags | Besoin ouvert pour les plantes | Ensembles nommés, déclarés et vérifiés | Résolution multipack |
| Règles de pose et transitions | Traits à la pose, permutations selon l’état | Séparer choix initial, configurations valides et changements autorisés | Simulation pure ou commande serveur validée |
| Émission et atténuation lumineuses | B4 prévu | Deux propriétés indépendantes et une règle pour la couverture partielle | État partagé selon l’ADR B4 |
| Apparences, textures connectées, variantes | Rotation d’axe, teinte et superposition | Sélecteurs visuels compilés et liaison au repère local | Client |
| Escalade et contact | Sujet physique identifié dans ADR 0021 | Propriété de la surface touchée quand un cas de test le démontre | Simulation partagée |
| Eau et occupation partielle | Eau statique décrite dans ADR 0017 | Étudier une couche séparée seulement pour une coexistence requise | Décision de format dédiée |
| Planification et multiblocs | Contrats futurs ADR 0033 | Services serveur de réveil et de validation d’empreinte | B5 et phase 6 selon la feuille de route |

**Règle de conception.** Le créateur fournit une intention lisible. Le compilateur produit des colonnes spécialisées. Chaque lecteur accède à son information sans parcourir le fichier RON. Une propriété qui influe sur la prédiction doit être déduite des mêmes entrées ou présente dans le registre partagé. Une texture remplaçable localement ne doit jamais modifier une collision.

### 2 · Séparer l’état enregistré de tout ce qu’on peut reconstruire

[`crates/game_voxel/src/registry/state.rs · L94–117`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry/state.rs#L94-L117) produit toutes les clés et [`crates/game_voxel/src/registry/state.rs · L228–237`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry/state.rs#L228-L237) construit les pas d’indexation. [`crates/game_voxel/src/registry/state.rs · L324–334`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry/state.rs#L324-L334) change une propriété par arithmétique. Ce choix rend la lecture simple et rapide. Il impose que le produit des valeurs existe intégralement.

| Information | Représentation recommandée | Exemple |
|---|---|---|
| Choix persistant prévu et visible | Propriété finie de l’état | Orientation de la face avant |
| Fait déductible localement | Calcul ou cache invalidé à proximité | Bras de raccord ou coin d’escalier |
| Présentation sans effet physique | Choix déterministe local | Variation de texture au sol |
| Donnée individuelle non bornée | Donnée rare et versionnée, côté serveur | Compteur technique d’une fixture |
| Fait collectif | Objet de réseau ou index par région | Ensemble des positions connectées |

Un raccord de six côtés donne 64 masques. Avec quatre orientations et une propriété active, le produit naïf monte à 512. Si les côtés sont dérivables, seuls huit états sont nécessaires. Si un joueur peut ultérieurement verrouiller chaque côté manuellement, ces six choix ne sont plus dérivables. Les mettre dans un objet individuel ne suffit pas si la collision ou la prédiction les lit. Il faudra alors une projection partagée compacte et versionnée. Ce cas est un critère de réouverture de la décision, pas une raison d’élargir tous les blocs dès maintenant.

### 3 · Les permutations ne définissent pas les transitions

Dans [`crates/game_content/src/blocks/components.rs · L450–489`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components.rs#L450-L489), une permutation remplace ou ajoute un composant en fonction d’un état existant. Elle ne dit ni qui peut écrire la propriété, ni depuis quel état. Un exemple technique avec `mode = fermé, ouvert, bloqué` permet de distinguer ces questions. Trois valeurs d’une énumération excluent naturellement la combinaison « ouvert et bloqué » que deux booléens auraient créée.

**Ordre de préférence** — employer une énumération pour les variantes mutuellement exclusives. Conserver le produit dense pour des axes indépendants. Si un vrai pack possède beaucoup de combinaisons impossibles entre axes indépendants, comparer une table explicite d’états autorisés au modèle dense. Retirer arbitrairement des entrées casserait les pas d’indexation de `with_value`. Le changement exigerait un nouvel index, un traitement des anciennes clés et une vérification du snapshot.

Je ne proposerais pas encore un langage général de transitions. Expérimenter d’abord une opération validée qui indique le propriétaire de la propriété, l’état de départ attendu et le résultat autorisé. En cas de conflit, un seul auteur gagne selon l’ordre décidé. Une règle de présentation ne peut jamais écrire cette propriété.

**Comparaison** — [Vintage Story, variantes et exclusions](https://wiki.vintagestory.at/index.php/Modding%3AVariants) donne une idée utile pour filtrer les familles de contenu créées par un auteur. Appliquer ce filtrage au moment de produire des définitions de types préserve le registre dense. L’appliquer à l’intérieur des états d’un même type change le contrat.

### 4 · Un repère local pour toute la chaîne

[`crates/game_sim/src/placement.rs · L38–69`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/placement.rs#L38-L69) choisit le comportement en lisant `facing`, `axis` et `half`. Ce choix est volontaire, les noms sont réservés et l’entrée actuelle suffit aux familles livrées. [`crates/game_content/src/appearance.rs · L359–372`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/appearance.rs#L359-L372) tourne les textures d’un bloc à axe. Le commentaire précise que `facing` reste sans rotation visuelle tant que l’apparence n’a pas de face avant. Un nouveau bloc pourrait donc posséder une orientation logique invisible.

**Premier prototype** — utiliser une fixture asymétrique avec une face avant marquée, un point d’appui en dessous et une prise à droite. Fixer la convention locale, par exemple avant −Z, droite +X, haut +Y. Compiler les quatre rotations horizontales. Réemployer la même transformation pour les boîtes, normales, surfaces d’appui, ports et repères des UV. La texture décorative aléatoire reste indépendante. La convention des quarts de tour de visée dans [`crates/game_sim/src/placement.rs · L25–30`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/placement.rs#L25-L30) est antihoraire vue du dessus. Le modèle Python fait tourner les faces locales vers l’est. Pour les comparer, convertir le signe du quart de tour et fixer la face de référence avant de tester.

Une direction verticale ne détermine pas tout le repère. Deux blocs regardant vers le haut peuvent avoir leurs côtés droits différents. Choisir une convention de roulis fixe pour le cas à six faces. Ne créer une propriété de rotation supplémentaire que pour un usage réel. Les 24 orientations d’un cube ne doivent pas être multipliées automatiquement avec toutes les variantes.

**Migration en deux temps.** D’abord, reconstruire une règle typée depuis les propriétés déjà reçues par [`crates/game_content/src/snapshot.rs · L270–308`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/snapshot.rs#L270-L308). Comparer aux sorties de `placement_state` sur les limites d’angle, les six faces et les codes 127/128. Cette optimisation interne peut rester compatible si les résultats sont identiques. Ensuite seulement, si deux définitions aux mêmes propriétés ont des offsets ou ancrages différents, inclure leurs règles compilées dans [`crates/game_content/src/content_hash.rs · L65–90`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/content_hash.rs#L65-L90) et le snapshot, versionner et refuser les versions incompatibles. Tant que les paramètres sont absents des données partagées, laisser le client deviner créerait une divergence.

### 5 · Appui offert, appui requis et collision

Une surface porteuse est un engagement du bloc voisin. Une fixation exige une empreinte sur cette surface. Pour la première version, limiter les offres aux six plans externes de la cellule sur grille 16 × 16. Une dalle basse offre une surface physique à mi-hauteur, mais elle laisse un vide sous un bloc occupant la cellule supérieure. Elle ne doit donc pas, par défaut, porter un bloc qui exige le plan haut entier. Un objet posé à mi-hauteur dans la même cellule relève de la composition locale de D01.

**Choix de données.** Commencer par « aucune », « pleine » et une référence vers une empreinte partagée. Un masque de 256 bits occupe 32 octets par face. Six masques directs par ID sur 65 536 ID représenteraient 12 Mio pour la seule couverture, hors structure. Dédupliquer les formes et leurs masques. Comparer l’empreinte requise à celle offerte dans un repère commun. Deux faces opposées peuvent exiger une inversion d’axe. Tester un motif asymétrique dans les quatre rotations.

| Témoin | Collision | Sélection | Appui offert |
|---|---|---|---|
| Cube plein | Cube | Cube | Six faces pleines si le profil l’autorise |
| Dalle basse | Moitié basse | Moitié basse | Bas plein, côtés partiels, haut externe absent |
| Plaque murale | Vide ou forme mince selon la définition | Forme mince | Aucun par défaut |
| Grille transparente | Forme physique déclarée | Forme déclarée | Offre indépendante de l’opacité |

[Hytale, BlockType](https://docs.hytale.com/assets/item/block/blocks/) documente des conditions requises et des faces offertes. [Luanti, définitions de nœuds](https://api.luanti.org/definition-tables/) distingue les boîtes de collision et de sélection. Pour Mossholm, je limiterais le premier essai aux faces adjacentes et aux formes cuboïdes afin que le coût reste borné. Aucun langage de requête autour du bloc.

### 6 · Physique, sélection et caméra doivent être testées ensemble

[`crates/game_sim/src/physics/collision.rs · L41–50`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/physics/collision.rs#L41-L50) manipule des cubes. [`crates/game_client/src/terrain/chunks.rs · L317–329`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/chunks.rs#L317-L329) distingue mouvement et ciblage. [`crates/game_client/src/player/camera.rs · L214–224`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/player/camera.rs#L214-L224) demande si une cellule est solide. Même lorsqu’un joueur passe au-dessus d’une dalle, la caméra pourrait continuer à se rétracter comme devant un cube. La correction doit donc concerner le contrôleur, le test de pose, la visée, la caméra et les requêtes de chevauchement.

Garder le parcours de cellules du rayon comme recherche de candidats. À l’intérieur d’une cellule, intersecter la forme de sélection puis continuer si le rayon passe dans une partie vide. Pour la caméra, appliquer une politique d’obstacle adaptée à sa fonction. Pour la physique, balayer le volume du joueur contre les boîtes de collision en virgule fixe. Préserver le gel lors d’une lecture de cellule inconnue, les limites du monde et l’ordre des axes de [`crates/game_sim/src/physics/collision.rs · L41–47`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/physics/collision.rs#L41-L47) et [`crates/game_sim/src/physics/collision.rs · L79–97`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/physics/collision.rs#L79-L97). La marge de sécurité d’une caméra peut rester plus généreuse que celle du curseur.

L’ADR [`docs/adr/0008-in-house-kinematic-controller.md · L50–52`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0008-in-house-kinematic-controller.md#L50-L52) diffère la montée automatique. Tester d’abord une dalle correcte sans assistance. Comparer ensuite, dans un prototype séparé, un franchissement limité avec contrôle de la place au-dessus, de la réception et de l’appui final. Conserver les tests de plafond bas, bord négatif, passage sous une dalle et prédiction rejouée. Une collision correcte ne garantit pas que des escaliers seront agréables à parcourir.

### 7 · Une connexion visuelle ne décide pas du flux

[`crates/game_voxel/src/registry.rs · L508–513`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry.rs#L508-L513) répond à la question « même groupe ? ». Cette relation symétrique suffit pour une clôture. Un mod technique doit parfois savoir si A peut envoyer à B, si B peut renvoyer à A et si le lien doit être visible. Une table de ports directionnels est justifiée seulement à ce niveau.

Exemple de **schéma conceptuel**, volontairement distinct du RON accepté aujourd’hui.

```text
bloc = atelier:raccord_test
repère = avant nord, droite est, haut vertical
profil_visuel = atelier:gaine
port gauche = canal atelier:signal, entrée
port droit = canal atelier:signal, sortie
port arrière = canal atelier:diagnostic, bidirectionnel
```

| Sortie de A vers B sur un même canal | B entrée | B sortie | B bidirectionnel |
|---|---|---|---|
| A entrée | Non | Non | Non |
| A sortie | Oui | Non | Oui |
| A bidirectionnel | Oui | Non | Oui |

Comparer les faces en vis-à-vis après rotation, puis le canal, puis le sens. Deux entrées peuvent partager un habillage sans qu’un transfert soit possible. La disparition d’un voisin invalide les formes concernées et la topologie logique indépendamment. Les graphes persistants et le calcul des flux restent différés, voir D10.

[Factorio, PipeConnectionDefinition](https://lua-api.factorio.com/latest/types/PipeConnectionDefinition.html) sépare sens et catégorie de connexion. Cette idée permet de modéliser plusieurs interfaces sans intégrer l’électricité ou des machines dans le moteur. Conserver `connects(group)` comme chemin simple. Le remplacer dès B3 par un graphe général rendrait la clôture inutilement coûteuse.

### 8 · Critère de réussite du système

Un auteur externe doit pouvoir définir T1 à T5 au moyen des primitives approuvées, sans condition Rust portant le nom d’un bloc particulier. Le test doit démontrer quelle information est persistée, dérivée, transmise ou privée. L’auteur peut modifier la texture sans changer la simulation. Une modification de collision doit au contraire invalider la compatibilité des données partagées. Si l’un des témoins exige une exception codée en dur dans un consommateur, corriger la définition commune avant d’ajouter un autre composant.

---

## D05 — Permettre à deux packs de composer du contenu sans se remplacer

**Verdict** — Ajouter d’abord des profils réutilisables et des ensembles de blocs nommés. Éviter un héritage général à plusieurs niveaux. Conserver une définition finale explicite par nom, la règle de remplacement complet et l’historique des ID.

### Épreuve des trente essences

Avec trente essences et quatre formes, un auteur peut devoir maintenir 120 définitions. Trois façons de résoudre le problème méritent la même épreuve. Changer la géométrie commune des escaliers, modifier une seule essence puis retirer un pack. Mesurer les fichiers touchés, les différences de contenu compilé et la facilité de retrouver l’origine d’une valeur.

| Option | Avantage | Coût et limite | Choix |
|---|---|---|---|
| Copier les définitions | Chaque fichier est autonome. | Une correction globale demande de nombreuses éditions. | Témoin simple |
| Héritage arbitraire | Peu de répétitions visibles. | Provenance, ordre, cycles et conflits de listes complexes. | Écarter au premier lot |
| Profils nommés et génération bornée | Un profil de forme et un profil de matière sont combinés avant compilation. | Il faut détecter les collisions et rendre visible le résultat. | Prototype recommandé |

**Premier essai sans changement de format.** Un outil hors moteur produit trois essences × deux formes dans un dossier de test. Chaque fichier final conserve son identité explicite selon [`docs/adr/0011-packs-and-manifest.md · L50–52`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0011-packs-and-manifest.md#L50-L52). Comparer les tables compilées à six fichiers écrits manuellement. Passer à un champ de profil dans le format de pack uniquement si la génération hors ligne freine les auteurs. Si deux profils écrivent la même propriété, exiger un choix explicite plutôt qu’appliquer une priorité implicite. Les règles de remplacement **entre packs** déjà fixées en [`docs/adr/0011-packs-and-manifest.md · L38–43`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0011-packs-and-manifest.md#L38-L43) demeurent distinctes.

Un matériau n’est pas obligatoirement une texture. Le profil de matière peut alimenter le son, la friction ou des caractéristiques visuelles. Seuls les résultats nécessaires à la simulation entrent dans le registre partagé. Une révision de texture ne doit jamais changer l’adhérence.

### Classification entre packs

Une plante veut accepter les blocs regroupés sous `terrain:sol_meuble`, y compris ceux d’un autre pack. Essayer une déclaration centralisée du nom et des contributions explicites des packs qui en dépendent. Refuser les ensembles inconnus quand ils conditionnent une règle obligatoire. Compiler le résultat après les remplacements et la résolution des alias. Une définition optionnelle absente peut produire un diagnostic. Pour l’essai, interdire les ensembles récursifs.

Les tags décrivent une appartenance. Ils ne donnent pas automatiquement une collision, un rôle de port ou une autorisation d’écriture. Comparer la liste de trois supports explicites au tag commun avec deux packs indépendants. Si un groupe ne sert qu’à une définition et ne traverse aucun pack, conserver la liste simple.

**Sources** — [Hytale, ensembles de blocs](https://docs.hytale.com/assets/item/block/sets/) distingue inclusion et exclusion. [Factorio, cycle de chargement](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html) montre l’importance de l’ordre et de la provenance. [Vintage Story, variantes](https://wiki.vintagestory.at/index.php/Modding%3AVariants) illustre la génération de familles. Ces exemples justifient un prototype limité avec une sortie inspectable.

### Une contrainte de taille que le compteur d’ID ne voit pas

[`crates/game_content/src/content_hash.rs · L58–106`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/content_hash.rs#L58-L106) encode les noms complets, les définitions de types et la correspondance de chaque ID. [`crates/game_content/src/snapshot.rs · L174–193`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/snapshot.rs#L174-L193) contrôle la taille **avant** compression. Le plafond de 4 Mio autorise 4 194 304 octets. L’expérience synthétique V3 utilise 900 types plus l’air, avec les axes actif, orientation horizontale, moitié et niveau. Le modèle additionne les longueurs LEB128, les chaînes et les colonnes fixes du format v2. Il ne valide ni le chargement des packs ni la sérialisation Rust.

| Préfixe avant quatre chiffres | ID consommés | Clé maximale | Préimage calculée | Marge |
|---|---:|---:|---:|---:|
| `m:b` | 57 601 | 54 octets | 3 564 018 octets | +630 286 octets |
| `atelier:module_industriel_` | 57 601 | 77 octets | 4 909 518 octets | −715 214 octets |

Les deux corpus restent sous les 96 octets par clé et les 65 536 ID. Ils dépassent déjà le point de réexamen des 32 768 ID. Le nombre d’ID ne prédit donc pas à lui seul l’admissibilité du registre. Leur volume artificiel sert à séparer les contraintes, sans prétendre qu’un pack courant les atteint.

**Décision en trois paliers.** Ajouter à l’outil de validation le nombre d’ID actifs et historiques, la longueur maximale, `encode_preimage(...).len()` et la contribution par famille. Faire ensuite un essai à partir de vrais packs. Si le plafond de préimage bloque avant les ID, comparer une version de sérialisation qui reconstruit les clés standard depuis type et index, avec exceptions explicites pour les noms historiques. Exiger une restitution octet pour octet des identités et une version nouvelle du format partagé. Si les ID eux-mêmes s’épuisent, ouvrir une décision de stockage distincte. Un dictionnaire de chaînes ne résout pas l’épuisement des ID.

### Contrat de distribution

A6 prévoit d’intégrer les ressources du jeu au binaire ([`docs/ROADMAP.md · L91`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L91)). C5 prévoit les ressources externes ([`docs/adr/0012-content-synchronisation.md · L43–44`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0012-content-synchronisation.md#L43-L44)). Le client doit distinguer contenu de base disponible localement, ressources externes autorisées et données serveur privées. Affecter à chaque ressource une origine et une politique de distribution. Si une ressource de base obligatoire manque, détecter l’incompatibilité avant `Ready`. Aucune redistribution automatique des fichiers intégrés. L’intégration dans un binaire ne garantit pas l’impossibilité d’extraire les fichiers.

**Test de compatibilité** — Créer un ancien monde, enlever puis réinstaller un pack de fixation. [`crates/game_content/src/blocks/ids.rs · L136–171`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/ids.rs#L136-L171) peut conserver des identités absentes. Une identité conservée ne garantit pas la conservation de la géométrie. Pour un support inconnu, geler les conséquences destructrices ou empêcher l’ouverture normale du monde tant que le rôle indispensable manque. Interdire qu’un simple retrait de pack déclenche la suppression en cascade des constructions voisines. Un mode d’inspection en lecture seule est une alternative utile.

---

## D06 — Vérifier les hypothèses du rendu avant de changer les sommets

**Verdict** — Pour les premiers cuboïdes B3, tenter de conserver les 24 octets par sommet du terrain. Le chemin actuel ne sait pas transporter toutes les fractions. Deux obstacles sont identifiables, la conversion CPU et le calcul du bloc d’origine dans le shader.

### Précision et provenance

[`crates/game_voxel/src/mesher.rs · L127–145`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/mesher.rs#L127-L145) garde des positions et UV en `f32`. [`crates/game_client/src/terrain/chunks.rs · L340–369`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/chunks.rs#L340-L369) décrit des positions et UV GPU en demi-précision. [`crates/game_client/src/terrain/chunks.rs · L381–395`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/chunks.rs#L381-L395) et [`crates/game_client/src/terrain/chunks.rs · L435–448`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/chunks.rs#L435-L448) passent pourtant par `value as u8` et vérifient en mode debug que la valeur était entière. Donner directement 0,5 à cet auxiliaire peut faire échouer l’assertion de développement. Sans cette assertion, la conversion entière vaut 0. Le chemin est cohérent pour les coins entiers actuels.

Le modèle V3 énumère 513 positions `i/16` entre 0 et 32. Seules 33 survivent au passage entier, avec une erreur maximale de 15/16. Toutes survivent à la conversion directe en binary16. [La référence Rust](https://doc.rust-lang.org/reference/expressions/operator-expr.html) précise la troncature vers zéro et [la documentation de struct](https://docs.python.org/3/library/struct.html) précise la représentation binary16 du code `e`. Il s’agit d’un test de nombres. Le chemin Bevy, les UV, le pilote et le coût n’ont pas été testés.

**Le deuxième obstacle resterait présent.** [`crates/game_client/src/terrain/terrain.wesl · L89–105`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/terrain.wesl#L89-L105) déduit la cellule à partir du plan de la face et de la fraction des UV. Pour une normale +Y et une cellule d’origine Y=0, le calcul sur l’axe vertical est `round(y − 1)`. Une face intérieure à Y=0,25 donne −1, alors que le bloc appartient à 0. [`crates/game_client/src/terrain/terrain.wesl · L132–137`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/terrain.wesl#L132-L137) s’en sert pour la rotation visuelle aléatoire. Le problème peut donc être invisible sur un matériau uniforme. Ce calcul est un contre-exemple pour un futur cuboïde. Il ne démontre aucun défaut sur les cubes actuellement livrés.

| Variante | Pourquoi l’essayer | Critère d’abandon |
|---|---|---|
| Conversion fractionnaire des positions et UV, rotation résolue par face pour les formes non fusionnées | Conserve le format GPU, les formes spéciales savent de quelle cellule elles proviennent au maillage. | Impossible d’exprimer correctement l’orientation, la variante ou les attributs requis. |
| Attribut additionnel de cellule ou décalage sur les surfaces spéciales | Règle explicite pour les plans intérieurs et les modèles complexes. | Surcoût de bande passante ou fragmentation des lots trop important face au gain. |
| Nouveau format général pour tous les sommets | Permet de planifier aussi B4, modèles et matériaux. | Pénalise les cubes dominants sans bénéfice mesurable. |

Commencer par garder le maillage fusionné des cubes pleins. Générer séparément les quadrilatères des formes partielles, avec orientation fixée à la construction. Tester `0, 1/16, 1/4, 1/2, 15/16, 1` en local, coordonnées négatives, bords de chunks et textures directionnelles. Vérifier la boîte englobante CPU, la sélection, la couleur, les mipmaps et le scintillement. Un calcul CPU de la rotation doit reproduire la convention du shader si l’apparence promet la continuité.

### Deux chemins de reconstruction à comparer

[`crates/game_client/src/terrain/chunks.rs · L201–244`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/chunks.rs#L201-L244) reconstruit synchroniquement les chunks d’une édition, jusqu’à huit pour une cellule en coin. Le calcul est parallèle mais l’image attend la fin. Le chargement progressif dispose d’une autre file. Une cascade F03 comportant de nombreuses positions distinctes change le coût. Regrouper les positions par chunk et par image avant de déplacer le travail. Vérifier d’abord la déduplication déjà présente dans les appelants.

Pour les grandes séries, comparer le chemin actuel à une publication différée de groupes de voisins cohérents. Conserver les anciens meshes jusqu’à la disponibilité du groupe. Une édition supplémentaire invalide son résultat dépassé. Borner la quantité d’anciens et nouveaux meshes en mémoire. Éviter de relier toute une région en un groupe géant. Tester un changement isolé, 64 changements dans un chunk et 64 changements dispersés, avec puis sans lumière. Mesurer p99 des images **et** délai clic → pixels corrects, car déporter le coût peut masquer une latence inacceptable.

### Lumière, végétation et fluides

**B4.** Garder pour l’instant la lumière des blocs côté client et la lumière du ciel côté serveur. Si un futur mod exige une décision autoritaire fondée sur une lumière locale, ouvrir un contrat serveur explicite. Pour un premier prototype, comparer un canal lumineux séparé des états à un recalcul local de référence. Les variantes d’éclairage ne doivent pas consommer des ID permanents. Tester les retraits de sources concurrentes dans F06-B.

**G4.** Les propositions internes divergent. [`reports/Grass as plant blocks.md · L78–80`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/reports/Grass%20as%20plant%20blocks.md#L78-L80) envisage des entités de plante. [`reports/Plant model rendering budgets.md · L41–47`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/reports/Plant%20model%20rendering%20budgets.md#L41-L47) étudie le regroupement par section et [`reports/Plant model rendering budgets.md · L111–116`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/reports/Plant%20model%20rendering%20budgets.md#L111-L116) prescrit des essais. Distinguer une plante sélectionnable et persistante d’une couverture décorative reproductible. Pour la première, l’identité de bloc doit rester la même quel que soit le choix de rendu. Comparer sections, instances et entités sur les volumes prévus. N’exclure aucune variante avant mesure du coût des pixels transparents et des changements locaux.

**Liquides.** [`docs/adr/0017-static-water.md · L40–61`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0017-static-water.md#L40-L61) décrit le liquide statique. [`crates/game_client/src/terrain/chunks.rs · L325–329`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/chunks.rs#L325-L329) cible toute case autre que l’air. Exiger un test « viser le fond à travers l’eau » avant d’activer le contenu. Lorsque la coexistence d’eau et de demi-formes sera requise, comparer une couche facultative par chunk aux variantes d’état. La première solution modifie les formats. La seconde multiplie les états et explique mal plusieurs fluides. L’eau statique seule ne justifie aucune de ces migrations.

**Sources** — [Voxel Tools, limites du masquage](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/) et [0 FPS, propagation lumineuse](https://0fps.net/2018/02/21/voxel-lighting/) éclairent les expériences. Le comportement retenu doit être vérifié contre des références propres à Mossholm.

---

## D07 — Décider ce que signifie une surface avant de creuser les grottes

**Verdict** — Conserver la génération pure du serveur et les colonnes mises en cache. Séparer la formation du terrain, le choix du matériau exposé et la décoration. Ce choix précède l’ajout de bruit ou le passage au GPU.

### La décision cachée dans la boucle

[`crates/game_worldgen/src/lib.rs · L242–271`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_worldgen/src/lib.rs#L242-L271) remet `depth` à zéro après chaque cellule d’air et applique `top` au premier solide rencontré. [`crates/game_worldgen/src/lib.rs · L364–384`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_worldgen/src/lib.rs#L364-L384) vérifie expressément ce comportement sous les surplombs. Si une future passe de grottes insère de l’air dans ce prédicat avant la sélection des couches, le fond d’une cavité profonde peut recevoir la surface du biome extérieur. Si le creusement est appliqué après les matériaux, il expose la roche déjà formée. Aucune grotte exécutée pendant cet audit. Les deux options donnent des mondes différents.

| Option | Résultat dans une cavité profonde | Coût et limite |
|---|---|---|
| Réutiliser la profondeur depuis le dernier vide | Même traitement que sous un surplomb | Simple, mais rend le sol de grotte dépendant du biome extérieur. |
| Creuser après la stratification | Le creusement découvre les couches préexistantes | Choix minimal. Il faut revoir les raccourcis des volumes réputés pleins. |
| Qualifier les surfaces par origine | Sol extérieur, surplomb naturel et cavité creusée peuvent différer | Plus de calcul et de données temporaires. Utile si les packs réclament cette distinction. |

**Mon choix pour Caves** — Tester d’abord la soustraction après stratification avec une borne de creusement qui empêche les sorties anticipées erronées. Conserver la règle des surplombs. Ajouter un contexte temporaire « surface creusée » seulement si des matériaux spécifiques le justifient. Ne pas déduire une exposition réelle au ciel de la seule présence d’air local. Éviter une recherche verticale sans borne.

### Structures et mods de génération

L’ADR [`docs/adr/0015-crate-game-worldgen.md · L51–69`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0015-crate-game-worldgen.md#L51-L69) prévoit déjà des structures produites depuis des candidats déterministes proches. Pour W5, définir pour chaque opération une zone d’influence maximale, un nom stable et un ordre de conflit. Un chunk calcule la partie de la structure qui lui appartient. Une structure qui touche quatre chunks ne doit pas obtenir quatre tirages indépendants. Dériver les tirages de l’identité de l’opération et de sa position, sans utiliser un compteur partagé qui décale toutes les structures quand un pack est ajouté.

Comparer cette méthode à une génération en plusieurs passes lorsque la deuxième opération dépend réellement du résultat de la première. [Voxel Tools, génération procédurale](https://voxel-tools.readthedocs.io/en/latest/procedural_generation/) illustre le problème des éléments qui débordent des chunks. Une file de travaux inter-chunks augmente le coût d’annulation. Avant de l’adopter, démontrer un cas impossible avec le rayon borné et mesurer la mémoire en vol.

**Politique de versions.** [`crates/game_server/src/world/folder/meta.rs · L299–353`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/folder/meta.rs#L299-L353) vérifie algorithme, empreinte et paramètres canoniques. Garder la version antérieure pour un monde existant ou refuser explicitement son ouverture sans migration approuvée. Pour un futur pack, séparer « modifier la surface visible d’un matériau » et « changer les cellules produites ». Seule la seconde opération requiert d’interroger la compatibilité du générateur si la première reste purement visuelle.

**Cas décisif** — Construire une colonne artificielle avec pente, surplomb, cavité fermée et frontière Y=31/32. Vérifier les cellules attendues à la main. Comparer ensuite génération complète et sorties rapides, voisins dans les deux ordres, anciennes sauvegardes et première découverte. Refaire le test de volume des chunks F09. Les grottes réduiront potentiellement la part d’uniformes et modifieront le coût réseau. P8 vient après cette mesure.

---

## D08 — Mesurer qui doit être visible, puis combien

**Verdict** — L’index horizontal convient à la découverte de candidats. Le classement final mérite une expérience en trois dimensions avant toute réduction de la limite. Un joueur proche peut affecter la pose d’un bloc même si le client ne le reçoit pas.

### Scénario de la tour

[`docs/adr/0032-player-interest-management-by-cell-grid.md · L42–45`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0032-player-interest-management-by-cell-grid.md#L42-L45) retient des colonnes horizontales. [`crates/game_server/src/player_interest.rs · L189–205`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/player_interest.rs#L189-L205) classe selon le maximum des écarts en X et Z. [`crates/game_server/src/player_interest/cap.rs · L1–14`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/player_interest/cap.rs#L1-L14) prévoit une marge pour les cibles déjà retenues. [`crates/game_server/src/intents.rs · L99–108`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/intents.rs#L99-L108) construit les volumes de **tous** les joueurs pour la validation des modifications. [`crates/game_sim/src/edit.rs · L85–93`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L85-L93) le précise aussi. La collision autoritaire doit être conservée.

**Modèle exécuté** — Un observateur, 64 candidats situés dans la même colonne XZ à des hauteurs croissantes et un dernier candidat au même étage à deux blocs. Sans historique de sélection, ce dernier arrive 65e en XZ et 1er en XYZ. Ce modèle simplifie le chargement du terrain et la cadence de mise à jour. Il révèle une limite de classement. Il ne prouve pas qu’un refus réel se produit déjà dans le client.

| Option | Effet attendu | Risque | Expérience |
|---|---|---|---|
| Cap de 32, distance XZ | Moins de cibles transmises | Davantage d’acteurs proches omis en hauteur | Variante dégradée à évaluer séparément |
| Cap de 64, grille XZ, classement XYZ | Favorise les acteurs du même niveau sans changer les cellules de découverte | Oscillations verticales, entretien de Y et coût des scores | Première comparaison à service constant |
| Priorité à la zone proche, reste des places selon la distance | Protège les interactions quand les places suffisent | Priorité excessive ou congestion locale | Ajouter seulement si XYZ reste insuffisant |
| Index spatial tridimensionnel complet | Réduit les candidats dès la découverte en terrain vertical | Plus de transitions et de cas de frontière | Après preuve d’une domination du coût des candidats |

**Expérience dans le moteur.** Comparer plaine dispersée, foule au même étage, deux étages proches et tour haute. Garder seeds, rayon horizontal, nombre de liens et cap identiques. Dans la tour, faire entrer puis sortir un candidat capable de bloquer la pose. Relever nombre de candidats pertinents absents, âge maximal avant visibilité, changements de sélection par seconde, refus dus à un joueur absent de la prédiction, octets par lien, temps du tick et coût de création des personnages. Les compteurs de pertinence sont à ajouter si absents. Utiliser uniquement des identifiants de test.

Si 65 personnes peuvent toutes interagir simultanément, un plafond de 64 ne garantit pas la visibilité de chacune. Conserver le serveur comme arbitre et mesurer la correction de prédiction. Étudier une représentation minimale des obstacles proches uniquement si le besoin est démontré et conforme à la visibilité autorisée. Un lien non admis ne reçoit aucune donnée.

### Équité et charge

[`crates/game_server/src/player_interest.rs · L333–357`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/player_interest.rs#L333-L357) sert d’abord les observateurs urgents puis la rotation. Avec 32 recalculs par tick, une rotation idéale de 1 000 observateurs sans urgence prend 32 ticks, environ 1,07 s à 30 Hz. Cette estimation n’est pas une borne en présence d’urgences. Tester un flux continu d’arrivées et le délai des observateurs stables. Si la rotation est affamée, comparer quota réservé et priorité fondée sur l’âge. Une file courte peut cacher un observateur ancien.

[`research_notes/Server load testing with bots/lt8_runs.md · L187–202`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Server%20load%20testing%20with%20bots/lt8_runs.md#L187-L202) établit que le plafond de 64 a déjà réduit la réplication en charge mixte. Les bots saturés empêchent de conclure à la capacité du serveur seul. Conserver les mesures F08 et lancer d’abord un témoin à 100. Le travail de rendu et le lissage côté client font partie de la qualité observée. Ne pas déclarer une victoire à 200 en diminuant le nombre d’interactions possibles sans le dire.

### Chunks et clients lents

[`docs/adr/0014-server-pushed-chunks.md · L53–61`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0014-server-pushed-chunks.md#L53-L61) associe données complètes, changements et confirmations sur un canal ordonné. [`docs/adr/0014-server-pushed-chunks.md · L116–118`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0014-server-pushed-chunks.md#L116-L118) documente la variante qui marque un chunk périmé. [`crates/game_client/src/net/world_sync.rs · L418–444`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/net/world_sync.rs#L418-L444) applique le changement tout en signalant le trou. Une modification ultérieure d’une autre cellule ne restitue pas les cellules manquées. Tester un retour explicite à un instantané complet en gardant le client dans la même région. Préférer une resynchronisation décidée par le serveur ou une nouvelle session propre à une requête arbitraire de chunk, interdite par INV-18. Si une nouvelle indication d’incohérence est proposée, définir le contrôle côté serveur et versionner l’intention.

**Références** — [Unreal, Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine) illustre la réutilisation de listes de pertinence. [Lightyear, PriorityMap 0.31.0](https://docs.rs/lightyear_replication/0.31.0/lightyear_replication/prelude/struct.PriorityMap.html) module la cadence des mises à jour. La priorité ne rétablit pas une cible exclue de la sélection.

---

## D09 — Préciser la promesse de conservation du monde

**Verdict** — Conserver SQLite WAL, l’unique writer et le journal transactionnel du tick. Protéger la compatibilité de l’exploration et des changements de packs. Une autre base ne décide pas à quel instant un lieu visité est garanti après une panne.

### Ce que montrent les mesures existantes

Les expériences [`research_notes/Chunk persistence S4b/s4b10_measurements.md · L1–10`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Chunk%20persistence%20S4b/s4b10_measurements.md#L1-L10) ont été réalisées sur Windows 11 et SSD, généralement une exécution par cas, machine en usage. Pour 64 checkpoints par lot de blobs de 224 octets, [`research_notes/Chunk persistence S4b/s4b10_measurements.md · L26–39`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Chunk%20persistence%20S4b/s4b10_measurements.md#L26-L39) donne 4,40 ms p50 et 21,7 ms p99 en NORMAL, 8,45 ms et 21,9 ms en FULL. Avec des blobs aléatoires de 16 430 octets, le p99 atteint 58,4 ms en NORMAL et 51,5 ms en FULL. Le temps du writer et le temps de calcul d’un tick sont deux mesures différentes. L’ordre entre ces deux dernières valeurs n’établit aucune supériorité générale de FULL.

Le corpus décrit en [`research_notes/Chunk persistence S4b/s4b10_measurements.md · L14–18`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Chunk%20persistence%20S4b/s4b10_measurements.md#L14-L18) contient 87,6 % de chunks uniformes. Les chiffres de stockage et de débit doivent être repris avec Caves, les variantes de terrain et G4. Sur le même parcours, archiver proportions d’uniformes, longueur des palettes, p95 des blobs, octets transférés, volume du journal et première écriture en attente.

### Trois promesses possibles

[`docs/adr/0006-persistence.md · L104–118`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0006-persistence.md#L104-L118) veut préserver le terrain découvert. [`crates/game_server/src/world/generation.rs · L609–615`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/generation.rs#L609-L615) signale un chunk généré comme exploré. [`crates/game_server/src/world/save/schedule.rs · L85–138`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save/schedule.rs#L85-L138) donne la priorité aux déchargements, aux journaux longs et aux journaux âgés avant les premières sauvegardes ordinaires. Ce parcours n’établit pas à lui seul l’ordre entre premier envoi réseau et première confirmation DB. Il faut mesurer les deux instants.

| Promesse | Avantage | Coût et recommandation |
|---|---|---|
| Afficher uniquement après commit | Chaque terrain montré possède déjà une base logique persistée. | Retard d’exploration et file supplémentaire. À retenir uniquement si la garantie stricte est requise. |
| Afficher dès que prêt et conserver le générateur compatible jusqu’à confirmation | Déplacement fluide, conservation du contrat de génération. | Fenêtre de régénération après panne à documenter. Préférence à tester sur les mondes non modifiés. |
| Enregistrer uniquement les modifications | Moins de stockage sur terrain vierge | Contraire à l’objectif de conservation de l’ADR 0006. À écarter sans changement explicite de politique. |

**Expérience de décision** — Tracer les ticks d’intégration, première mise en file réseau, première confirmation durable au sens du mode choisi et première modification. Couper un processus de test avant puis après la confirmation de transaction. Rouvrir avec le même générateur, puis tenter une version incompatible. Une zone déjà modifiée ne doit jamais revenir au terrain vierge. Si le propriétaire exige la conservation stricte du premier affichage, faire approuver la première option et mesurer sa latence. Conserver toutes les garanties actuelles en attendant.

### Une sauvegarde qui restaure aussi le sens des blocs

Je corrige la priorité donnée dans la V2 à une autre méthode de sauvegarde. [`docs/adr/0006-persistence.md · L107`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0006-persistence.md#L107) prévoit déjà `VACUUM INTO`. Le premier essai doit éprouver cette décision avec `world.ron`, les références de packs et la vérification d’un monde restauré. [SQLite, VACUUM INTO](https://www.sqlite.org/lang_vacuum.html) décrit un instantané cohérent de la base et la limite d’une destination interrompue en cours de création. Produire dans une destination neuve et publier l’ensemble seulement après son contrôle. L’[API de sauvegarde SQLite](https://www.sqlite.org/backup.html) est une alternative si les contraintes de copie incrémentale le justifient.

À la réouverture, une clé ancienne peut conserver son ID mais désigner une surface différente. Comparer les signatures physiques des états utilisés avant et après le changement de pack sur une copie. Classer la migration selon ses effets sur identité, forme, appui, visibilité et contenu privé. Ne jamais valider une migration sur la seule réussite de `integrity_check`.

**Repli** — restaurer le dossier témoin complet, ses versions et ses packs. Aucun downgrade destructif d’un monde de référence. Le détail des essais de crash figure dans F09.

---

## D10 — Définir ce qu’un mod peut demander au serveur

**Verdict** — Conserver Wasmtime et WIT comme direction d’étude. La décision structurante porte sur le contrat entre un mod et le monde. Définir d’abord les opérations permises, leurs préconditions et leur sort lorsqu’elles sont différées. Retarder le runtime complet jusqu’à la phase prévue.

### Jusqu’où doit aller la modularité ?

| Intention d’un auteur externe | Mécanisme que je privilégie | Frontière |
|---|---|---|
| Ajouter un matériau, une forme ou une rotation déjà comprise | Pack de données compilé | Aucun changement de code du moteur pour ce nouveau bloc |
| Ajouter une condition de pose prédite commune à de nombreux blocs | Primitive typée partagée, après décision de version | Mise à jour du moteur et du client si le comportement est inédit |
| Réagir à la perte d’une connexion avec une décision privée | Commande serveur contrôlée | Le client reçoit les effets autorisés et corrige une prédiction si nécessaire |
| Inventer un modèle physique prédit entièrement nouveau | Étude d’architecture distincte | Hors de la promesse de compatibilité du client actuel |
| Changer un état purement visuel | Ressource ou sélecteur d’apparence admis | Aucun pouvoir sur la simulation |

La limite est intentionnelle. [`docs/INVARIANTS.md · L24`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/INVARIANTS.md#L24) interdit l’envoi de code aux clients. Une API qui promettrait à la fois un client universel sans code supplémentaire et n’importe quelle physique prédite serait trompeuse. Rendre explicite dans le guide des moddeurs ce que le pack sait décrire et dans quels cas une nouvelle version du moteur est nécessaire.

### Trois contrats à séparer

**1. Validation avant l’action.** L’ADR [`docs/adr/0033-block-states-and-components.md · L39–44`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0033-block-states-and-components.md#L39-L44) prévoit un veto serveur. [`docs/adr/0013-wasmtime-script-runtime-and-component-model.md · L44–50`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0013-wasmtime-script-runtime-and-component-model.md#L44-L50) permet de différer le travail excédentaire. Un veto ne doit pas arriver après l’application. Pour le premier prototype, rendre les règles de pose ordinaires déclaratives. Si un veto scripté est requis, réserver son budget avant la mutation ou rendre un refus temporaire explicite. Rejouer une demande différée exige de revalider la cellule et les droits. Mesurer le taux de corrections visibles. L’option « attendre l’acquittement pour ces blocs » devient utile si les rejets fréquents rendent la prédiction trompeuse.

**2. Réaction après l’action.** Fournir un événement borné avec l’identité de l’occupant, la position et la révision utiles. Le mod lit une projection autorisée et produit une demande. Le serveur vérifie la portée logique, le type, l’auteur de la propriété, la version de schéma, l’occupation et les quotas. Une commande issue d’un ancien occupant doit échouer sans affecter son remplaçant. Déterminer si plusieurs commandes constituent une unité atomique ou des actions indépendantes. Rendre le résultat de chaque rejet observable pour l’auteur.

**3. Réveil et rattrapage.** Pour un compteur de test, conserver la valeur de départ, le tick d’origine et la vitesse. Comparer un calcul direct au rejeu pas à pas. Si le réseau change de débit pendant le sommeil, clore la période précédente et enregistrer le nouveau point de départ. Le rattrapage selon le dernier débit seul fausserait l’historique. Tester un franchissement de compteur, un retrait de pack et un remplacement pendant l’arrêt.

### Deux mods écrivent au même endroit

Expérience proposée. Les mods A et B observent le bloc X à R. A demande R+1 et B demande une autre valeur à partir de R. Définir un ordre déterministe à partir des dépendances résolues, de l’identité du mod et de l’ordre local des commandes. Le second changement reçoit une précondition périmée si le premier a déjà modifié la cellule. Répéter en inversant l’ordre de lecture des fichiers et l’ordre de fin des tâches. Une modification ailleurs dans le chunk ne suffit pas à démontrer que l’occupant X a changé. Comparer cette politique au rejet du groupe complet si les deux commandes sont déclarées atomiques. Le contrat proposé exige une décision avant exposition publique.

### Des graphes seulement là où un agrégat suffit

[Factorio, évolution des fluides](https://factorio.com/blog/post/fff-416) montre qu’un segment agrégé modifie aussi les propriétés de propagation. Pour Mossholm, comparer un groupe avec une grandeur commune à un réseau directionnel où la distance importe. Les deux utilisent les ports de D04. Ils ne partagent pas nécessairement la même méthode de calcul.

Tester une ligne de raccords sur trois chunks, une bifurcation, puis la suppression du seul pont avec le chunk médian absent. Décider si le réseau incomplet suspend son calcul ou conserve un résumé persistant réputé fiable. Une structure de fusion seule ne résout pas une coupure. Garder la validation des structures multiblocs distincte des réseaux. Un contrôleur vérifie une empreinte bornée quand une cellule pertinente change. Il ne demande aucun parcours périodique global.

**Ordre proposé** — Spécification de commandes et de conflits, tests simulés avec un faux producteur local, puis prototype Wasm à la phase 6. Pour B5, suivre la dépendance actuelle à I3 sauf décision contraire. Les limites d’exécution sont précisées dans F10.

**Références** — [WIT, contrats d’interface](https://component-model.bytecodealliance.org/design/wit.html) · [Wasmtime, interruption](https://docs.wasmtime.dev/examples-interrupting-wasm.html) · [limites de mémoire](https://docs.wasmtime.dev/api/wasmtime/struct.StoreLimitsBuilder.html). Une interface typée décrit les paramètres. La sûreté des changements de monde reste une responsabilité de l’hôte.

---

## D11 — Rendre les décisions du moteur explicables aux auteurs

**Verdict** — Priorité à un rapport de compilation et à une explication de la pose. Étendre `xtask` et les diagnostics existants quand un besoin est prouvé. Un éditeur graphique complet et le rechargement de tous les systèmes en direct peuvent attendre.

### Le diagnostic que j’aimerais recevoir pour un bloc

Exemple fictif d’une sortie attendue. Aucune commande supplémentaire n’existe du seul fait de cet exemple.

| Question posée par l’auteur | Information produite par l’outil proposé |
|---|---|
| Pourquoi ma fixation refuse ce mur ? | Face locale, orientation mondiale, zone requise, zone offerte, premier carré manquant, origine de la règle |
| Pourquoi ma texture semble tournée ? | État, face source, quarts de tour fixes, rotation aléatoire et ressource gagnante |
| Pourquoi mon bloc consomme 64 états ? | Produit des propriétés, propriété qui pourrait être dérivée, nombre de clés et octets de préimage |
| Pourquoi mon pack ne change rien ? | Ordre de chargement, définition remplacée, gagnante et dépendances justifiant ce remplacement |
| Pourquoi mon action a été corrigée ? | Séquence, cible, destination, étape de refus, état réseau et révision visible dans les limites de confidentialité |
| Que risque une mise à jour ? | Types modifiés, alias, clés perdues, changements de géométrie ou d’appui et mondes de test concernés |

**Itération de contenu.** Commencer par une compilation hors jeu avec sortie canonique et comparaison entre versions. Deuxième étape, prévisualiser une texture de même format et annuler sur erreur. Troisième étape conditionnelle, recharger une apparence complète sur un monde de développement. Un changement de forme, de règle de pose ou de propriété qui touche à la simulation doit repasser par la réouverture et la négociation du registre tant qu’aucun protocole coordonné n’est approuvé.

### Matrice de décision pour le propriétaire

L’exposition désigne une situation susceptible de déclencher le problème. Elle ne représente pas une probabilité statistique. L’effort concerne le prochain test. **S** tient dans un module, **M** traverse plusieurs modules et **L** touche un format ou plusieurs consommateurs.

| Ordre | Cas | Exposition et gravité | Décision proposée | Preuve qui clôt la question | Effort |
|---|---|---|---|---|---|
| 1 | Cible, pose et acquittement | À chaque édition, conséquence critique en cas de divergence | D01 et D02, laisser v14 intact pendant la preuve | Trace de deux clients, témoin et échec contrôlé | M |
| 2 | Perte de support | Frontières et cascades, impact élevé | D03, clarifier le moment de la décision | Même résultat logique malgré les budgets, reprise validée | M |
| 3 | Première dalle B3 | Toutes les formes partielles, impact élevé | D04 et D06, repère commun et chemin fractionnaire | Rendu, appui, visée, caméra et physique concordent | L |
| 4 | Registre des packs | Grands catalogues, impact élevé à l’ouverture | D05, rapport de taille et d’identité | Les deux corpus sont vérifiés par le véritable encodeur | S |
| 5 | Terrain et conservation | Nouveau générateur, impact critique pour les mondes existants | D07 et D09, creuser après stratification et vérifier la reprise | Monde témoin et mesure du délai première sauvegarde | M |
| 6 | Grande foule | Saturation déjà observée, impact élevé | D08, comparer à cap constant | Essais répétés, charge valide, qualité de sélection mesurée | M |
| Porte | Publication Internet | Impact critique si X1 est levé sans preuve | F01, garder le réseau local | Conformité documentée et décision explicite | L |
| Différé | Extensions scriptées | Futur conflit entre mods | D10, rejouer les conflits avant de figer WIT | Déterminisme et absence de modification partielle | M |

Les mesures réseau et sauvegarde peuvent commencer indépendamment de la dalle. Le classement ordonne les décisions, sans remplacer les phases du projet.

### Ce que je laisserais volontairement de côté

- Remplacer le registre entier par des objets dynamiques ou élargir les ID en anticipation d’un problème encore non mesuré sur les packs réels.
- Écrire un langage de scripts dans les conditions RON ou un héritage multiple de définitions.
- Remplacer immédiatement la file de réactions locales par un graphe persistant général.
- Promettre une montée à 1 000 joueurs sur la seule baisse du temps de réplication.
- Faire dépendre la sortie de B3 d’un runtime Wasm, d’une simulation de fluides ou d’un changement de base de données.

**Critère de clôture d’une décision** — Indiquer ce qui est conservé, le premier contre-exemple, l’alternative étudiée, les preuves réelles, les risques de migration et le résultat qui ferait revenir en arrière. Si l’expérience donne raison à l’architecture actuelle, conserver le test et clore la piste sans réécriture.

---

## D12 — Outils de développement

**Décision proposée.** Commencer par deux questions sur la même dalle. Quel état le pack a-t-il produit ? Pourquoi le serveur a-t-il accepté ou refusé la seconde moitié ? Le validateur répond à la première hors jeu. L’inspecteur répond à la seconde dans un monde de test. L’éditeur de blocs pourra ensuite réutiliser ces deux réponses.

Cette section rétablit les neuf entrées de F11 du 15 décembre 2026. Le tableau d’origine est reproduit ci-dessous. Les neuf outils sont des besoins identifiés. Leur présence dans ce tableau ne garantit aucune commande, fenêtre ou fonctionnalité disponible. Les chemins de travail viennent des audits du commit `d59aa75a`. Vérifier leur état sur la branche de travail avant toute modification.

### D12.1 · Inventaire initial des neuf outils

| Besoin | Extension ciblée proposée |
|---|---|
| Content Validator | Ajouter une commande `xtask` si aucun équivalent : compilation hors jeu, rapport états/IDs/textures et erreurs de packs |
| Block Inspector | Étendre le debug : ID, clé canonique, type, propriétés, flags, forme et provenance du pack |
| Chunk Inspector | Palette, mémoire, révisions cache/journal, files dirty, raisons de remeshing |
| World Inspector | Vérification SQLite + invariants de monde, mode lecture seule par défaut, backup et restauration explicites |
| Network/Tick Profiler | Étendre histogrammes et télémétrie existants avec candidats, octets réellement en vol, coûts d'edit et compression |
| Render Profiler | Compléter fly-bench : frame times, CPU/GPU, tâches, draw calls et VRAM selon disponibilité |
| Worldgen Preview | Réutiliser la worldmap et fixtures ; exporter seed/paramètres, hash et durée de génération |
| Replay | Format de trace technique versionné pour reproduire des inputs déterministes ; ne pas enregistrer de secrets/identifiants privés inutiles |
| Mod Profiler | Mesures hook/fuel/host calls/commandes/queues et mémoire par mod, uniquement après F10 |

### D12.2 · Architecture Rust et tests de réception

**Principe commun.** Garder chaque règle dans le module Rust qui prend la décision. Le programme en ligne de commande et le panneau de diagnostic consomment une représentation lisible du résultat. Une règle de pose recodée dans l’éditeur pourrait donner une réponse différente de celle du serveur. Pour les données coûteuses, enregistrer une trace ciblée à la demande et mesurer le surcoût lorsque le diagnostic est désactivé.

| Repère et outil | Dépendances et point d’intégration proposé | Essai qui permet de le valider |
|---|---|---|
| O01 · Content Validator | Appeler depuis `crates/xtask/src/main.rs` les mêmes traitements de `game_content` que le chargement du monde. Examiner `pack.rs`, `blocks.rs`, `blocks/ids.rs` et `snapshot.rs`. | Compiler deux fois le même pack et comparer les rapports triés. Retirer une texture requise. L’erreur désigne le fichier, le bloc et la ressource. Aucun monde n’est écrit. |
| O02 · Block Inspector | Présenter dans `crates/game_client/src/debug.rs` l’état du registre de `game_voxel` et la décision de `crates/game_sim/src/placement.rs`. Distinguer prévision locale et résultat serveur. | Comparer un appui complet, un appui insuffisant et un bloc modifié entre le clic et la réponse. La trace distingue les trois situations. Sans réponse serveur, afficher « inconnu ». |
| O03 · Chunk Inspector | Relier la révision du monde de D02 aux tâches de `crates/game_client/src/terrain/chunks.rs` et à la sauvegarde de F09. Présenter les données serveur seulement si disponibles. | Modifier une cellule en bord de chunk. Identifier les chunks recalculés, le motif et les révisions. Après stabilisation, repérer toute tâche restante. |
| O04 · World Inspector | Démarrer avec `crates/game_persistence/src/peek.rs`. Séparer lecture, sauvegarde et restauration. Appliquer le protocole F09 à une destination neuve. | Examiner une copie saine et une copie de test altérée. Retrouver la révision attendue après restauration et vérifier que l’original est resté intact. |
| O05 · Network/Tick Profiler | Étendre les données de `crates/game_server/src/metrics/file.rs`, `metrics/slow_tick.rs` et les scénarios de `crates/xtask/src/load_test.rs`. | À population égale, comparer joueurs groupés et dispersés. Conserver période du tick, p99, files et octets réellement transmis. Signaler les données manquantes. |
| O06 · Render Profiler | Partir de `crates/xtask/src/fly_bench.rs`, du diagnostic client et de `crates/game_voxel/src/mesher.rs`. | Rejouer le même trajet, même graine et mêmes paramètres. Comparer temps par image et travaux de maillage. Une mesure GPU inaccessible reste indisponible. |
| O07 · Worldgen Preview | Réutiliser la carte du monde et `crates/game_worldgen/src/lib.rs`, `column.rs` et `density.rs`. | Générer les mêmes coordonnées dans deux ordres différents. Vérifier les empreintes des données produites et les frontières. Conserver graine, version, paramètres et durée. |
| O08 · Replay | Partir des entrées de D01, des révisions de D02 et des événements ordonnés de D03. Limiter le premier format à une séquence de pose. | Rejouer deux fois le même état initial, les mêmes entrées et le même ordre de ticks. Comparer décision et révision à chaque étape. Refuser une version incompatible. Exclure secrets et identifiants privés. |
| O09 · Mod Profiler | Après F10, ajouter les mesures autour des appels entre le moteur et le runtime retenu. Attribuer le coût au mod et à son point d’entrée. | Comparer un mod inactif et un mod de test consommant un quota connu. Distinguer coût de l’hôte, quota consommé, mémoire et commandes en attente. |

### D12.3 · Exemple de décision de pose à expliquer

Un joueur vise la face supérieure d’une demi-dalle. Le client prévoit une fusion. Avant la confirmation, un autre joueur remplace la dalle. Le diagnostic doit afficher séparément la cellule visée, la surface d’appui, la cellule que chaque côté voulait écrire, l’état observé à chaque étape et le motif connu du refus. Si le protocole expose seulement un refus générique, conserver cette limite dans le rapport. Cet exemple teste une option de D01 encore à départager.

**Risque architectural.** Une interface qui relit le monde après coup pourrait attribuer l’échec au mauvais état. Conserver la révision et les éléments observés au moment de la décision. Mesurer la mémoire d’une trace bornée et compter les traces abandonnées en cas de saturation.

### D12.4 · Dix propositions complémentaires

Ces propositions viennent de la discussion après la V3. Les identifiants E01 à E10 servent au suivi documentaire. Ils ne fixent ni le calendrier du moteur ni le périmètre obligatoire de B3.

| Repère et proposition | Fonction et dépendance | Critère d’essai |
|---|---|---|
| E01 · Block Editor | Éditer une définition RON en réutilisant O01 et O02. | Charger une dalle, modifier une propriété, enregistrer une copie et recompiler. Les propriétés sans rapport restent inchangées. |
| E02 · Shape Editor | Éditer séparément rendu, collision, sélection et zones d’appui de D04. | Faire quatre rotations d’une forme asymétrique et retrouver les quatre représentations initiales. |
| E03 · Texture Studio | Prévisualiser les faces, rotations et raccords de D06. | Comparer une texture directionnelle sur six faces avec le résultat en jeu. |
| E04 · Material Editor | Réutiliser les profils de D05 pour partager des propriétés entre blocs. | Comparer trois essences et deux formes à six définitions explicites. Signaler les conflits de propriétés. |
| E05 · Character Studio | Assembler corps, vêtements et accessoires autour du squelette du client. | Réimporter deux silhouettes avec un accessoire. Vérifier les points d’attache et la conservation du profil. |
| E06 · Animation Studio | Visualiser les clips et les repères de contact des outils. | Comparer une pioche et une houe à deux vitesses. Une seule action validée produit un seul effet de jeu. |
| E07 · Particle Editor | Prévisualiser des effets côté client, avec les mesures de O06. | Comparer deux densités sur la même scène. Vérifier le retour au repos après extinction des effets. |
| E08 · Biome Editor | Modifier les paramètres utilisés par O07 sur une graine fixe. | Comparer deux variantes et retrouver exactement la première en annulant la modification. |
| E09 · Structure Editor | Composer des blocs validés par O01 et leurs orientations. | Exporter puis réimporter une structure sur une limite de chunk. Comparer états et orientations. |
| E10 · Hot Reload | Appliquer F11-B, d’abord sur une texture de même format dans un monde de développement. | Une texture invalide laisse l’ancienne active. Un changement de collision ou d’ID déclenche la procédure coordonnée de F11-B. |

**Organisation possible.** Conserver les commandes dans `xtask`, les explications en situation dans le mode développeur et les éditeurs dans un éventuel **Mossholm Studio**. Avant de créer une application dédiée, essayer E01 sur une seule famille de blocs. Comparer le temps de création, les erreurs et la fidélité des données avec une édition RON suivie de O01. Si le gain est faible, améliorer le diagnostic et différer l’interface.

**Ordre proposé.** Commencer par O01 et O02 sur la dalle. Ajouter O03 si un décalage entre serveur, maillage et sauvegarde reste inexpliqué. Traiter O04 à O08 dans les lots qui en ont besoin. Réserver O09 à la phase d’extension. Les travaux F00 à F11 gardent leurs propres critères de clôture.

---

# Partie II · Vérification et mise en œuvre

Ces fiches servent à vérifier les décisions de la première partie. Chaque essai doit préciser la configuration, les mesures brutes et les limites. S, M et L indiquent l’effort relatif du premier essai, défini en D11. Les commandes proposées à l’agent ne décrivent pas des tests déjà réussis.

---

## F00 — Établir la référence de départ

**Point de départ · S · avant chaque lot.** Le déclencheur de [`.github/workflows/ci.yml · L5–12`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/.github/workflows/ci.yml#L5-L12) cible les pushs sur `main` et les pull requests. Un push sur `voxel/foundation` seul ne prouve aucune exécution. Le répartiteur [`crates/xtask/src/main.rs · L239–246`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/main.rs#L239-L246) et [`crates/xtask/src/main.rs · L343–454`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/main.rs#L343-L454) contiennent déjà les contrôles du projet.

### F00-A · Identifier ce qui a réellement été testé

Exécuter depuis la racine d’une copie autorisée. Ces commandes sont proposées pour la prochaine session. Les commandes Cargo peuvent télécharger des dépendances et créer des artefacts locaux.

```sh
git rev-parse HEAD
git status --short
rustc -Vv
cargo -V
cargo metadata --format-version 1 --locked
cargo tree --locked -p game_server -e features
cargo tree --locked -p game_server --features load_test -e features
cargo xtask help
cargo fmt --all --check
cargo xtask ci
```

Archiver la cible, le profil, le CPU, l’OS, les options, l’état de l’arbre et les sorties. Filtrer les chemins privés avant partage. Pour un diagnostic isolé, utiliser `cargo xtask deps-check`, `env-check`, `sync-skills --check`, `config-template --check` ou `codemap --check` avec le même préfixe. Si le protocole change, exécuter `cargo xtask protocol-check` avec la vraie référence de base de la PR. Garder les configurations client, serveur et charge séparées.

### F00-B · Fermer deux lacunes

1. **Couverture CI.** Chercher une exécution attachée au SHA attendu. Si elle manque, comparer une PR suivie et l’ajout explicite de la branche aux pushs. Conserver Linux et Windows, les permissions minimales et le contrôle de protocole. Simuler les événements push seul, PR ouverte et nouveau commit sur PR. Éviter la double exécution coûteuse.
2. **Déterminisme.** Inventorier les relectures d’entrées existantes. Si nécessaire, construire une courte trajectoire fixe avec franchissement d’une coordonnée négative et retour à zéro du compteur de ticks. Comparer à chaque pas les entiers de position, vitesse et état de contact sur les deux OS. En cas d’écart, conserver le premier tick divergent et ses entrées.

**Sortie** — Tableau SHA × cible × commande × verdict avec preuve consultable. Ne compter comme réussis que les contrôles effectivement exécutés. **Repli** — conserver la configuration précédente si la nouvelle règle supprime une couverture obligatoire.

**Références** — [GitHub Actions, syntaxe des déclencheurs](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) · [Cargo metadata et verrou](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) · [Cargo tree et options activées](https://doc.rust-lang.org/cargo/commands/cargo-tree.html). Le fichier de verrouillage seul ne démontre pas quels modules sont compilés.

---

## F01 — Conserver X1 et préciser la visée serveur

**Condition de publication · L · INV-02, INV-05, INV-20, INV-28.** [`crates/game_server/src/config/exposure.rs · L39–55`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/config/exposure.rs#L39-L55) applique la barrière de réseau. [`docs/INVARIANTS.md · L27`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/INVARIANTS.md#L27) donne les exigences X1. La vérification des trois fusions a été refaite via GitHub. Leur présence dans le binaire distribué reste à démontrer.

| Changement Lightyear | Fusion amont | Vérification locale attendue |
|---|---|---|
| [#1808](https://github.com/cBournhonesque/lightyear/pull/1808) · bornes de réassemblage | [2bf0579](https://github.com/cBournhonesque/lightyear/commit/2bf05791dc20826aed55b5fc5c1ef81823061823) · 27/10/2026 | Établir la borne effective du transport retenu. |
| [#1812](https://github.com/cBournhonesque/lightyear/pull/1812) · déconnexion individuelle | [736e169](https://github.com/cBournhonesque/lightyear/commit/736e16950abb3128cc455e96d224f78c30b4a4ac) · 05/11/2026 | Deux clients locaux, seul le lien refusé disparaît. |
| [#1818](https://github.com/cBournhonesque/lightyear/pull/1818) · cohérence du protocole | [95ab999](https://github.com/cBournhonesque/lightyear/commit/95ab999b288f4285a7ae53c7da85e67081534891) · 24/11/2026 | Une incompatibilité connue arrête la session avant son admission. |

### F01-A · Dossier de décision X1

Pour chaque cible, consigner version, provenance, correctif équivalent, test de régression et résultat. Comparer au graphe F00. Examiner les options d’une version publiée compatible puis d’une révision épinglée, conformément à INV-20. Toute évolution de la politique de dépendances doit être approuvée. La disponibilité d’une version 0.31.1 répondant à toutes les conditions reste à vérifier.

Relire [`crates/game_server/src/session/pre_game.rs`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/session/pre_game.rs) et la ligne X1 de [`docs/ROADMAP.md · L80`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L80). Prouver l’identité authentifiée, l’unicité de session, les quotas après reconnexion, les bornes de création d’identités et de mémoire globale. Vérifier la libération des ressources à l’expiration du préchargement. Réutiliser les contrôles de taille et de cohérence déjà présents dans [`crates/game_content/src/snapshot/tests.rs · L319–369`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/snapshot/tests.rs#L319-L369). Effectuer les essais sur des processus locaux isolés.

### F01-B · Spécifier le choix de cible

[`crates/game_server/src/edit.rs · L226–257`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L226-L257) contrôle la distance, le chargement et les quotas. [`crates/game_voxel/src/spatial/raycast.rs · L73–81`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/spatial/raycast.rs#L73-L81) fournit une visée client en flottants, avec priorité X, Y, Z aux égalités. [`crates/game_protocol/src/edit.rs · L20–38`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_protocol/src/edit.rs#L20-L38) ne donne un `PlaceAim` qu’à la pose. Pour casser un bloc partiellement visible, décider comment représenter le point visé avant d’étendre le protocole.

| Essai proposé | Résultat attendu |
|---|---|
| Cible dégagée puis obstacle plein interposé | Première action admise si les autres règles passent, seconde refusée sans mutation. |
| Face encore visible, centre caché | Appliquer la forme de sélection B3 et la règle de visibilité validée. |
| Rayon sur une arête, origine à la frontière, coordonnées négatives | Même décision en répétant la séquence sur les deux OS. |
| Cellule intermédiaire inconnue | Appliquer une politique explicite et bornée sans charger de région distante. |

**Sortie** — Documents séparés pour conformité X1 et règle de visée. Mesurer le coût par demande et par tick. **Repli** — maintenir la restriction actuelle et la version de protocole tant que les preuves ou décisions manquent.

---

## F02 — Garantir la cohérence avant d’optimiser les chunks

**Reproduction du chemin exceptionnel · S pour la reproduction, L pour une refonte · INV-09, INV-29.** Le point critique est la dépendance de la révision au cache. La lenteur globale reste à mesurer.

### F02-A · Reproduire une confirmation sans changement diffusé

| Étape observée | Effet dans le code |
|---|---|
| [`crates/game_sim/src/edit.rs · L133–146`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L133-L146) | `try_edit` écrit le bloc et avance le délai entre actions. |
| [`crates/game_server/src/edit.rs · L340–355`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L340-L355) | Le chunk devient modifié. Si `edit_record` échoue, `unjournaled` devient vrai. Le refus reste absent. |
| [`crates/game_server/src/edit.rs · L268–283`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L268-L283) et [`crates/game_server/src/edit.rs · L447–461`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L447-L461) | `bump_cached_chunk` peut renvoyer `None`. Le cache fournit la nouvelle révision seulement après reconstruction réussie. |
| [`crates/game_server/src/edit.rs · L390–416`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L390-L416) et [`crates/game_server/src/world/save.rs · L501–515`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save.rs#L501-L515) | Le serveur interrompt les sauvegardes. Une modification sans enregistrement ne figure pas dans les changements diffusés. |
| [`crates/game_server/src/intents.rs · L163–184`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/intents.rs#L163-L184) et [`crates/game_server/src/edit.rs · L423–441`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L423-L441) | La boucle envoie les changements disponibles puis construit `Accepted` quand le refus est absent. |
| [`crates/game_protocol/src/edit.rs · L112–121`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_protocol/src/edit.rs#L112-L121) et [`crates/game_client/src/net/world_sync.rs · L448–470`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/net/world_sync.rs#L448-L470) | Le contrat client suppose que le changement a déjà été envoyé. L’acquittement termine la prédiction. |

**Qualification.** La contradiction est visible dans le chemin d’erreur. Le chargement conjoint du monde et du cache est un invariant prévu. L’absence de cache sera provoquée dans un test. Sa fréquence en exploitation et l’effet final sur un vrai client restent inconnus. Le message `Accepted` n’est pas un reçu de commit SQLite.

**Test de caractérisation proposé** — Partir de la fixture [`crates/game_server/src/edit/tests.rs · L365–408`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit/tests.rs#L365-L408) et des tests de diffusion de [`crates/game_server/src/edit/tests.rs · L726–755`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit/tests.rs#L726-L755). Nom suggéré pour le nouveau cas, `accepted_requires_matching_change_for_holder`.

1. Préparer un monde temporaire, une position valide, un seul éditeur et un second observateur. Les deux flux détiennent le chunk. Capturer bloc, révision, délai, journal et messages initiaux.
2. Exécuter un témoin sans incident. Vérifier une révision supplémentaire, une ligne logique au journal et un changement pour chaque détenteur. Vérifier sur le canal de l’éditeur que le changement précède la confirmation de la même action.
3. Recréer la fixture. Retirer uniquement l’entrée de cache en test ou substituer un échec d’encodage local. Appeler `request`, `journal`, `changes_for` et `acks` dans l’ordre réel. Vérifier l’arrêt des sauvegardes. L’assertion « toute acceptation de ce cas possède son changement antérieur » devrait échouer sur le chemin identifié. Sauvegarder la trace réelle.
4. Ajouter une deuxième demande valide **dans la même frame**, puis une demande à la frame suivante. Vérifier les effets sur journal, compteurs, délai, confirmation et refus. Le champ `not_saving` est initialisé à la création de la frame. Vérifier explicitement le moment où le blocage devient effectif.
5. Contrôler le cas d’un observateur qui ne détient pas le chunk. Il ne doit recevoir aucune donnée du bloc. Répéter avec deux demandes visant la même cellule pour protéger l’ordre des corrections.

**Décision à prendre après reproduction.** Option minimale, détecter avant mutation les préconditions manquantes et définir le traitement d’une erreur tardive. Option structurelle, préparer l’état candidat et les enregistrements avant publication. Comparer copies, simplicité et cas de panne. Transformer une réponse en refus sans rétablir les effets déjà appliqués laisserait le monde incohérent. Conserver l’arrêt protecteur tant que sa relève n’est pas démontrée.

### F02-B · Mesurer le coût réel

[`crates/game_server/src/world.rs · L243–250`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world.rs#L243-L250) sépare le cas uniforme. [`crates/game_voxel/src/chunk/compression.rs · L34–50`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/chunk/compression.rs#L34-L50) utilise l’encodage puis Zstd. Les 13 µs de [`crates/game_voxel/src/chunk/compression.rs · L1–9`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/chunk/compression.rs#L1-L9) concernent un corpus historique de surface. [`crates/game_sim/src/world.rs · L41–61`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/world.rs#L41-L61) utilise `Arc::make_mut`, avec des tests existants de copie en [`crates/game_sim/src/world.rs · L165–200`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/world.rs#L165-L200).

| Dimension | Expérience proposée | Mesures |
|---|---|---|
| Contenu | Uniforme, 2/4/16/256 valeurs, direct, terrain et motif peu compressible | Octets encodés, compressés, allocations, appels Zstd |
| Localité | 1, 8 et 64 mutations acceptées concentrées puis réparties, à volume constant | Révisions, p50/p95/p99/max de l’encodage et du tick |
| Instantanés | Avec et sans lecteur conservant un `Arc`, même trace | Nombre de copies, pic mémoire, âge du résultat |
| Consommateurs | Arrivée d’un client, écriture initiale, file pleine, déchargement | Délai de réception, retard de sauvegarde, refus explicites |

Commencer par le témoin actuel. Comparer ensuite un regroupement du cache par chunk dans le tick. N’essayer des travailleurs bornés que si le temps restant le justifie. Préserver une entrée de journal par mutation requise et tous les deltas utiles. Comparer au besoin un contexte Zstd réutilisé après contrôle de la signature disponible dans le paquet verrouillé.

### F02-C · Conditions de sûreté d’une variante

- [`crates/game_server/src/world/save.rs · L332–343`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save.rs#L332-L343) rend le premier checkpoint exigible. [`crates/game_server/src/world/save.rs · L365–397`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save.rs#L365-L397) et [`crates/game_server/src/world/save.rs · L536–558`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save.rs#L536-L558) lisent le cache. Un checkpoint à R doit contenir exactement le préfixe jusqu’à R. Conserver la transaction du premier enregistrement. Aucun lot suivant ne doit être confirmé avant son prédécesseur.
- Pour un résultat différé, vérifier identité du monde, génération de chargement du chunk, position et révision. Un identifiant de session global ne distingue pas deux chargements dans la même session. Respecter la comparaison circulaire de [`crates/game_client/src/net/world_sync.rs · L164–171`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/net/world_sync.rs#L164-L171). Tester retour tardif A après B, rechargement à la même adresse et passage de `u32::MAX` à zéro.
- Un nouveau client reçoit un état cohérent suivi des deltas nécessaires. [`crates/game_client/src/net/world_sync.rs · L418–444`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/net/world_sync.rs#L418-L444) marque un trou comme périmé. Tester le retour effectif à un instantané complet. Borner tâches, octets et files. Une saturation doit entraîner report ou refus explicite sans bloquer le tick.
- Vérifier le refus de décharger un chunk non confirmé dans [`crates/game_server/src/world/unload.rs · L207–216`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/unload.rs#L207-L216), l’arrêt avec travail en cours et la reprise F09. Comparer les cellules et les révisions logiques après restauration. Comparer les octets uniquement si le format impose une représentation canonique.

**Sortie** — Preuve de correction autonome, puis décision d’optimisation distincte. **Repli** — conserver l’encodage actuel si le gain est ambigu ou si une garantie recule. Conserver les tests de cohérence.

**Références** — [Rust, copie à l’écriture](https://doc.rust-lang.org/std/sync/struct.Arc.html#method.make_mut) · [bevy_tasks 0.20.1](https://docs.rs/bevy_tasks/0.20.1/bevy_tasks/) · [Compressor, documentation évolutive](https://docs.rs/zstd/latest/zstd/bulk/struct.Compressor.html). La page exacte de zstd 0.14.5 n’a pas été confirmée en ligne. Vérifier le code local avant de proposer une API.

---

## F03 — Terminer B1-10b avec un cas de support

**Après F02-A · M · ADR 0033 et INV-30.** [`docs/ROADMAP.md · L92`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L92) distingue B1-10a de B1-10b. [`crates/game_sim/src/edit.rs · L121–140`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L121-L140) contrôle le support à la pose. [`crates/game_content/src/blocks/components.rs · L155–165`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components.rs#L155-L165) porte `requires_support` et `connects` sur le type. La perte ultérieure du support relève du serveur.

### F03-A · Premier changement isolé

1. Reprendre le registre de [`crates/game_content/src/blocks/components/tests.rs · L390–418`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components/tests.rs#L390-L418), la règle de pose de [`crates/game_sim/src/edit.rs · L667–681`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L667-L681) et la fixture serveur de [`crates/game_server/src/edit/tests.rs · L726–755`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit/tests.rs#L726-L755). Construire un support solide en `(0,31,0)` et un bloc dépendant en `(0,32,0)`. Leur frontière verticale sépare deux chunks de 32 cellules de côté.
2. Casser le support par le chemin normal. Vérifier la notification ciblée de la cellule au-dessus, puis la transformation du bloc dépendant en air. Utiliser la même comptabilité de révision, de sauvegarde et de diffusion pour une mutation interne. Distinguer sa cause de celle du joueur. Conserver la règle partagée de pose déterministe.
3. Vérifier une modification par chunk et leur restauration après commit. Répéter avec les deux cellules dans le même chunk. Dans ce cas les deux révisions doivent se suivre pour ce chunk.
4. Appliquer la politique temporelle choisie en D03. Tester séparément la restauration du support dans le même lot et sa restauration au tick suivant. Si la décision a déjà été prise, vérifier que le même occupant est présent avant toute suppression différée.

### F03-B · Saturation et reprise

| Situation | Comportement à prouver |
|---|---|
| Colonne de dépendances dépassant le budget d’un tick | Progression déterministe sur plusieurs ticks et attente bornée des autres régions. |
| File pleine | Réserver la capacité avant acceptation ou conserver une reprise bornée. Aucun événement indispensable abandonné. |
| Voisin absent | Le statut reste inconnu. À l’acquisition, réconcilier la frontière ciblée sans générer une région distante. |
| Arrêt entre la cause et sa conséquence | Rejouer la décision persistée si elle doit survivre au tick. Une reconstruction locale seule convient uniquement aux règles fondées sur la validité présente. Comparer à l’exécution sans arrêt. |
| Bloc remplacé avant traitement | Une notification obsolète ne supprime pas le nouveau bloc. |
| Monde dense sans activité | Zéro visite de bloc pour simuler l’évolution au repos. Distinguer les tâches de chargement initiales. |

Mesurer nombre d’événements dépilés, voisins lus, mutations, longueur et âge maximal de la file. Utiliser un quota déterministe d’opérations. Le temps mural sert au diagnostic. Pour `Below`, la cellule supérieure suffit au premier cas. Introduire les autres directions à mesure que les contrats les requièrent.

**Sortie** — Trace ordonnée cause → notification → mutation → journal → client → reprise. **Repli** — garder les validations B1-10a et isoler la nouvelle file tant que les tests de frontière échouent.

**Références** — [`docs/INVARIANTS.md · L38`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/INVARIANTS.md#L38) · [`docs/adr/0033-block-states-and-components.md`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0033-block-states-and-components.md) · [Luanti, définitions de nœuds](https://api.luanti.org/definition-tables/). Les événements de voisinage sont ici un choix propre à Mossholm.

---

## F04 — Prouver la modularité des blocs et les formes B3

**Après B1 · L · ADR 0033 et INV-16.** Le compilateur produit des états résolus. [`crates/game_content/src/blocks.rs · L78–101`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks.rs#L78-L101) lit `solid`, `opaque` et `breakable` sur le type. `PLACEABLE` ne vaut que pour l’état par défaut autorisé et `REPLACEABLE` dépend de l’état. [`crates/game_content/src/blocks/components.rs · L167–190`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components.rs#L167-L190) génère orientation et moitié. [`crates/game_voxel/src/registry.rs · L510–513`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry.rs#L510-L513) compare les groupes de connexion. Un groupe commun ne détermine ni la géométrie ni un réseau de machines.

### F04-A · Bloc de test combiné

Le bloc ci-dessous est proposé uniquement dans les fixtures du pack `mossholm`. Sa syntaxe a été rapprochée de [`crates/game_content/src/blocks/components/tests.rs · L135–145`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components/tests.rs#L135-L145) et [`crates/game_content/src/blocks/components/tests.rs · L390–418`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components/tests.rs#L390-L418). La compilation du RON reste à exécuter. `script` représente des paramètres analysés. Aucun effet de script n’est attendu.

```ron
(
    color: (85, 110, 125),
    solid: true,
    opaque: false,
    properties: { "active": bool, "level": int(0, 3) },
    default: { "active": "false", "level": "0" },
    components: [
        orientable(family: horizontal),
        half,
        requires_support(side: below),
        connects(group: "mossholm:fixture_group"),
        script(id: "mossholm:fixture", params: { "cost": 10 }),
    ],
    permutations: [
        (when: { "active": false }, components: [replaceable]),
        (when: { "active": true }, components: [
            script(id: "mossholm:fixture", params: { "cost": 20 }),
        ]),
    ],
)
```

Assertions proposées sur **ce seul type**, hors air et autres blocs du pack.

| Test | Résultat attendu |
|---|---|
| 4 orientations × 2 moitiés × 2 valeurs actives × 4 niveaux | 64 clés distinctes, 32 états remplaçables, 64 solides, aucun opaque. |
| Valeurs par défaut | `facing=north`, `half=bottom`, `active=false`, `level=0`. Vérifier l’unique état plaçable, puisque le champ omis vaut vrai par défaut ([`crates/game_content/src/blocks.rs · L31–35`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks.rs#L31-L35)). |
| Permutation | Contrôler le coût 10 puis 20 dans [`crates/game_content/src/blocks/components.rs · L450–489`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components.rs#L450-L489) avant projection dans les colonnes partagées. |
| Ajouter un booléen indépendant | 128 combinaisons. Refus au chargement sans élargir le plafond. |
| Deux permutations actives qui écrivent le même composant | Erreur localisée au chargement. |
| Déplacer `connects` dans une permutation | Rejet comme propriété de type. |

Les plafonds sont 64 états ([`crates/game_voxel/src/registry/state.rs · L15`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry/state.rs#L15)), 16 propriétés ([`crates/game_voxel/src/registry/state_key.rs · L16`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry/state_key.rs#L16)), 32 composants par liste, 32 permutations, 4 096 octets par composant et profondeur 8 ([`crates/game_content/src/blocks/components.rs · L56–62`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/components.rs#L56-L62)). Le registre dispose de 65 536 valeurs d’ID sur 16 bits, air compris. Mesurer les lignes historiques, les alias et les états actifs séparément. Éviter de stocker les connexions dérivables dans le produit des états.

### F04-B · Construire une première forme partielle

[`crates/game_sim/src/edit.rs · L129–134`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L129-L134) teste l’occupation de la cellule entière avant de résoudre l’état placé. [`crates/game_sim/src/physics/collision.rs · L41–50`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/physics/collision.rs#L41-L50) décrit des cubes pleins. La première forme doit donc traverser tout le chemin, de la définition au déplacement. `half` seul ne fournit aucune collision de dalle.

1. Définir dans `game_voxel` une boîte sur la grille 0 à 16 avec minimum strictement inférieur au maximum sur chaque axe. Borner le nombre de boîtes. Décider séparément collision, sélection, surface porteuse, occultation et rendu. Mutualiser les références identiques.
2. Compiler deux demi-formes. En unités de simulation, 1/16 vaut 256 et la moitié vaut 2 048 pour 4 096 unités par bloc. Tester la même face aux coordonnées positives et négatives, aux frontières, avec les deux orientations verticales.
3. Résoudre l’état avant le contrôle d’intersection qui dépend de la forme. Un joueur strictement dans la moitié libre ne bloque pas la pose pour cette seule raison. Un chevauchement de la moitié occupée provoque le rejet. Documenter le contact exact, la rotation et le changement de forme autour d’un joueur.
4. Comparer pose prédite, décision serveur, balayage physique, sélection et surface visible. Préserver la voie rapide des cubes et les contrôles sur les cellules inconnues.

### F04-C · Corriger le test de référence du maillage

[`crates/game_voxel/src/mesher.rs · L319`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/mesher.rs#L319) fournit `mesh_naive`. [`crates/game_voxel/src/mesher/greedy.rs · L422–438`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/mesher/greedy.rs#L422-L438) compare deux maillages après décomposition par [`crates/game_voxel/src/mesher/unit_faces.rs · L61–68`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/mesher/unit_faces.rs#L61-L68). Le décomposeur actuel suppose des rectangles sur grille entière. Conserver cette preuve pour les cubes.

Pour les boîtes B3, proposer une référence indépendante limitée aux petites scènes de test. Discrétiser en seizièmes, calculer les surfaces exposées en soustrayant les recouvrements, puis comparer par plan, normale, matériau et couverture. Ajouter des assertions séparées sur orientation des UV, teinte, ombrage ambiant et transparence. Deux dalles basses voisines masquent leur face commune. Une dalle basse contre un cube laisse la moitié haute du cube visible, soit 128 carrés de 1/16 × 1/16 pour une face initiale de 256. Tester aussi la frontière de chunk. Garder cette grille fine hors du moteur en production.

**Sortie** — Tests 64/128, aller-retour clé/état, couverture et collision de la dalle, compatibilité du registre et validation visuelle du propriétaire. **Repli** — conserver les formes cubiques et restaurer le format précédent depuis une copie si le schéma évolue.

**Références** — [`docs/adr/0033-block-states-and-components.md`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0033-block-states-and-components.md) · [Voxel Tools, modèles et occultation](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/) · [0 FPS, comparaison de techniques de maillage](https://0fps.net/2012/07/07/meshing-minecraft-part-2/). La grille de test ci-dessus est une proposition spécifique au projet.

---

## F05 — Compatibilité interversions et chargement des packs

**M pour les tests de migration, L pour la distribution · ADR 0011, 0012, 0033.** [`crates/game_content/src/pack.rs · L23–45`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/pack.rs#L23-L45) contient `depends: Vec<Dependency>` et `former_ids`. L’ADR évoque une représentation par table et les dépendances facultatives. [`crates/game_server/src/startup.rs · L146–166`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/startup.rs#L146-L166) charge le contenu principal. Conserver la syntaxe déjà lue par le compilateur. Traiter toute rupture de schéma comme une migration.

### F05-A · Dépendances déterministes

Créer trois packs de test en plus du contenu principal. `base_test` introduit un bloc. `alpha_test` et `beta_test` en dépendent explicitement et remplacent sa définition entière. Les deux sont indépendants entre eux. [`docs/adr/0011-packs-and-manifest.md · L38–43`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0011-packs-and-manifest.md#L38-L43) impose le tri topologique, le départage lexical et le dernier remplacement autorisé. Entre ces deux packs, `beta_test` gagne. Tracer les deux origines et la définition choisie.

Tester les six ordres de découverte possibles des trois packs, pour un même monde initial. Attendre les mêmes clés, colonnes partagées et empreinte. Ajouter cycle, version incompatible, dépendance obligatoire absente et remplacement sans autorisation. Rendre les erreurs explicites avant publication. Garder l’I/O aux frontières du binaire et la compilation pure dans `game_content`.

### F05-B · Matrice de migration sur copie

| Transition | Contrôle obligatoire |
|---|---|
| Ancienne clé simple → type orienté | Ancien ID conservé, résolution vers le défaut déclaré. |
| Valeur renommée → alias → retour de l’ancienne version | Vérifier les valeurs résolues et conserver chaque clé stockée. |
| Propriété supprimée puis rétablie | Plusieurs anciennes lignes peuvent converger temporairement vers un état. Récupérer les valeurs initiales des cellules restées intactes. |
| Pack retiré puis réinstallé | Aucune réattribution d’un ID historique. Vérifier séparément les références obligatoires du générateur et le traitement des blocs manquants. |
| Ancien moteur devant un format plus récent | Refus explicite si lecture incompatible. Restaurer la copie avec les bons binaires et packs. |

Partir des tests [`crates/game_content/src/blocks/ids/resolution_tests.rs · L102–245`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/ids/resolution_tests.rs#L102-L245) et [`crates/game_content/src/blocks/ids/resolution_tests.rs · L348–385`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/blocks/ids/resolution_tests.rs#L348-L385). Garder un témoin sans nouvelle écriture, puis un second monde où une cellule est éditée pendant l’absence du pack. Comparer les cellules préservées et modifiées séparément. L’alias protège l’identité historique sans annuler les modifications ultérieures.

### F05-C · Synchroniser et publier un ensemble cohérent

Distinguer versions de syntaxe, `api_version`, `CONTENT_HASH_VERSION`, protocole, schéma SQL et `world.ron`. [`crates/game_content/src/content_hash.rs · L21`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/content_hash.rs#L21) fixe la version de contenu à 2. [`crates/game_voxel/src/registry.rs · L44–46`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_voxel/src/registry.rs#L44-L46) fixe le plafond de préimage à 4 Mio. Réutiliser [`crates/game_content/src/snapshot.rs · L178–205`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/snapshot.rs#L178-L205) et [`crates/game_content/src/snapshot/tests.rs · L230–262`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/snapshot/tests.rs#L230-L262). Le chargement N8 existe, le cache disque général a été différé dans [`docs/ROADMAP.md · L77`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L77). Le transfert des assets relève du C5 du plan de contenu, distinct du C5 de configuration.

Pour les ressources externes distribuables de D05, proposer un manifeste canonique des ressources, un budget de téléchargement et de décodage, une publication atomique après validation et une politique d’éviction. Rejeter les chemins ambigus et les types non autorisés. N’exécuter aucun module reçu du serveur côté client. Vérifier première connexion, reconnexion à chaud, contenu incomplet, annulation et cache corrompu. Une donnée de simulation obligatoire manquante bloque `Ready`. Documenter les ressources visuelles facultatives.

**Sortie** — Un client neuf rejoint un monde de test avec des packs externes, retrouve le registre du serveur et réutilise les ressources valides. Une migration aller-retour préserve les cellules témoins. **Repli** — restaurer l’ensemble monde, version et packs F09. Ne réutiliser aucun ID.

**Références** — [Factorio, structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html) et [cycle de chargement](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html) illustrent l’ordre de résolution. Les règles exactes de Mossholm viennent de l’ADR 0011.

---

## F06 — Rendu, lumière et végétation

**Après B3 pour B4 · L · phases du monde.** [`crates/game_client/src/terrain/meshing.rs · L1–12`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/meshing.rs#L1-L12) décrit déjà des instantanés de 27 chunks partagés et des tâches de maillage. [`crates/game_client/src/terrain/meshing/queue.rs · L293–325`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_client/src/terrain/meshing/queue.rs#L293-L325) sépare démarrage, collecte et envoi GPU. [`crates/game_content/src/appearance.rs · L17–24`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_content/src/appearance.rs#L17-L24) fixe 256 couches. Un changement de plafond doit considérer les limites demandées au périphérique et le coût mémoire.

### F06-A · Cas visuels de référence

Créer une scène de test fixe avec deux chunks jointifs. Placer un cube orienté, deux demi-formes, une surface découpée par transparence et deux sources lumineuses dont les zones se recouvrent. Conserver caméra, trajectoire, résolution, paramètres, pilote, GPU, profil et ordre de chargement dans le compte rendu.

- **Cubes et dalles.** Comparer à F04-C. La fusion des faces doit conserver couche, UV, rotation, lumière et occlusion ambiante. Distinguer transparence, collision et blocage de la lumière.
- **Textures.** Mesurer les couches après prise en compte des réservations et variantes. Tester la limite exacte puis une couche de trop. Évaluer plusieurs tableaux avant tout changement du format de sommet. Mesurer appels de dessin et mémoire.
- **Fluide et plantes.** Conserver l’eau statique et la décision sur `contains_fluid`. Pour G4, comparer une même végétation de test intégrée au mesh et instanciée sur GPU. Éviter une entité permanente par plante. Ne créer aucune espèce de production.

### F06-B · Test B4 de retrait de lumière

La feuille de route [`docs/ROADMAP.md · L93–97`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L93-L97) prévoit lumière locale des blocs côté client et lumière du ciel côté serveur. Avant une modification réseau, préciser les données qui entrent dans la simulation. Une couche séparée à deux canaux de 4 bits coûterait 32 Kio par chunk de 32³ cellules si elle était dense, hors allocations. C’est une estimation pour comparer des variantes.

Construire sur un petit volume un calcul de référence complet suivant les règles d’atténuation retenues. Après chaque opération, laisser la file incrémentale converger sous budget, puis comparer chaque cellule et chaque canal à la référence. Poser A, poser B à portée de A, retirer A, fermer puis rouvrir le ciel, décharger un voisin et le recharger dans l’ordre inverse. Contrôler que la contribution de B demeure et que la frontière converge. Mesurer le retard et le nombre de reconstructions par chunk.

**Essai visuel** — [`crates/xtask/src/fly_bench.rs · L31–48`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/fly_bench.rs#L31-L48) exige un exécutable avec `debug_remote`. Employer un binaire local de profilage, une fenêtre active et un monde jetable. Exemple à adapter au chemin réel du binaire.

```sh
cargo xtask fly-bench "$GAME_EXE" --seed 12345 --seconds 60 --yaw 0 --pitch -20 --label f06-temoin
cargo xtask fly-bench --compare "$TRACE_AVANT" "$TRACE_APRES"
```

**Sortie** — Aucune différence de surface inexpliquée, convergence lumineuse exacte et validation visuelle du propriétaire. Relever temps d’image p50/p95/p99, triangles, file d’attente, délai avant affichage et mesures GPU disponibles. Signaler les données indisponibles. **Repli** — conserver la représentation précédente tant que la comparaison diverge.

**Références** — [wgpu 30.0.2, Limits](https://docs.rs/wgpu/30.0.2/wgpu/struct.Limits.html) · [0 FPS, propagation de lumière](https://0fps.net/2018/02/21/voxel-lighting/). L’article éclaire le choix d’un prototype. Les règles définitives de lumière restent à décider.

---

## F07 — Génération, déplacement rapide et terrain lointain

**Étude conditionnelle · M pour la preuve de continuité · Caves avant P8.** [`crates/game_server/src/world/generation.rs · L603–619`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/generation.rs#L603-L619) marque une nouvelle zone comme explorée. [`crates/game_server/src/world/save/schedule.rs · L76–91`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save/schedule.rs#L76-L91) organise les checkpoints facultatifs. [`crates/game_server/src/world/acquire.rs · L160–186`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/acquire.rs#L160-L186) décode une sauvegarde et rejoue les modifications ordonnées. Distinguer un chunk vu par le joueur d’un chunk dont la première écriture est confirmée.

### F07-A · Détecter les joints et les changements de générateur

1. Choisir deux seeds fixes et des triplets de chunks autour des limites −33/−32, −1/0 et 31/32 sur chaque axe. Produire dans l’ordre normal, inversé puis avec un nombre différent de travailleurs.
2. Comparer les **mêmes coordonnées globales** entre les exécutions. Deux cellules voisines peuvent légitimement différer. Pour les grottes, vérifier la bande affectée par les sorties anticipées de [`crates/game_worldgen/src/density.rs · L74–89`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_worldgen/src/density.rs#L74-L89) et [`crates/game_worldgen/src/column.rs · L55–68`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_worldgen/src/column.rs#L55-L68) avec une référence sans raccourci sur un petit volume.
3. Enregistrer un monde témoin avec une zone modifiée, une zone explorée confirmée et une zone jamais visitée. Relire [`crates/game_server/src/world/folder/meta.rs · L267–305`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/folder/meta.rs#L267-L305). Vérifier la décision d’ouverture lors d’un changement de snapshot du générateur. Si l’ouverture est interdite, attendre un refus clair. Sinon, prouver la conservation des zones persistées. Expliciter séparément le sort des zones en attente de première écriture lors d’un arrêt brutal.
4. Simuler un déplacement rapide aller-retour sur un monde jetable. Distinguer demandes, démarrages, annulations, tâches terminées trop tard et tâches intégrées. Relever les plafonds [`crates/game_server/src/world/limits.rs · L87–116`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/limits.rs#L87-L116) et la stratégie d’annulation [`crates/game_server/src/world/generation.rs · L344–354`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/generation.rs#L344-L354). Tester un second joueur stationnaire pour détecter la famine.

### F07-B · Décider si le LOD est nécessaire

Comparer sur le même trajet le rendu actuel, le masquage des zones invisibles après Caves et, si nécessaire, des tuiles lointaines calculées côté serveur. Quantifier octets par seconde, mémoire, p99 des images et retard de mise à jour après une modification. Définir invalidation, version des tuiles et transition proche/lointaine. Aucune collision, interaction ou mutation autoritaire sur la représentation distante. Conserver la seed privée.

**Sortie** — Identité des données logiques pour des entrées identiques sur les cibles prévues, absence de trous et stabilité des files. **Repli** — désactiver la variante expérimentale si son bénéfice ne couvre pas son coût ou si la migration menace les mondes existants.

**Références** — [`docs/ROADMAP.md · L95–96`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/ROADMAP.md#L95-L96) et [`crates/game_server/src/world/generation.rs · L8–38`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/generation.rs#L8-L38) sont les sources de la politique locale. [bevy_tasks 0.20.1](https://docs.rs/bevy_tasks/0.20.1/bevy_tasks/) documente les mécanismes de tâches. La capacité du serveur se mesure dans Mossholm.

---

## F08 — Mesurer la capacité après IM-10

**À lancer sur une référence stable · M · ADR 0030 et 0032.** Le rapport historique du 13 décembre contient des résultats après limitation à 64 joueurs visibles. Le plafond de 1 000 reste un objectif de charge. Les essais suivants ont été consignés par le projet sur des étapes différentes et ne constituent pas une nouvelle campagne sur la branche actuelle.

### F08-A · Résultats retrouvés

| Étape | Scénario | Tick p99 | Maximum | Réplication p50 | Verdict publié |
|---|---|---:|---:|---:|---|
| Montée initiale | 10 mixte | 2,04 ms | 3,36 ms | 0,16 ms | PASS |
| Montée initiale | 50 mixte | 4,14 ms | 8,04 ms | 0,69 ms | PASS |
| Montée initiale | 100 mixte | 13,33 ms | 20,16 ms | 3,33 ms | PASS |
| IM-4 à IM-6 | 100 dispersés | 10,36 ms | 50,85 ms | 2,44 ms | FAIL, pic |
| IM-4 à IM-6 | 200 mixtes | 74,90 ms | 136 ms | 24,40 ms | FAIL, bots saturés |
| IM-10 | 200 mixtes | **32,75 ms** | 53,66 ms | 8,42 ms | FAIL, bots saturés |
| IM-10 | 200 groupés | **21,92 ms** | 140,03 ms | 6,63 ms | FAIL, bots saturés |

Sources du tableau · [`research_notes/Server load testing with bots/lt8_runs.md · L103–116`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Server%20load%20testing%20with%20bots/lt8_runs.md#L103-L116) · [`research_notes/Server load testing with bots/lt8_runs.md · L166–185`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Server%20load%20testing%20with%20bots/lt8_runs.md#L166-L185) · [`research_notes/Server load testing with bots/lt8_runs.md · L187–202`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/research_notes/Server%20load%20testing%20with%20bots/lt8_runs.md#L187-L202).

À scénario mixte de 200 bots, les écarts calculés sont **−56,3 %** pour le p99 du tick et **−65,5 %** pour la médiane de réplication, selon `100 × (après / avant − 1)`. Les joueurs reçus par client passent de 187 à 62, pour 189 candidats après IM-10. La mémoire rapportée passe de 261 à 189 Mio. Les deux tests partagent la machine avec des bots saturés. Ils montrent une amélioration observée, sans permettre d’isoler exactement le gain intrinsèque du serveur. Aucun palier à 200, 500 ou 1 000 n’est validé ici.

### F08-B · Reproduire le verdict exact

[`crates/xtask/src/load_test/analysis.rs · L11–14`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/load_test/analysis.rs#L11-L14) et [`crates/xtask/src/load_test/analysis.rs · L195–245`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/load_test/analysis.rs#L195-L245) définissent les seuils inclusifs. [`crates/xtask/src/load_test.rs · L290–307`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/load_test.rs#L290-L307) demande au moins cinq intervalles retenus.

| Mesure | Condition de réussite existante |
|---|---|
| Durée du travail par tick, phase `total` | p99 ≤ 16 000 µs **et** maximum ≤ 33 334 µs |
| Plateau | Au moins 5 lignes après filtrage sur `clients >= bots` et retrait de l’échauffement |
| Connexions | `joined == bots`, `refused == 0`, `failed == 0` |
| Générateur | `thread_failures == 0` et `saturated == false` |
| Base de données | Différence de `db_full_sends` entre première et dernière lignes du plateau égale à zéro |

Les 33,33 ms représentent la période approximative à 30 Hz. Le code teste la phase `total`, distincte de `period` et `lateness`. Le scénario dispersé à 100 échoue malgré un bon p99. La limite existante de 5 lignes est un minimum du programme. Elle ne démontre pas à elle seule une stabilité prolongée.

**Contrôles supplémentaires proposés** — [`crates/xtask/src/load_test/analysis.rs · L117–148`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/load_test/analysis.rs#L117-L148) filtre les lignes puis retire un nombre de lignes d’échauffement. Des baisses de population peuvent donc être invisibles entre deux lignes retenues. Vérifier les intervalles bruts, `dropped_rows`, les temps `t_ms`, les échantillons de `total` et `clamped`. Les lignes sont générées en ticks ([`crates/game_server/src/metrics/file.rs · L243–267`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/metrics/file.rs#L243-L267)). Publier la durée réelle. Conserver le verdict brut et ajouter une colonne « exploitable pour la capacité ». Une série incomplète doit être rejouée.

### F08-C · Campagne minimale proposée

[`crates/xtask/src/load_test.rs · L127–140`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/load_test.rs#L127-L140) génère un monde jetable lié à `127.0.0.1`. [`crates/xtask/src/load_test.rs · L218–248`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/xtask/src/load_test.rs#L218-L248) prépare le profil `profiling` et `game_server/load_test`. Choisir le nombre de threads pour la machine et le maintenir fixe entre comparaisons. Les huit threads reprennent l’ordre de grandeur de la montée historique. Les seeds sont proposées pour la nouvelle campagne.

```sh
cargo xtask load-test --bots 100 --threads 8 --seconds 120 --warmup 30 --seed 42 --world-seed 12345 --label f08-plan --dry-run
cargo xtask load-test --bots 100 --threads 8 --seconds 120 --warmup 30 --seed 42 --world-seed 12345 --label f08-mix-100
cargo xtask load-test --bots 100 --threads 8 --seconds 120 --warmup 30 --seed 42 --world-seed 12345 --label f08-spread-100 --bots-config config/load-test/spread.ron
cargo xtask load-test --bots 200 --threads 8 --seconds 120 --warmup 30 --seed 42 --world-seed 12345 --label f08-mix-200
cargo xtask load-test --bots 200 --threads 8 --seconds 120 --warmup 30 --seed 42 --world-seed 12345 --label f08-crowd-200 --bots-config config/load-test/crowd.ron
cargo xtask load-test --bots 200 --threads 8 --seconds 120 --warmup 30 --seed 42 --world-seed 12345 --label f08-spread-200 --bots-config config/load-test/spread.ron
```

Exécuter séparément. Le mode `--dry-run` affiche un plan. Refaire trois fois chaque scénario retenu en conservant toutes les répétitions. Un échec à 100 déclenche un diagnostic. Les essais à 200 peuvent alors servir à caractériser les limites. Différer 500 et 1 000 jusqu’à validation du palier précédent. Le runner local ne fournit pas de mode distant dans les options examinées. Si les bots saturent, préparer une orchestration distincte sur deux machines du LAN autorisé par le projet, avec paramètres et horloges documentés. Ne modifier aucun garde-fou X1.

Archiver `server.ron`, `server-metrics.jsonl`, `bots-stats.jsonl` et `summary.txt` de `target/load-test/runs/` avec le SHA, l’affinité CPU effective, la configuration des bots et les versions. Pour chaque série, conserver p50, p99, p99,9, maximum, dépassements, retard, charge des bots, durée et volume d’échantillons. Fusionner les effectifs des histogrammes compatibles avant calcul des quantiles. Ne jamais moyenner les p99. Présenter chaque répétition individuellement.

### F08-D · Choisir la prochaine optimisation

- **Foule.** [`crates/game_server/src/player_interest.rs · L48–62`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/player_interest.rs#L48-L62) fixe les valeurs par défaut à 64 cibles, marge 8 et 32 recalculs par tick. [`crates/game_server/src/player_interest/grid.rs · L221–232`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/player_interest/grid.rs#L221-L232) conserve des liens symétriques. À 1 000 joueurs mutuellement candidats, la borne est 499 500 paires, soit 999 000 entrées dirigées. Elle ne donne aucune taille mémoire mesurée. [`crates/game_server/src/player_interest/cap.rs · L134–162`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/player_interest/cap.rs#L134-L162) trie les candidats avant sélection. Mesurer candidats traités, allocations et âge de la file. Tester un classement partiel seulement si ce coût domine, en préservant les égalités et l’hystérésis.
- **Réplication.** Garder le cap à 64 comme témoin. Une expérience à 32 modifie le service rendu. Reporter nombre de joueurs reçus et stabilité visuelle. Étudier IM-9 avec le lissage côté client et `PriorityMap` si la réplication domine encore.
- **Édition et envoi.** Profiler [`crates/game_server/src/intents.rs · L77–118`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/intents.rs#L77-L118), [`crates/game_sim/src/edit.rs · L129–131`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_sim/src/edit.rs#L129-L131) et [`crates/game_server/src/edit.rs · L408–416`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/edit.rs#L408-L416). Un index de proximité physique doit inclure tous les joueurs concernés même hors de la sélection visuelle. [`crates/game_server/src/streaming/stream.rs · L1–20`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/streaming/stream.rs#L1-L20) a déjà fenêtre, débit et limitation. Mesurer séparément la mémoire retenue par le transport.
- **Endurance.** Après des essais courts stables, proposer 2 h de contrôle, puis 24 h et éventuellement 72 h au palier fiable. Alterner charge stable, départs, retours et repos. Séparer la campagne à population variable du verdict automatique de plateau. Surveiller files, mémoire, WAL et retour après repos. Voir F11.

**Sortie** — Déclarer uniquement un palier reproductible sur le matériel et le scénario nommés. **Repli** — revenir aux paramètres témoins si la variante dégrade la latence, la visibilité ou la stabilité.

**Références** — [PriorityMap 0.31.0](https://docs.rs/lightyear_replication/0.31.0/lightyear_replication/prelude/struct.PriorityMap.html) · [Prometheus, agrégation des distributions](https://prometheus.io/docs/practices/histograms/) · [Grafana k6, tests d’endurance](https://grafana.com/docs/k6/latest/testing-guides/test-types/soak-testing/). La méthode d’endurance est transposée au banc de bots existant.

---

## F09 — Restaurer un monde et démontrer la durabilité

**Prioritaire avant toute migration · M · ADR 0006, 0024 et INV-29.** [`crates/game_persistence/src/settings.rs · L8–25`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/settings.rs#L8-L25) et [`crates/game_persistence/src/settings.rs · L55–64`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/settings.rs#L55-L64) donnent le mode `Normal`, un intervalle de checkpoint de 10 s, deux lecteurs, une file de 1 024 et la vérification rapide. [`crates/game_persistence/src/database.rs · L345–358`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/database.rs#L345-L358) configure le writer en WAL. [`crates/game_persistence/Cargo.toml · L18–21`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/Cargo.toml#L18-L21) utilise SQLx avec SQLite embarqué.

### F09-A · Identifier la bibliothèque réellement utilisée

Relever ces informations sur la connexion du processus de test. Un utilitaire SQLite installé séparément peut utiliser une autre bibliothèque. Les requêtes suivantes lisent la configuration.

```sql
SELECT sqlite_version(), sqlite_source_id();
PRAGMA journal_mode;
PRAGMA synchronous;
PRAGMA page_size;
```

La documentation SQLite signale une correction rare de réinitialisation WAL à partir de 3.51.3 et deux rétroportages, 3.44.6 et 3.50.7. Relever version et provenance, puis vérifier les conditions d’application avec le responsable de la persistance. Le projet fixe une exigence plus stricte en [`docs/adr/0006-persistence.md · L106`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0006-persistence.md#L106), une bibliothèque embarquée supérieure à 3.51.2. Vérifier ce point même si un correctif a été rétroporté.

Distinguer quatre états de la donnée. Le serveur applique la modification, prépare le journal du tick, reçoit la confirmation de transaction puis bénéficie des garanties de synchronisation choisies. En WAL avec `NORMAL`, une panne électrique peut perdre des commits récents. `FULL` renforce la synchronisation à chaque commit sous réserve du stockage. Une fréquence prévue de 10 s ne garantit aucune borne absolue de perte.

Distinguer aussi le **checkpoint de chunk**, état logique utilisé pour rejouer son journal, du **checkpoint WAL**, transfert interne de pages SQLite. [`crates/game_persistence/src/database.rs · L199–216`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/database.rs#L199-L216) exécute des opérations WAL. [`crates/game_server/src/world/save/schedule.rs · L17–43`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save/schedule.rs#L17-L43) décrit des limites applicatives, dont 64 checkpoints supplémentaires par tick par défaut. Ces deux niveaux méritent des compteurs séparés.

### F09-B · Réutiliser les points d’arrêt existants

[`crates/game_persistence/src/database/tick.rs · L67–84`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/database/tick.rs#L67-L84) insère modifications et checkpoints dans la transaction du tick, avec les données de joueurs et permissions. [`crates/game_persistence/src/failpoints.rs · L24–31`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/failpoints.rs#L24-L31) fournit quatre points précis. Sur une copie jetable, poser un témoin déjà confirmé R, préparer un tick R+1 qui modifie deux chunks et une position de joueur, arrêter uniquement le processus de test au point prévu, puis rouvrir dans un autre processus.

| Point injecté | Attente après crash du processus |
|---|---|
| `tick.edits_written` | R, aucune modification isolée visible |
| `tick.chunks_written` | R, aucun checkpoint partiel visible |
| `tick.before_commit` | R, ensemble précédent cohérent |
| `tick.committed` | R+1 avec toutes les écritures prévues, même si la confirmation en mémoire a été interrompue |

Confirmer l’ordre exact avec [`crates/game_persistence/src/database/tick.rs · L26–65`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_persistence/src/database/tick.rs#L26-L65) et [`crates/game_server/src/world/save/confirm.rs · L31–66`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save/confirm.rs#L31-L66). Répéter avec et sans checkpoint dû. Tester à part une file pleine, une base verrouillée et une erreur d’écriture simulée. Conserver l’ordre du lot reporté. Un arrêt de processus ne reproduit pas une coupure d’alimentation.

### F09-C · Procédure de sauvegarde testable

1. Suivre le choix de [`docs/adr/0006-persistence.md · L107`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0006-persistence.md#L107) et tester `VACUUM INTO` vers un fichier neuf via une connexion intégrée à l’outil de sauvegarde autorisé, hors tick. Comparer à l’API Online Backup uniquement si une copie incrémentale est nécessaire. Pour un contrôle hors ligne, arrêter proprement et confirmer la fermeture des connexions. Synchroniser les métadonnées externes au même point logique. Éviter la copie isolée de `world.sqlite` pendant l’activité WAL.
2. Archiver dans une destination neuve la base cohérente, `world.ron`, les versions et les références exactes des packs nécessaires à la restauration. Relever les empreintes des fichiers. Exclure les verrous temporaires. Vérifier la place disponible avant écriture.
3. Restaurer ailleurs. Vérifier `PRAGMA integrity_check` et `PRAGMA foreign_key_check`, puis ouvrir avec le moteur et comparer les clés, l’état de cellules témoins, les révisions, la position du joueur et la cohérence du générateur. Vérifier un nouveau cycle de sauvegarde et réouverture sur la copie.
4. Comparer `Normal` et `Full` sur un matériel identique. Relever délais de commit, taille du WAL, pages traitées, pression des lecteurs, p99 du tick, refus et retard de confirmation.

**Sortie** — Rapport de restauration réelle dans un dossier distinct et explicitation des pertes possibles. **Repli** — préserver l’original, revenir à la copie cohérente avec ses versions si un contrôle échoue. Ne jamais écraser l’unique copie valide.

**Références** — [SQLite, WAL et correctifs](https://www.sqlite.org/wal.html) · [synchronous](https://www.sqlite.org/pragma.html#pragma_synchronous) · [checkpoint WAL](https://www.sqlite.org/c3ref/wal_checkpoint_v2.html) · [Online Backup](https://www.sqlite.org/backup.html) · [identification de la bibliothèque](https://www.sqlite.org/lang_corefunc.html) · [SQLx 0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/sqlite/struct.SqliteConnectOptions.html).

---

## F10 — Préparer les mods sans déplacer la feuille de route

**Étude différée · L · B5 après I3, scripts en phase 6.** Les contrats techniques peuvent être évalués maintenant. Leur implémentation complète demanderait une décision explicite si elle était anticipée. [`docs/adr/0013-wasmtime-script-runtime-and-component-model.md · L38–52`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0013-wasmtime-script-runtime-and-component-model.md#L38-L52) décrit la direction Wasmtime et WIT côté serveur. [`docs/adr/0013-wasmtime-script-runtime-and-component-model.md · L111–115`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/docs/adr/0013-wasmtime-script-runtime-and-component-model.md#L111-L115) laisse des questions expérimentales ouvertes. Aucun runtime Wasmtime ne figure dans [`Cargo.lock`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/Cargo.lock).

### F10-A · Contrat minimal à examiner

- **État fini.** Garder `BlockId` pour l’état partagé compact. Pour les données individuelles, définir identité du bloc, version de schéma, propriétaire, création, suppression, remplacement et persistance avec la mutation F02. Les données privées restent côté serveur.
- **Réveils.** Commencer par un compteur technique attaché à une position, une échéance en ticks et une annulation. Réutiliser le budget F03. Contrôler qu’un remplacement ne reçoit jamais le réveil de l’ancien bloc. Comparer le rattrapage plafonné à une référence pas à pas. Décider du temps hors ligne, du débordement des ticks et du chargement tardif.
- **Graphes.** Le groupe de connexion existant ne définit aucune topologie persistante. Si un cas réel le demande, comparer graphe explicite et résumés par frontière. Tester fusion de deux groupes puis suppression de leur unique pont à cheval sur deux chunks. Une structure qui fusionne des ensembles ne suffit pas à démontrer leur séparation.

### F10-B · Prototype de script conditionnel

Sélectionner la version LTS encore maintenue au moment du prototype, compatible avec les cibles et le compilateur. Consigner version, fonctionnalités, moteur de compilation et imports WIT. Garder la compilation hors tick. Tester l’API minimale par une lecture autorisée d’un bloc chargé puis une commande de modification validée par le chemin F02. Aucun accès direct au monde ECS ou à la base.

| Ressource | Ce qu’il faut borner et observer |
|---|---|
| Calcul invité | Fuel par appel, cumul par mod et par tick. Vérifier la reproductibilité du point d’interruption. |
| Mémoire | Taille de chaque mémoire, nombre de mémoires, tables, instances, allocations hôte et pic global. |
| Appels hôte | Nombre, volume des paramètres et résultats, cellules lues, coût induit en événements et journaux. |
| Autorisations | Liste d’imports minimale, aucun accès implicite aux fichiers, sockets, horloge ou hasard système. |
| Échec | Rejeter la commande invalide avant publication. Décider de l’atomicité du groupe et de la désactivation du mod sur erreur. |

Comparer un appel vide, une lecture et une modification, puis plusieurs mods au même tick. Tester interruption, dépassement mémoire, import non autorisé et commande devenue obsolète. Conserver des quotas globaux. Une limite par mémoire linéaire autorise potentiellement plusieurs mémoires de cette taille. L’épuisement du fuel ne plafonne pas le coût d’une fonction hôte déjà engagée.

**Sortie future** — Prototype versionné, budget mesuré et reprise sans mutation partielle. Aucun gameplay requis. **Repli** — garder l’exécution désactivée, préserver les données de test versionnées et reprendre l’étude en phase 6.

**Références** — Documentation Wasmtime évolutive sur [les versions](https://docs.wasmtime.dev/stability-release.html), [la sécurité](https://docs.wasmtime.dev/security.html), [le fuel](https://docs.wasmtime.dev/examples-interrupting-wasm.html) et [les limites](https://docs.wasmtime.dev/api/wasmtime/struct.StoreLimitsBuilder.html). Revalider les signatures et le modèle de composants sur la version qui sera retenue.

---

## F11 — Budgets, outils et critères de clôture

**Transversal · S pour les contrôles, M pour l’instrumentation.** Étendre les outils existants uniquement après avoir identifié une donnée manquante. Distinguer une borne de configuration, une mesure réelle et une proposition d’objectif.

### F11-A · Budgets chiffrés et coût marginal

| Ressource | Chiffre établi ou calculé | Comment l’utiliser |
|---|---|---|
| Tick | p99 ≤ 16 ms, maximum ≤ 33,334 ms | Verdict du banc F08. Mesurer aussi la période et le retard. |
| Chunk brut direct | 32³ × 2 octets = 64 Kio | Données des identifiants seules. Ajouter palettes, allocations, copies et messages. |
| Cache et journal | 64 checkpoints optionnels par tick par défaut, seuil global de journal de 100 000 lignes par défaut | [`crates/game_server/src/world/save/schedule.rs · L17–43`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/world/save/schedule.rs#L17-L43). Mesurer les obligations supplémentaires et l’âge du travail restant. |
| Flux par lien | 256 Kio par tick et réserve de 2 Mio par défaut | [`crates/game_server/src/streaming/stream.rs · L40–45`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/streaming/stream.rs#L40-L45). Distinguer débit autorisé, octets envoyés et octets encore retenus. |
| Visibilité | 64 sélectionnés, 32 recalculs par tick par défaut | Compter les candidats parcourus et les délais de convergence. |
| Pack | 4 Mio de préimage du registre, 256 couches de texture | Mesurer le taux d’utilisation avant et après ajout de chaque pack. |
| Simulation par bloc | Zéro parcours global pour faire évoluer le monde au repos | Vérifier les compteurs d’activité avec deux densités de monde. |

**Mesure mémoire proposée.** Établir un palier après échauffement, relever médiane, pic et retour après décharge. Faire varier un facteur par expérience. Calculer `(mémoire B − mémoire A) / (nombre B − nombre A)` quand le dénominateur est positif. Rapporter l’intervalle étudié et les autres variables. Une pente locale ne prédit pas automatiquement le coût à 1 000 joueurs.

| Unité | Comparaison contrôlée | Effet parasite à surveiller |
|---|---|---|
| Joueur | 50 puis 100 au même emplacement et rayon | Nombre de paires candidates et files réseau |
| Chunk | Même population, nombre de chunks résidents différent | Palette, cache compressé, tâches et lecteurs Arc |
| Bloc dynamique | Même monde avec deux densités de données individuelles, une fois B5 ouvert | Minuteurs et mutations en attente |
| Pack | Ajouter un pack technique à la fois, mêmes paramètres graphiques | Textures GPU, alias, empreintes et données partagées |
| Script | Runtime vide puis instances identiques, en phase 6 | Code compilé partagé et mémoire hôte |

[`crates/game_server/src/metrics/file.rs · L519–552`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/metrics/file.rs#L519-L552) expose `private_bytes` via `virtual_memory()`. Selon le commentaire du dépôt, cela désigne le commit privé sous Windows et la taille virtuelle ailleurs. Présenter l’OS et la définition de chaque métrique. Conserver la mémoire résidente séparément. La mémoire virtuelle sous Linux ne mesure pas directement la RAM privée. Une mesure absente conserve le statut « indisponible ».

### F11-B · Endurance et rechargement en développement

Pour chaque séquence d’endurance F08, relever `chunks_loaded`, `chunks_in_flight`, `db_pending`, `db_full_sends`, `interest_queued`, `edits_accepted`, `edits_rejected`, `dropped_rows` et mémoire dans [`crates/game_server/src/metrics/file.rs · L395–431`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/metrics/file.rs#L395-L431). Ajouter la taille du WAL et l’âge de la plus vieille tâche par une mesure séparée si nécessaire. Comparer des fenêtres de repos de durée identique après chaque cycle. Une hausse répétée justifie une investigation. Distinguer cache stabilisé et croissance continue avant de conclure à une fuite.

**Proposition de confort pour les auteurs de packs** — commencer par une commande de validation hors jeu. Étudier ensuite le rechargement d’une texture de même format en mode développement. Construire la ressource en attente, valider, publier ensemble image et métadonnées puis invalider les maillages concernés. Une erreur conserve l’image précédente. Une modification touchant la forme de collision, les IDs, le registre ou le protocole impose un rechargement coordonné du monde tant qu’aucun contrat dynamique n’est validé.

### F11-C · Critères de fin

- **Lot local** — scénario rejoué, test avant/après, limites connues, fichiers touchés listés et repli explicite. Pour le visuel, obtenir la vérification en jeu requise par la feuille de route.
- **Fondations de la phase du monde** — perte de support fiable, formes et rendu vérifiés, versions conservées, reprise contrôlée, limites de performance documentées. Rapprocher ces preuves de chaque ligne de la phase 4, y compris les validations encore ouvertes.
- **Décisions distinctes** — publication Internet sous X1, prise en charge complète des packs distribués, capacité à un palier annoncé et modding scripté en phase 6. L’une de ces preuves ne valide pas les autres.

### Modèle de compte rendu à compléter

```markdown
# Fxx · Objet précis du changement

- SHA initial, état local et SHA final éventuel
- Besoin du moddeur, cas témoin et premier contre-exemple
- Deux options comparées au même scénario et coût de conserver l’existant
- Décision applicable, limite de validité et résultat qui la ferait abandonner
- Statut initial et hypothèse à vérifier
- Chemins, fonctions, appelants, ADR et invariants
- Scénario, données d’entrée et résultat attendu
- Commandes exactes, environnement, options et sources versionnées
- Test avant modification et trace de l’échec
- Décision retenue, alternative écartée et justification
- Fichiers modifiés et conséquences sur les formats
- Résultats après modification et liens vers les mesures brutes
- Critères PASS / FAIL / NON VÉRIFIÉ avec motif pour chaque ligne
- Risques résiduels, restauration et décision restante
```

**Références** — [Grafana k6, endurance](https://grafana.com/docs/k6/latest/testing-guides/test-types/soak-testing/) · [`crates/game_server/src/metrics/histogram.rs · L27–38`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/metrics/histogram.rs#L27-L38) · [`crates/game_server/src/metrics/file.rs · L558–582`](https://github.com/absolutezeroo/mossholm-engine/blob/d59aa75a56c9064001c894bb8d775d78c0b84513/crates/game_server/src/metrics/file.rs#L558-L582). Les durées et méthodes de comparaison proposées sont à adapter au matériel. Aucun plafond absolu de RAM, de VRAM ou de FPS n’a été inventé.


---

## F12 — Vérifier les outils et conserver les décisions

### F12.1 · Premier lot à confier à un agent

**Périmètre.** Faire une première passe en lecture seule sur O01 et O02. Chercher les fonctions et rapports déjà disponibles sur la révision courante. Identifier le premier renseignement impossible à obtenir et le lieu exact où il faudrait le capter. Réutiliser la dalle de D01 et les tests de F04.

| Cas | Observation à produire | Résultat insuffisant |
|---|---|---|
| Pack valide, puis texture manquante | Rapport des états, identités, textures et origine de l’erreur, sans écriture de monde | Message générique sans ressource ni définition fautive |
| Deux packs concurrents | Ordre de chargement, définition active, raison de la résolution ou du refus | Afficher uniquement le nom du dernier pack lu |
| Dalle et appui partiel | État, face locale et mondiale, masque requis, masque offert, première zone manquante | Déduire l’appui du seul drapeau de solidité |
| État changé entre clic et confirmation | Cible, destination, séquence et révisions réellement observées | Présenter une hypothèse du client comme un motif confirmé |
| Diagnostic désactivé | Même scénario, mêmes écritures et mêmes décisions. Mesurer coût et allocations avant et après | Présumer que la collecte est gratuite |

Les tests d’acceptation des autres outils se trouvent dans D12.2 et D12.4. Pour chaque essai, joindre la révision, le scénario, la commande réellement utilisée, le résultat, les limites et la méthode de retour en arrière. Indiquer « non vérifié » si le moteur n’a pas été exécuté.

### F12.2 · Conserver une trace entre deux versions

La V3.1 complète la V3 du 16 décembre. Elle conserve ses lignes dans l’ordre et restitue les neuf entrées de la V1. La V1 et la V2 restent consultables comme documents historiques. Les priorités et formulations antérieures ne sont pas toutes réintroduites comme directives actuelles. En particulier, pour les sauvegardes, suivre F09 et les décisions du dépôt.

Dans l’archive, ouvrir `CONTINUITE.md` et exécuter `python3 verifier.py` depuis le dossier extrait. Pour relire une révision ultérieure, lancer `python3 verifier.py chemin/vers/nouvel_audit.md` depuis une copie intacte de la V3.1. Le premier contrôle examine le dossier livré. Le second contrôle recherche aussi les lignes de la V3.1 dans le nouveau texte, dans le même ordre.

Une reformulation ou un déplacement peut justifier une alerte. Examiner le passage et indiquer son nouvel emplacement ou le motif du retrait dans le registre des changements. Une contradiction introduite par un ajout peut passer ce contrôle. La cohérence des recommandations demande aussi une relecture. Le script ne modifie aucun fichier.
