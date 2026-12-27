# Mossholm · Luau, données de mods et transactions

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Rendre le résultat des échanges prévisible pour un auteur de mod. Dans cette révision, le traitement groupé de certaines commandes dépend de la présence d’écritures de données. Le risque concret est une boutique qui retire le prix alors que le joueur ne peut pas recevoir la récompense.

## 1. Choisir le bon point d’entrée

L’API publiée est en version 0.5.0. Les scripts des packs sont exécutés côté serveur. Les définitions Luau et la documentation sont générées avec `cargo xtask script-api`.

| Besoin | Capacités disponibles | Précaution |
|---|---|---|
| Protéger un lieu | `areas.protect`, `blocks.on_breaking`, `on_placing`, `on_using` et `blocks.refuse` | Les événements au passé arrivent après l’action |
| Piloter une machine | `blocks.params`, `blocks.on_signalled`, `blocks.data` et `blocks.set_data` | Une lecture actuelle peut être plus récente que l’événement |
| Déplacer des objets | `containers.deposit`, `withdraw`, opérations sur les cases et le contenu interne | Préférer un transfert natif à deux commandes indépendantes |
| Personnaliser une pile | `items.data`, `items.set_data` et équivalents de conteneur | Stocker la valeur du mod dans son propre espace. Une quantité physique reste une pile du moteur |
| Conserver une progression | `storage.get` et `storage.set` | Contrôler le retour et prévoir une version de schéma |
| Programmer un délai | `timers.start`, `left`, `stop`, `on_fired` | Définir les règles de remplacement d’un nom de minuterie |
| Interaction | `screens`, `commands`, `players.tell`, `sounds.play` et `particles.emit` | Vérifier le contexte courant avant tout effet coûteux |
| Simulation | `gauges`, `statuses`, `harms`, `time` et `weather` | Préserver le rôle des règles natives, notamment les résistances |

## 2. Exemple de mod · Consulter un atelier

Exemple Luau proposé à partir des signatures documentées. Il suppose un écran `atelier:poste` qui déclare une action `aide`. Ce code n’a pas été exécuté.

```lua
screens.on_pressed(function(event)
    if event.screen ~= "atelier:poste" or event.action ~= "aide" then
        return
    end
    if screens.shown(event.player) ~= event.screen then
        return
    end
    players.tell(event.player, "Choisis une recette puis remplis la grille.", 3)
end)
```

Ce contrôle suffit pour une aide sans conséquence. Un achat demande aussi de vérifier la station, la session, le stock, le prix et la place disponible au moment où le serveur l’applique.

## 3. Le contrat transactionnel à clarifier

Les règles générales indiquent qu’une commande refusée ne reprend pas les autres et ne rétablit pas `storage`. Le code comporte un chemin particulier. `writes_data` reconnaît les écritures de données sur pile, conteneur ou bloc et les dons comportant des données. Dans `scripts/run.rs`, le serveur regroupe alors certaines opérations avant les autres. Ne jamais ajouter une métadonnée factice pour obtenir une transaction.

**Proposition P0.** Offrir une commande métier d’échange atomique. Elle devrait déclarer ce qui est remis, ce qui est dû, la destination, l’identifiant de demande et le résultat. Une répétition réseau doit retourner le résultat précédent pour cette demande. Les sons, particules et messages de succès doivent suivre la confirmation. Documenter explicitement si une écriture de progression peut appartenir à la même opération.

| Cas de test | Résultat requis |
|---|---|
| Paiement insuffisant | Aucun objet créé |
| Inventaire plein après calcul du paiement | Aucun débit si la récompense complète ne peut pas entrer |
| Deux acheteurs pour une unité | Un seul achat confirmé |
| Fermeture pendant l’action | Résultat durable et consultable après reconnexion |
| Script retardé ou arrêté | Aucun succès affiché avant confirmation |

## 4. Outillage proposé

- **P0.** Tracer par mod les événements reçus, exécutés, reportés, abandonnés et l’âge du plus ancien. Afficher les refus par commande et les arrêts par dépassement.
- **P1.** Tester les migrations de `storage` sur des sauvegardes de plusieurs versions. Simuler une lecture d’une version plus récente et arrêter la migration sans écraser sa valeur.
- **P1.** Produire un exemple de pack par capacité nouvelle et vérifier les signatures de la documentation à chaque évolution de l’API.
- **P2.** Mesurer une rafale de signaux avec plusieurs mods actifs. Comparer les callbacks généraux aux événements ciblés par le composant `script`.

## Références du dépôt

- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/script-api/README.md)
- [crates/game_script/src/script.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_script/src/script.rs)
- [crates/game_server/src/scripts/run.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_server/src/scripts/run.rs)
- [docs/specs/mod-data.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/specs/mod-data.md)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
