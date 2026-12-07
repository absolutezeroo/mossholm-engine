# Checklist par domaine

Valeurs indicatives, à fixer dans la configuration serveur et à documenter : portée, vitesses, débits. Elles viennent de pratiques courantes (veille du 2026-12-07) et ne sont pas des normes.

## Sommaire

1. Mouvement
2. Édition de blocs
3. Inventaire et objets
4. Échange, commerce, courrier
5. Combat
6. Chat et texte libre
7. Connexion, authentification, session
8. Streaming de chunks et AOI

## 1. Mouvement

- Mode recommandé (ADR 0002) : le client envoie des inputs, le serveur simule. Si une position client est acceptée (mode dégradé), on la vérifie.
- Déplacement par tick ≤ `vitesse_max × dt × (1 + tolérance)`. Tolérance pour le lag, pas pour la vitesse.
- Collision : la trajectoire ne traverse pas de voxel solide (balayage, pas seulement le point d'arrivée).
- Vol et gravité : temps en l'air borné hors capacité de vol. Chute appliquée côté serveur.
- Violation : correction (snap-back vers la dernière position valide), compteur. Sanction seulement sur la répétition.
- Téléportation légitime (portail, respawn) : seul le serveur l'initie, et elle remet à zéro les références de vérification.

## 2. Édition de blocs

- Portée depuis l'œil **serveur** ≤ environ 5 à 6 blocs, plus une marge de lag fixe.
- Ligne de vue : raycast voxel serveur de l'œil à la face visée.
- Bloc cassable, outil présent dans le slot indiqué, durée de cassage écoulée **mesurée par le serveur** depuis le début de l'action.
- Permission de zone (claims, zone sûre, propriété d'un bâtiment).
- Pose : le bloc existe dans l'inventaire et il est consommé dans la même opération. Pas de pose dans une entité (joueur, mob).
- Débit : token bucket (par exemple 10 éditions par seconde en rafale, 5 par seconde en continu).
- Le message porte la `ChunkRevision` vue par le client. En cas de décalage, le serveur fait foi et renvoie l'état.

## 3. Inventaire et objets

- Indices de slot dans les bornes, quantités > 0 et ≤ taille de pile.
- Les objets sont identifiés par `ItemId` serveur, jamais créés à partir d'une description client.
- Ramassage : l'objet au sol existe, il est dans la portée, et il n'a pas déjà été ramassé (transaction : un seul gagnant).
- Craft : recette connue, ingrédients présents et consommés dans la **même** transaction que la création.

## 4. Échange, commerce, courrier

- Échange en deux phases avec verrouillage. Toute modification de l'offre annule les acceptations.
- Exécution atomique : une seule transaction avec `SELECT … FOR UPDATE` sur les objets et soldes concernés, puis vérification et écriture des deux côtés, avec audit `item_events`.
- Clé d'idempotence par échange : un rejeu n'exécute rien.
- Une déconnexion pendant l'échange l'annule proprement, sans état intermédiaire.
- Hôtel des ventes et courrier : mêmes règles. La monnaie est un entier (centimes), jamais un flottant.

## 5. Combat

- Cible existante, visible (AOI) et dans la portée de la compétence.
- Cooldowns et coûts (mana, endurance) vérifiés et débités côté serveur.
- Dégâts calculés par le serveur. Le client ne propose jamais de valeur.
- Lag compensation : rembobinage plafonné (par exemple 200 ms) pour ne pas toucher un joueur déjà à couvert.

## 6. Chat et texte libre

- Longueur bornée au décodage, UTF-8 valide, caractères de contrôle filtrés.
- Débit (par exemple 1 message par seconde, rafale de 3) et anti-spam (répétitions).
- Le texte affiché chez les autres est échappé (UI). Pas d'interprétation de balises venant d'un client.

## 7. Connexion, authentification, session

- Le service de login vérifie les identifiants (hachage argon2) et délivre un jeton court et signé (modèle netcode.io / connect token).
- Le serveur de jeu n'accepte qu'un jeton valide, non expiré et non réutilisé. Il vérifie ensuite `PROTOCOL_VERSION`.
- Une seule session active par compte (la nouvelle connexion expulse l'ancienne, ou elle est refusée : choix documenté).
- Aucun message de gameplay avant la fin du handshake.
- Délais d'inactivité, plafond de connexions par IP.

## 8. Streaming de chunks et AOI

- Le client ne choisit pas les chunks : le serveur les pousse selon la position serveur et la distance de vue (plafonnée).
- Une demande explicite (resynchronisation) est limitée en débit et doit viser un chunk dans la distance de vue.
- Budget d'octets par client et par tick. Les chunks lointains attendent.
- Les entités hors AOI ne sont pas répliquées, y compris les joueurs invisibles ou furtifs.
