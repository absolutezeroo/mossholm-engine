---
status: Proposé
date: 2026-12-08
decision-makers: <toi>
consulted: agent Claude (notes `research_notes/Teinte des biomes voxel/tinting_games_and_art.md` et `tinting_engineering.md`)
---

# ADR-0019 : Teinte des biomes : ids de biome par colonne dans `ChunkData`, couleurs dans le contenu, fondu côté client dans la couleur de sommet

> Décision de l'utilisateur le 2026-12-08 : la teinte par biome (un même bloc d'herbe teinté selon le biome) est voulue, et bien faite. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

Aujourd'hui, chaque bloc a une couleur fixe (`color` dans `blocks.ron`), convertie en linéaire et multipliée par l'AO dans `ATTRIBUTE_COLOR` (`crates/game_client/src/terrain/chunks.rs`). Une plaine et une savane auraient donc la même herbe, sauf à créer un bloc par biome. Tous les jeux étudiés séparent trois choses : le bloc déclare un **canal** de teinte (herbe, feuillage, eau) ; le biome donne la couleur de chaque canal ; le client fond les couleurs aux frontières (Minecraft, Vintage Story, Hytale, Dorfromantik). Le biome n'est connu que du serveur (`game_worldgen`, ADR 0015) : il faut décider ce qui voyage, sous quelle forme, comment le client fond, où la teinte entre dans le rendu, et comment on l'écrit dans les packs. Ajouter un champ à `ChunkData` change le format sur le fil (INV-06).

## Facteurs de décision

- Bande passante et plafonds : un `ChunkData` est borné à 65 538 octets (ADR 0005, INV-19).
- Le client ne régénère rien et ne connaît pas la seed (ADR 0015, INV-21).
- Pas de coutures aux bords des chunks, pas de remaillage supplémentaire à gérer.
- Coût de rendu : pas de nouvel attribut de sommet, un seul matériau partagé (`crates/game_client/AGENTS.md`).
- Direction artistique : couleurs choisies à la main par biome, modifiables sans migration du monde ni changement de protocole.

## Options envisagées

Ce qui voyage :
1. **Ids de biome 2D par colonne, à la résolution du bloc (32 × 32), à palette, dans chaque `ChunkData`.**
2. Grille 3D 4 × 4 × 4 par chunk, à la Minecraft d'avant 26.4.
3. Couleurs RVB calculées par le serveur (par colonne, ou par bloc).
4. Teinte inscrite dans l'id du bloc (`grass@plains`, `grass@desert`), à la Luanti (`param2`).
5. Le client recalcule le climat et le biome à partir de la seed.

Où entre la teinte :
- V. **Multipliée dans `ATTRIBUTE_COLOR` au maillage.**
- S. Plan de teinte par colonne dans un `ShaderBuffer` lu par le shader (`MeshTag`).

## Décision

Options retenues : **1 et V**.

**Modèle de données (packs, `game_content`).**
- Bloc : nouveau champ `tint` (`none` par défaut, `grass`, `foliage`, `water`, `dry_foliage`) et masque de faces optionnel `tint_faces` (`all` par défaut, `top` pour une herbe dont seul le dessus est teinté). Le registre (`game_voxel`) garde ces deux valeurs par `BlockId`, comme la couleur : ce sont des données, pas des drapeaux.
- `color` d'un bloc teinté devient la **base neutre** (claire, peu saturée) multipliée par la teinte ; pour un bloc non teinté, rien ne change.
- Couleurs par biome dans un fichier de données du pack (`tints.ron` *(prévu)*), séparé de `worldgen.ron` : la couleur relève de l'art, le climat de la génération. Les biomes y sont désignés par leur **nom namespacé stable** (`core:plains`), le même que dans `worldgen.ron`. Chaque entrée donne une couleur sRGB par canal ; une entrée `default` sert aux icônes d'inventaire et à tout affichage hors du monde. Un biome de `worldgen.ron` sans entrée est une erreur collectée par la validation (pas de repli silencieux).
- Plus tard, sans rien changer au fil : un modificateur de bruit par biome (deux couleurs choisies par un bruit de position, comme le marais de Minecraft), calculé côté client à partir de la position seule, **jamais de la seed** ; une **carte de couleurs** (texture climat → couleur) comme outil d'auteur, convertie en table au chargement.
- Le client reçoit la table de teintes (noms des biomes et couleurs, jamais les points climatiques ni les règles de surface) dans l'instantané du registre (ADR 0012) ; elle entre dans le hash de contenu. Tant que l'instantané n'existe pas (étape N8), le client lit `tints.ron` dans son pack local, même écart temporaire que celui de l'amendement de l'ADR 0012.

