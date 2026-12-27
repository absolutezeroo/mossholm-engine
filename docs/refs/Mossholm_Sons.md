# Mossholm · Sons, ambiances et acoustique

**Guide de conception** · 27 décembre 2026 · Révision `e2adffe`

**Priorité.** Une action doit avoir une seule source sonore identifiable. Pour une porte mécanique, utiliser la transition d’état pour le déclic, l’état actif pour le moteur et l’acoustique du lieu pour la réverbération. Déclencher aussi le déclic depuis Luau risquerait de le jouer deux fois.

## 1. Les couches existantes

| Emplacement | À y définir |
|---|---|
| `assets/audio/<nom>.ogg` | Enregistrement Ogg Vorbis. Mono pour une source localisée, stéréo pour une ambiance enveloppante |
| `assets/sounds/<nom>.ron` | Variantes, volume, hauteur, portée, catégorie, concurrence et traitement acoustique |
| `assets/sound_sets/<nom>.ron` | Famille de matériaux, chocs, pas, pose, casse, escalade, chute et autres actions. `muffles` et `echoes` caractérisent la matière |
| `assets/blocks/<nom>.ron` | Famille réutilisée et exceptions du bloc. `changed` pour une transition, `given_off` pour les événements sporadiques, `goes_on` pour un son entretenu |
| `assets/ambiences/<nom>.ron` | Conditions de lieu, biome, météo, heure, hauteur, luminosité, espace clos, fluide et fondus |
| Animations, personnages, emotes et thème | Pas particuliers, accessoires, gestes et commandes d’interface |
| `responds` ou `sounds.play` | Son demandé par une règle serveur ou un script quand le client ne peut pas le déduire |

## 2. Définir un son

Exemple adapté de la spécification. Préparer les trois enregistrements dans le pack avant l’essai.

```ron
(
    files: ["step_grass_1", "step_grass_2", "step_grass_3"],
    volume: (0.5, 0.7),
    pitch: (0.9, 1.1),
    heard_from: 16,
    category: players,
)
```

`files` permet de 1 à 32 variantes. Le lecteur évite deux répétitions immédiates si plusieurs prises existent. La référence donne un volume de 0 à 4, une hauteur de 0,25 à 4, une portée de 1 à 128 blocs et `at_once` de 1 à 16, avec 4 par défaut. Un fichier est limité à 1 Mio, 120 secondes et 8 à 48 kHz. Vérifier la source et les droits des enregistrements du pack.

### Exemple de raccordement à la porte

Fragment pour son apparence. Les trois sons doivent être déclarés et les noms d’états doivent correspondre à ceux du bloc.

```ron
sounds: (
    set: "wood",
    changed: [
        (when: {"open": true}, sound: "door_opens"),
        (when: {"open": false}, sound: "door_closes"),
    ],
),
```

Pour la porte de temple, remplacer les prises par un cliquet métallique court et un arrêt plus grave. Ajouter la boucle du moteur uniquement si le bloc expose réellement un état de mouvement. Une porte ouverte immobile doit rester silencieuse.

## 3. Comment le lieu modifie le son

Le client analyse le volume d’air autour de l’écoute et les passages accessibles. Une ligne directe masquée déclenche des vérifications voisines. Un poteau ne doit pas étouffer toute une source. Un chemin par une ouverture peut déplacer la direction apparente vers cette ouverture. La réverbération combine des traitements approchés. Deux joueurs peuvent entendre une ambiance aléatoire différente.

La spécification donne les repères suivants. Les confirmer dans le profil réellement utilisé.

| Limite documentée | Ce qu’il faut surveiller |
|---|---|
| 48 voix simultanées configurables, répétition regroupée sur 40 ms | Une pluie de chocs peut masquer une alerte |
| 16 sons serveur les plus proches par joueur et par tick dans la limite de cinq chunks | Un événement distant demandé par script peut être filtré |
| Deux calculs d’écho par image | Les autres réemploient un résultat proche |
| 0,5 ms sur le fil de l’image et 10 ms en arrière-plan | Seuils de réexamen prévus dans l’ADR, sans mesure revendiquée ici |

## 4. Améliorations proposées

- **P0 · Inspecteur audio.** Afficher la source, le fichier retenu, la portée, la catégorie, le gain après obstacle et le motif de suppression. Inclure un compteur des doublons client et serveur.
- **P0 · Accessibilité.** La documentation reporte les sous-titres sonores. Prévoir une clé de traduction par événement, une flèche directionnelle, un regroupement des répétitions et un filtre par catégorie.
- **P1 · Priorités de mixage.** Donner une place aux alertes proches lorsqu’une usine occupe les voix. Évaluer les alertes perdues avant d’augmenter leur nombre.
- **P1 · Musique.** La catégorie `music` existe. Tester d’abord des ambiances musicales avec fondu, puis envisager une coordination entre exploration, combat et menus.
- **P2 · Spatialisation avancée.** Comparer la localisation avant/arrière au casque avant de justifier un autre traitement.

## 5. Protocole d’écoute

1. Utiliser `F3+A` pour recharger le pack. Introduire volontairement une référence invalide dans une copie de test et vérifier le maintien du dernier ensemble valide.
2. Rejouer la porte à distance fixe, ouverte, derrière un mur puis derrière une ouverture latérale. Comparer direction et niveau.
3. Passer d’une forêt à une grotte sous la pluie. Vérifier le fondu, les sons d’eau et la disparition des oiseaux selon les conditions.
4. Déclencher 100 mécanismes en même temps. Mesurer les voix actives et les alertes perdues. Répéter avec le son coupé, puis sans périphérique audio.
5. Ouvrir puis fermer la porte depuis deux clients. Compter une attaque sonore par transition et par auditeur.

## Références du dépôt

- [docs/pack-reference/sounds.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/sounds.md)
- [docs/pack-reference/sound-sets.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/sound-sets.md)
- [docs/pack-reference/ambiences.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/pack-reference/ambiences.md)
- [docs/specs/sounds.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/specs/sounds.md)
- [crates/game_client/src/sounds.rs](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/crates/game_client/src/sounds.rs)
- [docs/adr/0084-sounds-are-described-by-packs-and-the-client-works-out-how-t.md](https://github.com/absolutezeroo/mossholm-engine/blob/e2adffebd788b77d27341f6126d71c559fc59ee7/docs/adr/0084-sounds-are-described-by-packs-and-the-client-works-out-how-t.md)

Lecture statique du code et des documents de cette révision. Les scénarios de validation sont proposés, sans résultat de test revendiqué.
