# Journal du protocole reseau

Une entree par incrément de `PROTOCOL_VERSION` (la plus recente en haut).
Format : `## v<N> — AAAA-MM-JJ` puis la liste des changements sur le fil et l'ADR associe si besoin.

## v1 — 2026-12-07

- Ajout de `MoveInput { yaw: u16, buttons: u8 }` : input de mouvement d'un tick (client vers serveur). `yaw` couvre un tour complet sur 16 bits ; `buttons` : bit 0 avant, 1 arrière, 2 gauche, 3 droite, 4 saut (maintenu), 5 sprint, 6 accroupi, bit 7 inutilisé. Toute combinaison est valide ; au plus 4 octets encodés. Pas encore enregistré dans `game_net`. Sémantique : ADR 0008 ; entiers sans flottant : ADR 0007.

## v0 — 2026-12-07

- Version initiale (aucun message defini).
