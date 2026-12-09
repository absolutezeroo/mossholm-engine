# Décisions d'architecture (ADR)

Un ADR = une décision, son contexte et ses conséquences. Le modèle est dans `0000-template.md`, la procédure dans la skill `write-adr`.

Tant qu'un ADR est « Proposé », la décision est une recommandation : valide-la (statut « Accepté ») ou rejette-la avant de construire dessus.

| N° | Titre | Statut |
|---|---|---|
| 0001 | [Workspace Cargo plat à manifeste virtuel](0001-workspace-layout.md) | Proposé |
| 0002 | [Serveur autoritaire à pas fixe de 30 Hz](0002-authoritative-server-tick-rate.md) | Proposé (amendé le 2026-12-07) |
| 0003 | [Pile réseau : lightyear 0.31](0003-networking-stack.md) | Proposé (amendé le 2026-12-07) |
| 0004 | [Sérialisation : postcard, bitcode pour le chemin chaud](0004-serialization.md) | Proposé (amendé le 2026-12-07) |
| 0005 | [Format de chunk : 32³ à palette](0005-chunk-format.md) | Proposé (amendé le 2026-12-07) |
| 0006 | [Persistance : SQLite, un fichier par monde, transactions d'objets](0006-persistence.md) | Proposé (amendé le 2026-12-08) |
| 0007 | [Simulation en virgule fixe à 1/4096 de bloc, sans fonctions transcendantes](0007-simulation-en-virgule-fixe.md) | Proposé |
| 0008 | [Contrôleur de personnage cinématique maison, sans moteur physique](0008-controleur-cinematique-maison.md) | Proposé |
| 0009 | [Contenu piloté par les données, `BlockId` = id de la table nom→id du monde](0009-contenu-pilote-par-les-donnees.md) | Proposé (amendé le 2026-12-07) |
| 0010 | [Crate `game_content`, pur et sans Bevy, pour les packs, les ids et le hash de contenu](0010-crate-game-content.md) | Proposé |
| 0011 | [Packs à manifeste `pack.ron`, ordre topologique départagé par l'id, namespace imposé](0011-packs-et-manifeste.md) | Proposé (amendment of 2026-12-08, one file per definition: accepted) |
| 0012 | [Le serveur envoie au client un instantané du registre vérifié par hash, jamais du code](0012-synchronisation-du-contenu.md) | Proposé (amendé le 2026-12-07) |
| 0013 | [Scripts de mods en Wasm côté serveur, sur wasmtime, avec un contrat WIT (component model)](0013-runtime-de-script-wasmtime-et-component-model.md) | Proposé |
| 0014 | [Chunks poussés par le serveur sur un channel `World` fiable ordonné, éditions acquittées par `seq` et vérifiées par révision](0014-chunks-pousses-par-le-serveur.md) | Proposé |
| 0015 | [Crate `game_worldgen` pur, sans Bevy, déterministe à partir de la seed](0015-crate-game-worldgen.md) | Proposé (amendé le 2026-12-07) |
| 0016 | [Carte globale grossière calculée au démarrage du serveur, entrée en lecture seule de la génération des chunks](0016-carte-globale-grossiere-calculee-au-demarrage-du-serveur.md) | Proposé |
| 0017 | [Eau statique, bloc `core:water` non solide posé par la génération, drapeau `LIQUID`](0017-eau-statique.md) | Proposé |
| 0018 | [Serveur intégré pour le solo et le LAN, dans un binaire `game` qui assemble `game_client` et `game_server`](0018-serveur-integre-solo-et-lan.md) | Proposé |
| 0019 | [Teinte des biomes : ids de biome par colonne dans `ChunkData`, fondu côté client dans la couleur de sommet](0019-teinte-des-biomes.md) | Proposé |
| 0020 | [Layered configuration in RON: server file, world settings locked at creation, client file](0020-layered-configuration.md) | Accepted |
| 0021 | [Block definition model: one id per state, engine behaviours selected by data, fields split by consumer](0021-block-definition-model.md) | Accepted |
| 0022 | [Block appearance: 32×32 texture array, client-side appearance files, three render buckets, box models](0022-block-appearance.md) | Accepted |
| 0023 | [Item definition model: one file per item type, optional sections, generated block items, name-keyed persistence, shared mining formula](0023-item-definition-model.md) | Accepted |
| 0024 | [Inventories authoritative in the ECS, persisted through one ordered item journal (amends ADR 0006)](0024-inventory-persistence-ordered-journal.md) | Accepted |
| 0025 | [Inventory protocol: closed slot intents with expectations, server-computed results, slot deltas on a new `Ui` channel](0025-inventory-protocol.md) | Accepted |
| 0026 | [Server-granted fly mode: a held input bit simulated in `game_sim`, gated by a replicated capability](0026-server-granted-fly-mode.md) | Accepted |
| 0027 | [Local agent debug channel: Bevy Remote Protocol on loopback, behind a dev feature, with an allowlist of methods](0027-local-agent-debug-channel.md) | Proposed |
