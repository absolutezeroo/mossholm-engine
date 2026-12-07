# Invariants

Règles qui ne se négocient pas dans une PR. Pour en changer une, il faut un ADR.
La colonne « Vérifié par » distingue ce qui est **appliqué mécaniquement** (lint, test, CI, hook) de ce qui repose sur la **revue**. Le but est de faire migrer un maximum de lignes vers une vérification mécanique.

| ID | Invariant | Pourquoi | Vérifié par |
|---|---|---|---|
| INV-01 | Le serveur fait autorité sur tout l'état du monde. Le client envoie des intentions et des inputs, jamais des états. | Un client modifié peut envoyer n'importe quoi. | Revue (skill `server-authority-review`, sous-agent `reviewer`). Forme des messages dans `game_protocol` : les intentions ne contiennent pas d'état résultant. |
| INV-02 | Chaque message client est borné (taille, longueurs, plages, NaN), limité en débit et validé (session, propriété, portée, cooldown, état) avant de toucher l'état. | Triche, DoS, crash. | Tests de rejet obligatoires par handler. Fuzz des décodeurs (nightly). Revue. |
| INV-03 | Pas de `unwrap`/`expect`/`panic!` dans `game_protocol`, `game_server`, `game_persistence` hors tests. Pas d'indexation non vérifiée sur des données réseau. | Une panique sur un paquet hostile équivaut à un crash ou un DoS. | `clippy::unwrap_used`/`expect_used`/`panic` (warn, `-D warnings` en CI). `clippy::indexing_slicing` dans `game_protocol`. Tests autorisés via `clippy.toml`. |
| INV-04 | Aucun `unsafe` dans le workspace. | Solidité mémoire, revue impossible pour un débutant Rust. | `unsafe_code = "forbid"` (`[workspace.lints]`). |
| INV-05 | `game_sim` est déterministe : pas d'horloge murale, pas de RNG non seedé, pas d'itération de `HashMap`/`HashSet` std, pas d'I/O. Positions et vitesses en entiers à virgule fixe (`i32` en 1/4096 de bloc, ADR 0007), pas de fonctions transcendantes `f32`/`f64` (`sin`, `cos`, `atan2`, `powf`, `exp`, `mul_add`…) : table de sinus entière pour le yaw, `f32` réservé au rendu. | La prédiction client et le rejeu doivent reproduire exactement le calcul du serveur, sur toute plateforme (la libm varie). Les tests ne doivent pas être instables. | `crates/game_sim/clippy.toml` (`disallowed-methods` pour l'horloge et les fonctions transcendantes `f32`/`f64`, `disallowed-types` pour `HashMap`/`HashSet`). Tests de rejeu à seed fixe, golden d'une trajectoire. Mélange du schedule en CI. |
| INV-06 | Tout changement du format sur le fil incrémente `PROTOCOL_VERSION`, ajoute une entrée dans `PROTOCOL_CHANGELOG.md` et met à jour les tests golden. Variantes ajoutées à la fin, pas de `#[non_exhaustive]`. Un nouveau channel ou une sémantique modifiée exige un ADR. | postcard n'est pas auto-descriptif : un décalage de version donne des données corrompues, pas une erreur. | `cargo xtask protocol-check` en CI (sur les PR). Snapshots insta des octets. Handshake qui rejette une version différente. |
| INV-07 | Exception `unsafe` : seulement dans un crate dédié `crates/game_unsafe_<sujet>`, créé par un ADR. Ce crate n'hérite pas du lint `forbid` : il a sa propre table `[lints]`, avec `unsafe_code = "deny"` puis `#[allow]` local, et un commentaire `// SAFETY:` sur chaque bloc (`clippy::undocumented_unsafe_blocks`). Miri en CI nightly. | `forbid` ne peut pas être surchargé par un `allow` interne. | ADR et revue. Lint `undocumented_unsafe_blocks`. |
| INV-08 | Tout transfert d'objet ou de monnaie entre propriétaires se fait dans **une** transaction SQL : verrous, vérifications, écriture et audit `item_events`. Chaque objet a un `ItemId` unique. Les opérations d'échange sont idempotentes. | Duplication d'objets (« dupe ») ou perte définitive. | Tests de concurrence (`persistence-change`). Revue. |
| INV-09 | Aucun appel bloquant (DB, fichier, compression lourde, réseau synchrone) dans un système du tick. | Un tick en retard dégrade le jeu pour tout le monde. | Revue. Métrique de durée du tick. `clippy::await_holding_lock`. |
| INV-10 | Les identifiants qui sortent du processus (réseau, disque) sont nos newtypes, jamais `bevy::Entity`. | `Entity` est local au `World` et réutilisé après despawn. | Revue. Types de `game_protocol`. |
| INV-11 | Règles de dépendances entre crates (voir `ARCHITECTURE.md`). En particulier : serveur sans rendu, client sans persistence, crates purs sans Bevy, `game_sim` sans réseau. | Temps de compilation, sécurité, testabilité. | `cargo xtask deps-check` en CI. |
| INV-12 | Les migrations SQL commitées ne sont jamais modifiées. | Une base déjà migrée ne rejouera pas la modification : schémas divergents. | Hook Claude `protect-files`. Revue pour les autres agents. |
| INV-13 | Pas de secret dans le dépôt ni dans les logs (mots de passe, jetons, clés, IP en clair au niveau `info`). | Fuite de comptes. | `.gitignore`. Règles `deny` Claude sur `.env*`/`secrets/`. Revue. (À ajouter : gitleaks en CI.) |
| INV-14 | Une dépendance est déclarée dans `[workspace.dependencies]` et héritée (`dep.workspace = true`). Bevy y est déclaré avec `default-features = false`. | Une seule version par crate, montée de Bevy en une fois, serveur sans rendu. | Revue. `cargo deny check` (doublons, licences, `bincode` interdit). |
| INV-15 | Un snapshot insta modifié est accepté par un humain, jamais par un agent. | Accepter un snapshot revient à déclarer correct un comportement nouveau. | Règle `ask` dans `.claude/settings.json` sur `cargo insta accept`/`review`. En CI, `INSTA_UPDATE=no` fait échouer tout snapshot divergent. |

## Exceptions temporaires

Lister ici toute exception en cours, avec sa date de fin et l'issue associée. Une exception sans date n'est pas une exception.

| Invariant | Où | Pourquoi | Jusqu'à |
|---|---|---|---|
| — | — | — | — |
