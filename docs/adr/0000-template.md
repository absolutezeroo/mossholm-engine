---
# Statuts possibles : Proposé | Accepté | Rejeté | Déprécié | Remplacé par ADR-XXXX
status: Proposé
date: AAAA-MM-JJ
decision-makers: <toi>
consulted: <personnes/agents consultés, optionnel>
---

<!-- Modèle inspiré de MADR 4.0 (traduit). Créer un ADR : `bash .agents/skills/write-adr/scripts/new-adr.sh "Titre"`.
Garder 1 à 2 pages. Un ADR accepté ne se réécrit pas : on le remplace par un nouveau. -->

# ADR-NNNN : <Titre court qui énonce la décision>

## Contexte et problème

Deux à cinq phrases : quelle force nous pousse à décider maintenant, quelle question exacte se pose ?

## Facteurs de décision

- <facteur 1, ex. : simplicité pour un dev solo>
- <facteur 2, ex. : bande passante par joueur>

## Options envisagées

1. <option A>
2. <option B>
3. <option C>

## Décision

Option retenue : **<option>**, parce que <justification courte reliée aux facteurs>.

> Résumé : dans le contexte de <cas>, face à <problème>, nous choisissons <option> pour obtenir <qualité>, en acceptant <inconvénient>.

### Conséquences

- Positif : …
- Négatif : …
- Ce qui change pour les agents ou le code : (règles à ajouter dans AGENTS.md / INVARIANTS.md, lints, tests…)

### Confirmation

Comment on vérifie que la décision est appliquée (test, lint, `cargo xtask …`, revue) et quel critère mesurable la remettrait en cause.

## Avantages et inconvénients des options

### <option A>
- Pour : …
- Contre : …

### <option B>
- Pour : …
- Contre : …

## Points à confirmer et références

- <questions ouvertes, mesures à faire>
- <liens vers docs, benchmarks, discussions>
