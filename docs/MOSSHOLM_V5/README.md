# Mossholm · Dossier agent V5

Révision étudiée le 21 décembre 2026 sur `voxel/foundation`, commit `933bac03e4b8383b8612121d40897bf4ae9a40d6`.

Pour garder les deux éditions côte à côte, extraire le ZIP dans `docs/`. Le dossier obtenu est `docs/MOSSHOLM_V5/`. Il peut aussi être extrait en dehors du dépôt.

## Point de départ

Lire [V5_SEULE.md](V5_SEULE.md). La [version cumulative](MOSSHOLM_AUDIT_CONCEPTION_V5.md) conserve les 1 440 lignes de la V4. L’archive V4 (ZIP) n’est plus dans l’arbre : elle reste dans l’historique, au commit `e3598cbf`. Les anciens patchs sont historiques. Vérifier la révision locale avant de travailler, en particulier le champ `sky` du protocole.

## Vérifications sans modifier le projet

Depuis la racine du dépôt, après extraction dans `docs/`, exécuter avec Python 3.9 ou plus récent. Sous Windows, `py -3` peut remplacer `python3`.

```sh
python3 docs/MOSSHOLM_V5/verifier.py
python3 docs/MOSSHOLM_V5/verifications.py .
git apply --check docs/MOSSHOLM_V5/galerie.patch docs/MOSSHOLM_V5/apparence.patch docs/MOSSHOLM_V5/reseau_ciel.patch
```

Sans chemin de dépôt, le deuxième script exécute seulement les modèles indépendants. Avec le chemin, il contrôle aussi quelques marqueurs dans les sources exactes, susceptibles de changer. Les résultats attendus figurent dans [resultats.json](resultats.json). Le parcours de galerie reproduit les sorties du graphe minimal, la géométrie est vérifiée séparément avec un rayon et une composante connexe. Les comptes d’apparence représentent les catégories conservées pour zéro à huit anciennes catégories inconnues. Aucun rendu n’est simulé.

## Tests Rust à compiler dans une copie de travail dédiée

Ces fichiers ajoutent uniquement des tests. Ils se sont appliqués avec `git apply --check` sur les sources consultées. Ils n’ont pas été compilés. Si un essai est demandé, les commandes ci-dessous supposent une copie de travail dédiée au développement du projet avec cargo-nextest. Appliquer les tests séparément. Consigner le SHA, la commande, le résultat et l’écart à l’attendu.

| Patch | Avant correction | Après correction |
|---|---|---|
| [galerie.patch](galerie.patch) | Assertion attendue en échec sur la paroi finale | Le mur doit être atteint et les tests de demi-tour restent valides. |
| [apparence.patch](apparence.patch) | Base attendue absente avec le profil hérité | Le corps du pack livré reste visible. Ajouter les variantes coiffure seule, couches inconnues et seconde silhouette. |
| [reseau_ciel.patch](reseau_ciel.patch) | Résultat inconnu sur le transport Lightyear du banc | Trois messages intacts et ordonnés. Le test ne décompresse pas les données et ne mesure pas Internet. |

```sh
git apply docs/MOSSHOLM_V5/galerie.patch
cargo nextest run -p game_client the_second_entrance_to_a_chunk_can_see_through_it

git apply docs/MOSSHOLM_V5/apparence.patch
cargo nextest run -p game_client a_profile_from_another_pack_keeps_the_body_visible

git apply docs/MOSSHOLM_V5/reseau_ciel.patch
cargo nextest run -p game_net largest_two_layer_chunk_with_sky_reaches_the_client_in_order
```

Un échec de compilation n’est pas une preuve de défaut du moteur. Une assertion en échec doit mener à relire le contrat puis à décider de la correction. Reprendre ensuite les contrôles du dépôt et les scènes visuelles. Pour la prochaine édition, lancer `python3 verifier.py /chemin/vers/audit_suivant.md` depuis le dossier extrait pour repérer les lignes supprimées ou déplacées.
