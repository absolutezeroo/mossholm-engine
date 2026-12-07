---
name: netcode-prediction
description: Explique et outille la prédiction client, la réconciliation, l'interpolation et la lag compensation du MMO avec lightyear 0.31. Couvre le choix des composants prédits ou interpolés, les inputs numérotés par tick, le rejeu des inputs non acquittés, le lissage visuel des corrections, le diagnostic des mispredictions (sources de non-déterminisme), le budget de bande passante et la priorité, et les tests sous latence et perte simulées. À utiliser pour ajouter un composant répliqué, prédit ou interpolé, régler le délai d'interpolation ou d'input, corriger un rubber-banding, une saccade ou une désynchronisation, ou travailler sur game_net et la réplication.
---

# Prédiction, réconciliation, interpolation

Décision : `docs/adr/0003-networking-stack.md` (lightyear 0.31, statut Proposé). Concepts : `docs/GLOSSARY.md`.
**La doc docs.rs de lightyear 0.31 n'a pas été générée** (la dernière doc en ligne est la 0.30.1). Les noms d'API se vérifient avec `cargo doc -p lightyear --open` ou dans les exemples du dépôt lightyear au tag 0.31. Notes et méthode : `references/lightyear-notes.md`.

## 1. Le modèle (à garder en tête)

1. Le client échantillonne l'input à chaque tick, l'envoie (non fiable, avec les N derniers inputs pour couvrir les pertes) et l'applique **tout de suite** au joueur local avec le code de `game_sim` (prédiction).
2. Le serveur applique l'input du tick N au tick N (jitter buffer de quelques ticks). Un input manquant est remplacé par le dernier connu.
3. Le serveur réplique l'état autoritaire avec le dernier tick d'input traité.
4. Le client reçoit l'état du tick N, revient à cet état (rollback), rejoue ses inputs N+1… jusqu'au présent et compare le résultat à sa prédiction. Si la prédiction était juste, rien ne change visiblement.

