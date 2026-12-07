---
name: persistence-change
description: Décrit pas à pas toute modification de la persistance du MMO, dont les nouvelles migrations sqlx (jamais modifier une migration commitée), requêtes vérifiées à la compilation et cache hors ligne .sqlx, opérations d'objets et de monnaie transactionnelles anti-duplication (verrous de ligne, audit item_events, clé d'idempotence), write-behind des positions et stats, sauvegarde des chunks modifiés, pont async entre le tick Bevy et la base, et tests de concurrence. À utiliser pour toucher crates/game_persistence, le schéma SQL, une table, une requête, l'inventaire en base, un échange, l'hôtel des ventes, la sauvegarde ou le chargement de personnage ou de monde, ou pour enquêter sur une duplication ou une perte d'objets.
---

# Modifier la persistance

Décision de référence : `docs/adr/0006-persistence.md` (PostgreSQL via sqlx proposé, SQLite possible : **vérifie lequel a été accepté** avant d'écrire du SQL spécifique). Règles locales : `crates/game_persistence/AGENTS.md`.

## 1. Classer la donnée

| Type de donnée | Quand l'écrire | Comment |
|---|---|---|
| Transfert d'objet ou de monnaie (échange, vente, craft consommant, courrier, ramassage) | **immédiatement** | une transaction, verrous, audit |
| Position, stats, instantané d'inventaire non transactionnel | write-behind : toutes les 30 à 120 s, plus à la déconnexion ou au changement de zone | lot asynchrone |
| Chunk modifié | marqué sale, écrit par intervalle et au déchargement | blob zstd (format ADR 0005) |
| PNJ, mobs, état de simulation régénérable | jamais | régénéré |

Les objets au sol sont des lignes SQL, **pas** des données dans un blob de chunk. Sinon, un crash entre la sauvegarde du chunk et celle du joueur duplique ou perd l'objet.

## 2. Ajouter une migration

1. `cd crates/game_persistence && sqlx migrate add -r <verbe_objet>`. Cela crée `migrations/<horodatage>_<nom>.up.sql` et `.down.sql`.
2. **Ne modifie jamais une migration déjà commitée**, même pour une faute de frappe : écris-en une nouvelle. Le hook Claude `protect-files` le bloque. Les autres agents doivent respecter la même règle.
3. Le `up` est idempotent quand c'est raisonnable (`IF NOT EXISTS`). Le `down` défait exactement le `up`.
4. Changement destructif (suppression ou renommage de colonne) en deux temps : ajouter et migrer les données d'abord, supprimer dans une migration ultérieure, une fois le code déployé.
5. Contraintes en base plutôt que seulement dans le code : `NOT NULL`, `CHECK (quantity > 0)`, clés étrangères, `UNIQUE (item_id)`.
6. Applique en local (commande soumise à confirmation) : `sqlx migrate run`, puis `sqlx migrate revert` et de nouveau `run`, pour tester le `down`.

## 3. Requêtes

- `sqlx::query!` / `query_as!` vérifient le SQL à la compilation contre une base. La CI compile en `SQLX_OFFLINE=true` : après chaque ajout ou modification de requête, lance
  ```sh
  cargo sqlx prepare --workspace     # met à jour .sqlx/ (à committer)
  ```
  Sinon la CI échoue avec une erreur de requête introuvable dans le cache.
- Toujours des paramètres liés (`$1`, `?`). Jamais de `format!` pour construire du SQL.
- Pagination et `LIMIT` sur toute requête pilotée par une action joueur.

## 4. Opération d'objet transactionnelle (gabarit)

Exemple : transférer `item_id` de `from` vers `to`. Syntaxe Postgres ; sous SQLite, `BEGIN IMMEDIATE` et pas de `FOR UPDATE`.

```rust
pub async fn transfer_item(
    pool: &PgPool, op: OperationId, item: ItemId, from: CharacterId, to: CharacterId,
) -> Result<TransferOutcome, PersistenceError> {
    let mut tx = pool.begin().await?;

    // 1. Idempotence : si cette opération a déjà été appliquée, ne rien refaire.
    if sqlx::query_scalar!("SELECT 1 FROM applied_operations WHERE op_id = $1", op.0)
        .fetch_optional(&mut *tx).await?.is_some()
    {
        return Ok(TransferOutcome::AlreadyApplied);
    }
    // 2. Verrou + vérification de propriété dans la MÊME transaction.
    let owner = sqlx::query_scalar!("SELECT owner_id FROM items WHERE item_id = $1 FOR UPDATE", item.0)
        .fetch_optional(&mut *tx).await?
        .ok_or(PersistenceError::UnknownItem)?;
    if owner != from.0 { return Err(PersistenceError::NotOwner); }
    // 3. Écriture + audit + marque d'idempotence.
    sqlx::query!("UPDATE items SET owner_id = $1 WHERE item_id = $2", to.0, item.0).execute(&mut *tx).await?;
    sqlx::query!("INSERT INTO item_events (op_id, item_id, from_id, to_id, kind) VALUES ($1,$2,$3,$4,'transfer')",
                 op.0, item.0, from.0, to.0).execute(&mut *tx).await?;
    sqlx::query!("INSERT INTO applied_operations (op_id) VALUES ($1)", op.0).execute(&mut *tx).await?;

    tx.commit().await?;            // un drop sans commit = rollback automatique
    Ok(TransferOutcome::Done)
}
```

Règles :
- **Une** transaction couvre la vérification **et** l'écriture. Une vérification faite hors transaction (ou dans l'état ECS) puis une écriture plus tard, c'est une condition de course, donc un dupe.
- Verrouille toujours les lignes dans le même ordre (par exemple par `item_id` croissant) pour éviter les interblocages lors des échanges à plusieurs objets.
- Monnaie : entier (`BIGINT`, unité minimale), `CHECK (balance >= 0)`.
- L'état ECS du serveur n'est mis à jour **qu'après** le commit réussi (le résultat revient par channel).

