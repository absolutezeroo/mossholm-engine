# Livrer le jeu comme un pack parmi d'autres

Tout le contenu (blocs, objets, recettes, mobs) doit vivre dans des fichiers RON regroupés en **packs**, le jeu de base étant le pack `core` chargé par exactement le même code que les mods. Le moteur Rust ne garde que des tables plates indexées par `BlockId`, construites au démarrage. Trois identités coexistent pour un bloc : le **nom namespacé** (`core:stone`), identité stable dans les fichiers ; l'**id du monde**, attribué une fois pour toutes dans une table nom→id persistée par monde et en ajout seulement ; et les **drapeaux** en table (`solid`, `opaque`, `breakable`…), seuls lus par `game_sim` et le mesher. En prenant `BlockId` = id du monde, les blobs de chunk de l'ADR 0005 restent inchangés : aucune palette n'est à remapper au chargement, et un bloc dont le pack a disparu garde son id et son nom sous un **substitut « inconnu »** qui revient tel quel si le pack revient. Le serveur envoie au client un **instantané du registre** (définitions dans l'ordre des ids, vérifié par un hash de contenu dans le handshake) et ne lui envoie jamais de code. Le comportement scripté tourne **côté serveur uniquement**, dans **wasmtime** (Cranelift x86-64, fuel, `StoreLimits`, pas de WASI), derrière une API étroite « événement → commandes » que des systèmes Rust valident puis appliquent. Faire tourner du code de mod dans la prédiction est techniquement possible en Wasm déterministe, mais aucun jeu publié ne le fait selon les sources consultées : c'est une exception à reporter, avec son propre ADR. Le chantier commence par le registre de données qui remplace les cinq placeholders actuels, puis les packs, la persistance et la synchronisation réseau ; le runtime de script vient en dernier.

## Un bloc a trois identités : le nom, l'id du monde, le drapeau en table

### Ce que font Minecraft et Luanti, et pourquoi on les suit

