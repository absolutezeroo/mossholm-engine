---
name: add-network-message
description: Décrit pas à pas l'ajout ou la modification d'un message réseau client-serveur du MMO voxel. Couvre l'enum ClientMessage/ServerMessage dans game_protocol, le choix du channel (fiable ou non), les bornes et la quantification, l'incrément de PROTOCOL_VERSION et le changelog, l'enregistrement dans game_net (lightyear), la validation côté serveur, le traitement côté client, puis les tests (aller-retour proptest, golden insta des octets, taille maximale) et la cible de fuzz. À utiliser dès qu'une tâche ajoute ou change un paquet, un message, une RPC, un événement réseau, le handshake ou un champ sérialisé, ou touche crates/game_protocol.
---

# Ajouter ou modifier un message réseau

Un message traverse quatre crates : `game_protocol` (type et format), `game_net` (enregistrement), `game_server` (validation + effet), `game_client` (envoi ou affichage). Suis les étapes dans l'ordre. Les gabarits de code sont dans `references/code-templates.md`.

## 0. Avant de coder : qualifier le message

Réponds par écrit (dans la PR) à ces questions :

| Question | Conséquence |
|---|---|
| Direction : client vers serveur, ou serveur vers client ? | Client vers serveur = **entrée hostile**, étape 4 obligatoire avec la skill `server-authority-review`. |
| Intention ou état ? | Le client n'envoie **jamais** un état résultant (« j'ai ramassé l'objet »), seulement une intention (« je veux ramasser l'objet 42 »). |
| Fréquence ? | Chaque tick → channel non fiable, taille minimale, quantification. Rare → fiable ordonné. |
| Perte acceptable ? | Inputs : oui, ils sont rendus redondants. Inventaire, chat : non → fiable ordonné. Chunks, déchargements, `BlockChanged` et `EditAck` → channel `World` fiable ordonné (ADR 0003 amendé, ADR 0014). |
| Taille maximale encodée ? | Moins de 1200 octets (seuil de fragmentation). Sinon, revoir la conception, ou passer par le channel des chunks. |
| Nouveau channel ou changement de fiabilité ? | Il faut un ADR (skill `write-adr`). |

## 1. Définir le type dans `game_protocol`

1. Ajoute la variante **à la fin** de l'enum racine (`ClientMessage` ou `ServerMessage`), ou crée une struct dédiée référencée par une nouvelle variante finale.
   - postcard encode l'**index** de variante et l'**ordre** des champs : insérer au milieu ou réordonner corrompt silencieusement les échanges entre versions.
2. Types de champs :
   - identifiants : nos newtypes (`PlayerId`, `NetEntityId`, `ItemId`, `ChunkPos`), jamais `Entity` ni `usize` ;
   - positions et angles : types quantifiés (`NetPos`, angle `u16`), pas de `f32` brut ;
   - chaînes et listes : types bornés (`BoundedString<N>`, `BoundedVec<T, N>`) dont la désérialisation **rejette** un dépassement ;
   - flottants inévitables : rejeter NaN et ±inf au décodage ;
   - pas de `HashMap` (octets non reproductibles).
3. Pas de `#[non_exhaustive]` sur l'enum racine, et pas de bras `_ =>` dans les `match` des handlers : ajouter une variante doit casser la compilation partout où elle doit être traitée.
4. Documente la variante : direction, channel, fréquence attendue, ce que le serveur vérifie.

## 2. Versionner

1. Incrémente `PROTOCOL_VERSION` (`crates/game_protocol/src/lib.rs`).
2. Ajoute une entrée en tête de `crates/game_protocol/PROTOCOL_CHANGELOG.md` : `## vN — AAAA-MM-JJ`, liste des changements sur le fil, ADR éventuel.
3. Même un ajout « compatible » demande un bump : postcard n'a pas d'évolution de schéma, et `#[serde(default)]` n'aide pas.

## 3. Enregistrer dans `game_net`

- Enregistre le message et son channel dans le plugin de protocole partagé (`ProtocolPlugin`).
- La doc docs.rs de lightyear 0.31 n'est pas générée : vérifie le nom exact des méthodes d'enregistrement avec `cargo doc -p lightyear --open` ou dans les exemples du dépôt lightyear au tag 0.31. **N'invente pas l'API.**
- L'enregistrement doit être **identique** côté client et côté serveur. C'est pourquoi il vit dans `game_net`, partagé par les deux.

