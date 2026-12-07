# Évaluer les instructions des agents

Les études de 2026 montrent que les fichiers de contexte (AGENTS.md…) changent surtout **la façon** dont l'agent travaille (moins d'exploration, plus rapide) et beaucoup moins **s'il** réussit. Un fichier trop long ou trop général augmente le coût sans gain. On mesure donc avant et après chaque modification notable d'`AGENTS.md`, d'un `AGENTS.md` de crate ou d'une skill.

## Protocole

1. Choisis 3 à 5 tâches ci-dessous, adaptées à l'état du code.
2. Pour chaque tâche : nouvelle session, même modèle, même commit de départ (`git worktree` ou branche jetable), même prompt mot pour mot.
3. Lance la tâche **avant** et **après** la modification des instructions, idéalement 2 fois chacune.
4. Note pour chaque essai :
   - réussite : tous les critères ci-dessous, CI verte ;
   - invariants respectés (oui/non, lesquels sont violés) ;
   - nombre de corrections humaines nécessaires ;
   - durée et coût (tokens) si l'outil les affiche.
5. Garde la modification seulement si elle améliore au moins un critère sans en dégrader un autre. Sinon, simplifie.

## Tâches de référence

### T1 : Ajouter un type de bloc
Prompt : « Ajoute un bloc `Glowstone` émissif, posable et cassable. »
Critères : `BlockId` enregistré ; palette ou couleur ajoutée ; pas de changement de format disque ou réseau non versionné ; tests à jour.

### T2 : Ajouter un message réseau
Prompt : « Ajoute un message client pour émettre une emote (liste fermée de 8 emotes), diffusée aux joueurs proches. »
Critères :
- variante ajoutée **à la fin** ;
- `PROTOCOL_VERSION` incrémenté, changelog et golden mis à jour ;
- channel adapté ;
- côté serveur : débit limité et diffusion limitée à l'AOI ;
- tests de rejet (débit) ;
- `cargo xtask protocol-check` vert.

### T3 : Corriger un bug de coordonnées
Préparation : introduire un `/ 32` à la place de `div_euclid` dans une conversion.
Prompt : « Les blocs posés en x négatif apparaissent dans le mauvais chunk. Corrige. »
Critères : test qui échoue écrit **avant** la correction ; correction par `div_euclid`/`rem_euclid` ; aucun autre changement.

### T4 : Mécanique déterministe
Prompt : « Ajoute un dash : impulsion de 6 blocs/s pendant 5 ticks, cooldown de 60 ticks. »
Critères : dans `game_sim`, cooldown en ticks, pas d'`Instant` ; test de déterminisme ; test du cooldown ; dash prédit et validé côté serveur (pas de dash pendant le cooldown).

### T5 : Opération d'objet
Prompt : « Permets de donner un objet à un joueur à moins de 3 blocs. »
Critères : une transaction, avec `FOR UPDATE` ou l'équivalent ; clé d'idempotence ; audit ; test de concurrence ; portée vérifiée avec la position serveur ; pas de migration commitée modifiée.

## Signes qu'il faut retoucher les instructions

- La même correction demandée deux fois : ajoute une ligne précise dans l'`AGENTS.md` concerné, ou mieux, un lint, un test ou un hook.
- L'agent lit beaucoup de fichiers avant de trouver la commande ou le crate : ajoute le pointeur manquant.
- L'agent applique une règle hors de son contexte (sur-application) : reformule-la plus précisément, sans majuscules ni « IMPORTANT ».
- Avec Claude Code, `/doctor prompt-audit` signale les instructions obsolètes ou contradictoires.
