# Registre de contenu piloté par les données (blocs, objets, recettes, mobs) pour un MMO voxel Rust/Bevy 0.20

Notes de recherche, 2026-12-07. Les citations sont en anglais (texte des sources) ; le reste en français.
Contexte projet vérifié dans le dépôt : `BlockId(pub u16)` dans `crates/game_voxel/src/storage.rs` (avec `BlockId::AIR = 0`) ; `game_sim/src/edit.rs` contient `BEDROCK = BlockId(u16::MAX)` et `is_breakable`/`is_placeable` marqués « Temporary: replace with a `diggable` flag once a block registry exists » ; `game_sim/src/collision.rs::is_solid` = « Every non-air block is a full cube for now ». Ce sont les points que le registre doit remplacer.

## Q1. Comment fait Minecraft (Java) : registres, ids namespacés, data packs, synchronisation au login

### Takeaway
Minecraft a deux familles de registres : les registres **intégrés** (blocs, objets, entités), codés en dur, dont les ids numériques sont implicitement partagés par client et serveur de la même version, et les registres **synchronisés** (biomes, dimension_type, damage_type, enchantment, variantes de mobs…), pilotés par data packs et envoyés au client pendant la phase de configuration, où **l'ordre des entrées dans le paquet fixe l'id numérique de la session**. Sur disque, les chunks stockent des **noms** (palette par section), pas des ids numériques.

### Cited Findings
- Les identifiants namespacés sont les clés des registres ; « At the root of all registries is a registry with the identifier of `minecraft:root` » — [minecraft.wiki, Registry](https://minecraft.wiki/w/Registry)
- Registres extensibles par data pack (marqués * sur le wiki) : `damage_type`, `dimension`, `dimension_type`, `enchantment`, `enchantment_provider`, `jukebox_song`, `painting_variant`, `trim_material`, `trim_pattern`, `villager_trade`, `world_clock`, et sous `worldgen/` : `biome`, `noise`, `noise_settings`, `placed_feature`, `structure`, `template_pool`, `world_preset`… Les autres sont « intended only for use internally by the game and by extension by mods » — [minecraft.wiki, Registry](https://minecraft.wiki/w/Registry)
- Historique : en 1.8 (14w02a) les ids d'objets numériques (ex. TNT = 46) sont remplacés par des ids namespacés ; depuis 1.13 (« flattening », 17w47a) « resource locations are the only accepted form of identifiers » ; en 1.21.11 `ResourceLocation` est renommé `Identifier` dans le code — [minecraft.wiki, Registry](https://minecraft.wiki/w/Registry)
- Registres synchronisés envoyés au client en configuration (un paquet Registry Data par registre) : `banner_pattern`, `chat_type`, `damage_type`, `dialog`, `dimension_type`, `enchantment`, `instrument`, `jukebox_song`, `painting_variant`, `trim_material`, `trim_pattern`, `worldgen/biome`, les variantes de mobs (`cat_variant`, `wolf_variant`, `pig_variant`, `frog_variant`…), etc. Certains sont optionnels, d'autres doivent être non vides — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- **Ids numériques de session** : « The ordering of the entries in the Entries array defines the numeric IDs », numérotés à partir de 0 ; « It is essential to maintain consistency between server and client » ; le client se déconnecte s'il reçoit une référence à une entrée inexistante ; « If an entry is not mentioned in a Registry Data packet, it will not exist in the game session » — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data) ; [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Paquet Registry Data (configuration, id 7) : `Registry ID` (Identifier) + tableau d'entrées {`Entry ID` (Identifier), `Data` (NBT optionnel)} ; si `Data` est omis, il est « sourced from the selected known packs » — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Known Packs** : le serveur annonce ses packs (namespace, id, version), le client répond avec le sous-ensemble qu'il possède (max 64) ; « the server may omit its contained NBT data » mais pas la liste des entrées. En 1.21.8 seul `minecraft:core` est reconnu, donc les données de packs custom sont toujours envoyées ; les tags ne viennent jamais des known packs — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets) ; [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Update Tags : pour chaque registre, des tags nommés → listes d'ids numériques (VarInt) — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Blocs et objets non synchronisés** : registres intégrés, « The client and server implicitly agree on which numeric IDs correspond to which entries » ; ces ids « can and often do change between versions » ; depuis 1.14 la table peut être exportée par les data generators. « The global block state palette assigns a numeric identifier to every block state of every block » — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data) ; [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Sauvegarde** : chaque section de chunk a un `block_states` = `palette` + `data` (indices bit-packés dans des longs, minimum 4 bits, pas de chevauchement entre longs, `data` omis si palette à 1 entrée). La palette stocke des **noms** de block states (compound `id` + `properties`, ou simple chaîne pour l'état par défaut ; renommés depuis `Name`/`Properties` en 26.3 snapshot 7). Racine `DataVersion` = « Version of the chunk NBT structure » — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- Composants d'objets (Java, format introduit en 1.20.5, l'ancien format NBT étant documenté « before 1.20.5 ») : « Every item type (item ID) has a set of default data components » ; une pile ne stocke que ses écarts : « Default components are not saved on individual item stacks » ; « not all characteristics of items are covered by data components », certaines restent liées à l'id d'objet — [minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)

