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
