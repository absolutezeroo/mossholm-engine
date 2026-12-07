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

## Amendement du 2026-12-07 : lightyear possède le tick, `game_sim::Tick` en est une copie

> Direction approuvée par l'utilisateur le 2026-12-07 : il a demandé le serveur, le réseau et la génération procédurale, et fait confiance à la recherche (`reports/Serveur réseau et génération procédurale.md`). Statut toujours « Proposé ».

Constat, lu dans le code source de lightyear au tag `0.31.0` (vérifié le 2026-12-07) :
- lightyear garde son propre compteur dans la ressource `LocalTimeline` ; il l'incrémente en `FixedFirst` (`TimelineSystems::IncrementLocal`) « *including during rollback* » et règle lui-même le pas de `Time<Fixed>` (`TimelinePlugin`).
- Lors d'une resynchronisation d'horloge, le tick peut **sauter** de plusieurs unités (`LocalTimelineShift`, « *a whole-tick discontinuity* »).
- Un rollback rejoue tout le schedule `FixedMain` (au plus `max_rollback_ticks = 20` par défaut).
- Le pas par défaut de `ClientPlugins` / `ServerPlugins` est **60 Hz** (`Duration::from_secs_f32(1.0 / 60.0)`), et non 64 Hz comme l'indiquait la décision ci-dessus (64 Hz est le réglage des exemples de lightyear).

Aujourd'hui `SimPlugin` insère `Time::<Fixed>::from_hz(30)` et incrémente `Tick` dans `advance_tick`. Laissées telles quelles, les deux horloges divergent au premier rollback ou au premier saut.

Décision :
- **`LocalTimeline` est la seule source de vérité du tick** dès que le réseau est branché. `SimPlugin` reçoit une option qui désactive `advance_tick` (et le réglage de `Time<Fixed>`) ; `game_net` ajoute en `FixedFirst`, après `TimelineSystems::IncrementLocal`, un système qui **recopie** `LocalTimeline` dans `game_sim::Tick`. `game_sim` reste sans dépendance à lightyear (INV-11). Sans réseau (tests de `game_sim`, boucle locale), `SimPlugin` garde son comportement actuel.
- **`tick_duration` est dérivé de `TICK_HZ`** (une constante `TICK_DURATION` *(prévu)* dans `game_sim`) et passé explicitement à `ClientPlugins` et `ServerPlugins`. Un test vérifie que le pas de `Time<Fixed>` vaut ce pas des deux côtés, quel que soit l'ordre d'ajout des plugins.
- Les réglages de lightyear comptés en ticks sont pensés pour 60 Hz : **à 30 Hz, ils doublent en temps réel**. Exemples : `max_rollback_ticks = 20` ≈ 667 ms, `MAX_INPUT_LOOKAHEAD_TICKS = 64` ≈ 2,1 s. Chaque réglage en ticks repris de lightyear est relu avec cette conversion.
- Tout système de `FixedMain` est rejoué pendant un rollback : aucun effet de bord côté client (son, particule, envoi d'une requête d'édition) n'y vit. Le client édite déjà hors de `FixedMain` (`RunFixedMainLoop`).

Rejeté : enregistrer `Tick` comme ressource à rollback (`add_resource_rollback`) et suivre `LocalTimelineShift` à la main, qui maintient deux sources de vérité sans avantage.

Confirmation : test en mémoire (client + serveur, étape N3) où `game_sim::Tick` égale `LocalTimeline` des deux côtés après connexion ; test du pas fixe égal ; tests existants de `game_sim` inchangés avec l'option coupée (étape N1).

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
