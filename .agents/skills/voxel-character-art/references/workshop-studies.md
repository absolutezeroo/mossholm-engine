# Études de modèles du Blockbench Workshop

Fiches d'étude des modèles gratuits les mieux notés du Blockbench Workshop. Elles servent à apprendre des techniques : on ne réutilise jamais ces modèles ni leurs textures, et plusieurs sont des fan arts d'autres jeux.

Les mesures viennent de `python -I tools/voxel_models/study.py <fichiers> --compare content/core/models/humanoid`. Les observations viennent des captures Blockbench et des planches de texture. Les règles qui reviennent dans plusieurs fiches remontent ensuite dans `SKILL.md`.

Chaque fiche suit le même modèle :

- **Modèle** : auteur, licence.
- **Mesures** : les chiffres clés de `study.py`.
- **Observations** : ce que montrent les captures.
- **À retenir** : la règle transposable chez nous.

---

## Dreaded Blade (arme)

- **Modèle** : `capellastudio/weapon-dreaded-blade-animated`, licence CC BY. Format `java_block`.
- **Mesures** :
  - 12 cubes, dont 17 % tournés.
  - Texture 32 × 32 par image, animée sur 10 images, avec une seconde texture pour la lueur.
  - Densité de 1,2 texel par pixel.
  - 16 couleurs, dont 7 couvrent 90 % des pixels ; contraste de valeur de 0,95.
  - Rampe d'acier de 8 nuances (`#0a0c0d` → `#76818b`), avec un décalage de teinte de +8,6° vers le bleu dans les clairs.
  - Rampe d'accent verte de 6 nuances, plus saturée dans les clairs (0,16 → 0,37).
- **Observations** :
  - La lame éclaircit de la garde vers la pointe : un dégradé de valeur le long de l'objet guide l'œil vers son extrémité.
  - Une gouttière centrale sombre traverse toute la lame. Les deux facettes du tranchant ont des valeurs nettement différentes, si bien que le volume se lit même sans lumière.
  - La pointe est un biseau fait de cubes tournés à 45°, c'est la seule rotation du modèle. La poignée presque noire, en gradins, donne une silhouette lisible.
  - Le blanc pur est réservé aux étincelles de l'effet.
- **À retenir** :
  - Un objet long porte un dégradé de valeur vers son extrémité d'intérêt.
  - Chaque facette d'une arête reçoit sa propre valeur (sombre/claire), plutôt que la même couleur partout.
  - Une rampe métal compte 6 à 8 nuances très contrastées, légèrement bleutées dans les clairs.
  - Les accents émissifs vont dans une texture ou un matériau séparé.
