---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0002 : Serveur autoritaire, simulation à pas fixe de 30 Hz

## Contexte et problème

Dans un MMO, un client modifié peut envoyer n'importe quoi. Il faut aussi choisir une fréquence de simulation compatible avec un combat de type RPG (mêlée, distance) et le coût CPU de centaines de joueurs sur une seule machine.

## Facteurs de décision

- Sécurité : ne jamais faire confiance au client.
- Réactivité ressentie : la prédiction masque la latence.
- Coût CPU par tick et bande passante.
- Simplicité.

## Options envisagées

1. Client autoritaire sur son mouvement, le serveur vérifiant la plausibilité (modèle Minecraft).
2. **Serveur autoritaire sur tout, inputs-only pour le mouvement, prédiction client du joueur local.**
3. Lockstep déterministe pair à pair.

Fréquences envisagées : 20 Hz (référence Minecraft, non vérifiée), **30 Hz** (Veloren : `const TPS: u64 = 30`), 64 Hz (défaut de bevy_replicon), 128 Hz (FPS compétitifs comme VALORANT).

## Décision

Option retenue : **2 à 30 Hz**.
- Le serveur simule `game_sim` en `FixedUpdate` avec `Time<Fixed>` réglé à 30 Hz (le défaut des bibliothèques réseau est 64 Hz : **à surcharger explicitement**).
- Le client envoie des inputs numérotés par tick (non fiable, redondant) et des intentions validées (fiable).
- Fréquence d'envoi : chaque tick pour les entités proches, tous les 2 à 4 ticks pour les entités lointaines (priority accumulator, ADR 0003).

> Résumé : dans le contexte d'un MMORPG voxel non compétitif, face à la triche et au coût serveur, nous choisissons un serveur autoritaire à 30 Hz avec prédiction locale pour obtenir sécurité et réactivité, en acceptant le coût de la réconciliation et d'une simulation partagée strictement déterministe.

### Conséquences

- `game_sim` doit être déterministe (INV-05) : c'est le prix de la prédiction sans corrections permanentes.
- Validation systématique côté serveur de chaque intention : portée, ligne de vue, cooldowns mesurés en ticks, débit (INV-02).
- `Tick(u32)` : à 30 Hz, le compteur déborde au bout d'environ 4,5 ans de fonctionnement continu. Acceptable, mais les comparaisons se font avec `wrapping_sub` si on veut être robuste.
- Surcharge : en cas de dépassement du budget de tick, on préfère un ralentissement contrôlé (façon TiDi) à une file de ticks qui s'allonge. Le mécanisme reste à concevoir quand le besoin apparaîtra.
- Les timers que les joueurs comparent à une montre réelle (enchères, événements) utilisent l'horloge murale côté serveur, pas les ticks.
- Les constantes de gameplay de `game_sim` (gravité, traînée, accélération, vitesse de saut, cooldowns, coyote time) sont exprimées **par tick** (ADR 0007). Changer les 30 Hz oblige à toutes les redériver : une traînée `d` devient `d^(30/H)`, une accélération en blocs/tick² est multipliée par `(30/H)²`. (Ajouté le 2026-12-07.)

### Confirmation

- Métrique « durée du tick » (p50, p99) exposée par le serveur. Budget : p99 < 50 % de 33 ms avec la charge cible.
- Test de rejeu : le même enregistrement d'inputs produit le même état final.
- Remettre en cause si le combat demande une précision d'impact que 30 Hz ne permet pas (mesure avec des bots et netem).

## Avantages et inconvénients des options

### 1. Mouvement autoritaire côté client
- Pour : simple, pas de réconciliation.
- Contre : téléportation et speedhack à détecter après coup, avec des faux positifs.

### 3. Lockstep
- Pour : peu de bande passante.
- Contre : inadapté à des centaines de joueurs qui vont et viennent ; un client lent ralentit tout le monde.

## Points à confirmer et références

- 20 ou 30 Hz ? Mesurer le coût CPU par tick avec N bots avant de figer.
- Mouvement entièrement simulé côté serveur, ou position client vérifiée ? Proposition : inputs-only.
- Gambetta, *Client-Server Game Architecture* ; Veloren `server-cli/src/main.rs` ; Riot, *Peeking into VALORANT's Netcode* ; CCP, *Time Dilation*.