**Transport (`game_protocol`).**
- `ChunkData` gagne un champ `biomes` *(prévu)* : les ids de biome des 32 × 32 colonnes de bloc de sa colonne de chunks, sous forme `Uniform(BiomeId)` ou à palette (1, 2 ou 4 bits par entrée, palette bornée), avec une variante directe si une colonne dépasse la palette. Variantes et plafonds fixés à l'implémentation ; décodage borné avant toute allocation (INV-19), indices de palette vérifiés, ids vérifiés contre la table reçue (un id inconnu rend le chunk invalide : journal et abandon, comme un `BlockId` inconnu).
- `BiomeId` *(prévu)* : index dans la table de teintes de l'instantané, ordonnée de façon déterministe (ordre de chargement des packs puis nom). Il n'est **jamais persisté** : le serveur le tire de la `ColumnData` de `game_worldgen` pour chaque chunk envoyé, y compris un chunk relu de la base.
- Tailles (calculs des notes, 32³, vue par défaut de 197 colonnes × 9 couches = 1 773 chunks) : une colonne d'un seul biome coûte quelques octets ; une colonne à 2 bits par entrée, 256 octets. Envoyé **une fois par colonne**, le plan coûterait au plus ≈ 50 Ko pour toute la vue ; **répété dans chaque `ChunkData`**, comme décidé ici, au plus ≈ 454 Ko dans le pire cas plausible, beaucoup moins en pratique puisque la plupart des colonnes n'ont qu'un biome. C'est au plus 1,6 % d'un chunk au plafond. On accepte cette redondance (× 9) parce qu'elle évite un état d'intérêt par colonne côté serveur et un second critère « voisins prêts » côté client.
- Format modifié : `PROTOCOL_VERSION` + 1 (le numéro exact dépend des PR réseau en cours), entrée dans `PROTOCOL_CHANGELOG.md`, golden, proptest aller-retour, cible de fuzz. Si l'instantané du registre est déjà sur le fil, l'ajout de la table de teintes et des champs `tint` le change aussi (même incrément).

