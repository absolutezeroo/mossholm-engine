---
name: server-authority-review
description: Fournit une checklist de revue anti-triche et sécurité pour tout chemin d'entrée client du serveur MMO. Elle couvre la session, les bornes et la validation des messages, le débit (token bucket), la portée et la ligne de vue, les cooldowns côté serveur, les machines d'état, le rejeu et l'idempotence, le travail non borné (DoS), les paniques, les fuites d'informations par la réplication et les opérations économiques. Elle produit un rapport de constats classés par gravité et les tests de rejet à écrire. À utiliser avant de terminer tout changement qui ajoute ou modifie un handler de message client, une intention de joueur, la validation de mouvement, l'édition de blocs, l'inventaire, l'échange, le chat ou l'authentification, ou sur demande d'audit de sécurité ou d'anti-cheat.
---

# Revue d'autorité serveur

Principe : **un client modifié peut envoyer n'importe quel octet, à n'importe quel rythme, dans n'importe quel ordre.** Le serveur ne fait confiance qu'à son propre état. Les catégories détaillées (mouvement, blocs, inventaire, chat, combat, échange) sont dans `references/threat-checklist.md`.

Avec Claude Code, le sous-agent `reviewer` (`.claude/agents/reviewer.md`) applique cette checklist en lecture seule, avec un regard neuf : utilise-le en complément de ta propre passe.

## 1. Inventorier les chemins d'entrée

1. Liste les variantes de `ClientMessage` ajoutées ou modifiées (`git diff` sur `crates/game_protocol`).
2. Pour chacune, trouve le handler dans `game_server` et suis le flux : décodage, puis validation, puis effet sur l'état, puis persistance éventuelle, puis réplication vers les autres clients.
3. Liste aussi les entrées indirectes : composants **répliqués du client vers le serveur** (il ne devrait pas y en avoir), inputs, handshake, reconnexion.

## 2. Checklist par chemin (chaque point : OK, KO ou sans objet)

**A. Décodage et bornes**
- [ ] Taille du paquet plafonnée avant désérialisation.
- [ ] Chaînes et listes bornées au décodage (`BoundedString`, `BoundedVec`).
- [ ] Flottants : NaN et ±inf rejetés. Valeurs hors plage (angle, index de slot, quantité ≤ 0) rejetées.
- [ ] Aucun `unwrap`, `expect`, `panic!` ni indexation `[i]` sur une donnée reçue.

**B. Identité et autorisation**
- [ ] L'acteur est déduit de la **connexion ou session**, jamais d'un champ du message.
- [ ] Propriété vérifiée (l'objet, l'entité ou le slot appartient bien à l'acteur).
- [ ] Permission de zone ou de claim (bâtiment protégé, zone sûre).

**C. Plausibilité physique et temporelle**
- [ ] Portée : distance entre la position **serveur** de l'acteur et la cible ≤ maximum (marge de lag explicite et documentée).
- [ ] Ligne de vue si pertinent (pas d'action à travers les murs).
- [ ] Cooldowns et durées mesurés en ticks serveur. Une durée annoncée par le client est ignorée.
- [ ] Mouvement : déplacement par tick ≤ vitesse max × dt + tolérance, pas de traversée de voxels solides, gravité respectée.

**D. Machine d'état**
- [ ] L'action est-elle permise dans l'état courant (mort, assis, en échange, en chargement, en téléportation) ?
- [ ] Ordre : un message reçu « trop tôt » (avant le handshake, après la déconnexion logique) est rejeté.

**E. Débit, rejeu, idempotence**
- [ ] Token bucket par connexion **et** par type de message. Seuils documentés.
- [ ] Un message rejoué (même numéro de séquence, même clé d'idempotence) ne produit pas deux fois l'effet.
- [ ] Rejet : compteur et log `debug` ; déconnexion après un seuil ; pas de `warn` à chaque paquet.

**F. Travail borné (anti-DoS)**
- [ ] Aucune valeur client ne pilote une boucle, une allocation ou une requête DB sans plafond (rayon de chunks, nombre d'éléments, pagination).
- [ ] Files par client bornées : en cas de débordement, on lâche ou on déconnecte, la mémoire ne grossit pas.
- [ ] Aucune action client ne déclenche de travail bloquant dans le tick (DB, disque).

**G. Économie et persistance**
- [ ] Tout transfert d'objet ou de monnaie tient dans **une** transaction (skill `persistence-change`).
- [ ] Pas de fenêtre « retiré de A mais pas encore ajouté à B » observable ou exploitable par une déconnexion.

**H. Fuites d'information**
- [ ] Les composants répliqués ne contiennent rien de privé (inventaire d'autrui, position d'un joueur invisible, loot non révélé).
- [ ] La visibilité (AOI) filtre les entités hors de portée. Pas de wallhack possible par simple lecture du trafic.
- [ ] Les messages d'erreur renvoyés au client ne révèlent pas d'information interne.

**I. Logs et secrets**
- [ ] Pas de mot de passe, jeton ni donnée personnelle dans les logs. IP seulement au niveau `debug`, ou hachée.

## 3. Tests à exiger

Pour chaque règle de validation, **un test de rejet** sur une App serveur headless : message construit à la main et envoyé au handler, puis assertion que l'état est inchangé et que le compteur de rejet a augmenté. Plus un test du cas nominal. Cas types :

- hors portée ; pas propriétaire ; cooldown non écoulé ; état interdit ;
- débit dépassé (N+1 messages dans la fenêtre) ;
- rejeu du même message ;
- valeurs extrêmes (NaN, i32::MIN, longueur max + 1).

Fuzz du décodeur : voir la skill `add-network-message`.

## 4. Format du rapport

```markdown
| Gravité | Emplacement | Problème | Scénario d'exploitation | Correction |
|---|---|---|---|---|
| bloquant | game_server/src/actions/break_block.rs:42 | portée non vérifiée | un client casse des blocs à 200 m | comparer à MAX_REACH depuis la position serveur |
```

Gravités :
- **bloquant** : triche, dupe, crash ou DoS faciles ;
- **important** : exploitable sous conditions ;
- **mineur** : défense en profondeur.

Puis la liste des points vérifiés sans problème. Ne fabrique pas de constat s'il n'y en a pas.

## Pièges

- Valider côté client « pour l'UX » et oublier côté serveur : la validation client n'est qu'un confort.
- Utiliser la position annoncée par le client pour vérifier la portée : c'est la position serveur qui compte.
- Bannir automatiquement dès la première anomalie de mouvement : le lag produit des faux positifs. Corrige (snap-back), compte et journalise, puis sanctionne sur la répétition.
- Penser qu'un message « rare » n'a pas besoin de limite de débit : c'est justement celui qu'on spamme.
