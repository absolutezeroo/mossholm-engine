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

## Avantages et inconvénients des options

### 2. Le client lit ses propres packs
- Pour : rien à transférer.
- Contre : le joueur doit installer les mêmes packs que chaque serveur ; un écart de fichiers casse la prédiction ; le hash ne fait que constater l'échec.

### 3. « Known Packs »
- Pour : évite de transférer les données de `core` déjà connues du client.
- Contre : optimisation inutile au départ, le cache par hash rend déjà les connexions suivantes gratuites.

## Points à confirmer et références

- **Non vérifié** : la manière dont lightyear 0.31 gère des données de handshake personnalisées et un état de pré-jeu avant la réplication. À lire avant l'étape C4 ; peut faire préférer des messages de pré-jeu à un channel dédié.
- Algorithme de hash : BLAKE3 proposé (`blake3` 1.8.9, vérifié sur crates.io le 2026-12-07) ; SHA-256 (`sha2` 0.11.3, vérifié le même jour) reste acceptable. À confirmer.
- Plafonds exacts (taille décompressée, longueur de nom) : à fixer à l'étape C3.
- Taille réelle d'un instantané de quelques centaines de blocs : estimation, à mesurer.
- Luanti `networkprotocol.h` (`TOCLIENT_NODEDEF`, `TOCLIENT_ANNOUNCE_MEDIA`) et `lua_api.md` ; minecraft.wiki *Registry data*, *Packets* ; Hytale *Modding Strategy* (2025-11) et *Update 7* (2026-10, tailles d'assets déclarées).
