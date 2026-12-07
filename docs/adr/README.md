# Décisions d'architecture (ADR)

Un ADR = une décision, son contexte et ses conséquences. Le modèle est dans `0000-template.md`, la procédure dans la skill `write-adr`.

Tant qu'un ADR est « Proposé », la décision est une recommandation : valide-la (statut « Accepté ») ou rejette-la avant de construire dessus.

| N° | Titre | Statut |
|---|---|---|
| 0001 | [Workspace Cargo plat à manifeste virtuel](0001-workspace-layout.md) | Proposé |
| 0002 | [Serveur autoritaire à pas fixe de 30 Hz](0002-authoritative-server-tick-rate.md) | Proposé |
| 0003 | [Pile réseau : lightyear 0.31](0003-networking-stack.md) | Proposé |
| 0004 | [Sérialisation : postcard, bitcode pour le chemin chaud](0004-serialization.md) | Proposé |
| 0005 | [Format de chunk : 32³ à palette](0005-chunk-format.md) | Proposé |
| 0006 | [Persistance : PostgreSQL via sqlx, transactions d'objets](0006-persistence.md) | Proposé |
