---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Contenu modulaire et mods voxel.md`)
---

# ADR-0012 : Le serveur envoie au client un instantané du registre vérifié par hash, jamais du code

> Direction approuvée par l'utilisateur le 2026-12-07. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

`game_sim` tourne des deux côtés pour la prédiction (INV-05) : le client doit donc avoir **exactement** les mêmes drapeaux de blocs que le serveur, faute de quoi la collision et l'édition divergent. Avec des packs (ADR 0009, 0011), le contenu peut changer d'un serveur à l'autre sans que le code change. Il faut décider comment le client obtient le registre, comment on détecte un écart, ce qui circule (et ce qui ne circule jamais) vers le client, et où cela se place dans le handshake.

## Facteurs de décision

- Égalité exacte des tables entre client et serveur (prédiction).
- Sécurité : le client reçoit des octets non fiables d'un serveur peut-être hostile, et inversement.
- Coût des connexions répétées (cache).
- Séparation entre la version du **format** (`PROTOCOL_VERSION`) et la version du **contenu**.
- Aucun code tiers exécuté sur les machines des joueurs.

## Options envisagées

1. **Le serveur envoie un instantané du registre ; le client le vérifie par hash et le met en cache.**
2. Le client lit ses propres fichiers de packs, le handshake compare seulement un hash.
3. Mécanisme « Known Packs » de Minecraft : le client qui a déjà un pack connu n'en reçoit pas les données.

## Décision

Option retenue : **1**.

- **Hash de contenu** : `content_hash: [u8; 32]`, BLAKE3 de l'encodage canonique des définitions dans l'ordre des ids : un octet `CONTENT_HASH_VERSION` suivi de l'encodage postcard de la liste (nom, drapeaux, couleur, plus tard clé de texture). Il est calculé par `game_content::content_hash` (ADR 0010), des deux côtés, sur les **définitions** et non sur les octets reçus : le hash ne change pas si le transport change. Construit depuis des `Vec`, jamais depuis une `HashMap` : reproductible, utilisable dans les tests de déterminisme.
- **Handshake** : après la vérification de `PROTOCOL_VERSION`, le serveur annonce son `content_hash`. Si `cache/content/<hash>.bin` existe côté client et que son hash recalculé correspond, le client l'utilise ; sinon il demande l'instantané. Annoncer côté serveur (plutôt que côté client) permet au client de garder en cache l'instantané de plusieurs serveurs.
- **`RegistrySnapshot`** (message de `game_protocol`) : les définitions dans l'ordre des ids, encodées en postcard puis compressées en zstd, précédées de leur **taille compressée et décompressée déclarées**. Plafonds vérifiés avant toute allocation : nombre d'entrées ≤ 65 536, longueur d'un nom bornée, taille décompressée bornée (valeurs à fixer à l'étape C3). Le client décompresse avec un lecteur borné à la taille déclarée, décode sans panique (erreur typée), reconstruit les `BlockDef`, passe par `BlockRegistry::new` (air en premier, noms valides, pas de doublon), recalcule le hash et le compare à l'annonce **avant** de l'utiliser ou de l'écrire en cache. Tout écart déconnecte avec une erreur typée.
- Complété par l'ADR 0019 (2026-12-08) : l'instantané porte aussi les champs de teinte des blocs et la table de teintes par biome (noms et couleurs, jamais le climat ni les règles de génération) ; ils entrent dans le hash de contenu.
- **Le client reçoit les drapeaux du serveur.** En jeu en réseau, son registre vient **uniquement** de l'instantané, jamais de ses propres fichiers. La lecture locale du pack `core` par le client est réservée à la boucle locale de démo, tant qu'il n'y a pas de serveur.
- **État de pré-jeu** : le client passe par un état « chargement du contenu » avant toute réplication de chunks ou d'entités, puis envoie `Ready`. Transport : un channel fiable dédié ou des messages de pré-jeu (voir points à confirmer). L'instantané est construit et compressé **une fois** au démarrage du serveur, puis ses octets sont réutilisés pour chaque client ; rien de lourd dans le tick (INV-09).
- **Registre immuable pendant la vie du processus serveur** : changer de contenu exige un redémarrage, donc une reconnexion des clients.
- **Validation serveur** : tout `BlockId` reçu d'un client (par exemple dans une édition) est vérifié par le registre (`name(id)` / `flags(id)`), jamais indexé directement (INV-03).
- **Jamais de code vers le client.** L'instantané ne contient que des données ; les modules Wasm de l'ADR 0013 restent sur le serveur. Une exception (code partagé et prédit) exige son propre ADR.
- **Assets binaires, plus tard (étape C5)** : manifeste (chemin, hash, taille) ; le client ne demande que les hashs absents de son cache ; formats en **liste blanche** ; plafond par fichier et total, **déclarés d'avance**, le client coupe un serveur qui envoie plus que déclaré ; hash vérifié avant la mise en cache ; envoi hors tick ; miroir HTTP optionnel. Les détails seront fixés par un amendement de cet ADR au moment de l'implémenter.
- **À l'implémentation (étapes C3, C4)** : nouveaux messages et nouveau channel ou nouvelle sémantique du handshake, donc `PROTOCOL_VERSION` + 1, entrée dans `PROTOCOL_CHANGELOG.md`, tests golden, proptest aller-retour, cible de fuzz du décodeur (INV-06). Cet ADR couvre le nouveau channel.

> Résumé : dans le contexte d'une simulation prédite qui exige des tables de blocs identiques des deux côtés, face à un contenu qui varie selon les packs du serveur, nous choisissons d'envoyer au client un instantané du registre, borné, compressé, vérifié par un hash BLAKE3 et mis en cache par hash, pour obtenir des drapeaux identiques à l'octet sans jamais envoyer de code, en acceptant un état de pré-jeu et un transfert à la première connexion.

### Conséquences

- Positif : la prédiction utilise les mêmes drapeaux que le serveur par construction ; un client modifié ne peut pas « croire » d'autres drapeaux sans mispredictions, et le serveur reste l'autorité.
- Positif : les connexions suivantes au même contenu sont servies depuis le cache.
- Positif : `PROTOCOL_VERSION` ne bouge que si le format change ; un changement de contenu ne demande qu'un nouveau hash.
- Négatif : un état de pré-jeu et un message de plus dans le handshake ; un transfert de quelques dizaines de Kio à la première connexion (estimation non mesurée).
- Code et agents : nouvel invariant INV-17 (jamais de code vers le client) dans `docs/INVARIANTS.md` ; termes « hash de contenu » et « instantané du registre » dans `docs/GLOSSARY.md`. Toute modification du handler passe par la skill `server-authority-review` et le sous-agent `reviewer`.

### Confirmation

- Proptest aller-retour de `RegistrySnapshot` ; golden insta des octets ; cible de fuzz du décodeur ; instantané au-delà des plafonds refusé sans allocation.
- Test client + serveur dans le même processus (transport mémoire) : instantané altéré (hash faux) refusé et non mis en cache ; reconnexion servie depuis le cache.
- Test de déterminisme : même ensemble de packs ⇒ même `content_hash`.
- À remettre en cause si l'instantané dépasse quelques Mio (il faudrait alors un envoi par morceaux ou un mécanisme à la « Known Packs »).

## Amendement du 2026-12-07 : un état `Session` à nous, le joueur créé après `Ready`

> Direction approuvée par l'utilisateur le 2026-12-07 : il a demandé le serveur, le réseau et la génération procédurale, et fait confiance à la recherche (`reports/Serveur réseau et génération procédurale.md`). Statut toujours « Proposé ».

Constat, lu dans le code source de lightyear au tag `0.31.0` (vérifié le 2026-12-07) : **lightyear n'a pas de phase de pré-jeu**. Le cycle de vie passe par des observateurs : `On<Add<LinkOf>>` (nouveau lien), `On<Add<Connected>>` (connexion valide), puis `Disconnected`. L'exemple officiel insiste pour réagir à `Connected`, « *because there is no guarantee that the connection request we received was valid* ». Son `ProtocolCheckPlugin` ne déconnecte pas (ADR 0003, amendement du même jour).

Décision : le handshake se fait en deux étages.
1. **Format** : `PROTOCOL_VERSION` entre dans le `protocol_id` de netcode, qui refuse un client incompatible avant la connexion (ADR 0003).
2. **Contenu, notre état `Session`** *(prévu)*, composant posé par le serveur sur l'entité du lien :
   - sur `Add<Connected>`, la session passe à `AwaitingContent` et le serveur annonce son `content_hash` sur le channel de pré-jeu (`OrderedReliable`, ADR 0003) ;
   - le client répond depuis son cache ou demande le `RegistrySnapshot`, le vérifie (hash recalculé) puis envoie `Ready` ;
   - seulement alors, le serveur crée l'entité joueur (`Replicate`, `PredictionTarget` pour son propriétaire, `ControlledBy`) et commence la diffusion des chunks (ADR 0014). Le client ne reçoit donc jamais une entité ou un chunk qu'il ne sait pas encore décoder ;
   - tout écart produit un refus typé puis un `Disconnect` du seul client fautif (à vérifier par un test à deux clients, à cause du bug #1812 de 0.31.0) ;
   - avant `Ready`, tout message hors pré-jeu est rejeté et compté (INV-02) ; un client qui reste en pré-jeu au-delà d'un délai borné est déconnecté (délai à fixer).

Cela tranche le point « channel dédié ou messages de pré-jeu » : messages de pré-jeu sur le channel de pré-jeu.

**Écart temporaire assumé (étape N7 du plan)** : tant que le `RegistrySnapshot` n'existe pas (étape N8), le client compare le hash de **son pack local** au hash annoncé, et le serveur le refuse en cas d'écart. C'est contraire à la règle « en jeu en réseau, le registre du client vient uniquement de l'instantané » ci-dessus, et cela prend fin avec l'étape N8, où le client cesse de lire le pack local en réseau.

Confirmation : même contenu ⇒ même hash ; hash différent ⇒ déconnexion, l'autre client reste connecté ; aucune entité répliquée avant `Ready` (tests en mémoire, étape N7).

## Avantages et inconvénients des options

### 2. Le client lit ses propres packs
- Pour : rien à transférer.
- Contre : le joueur doit installer les mêmes packs que chaque serveur ; un écart de fichiers casse la prédiction ; le hash ne fait que constater l'échec.

### 3. « Known Packs »
- Pour : évite de transférer les données de `core` déjà connues du client.
- Contre : optimisation inutile au départ, le cache par hash rend déjà les connexions suivantes gratuites.

**Amendment (2026-12-08, English, ADR 0023):** the registry snapshot also carries item types (name, `ItemTypeId`, client-relevant sections: stack, durability max, tool, places, equip slot, timings); server-only sections (scripts, loot, fuel, economy) are never sent.

## Points à confirmer et références

- ~~**Non vérifié** : la manière dont lightyear 0.31 gère des données de handshake personnalisées et un état de pré-jeu avant la réplication.~~ Vérifié le 2026-12-07 : lightyear n'en fournit pas (voir l'amendement ci-dessous).
- Algorithme de hash : BLAKE3 proposé (`blake3` 1.8.9, vérifié sur crates.io le 2026-12-07) ; SHA-256 (`sha2` 0.11.3, vérifié le même jour) reste acceptable. À confirmer.
- Plafonds exacts (taille décompressée, longueur de nom) : à fixer à l'étape C3.
- Taille réelle d'un instantané de quelques centaines de blocs : estimation, à mesurer.
- Luanti `networkprotocol.h` (`TOCLIENT_NODEDEF`, `TOCLIENT_ANNOUNCE_MEDIA`) et `lua_api.md` ; minecraft.wiki *Registry data*, *Packets* ; Hytale *Modding Strategy* (2025-11) et *Update 7* (2026-10, tailles d'assets déclarées).
