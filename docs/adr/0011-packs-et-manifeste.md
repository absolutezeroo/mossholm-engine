---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Contenu modulaire et mods voxel.md`)
---

# ADR-0011 : Packs à manifeste `pack.ron`, ordre topologique départagé par l'id, namespace imposé

> Direction approuvée par l'utilisateur le 2026-12-07. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

L'ADR 0009 regroupe le contenu en packs, le jeu de base étant le pack `core`. Pour un auteur de mod, la forme d'un pack, la déclaration de ses dépendances, l'ordre de chargement et les règles de surcharge forment un **contrat public** : une fois des mods écrits, le changer les casse. L'ordre de chargement détermine aussi l'ordre d'attribution des ids nouveaux, donc il doit être déterministe.

## Facteurs de décision

- Déterminisme : même ensemble de packs ⇒ même ordre ⇒ mêmes ids nouveaux ⇒ même hash.
- Erreurs claires et complètes pour l'auteur de mod (toutes les erreurs d'un coup).
- Pas de conflits silencieux entre deux packs.
- Le minimum de champs qui couvre ce que font Luanti, Minecraft, Factorio, Fabric et Vintage Story.

## Options envisagées

1. **Manifeste RON minimal, tri topologique départagé par l'id, namespace imposé, surcharge entière avec dépendance dure.**
2. Ordre de chargement choisi par l'administrateur (liste ordonnée dans la configuration).
3. Surcharges par patchs structurés (RFC 6902, façon Vintage Story).

## Décision

Option retenue : **1**.

- **Forme d'un pack** : un dossier `content/<id>/` contenant `pack.ron` et des fichiers de définitions (`blocks.ron`, *amended 2026-12-08: one file per definition, `blocks/<name>.ron`, see the end of this section*, plus tard `items.ron`, `recipes.ron`, et `scripts/` pour le code serveur de l'ADR 0013). Le pack `core` a exactement la même forme.
- **Manifeste `pack.ron`** (`#[serde(deny_unknown_fields)]`) :
  - `id` : `[a-z][a-z0-9_]*`, sert aussi de namespace (`id:chose`) ; `core` est réservé au jeu de base ;
  - `version` : semver ;
  - `name` : nom affichable ;
  - `depends` : dépendances dures, id de pack → plage semver (`BTreeMap`, ordre déterministe) ;
  - `optional_depends` : même forme ; une absence donne un avertissement, une présence ajoute une contrainte d'ordre ;
  - `api_version` : version de l'API hôte des scripts (le paquet WIT de l'ADR 0013), distincte de `PROTOCOL_VERSION` ; obligatoire seulement si le pack contient des scripts.
