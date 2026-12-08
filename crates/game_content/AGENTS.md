# game_content : règles locales

Chargement des packs de contenu (`content/<pack>/pack.ron`, `blocks.ron`) vers un `BlockRegistry`, et des réglages du générateur (`worldgen.ron`, `load_worldgen`) vers des types de données simples (`WorldgenSettings`), sans logique de génération. Plan : `reports/Contenu modulaire et mods voxel.md` (étapes A4, B1 et suivantes).

- **Sans Bevy, sans I/O.** Les fonctions reçoivent le contenu des fichiers en `&str` ; ce sont `game_server` et `game_client` qui lisent le disque. Vérifié par `cargo xtask deps-check`.
- **Pas de `unwrap`/`expect`/`panic!`** hors tests : un pack de mod est une entrée non fiable. Toute erreur est typée.
- **Champs inconnus refusés** : chaque struct désérialisée porte `#[serde(deny_unknown_fields)]`. Une faute de frappe doit échouer avec sa ligne et sa colonne, jamais donner une valeur par défaut silencieuse.
- **Deux passes** : serde (syntaxe, types, position) puis `validate` (`validate_worldgen` pour `worldgen.ron`, qui reçoit le registre pour vérifier les noms de blocs), qui **collecte toutes les erreurs** au lieu de s'arrêter à la première. Une nouvelle règle de contenu s'ajoute dans `validate` avec un test.
- **Noms complets dans les fichiers** (`core:stone`), namespace égal à l'id du pack.
- **Ordre déterministe** : `core:air` en id 0, puis tri par nom. Jamais l'ordre d'une `HashMap`. Tant que la table nom→id du monde n'existe pas (étape C1), ajouter un bloc peut décaler les ids.
- Les fichiers de `content/core/` sont testés tels quels (`include_str!`) : ils doivent toujours se charger.
