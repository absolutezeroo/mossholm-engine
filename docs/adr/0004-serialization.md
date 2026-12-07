---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0004 : Sérialisation postcard, bitcode réservé au chemin chaud mesuré, bincode interdit

## Contexte et problème

Il faut un format binaire compact pour les messages réseau et un format pour les données persistées. Aucun des formats compacts courants n'est auto-descriptif : le versionnage est notre responsabilité.

## Facteurs de décision

- Taille sur le fil et vitesse.
- Format par défaut des bibliothèques réseau (moins de colle).
- Maintenance du crate.
- Risque de corruption silencieuse lors d'une évolution.

## Options envisagées

1. **postcard 1.2** (nov. 2026) : défaut de lightyear et de bevy_replicon, varint, sans std possible.
2. bitcode 0.6.9 (dernière version : déc. 2025). Le plus compact du *rust_serialization_benchmark* : environ 26 % plus petit que postcard sur le jeu de données mk48 et environ 12 % sur minecraft_savedata, avec une sérialisation 2,5 à 3,6 fois plus rapide.
3. rkyv 0.8 : zéro-copie, désérialisation très rapide, mais octets plus gros.
4. bincode : **non maintenu**. La 3.0.0 (2025-12-16) est une version « pierre tombale » qui annonce l'arrêt du projet. Il existe un fork, bincode-next.
5. Bit-packing manuel pour quelques messages critiques.

## Décision

- **postcard** pour tous les messages réseau (défaut des bibliothèques).
- **bitcode** ou bit-packing manuel uniquement pour les composants les plus fréquents, **après mesure** de la bande passante, via le hook de sérialisation personnalisée de la bibliothèque réseau.
- **bincode interdit** (`deny.toml`).
- Persistance : données relationnelles en SQL (ADR 0006), blobs de chunk dans le format de l'ADR 0005 compressé en zstd. rkyv à réévaluer si le chargement des chunks devient un goulot.

Règles de versionnage (INV-06) :
- `PROTOCOL_VERSION` est échangé au handshake ; une version différente entraîne un rejet propre avec message.
- postcard encode l'**index** de variante et l'**ordre** des champs. On ajoute les variantes à la fin, on ne réordonne jamais, et toute modification incrémente la version.
- `#[serde(default)]` et `Option` n'offrent **aucune** compatibilité ascendante avec postcard.
- Pas de `usize` sur le fil. Les positions sont quantifiées : coordonnées en virgule fixe (par exemple 1/256 de bloc, relatives au chunk), angles sur 8 à 16 bits. Le serveur simule sur les valeurs quantifiées.
  - Précisé par l'ADR 0007 (2026-12-07) : l'exemple « 1/256 » est trop grossier. La simulation utilise des `i32` en 1/4096 de bloc, transmis tels quels (coordonnées monde, varint postcard), et le yaw des inputs est un `u16`.
- Un test golden (insta) des octets de chaque variante détecte tout changement de format involontaire.

**Note du 2026-12-07** (rapport `reports/Serveur réseau et génération procédurale.md` ; direction approuvée par l'utilisateur le 2026-12-07, qui a demandé le serveur, le réseau et la génération procédurale et fait confiance à la recherche) :
- Confirmé dans le code de lightyear 0.31.0 : sa sérialisation par défaut est postcard via serde. Nos messages s'enregistrent sans adaptateur ; lightyear ajoute son propre en-tête (identifiant de message, channel), que nos goldens ne couvrent pas.
- Les types de `game_voxel` qui vont sur le fil (`BlockPos`, `ChunkPos`, `SubBlockPos`, `BlockId`, `Face`, `ChunkRevision`) reçoivent `Serialize`/`Deserialize` (serde, sans Bevy : INV-11 respecté). Ils sont alors réutilisés tels quels dans `game_protocol` au lieu d'être recopiés. Leur encodage postcard entre dans les goldens : réordonner leurs champs est un changement de format (INV-06).
- Les octets d'un chunk ne passent pas par serde : ils gardent le codec de l'ADR 0005 et sont transportés comme une charge opaque bornée (ADR 0005, note du même jour ; ADR 0014).

> Résumé : dans le contexte d'un protocole binaire non auto-descriptif, face au risque de désynchronisation silencieuse, nous choisissons postcard avec version explicite et tests golden pour rester simples et compatibles avec les bibliothèques, en acceptant de gérer nous-mêmes la compatibilité, sans évolution de schéma.

### Conséquences

- Chaque PR qui touche le format met à jour le golden, la version et le changelog. Vérification : `cargo xtask protocol-check`.
- Le format de sauvegarde (blobs de chunk) a son **propre** numéro de version, distinct du protocole.

### Confirmation

Tests golden + proptest aller-retour + fuzz des décodeurs. Revoir la décision si la bande passante mesurée dépasse le budget et que bitcode apporte un gain de plus de 20 % sur les messages réels (le benchmark ne couvre pas les petits messages de quelques dizaines d'octets).

## Avantages et inconvénients des options

### postcard
- Pour : défaut de l'écosystème, compact, maintenu.
- Contre : plus lent et plus gros que bitcode.

### bitcode
- Pour : le plus compact, rapide, compresse bien.
- Contre : pas de version en 2026 au moment de la veille, intégration personnalisée nécessaire.

### rkyv
- Pour : zéro-copie, idéal pour lire des données sur disque.
- Contre : payload plus gros, API plus complexe.

## Points à confirmer et références

- Mesurer la taille réelle des messages d'état (quelques dizaines d'octets) avec postcard et bitcode.
- *rust_serialization_benchmark* (mis à jour en août 2026) ; README de bincode 3.0.0 ; crates.io.