### Inferences
- Le modèle à copier pour un MMO : **nom namespacé = identité stable** (disque, fichiers de contenu), **id numérique = détail de session** (réseau), fixé par une table envoyée au login. Minecraft ne le fait que pour les registres dynamiques parce que ses blocs sont codés en dur ; un jeu dont les blocs sont en données doit l'appliquer aussi aux blocs.
- Le mécanisme « Known Packs » (envoyer seulement les noms + un identifiant de pack/version, le client ayant déjà les données) correspond à un **hash de registre** dans le handshake : si le client a le même contenu (même hash), le serveur n'envoie que la table nom→id, voire rien.
- Le modèle « composants par défaut par type + écarts par pile » est un bon patron pour les objets : la définition d'objet en données donne les valeurs par défaut, l'instance en base ne stocke que les écarts.

### Gaps
- Je n'ai pas retrouvé sur le wiki les versions exactes où chaque registre (damage_type 1.19.4, enchantment 1.21, etc.) est devenu data-driven : la page Registry ne donne pas ces dates. À ne pas citer sans source.
- Le rôle de DataFixerUpper dans la migration des sauvegardes n'est pas décrit sur la page Chunk format.
- Bedrock (blocs custom data-driven via add-ons) non vérifié.

## Q2. Luanti (ex-Minetest) : `register_node`, mapping id↔nom par monde, alias, nœuds inconnus

### Takeaway
Luanti assigne les content ids (`u16`) à l'exécution, au fil de l'enregistrement ; ils ne sont garantis stables que pendant l'exécution. Sur disque, **chaque mapblock (16³) embarque sa propre table id→nom** ; au chargement, les ids locaux sont réécrits en ids globaux, et un nom inconnu reçoit un id « factice » qui conserve le nom, donc rien n'est perdu à la ré-écriture. Sur le réseau, les blocs partent en ids globaux, et le serveur envoie toutes les définitions de nœuds au client (`TOCLIENT_NODEDEF`).

