---
name: add-gameplay-system
description: Décrit pas à pas l'ajout d'une mécanique de gameplay sous forme de système ECS Bevy 0.20 dans le MMO voxel. Le guide aide à choisir où le code doit vivre (game_sim partagé et prédit, game_server seul, ou game_client seul), à écrire des composants et systèmes déterministes en FixedUpdate avec un ordre explicite, à gérer le RNG seedé et le Tick, et à écrire les tests sur une App headless. À utiliser pour ajouter ou modifier un mouvement, un combat, une compétence, un cooldown, un buff, l'IA d'un PNJ, la physique, une règle de jeu, un composant ou un plugin, ou en cas de désynchronisation entre la prédiction client et le serveur.
---

# Ajouter un système de gameplay

Référence d'architecture : `docs/ARCHITECTURE.md`. Règles locales : `crates/game_sim/AGENTS.md`. Les noms d'API Bevy cités ici datent de la 0.20 : vérifie-les dans la doc de cette version, car Bevy renomme souvent (Event/Message, `DespawnOnExit`…).

## 1. Choisir où vit le code

| Si la logique… | Elle va dans | Exemples |
|---|---|---|
| doit être **prédite** par le client pour paraître instantanée, et dépend seulement d'inputs et d'état répliqué | `game_sim` | mouvement, saut, collision avec les voxels, animation de cooldown local |
| décide d'un résultat que le client ne doit pas pouvoir influencer ou anticiper | `game_server` | dégâts finaux, loot, tirage aléatoire de récompense, économie, spawn de mobs, IA |
| est purement visuelle | `game_client` | particules, sons, interpolation, UI |

En cas de doute : serveur seul. Déplacer plus tard une logique vers `game_sim` pour la prédire est facile. L'inverse révèle souvent une faille.

## 2. Composants et ressources

1. Données seulement, petites et ciblées : `#[derive(Component, Debug, Clone, PartialEq)]`.
2. Nos newtypes pour les identifiants et les grandeurs (`Tick`, `PlayerId`, `Health(u32)`).
3. Si le composant doit être répliqué, prédit ou interpolé, enregistre-le dans `game_net` (skill `netcode-prediction`). Vérifie qu'il ne contient rien de privé, car il partira vers tous les clients qui voient l'entité.
4. Les cooldowns se comptent en **ticks** (`ready_at: Tick`), pas en secondes flottantes ni en `Instant`.

## 3. Écrire le système (déterministe)

Règles de `game_sim`, appliquées en partie par `crates/game_sim/clippy.toml` :

- Temps : `Res<Time<Fixed>>` (`dt` constant) et la ressource `Tick`. Jamais `Instant::now()`, `SystemTime`, ni `Time<Real>`.
- Hasard : ressource `SimRng` (ChaCha, seedée à partir de la seed du monde et du tick). Jamais `rand::thread_rng()`. Côté serveur seul, un RNG non partagé est acceptable si le résultat n'est pas prédit.
- Ordre d'itération : l'ordre d'une `Query` n'est pas garanti stable. Si l'ordre influe sur le résultat (deux entités qui visent la même case), trie par identifiant stable avant de traiter.
- Collections : `BTreeMap`/`BTreeSet`, ou `Vec` trié. Pas de `HashMap`/`HashSet` std.
- Flottants : mêmes opérations dans le même ordre côté client et serveur. Évite `sin`/`cos`/`powf` dans la logique d'état prédite si une table ou une approximation suffit : leur précision peut varier selon la plateforme. Le serveur reste l'arbitre de toute façon.
- Pas d'I/O, de réseau ni de logs coûteux. Pas de `unwrap` : le système retourne `Result`.

Squelette :

```rust
pub fn apply_movement(
    tick: Res<Tick>,
    time: Res<Time<Fixed>>,
    mut q: Query<(&PlayerInputState, &mut SimPosition, &mut SimVelocity)>,
) -> Result {
    let dt = time.delta_secs();
    for (input, mut pos, mut vel) in &mut q {
        vel.0 = input.wish_dir() * MOVE_SPEED;
        pos.0 += vel.0 * dt;
    }
    Ok(())
}
```

