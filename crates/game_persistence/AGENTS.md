# game_persistence : règles locales

Comptes, personnages, objets, monnaie et chunks modifiés. Une erreur ici duplique ou perd des objets, de façon permanente. Choix de la base : ADR 0006 (statut Proposé).

- **Migrations** (`migrations/`) :
  - on les crée avec `sqlx migrate add -r <nom>` ;
  - une migration commitée est réputée appliquée : on ne la modifie jamais, on en ajoute une nouvelle (le hook Claude le bloque, les autres agents doivent respecter la même règle) ;
  - chaque migration a son `down`, testé.
- **Toute opération qui fait changer un objet ou de la monnaie de propriétaire tient dans une seule transaction** :
  - verrouiller les lignes (`SELECT … FOR UPDATE` sous Postgres) ;
  - vérifier la propriété et les quantités ;
  - écrire le déplacement et une ligne d'audit dans `item_events` ;
  - commit.
  - On n'écrit jamais en deux temps.
- Chaque objet a un `ItemId` unique et stable. Les échanges portent une clé d'idempotence, pour qu'un message rejoué n'exécute pas l'échange deux fois.
- Appelé depuis le serveur via des channels vers des tâches tokio, **jamais** depuis un système Bevy du tick.
- Requêtes `sqlx::query!` : la CI compile en `SQLX_OFFLINE=true`, donc il faut régénérer `.sqlx/` avec `cargo sqlx prepare --workspace` après chaque changement de requête.
- Pas de SQL construit par concaténation de chaînes. Toujours des paramètres liés.
- Tests de concurrence obligatoires pour les opérations d'objets : deux échanges simultanés sur le même objet donnent exactement un succès.

Procédure : skill `persistence-change`.
