# Glossaire

Termes du projet, expliqués en français. La colonne « Repère C#/.NET » propose une analogie pour quelqu'un qui vient de C# et d'Orleans. C'est une analogie, pas une équivalence.
Quand un nouveau terme apparaît dans le code ou un ADR, ajoute-le ici.

## Simulation et temps

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **Tick** | Un pas de simulation du serveur. À 30 Hz (ADR 0002), un tick dure environ 33,3 ms. Représenté par le newtype `Tick(u32)`. Tout ce qui est daté dans le jeu l'est en ticks. | Un `Update()` à pas fixe, comme `FixedUpdate` dans Unity. |
| **TPS** | Ticks par seconde : la fréquence de simulation (30 proposé). À distinguer de la fréquence d'envoi réseau et des FPS du client. | — |
| **Pas fixe** (*fixed timestep*) | La simulation avance toujours du même `dt`, quel que soit le temps réel écoulé. C'est une condition du déterminisme. Dans Bevy : schedule `FixedUpdate`, ressource `Time<Fixed>`. | Une boucle avec un `dt` constant au lieu de `Stopwatch.Elapsed`. |
| **Déterminisme** | Même état de départ + mêmes inputs + même seed = même état d'arrivée, bit pour bit. Indispensable pour la prédiction, le rejeu et des tests stables. | — |
| **TiDi** (*Time Dilation*) | Technique d'EVE Online : sous forte charge, le serveur ralentit le temps du jeu au lieu de perdre des ticks. Option de secours envisagée. | — |
| **Virgule fixe** / **sub-block** | Représentation d'un nombre fractionnaire par un entier à échelle fixe. Dans `game_sim`, positions et vitesses sont des `i32` en 1/4096 de bloc (`SubBlockPos`, `SUB_BLOCK_SHIFT = 12`, ADR 0007) : `>> 12` donne le bloc, en arrondissant vers −∞. Calcul exact et identique sur toute plateforme. | Comme stocker des montants en centimes dans un `long` au lieu d'un `double`. |
| **Q16** | Facteur en virgule fixe multiplié par 65 536 (traînée, élan, 1/√2). `(v * f) >> 16` applique le facteur, calculé en `i64` pour éviter le débordement. | — |
| **Fonction transcendante** | `sin`, `cos`, `atan2`, `powf`, `exp`… Leur résultat flottant dépend de la libm de la plateforme : interdites dans `game_sim` (INV-05), remplacées par une table de sinus entière. | `Math.Sin` qui ne donnerait pas le même dernier bit sur x64 et ARM. |
| **Front** (*edge*) | Passage d'un bouton de relâché à appuyé entre deux ticks. La simulation le calcule en comparant l'input du tick au `prev_buttons` de l'état, si bien qu'un input perdu ou dupliqué ne crée pas de saut fantôme. | — |
| **Coyote time** / **tampon de saut** | Aides de ressenti : sauter quelques ticks après avoir quitté le bord, ou appuyer un peu avant d'atterrir. Ce sont des compteurs en ticks dans l'état simulé, jamais des minuteries. | — |
| **`LocalTimeline`** | Ressource de lightyear qui porte **le** tick quand le réseau est branché. Elle avance en `FixedFirst`, y compris pendant un rollback, et peut sauter de plusieurs ticks lors d'une resynchronisation d'horloge. `game_net` en recopie la valeur dans `game_sim::Tick` (ADR 0002). Ses réglages en ticks sont pensés pour 60 Hz : à 30 Hz, ils durent deux fois plus longtemps. | — |