## 4. Handler serveur (client vers serveur)

Dans `game_server`, un système lit les messages reçus du tick et, pour chacun :

1. **Session** : l'acteur est déduit de la connexion, jamais d'un champ du message.
2. **Débit** : token bucket par connexion et par type de message. Au-delà : rejet, compteur, puis déconnexion après un seuil.
3. **Validation métier** : propriété, portée et ligne de vue, cooldown en ticks serveur, état (mort, en échange…), existence des cibles.
4. **Effet** : modifie l'état via le chemin normal (`Commands`, événements de `game_sim`). Si un objet ou de la monnaie change de propriétaire : passe par `game_persistence` en transaction (skill `persistence-change`).
5. **Rejet** : erreur typée (`ActionError::OutOfReach`…), compteur, log `debug`. Pas de `warn` à chaque paquet (DoS de logs). Pas de panique.
6. Réponse éventuelle au client : un refus explicite si l'UI en a besoin (pour annuler une prédiction).

Déroule ensuite la checklist de la skill `server-authority-review` sur ce handler.

## 5. Côté client

- Envoi : depuis l'input ou l'UI, jamais en boucle non bornée.
- Réception (serveur vers client) : traiter le message comme une **donnée** (le serveur est de confiance, mais un bug ne doit pas faire planter le client : `Result`, pas d'`unwrap`).
- Si l'action est prédite localement (casser un bloc), prévoir l'annulation en cas de refus du serveur.

## 6. Tests (obligatoires)

Dans `crates/game_protocol/tests/` :

1. **Aller-retour proptest** : `decode(encode(m)) == m` pour toute valeur générée de la variante.
2. **Golden des octets** (insta) : encodage d'une valeur fixe et représentative, snapshot dans `tests/snapshots/`. Si ce snapshot change, le format a changé : `cargo xtask protocol-check` exige alors le bump.
3. **Taille maximale** : la valeur la plus grosse possible s'encode en moins de 1200 octets (ou la limite du channel).
4. **Rejet** : longueur au-delà de la borne, NaN, index de variante inconnu, entrée tronquée. Le décodage retourne une erreur, sans paniquer.

Dans `game_server` : un test par règle de rejet du handler (hors portée, pas propriétaire, trop rapide…) et un test du cas nominal, sur une App headless.

Fuzz (nightly, hors workspace) : la cible `fuzz/fuzz_targets/decode_client_message.rs` couvre toute l'enum racine. Pour une nouvelle enum racine, ajoute une cible (gabarit dans `references/code-templates.md`), puis lance :
```sh
cargo +nightly fuzz run decode_client_message -- -max_total_time=60
```

## 7. Vérification

```sh
cargo check -p game_protocol && cargo check -p game_net
cargo nextest run -p game_protocol -p game_server
cargo insta test --check -p game_protocol     # snapshot modifié : le signaler pour revue humaine
cargo xtask protocol-check origin/main
cargo clippy --workspace --all-targets --locked -- -D warnings
```

## Pièges fréquents

- Variante insérée au milieu, champ réordonné : aucun test de compilation ne le voit. Seul le golden le détecte.
- Composant répliqué ou prédit par lightyear (`SimPos`, `SimVel`, `MoveState`…) ou ordre d'enregistrement dans `game_net/src/protocol.rs` : ce sont aussi des formats sur le fil, couverts par les goldens de `crates/game_net/tests/wire_format.rs`. Un champ ajouté ou un enregistrement déplacé change ces snapshots et exige l'incrément de `PROTOCOL_VERSION` (vérifié par `cargo xtask protocol-check`).
- `Vec<T>`/`String` non bornés : un client envoie 100 Mo et le serveur alloue. Toujours borner **au décodage**.
- `usize`/`isize` : taille dépendante de la plateforme, à proscrire.
- Positions `f32` envoyées telles quelles : bande passante et triche (NaN, téléportation). Quantifier et valider.
- Le client envoie l'identifiant du joueur dans le message : le serveur doit l'ignorer et utiliser la session.
- Un message qui déclenche un travail proportionnel à une valeur client (« envoie-moi les chunks dans un rayon de r ») : borner r côté serveur.
- Oublier l'enregistrement d'un côté (client ou serveur) : l'erreur n'apparaît qu'à l'exécution. Le test d'intégration client + serveur la détecte.
- Accepter un snapshot insta modifié sans le signaler : c'est un changement de contrat réseau.