### Cited Findings
- « A Content ID is a unique integer identifier for a specific node type… After registration of a node, its Content ID will remain the same throughout execution of the mod. » Constantes intégrées : `CONTENT_UNKNOWN`, `CONTENT_AIR`, `CONTENT_IGNORE` — [Luanti lua_api.md, Content IDs](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `core.get_content_id(name)` / `core.get_name_from_content_id(id)` font la conversion — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Alias : « `core.register_alias(alias, original_name)`… From now on, you can use `alias` to refer to the item `original_name` » ; `register_alias_force` désenregistre un objet existant du même nom ; « This can be used for maintaining backwards compatibility. » Les mapgens utilisent aussi des alias (`mapgen_stone` → `default:stone`) — [Luanti lua_api.md, Aliases](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Élément spécial `"unknown"` : « An item that represents every item which has not been registered » ; `"ignore"` représente les mapblocks non chargés — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Champs de définition de nœud (proches de nos besoins sim/rendu) : `drawtype = "normal"`, `tiles = {…6 faces}`, `use_texture_alpha`, `paramtype`, `sunlight_propagates = false`, `walkable = true -- If true, objects collide with node`, `pointable = true`, `diggable = true -- If false, can never be dug`, `liquidtype`, `groups = {crumbly=3, soil=1}` — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Chargement : les mods sont chargés au démarrage serveur via `init.lua` ; « Running this script should register everything it wants to register » ; ordre via `depends` dans `mod.conf` — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Format disque : table nom-id **par mapblock** (version 29+ : après le timestamp, `u8 name_id_mapping_version` = 0, `u16` nombre d'entrées, puis `u16 id`, `u16` longueur, octets du nom ; le tout compressé zstd) ; « The mapping maps node content IDs to node names » ; `content_width` = 2 octets depuis le format 24 (`u16[4096]`). Aucune table globale par monde n'est documentée (`map.sqlite` ne contient qu'une table `blocks`) — [Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Code source : `MapBlock::correctBlockNodeIds` (« Unknown ones are added to nodedef ») réécrit chaque id local via la table du bloc ; si le nom n'est pas défini, `allocateUnknownNodeId(name)` → `m_nodedef->allocateDummy(name)` ; un id sans nom dans la table lève `SerializationError`. `MapBlock::serialize` n'écrit la table nom-id que si `disk` ; pour le réseau, les données partent en ids globaux sans table — [luanti src/mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp) ; [luanti src/server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp)
- Protocole : `TOCLIENT_NODEDEF = 0x3a`, « serialized NodeDefManager (zstd-compressed) » — [luanti src/network/networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h)

### Inferences
- Le schéma Luanti s'adapte presque tel quel à nos chunks à palette : sur disque, la **palette locale du chunk stocke des noms** (ou des ids d'une table par monde) ; au chargement on remappe **seulement la palette**, pas les 32 768 indices bit-packés. Coût O(taille de palette) au lieu de O(blocs), un avantage par rapport au remappage par nœud de Luanti (16³ ids bruts).
- « Nœud inconnu préservé » est le comportement à copier : retirer un pack de contenu ne doit pas effacer les blocs d'un monde ; ils deviennent un bloc `unknown` (solide, incassable ? à décider) qui garde son nom et réapparaît si le pack revient.
- Les alias sont le mécanisme de renommage : `alias "old:name" -> "new:name"` dans les données, appliqué à la résolution des noms (chargement de chunks, inventaires, recettes).

### Gaps
- Je n'ai pas vérifié comment le client Luanti affiche un nœud inconnu (texture « unknown node ») : non documenté dans les pages lues.

## Q3. Veloren, Vintage Story, Hytale, Terasology

### Takeaway
Veloren charge ses données en RON via le crate `assets_manager` (cache, rechargement à chaud, fusion de plugins), mais ses **types de blocs restent un enum Rust** (`BlockKind`, `#[repr(u8)]`). Vintage Story est le modèle le plus complet de contenu JSON : codes namespacés, groupes de variantes avec propriétés `…ByType` à jokers, et **patchs JSON (RFC 6902 étendue)** pour que plusieurs mods modifient le même asset. Hytale (2025) pousse le « server-side first » : contenu en JSON côté serveur, pas de mods client, le client reçoit tout du serveur.

### Cited Findings
- Veloren : `veloren_common_assets` s'appuie sur `assets_manager` ; trait `AssetExt` avec `load` (handle `&'static`, spécificateurs pointés comme `"core.ui.backgrounds.city"`), `load_cloned`, `load_expect` (panique : « Failed loading essential asset »), `load_or_insert_with` ; RON via le wrapper `Ron` d'`assets_manager` ; `load_rec_dir` charge un répertoire récursivement ; feature `plugins` : `register_tar`, `Concatenate`/`MultiRon` fusionnent les données RON du système de fichiers et des plugins ; le cache gère le hot reload (« the passed cache registers with hot reloading ») ; racine des assets via `VELOREN_ASSETS` ou à côté de l'exécutable — [veloren common/assets/src/lib.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/assets/src/lib.rs)
- Veloren `BlockKind` est un enum Rust `#[repr(u8)]` (`Air = 0x00`, `Water = 0x01`, `Rock = 0x10`…), avec des plages alignées pour des tests bit à bit : « `is_fluid` is just `block_kind & 0x0F == 0` (this is a very common operation used in meshing that could do with being *very* fast) » — [veloren common/src/terrain/block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)
- `assets_manager` 0.13.10 (2026-08-01) : indépendant de Bevy ; features optionnelles `ron ^0.12`, `serde_json`, `toml ^1.0`, `serde_yaml ^0.9`, `notify ^8.0` (hot reload), `tar`, `gltf`, `image` — [crates.io API, assets_manager](https://crates.io/crates/assets_manager)
- Vintage Story, variantes : `variantgroups` (code + liste d'états, ex. `type: raw, burned` → `bowl-raw`, `bowl-burned`) ; « Most properties can have …ByType added to the end » ; les clés ByType acceptent des jokers, « A wildcard of "*" will simply satisfy every object », évaluées « from top to bottom » ; ensuite les `{variant}` entre accolades sont substitués — [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing) ; [VS wiki, Variants](https://wiki.vintagestory.at/index.php/Modding:Variants) ; [VS wiki, Block Variants tutorial](https://wiki.vintagestory.at/Modding:Content_Tutorial_Block_Variants) (tutoriels vérifiés pour la version 1.20.4)
- Vintage Story, patchs : fichiers dans `assets/<domaine>/patches`, champs `file` (ex. `game:entities/animal/mammal/wolf-adult`), `op`, `path`, `value` ; opérations RFC 6902 `add/remove/replace/move/copy` + `addmerge` (1.19.4, recommandé) et `addeach` ; `"side": "server"|"client"` ; chemin `/drops/-` pour ajouter en fin de tableau sans écraser les ajouts d'autres mods ; « Patching the patches does not work » — [VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Hytale (Slikey, directeur technique, nov. 2025) : 4 catégories de mods dont « Data Assets - JSON files » qui « Drive gameplay behaviour and define core content » (blocs, objets, PNJ, génération du monde, tables de loot) ; Java `.jar` pour les plugins serveur ; « we don't intend to support any client mods » ; « Server-side first », les joueurs rejoignent un serveur moddé « without downloading external mods or juggling client packs » ; un Asset Editor couvre la plupart des types d'assets (limites : PNJ, worldgen, interactions) ; la gestion des dépendances entre plugins, packs et mondes est citée comme point douloureux et priorité — [hytale.com, Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Hytale : l'arborescence exacte des packs (`Server/Item/Items/` vs `Server/Blocks/`…) diverge selon les guides non officiels — [CurseForge support, Adding a block](https://support.curseforge.com/support/solutions/articles/9000273180-adding-a-block) ; [hytalemodding.dev](https://hytalemodding.dev/en/docs/guides/plugin/creating-block)

### Inferences
- Veloren montre qu'un projet Rust de référence garde les **propriétés critiques pour la perf/le déterminisme en code** (enum) et met en données le reste. Pour nous, compromis possible : le registre en données produit des **tables plates indexées par `BlockId`** (`Vec<BlockFlags>`), ce qui donne la même vitesse qu'un test bit à bit tout en restant data-driven.
- Le modèle Hytale (« server-side first », pas de mods client, le serveur pousse le contenu) est celui qui correspond à un MMO autoritaire : le client ne doit jamais être la source d'une définition de gameplay.
- Les patchs Vintage Story ne valent le coût qu'avec des mods tiers ; pour un développeur solo, inutile au départ (YAGNI).

### Gaps
- Terasology : pas étudié faute de budget de recherche ; je n'ai pas de source.
- Format exact de transfert des assets Hytale serveur→client : non décrit dans le billet officiel.
- Je n'ai pas trouvé où Veloren charge ses définitions de sprites/couleurs de blocs en RON (fichier précis non vérifié).

## Q4. Ids numériques stables : table nom→id persistée par monde vs ids globaux compilés ; ajout/retrait de mod ; migration ; palettes locales

### Takeaway
Les deux références sérieuses **ne persistent jamais d'ids numériques nus** : Minecraft écrit des noms dans la palette de chaque section, Luanti écrit une table nom-id dans chaque mapblock. Les ids numériques sont des index d'exécution (Luanti) ou de session réseau (registres synchronisés Minecraft). Avec des palettes locales, la remappe est bon marché (seule la palette change).

### Cited Findings
- Minecraft : palette de section = noms de block states, `data` = indices dans la palette — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- Minecraft : les ids numériques des registres intégrés « can and often do change between versions » ; ceux des registres synchronisés sont fixés par l'ordre du paquet de la session — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Luanti : table nom-id par mapblock sur disque, remappée au chargement (`correctBlockNodeIds`), noms inconnus → id factice qui garde le nom (`allocateDummy`) ; réseau en ids globaux — [luanti src/mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp) ; [Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Luanti : le content id n'est garanti identique que « throughout execution of the mod » — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

### Inferences (recommandation pour le projet)
- Trois espaces d'ids distincts, à ne pas confondre :
  1. **Nom** (`"core:stone"`) : identité stable, dans les fichiers de contenu, alias, recettes, et sur disque.
  2. **`BlockId(u16)` d'exécution** : index dense dans les tables du registre, attribué au démarrage du serveur dans un **ordre déterministe** (ex. tri par nom, ou ordre de chargement des packs puis tri par nom ; jamais l'ordre d'itération d'une `HashMap`, cf. invariant 5).
  3. **Id réseau** : le plus simple est d'**envoyer au login la table ordonnée des noms** (comme Registry Data) ; l'id réseau = `BlockId` du serveur. Le client construit son registre à partir de cette liste + de ses fichiers visuels, et rejette la connexion si un nom lui manque (ou affiche un bloc « unknown »). Un hash du contenu dans le handshake permet de détecter un client désynchronisé.
- **Disque** : deux options défendables. (a) Palette locale du chunk sérialisée en noms (Minecraft) : simple, robuste, un peu plus gros (compense par zstd/lz4). (b) Table nom→id persistée **par monde** (en base, ajout seulement, jamais de réutilisation d'id) + palette en ids de cette table : plus compact, une seule table à maintenir. Avec (b), au démarrage on construit `world_id → runtime BlockId` et on remappe la palette de chaque chunk au chargement. Dans les deux cas, ne jamais persister un `BlockId` d'exécution brut.
- **Mod retiré** : le nom ne se résout plus → `BlockId` « unknown » réservé qui garde le nom d'origine dans une table annexe, pour le réécrire tel quel (approche Luanti). **Mod ajouté** : nouveaux noms ajoutés en fin de table, rien à migrer. **Renommage** : alias dans les données. **Changement de structure** : numéro de version de format du chunk (comme `DataVersion`) et migration explicite.
- `BEDROCK = BlockId(u16::MAX)` dans `game_sim/src/edit.rs` deviendrait une propriété `breakable = false` d'un bloc nommé ; garder `AIR = 0` comme seul id réservé (Luanti a aussi des constantes fixes `CONTENT_AIR/UNKNOWN/IGNORE`), plus éventuellement `UNKNOWN`.

### Gaps
- Pas de source publique trouvée sur la stratégie d'ids de Vintage Story ou de Hytale pour les mondes sauvegardés.
- Aucune mesure publique trouvée sur le coût de stocker des noms vs ids dans des palettes compressées.

## Q5. Formats de fichiers en Rust (fin 2026) : RON, TOML, JSON, KDL, YAML

### Takeaway
Pour un auteur de contenu Rust, **RON** (enums et structs natifs, commentaires, erreurs avec ligne/colonne) ou **TOML** (très lisible, erreurs avec span, mais enums imbriqués et tableaux de tables verbeux) sont les choix sûrs. JSON n'a pas de commentaires mais c'est le seul avec un vrai écosystème de schéma (schemars + validation dans l'éditeur). YAML est à éviter côté serde classique (`serde_yaml` et `serde_yml` dépréciés). KDL est mûr comme parseur mais son intégration serde/derive est moins standard.

### Cited Findings (versions crates.io au 2026-12-07)
- `ron` 0.12.3 (2026-10-28) — [crates.io API](https://crates.io/crates/ron). `ron::error::SpannedError { pub code: Error, pub span: Span }`, `Span { start: Position, end: Position }` — [docs.rs ron SpannedError](https://docs.rs/ron/latest/ron/error/struct.SpannedError.html), [docs.rs ron Span](https://docs.rs/ron/latest/ron/error/struct.Span.html) ; `Position { pub line: usize, pub col: usize }` — [ron src/error.rs](https://raw.githubusercontent.com/ron-rs/ron/master/src/error.rs)
- `toml` 1.2.3+spec-1.1.0 (2026-11-25), `toml_edit` 0.25.21, `serde_spanned` 1.1.3 — [crates.io](https://crates.io/crates/toml). `toml::de::Error` expose `message()` et `span() -> Option<Range<usize>>` (offsets d'octets) — [toml src/de/error.rs](https://raw.githubusercontent.com/toml-rs/toml/main/crates/toml/src/de/error.rs)
- `serde_json` 1.0.157 (2026-12-07) ; `serde_json::Error::line()` / `column()` — [crates.io](https://crates.io/crates/serde_json) ; [serde_json src/error.rs](https://raw.githubusercontent.com/serde-rs/json/master/src/error.rs)
- `json5` 1.3.8 (JSON avec commentaires) — [crates.io](https://crates.io/crates/json5)
- `schemars` 1.2.3 : « Any generated schema _should_ match how serde_json would serialize/deserialize », et respecte les attributs `#[serde(...)]` (`rename_all`, `deny_unknown_fields`, `default`, `untagged`…) — [crates.io](https://crates.io/crates/schemars) ; [schemars README](https://raw.githubusercontent.com/GREsau/schemars/master/README.md)
- `jsonschema` 0.65.0 (validation d'un document contre un schéma) — [crates.io](https://crates.io/crates/jsonschema)
- `serde_path_to_error` 0.1.20 : chemin (ex. `blocks[3].color`) de l'élément qui a échoué — [crates.io](https://crates.io/crates/serde_path_to_error)
- `kdl` 6.7.1 (« formatting/whitespace/comment-preserving »), `knus` 3.4.1 (derive), `facet-kdl` 0.42.0 — [crates.io kdl](https://crates.io/crates/kdl), [knus](https://crates.io/crates/knus), [facet-kdl](https://crates.io/crates/facet-kdl)
- YAML : `serde_yaml` 0.9.34+deprecated (2024-03-25) ; `serde_yml` 0.0.13 : « DEPRECATED — `serde_yml` is unmaintained » ; `serde-saphyr` 3.0.0 (2026-12-06) « emphasizing panic-free parsing » — [crates.io serde_yaml](https://crates.io/crates/serde_yaml), [serde_yml](https://crates.io/crates/serde_yml), [serde-saphyr](https://crates.io/crates/serde-saphyr)
- Validation de règles métier : `garde` 0.23.0, `validator` 0.21.0 ; rapport d'erreurs : `miette` 7.6.0 (dernière publication 2025-04-27) — [crates.io garde](https://crates.io/crates/garde), [validator](https://crates.io/crates/validator), [miette](https://crates.io/crates/miette)

### Inferences
- Pour ce projet, RON est le choix le plus naturel (déjà utilisé par Veloren et Bevy ; mappe directement `enum Shape { Cube, Cross }` ; erreurs ligne/col). TOML si l'on veut le format le plus lisible pour un non-développeur et des fichiers plats (un bloc = une table `[[block]]`). JSON + `schemars` seulement si on veut l'autocomplétion/validation dans VS Code via un schéma généré (`cargo xtask` peut générer le schéma).
- Toujours `#[serde(deny_unknown_fields)]` sur les structs de contenu : une faute de frappe dans un champ doit être une erreur, pas un défaut silencieux.
- Validation en deux étapes : serde (syntaxe et types, avec position) puis une passe Rust à la main (références croisées : une recette cite un objet inexistant, doublons de noms, > 65 535 blocs) qui renvoie une erreur typée `thiserror` listant toutes les erreurs. `garde`/`validator` sont superflus pour quelques règles.

### Gaps
- Je n'ai pas vérifié la qualité des messages d'erreur de `knus`/`facet-kdl` ni la stabilité de l'API `facet` (0.x).
- Pas de comparatif sourcé de lisibilité entre formats pour des auteurs de contenu : jugement d'ingénierie seulement.

## Q6. Conception du chargement : système d'assets Bevy vs chargeur serde simple ; validation ; ordre déterministe

### Takeaway
Les données de gameplay (propriétés de blocs pour `game_sim`, serveur headless) doivent être chargées par un **chargeur serde synchrone sans Bevy**, au démarrage, avant le premier tick ; le système d'assets Bevy (asynchrone, `file_watcher` pour le hot reload) convient au contenu **visuel** côté client, éventuellement via `bevy_common_assets` 0.18 (compatible Bevy 0.20).

### Cited Findings
- Bevy 0.20.1 : un `AssetLoader` est implémenté sur un type de chargeur séparé, enregistré par `App::register_asset_loader` ; chargement asynchrone en tâches de fond, état via `LoadState` / `AssetServer::is_loaded_with_dependencies` ; hot reload : « To enable asset hot reloading on desktop platforms, enable `bevy`'s `file_watcher` cargo feature », basculable via `AssetPlugin::watch_for_changes_override` ; « While it has limited uses in published games, it is very useful when developing » — [docs.rs bevy::asset](https://docs.rs/bevy/latest/bevy/asset/index.html)
- `bevy_common_assets` 0.18.0 (2026-10-09) ↔ Bevy 0.20 (table de compatibilité du README) ; dépend de `bevy_app`, `bevy_asset`, `bevy_reflect` ^0.20 ; features optionnelles `ron ^0.12`, `toml ^1.1.2`, `serde_json`, `serde_yaml ^0.9` (déprécié), `postcard`, `csv`… — [bevy_common_assets README](https://raw.githubusercontent.com/NiklasEi/bevy_common_assets/main/README.md) ; [crates.io](https://crates.io/crates/bevy_common_assets)
- `bevy_asset_loader` 0.28.1 (2026-10-13) — [crates.io](https://crates.io/crates/bevy_asset_loader) (compatibilité Bevy 0.20 non vérifiée)
- Veloren utilise un cache d'assets hors moteur (`assets_manager`) partagé entre client et serveur, avec hot reload — [veloren common/assets/src/lib.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/assets/src/lib.rs)

### Inferences
- Règles du dépôt (AGENTS.md) : `game_voxel` et `game_protocol` interdisent Bevy ; `game_sim` interdit I/O et horloge. Donc : les **types** du registre (`BlockDef`, `BlockRegistry`, tables `Vec<…>` indexées par `BlockId`) vivent dans un crate sans Bevy (`game_voxel`, ou un nouveau crate `game_content` qui demanderait un ADR et une entrée dans `cargo xtask deps-check`) ; la **lecture des fichiers** se fait dans `game_server` / `game_client` (ou une fonction `parse(&str)` pure dans le crate de contenu, l'I/O restant dans les binaires) ; `game_sim` reçoit le registre construit, en `Resource`, et ne fait que des lectures.
- Ordre déterministe : charger les fichiers triés par chemin, trier les définitions par nom namespacé, puis attribuer les `BlockId` ; stocker dans `Vec`/`BTreeMap`. Même contenu ⇒ même table ⇒ même hash, ce qui rend le hash utilisable dans le handshake et dans les tests de déterminisme.
- Hot reload : ne pas l'offrir pour les données de gameplay en jeu en ligne (les `BlockId` et la prédiction changeraient sous les pieds du client) ; au plus, en dev, pour les couleurs/textures via `file_watcher` côté client.
- Séparation à la Minecraft « data pack / resource pack » : `content/blocks/*.ron` (gameplay, serveur autoritaire, propriétés partagées avec la prédiction) vs visuels client (couleur de palette toon, texture, modèle) dans un fichier séparé ou une section `visual` ignorée par le serveur. Le serveur n'envoie que les noms (et éventuellement les propriétés de gameplay utiles à la prédiction) ; les visuels sont livrés avec le client.

### Gaps
- Comportement exact de `bevy_common_assets` avec `deny_unknown_fields` et rapport d'erreurs : non vérifié.

## Q7. Héritage, templates, variantes : rester simple

### Takeaway
Vintage Story montre le haut de gamme (groupes de variantes, `…ByType` à jokers, substitution `{variant}`, patchs JSON) ; Minecraft s'en sort avec des valeurs par défaut par type + écarts (composants). Pour un développeur solo, `#[serde(default)]` sur des structs bien choisis couvre l'essentiel ; on ajoute les variantes (produit cartésien de groupes) seulement quand une famille (laines de 16 couleurs, planches par essence) le justifie.

### Cited Findings
- Variantes VS : `variantgroups` → codes générés (`bowl-raw`, `bowl-burned`), propriétés `…ByType` avec jokers évalués de haut en bas, puis substitution `{groupe}` — [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing) ; [VS wiki, Variants](https://wiki.vintagestory.at/index.php/Modding:Variants)
- Patchs VS RFC 6902 + `addmerge`/`addeach` — [VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Minecraft : composants par défaut par type d'objet, seules les valeurs non par défaut sont sauvegardées sur la pile — [minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)
- Luanti : `groups = {crumbly=3, soil=1}` comme mécanisme de catégorisation (équivalent des tags Minecraft) — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) ; tags Minecraft envoyés au client via Update Tags — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

### Inferences
- Étape 1 (suffisante pour le projet actuel) : un fichier RON par pack, liste de `BlockDef { name, solid, breakable, placeable, transparent, color }` avec `#[serde(default)]` donnant les valeurs d'un bloc plein standard ; tags/groupes en `Vec<String>` pour les recettes et outils.
- Étape 2 (quand une famille apparaît) : un champ `variants: { color: [red, blue, …] }` développé par une fonction pure et testée (proptest : nombre de blocs générés = produit des cardinalités, noms uniques).
- Éviter l'héritage multi-niveaux (`parent: "..."`) et les patchs tant qu'il n'y a pas de mods tiers : ils rendent l'ordre de résolution et les messages d'erreur difficiles (« Patching the patches does not work » chez VS).

### Gaps
- Pas de source primaire sur un mécanisme de `parent`/héritage dans les modèles Minecraft (resource packs, `parent` des modèles de blocs) consultée ici : non vérifié.