## Autorité, réseau et netcode

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **Serveur autoritaire** | Seul le serveur décide de l'état du monde. Les clients sont des « spectateurs privilégiés » qui envoient des intentions. | Le grain Orleans est la source de vérité, le client ne fait qu'appeler ses méthodes. |
| **Intention** (*intent*) | Demande d'action envoyée par le client (« casser le bloc en (x,y,z) avec l'outil du slot 3 »). Le serveur la valide ou la rejette. Jamais un résultat (« le bloc est cassé, j'ai gagné 1 pierre »). | Un appel de méthode de grain avec validation, plutôt qu'un `SetState()`. |
| **Input** | État des commandes du joueur pour un tick (direction, saut, visée), numéroté par tick, envoyé sur un channel non fiable et redondant. Pour le mouvement : `MoveInput { yaw: u16, buttons: u8 }` (`game_protocol`), où toute combinaison de bits est valide. | — |
| **Prédiction client** | Le client applique tout de suite ses propres inputs avec le code de `game_sim`, sans attendre le serveur, pour masquer la latence. Seul le joueur local est prédit. | Une mise à jour optimiste de l'UI. |
| **Réconciliation** | À la réception de l'état serveur pour le tick N, le client repart de cet état et rejoue ses inputs non encore acquittés (N+1…). Si la prédiction était juste, rien ne bouge. | Un rebase des opérations locales sur la version serveur. |
| **Rollback** | Revenir à un état passé puis re-simuler jusqu'au présent. C'est le mécanisme de la réconciliation (lightyear le fournit). | — |
| **Misprediction** / correction | Écart entre la prédiction et l'état serveur. Fréquente, c'est le signe d'un non-déterminisme ou d'une logique serveur seule mal placée. Les corrections visibles s'appellent du *rubber-banding*. | — |
| **Interpolation** | Les entités distantes sont affichées un peu dans le passé (1 ou 2 snapshots de retard), en interpolant entre deux états reçus, pour un mouvement fluide. | — |
| **Extrapolation** | Prolonger le mouvement au-delà du dernier état reçu. On l'évite autant que possible, car elle se trompe souvent. | — |
| **Lag compensation** | Pour valider un tir ou un coup, le serveur « rembobine » les autres entités au moment que voyait le client, dans une fenêtre plafonnée. | — |
| **Jitter buffer** | Petit tampon (quelques ticks) qui absorbe l'irrégularité d'arrivée des paquets. | — |
| **RTT** | *Round-trip time* : aller-retour réseau en ms. | `ping`. |
| **Snapshot** | État complet (ou partiel) d'un ensemble d'entités à un tick donné. | — |
| **Delta** / réplication par changements | N'envoyer que ce qui a changé depuis le dernier état acquitté par le client. | — |
| **Quantification** | Réduire la précision avant l'envoi (position en virgule fixe 1/4096 de bloc, angle sur 16 bits, ADR 0007) pour gagner de la bande passante. Le serveur simule sur les valeurs quantifiées pour rester cohérent avec le client. | — |
| **Priority accumulator** | Chaque entité accumule de la priorité à chaque tick. On envoie celles qui ont le plus de priorité tant que le budget d'octets le permet, puis on remet leur compteur à zéro. Aucune entité n'est oubliée longtemps. | — |
| **Channel** | Voie logique d'une connexion, avec sa fiabilité et sa priorité. Carte actuelle (ADR 0003) : inputs, pré-jeu, `World`, intentions client, plus la réplication d'entités. Un enum de messages par couple (channel, sens). | Plusieurs files de messages avec des garanties différentes. |
| **Handshake** | Échange initial : jeton de connexion, puis `PROTOCOL_VERSION` (porté par le `protocol_id` de netcode), puis le hash de contenu (ADR 0012). Une version différente entraîne un rejet avant la connexion. | — |
| **Pré-jeu** / **`Session`** | Phase entre la connexion et l'entrée en jeu, gérée par notre propre composant `Session` (lightyear n'en a pas) : annonce du hash de contenu, instantané du registre si besoin, puis `Ready`. Le serveur ne crée l'entité joueur et n'envoie de chunks qu'après `Ready` (ADR 0012). | Un état « en cours d'authentification » avant d'ouvrir la session applicative. |
| **Barrière X1** | Règle de déploiement : aucun serveur joignable hors de la machine ou du réseau local tant que lightyear n'inclut pas ses correctifs de sécurité (#1808, #1812, #1818). Étape X1 du plan (INV-20, ADR 0003). | Un *go/no-go* de mise en production. |
| **Channel `World`** | Channel serveur → client, fiable ordonné, de priorité basse, qui porte données de chunk, déchargements, changements de bloc et accusés d'édition. Une seule file : le client ne voit jamais une édition avant son chunk (ADR 0014). | — |
| **Streaming poussé** | Le serveur choisit seul les chunks qu'il envoie, du plus proche au plus lointain ; le client ne demande jamais un chunk (INV-18). L'inverse, *tiré*, laisse le client demander (Veloren). | Un flux serveur (*server push*) plutôt que des requêtes du client. |
| **Fenêtre en vol** | Nombre maximal de chunks envoyés mais pas encore accusés par un client. Le serveur n'envoie plus rien quand elle est pleine : c'est le contrôle de flux du streaming. | Le `MaxDegreeOfParallelism` d'un pipeline, ou une fenêtre TCP. |
| **`ChunkAck`** | Accusé cumulatif du client (« j'ai reçu `count` chunks de plus »). Sert seulement au contrôle de flux (la retransmission relève de lightyear). Borné au nombre de chunks en vol ; l'excédent est compté. | — |
| **`seq` d'édition** / **`EditAck`** | Numéro croissant, local au client, porté par chaque `EditRequest`. Le serveur le renvoie dans `EditAck` (accepté, ou refusé avec le bloc réel) ; le client abandonne alors sa prédiction. | Un identifiant de corrélation requête/réponse. |
| **`BlockChanged`** | Message diffusé aux clients qui ont reçu le chunk : position, nouveau bloc, nouvelle révision du chunk. | — |
| **`PROTOCOL_VERSION`** | Entier incrémenté à chaque changement du format sur le fil. | Version de contrat d'API. |
| **Connect token** | Jeton court, signé, délivré par le service de login après authentification. Le serveur de jeu n'accepte que les connexions qui présentent un jeton valide (modèle netcode.io). | Un JWT à courte durée. |
| **Réplication** | Mécanisme (lightyear / replicon) qui synchronise des composants ECS du serveur vers les clients. | — |
| **Serveur intégré** | Serveur du jeu qui tourne dans le processus du joueur, dans son propre `App` Bevy et son propre thread, relié au client par un transport en mémoire (crossbeam). Le solo passe par lui : même code serveur, même protocole, même prédiction qu'en réseau (ADR 0018). | Un *host* in-process, comme un serveur Kestrel lancé dans l'application de bureau. |
| **Ouvrir au LAN** | Ajouter au serveur intégré un socket UDP lié à l'adresse du réseau local, pour que d'autres joueurs du LAN rejoignent la partie. Interdit au-delà du réseau local avant la barrière X1 (ADR 0018, INV-20). | — |
| **Découverte LAN** | Annonce multicast UDP (groupe `239.255.86.79`, port 45860, TTL 1, toutes les 1,5 s) par laquelle une partie ouverte au LAN apparaît dans la liste des clients voisins. Datagramme borné et versionné, sans secret. | Le *service discovery* d'un réseau local (mDNS/Bonjour). |
| **Clé de session** (netcode) | Clé privée netcode tirée au hasard à chaque lancement du serveur intégré. Le client local s'en sert sans qu'elle quitte le processus ; les joueurs du LAN reçoivent des jetons signés avec elle. Jamais la clé de dev publique. | Une clé de signature éphémère. |
| **Golden test** | Test qui compare les octets encodés d'un message à une référence commitée. S'il change, le format a changé. | Un test d'approbation (*ApprovalTests*). |

## Monde et voxels

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **Voxel / bloc** | Une case du monde. Contenu : un `BlockId` (`u16`), id du type de bloc dans la table nom→id du monde (ADR 0009). | — |
| **Chunk** | Cube de 32×32×32 blocs (ADR 0005). C'est l'unité de stockage, de réseau, de meshing et de persistance. Position : `ChunkPos` (i32, coordonnées monde divisées par 32). | — |
| **`BlockPos` / `LocalPos`** | Position d'un bloc en coordonnées monde (i32) / à l'intérieur de son chunk (0..32). Conversion par `div_euclid`/`rem_euclid` (attention aux négatifs). | — |
| **Palette** | Liste locale à un chunk des `BlockId` présents. Chaque voxel stocke un petit index dans cette liste au lieu du `BlockId` complet. | Une table de dictionnaire + des index, comme un `enum` compact. |
| **Bit-packing** | Stocker chaque index de palette sur juste assez de bits (1, 2, 4, 8…) selon la taille de la palette. | `BitArray`. |
| **Compaction** | Reconstruction de la palette d'un chunk sans les entrées devenues inutiles, à la largeur minimale. Forme canonique : mêmes blocs, mêmes octets. | Un `TrimExcess()` déterministe. |
| **Chunk uniforme** | Chunk rempli d'un seul bloc (air, pierre) : stocké comme une seule valeur. | — |
| **Révision de chunk** | Compteur (`ChunkRevision`, prévu) incrémenté à chaque modification et porté par chaque `BlockChanged`. Il sert à invalider caches et maillages, et à détecter un client désynchronisé : le client attend toujours `révision locale + 1` (ADR 0014). | ETag. |
| **Meshing** | Transformation des voxels d'un chunk en triangles affichables. | — |
| **Face culling** | Ne générer que les faces visibles (voisin transparent ou vide). | — |
| **Greedy meshing** | Fusionner les faces adjacentes identiques en grands quads. *Binary greedy meshing* : variante très rapide à base de masques de bits. | — |
| **AO** (*ambient occlusion*) | Assombrissement des coins et des creux. Pour les voxels, il est calculé par sommet à partir de 3 voisins (formule 0fps, 4 niveaux). | — |
| **Remesh** | Recalculer le maillage d'un chunk après une modification. Une édition en bordure oblige à remailler aussi les voisins (jusqu'à 7 en coin). | — |
| **Chunk rembourré** (*padded*) | Copie du chunk avec une bordure d'un bloc prise chez les voisins (34³), nécessaire pour l'AO et le culling aux bords. | — |
| **LOD** | *Level of detail* : version simplifiée des chunks lointains. | — |
| **AOI** (*Area of Interest*) | Zone autour d'un joueur dans laquelle il reçoit les entités et les chunks. Pour les chunks : un cylindre d'intérêt (ADR 0014). Pour les entités : visibilité par distance. | Filtre d'abonnement (*pub/sub*). |
| **Cylindre d'intérêt** | Forme de l'AOI des chunks : rayon horizontal `R`, demi-hauteur `H < R` (en chunks), coupé aux bornes du monde. Recalculé seulement quand le joueur change de chunk. | — |
| **Hystérésis** | Écart entre le seuil de chargement et celui de déchargement (charger à `R`, décharger au-delà de `R + 2`), pour qu'un joueur qui longe une bordure ne provoque pas d'allers-retours. | Le *debounce* d'un événement. |
| **Région** | Cellule grossière de la grille spatiale (par exemple 512 blocs) qui sert à suivre quelles entités sont près de qui. | — |
| **Distance de vue / de simulation** | Ce qui est envoyé au client / ce qui est simulé par le serveur. Ce sont deux réglages distincts. | — |
| **Worldgen** | Génération procédurale du terrain à partir d'une seed (bruit, biomes, grottes, structures). Elle est faite côté serveur seulement, hors du tick, par le crate pur `game_worldgen` (ADR 0015). Contrat : même seed + même contenu = mêmes octets. | — |
| **Climat** | Valeurs de bruit 2D par colonne (continentalness, érosion, température, humidité) qui pilotent la forme du terrain et le choix du biome. | — |
| **Biome** | Type de région choisi par le point climatique le plus proche (diagramme de Voronoi). Il ne choisit que les couches de surface ; la forme du terrain reste continue aux frontières. | — |
| **Spline** | Courbe définie par des points de contrôle (ici en Hermite cubique) qui transforme une valeur de climat en hauteur cible ou en facteur d'écrasement. Ses points sont des données du pack. | Une courbe d'animation à clés. |
| **Densité** | Champ 3D : un voxel est solide si la densité y est positive. Permet surplombs et falaises. Évaluée sur un treillis grossier (4×8×4) puis interpolée. | — |
| **Sortie anticipée** | Le générateur renvoie directement un chunk uniforme (air au-dessus de la surface maximale de la colonne, pierre sous la minimale) sans évaluer de bruit 3D. | Un *early return*. |
| **Feature tirée** | Objet de décor (arbre, rocher) placé sans dépendre de l'ordre de génération : chaque chunk recalcule les candidats des cellules voisines (hash de la seed, du nom de la feature et de la cellule) et n'écrit que ses propres voxels. | Une fonction pure appelée par chaque consommateur, plutôt qu'un événement poussé. |
| **Carte globale** (grossière) | Grille d'un nœud pour 64 blocs (1 024² nœuds) sur tout le monde borné, calculée une fois au démarrage du serveur à partir de la seed et des réglages, persistée, puis lue en lecture seule par chaque chunk : rivières, lacs, grands lieux, plus tard vue lointaine (ADR 0016). Jamais envoyée en entier au client. | Un cache calculé au démarrage, versionné par sa clé. |
| **Priority-flood** | Remplissage des dépressions d'une grille de hauteurs : on part des exutoires (mer, bord du monde) et on sort les nœuds d'une file de priorité par hauteur croissante ; un nœud plus bas que celui qui l'atteint est relevé à sa hauteur. Les nœuds relevés forment les lacs. Clé (hauteur, index) pour un ordre unique. | Un Dijkstra sur les hauteurs. |
| **D8** / **récepteur** | Routage de l'eau : chaque nœud s'écoule vers un seul de ses 8 voisins, le plus bas en pente, appelé son récepteur. Les rivières se rejoignent mais ne se séparent jamais. | Un pointeur `parent` dans un arbre. |
| **Accumulation de flux** | Pour chaque nœud, la surface (en nœuds) qui s'écoule à travers lui, cumulée de l'amont vers l'aval le long des récepteurs. Au-delà d'un seuil, le nœud porte une rivière, dont la largeur croît avec la racine de cette surface. | Un `Aggregate` sur un arbre, des feuilles vers la racine. |
| **Profil de creusement** | Abaissement du terrain autour d'une rivière, selon la distance au tracé : vallée, berges puis lit, chacun d'alpha `1 − d²/w²` (modèle ReTerraForged). Il ne fait que baisser le terrain. | — |
| **Eau statique** | Bloc `core:water` posé par la génération seule (mer, lacs, rivières) et qui ne coule jamais. Non solide, traversé par la visée, rendu translucide, ni cassable ni plaçable (ADR 0017). | — |
| **Teinte** / **canal de teinte** | Couleur qui multiplie la couleur de base d'un bloc selon le biome. Un bloc déclare un canal (`grass`, `foliage`, `water`, `dry_foliage` ou aucun) et, au besoin, les faces teintées (`top`) ; le biome donne la couleur de chaque canal dans `tints.ron` (ADR 0019). | Une variable de thème appliquée à un style de base. |
| **`BiomeId`** / **plan de biomes** | Index d'un biome dans la table de teintes reçue par le client ; jamais persisté. Le plan de biomes : les 32 × 32 `BiomeId` d'une colonne de chunks, à palette, joint à chaque `ChunkData`. | — |
| **Carte de couleurs** (*colormap*) | Texture qui donne une couleur selon le climat (température, humidité), comme `grass.png` de Minecraft. Chez nous, outil d'auteur facultatif converti en table au chargement ; rien sur le fil. | — |
| **Fondu de biome** (*biome blend*) | Moyenne des couleurs de teinte sur un carré de (2r + 1)² colonnes autour de chaque point, pour des frontières de biome progressives. Calculé par le client une fois par colonne (flou en boîte séparable), r réglable en option de qualité. | Un flou gaussien/boîte sur une image. |
| **Treillis de coins** | Grille 33 × 33 des couleurs fondues aux coins des blocs d'une colonne : chaque sommet du maillage y lit sa teinte, et deux colonnes voisines calculent les mêmes valeurs sur leur bord commun, d'où l'absence de couture. | — |
| **Golden de chunk** | Hash des octets de chunks générés à des positions fixes, figé en snapshot insta et vérifié en CI : il détecte toute dérive du générateur (code, flottants, plateforme). | Un test d'approbation. |
| **Zone / instance / shard / layer** | Découpages du monde ou des joueurs entre processus ou copies : zone fixe par processus, instance (donjon privé), shard/layer (copie d'une zone surchargée). | Partitionnement de silos. |
| **AABB** | *Axis-aligned bounding box* : boîte alignée sur les axes, décrite par un min et un max. Le joueur est une AABB de 0,6 × 1,8 × 0,6 bloc. Max exclusif : la dernière cellule couverte par un max `m` est `(m - 1) >> 12`. | `Rectangle` en 3D. |
| **Contrôleur cinématique** / **balayage par axe** | Mouvement calculé à la main, sans moteur physique (ADR 0008) : le déplacement de l'AABB est réduit contre les blocs solides un axe à la fois (Y, puis l'horizontal dominant, puis l'autre). Seule la composante bloquée s'annule, d'où le glissement le long des murs. Dans un chunk non chargé, l'entité est **gelée**. | — |

## Contenu et mods

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **Pack** | Dossier `content/<id>/` de contenu : un manifeste `pack.ron` et des fichiers de définitions RON (blocs, plus tard objets, recettes), éventuellement des scripts serveur (ADR 0011). Le jeu de base est le pack **`core`**, chargé par le même code que les mods. | Un paquet NuGet de contenu. |
| **Manifeste** (`pack.ron`) | Fiche d'un pack : `id` (qui sert de namespace), `version` semver, `name`, `depends`, `optional_depends`, `api_version`. | Le `.csproj`/`.nuspec` d'un paquet. |
| **Nom namespacé** | Identité stable d'un bloc ou d'un objet : `namespace:path` (`core:stone`), parties en `[a-z0-9_]`, namespace = id du pack. C'est ce qui est écrit dans les fichiers et en base SQL. | Un nom de type pleinement qualifié. |
| **Registre de blocs** | `BlockRegistry` (`game_voxel`) : tables plates indexées par `BlockId` (nom, drapeaux, couleur), construites au chargement puis immuables. | Un dictionnaire en lecture seule chargé au démarrage. |
| **Drapeaux de bloc** | `BlockFlags(u8)` : `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, et `LIQUID` *(prévu, ADR 0017)* pour l'eau. Seule chose que `game_sim` et le mesher lisent d'un bloc. | Un `[Flags] enum`. |
| **Table d'ids du monde** | Table nom→id persistée par monde (`block_names`), en ajout seulement : un nom garde son id pour toujours, un id n'est jamais réutilisé, `core:air` = 0. Ses ids **sont** les `BlockId` (ADR 0009). | Une table de clés de substitution en `IDENTITY` jamais réutilisées. |
| **Bloc inconnu** (substitut) | Définition donnée à un nom de la table dont le pack a disparu : solide, opaque, ni cassable ni plaçable, magenta, même nom et même id. Remettre le pack restaure le bloc. | — |
| **Alias** | Redirection `"ancien:nom" -> "nouveau:nom"` pour renommer un bloc sans changer son id (prévu). | `[TypeForwardedTo]`. |
| **Surcharge** | Redéfinition entière d'un nom d'un autre pack, permise seulement avec une dépendance dure sur ce pack ; le dernier pack chargé gagne (ADR 0011). | — |
| **Ordre de chargement** | Tri topologique des packs selon leurs dépendances, départagé par l'id du pack : même ensemble de packs, même ordre, mêmes ids nouveaux. | — |
| **Hash de contenu** | `content_hash` : BLAKE3 (proposé) de l'encodage canonique des définitions dans l'ordre des ids. Il identifie un contenu, indépendamment de `PROTOCOL_VERSION` (ADR 0012). | Un ETag du contenu. |
| **Instantané du registre** | `RegistrySnapshot` : définitions envoyées par le serveur au client, compressées, bornées, vérifiées par le hash de contenu et mises en cache par hash. Le client prend ses drapeaux là, jamais dans ses propres fichiers. | — |
| **Mod / script** | Pack qui ajoute du comportement par du code Wasm exécuté **côté serveur uniquement** (ADR 0013). Le serveur n'envoie jamais de code au client. | Un plugin, mais réellement isolé (ce que n'offre pas un `AssemblyLoadContext`). |
| **Hook / commande de mod** | Hook : fonction exportée par un mod, appelée par l'hôte sur un événement (`on-block-broken`). Commande : ce que le hook renvoie (`set-block`…) ; le serveur la valide comme une intention client avant de l'appliquer. | Un gestionnaire d'événement qui renvoie des commandes. |
| **WebAssembly (Wasm)** | Format de bytecode portable exécuté dans un bac à sable. Runtime retenu : wasmtime (compilateur Cranelift). | Un IL exécuté dans un sandbox. |
| **Component model / WIT** | Component model : standard Wasm de composants aux interfaces typées. WIT : langage qui décrit ces interfaces (le contrat hôte ↔ mod, versionné, `api_version`). wit-bindgen génère les liaisons dans le langage du mod (Rust, C/C++, C#, Go…). | WIT ≈ un fichier `.proto` ou une interface COM ; wit-bindgen ≈ le générateur de stubs. |
| **WASI** | Interfaces système standard pour Wasm (fichiers, horloges, aléa, réseau). Non fourni aux mods : au plus quelques bouchons inoffensifs. | — |
| **Fuel / `StoreLimits`** | Fuel : budget d'instructions d'un appel, déterministe ; épuisé, il arrête le mod (trap). `StoreLimits` : plafonds mémoire et tables du `Store` d'un mod. | Un quota CPU et mémoire par plugin. |
| **Pièce** (*part*) | Modèle interchangeable du personnage modulaire (visage, coiffure, haut, bas, bottes…), dans `content/core/models/humanoid/<catégorie>/`. Ses meshes s'accrochent aux os du corps du même nom ; elle liste dans `hides` les régions du corps qu'elle remplace (`characters/humanoid.ron`, skill `voxel-character-art`). | Un composant visuel enfichable, comme un skin d'avatar. |
| **Région** | Partie nommée du personnage, rattachée à un os (`torso`, `thigh_r`, `hair`…). Un mesh porte le nom de sa région ; une pièce masque des régions du corps nu. | — |
| **Couleur-clé** / **slot de teinte** | Couleur exacte d'une texture de personnage qui signifie « slot `shirt`, nuance 0,85 » au lieu d'une couleur finale. Au rendu, le client la remplace par la couleur de palette choisie par le joueur × la nuance. Les slots sont `skin`, `hair`, `eyes`, `shirt`, `pants`, `boots`. | Un placeholder de style qu'on remplit avec un thème. |
| **Ancre** (*attach point*) | Os vide où s'accroche un équipement : `head_slot` (couvre-chef), `back_slot` (cape, sac), `item_r`/`item_l` (objet tenu, origine au centre de la prise). | — |

## ECS / Bevy

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **ECS** | *Entity Component System* : les entités sont des identifiants, les composants des données, les systèmes des fonctions qui traitent toutes les entités ayant certains composants. | Pas de classes avec comportement : des tables de données et des requêtes, un peu comme LINQ sur des tableaux. |
| **Entity** | Identifiant d'objet dans un `World` Bevy, local au processus et réutilisable. Ne jamais l'envoyer sur le réseau ni le persister. | — |
| **Component** | Donnée attachée à une entité (`#[derive(Component)]`). | Un POCO. |
| **Resource** | Donnée globale unique du `World` (`Res<T>`, `ResMut<T>`). | Un singleton injecté. |
| **System** | Fonction Rust dont les paramètres (`Query`, `Res`, `Commands`…) disent à Bevy ce qu'elle lit et écrit. Bevy parallélise automatiquement les systèmes qui ne se gênent pas. | Un service sans état appelé à chaque frame. |
| **Plugin** | Regroupement de systèmes, ressources et configuration (`SimPlugin`, `ServerPlugin`). | Une méthode d'extension `services.AddXxx()`. |
| **Schedule / SystemSet** | Schedule : liste de systèmes exécutés ensemble (`Update`, `FixedUpdate`). SystemSet : groupe nommé de systèmes pour ordonner en bloc. | — |
| **Commands** | File de modifications structurelles (spawn, despawn, insertion de composants) appliquées plus tard, à un point de synchronisation. | Un *unit of work*. |
| **Message / Event / Observer** | Communication entre systèmes. Les noms ont changé selon les versions de Bevy : vérifie dans la doc 0.20 avant d'utiliser. | Les événements C#. |
| **Headless** | Application Bevy sans fenêtre ni rendu (serveur, tests, bots). | Un *worker service*. |

## Persistance et économie

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **Write-behind** | État vivant en mémoire, écrit en base par lots, de façon asynchrone (position, stats toutes les 30 à 120 s, plus à la déconnexion). | `WriteStateAsync` différé d'Orleans. |
| **Opération transactionnelle** | Transfert d'objet ou de monnaie fait en une seule transaction SQL. | `TransactionScope`. |
| **Dupe** | Duplication illégitime d'objets, souvent causée par un crash entre deux écritures ou par un message rejoué. | — |
| **Clé d'idempotence** | Identifiant unique d'une opération : la rejouer ne l'exécute pas deux fois. | — |
| **Migration** | Script SQL versionné qui fait évoluer le schéma. Une migration commitée ne se modifie jamais. | Migrations EF Core. |
| **`item_events`** | Journal append-only des mouvements d'objets, pour l'audit et l'enquête sur les dupes. | Table d'audit / event store. |

## Outillage

| Terme | Définition | Repère C#/.NET |
|---|---|---|
| **Workspace Cargo** | Ensemble de crates partageant un `Cargo.lock` et un dossier `target/`. | Une solution `.sln`. |
| **Crate** | Unité de compilation (bibliothèque ou binaire). | Un projet `.csproj`. |
| **xtask** | Crate binaire d'automatisation lancé par `cargo xtask <commande>`. | Un projet d'outillage ou des scripts de build en C#. |
| **ADR** | *Architecture Decision Record* : une décision, son contexte et ses conséquences (`docs/adr/`). | — |
| **Skill** | Dossier `SKILL.md` qui décrit une procédure pour un agent IA, chargé seulement quand il est pertinent. | — |
| **proptest / insta / nextest** | Tests de propriétés (entrées générées) / tests snapshot / exécuteur de tests parallèle. | FsCheck / Verify / un runner parallèle. |
| **netem / clumsy** | Outils qui simulent latence, perte et gigue (Linux `tc netem`, Windows clumsy). | — |