**Fondu côté client (`game_client`).**
- Le client garde le plan de biomes de chaque colonne présente. Tous les chunks d'une colonne portent le même plan : un plan différent pour une colonne déjà connue est une erreur de protocole (journal puis déconnexion, comme un trou de révision, ADR 0014).
- **Une fois par colonne**, par canal : un plan rembourré de (32 + 2r)² biomes → couleurs, pris dans la colonne et ses 8 voisines horizontales, puis un flou en boîte séparable à sommes glissantes (modèle Sodium, coût constant par texel quel que soit r). Le rayon r est une option de qualité (0 = bords nets) ; r ≤ 32 ne demande que les 8 voisines. Valeur par défaut à régler à l'œil (Minecraft : r = 2, soit 5 × 5).
- Espace de fondu : **RVB linéaire** d'abord (c'est l'espace des couleurs de sommet, interpolées par le GPU, sans coût de plus), Oklab si une revue artistique voit des milieux ternes ; un seul endroit dans le code. Les sommes se font en entiers, pour que deux colonnes voisines calculent **exactement** le même coin sur leur bord commun.
- Résultat stocké en **treillis de coins 33 × 33** par colonne et par canal (chaque coin = moyenne des 4 colonnes de bloc qui le touchent, intégrée au flou) : chaque sommet lit directement sa couleur, et les bords des chunks se raccordent par construction. Mémoire de l'ordre de 2,5 Mo pour 197 colonnes × 3 canaux en RGBA8 (calcul des notes) ; format exact à choisir à l'implémentation (8 bits linéaires peuvent créer des bandes dans les sombres).
- Calcul dans les tâches async (`AsyncComputeTaskPool`), mis en cache par colonne, invalidé seulement quand l'une des 9 colonnes est déchargée ou quand l'option de qualité change (alors tout est remaillé, c'est rare).
- **Remaillage** : aucune règle nouvelle. Un chunk n'est maillé que si ses 26 voisins sont présents (ADR 0014), donc les 8 colonnes voisines ont déjà leur plan, puisqu'il voyage dans chaque chunk.

**Entrée dans le rendu.**
- Couleur de sommet = base linéaire du bloc × teinte (coin du treillis, si le bloc a un canal et si la face est dans `tint_faces`) × lumière d'AO. Rien ne change pour les blocs non teintés. Pas de nouvel attribut, pas de changement de shader ni de matériau. L'eau (`tint: water`, ADR 0017) passe par le même chemin, dans sa liste de faces translucides.
- La couleur de sommet est l'albédo : la teinte s'applique donc **avant** la quantification en bandes du futur `ToonMaterial`, et décale toute la rampe.
- **Greedy meshing** (quand il arrivera) : deux faces ne fusionnent que si tous leurs attributs de sommet sont égaux. Comme pour l'AO, on ne fusionne que si la teinte est homogène sur le quad : l'intérieur des biomes fusionne, les bandes de fondu (2r + 1 blocs) non.
- **Saisons**, plus tard : une uniforme globale du shader, sans remaillage ni message par chunk. Il faudra marquer les sommets teintés (par exemple via le canal alpha de la couleur du matériau opaque) : à concevoir avec le `ToonMaterial`, non décidé ici.

**Règles artistiques (skill `toon-rendering` à compléter par la PR d'implémentation).**
- Une palette choisie à la main par biome, pas un dégradé climatique continu (leçon de Dorfromantik et des surcharges successives de Minecraft).
- Vérifier les valeurs en niveaux de gris avant d'ajouter teinte et saturation ; garder un contraste de valeur entre herbe, feuillage et sol.
- Choisir ensemble les couleurs des biomes qui se touchent, pour que le milieu du fondu reste dans la palette ; éviter de mélanger deux couleurs saturées de teintes opposées (milieu terne).
- Bases neutres claires, la couleur vient de la table ; une variation de valeur par position (hash de (x, z), sans réseau) peut donner un aspect « herbe en taches ».
- Capture avant/après dans chaque PR qui touche la table (règle du client).

> Résumé : dans le contexte d'un monde voxel cartoon dont seul le serveur connaît les biomes, face au besoin d'herbe, de feuillage et d'eau qui changent de couleur selon le biome sans coutures ni surcoût réseau, nous choisissons d'envoyer les ids de biome par colonne, à palette, dans chaque `ChunkData`, de garder les couleurs par biome dans les packs, et de fondre une fois par colonne côté client dans un treillis de coins multiplié dans la couleur de sommet existante, pour obtenir une teinte réglable par les artistes et indépendante du protocole, en acceptant un incrément de protocole, un plan répété dans les chunks d'une même colonne et une fusion de faces limitée dans les bandes de fondu.

**Amendment (2026-12-08, ADR 0022):** tint and AO are no longer multiplied together into `ATTRIBUTE_COLOR`: `COLOR.rgb` carries the blended biome tint and `COLOR.a` the AO, and a flag in `UV_1` tells the shader where the tint applies (tinted faces, overlay layer such as the grass side), so that only the overlay of a face can be tinted.

### Conséquences

- Positif : le fil ne porte que des ids ; changer une couleur ne demande ni migration ni incrément de protocole (seulement un nouveau hash de contenu).
- Positif : fondu réglable côté client, coutures impossibles par construction, aucune règle de remaillage nouvelle.
- Négatif : `PROTOCOL_VERSION` + 1 ; quelques centaines de Ko au pire pour une vue complète, à cause de la répétition par chunk.
- Négatif : le serveur doit connaître le biome de chaque colonne envoyée, même pour un chunk relu de la base (la `ColumnData` de `game_worldgen` le donne, à mettre en cache).
- Négatif : avec V, le greedy meshing fusionnera moins dans les bandes de fondu ; l'option S reste le repli.
- Code et agents (PR d'implémentation, pas cet ADR) : `game_content` (champs `tint`, `tint_faces`, `tints.ron`, validation croisée avec les biomes) ; `game_voxel` (registre) ; `game_protocol` (`BiomeId`, champ `biomes`) ; `game_server` (remplissage depuis `ColumnData`) ; `game_client` (plans, treillis, multiplication) ; termes ajoutés à `docs/GLOSSARY.md` avec cet ADR.

### Confirmation

- Tests de `game_protocol` : golden, proptest aller-retour, taille maximale du champ `biomes`, palette et ids invalides refusés sans allocation ; cible de fuzz.
- Test pur du fondu : deux colonnes voisines donnent des coins identiques, bit pour bit, sur leur bord commun ; r = 0 rend les couleurs exactes des biomes ; un plan uniforme rend une couleur uniforme.
- Test de `game_content` : un biome sans entrée de teinte, un canal inconnu ou un masque invalide sont des erreurs collectées.
- Contrôle visuel : capture d'une frontière de biome sans couture aux bords des chunks, et revue des palettes en niveaux de gris.
- À remettre en cause si la répétition du plan pèse plus de quelques pour cent du trafic de streaming mesuré (l'envoyer alors une fois par colonne), ou si le greedy meshing perd trop dans les bandes de fondu (passer à S).

## Avantages et inconvénients des options

### 2. Grille 3D 4 × 4 × 4
- Pour : biomes de grottes possibles ; modèle éprouvé.
- Contre : ≈ 227 Ko pour la vue même à 2 bits ; oblige le client à interpoler avant de fondre (Minecraft semble l'abandonner en 26.4) ; la teinte de surface est 2D en pratique (`ColorResolver(biome, x, z)` de Minecraft, tranches 2D de Sodium).

### 3. Couleurs calculées par le serveur
- Pour : aucune table côté client.
- Contre : en 2D, trois fois le coût des ids par canal (≈ 0,6 à 1,8 Mo pour la vue) et le format couplé à l'art (une retouche de palette renvoie tout) ; en 3D par bloc, 98 304 octets par canal, au-delà du plafond de 65 538 octets d'un `ChunkData` ; pas de réglage de fondu côté client.

### 4. Teinte dans l'id du bloc
- Pour : zéro octet de données de biome.
- Contre : multiplie les entrées du registre, grossit les palettes des chunks de frontière, rend l'édition ambiguë (poser quelle herbe ?) ; une entrée de palette vaut pour tout le bloc, donc des bords nets sans fondu.

### 5. Climat recalculé par le client
- Pour : rien à transporter.
- Contre : interdit par l'ADR 0015 (`game_client` ne dépend pas de `game_worldgen`) et par INV-21 ; le client devrait connaître la seed (carte et minerais prévisibles pour un tricheur) ; génération et données tenues en phase entre versions et mods ; bruit `f32` identique au bit près sur toutes les plateformes, non garanti.

### S. Plan de teinte dans le shader
- Pour : la teinte ne dépend plus de la géométrie (le greedy meshing traverse les dégradés), un changement de biome ne remaille pas.
- Contre : extension de shader, allocation de slots, `MeshTag` peut entrer en conflit avec un `GpuComponentArrayBuffer`, compatibilité bindless non vérifiée. À reprendre si V limite trop la fusion.

## Points à confirmer et références

- **Non vérifié** : Minecraft 26.4 passerait les biomes à la résolution du bloc (wiki *Chunk format*, `/fillbiome` « *with block accuracy* », issue chunky-dev #1914) ; le contenu du paquet réseau de chunk en 26.4 n'est pas confirmé (la page du wiki ne parle que du stockage).
- **Non vérifié** : coût réel du fondu en Rust (seuls des comptes d'opérations existent) ; tailles réelles des plans sur notre génération (chiffres zlib synthétiques).
- **Non vérifié** : la comparaison visuelle linéaire / sRGB / Oklab (seule la mod Better Biome Blend revendique Oklab) ; le fondu des teintes aux frontières de biome de Hytale (Update 6) n'est connu que par un résumé tiers.
- Rayon par défaut et plafond de l'option de qualité ; format de stockage du treillis ; taille maximale de la palette de biomes par colonne.
- Omettre le plan dans certains chunks (par exemple air uniforme) : écarté pour l'instant, car une colonne voisine d'air sans plan priverait le fondu de données.
- Brouillard, ciel et teinte d'ombre par biome : hors de cet ADR.
- Sources : notes `research_notes/Teinte des biomes voxel/` (minecraft.wiki *Biome*, *Color*, *Chunk format*, *Java Edition protocol/Chunk format* ; Sodium `LevelColorCache.java` et `BoxBlur.java` ; Luanti `lua_api.md` ; wiki Vintage Story *Seasons* ; 80.lv sur Dorfromantik ; Better Biome Blend ; sources de Bevy 0.20.1 `bevy_color`, `bevy_mesh`, `bevy_pbr`).