- **Ordre de chargement** : tri topologique sur les dépendances (dures et optionnelles présentes), **départagé par l'id du pack** (ordre lexicographique), comme Factorio. L'ordre de découverte des dossiers n'a aucune influence. Un cycle, une dépendance dure absente ou une version hors plage arrête le serveur avec **la liste complète** des erreurs.
- **Namespace imposé par le chargeur** : un pack n'enregistre que des noms `son_id:*`.
- **Surcharge** : un pack peut redéfinir un nom d'un autre pack **seulement s'il déclare une dépendance dure** sur ce pack. La surcharge remplace la **définition entière** ; le dernier pack dans l'ordre de chargement gagne. L'id du monde ne change pas (il est attaché au nom, ADR 0009).
- **Pas de patchs** au départ. Les collections fusionnables (tags, groupes d'outils), quand elles existeront, fusionneront par défaut, avec un `replace: true` explicite pour remplacer.
- **Écartés** : un champ `side` / requis-côté-client (le client ne charge jamais un pack : il reçoit l'instantané du serveur, ADR 0012) et une version réseau par pack (le hash de contenu détecte toute différence).
- L'ensemble des packs chargés (id, version, hash) est enregistré dans `world_packs` (ADR 0009) ; un pack ajouté ou retiré depuis le dernier démarrage est journalisé.

**Amendment (2026-12-08, step B0 of `reports/Block system.md`, status Accepted): one file per definition.**

- Definitions live **one per file** in a folder per kind: `content/<pack>/blocks/<stem>.ron` (later `items/`, `recipes/`, `biomes/`…), replacing the single `blocks.ron` list. Sources: Minecraft data packs and Veloren assets, `research_notes/Content file layout/content_file_layout.md`.
- The id is **derived from the path**: `<pack id>:<stem>`; the definition has no `name` field, so the two can never disagree. File stems match `[a-z0-9_]+` and end in `.ron`; any other file name (upper case, extra dots, backups such as `stone.ron.bak`) or a subfolder is a load error; dotfiles are ignored. This makes case collisions between Windows and Linux impossible.
- The binaries list and **sort** the files (`read_dir` order is unspecified); `game_content` receives `(relative path, contents)` pairs and stays I/O-free. Every error names its file (`content/core/blocks/stone.ron:3:5`).
- Id assignment is unchanged (air = 0, the rest sorted by name), so the move from `blocks.ron` changes no id. Subfolders inside ids (`core:wood/oak`), templates or variants, and the override rule above applied per file come later, each addable without breaking existing packs.

> Résumé : dans le contexte de packs de contenu écrits par des tiers et chargés par le même code que le jeu de base, face au risque de conflits silencieux et d'ids non reproductibles, nous choisissons un manifeste RON de six champs, un ordre topologique départagé par l'id, un namespace imposé et des surcharges entières soumises à une dépendance dure, pour obtenir un chargement déterministe et des erreurs complètes, en acceptant de ne pas offrir de patchs fins au départ.

### Conséquences

- Positif : le même ensemble de packs donne toujours le même ordre, donc les mêmes ids nouveaux et le même hash de contenu.
- Positif : un conflit de noms entre deux packs indépendants est impossible ; une surcharge est toujours voulue et visible dans le manifeste.
- Négatif : un mod qui veut changer un seul champ d'un bloc de `core` doit recopier la définition entière.
- Négatif : un administrateur ne peut pas forcer un autre ordre de chargement.
- Code et agents : parsing, résolution et ordre dans `game_content` (ADR 0010) ; découverte des dossiers dans `game_server` (I/O dans le binaire). Termes ajoutés dans `docs/GLOSSARY.md`.

### Confirmation

- Proptest (étape B1) : l'ordre de chargement ne dépend pas de l'ordre de découverte des packs.
- Tests (étapes B1, B2) : cycle, dépendance absente, version hors plage → toutes les erreurs listées ; nom hors namespace refusé ; surcharge sans dépendance dure refusée ; surcharge avec dépendance dure appliquée, dernier gagnant.
- À remettre en cause si des mods tiers nombreux modifient les mêmes définitions : les patchs structurés deviendraient alors rentables.

## Avantages et inconvénients des options

### 2. Ordre choisi par l'administrateur
- Pour : contrôle total.
- Contre : deux serveurs avec les mêmes packs peuvent attribuer des ids différents ; erreur humaine facile.

### 3. Patchs structurés
- Pour : interopérabilité fine entre mods (Vintage Story : « significantly improve mod interoperability »).
- Contre : complexité, pièges connus (« Patching the patches does not work »), inutiles sans écosystème de mods tiers.

## Points à confirmer et références

- Syntaxe exacte des plages semver acceptées (celle du crate `semver`, `VersionReq`, 1.0.28 vérifié sur crates.io le 2026-12-07).
- Version initiale du pack `core` et politique de version (suit-elle celle du jeu ?).
- Factorio *Data lifecycle* et *Mod structure* ; Luanti `lua_api.md` (namespacing, préfixe `:`) ; Fabric `fabric.mod.json` ; minecraft.wiki *Data pack* ; Vintage Story wiki *Modinfo*, *JSON Patching*.
