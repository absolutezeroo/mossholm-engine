---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Contenu modulaire et mods voxel.md`)
---

# ADR-0013 : Scripts de mods en Wasm côté serveur, sur wasmtime, avec un contrat WIT (component model)

> Direction approuvée par l'utilisateur le 2026-12-07. Le choix du component model / WIT plutôt qu'une ABI « core » + postcard est une **décision de l'utilisateur** du même jour. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

Les données (ADR 0009 à 0012) ne suffisent pas pour certains mods : un bloc qui explose quand on le casse, un objet à usage spécial, une commande. Il faut un runtime pour du **code tiers** sur un serveur exposé à Internet : isolé, borné en CPU et en mémoire, qui ne casse pas l'autorité serveur (INV-01, INV-02) ni le tick (INV-09). Il faut aussi choisir la forme du contrat hôte ↔ mod, qui sera un contrat public versionné pour les auteurs de mods.

## Facteurs de décision

- Isolation de code hostile et limites CPU et mémoire fiables.
- Déterminisme des limites (un mod qui dépasse son budget le dépasse au même endroit en test et en production).
- Langages accessibles aux auteurs de mods, dont C# pour un développeur venant de .NET.
- Contrat hôte ↔ mod typé et versionné.
- Support Windows (développement) et Linux (production), suivi des correctifs de sécurité.

## Options envisagées

1. **wasmtime, contrat en WIT (component model).**
2. wasmtime, ABI Wasm « core » écrite à la main, événements et commandes en postcard dans la mémoire linéaire.
3. wasmi (interpréteur), ABI « core ».
4. mlua + Luau.
5. Rhai ou Rune.
6. bevy_mod_scripting, extism, ou bibliothèques Rust dynamiques (`abi_stable`).

## Décision

Option retenue : **1**.

- **Côté serveur uniquement.** Les scripts tournent dans `game_server` (module `mods`, extrait en crate seulement si le temps de compilation l'impose). Ni `game_client` ni `game_sim` ne dépendent de wasmtime. Le code de mod reste **hors de la prédiction client** : un mod influence la prédiction seulement par des données déclaratives (drapeaux, plus tard des propriétés en virgule fixe) lues par des systèmes Rust de `game_sim`. Un effet scripté non prédit est corrigé par la réplication après un aller-retour.
- **wasmtime, version LTS épinglée.** La politique officielle : une version majeure le 20 de chaque mois, les versions multiples de 12 sont des LTS supportées 24 mois, les autres 2 mois, correctifs de sécurité reportés sur toutes les versions supportées. La ligne visée est **48.x** (48.0.0 publiée le 2026-08-20). Le tableau des versions courantes n'a pas pu être lu : 48 comme LTS est **déduit** de la règle et du fait que 48.0.11 et 36.0.24 sont sortis le 2026-12-04 avec 50.0.4 et 51.0.1, alors que la 49 n'a plus reçu de correctif. À confirmer dans les notes de version avant l'ajout à `[workspace.dependencies]`. Fin de support déduite : vers août 2028 ; LTS suivante attendue : 60.
- **Cranelift sur x86-64, jamais Winch.** Cranelift et `x86_64-pc-windows-msvc` / `x86_64-unknown-linux-gnu` sont Tier 1. Les deux évasions critiques du 2026-04-09 visaient Winch et Cranelift aarch64 ; « not affected by either » pour Cranelift x86-64. Un serveur aarch64 (Tier 2, non fuzzé en continu) n'exécute pas de mods sans nouvelle revue.
- **Contrat hôte ↔ mod en WIT (component model).** Un paquet WIT versionné, dans le dépôt (`wit/`, nom du paquet à fixer), définit le *world* des mods : les **exports** du mod sont des hooks (par exemple `on-block-broken(pos, block, player) -> list<command>`), les **imports** sont des fonctions hôtes en lecture seule (`get-block`, `block-name`). L'hôte génère ses liaisons avec `wasmtime::component::bindgen!`, les mods avec wit-bindgen ou un outil `componentize`. La version du paquet WIT est l'`api_version` du manifeste (ADR 0011).
  - Le monde WIT n'utilise **que des entiers** pour les grandeurs de simulation (positions `s32` en 1/4096 de bloc, ADR 0007) : aucun `f32`/`f64`, pour garder la porte d'un Wasm prédit.
  - Le contrat hôte ↔ mod n'utilise pas postcard : la sérialisation y est l'ABI canonique du component model. L'ADR 0004 reste la règle sur le fil réseau.
- **Pas de WASI réel.** Aucune capacité (fichiers, réseau, horloge murale, aléa du système) n'est fournie. `WasiCtxBuilder::new()` de `wasmtime-wasi` n'est **pas** utilisé tel quel : par défaut il donne les horloges de l'hôte et un aléa non seedé. Les chaînes d'outils de plusieurs langages produisent pourtant des composants qui importent WASI 0.2 (componentize-dotnet ajoute par exemple `wasi:cli/environment`). L'hôte peut donc fournir des **bouchons** pour une petite liste d'interfaces fixée à l'étape D2 : environnement vide, sorties redirigées vers le journal avec un plafond, horloge dérivée du `Tick`, aléa seedé. Tout autre import fait échouer l'instanciation : le mod est désactivé et l'erreur journalisée.
- **Limites** :
  - un `Store` par mod, avec `StoreLimits` explicites (`memory_size` est illimité par défaut ; 64 Mio proposés), et `trap_on_grow_failure` ;
  - du **fuel** par appel de hook (`consume_fuel`, désactivé par défaut) : déterministe, sans thread minuteur ; pas d'epochs (basés sur le temps réel) ;
  - un **budget total par tick** ; au-delà, les appels restants sont reportés au tick suivant ;
  - un nombre maximal de commandes par appel.
- **API « événements en entrée, commandes validées en sortie ».** Un mod ne modifie jamais l'état directement : il renvoie des commandes (`set-block`, plus tard `spawn-entity`, `give-item`). Des systèmes Rust du serveur les valident comme des intentions client (bornes du monde, nom de bloc existant dans le registre, plafonds) puis les appliquent par les chemins existants ; les objets passent par le chemin transactionnel (INV-08).
- **Un trap ne fait jamais paniquer le serveur.** Fuel épuisé, mémoire dépassée, valeur illisible ou import refusé : le mod est désactivé et l'incident journalisé (INV-03).
- **Précision de l'INV-09** : un appel de hook borné par le fuel est du calcul pur, sans I/O ; il est autorisé dans le tick sous le budget par tick. Le travail lourd (worldgen) part hors tick. La compilation des modules se fait au démarrage, jamais dans le tick.
- **Plus tard, si besoin** : du code de mod partagé et exécuté dans la prédiction (`game_sim`) exige **son propre ADR** (exception à l'INV-17, modules identiques à l'octet inclus dans le hash de contenu, runtime déterministe, ABI en entiers, point de trap du fuel identique).

> Résumé : dans le contexte d'un serveur autoritaire exposé à Internet qui doit exécuter du code de mod tiers, face aux risques d'évasion, de déni de service et de contournement de l'autorité, nous choisissons wasmtime côté serveur (Cranelift x86-64, LTS épinglée, sans WASI réel, fuel et `StoreLimits` par mod) avec un contrat WIT « événements en entrée, commandes validées en sortie », pour obtenir un contrat typé et versionné ouvert à plusieurs langages, en acceptant un outillage de guests encore jeune, la surface d'attaque des transcodages du component model et la fermeture de la voie wasmi pour une éventuelle prédiction.

### Conséquences

- Positif : contrat typé et versionné par WIT, liaisons générées des deux côtés au lieu d'une ABI écrite à la main.
- Positif : mods écrivables en Rust, C/C++, C# (native AOT), Go et MoonBit via wit-bindgen, en JavaScript via componentize-js et en Python via componentize-py.
- Positif : les mods restent dans le modèle d'autorité déjà vérifié par la skill `server-authority-review`.
- Négatif : outillage des guests jeune et inégal :
  - componentize-dotnet se dit « under heavy development », dépend de paquets préversion et du SDK .NET 10+, et produit des composants WASI 0.2 ;
  - MoonBit « is still evolving » ; le générateur TinyGo n'est plus maintenu (migrer vers Go) ; le support Java a été retiré ;
  - les composants Python et JavaScript embarquent un interpréteur (taille et coût non mesurés) ;
  - wit-bindgen est en 0.x (0.64.0), donc sujet à des ruptures.
- Négatif : surface d'attaque propre au component model. Le 2026-04-09, quatre advisories modérés le visaient (transcodage de chaînes : CVE-2026-34941, CVE-2026-35195, CVE-2026-34942 ; levée d'une valeur `flags` : CVE-2026-34943). D'où l'épinglage d'une LTS et le suivi des advisories GHSA.
- Négatif : wasmi, réserve naturelle pour un Wasm prédit, ne mentionne pas le component model dans son README. Une prédiction de code de mod passerait donc par wasmtime en mode déterministe sur le client, ou par une ABI « core » séparée : à trancher dans l'ADR dédié.
- Négatif : surcoût du fuel et coût d'un appel hôte ↔ mod non chiffrés dans les sources : à mesurer.
- Code et agents :
  - nouvelle dépendance `wasmtime` (et éventuellement `wasmtime-wasi` pour les bouchons) dans `[workspace.dependencies]`, `cargo deny check`, à l'étape D1 ;
  - nouvel invariant INV-17 (code de mod côté serveur seulement, jamais de code vers le client, commandes de mod validées) et précision de l'INV-09 dans `docs/INVARIANTS.md` ;
  - termes « component model », « WIT », « WASI », « fuel », « hook », « commande de mod » dans `docs/GLOSSARY.md` ;
  - cible Rust des guests (`wasm32-wasip2`, Rust ≥ 1.82 selon wit-bindgen) à faire valider avant de l'ajouter à `rust-toolchain.toml` (étape D4).

### Confirmation

- Guests de test (étape D2) : boucle infinie → fuel épuisé ; bombe mémoire → limite ; import WASI non autorisé → instanciation refusée ; valeur invalide → rejet ; le serveur ne panique jamais.
- App headless (étape D3) : un mod « bloc explosif » modifie le monde ; commande hors du monde refusée ; budget par tick dépassé → appels reportés ; revue `reviewer`.
- `cargo xtask deps-check` (à étendre) : ni `wasmtime` ni `wasmi` dans `game_client` ou `game_sim`.
- `cargo deny check` sur la version épinglée ; montée sur chaque advisory GHSA de wasmtime.
- À remettre en cause si un langage de guest visé ne peut pas produire de composant sans imports WASI réels, si l'outillage C# reste inutilisable, ou si le coût par appel rend le budget par tick intenable.

## Avantages et inconvénients des options

### 1. wasmtime + WIT
- Pour : component model Tier 1 dans wasmtime ; contrat typé et versionné ; multi-langage ; Windows Tier 1 ; politique LTS.
- Contre : outillage des guests jeune ; transcodages de chaînes, point chaud des advisories de 2026 ; pas de wasmi.

### 2. wasmtime + ABI « core » + postcard
- Pour : cohérent avec l'ADR 0004 ; évite les transcodages du component model ; garde la porte de wasmi ouverte.
- Contre : ABI et sérialisation à écrire et versionner à la main ; SDK à fournir pour chaque langage de guest, donc en pratique Rust seulement.

### 3. wasmi
- Pour : interpréteur déterministe, deux audits externes, fuel intégré.
- Contre : plus lent qu'un JIT, pas de component model mentionné : on retombe sur l'option 2.

### 4. mlua + Luau
- Pour : seul dialecte Lua dont le sandbox vise le code hostile, langage connu des moddeurs.
- Contre : sandbox « not formally proven », mémoire illimitée par défaut, isolation dans une même VM non garantie, nombres en `f64` ; dépend de code C/C++.

### 5. Rhai / Rune
- Pour : Rust pur, budgets d'opérations, Rhai `only_i32` + `no_float`.
- Contre : un seul langage de script, pas d'outillage multi-langage ; Rhai retiré de bevy_mod_scripting en 0.24.

### 6. bevy_mod_scripting, extism, dylibs
- bevy_mod_scripting : accès réflexif à tout composant `Reflect`, à l'opposé d'une API par capacités.
- extism 1.41.0 : dépend de `wasmtime ^49`, en retard sur les correctifs de sécurité.
- `abi_stable` : aucune isolation (« a benign source »), pas de déchargement. Rejeté.

## Points à confirmer et références

- **À vérifier** : LTS 48 dans le tableau « Current Versions » de la politique de version (déduction ci-dessus).
- **À vérifier** sur un prototype (étape D2) : fuel et `StoreLimits` s'appliquent aux instances de composants comme aux modules « core » (même `Store`), ce que la page `wasmtime::component` ne dit pas.
- Liste exacte des bouchons WASI tolérés et comportement de chaque chaîne d'outils (Rust `wasm32-wasip2`, componentize-dotnet, componentize-py avec `--stub-wasi`, componentize-js) : à établir à l'étape D2.
- Nom et premier numéro de version du paquet WIT ; politique de compatibilité (une seule version majeure supportée à la fois au départ).
- Évasions Cranelift ARM64 d'octobre 2026 (CVE-2026-115889, CVE-2026-115893) : sources secondaires seulement, GHSA primaires non lus.
- Vérifié le 2026-12-07 : politique de version et tiers sur docs.wasmtime.dev (*stability-release*, *stability-tiers*) ; advisories du 2026-04-09 sur bytecodealliance.org ; versions crates.io (wasmtime 51.0.1, 48.0.11, 36.0.24 ; wasmtime-wasi 51.0.1 ; wit-bindgen 0.64.0 ; wasmi 2.0.5) ; README de wit-bindgen (langages, `wasm32-wasip2`, Rust ≥ 1.82) ; README de componentize-dotnet et componentize-py ; docs.rs `wasmtime::component` et `WasiCtxBuilder` (51.0.1).
- Rapport `reports/Contenu modulaire et mods voxel.md` et notes `research_notes/Contenu modulaire et mods voxel/scripting_runtimes.md`.
