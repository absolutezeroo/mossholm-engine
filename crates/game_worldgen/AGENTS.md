# game_worldgen : règles locales

Génération procédurale du monde : `WorldGenerator::new(seed, &registry)` puis `generate_chunk(pos)`. Plan : `reports/Serveur réseau et génération procédurale.md` (piste W). Tourne **uniquement sur le serveur** : le client reçoit les chunks et ne régénère jamais rien.

- **Pur** : sans Bevy, sans réseau, sans rendu (vérifié par `cargo xtask deps-check`), sans I/O, sans horloge, sans état partagé mutable. `generate_chunk` ne prend que `&self` : même seed + même registre = mêmes octets, quel que soit l'ordre ou le thread.
- **Blocs par nom** (`core:stone`…), résolus une fois dans `new` ; un bloc requis absent donne `MissingBlock`, jamais une panique ni un id codé en dur. Seul `BlockId::AIR` est figé.
- **Hasard = hash de position** : `hash::column(seed, salt, x, z)` (splitmix64 maison). Les sels viennent d'un **nom** (`hash::salt("core:bedrock")`), jamais d'un index de registre. Pas de `DefaultHasher` (algorithme non garanti stable), pas de RNG à état, pas d'itération de `HashMap`.
- **Flottants** : seulement `+ − × ÷`, `sqrt`, `abs`, `floor`/`trunc` et les conversions. Pas de `sin`/`cos`/`powf`/`exp`/`ln`/`mul_add` (précision non spécifiée selon la plateforme et la version de Rust). `fastnoise-lite` 1.1.1 respecte cette règle (lu dans sa source), mais ne promet pas une sortie identique partout : **les hashes golden sont le garde-fou**. Les splines à venir (W2) seront en Hermite cubique.
- **Bruit derrière la façade** `src/noise.rs` : c'est le seul module qui nomme `fastnoise_lite`. Changer de bibliothèque = changer ce fichier et les goldens.
- **Sortie anticipée** : un chunk entièrement au-dessus de la surface de ses colonnes est `Uniform(AIR)`, entièrement sous la couche de surface `Uniform(pierre)`. Toute nouvelle passe (densité 3D, grottes) doit élargir ces bornes, sinon les chunks uniformes deviennent faux.
- **Goldens** (`tests/generate.rs`, constantes `GOLDEN`) : FNV-1a 64 de `encode()` sur une liste fixe de chunks. Ne les mets à jour que pour un changement **voulu** de génération ou de format, et signale-le pour revue humaine. Un écart sur un seul OS = dérive flottante, à investiguer, pas à recopier.
- **Performance** : bench divan `cargo bench -p game_worldgen` ; chiffres avant/après dans la PR pour toute optimisation.