Les deux références sérieuses **ne persistent jamais d'id numérique d'exécution brut**. Minecraft écrit dans la palette de chaque section de chunk des **noms** de block states, et `data` ne contient que des indices dans cette palette ([minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)). Ses ids numériques de blocs et d'objets sont codés en dur dans le client et « can and often do change between versions ». Pour les registres pilotés par data packs, au contraire, « The ordering of the entries in the Entries array defines the numeric IDs » de la session, envoyés au client pendant la phase de configuration, et « If an entry is not mentioned in a Registry Data packet, it will not exist in the game session » ([minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)). Luanti attribue ses content ids `u16` au fil de l'enregistrement, et ils ne sont garantis que « throughout execution of the mod » ([Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Sur disque, chaque mapblock 16³ embarque sa propre table id→nom ([Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)), et au chargement `correctBlockNodeIds` réécrit chaque id. Un nom non enregistré passe par `allocateDummy(name)`, qui conserve le nom, donc rien n'est perdu à la réécriture ([luanti src/mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp)).

Un jeu dont les blocs sont des données doit appliquer aux blocs ce que Minecraft réserve à ses registres dynamiques. Veloren, projet Rust de référence, garde ses types de blocs dans un enum `#[repr(u8)]` pour que `is_fluid` soit un simple test de bits, « a very common operation used in meshing that could do with being *very* fast » ([veloren block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)). Des tables plates `Vec<BlockFlags>` indexées par `BlockId` donnent la même vitesse (un accès indexé plus un masque) tout en restant pilotées par les données. On a donc la vitesse de Veloren et la flexibilité de Luanti.

### La table du monde devient l'espace des `BlockId`

Les notes laissent deux options ouvertes : des noms dans la palette de chaque chunk (Minecraft), ou une table nom→id par monde avec un remappage de palette au chargement. Une variante plus simple les domine toutes les deux pour ce projet : **le `BlockId` d'exécution est directement l'id de la table du monde**. Au démarrage, le serveur lit la table persistée, garde chaque id existant, ajoute les noms nouveaux à la fin dans un ordre déterministe (ordre de chargement des packs, puis tri par nom ; jamais l'ordre d'une `HashMap`, invariant 5), et ne réutilise jamais un id. Conséquences concrètes :

- Le codec de l'ADR 0005 (palette de `u16`, encodage canonique, snapshots insta) ne change pas. Aucun chunk n'est remappé au chargement.
- `BlockId::AIR = 0` reste le seul id figé, réservé à `core:air`.
- Un nom dont le pack a disparu garde son id. Le registre lui donne la définition **substitut « inconnu »** (solide, opaque, incassable, non plaçable, couleur magenta), sur le modèle de `CONTENT_UNKNOWN` et de l'objet `"unknown"` de Luanti ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Le nom reste dans la table, donc remettre le pack restaure le contenu sans migration.
- Un renommage passe par un **alias** dans les données (`"old:name" -> "new:name"`), comme `core.register_alias` de Luanti, « for maintaining backwards compatibility » ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Au démarrage, l'alias fait pointer le nouveau nom sur l'id de l'ancien.

Les limites de ce choix sont connues. Il y a **un seul monde par processus serveur**, puisque deux mondes ont deux tables. Le plafond est de **65 535 noms sur toute la vie du monde**, puisque les ids ne sont jamais réutilisés (estimation d'ingénierie : largement suffisant pour un développeur solo ; à surveiller si des mods tiers arrivent en masse). Enfin, la sémantique « registre global » écrite dans l'ADR 0005 et dans `GLOSSARY.md` devient « registre par monde », ce qui demande un ADR. Les **objets en base SQL** suivent une règle plus simple : la ligne d'objet stocke le **nom** du type (`text`), pas un id. Le surcoût est négligeable pour des lignes relationnelles, et c'est exactement ce que fait Minecraft avec ses composants, où la pile ne stocke que ses écarts aux valeurs par défaut du type ([minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)). Les ids numériques ne servent que là où la taille compte : les blobs de chunk et le réseau.

### Les cinq placeholders actuels et ce qui les remplace

| Placeholder actuel | Remplacement |
|---|---|
| `BEDROCK = BlockId(u16::MAX)` dans `crates/game_sim/src/edit.rs` | Un bloc `core:bedrock` avec `breakable: false, placeable: false` dans le pack `core` ; la constante disparaît, les tests construisent un registre de test |
| `is_breakable` / `is_placeable` (même fichier) | `registry.flags(id)` ; un id absent du registre (`.get(id)` renvoie `None`, invariant 3) est refusé par une erreur typée, ce que le commentaire actuel avoue ne pas savoir faire (« unknown ids cannot be rejected yet ») |
| `is_solid` = « solid = not air » dans `crates/game_sim/src/collision.rs` | Drapeau `SOLID` (le substitut inconnu est solide, pour qu'un joueur ne tombe pas à travers le contenu d'un mod retiré) |
| `is_opaque` dans le mesher de `game_voxel` (commentaire `ponytail:` sur l'eau, le verre et le feuillage) | Drapeau `OPAQUE` ; le mesher reçoit `&BlockRegistry` (ou la tranche de drapeaux) |
| `block_color` et `GRASS`/`DIRT`/`STONE`/`SAND = BlockId(1..4)` dans `game_client` (`chunks.rs`, `demo_world.rs`) | Champ `color` de la définition, côté visuel ; le monde de démo résout `core:grass` etc. au démarrage via `registry.id_of(name)` |

### Le format : RON, champs inconnus refusés, validation en deux passes

**RON** est le choix naturel : il mappe directement les enums et structs Rust, accepte les commentaires et renvoie des erreurs avec ligne et colonne (`SpannedError`, `Position { line, col }`), en version 0.12.3 ([docs.rs ron SpannedError](https://docs.rs/ron/latest/ron/error/struct.SpannedError.html) ; [crates.io ron](https://crates.io/crates/ron)). Veloren l'utilise déjà via `assets_manager` ([veloren assets lib.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/assets/src/lib.rs)). TOML 1.x reste défendable pour des fichiers plats, mais les enums imbriqués y sont verbeux. JSON n'a d'intérêt qu'avec un schéma `schemars` pour l'autocomplétion dans l'éditeur ([schemars README](https://raw.githubusercontent.com/GREsau/schemars/master/README.md)). YAML est à éviter, car `serde_yaml` et `serde_yml` sont dépréciés ([crates.io serde_yml](https://crates.io/crates/serde_yml)). Toutes les structs de contenu portent `#[serde(deny_unknown_fields)]` : une faute de frappe dans un champ doit produire une erreur, pas une valeur par défaut silencieuse. `#[serde(default)]` donne les valeurs d'un cube plein standard, ce qui suffit à remplacer l'héritage.

La validation se fait en deux passes. Serde vérifie la syntaxe et les types, avec la position. Une passe Rust écrite à la main vérifie ensuite les règles transversales :

- noms conformes à `^[a-z][a-z0-9_]*:[a-z0-9_/]+$` ;
- namespace égal à l'id du pack ;
- pas de doublon ;
- au plus 65 535 entrées ;
- références croisées existantes (une recette qui cite un objet inconnu, par exemple).

Cette passe **collecte toutes les erreurs** dans une erreur `thiserror` au lieu de s'arrêter à la première. `garde`/`validator` sont superflus pour une dizaine de règles. On écarte au départ les variantes à la Vintage Story (`variantgroups`, `…ByType` à jokers ([VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing))) et l'héritage `parent` : on les ajoutera quand une famille réelle (16 laines, planches par essence) les justifiera.

### Où vit chaque morceau dans la carte des crates

Les règles du dépôt tranchent presque tout : `game_voxel` et `game_protocol` interdisent Bevy, `game_sim` interdit les I/O. Les **types** du registre de blocs (`BlockFlags`, `BlockRegistry`, définition substitut) vont dans `game_voxel`, puisque le mesher en a besoin et que `game_voxel` ne dépend de rien. Les flags sont des constantes `u8` écrites à la main, sans crate `bitflags`. Le **parsing** des packs (RON, manifestes, résolution des dépendances, attribution des ids, hash) est de la logique pure, partagée par le serveur et le client ; il mérite un nouveau crate sans Bevy, `game_content` (dépend de `game_voxel`), créé dès l'arrivée des objets et recettes, qui n'ont rien à faire dans `game_voxel`. Ce nouveau crate change la carte de l'ADR 0001 et `cargo xtask deps-check`, donc il demande un ADR. La **lecture des fichiers** reste dans les binaires (`game_server`, `game_client`), qui passent une `&str` aux fonctions pures. `game_sim` reçoit le registre construit en `Resource` et ne fait que le lire. `game_persistence` stocke la table du monde. Le hot reload Bevy (`file_watcher`, « limited uses in published games » ([docs.rs bevy::asset](https://docs.rs/bevy/latest/bevy/asset/index.html))) est réservé, en dev, aux visuels du client : recharger des données de gameplay en ligne changerait les `BlockId` et la prédiction sous les pieds du client.

## Le pack `core` passe par le même chemin que les mods

### Un manifeste de six champs suffit

Tous les moteurs étudiés partagent le même squelette : un dossier ou une archive, un petit manifeste, un namespace égal à l'id du mod, et le jeu de base livré comme premier pack. Luanti charge des « games » qui sont des collections de mods ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Les fonctionnalités vanilla de Minecraft viennent d'un data pack intégré ([minecraft.wiki, Data pack](https://minecraft.wiki/w/Data_pack)). Factorio fait de `base` la dépendance par défaut ([Factorio Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html)). Chez Vintage Story, les mods dépendent de `"game"` et de `"survival"` ([VS wiki, Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)). Hytale résume la philosophie : « we built the game with the tools that we deliver with the game » ([Hytale Modding Strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)).

Un `pack.ron` de six champs couvre ce que ces systèmes ont en commun :

- `id`, au format `[a-z][a-z0-9_]*`, qui sert aussi de namespace (`id:thing`) ;
- `version` en semver ;
- un nom affichable ;
- `depends` et `optional_depends` avec des plages semver ;
- `api_version`, la version de l'API hôte des scripts, distincte de `PROTOCOL_VERSION`.

On écarte le champ `side`/`requiredOnClient` de Vintage Story ([VS wiki, Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)). Ici, le client ne charge jamais un pack lui-même : il reçoit l'instantané du serveur, donc la question « ce mod est-il requis sur le client ? » ne se pose pas. On écarte aussi le `networkVersion` par pack, puisque le hash de contenu détecte déjà toute différence. Le dossier `content/core/` du dépôt contient `pack.ron`, `blocks.ron` puis plus tard `items.ron` et `recipes.ron` ; un pack tiers a la même forme.

### Ordre de chargement, namespacing et surcharges

L'ordre de chargement est un **tri topologique sur les dépendances, départagé par l'id du pack**, comme Factorio (« dependencies first and their internal names second » ([Factorio Data lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html))). Même ensemble de packs ⇒ même ordre ⇒ mêmes ids nouveaux ⇒ même hash. Un cycle, une dépendance manquante ou une version hors plage arrête le serveur avec la liste complète des erreurs (pour les dépendances optionnelles, un avertissement suffit, comme le distingue Fabric ([fabric.mod.json spec](https://wiki.fabricmc.net/documentation:fabric_mod_json_spec))).

Le namespacing est **imposé par le chargeur** : un pack n'enregistre que des noms `son_id:*`. C'est la règle de Luanti, « to prevent conflicting names from corrupting maps » ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Pour surcharger le nom d'un autre pack, il faut **déclarer une dépendance dure** sur ce pack, comme le préfixe `:` de Luanti. La surcharge remplace alors la définition entière, et le dernier pack dans l'ordre gagne, comme les fichiers de data packs Minecraft. Les patchs structurés à la RFC 6902 de Vintage Story « significantly improve mod interoperability », mais ils ont leurs pièges (« Patching the patches does not work » ([VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching))). Ils ne valent leur coût qu'avec un écosystème de mods tiers qui touchent les mêmes définitions : on les écarte pour l'instant. Les collections fusionnables (tags, groupes d'outils) fusionnent par défaut, comme les tags Minecraft qui « merge their content with the files loaded from earlier packs » sauf avec `"replace": true` ([minecraft.wiki, Data pack](https://minecraft.wiki/w/Data_pack)).

### Objets, recettes, mobs : le même moule, plus tard

Les objets suivent le modèle Minecraft : la définition porte les valeurs par défaut (`max_stack`, `places_block: Option<name>`, tags), l'instance en base ne stocke que ses écarts ([minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)). Les recettes ne référencent que des noms, validés à la passe croisée. Les mobs sont des définitions déclaratives (taille d'AABB, vitesse en virgule fixe, table de loot) dont le comportement reste en Rust ou en script serveur. Aucun de ces registres n'est utile avant que l'inventaire et les PNJ existent. Le plan les introduit donc au moment où ces chantiers démarrent, pas avant.

## Le client reçoit des données, jamais du code

### Le hash de contenu sépare le protocole des données

Les moteurs séparent la version du protocole (le code) de l'ensemble de contenu (les données). Le data pack vanilla de Minecraft peut changer sans hausse de version de protocole, et `Known Packs` transporte une version de pack ([minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)). Hytale montre la limite inverse : un changement de schéma de contenu peut forcer une hausse de protocole, et ses notes de mise à jour avertissent que « anything pointing at the old ids no longer resolves » après des renommages ([Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)). Pour ce projet :

- `PROTOCOL_VERSION`, gouverné par ADR et testé en golden, ne bouge que si le **format** des messages change.
- Le handshake gagne un champ `content_hash: [u8; 32]`, hash de la sérialisation postcard canonique de l'instantané du registre.
- Le serveur construit cet instantané dans l'ordre des ids, à partir de `Vec`/`BTreeMap`, donc le hash est reproductible et utilisable aussi dans les tests de déterminisme.

### Un instantané du registre, mis en cache par hash

Luanti envoie au client toutes les définitions de nœuds en un seul blob compressé zstd (`TOCLIENT_NODEDEF`, `TOCLIENT_ITEMDEF`), et ses mods « are contained and ran solely on the server side. Definitions and media files are automatically transferred to the client » ([Luanti networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h) ; [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). C'est le modèle à copier, parce que la prédiction l'exige : `game_sim` tourne des deux côtés, donc le client doit avoir **exactement** les mêmes drapeaux de blocs que le serveur. Le plus sûr est qu'il les reçoive du serveur au lieu de les relire dans ses propres fichiers. Le flux minimal :

1. Le client annonce `content_hash` du dernier instantané qu'il a en cache.
2. S'ils diffèrent, le serveur envoie `RegistrySnapshot`, compressé zstd : les définitions dans l'ordre des ids (nom, drapeaux, couleur, et plus tard clé de texture), avec une **taille totale déclarée d'avance**.
3. Le client vérifie la taille, décode sans panique (erreur typée), recalcule le hash, construit son `BlockRegistry` et écrit l'instantané dans `cache/content/<hash>.bin`.
4. Le client envoie `Ready`, et le jeu commence.

Le mécanisme « Known Packs » de Minecraft, où le client déjà équipé du pack `core` évite de recevoir ses données ([minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)), est une optimisation inutile au départ. Un instantané de quelques centaines de blocs pèse quelques dizaines de Kio (estimation non mesurée), et le cache par hash rend les connexions suivantes gratuites.

Côté lightyear, cela suppose un état client « chargement du contenu » avant la réplication, et un channel fiable dédié ou des messages de pré-jeu. Les notes ne couvrent pas la manière dont lightyear 0.31 gère des données de handshake personnalisées : c'est **à vérifier** avant d'écrire l'ADR. Un nouveau channel impose de toute façon un ADR, `PROTOCOL_VERSION` + 1, une entrée de changelog et un golden (invariant 6). Un `BlockId` reçu du client, par exemple dans `Edit::Place`, est validé par `registry.get(id)` côté serveur, jamais indexé directement (invariant 3).

### Les assets binaires viennent plus tard, avec des plafonds déclarés

Tant que le style toon repose sur une couleur par bloc, l'instantané suffit. Quand des textures, des sons ou des modèles arriveront dans les packs tiers, on reprendra le protocole de Luanti :

- `TOCLIENT_ANNOUNCE_MEDIA` liste les fichiers avec un hash par fichier ;
- le client ne demande que les hashs absents de son cache ;
- le serveur envoie les fichiers par lots compressés ;
- un miroir HTTP optionnel (`remote_media`) peut décharger le serveur de jeu ([networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h) ; [Luanti settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)).

Les garde-fous viennent de Luanti et de Hytale. Seuls les formats d'une **liste blanche** circulent (Luanti : png/jpg/tga, ogg, glTF… « Other formats won't be sent to the client »). Chaque fichier et le total sont **plafonnés et déclarés d'avance** : Hytale exige maintenant que le serveur « declare the true asset size in `AssetInitialize` », le client coupe tout serveur qui envoie plus que déclaré, et un asset est plafonné à 256 Mio ([Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)). Luanti, lui, ne gère pas les fichiers au-delà d'environ 16 Mo ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Enfin, le hash est vérifié **avant** la mise en cache. L'envoi se fait hors du tick (invariant 8).

Ce qui ne circule jamais vers le client, c'est du code. Hytale le dit sans détour : « we don't intend to support any client mods », pour qu'un joueur rejoigne un serveur moddé « without downloading external mods or juggling client packs » ([Hytale Modding Strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)). Luanti garde ses mods client désactivés par défaut et étiquetés expérimentaux ([settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)).

## wasmtime côté serveur, derrière une API événement → commandes

### Comparaison des runtimes au 7 décembre 2026

| Option | Isolation | Limite CPU / mémoire | Déterminisme | Windows | Verdict |
|---|---|---|---|---|---|
| **wasmtime** 51.0.1 | Sandbox Wasm ; 2 évasions critiques en avril 2026 (Winch, Cranelift aarch64), **Cranelift x86-64 non touché** | Fuel (« completely deterministic ») ou epochs (~10 % de ralentissement) ; `StoreLimits` | Réglages explicites : NaN canonicalisés, relaxed SIMD déterministe, fuel | `x86_64-pc-windows-msvc` Tier 1 | **Retenu pour le serveur** |
| **wasmi** 2.0.5 | Interpréteur, deux audits externes | Fuel intégré | « deterministic execution » revendiqué | Rust pur | Réserve pour un éventuel Wasm prédit |
| **extism** 1.41.0 | wasmtime | Limiteurs et minuteurs | Ceux de wasmtime | — | Écarté : dépend de `wasmtime ^49`, en retard sur le rythme de correctifs |
| **mlua 0.12 + Luau** | Sandbox conçu pour du code hostile, « not formally proven » | `set_interrupt`, `set_memory_limit` ; mémoire **illimitée par défaut** | Nombres tous en `f64` | Code C/C++ via unsafe | Alternative crédible, mauvaise pour la prédiction |
| **Rhai** 1.27 / **Rune** 0.14 | Rust pur, limites d'opérations | Budgets, limites de taille | Rhai `only_i32` + `no_float` | Rust pur | Plus simple à embarquer, pas d'outillage multi-langage |
| **bevy_mod_scripting** 0.24 | Accès réflexif à tout composant `Reflect` | `tick_budget` en étapes, pas en temps | Ordre `pairs` non déterministe | — | Écarté : à l'opposé d'une API par capacités |
| Dylib Rust (`abi_stable`) | Aucune, suppose « a benign source » | Aucune | — | — | Rejeté |
| wasvy 0.0.11 / oxeon 0.0.14 | wasmtime | — | — | — | Trop jeunes (0.0.x) |

Sources du tableau : [wasmtime tiers](https://docs.wasmtime.dev/stability-tiers.html), [wasmtime interrupting](https://docs.wasmtime.dev/examples-interrupting-wasm.html), [wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html), [Bytecode Alliance advisories 2026-04-09](https://bytecodealliance.org/articles/wasmtime-security-advisories), [wasmi README](https://github.com/wasmi-labs/wasmi), [extism runtime Cargo.toml](https://github.com/extism/extism/blob/main/runtime/Cargo.toml), [docs.rs mlua](https://docs.rs/mlua/latest/mlua/struct.Lua.html), [Luau sandboxing](https://luau.org/sandbox), [docs.rs rhai](https://docs.rs/rhai/latest/rhai/), [rune README](https://github.com/rune-rs/rune), [BMS releases](https://github.com/makspll/bevy_mod_scripting/releases), [BMS pipeline](https://makspll.github.io/bevy_mod_scripting/ScriptPipeline/pipeline.html), [abi_stable README](https://github.com/rodrimati1992/abi_stable_crates), [wasvy](https://docs.rs/crate/wasvy/latest), [oxeon](https://docs.rs/oxeon) ; versions lues sur l'API crates.io le 2026-12-07.

### Pourquoi wasmtime l'emporte, et comment le configurer

wasmtime est le seul runtime qui coche à la fois l'isolation, les limites CPU et mémoire, des réglages de déterminisme documentés et un support Windows Tier 1, utile puisque le développement se fait sous Windows. Sa politique de publication est explicite : une version majeure le 20 de chaque mois, et les versions **divisibles par 12 sont des LTS maintenues 24 mois**, avec des correctifs de sécurité reportés sur toutes les versions supportées ([wasmtime release policy](https://docs.wasmtime.dev/stability-release.html)). Les correctifs d'avril 2026 sont sortis en 43.0.1, 42.0.2, 36.0.7 et 24.0.7, ce qui confirme que 24 et 36 sont des LTS ([Bytecode Alliance](https://bytecodealliance.org/articles/wasmtime-security-advisories)). On en déduit que la 48 serait la LTS courante, mais c'est **une déduction, à vérifier** avant d'épingler une version.

Luau est l'alternative honnête : c'est le seul dialecte Lua dont le sandbox est conçu pour du code hostile (globales en lecture seule, bytecode refusé). Sa propre documentation admet pourtant qu'il n'est « not formally proven », que l'isolation dans une même VM n'est pas garantie et que la mémoire n'est pas limitée par défaut ([Luau sandboxing](https://luau.org/sandbox)). PUC Lua et LuaJIT ont un historique d'évasions par bytecode malveillant, au point que Peter Cawley conclut que « Lua should be sandboxed at the operating-system-process level » ([corsix.org](http://www.corsix.org/content/malicious-luajit-bytecode)). bevy_mod_scripting donne aux scripts un accès réflexif à tout composant `Reflect` ([BMS book](https://makspll.github.io/bevy_mod_scripting/)) : c'est pratique en solo, mais c'est l'inverse d'une API par capacités sur un serveur exposé à Internet. Sa suppression du backend Rhai entre la 0.22 et la 0.24 montre en plus qu'un langage peut disparaître entre deux versions mineures ([BMS releases](https://github.com/makspll/bevy_mod_scripting/releases)).

La configuration retenue, avec la raison de chaque choix :

- **Cranelift sur x86-64, jamais Winch.** Les deux évasions critiques d'avril 2026 visaient Winch et Cranelift aarch64, et « Users of Cranelift on x86-64 were not affected by either ».
- **Pas de WASI.** Les capacités ne passent que par des fonctions hôtes explicites, en lecture seule (`get_block`, `block_name`).
- **Un `Store` par mod, avec `StoreLimits`.** `memory_size` est illimité par défaut ([docs.rs StoreLimitsBuilder](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html)), il faut donc un plafond explicite, par exemple 64 Mio.
- **Du fuel par appel de hook.** Il est déterministe, donc un mod qui dépasse son budget le dépasse au même endroit en test sous Windows et en production sous Linux, sans thread minuteur. Les epochs sont moins coûteux mais dépendent du temps réel. Le surcoût du fuel n'est chiffré nulle part dans les sources : **à mesurer**.
- **Une ABI Wasm « core » plutôt que le component model.** L'hôte écrit l'événement en postcard dans la mémoire linéaire, et le guest renvoie une liste de commandes en postcard. On reste cohérent avec l'ADR 0004, on évite la transcodification de chaînes du component model (point chaud des advisories de 2026), et on garde ouverte la porte de wasmi, qui ne gère pas les composants. Le prix est réel : wit-bindgen offre des interfaces typées et versionnées, et des guests en **C# (native AOT)**, Go ou C/C++ en plus de Rust ([wit-bindgen README](https://github.com/bytecodealliance/wit-bindgen)), ce qui parlera à un développeur .NET. Ce compromis se tranche dans l'ADR.
- **Un trap désactive le mod et journalise, jamais de panique serveur.** Un trap couvre le fuel épuisé, la mémoire dépassée ou des commandes illisibles (invariant 3).

### L'API étroite : des événements en entrée, des commandes validées en sortie

Un hook a la forme `on_block_broken(BlockPos, BlockId, PlayerId) -> Vec<Command>`. Les commandes (`SetBlock`, `SpawnEntity`, `GiveItem`…) ne sont **pas** exécutées par le script : un système Rust du serveur les valide (bornes du monde, nombre maximal de commandes par appel, nom de bloc existant), puis les applique par les mêmes chemins que le reste du jeu. Les objets passent par le chemin transactionnel de l'invariant 7. Ce découpage prolonge l'invariant « le client envoie des intentions », ici « le mod renvoie des intentions », et il reste auditable par la skill `server-authority-review`. Le Modding Book de Luanti tire la même leçon côté sécurité : « never trust the user », et revérifier les permissions dans le handler ([Luanti Modding Book – Security](https://rubenwardy.com/minetest_modding_book/en/quality/security.html)).

Reste l'invariant 8 (rien de bloquant dans le tick). Un hook borné par le fuel est du calcul pur, sans I/O. L'exécuter dans le tick avec un **budget total par tick** est défendable, mais c'est une précision de l'invariant qui doit être écrite dans l'ADR. Le travail lourd (features de worldgen, par exemple) part dans des tâches hors tick.

## Le code de mod reste hors de la prédiction, sauf ADR explicite

Toutes les références consultées gardent la **logique** des mods côté serveur. Hytale n'a que des plugins Java serveur. Les plugins Paper ne tournent que sur le serveur ([Fabric wiki, server-side mods](https://wiki.fabricmc.net/serverside-mods)). Roblox pose que le rôle du client « is to render the world and send user input to the server » ([Roblox security tactics](https://create.roblox.com/docs/scripting/security/security-tactics)). Vintage Story fait exception : ses mods C# tournent des deux côtés, mais ce sont des DLL de confiance, pas du code isolé ([VS wiki, Server-Client Considerations](https://wiki.vintagestory.at/index.php/Modding:Server-Client_Considerations)). Factorio montre le prix de l'autre voie : en lockstep, « All game instances need the installation of exactly the same game-versions and mods » ([Factorio wiki Multiplayer](https://wiki.factorio.com/Multiplayer)). **Aucune source ne décrit un jeu publié qui exécute du code de mod tiers dans la prédiction client.**

Le choix par défaut est donc net. Un mod influence la prédiction **uniquement par des données déclaratives** : les drapeaux de blocs, et plus tard des propriétés comme `friction` ou `bounce` en virgule fixe, lues par des systèmes Rust de `game_sim`. Quand un effet scripté (un bloc qui explose quand on le casse, par exemple) n'est pas prédit, le client se trompe pendant un aller-retour, puis la réplication le corrige. C'est le comportement de Roblox, de Hytale et de Paper. Quand un mod a besoin d'un comportement prédit, la bonne réponse est presque toujours d'élargir le vocabulaire déclaratif plutôt que d'exécuter son code sur le client.

Si un jour le code doit vraiment tourner dans `game_sim`, la recette est connue, mais elle est lourde :

- **Des modules identiques à l'octet** sur le client et le serveur, inclus dans le hash de contenu. C'est une exception à la règle « jamais de code vers le client ».
- **Un runtime déterministe.** Soit wasmi des deux côtés, soit wasmtime avec fuel, `cranelift_nan_canonicalization`, relaxed SIMD déterministe ou désactivé, mémoire non extensible ou réservée d'avance, et `memory_init_cow` désactivé ([wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html)).
- **Une ABI en entiers seulement**, qui reflète la règle i32 à 1/4096 de l'ADR 0007.
- **Un épuisement du fuel déterministe** : même budget, même point de trap.

Luau y est mal adapté (tous les nombres sont des doubles, et `pairs` n'est pas déterministe selon BMS). wasmi y a un avantage net : un interpréteur a la même sémantique sur tous les CPU clients et ne risque pas les erreurs de compilation JIT propres à aarch64. Or les clients Apple Silicon sont en aarch64, et `aarch64-apple-darwin` n'est que Tier 2 dans wasmtime ([wasmtime tiers](https://docs.wasmtime.dev/stability-tiers.html)). L'ABI « core » choisie plus haut garde cette porte ouverte sans rien coûter aujourd'hui.

## Décisions à acter en ADR (statut « Proposé »)

| ADR | Décision | Pourquoi un ADR |
|---|---|---|
| 0009 Contenu piloté par les données | Registre namespacé ; `BlockId` = id de la table du monde en ajout seulement, `AIR = 0` figé ; substitut inconnu (solide, incassable, garde le nom) ; aliases ; RON + `deny_unknown_fields` ; pack `core` ; objets en SQL stockés par nom | Change la sémantique « registre global » de l'ADR 0005 et le glossaire ; fige un format disque |
| 0010 Crate `game_content` | Nouveau crate sans Bevy (dépend de `game_voxel`) pour les packs, les manifestes, l'attribution des ids et le hash | Modifie la carte de l'ADR 0001 et `cargo xtask deps-check` (peut être fusionné dans 0009) |
| 0011 Packs et manifeste | `pack.ron` (id, version semver, dépendances, `api_version`) ; tri topologique départagé par l'id ; namespace imposé ; surcharge seulement avec une dépendance dure, définition entière, dernier gagnant ; pas de patchs | Contrat public pour les auteurs de mods |
| 0012 Synchronisation du contenu | `content_hash` dans le handshake ; `RegistrySnapshot` postcard + zstd ; plafonds déclarés d'avance ; cache client par hash ; algorithme de hash ; état de pré-jeu ou channel lightyear dédié ; plus tard, assets en liste blanche | Nouveau channel ou sémantique du handshake (invariant 6) |
| 0013 Runtime de script | wasmtime (Cranelift x86-64, LTS épinglée), pas de WASI, `Store` + `StoreLimits` par mod, fuel par appel, ABI core + postcard (ou component model/WIT), API événement → commandes, budget par tick | Nouvelle dépendance majeure ; précise l'invariant 8 ; contrat hôte-guest versionné |
| Plus tard, si besoin | Code de mod partagé et prédit dans `game_sim` (wasmi ou wasmtime déterministe) | Exception à « pas de code vers le client » et contraintes de l'ADR 0007 |

Les migrations SQL (`block_names`, `world_packs`) suivent la skill `persistence-change`, et elles relèvent de l'ADR 0009 plutôt que d'un ADR à part.

## Affirmations non vérifiées ou déduites

| Affirmation | Statut |
|---|---|
| La 48 est la LTS courante de wasmtime | Déduite de la règle « divisible par 12 », non lue |
| Deux nouvelles évasions Cranelift ARM64 en octobre 2026 (CVE-2026-115889, CVE-2026-115893) | Sources secondaires ([SOCRadar](https://socradar.io/blog/wasmtime-sandbox-escape-cranelift/)) ; GHSA primaires non lues |
| Les mitigations Spectre bloqueraient CVE-2026-34971 | Miroir tiers ([JLSEC-2026-1360](https://security.julialang.org/advisories/JLSEC-2026-1360/)), en tension avec la note critique |
| wasmi 2.0 environ 2,2 fois plus rapide que la 1.x | Agrégateur secondaire ([zeli.app](https://zeli.app/story/49521031)) |
| Surcoût du fuel par rapport aux epochs, coût d'un appel hôte-guest, débit de wasmi face à wasmtime | Aucune mesure trouvée |
| Gestion des données de handshake personnalisées et d'un état de pré-jeu dans lightyear 0.31 | Non couvert par les notes |
| Taille d'un instantané de registre de quelques centaines de blocs (dizaines de Kio) ; plafond de 65 535 noms suffisant | Estimations d'ingénierie |
| Versions de `semver`, d'un crate de hash (`blake3` ou `sha2`) et de `json-patch` | Non vérifiées ; ces crates ne sont pas encore dans `[workspace.dependencies]` |
| Compatibilité Bevy 0.20 de `bevy_asset_loader` 0.28.1 | Non vérifiée (`bevy_common_assets` 0.18 l'est) |
| Noms exacts de l'API de limites de Rhai (`set_max_operations`, etc.) | Chapitre non lu |
| Rendu d'un nœud inconnu côté client Luanti, disposition de son cache média | Non documentés dans les pages lues |
| Téléchargement automatique des DLL de mods par Vintage Story à la connexion | Sources communautaires seulement |

## Plan d'implémentation par petites étapes

Chaque ligne est une PR de moins de 400 lignes environ. Les ADR correspondants sont rédigés (statut « Proposé ») et validés avant le code qu'ils gouvernent. Les étapes qui touchent un message client, un handler serveur ou la persistance passent par le sous-agent `reviewer`.

| # | Crate | Ce qui est construit | Ce qui est testé |
|---|---|---|---|
| **A. Registre de données (remplace les placeholders)** | | | |
| A0 | `docs/adr` | ADR 0009 (et 0010 si le crate est séparé) | — |
| A1 | `game_voxel` | `registry.rs` : `BlockFlags` (constantes `u8` : `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`), `BlockRegistry` (tables `Vec` indexées par `BlockId`, `get(id) -> Option`, `id_of(name)`), constructeur qui impose `core:air` = 0, définition substitut | Unitaires (air en 0, id hors table → `None`) ; proptest aller-retour `id_of(name_of(id)) == id` |
| A2 | `game_voxel` | Le mesher prend `&BlockRegistry` ; `is_opaque` disparaît | Tests existants du mesher ; un bloc non opaque ne masque pas la face voisine ; **snapshots insta éventuellement modifiés, à signaler pour revue humaine** |
| A3 | `game_sim` | Registre en `Resource` ; `collision::is_solid` et `try_edit` lisent les drapeaux ; suppression de `BEDROCK`, `is_breakable`, `is_placeable` ; nouvelle variante `EditError` pour un id inconnu | Bloc incassable refusé ; id hors registre refusé ; substitut inconnu solide ; tests App headless existants inchangés |
| A4 | `game_content` (nouveau) ou `game_voxel` | `content/core/pack.ron` + `blocks.ron` ; `parse_blocks(&str)` pur avec `ron` + `deny_unknown_fields` ; validation croisée qui collecte toutes les erreurs | Champ mal orthographié refusé ; doublon ; mauvais namespace ; insta sur les messages d'erreur ; le pack `core` livré se charge sans erreur |
| A5 | `game_client` | Lecture du pack `core` au démarrage (I/O dans le binaire) ; `block_color` et `GRASS`/`DIRT`/`STONE`/`SAND` remplacés par le registre | Le monde de démo résout ses noms ; contrôle visuel du rendu |
| **B. Packs et manifeste** | | | |
| B1 | `game_content` | Manifeste `pack.ron` (semver, dépendances, `api_version`) ; tri topologique départagé par l'id | Proptest : même ordre quelle que soit l'ordre de découverte ; cycle, dépendance manquante, version hors plage → erreurs listées |
| B2 | `game_content` | Namespace imposé ; surcharge avec dépendance dure (dernier gagnant) ; aliases | Surcharge sans dépendance refusée ; alias résolu ; doublon inter-packs refusé |
| B3 | `game_content` | `items.ron`, `recipes.ron` (puis mobs), **seulement quand l'inventaire démarre** | Références croisées recette → objet → bloc |
| **C. Persistance et synchronisation** | | | |
| C1 | `game_content` + `game_persistence` | `assign_ids(table_existante, défs) -> table` pur ; migration `block_names(id integer CHECK 0..65535 PRIMARY KEY, name text UNIQUE)` (pas `smallint`, signé et trop petit pour un `u16`) et `world_packs(pack_id, version, hash)` ; chargement et insertion en une transaction au démarrage | Proptest : les ids existants ne changent jamais, aucune réutilisation, air en 0 ; `#[sqlx::test]` aller-retour |
| C2 | `game_server` | Démarrage : découverte des packs → résolution → table du monde → registre avec substituts → hash de contenu ; journal des packs ajoutés ou retirés | Retirer un pack garde les ids et produit des substituts ; le remettre restaure les blocs ; même contenu ⇒ même hash |
| C3 | `game_protocol` | ADR 0012 ; `content_hash` dans le handshake ; message `RegistrySnapshot` borné (nombre d'entrées, longueur des noms, taille déclarée) ; `PROTOCOL_VERSION` + 1, changelog | Proptest aller-retour ; golden insta des octets ; cible de fuzz du décodeur ; taille maximale refusée |
| C4 | `game_net`, `game_server`, `game_client` | État client « chargement du contenu » ; envoi de l'instantané si le hash diffère ; vérification du hash, cache `cache/content/<hash>.bin`, `Ready` ; validation serveur de tout `BlockId` reçu | Client et serveur dans le même processus sur transport mémoire ; instantané altéré ou trop gros refusé ; reconnexion servie depuis le cache ; revue `server-authority-review` |
| C5 | idem | Plus tard : manifeste d'assets (chemin, hash, taille), liste blanche, plafonds, envoi hors tick | Fichier hors liste ou dépassant le plafond refusé ; hash faux non mis en cache |
| **D. Runtime de script** | | | |
| D1 | `docs/adr` | ADR 0013 (runtime, ABI, limites, budget par tick) ; ajout de wasmtime (LTS vérifiée) dans `[workspace.dependencies]`, `cargo deny check` | — |
| D2 | `game_server` (module `mods`, extrait en crate seulement si le temps de compilation l'impose) | `Engine` Cranelift + fuel, `Store` + `StoreLimits` par mod, aucun import WASI, chargement des `.wasm` du dossier `scripts/` du pack, appel `on_block_broken` qui renvoie des commandes postcard ; un trap désactive le mod | Guests de test écrits en WAT : boucle infinie → fuel épuisé ; bombe mémoire → limite ; commandes illisibles → rejet ; le serveur ne panique jamais |
| D3 | `game_server` | Validation et application des commandes par les chemins existants (édition de bloc, plus tard objets transactionnels) ; plafond de commandes par appel et budget par tick | App headless : un mod « bloc explosif » modifie le monde ; commande hors du monde refusée ; budget dépassé → appels reportés ; revue `reviewer` |
| D4 | `mod_sdk` (nouveau, cible `wasm32-unknown-unknown`) | Petit SDK Rust côté guest (types d'événements et de commandes partagés, sérialisation postcard) + un mod d'exemple | Le mod d'exemple compile et passe le test D3 ; la cible wasm dans `rust-toolchain.toml` est **à faire valider** |
| D5 | `game_sim` | **Seulement si un besoin réel apparaît** : Wasm partagé et prédit (ADR dédié) | Même seed et mêmes entrées ⇒ même état sur client et serveur, y compris le point de trap du fuel |

## Conclusion

Le point clé de cette recherche est que l'id du monde peut **être** le `BlockId`. Minecraft et Luanti remappent les ids au chargement, parce que leurs ids d'exécution sont éphémères. En rendant l'id persistant par monde et en ajout seulement, on supprime ce remappage, on garde intacts le codec et les goldens de l'ADR 0005, et on obtient gratuitement la préservation du contenu inconnu. Le prix (un monde par serveur, 65 535 noms au total) est faible pour ce projet. De même, la prédiction partagée, qui semblait compliquer les mods, simplifie en fait la synchronisation : puisque le client doit avoir des drapeaux identiques à l'octet, la solution la plus sûre est de les recevoir du serveur avec un hash, ce qui exclut d'emblée tout code client.

Pour les scripts, ce qui compte n'est pas la vitesse du runtime mais la forme de l'API. Une interface « événement → commandes validées » rend wasmtime, Luau ou Rhai presque interchangeables, maintient les mods dans le modèle d'autorité serveur déjà vérifié par les skills du dépôt, et laisse la porte ouverte à un Wasm déterministe partagé si un jour un comportement doit vraiment être prédit. L'ordre du plan en découle : les données d'abord (elles suppriment des placeholders et débloquent tout le reste), le code de mod en dernier, quand le chemin des commandes existe déjà pour l'accueillir.
