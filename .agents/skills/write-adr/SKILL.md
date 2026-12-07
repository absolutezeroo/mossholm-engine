---
name: write-adr
description: Décrit la rédaction d'un Architecture Decision Record (ADR) au format MADR traduit dans docs/adr, ainsi que son remplacement ou sa dépréciation. Couvre le numéro suivant via un script, les sections contexte, facteurs, options, décision, conséquences et confirmation, le statut Proposé tant que l'utilisateur n'a pas validé, et la propagation des conséquences dans AGENTS.md, INVARIANTS.md et ARCHITECTURE.md. À utiliser quand une tâche introduit ou change un choix structurant (bibliothèque, format réseau ou disque, nouveau channel, nouveau crate, tick rate, base de données, exception à un invariant), quand un invariant doit changer, ou quand l'utilisateur demande de documenter une décision.
---

# Rédiger un ADR

Un ADR = **une** décision, son contexte et ses conséquences. Les ADR forment le journal des décisions : on comprend pourquoi le code est ainsi, même des mois plus tard. Les ADR existants et leur statut sont listés dans `docs/adr/README.md`.

## Quand en écrire un

Obligatoire pour :
- choisir ou changer une bibliothèque structurante (réseau, base, rendu, sérialisation) ;
- changer un format persistant ou réseau au-delà d'un simple ajout de message : nouveau channel, sémantique modifiée, format de chunk, ordre d'index ;
- créer ou supprimer un crate, changer les règles de dépendances ;
- toute exception à un invariant de `docs/INVARIANTS.md` (par exemple un crate `unsafe`) ;
- changer le tick rate, la taille des chunks, le modèle d'autorité.

Pas besoin d'ADR pour un détail d'implémentation réversible en une PR.

## Procédure

1. Lis les ADR existants liés (`docs/adr/README.md`) : la décision est peut-être déjà prise, ou elle en remplace une.
2. Crée le fichier depuis la racine du dépôt :
   ```sh
   bash .agents/skills/write-adr/scripts/new-adr.sh "Titre qui énonce la décision"
   ```
   Le script calcule le numéro suivant, crée `docs/adr/NNNN-slug.md` depuis `0000-template.md` et remplit la date. Sans bash : copie le modèle à la main avec le numéro suivant.
3. Remplis les sections, en restant court (1 à 2 pages) :
   - **Titre** : la décision, pas le problème (« Chunks de 32³ à palette », pas « Taille des chunks »).
   - **Contexte et problème** : la force qui pousse à décider maintenant.
   - **Facteurs de décision** : 3 à 5 critères concrets.
   - **Options envisagées** : au moins 2 réelles, dont « ne rien changer » si pertinent. Versions et dates des crates, **vérifiées** sur crates.io : indique-le, ou marque « non vérifié ».
   - **Décision** et **résumé en une phrase** (« dans le contexte de…, face à…, nous choisissons… pour obtenir…, en acceptant… »).
   - **Conséquences** : positives, négatives, et ce qui change pour le code et les agents.
   - **Confirmation** : comment on vérifie que la décision est appliquée (test, lint, `cargo xtask`, revue) et le critère mesurable qui la remettrait en cause.
   - **Points à confirmer** : les questions ouvertes pour l'utilisateur.
4. **Statut `Proposé`.** Un agent ne passe jamais un ADR en `Accepté` : c'est l'utilisateur qui valide.
5. Ajoute la ligne dans le tableau de `docs/adr/README.md`.
6. Propage les conséquences :
   - une nouvelle règle « toujours / jamais » va dans `docs/INVARIANTS.md`, avec son moyen de vérification, et dans l'`AGENTS.md` concerné si un agent doit la connaître ;
   - un nouveau crate ou une nouvelle frontière va dans `docs/ARCHITECTURE.md`, la carte de `AGENTS.md` et `FORBIDDEN_DEPS` dans `crates/xtask/src/main.rs` ;
   - un nouveau terme va dans `docs/GLOSSARY.md` ;
   - une procédure qui change met à jour la skill concernée (dans `.agents/skills/`, puis `cargo xtask sync-skills`).

## Remplacer ou déprécier

- Un ADR `Accepté` ne se réécrit pas sur le fond. On crée un nouvel ADR qui le remplace, avec la mention « Remplace ADR-XXXX » dans le contexte.
- L'ancien passe au statut `Remplacé par ADR-YYYY` (seule modification autorisée, avec la date).
- Correction de forme (faute, lien mort) : autorisée sans nouvel ADR.

## Vérification

```sh
ls docs/adr/                       # numérotation continue, pas de doublon
grep -n "status:" docs/adr/*.md    # statuts cohérents avec docs/adr/README.md
```

Relis : la décision est-elle compréhensible sans avoir suivi la conversation ? Les options rejetées ont-elles une vraie raison ?

## Pièges

- ADR fleuve qui mélange plusieurs décisions : fais-en plusieurs.
- Options de façade (une seule option réelle) : l'ADR perd sa valeur.
- Oublier la propagation dans les fichiers lus par les agents : la décision reste invisible pour eux.
- Mettre des chiffres de mémoire (versions, benchmarks) sans les marquer « non vérifié ».