Spécificités lightyear 0.31 (vérifiées dans ses sources, ADR 0002 et 0003 amendés) :
- **lightyear possède le tick** : `LocalTimeline` avance en `FixedFirst`, y compris pendant un rollback, et peut sauter lors d'une resynchronisation. `game_net` recopie sa valeur dans `game_sim::Tick` ; `SimPlugin` n'avance pas son propre tick quand lightyear le pilote. `tick_duration` est dérivé de `TICK_HZ` (30 Hz ; le défaut de lightyear est 60 Hz), donc tous ses réglages comptés en ticks durent deux fois plus longtemps.
- **Inputs** : `MoveInput` passe par `InputPlugin::<MoveInput>` (`ActionState`), recopié dans `PlayerInput`. Enregistrer **toujours** `authorize_controlled_targets` (sinon un client peut piloter l'entité d'un autre).
- **Mispredictions** : comparées par `PartialEq` par défaut, exact sur nos composants entiers (`SimPos`, `SimVel`, `MoveState`).
- **Pré-jeu** : pas de phase intégrée ; notre état `Session` (hash de contenu, instantané du registre, `Ready`) précède la création du joueur (ADR 0012 amendé).
5. Les autres entités sont **interpolées** entre deux états reçus, affichées un peu dans le passé (1 ou 2 intervalles d'envoi), sans prédiction.

Le serveur applique en plus une lag compensation : pour valider un coup, il rembobine les cibles au moment que voyait le client, dans une fenêtre plafonnée.

## 2. Que prédire, qu'interpoler ?

| Entité ou donnée | Mode | Pourquoi |
|---|---|---|
| Position, vitesse et état de mouvement du joueur local | **prédit** | réactivité de la commande |
| Cooldowns locaux, animation de lancement de sort | prédit (visuel), confirmé par le serveur | réactivité |
| Autres joueurs, PNJ, mobs | **interpolé** | fluidité, pas de rollback coûteux sur des centaines d'entités |
| Dégâts, mort, loot, inventaire | **jamais prédit** : on attend le serveur | sinon on affiche des choses fausses (« ne tue pas un personnage côté client avant confirmation ») |
| Édition de bloc par le joueur local | prédite avec annulation si le serveur refuse | réactivité de la construction |

Dans un MMO, la plupart des entités sont seulement interpolées. Le rollback de tout le monde coûte cher et rapporte peu.

## 3. Procédure : rendre un composant prédit ou interpolé

1. Le composant est défini dans `game_sim` (partagé). Il implémente les traits demandés par la bibliothèque (serde, `PartialEq` pour la détection de mispredictions).
2. Le système qui le modifie tourne en `FixedUpdate` dans `game_sim` et ne dépend que d'inputs et d'état répliqué (skill `add-gameplay-system`).
3. Dans `game_net`, enregistre le composant pour la réplication, avec le mode prédit **ou** interpolé selon le tableau. Méthodes de lightyear à vérifier dans la doc locale.
4. Pour l'interpolation, fournis une fonction d'interpolation (lerp pour une position, slerp pour une rotation). Pour une donnée discrète (état d'animation), pas d'interpolation : on bascule à l'instant voulu.
5. Correction visuelle : l'état logique est corrigé immédiatement, mais **l'affichage** (le `Transform` du modèle) converge vers lui en quelques frames, sans téléportation pour les petites erreurs. Au-delà d'un seuil (téléportation légitime), on accroche directement.
6. Quantification : le serveur et le client simulent sur des valeurs quantifiées identiques (ADR 0004), sinon chaque réception produit une micro-correction.

## 4. Diagnostiquer des mispredictions (rubber-banding)

Instrumente d'abord : compteur de corrections par seconde et amplitude moyenne de l'erreur, affichés dans un overlay de debug. Puis cherche dans cet ordre :

1. **Non-déterminisme dans `game_sim`** : horloge, RNG, ordre d'itération, `HashMap`, dépendance au framerate (système en `Update`). Le test de déterminisme (même scénario rejoué deux fois) doit passer.
2. **Logique serveur seule qui modifie un composant prédit** : par exemple un ralentissement appliqué seulement côté serveur. Il faut soit le répliquer et le simuler aussi côté client, soit ne pas prédire ce composant.
3. **Entrées différentes** : le client prédit avec un état du monde voxel différent (chunk pas encore reçu, édition non appliquée) et la collision diverge.
4. **Quantification** appliquée d'un seul côté.
5. **Ticks décalés** : input appliqué au mauvais tick (vérifie la synchronisation de tick de la bibliothèque, le délai d'input).
6. Collisions avec des entités interpolées : elles sont dans le passé côté client, ce qui donne une divergence inévitable. On l'atténue en ne bloquant pas le mouvement local sur les entités interpolées.

Ne « répare » jamais en ignorant l'état serveur ou en augmentant indéfiniment la tolérance de correction.

## 5. Bande passante

- Le défaut de replicon (renvoyer toutes les mutations non acquittées à chaque tick) ne passe pas à l'échelle : configure la visibilité (AOI par grille de régions) et le plafond de bande passante par client (priority accumulator de lightyear).
- Priorités indicatives : joueur local et groupe très haut, combattants proches élevé, entités au repos et lointaines bas. Chaque entité accumule de la priorité tant qu'elle n'est pas envoyée, ce qui évite la famine.
- Fréquence d'envoi décroissante avec la distance (chaque tick, puis tous les 2 à 4 ticks).
- Mesure les octets par client et par seconde avec un test de bots (skill `testing-strategy`).

## 6. Tests

- Intégration client + serveur dans le même processus, sur transport mémoire : un input client produit le même état des deux côtés après N ticks.
- Sous conditions dégradées (100 et 200 ms de RTT, gigue de ±20 ms, 1 à 10 % de perte) : l'erreur de prédiction reste bornée et le nombre de corrections par seconde reste sous un seuil. Outils : `tc netem` (Linux), clumsy (Windows), ou le conditionneur de lightyear s'il existe en 0.31 (non vérifié). Voir la skill `testing-strategy`.
- Test de déterminisme de `game_sim` (rejeu) : c'est la meilleure assurance contre les mispredictions.

```sh
cargo nextest run -p game_sim determinism
cargo nextest run -p game_server --test netcode_integration
```

## Pièges

- Prédire des entités distantes : coûteux et faux la plupart du temps.
- Mettre l'état de prédiction dans des `Local<T>` ou des variables statiques : le rollback ne les restaure pas.
- Afficher directement l'état logique corrigé : saccades à chaque correction. Il faut lisser l'affichage.
- Délai d'interpolation trop court : entités qui sautent à chaque paquet perdu. Trop long : tout semble en retard. Règle-le par mesure.
- Copier une API d'une version antérieure de lightyear (elle a été refondue sur replicon et aeronet) : vérifie à la version exacte.
