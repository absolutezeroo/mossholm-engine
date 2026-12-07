# Simuler un réseau dégradé

aeronet n'intègre pas de conditionneur et recommande les outils du système : `tc` (Linux), dummynet (macOS), clumsy (Windows). La présence d'un conditionneur intégré à lightyear 0.31 n'est pas vérifiée : regarde sa doc locale avant de t'y fier.

## Linux : `tc netem`

Ces commandes demandent les droits root : elles sont soumises à confirmation, et à éviter sur une machine partagée. Exemple sur l'interface loopback, pour un client et un serveur locaux. Comme la loopback est traversée dans les deux sens, le RTT effectif vaut environ deux fois le délai configuré.

```sh
# 50 ms ±10 ms de délai (≈100 ms de RTT), 2 % de perte, 1 % de duplication, 5 % de réordonnancement
sudo tc qdisc add dev lo root netem delay 50ms 10ms distribution normal loss 2% duplicate 1% reorder 5% 50%

# modifier en cours de test
sudo tc qdisc change dev lo root netem delay 100ms 20ms loss 5%

# afficher, puis TOUJOURS nettoyer
tc qdisc show dev lo
sudo tc qdisc del dev lo root
```

Pour ne pas dégrader tout le loopback, on peut cibler le port UDP du serveur avec un `prio` qdisc et des filtres `u32`, ou faire tourner le serveur dans un namespace réseau ou un conteneur Docker et appliquer netem à son interface.

## Windows : clumsy

1. Télécharger clumsy (outil open source basé sur WinDivert, qui demande les droits administrateur).
2. Filtre : `udp and (udp.DstPort == <port_serveur> or udp.SrcPort == <port_serveur>)`.
3. Cocher Lag (ms), Drop (%), Out of order, Duplicate, Throttle selon le scénario.
4. Lancer le serveur et le client, puis activer clumsy pendant la session.

## macOS : dummynet (`dnctl` + `pfctl`)

Plus contraignant à configurer : voir la documentation système. Il est souvent plus simple d'utiliser Linux dans une VM ou un conteneur.

## Matrice recommandée

| Scénario | RTT | Gigue | Perte | Autres |
|---|---|---|---|---|
| Bon | 50 ms | ±5 ms | 0 % | — |
| Moyen | 100 ms | ±20 ms | 1 % | réordonnancement 1 % |
| Mauvais | 200 ms | ±40 ms | 5 % | duplication 1 % |
| Très mauvais | 300 ms | ±60 ms | 10 % | rafales de perte |

## Quoi mesurer

- Corrections de prédiction par seconde et amplitude moyenne : elles doivent rester bornées et revenir à zéro après la fin des pertes.
- Les channels fiables convergent (chat, inventaire, éditions de blocs : rien n'est perdu ni dupliqué).
- Octets par seconde et par client, et mémoire des files côté serveur : pas de croissance continue.
- Ressenti : l'interpolation des autres joueurs reste fluide, sans téléportations fréquentes.
