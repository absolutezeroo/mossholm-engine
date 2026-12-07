---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Design génération procédurale voxel.md`, notes `research_notes/Design génération procédurale voxel/rivers_trees_kniberg.md` et `water_caves_erosion.md`)
---

# ADR-0016 : Carte globale grossière calculée au démarrage du serveur, entrée en lecture seule de la génération des chunks

> Décision de l'utilisateur le 2026-12-07 : **oui** à la passe globale (étape R0 du plan du rapport). Statut laissé à « Proposé » : à passer en « Accepté » après relecture. Amende l'ADR 0015.

## Contexte et problème

Des rivières qui descendent toujours vers la mer et se rejoignent sont un phénomène **global** : le débit en un point dépend de la pluie tombée loin en amont. Le bruit seul ne le donne pas (Red Blob Games ; Veloren, *This Week In Veloren 43*). L'ADR 0015 a écarté toute pré-passe globale, parce qu'elle « contredirait un chunk = une fonction pure ». Or le monde est **borné** : X, Z ∈ [−32 768, 32 768), soit 65 536 blocs par axe (ADR 0005). Une grille grossière sur tout le monde devient donc abordable. La même grille porterait aussi les grands lieux (villes, entrées de donjons, repères) et la vue lointaine. Il faut fixer son contrat : entrées, algorithme, déterminisme, persistance, consommateurs, et ce qu'elle change à l'ADR 0015.

## Facteurs de décision

- Rivières qui coulent vers l'aval, avec des confluences garanties, et des lacs d'altitude.
- La génération des chunks reste parallèle, indépendante de l'ordre, et testable sans App Bevy.
- Coût au démarrage du serveur (temps, mémoire) acceptable pour un développeur solo qui relance souvent.
- Déterminisme sous Windows et Linux, et stabilité d'un monde existant face à une mise à jour du binaire.
- Une seule structure qui sert les rivières, les grands lieux et la vue lointaine.

## Options envisagées

1. **Ne rien ajouter : vallées de bruit seulement** (pli PV de l'étape C2, comme Minecraft et Tectonic).
2. **Graphe de rivières vectoriel par région, sans hauteurs** (TerraFirmaCraft, ReTerraForged), mis en cache par région.
3. **Carte globale grossière calculée au démarrage du serveur**, avec remplissage des dépressions et routage (modèle Luanti `mapgen_rivers`), persistée sur disque.
4. Érosion complète à la Veloren (100 itérations implicites), précalculée hors ligne et livrée comme asset.

## Décision

Option retenue : **3**. C'est la seule qui garantit l'écoulement vers l'aval sur notre monde borné, pour un coût de démarrage estimé à quelques secondes.

**Contrat.**
- La carte est une **fonction pure** de (seed, réglages de génération, version de l'algorithme) : `GlobalMap::compute` *(prévu)*, dans `game_worldgen`, sans I/O ni horloge.
- Un chunk devient une fonction pure de **(seed, position, contenu, carte globale)**, au lieu de (seed, position, contenu). Le générateur reçoit la carte par `Arc<GlobalMap>` *(prévu)* et ne la lit qu'en **lecture seule**. Chaque chunk reste indépendant des autres : ordre de génération et parallélisme sont inchangés.
- La carte est calculée **au démarrage du serveur**, avant l'ouverture du socket, jamais dans un système du tick (INV-09). Elle n'est **jamais** recalculée sous un monde existant (voir Persistance).

**Grille.**
- Un nœud pour 64 blocs : 1 024 × 1 024 = 1,05 M nœuds sur tout le monde. Passage à un nœud pour 32 blocs (2 048², 4,2 M nœuds) plus tard, si le bench le permet et si les rivières le demandent.
- La résolution fait partie des réglages, donc de la clé de la carte. Les tests utilisent une étendue réduite, pour ne pas calculer 1 M nœuds par test.

**Algorithme, déterministe de bout en bout.**
1. **Hauteurs entières** : à chaque nœud, la hauteur de surface préliminaire (splines climatiques, sans densité 3D), arrondie au bloc. C'est le seul endroit où interviennent des flottants, avec les règles de l'ADR 0015. Tout ce qui suit est en entiers.
2. **Remplissage des dépressions par priority-flood**. La file est amorcée par les nœuds sous le niveau de la mer et par le bord du monde. Sa clé est le couple (hauteur, index du nœud) : elle est unique, donc l'ordre de sortie est total, y compris avec un `BinaryHeap`, qui n'est pas stable. Un nœud rempli au-dessus de sa hauteur appartient à un **lac**, dont le niveau d'eau est la hauteur remplie.
3. **Récepteurs D8** : chaque nœud s'écoule vers le voisin (parmi 8) **strictement plus bas** de plus forte pente sur la surface remplie, les égalités étant départagées par l'index. Un nœud sans voisin plus bas (plat d'un lac rempli) prend pour récepteur le nœud depuis lequel le priority-flood l'a atteint : il pointe vers l'exutoire.
4. **Accumulation de flux** : surface drainée en nombre de nœuds (`u32`), cumulée dans l'ordre inverse de sortie du priority-flood. Les hauteurs remplies sortent de la file dans l'ordre croissant et chaque récepteur sort avant ses donneurs : cet ordre inverse va donc de l'amont vers l'aval.
5. **Rivières** : arêtes nœud → récepteur dont l'accumulation dépasse un bassin minimal (réglage, comme le `min_catchment` de `mapgen_rivers`). Largeur `W = a·√A`, plafonnée (`mapgen_rivers` : `p = 0,5`), calculée par racine entière.
- Pas d'itération de `HashMap`, pas de RNG à état. Le hasard (méandres) vient du splitmix64 du crate, salé par nom.
- Pas d'érosion simulée en v1. Quelques itérations à la `mapgen_rivers` (diffusion, érosion) pourront s'ajouter plus tard, comme nouvelle version de l'algorithme, si le bench le permet.

**Usage par chunk (lecture seule).**
- **Rivières** (étape R2) : les arêtes deviennent des polylignes, subdivisées à la TerraFirmaCraft (4 bissections par point milieu, déplacement de ±5 à 20 %, décalage tiré par hash) et indexées par partitions de 384 blocs. Chaque colonne mesure sa distance aux segments proches et applique un **profil de creusement à la ReTerraForged** : vallée, berges et lit concentriques, d'alpha `1 − d²/w²`. Ce profil ne fait **que baisser** le terrain.
- **Niveau d'eau par colonne**, tiré des lacs et des rivières : il donne les lacs d'altitude. L'eau elle-même relève de l'ADR 0017.
- **Grands lieux** (étape P2) : posés une fois sur la carte (maximum local de hauteur, distance aux autres), stockés avec elle, indexés par le serveur.
- **Vue lointaine** (étape L1) : tuiles basse résolution dérivées de la carte. Leur envoi au client est un **ADR séparé**, avec `PROTOCOL_VERSION` + 1 (INV-06).

**Serveur seulement.** `game_worldgen` calcule la carte, `game_server` l'exécute, la persiste et la charge. Le client ne reçoit **jamais** la carte entière : elle révélerait les lieux et ne lui sert à rien, puisqu'il ne régénère rien (ADR 0015). Il recevra au plus des tuiles dérivées, bornées (ADR à venir).

**Persistance.**
- Fichier dans le dossier de données du monde, écrit et lu par `game_server` hors du tick. En-tête : magie, `GLOBAL_MAP_FORMAT_VERSION` *(prévu)*, puis la **clé** : seed, version et hash des réglages de génération (`worldgen.ron`, étape W4), version de l'algorithme, résolution. Charge utile compressée (zstd, déjà dans `[workspace.dependencies]`), entiers little-endian.
- La lecture borne la taille déclarée avant d'allouer (même discipline que INV-19) et valide tout, avec une erreur typée.
- Au démarrage : pas de fichier et monde neuf → calcul puis écriture. Fichier avec la même clé → chargement, sans recalcul. Fichier avec une autre clé → **refus de démarrer**, avec un message explicite, car les chunks déjà sauvegardés ont été creusés avec l'ancienne carte. Avant le lancement public, on efface le monde et on recommence.
- La carte persistée fait référence : une dérive flottante future (nouveau binaire, autre OS) ne déplace donc pas les rivières d'un monde existant.

**Coûts estimés, tous extrapolés et non mesurés** (rapport, notes `rivers_trees_kniberg.md`) :
- À 1/64 : ≈ 21 Mo de mémoire de travail (≈ 20 octets par nœud) et 7 à 10 Mo stockés avant compression. À 1/32 : ≈ 84 Mo et 30 à 42 Mo.
- Temps : de l'ordre d'une seconde en Rust pour le remplissage, le routage et l'accumulation, et de 5 à 20 s avec une dizaine d'itérations d'érosion. L'échantillonnage du climat en chaque nœud (≈ 1 M évaluations de colonne) n'a pas été estimé.
- Points de repère publiés : `mapgen_rivers` met « quelques secondes » en Lua pour 1 000² nœuds avec 10 itérations (README GitLab). Veloren compte environ 10 min pour 100 itérations sur 1 024² nœuds (Veloren Book).

> Résumé : dans le contexte d'un monde borné de 65 536² blocs généré par un serveur seul, face à des rivières que le bruit par chunk ne sait pas faire couler, nous choisissons une carte globale grossière (1/64, puis 1/32), calculée en entiers au démarrage à partir de la seed et des réglages, persistée et lue en lecture seule par chaque chunk, pour obtenir des rivières qui descendent, des lacs d'altitude, des grands lieux stables et une base pour la vue lointaine, en acceptant un calcul au démarrage, un fichier versionné de plus et un amendement du contrat de l'ADR 0015.

### Conséquences

- Positif : rivières qui descendent et se rejoignent, lacs d'altitude, grands lieux désignables (quêtes, carte, noms), base de la vue lointaine. Trois problèmes résolus par une seule structure.
- Positif : les chunks restent tirés, parallèles et sans dépendance d'ordre. La carte persistée protège les rivières d'un monde existant d'une dérive flottante.
- Négatif : temps et mémoire au démarrage, à mesurer. Un format de fichier de plus à versionner.
- Négatif : la résolution grossière ne voit pas la densité 3D. Le profil de creusement doit forcer le terrain vers le bas le long des rivières pour que l'eau soit continue, et les méandres sous la maille viennent de la subdivision, pas du terrain.
- Négatif : changer les réglages de génération d'un monde existant n'est plus possible sans repartir de zéro (c'était déjà le cas des chunks persistés).
- **ADR 0015** : « même seed + même contenu = mêmes octets » devient « même seed + même contenu + même carte = mêmes octets », et la phrase « une pré-passe globale contredirait un chunk = une fonction pure » est levée par cet ADR. Une note est ajoutée dans l'ADR 0015.
- Code et agents (à faire par les PR R1, R2 et P2, pas par cet ADR) :
  - `crates/game_worldgen/AGENTS.md` : la carte (hauteurs entières, clé de tri (hauteur, index), aucune I/O) et le nouveau contrat du chunk ;
  - `game_server` : chargement ou calcul au démarrage, refus sur clé différente ;
  - `docs/ARCHITECTURE.md` et `docs/GLOSSARY.md` : mis à jour avec cet ADR.
- Aucun invariant de `docs/INVARIANTS.md` ne change : INV-09 (rien de bloquant dans le tick) et INV-19 (lecture bornée) s'appliquent tels quels.

### Confirmation

- **Golden du hash de la carte** (insta, revue humaine, INV-15) sur une seed fixe et une étendue réduite, exécuté sous Linux **et** Windows. Le job Windows touche `.github/workflows/` et demande ton accord (point déjà ouvert par l'ADR 0015).
- Proptest sur des cartes aléatoires de petite taille : chaque nœud atteint la mer ou le bord en suivant ses récepteurs, sans cycle ; la hauteur remplie ne remonte jamais vers l'aval ; l'accumulation d'un nœud est supérieure à celle de chacun de ses donneurs.
- Test : calcul, écriture, relecture, puis même hash ; une clé différente donne un refus typé.
- Test d'ordre-indépendance des chunks inchangé, avec une carte fournie.
- Bench divan à 1 024² et 2 048² nœuds : temps et mémoire.
- À remettre en cause si le calcul dépasse environ 30 s ou 200 Mo à 1/64 sur la machine de développement (seuil proposé, à confirmer), ou si les rivières à la maille de 64 blocs restent illisibles malgré la subdivision.

## Avantages et inconvénients des options

### 1. Vallées de bruit seulement
- Pour : aucun coût, purement par colonne, déjà prévu à l'étape C2.
- Contre : l'eau reste au niveau de la mer et ne coule pas. Les rivières s'arrêtent net dans l'intérieur ou font des boucles (minecraft.wiki, *River*). Pas de lacs d'altitude, et rien pour les grands lieux ni la vue lointaine.

### 2. Graphe vectoriel par région
- Pour : pas de passe globale, cache par région, fonctionne aussi dans un monde infini.
- Contre : ignore les hauteurs (la distance à l'océan sert de pente). Il faut creuser le terrain pour qu'il colle, sans garantie d'écoulement vers l'aval sur un terrain à densité 3D. Les grands lieux et la vue lointaine resteraient à faire séparément.

### 3. Carte globale grossière au démarrage
- Pour : écoulement vers l'aval et confluences garantis, une seule structure pour trois besoins, monde borné déjà acquis.
- Contre : calcul au démarrage, fichier versionné, contrat de l'ADR 0015 amendé.

### 4. Érosion complète à la Veloren
- Pour : le relief le plus réaliste.
- Contre : environ 10 min pour 1 M nœuds d'après le Veloren Book (≈ 40 min à 4 M nœuds, extrapolé). Hors de portée au démarrage, et un asset précalculé lierait le monde à un binaire de données.

## Points à confirmer et références

- **Mesures** : temps et mémoire réels (bench R1) ; coût de l'échantillonnage du climat en chaque nœud ; taille compressée du fichier.
- Amorçage du priority-flood : nœuds sous le niveau de la mer **et** bord du monde. Une dépression intérieure sous la mer devient alors une mer, ce qui est cohérent avec la règle d'eau de l'étape E1. À valider sur l'outil de carte.
- Forme des bords du monde (océan imposé sur une marge, comme la marge de 2 000 nœuds de `mapgen_rivers`, ou non) : à trancher avec l'outil de carte.
- Fichier ou base de données (ADR 0006) pour la carte : fichier d'abord. Le passage en base ne change pas le contrat.
- Itérations d'érosion : non prévues en v1, à reconsidérer après le bench.
- Les unités des largeurs de TerraFirmaCraft sont supposées en blocs (non vérifié, notes `rivers_trees_kniberg.md`).
- Sources (lues par les notes le 2026-12-07) : `mapgen_rivers` (GitLab : README, `settingtypes.txt`, `pregenerate.lua`, `polygons.lua` ; ContentDB) ; Veloren (`erosion.rs`, `sim/mod.rs`, Veloren Book) ; TerraFirmaCraft (`River.java`, `MidpointFractal.java`, `RiverEdge.java`, `AddRiversAndLakes.java`, `Units.java`) ; ReTerraForged (`RiverPopulator.java`, `BaseRiverGenerator.java`) ; Red Blob Games, *rivers* ; Cordonnier, Bovy et Braun (2019), cité par le README de `mapgen_rivers`, non lu directement.