## 4. Enregistrer dans le plugin, avec un ordre explicite

```rust
impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(FixedUpdate, (SimSet::Input, SimSet::Movement, SimSet::Combat).chain())
           .add_systems(FixedUpdate, apply_movement.in_set(SimSet::Movement));
    }
}
```

- Chaque système appartient à un `SimSet`. L'ordre entre ensembles est fixé par `configure_sets(...).chain()`.
- Bevy 0.20 introduit l'ordre « faible » (`chain_weak`, `before_weak`, `after_weak`), et certains schedules intégrés l'utilisent. Si ton système dépend d'un autre sans conflit d'accès aux données, ajoute un `.after(...)` explicite.
- Les `Commands` (spawn, insert) ne sont appliquées qu'au prochain point de synchronisation. Un système plus loin dans le même tick ne les voit pas forcément.
- `Query::single()` retourne un `Result` : gère l'absence et le doublon.

## 5. Côté serveur : brancher les intentions

Si la mécanique est déclenchée par une action du joueur, l'intention arrive par un message validé par `game_server` (skill `add-network-message`, checklist `server-authority-review`), puis alimente l'état ou les événements que lit le système de `game_sim`. Le système de simulation ne lit jamais un message réseau directement.

## 6. Tests (obligatoires)

Tests sur une App headless, dans `crates/game_sim/tests/` ou dans un module `#[cfg(test)]` :

```rust
fn sim_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)          // sans fenêtre ni rendu
       .add_plugins(SimPlugin)
       .insert_resource(SimRng::from_seed(42));
    // Avancer le temps d'exactement un pas fixe par update :
    // TimeUpdateStrategy::ManualDuration(dt) (vérifier le nom en 0.20).
    app
}

#[test]
fn player_moves_forward_one_tick() {
    let mut app = sim_app();
    let e = app.world_mut().spawn((SimPosition::ZERO, SimVelocity::ZERO, PlayerInputState::forward())).id();
    app.update();
    assert!(app.world().get::<SimPosition>(e).unwrap().0.z > 0.0);
}
```

À tester systématiquement :
- **Cas nominal et cas limites** (cooldown pas encore prêt, cible morte, valeur maximale).
- **Déterminisme** : exécuter deux fois le même scénario (mêmes inputs, même seed, N ticks) et comparer l'état final complet. Ce test attrape la plupart des futures mispredictions.
- **Ordre** : en CI, faire tourner les tests avec plusieurs seeds de mélange du schedule. C'est la feature `debug` de Bevy 0.20 avec le champ `shuffle_seed` de `ScheduleBuildSettings`. Un test qui casse sous le mélange révèle une dépendance d'ordre implicite : ajoute l'ordre explicite.
- Propriétés (proptest) pour les fonctions pures extraites (formules de dégâts, collisions).

Commandes :

```sh
cargo nextest run -p game_sim
cargo nextest run -p game_sim movement::     # un groupe de tests
cargo clippy -p game_sim --all-targets -- -D warnings
```

## Pièges

- Logique serveur seule placée dans `game_sim` : le client la prédit avec des données incomplètes, d'où des corrections permanentes.
- Cooldown en `f32` secondes accumulé : il dérive. Utilise des ticks entiers.
- Système ajouté en `Update` au lieu de `FixedUpdate` : il dépend du framerate et casse le déterminisme.
- `Local<T>` ou `static` qui gardent un état caché : invisible pour la réplication et le rollback. Mets l'état dans des composants ou des ressources.
- `LogPlugin` ne s'enregistre qu'une fois par processus : ne l'ajoute pas dans les Apps de test (`MinimalPlugins` ne l'inclut pas).
- Nommage d'anciennes versions de Bevy copié depuis un tutoriel (`StateScoped`, `EventReader` selon les cas) : vérifie dans la doc 0.20.