## 5. Pont entre le tick et la base

- `game_server` envoie une commande (`PersistenceCommand::TransferItem { op, … , reply }`) dans un channel borné (flume) vers une tâche tokio. Il ne fait **jamais** `block_on` dans un système Bevy.
- La réponse revient par un autre channel, drainé une fois par tick, qui applique l'effet à l'ECS ou notifie le client.
- Channel plein : refuser l'action (« serveur occupé ») plutôt que bloquer ou accumuler sans limite.
- Write-behind : un système collecte périodiquement les entités sales et envoie un lot. La tâche écrit en une transaction par lot.

## 6. Tests (obligatoires)

- `#[sqlx::test]` fournit une base de test isolée par test, migrations appliquées (vérifie la configuration pour le moteur choisi).
- Pour chaque opération d'objet :
  - cas nominal ;
  - pas propriétaire, objet inconnu, quantité invalide ;
  - **rejeu** de la même `OperationId`, qui ne doit produire aucun double effet ;
  - **concurrence** : deux transferts simultanés du même objet vers deux destinataires (`tokio::join!`), exactement un succès, et l'audit contient une seule ligne ;
  - **atomicité** : une erreur injectée entre deux écritures ne laisse aucune modification partielle.
- Migrations : `up`, puis `down`, puis `up` sur une base vide, en CI si possible.

```sh
cargo nextest run -p game_persistence
cargo sqlx prepare --workspace --check     # le cache .sqlx est à jour
```

## Pièges

- Corriger une migration commitée « parce que ce n'est qu'en dev » : les bases déjà migrées divergent.
- Oublier `cargo sqlx prepare` : la CI casse en mode hors ligne.
- Deux sauvegardes séparées (retrait chez A, puis ajout chez B) : un crash entre les deux crée un dupe ou une perte.
- Vérifier la propriété dans l'ECS puis écrire en base sans re-vérifier : condition de course.
- Monnaie en `f64` : erreurs d'arrondi exploitables.
- Appeler la base depuis un système du tick : un tick figé pour tout le serveur.
- Journaliser un hachage de mot de passe ou un jeton au niveau `info`.
