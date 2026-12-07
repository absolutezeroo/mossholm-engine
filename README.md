# Kit agents IA pour un MMORPG voxel en Rust

Ce kit sert de point de départ à un dépôt de MMORPG voxel au style cartoon : client Bevy 0.20, serveur Bevy headless autoritaire, Rust 1.100 / edition 2024. Il vise à rendre les agents de code (Claude Code, Codex, GitHub Copilot, Cursor…) **fiables**. Pour cela, il leur donne les commandes exactes, les règles propres au projet et des procédures pas à pas. Surtout, il applique mécaniquement ce qui doit toujours être vrai : lints, CI, hooks, permissions.

> Une fois le kit installé, ce fichier peut être déplacé en `docs/agents/KIT.md`, et remplacé par le README de ton jeu.

## Contenu

```
AGENTS.md                      instructions communes à tous les agents (< 150 lignes)
CLAUDE.md                      « @AGENTS.md » + quelques lignes propres à Claude Code
crates/<crate>/AGENTS.md       règles locales par crate (lues par Codex, Copilot…)
crates/<crate>/CLAUDE.md       « @AGENTS.md » pour que Claude Code charge aussi les règles locales
.agents/skills/<nom>/          12 skills (SKILL.md + references/ + scripts/) : SOURCE DE VÉRITÉ
.claude/skills/<nom>/          copie identique pour Claude Code (qui ne lit pas .agents/)
.claude/settings.json          permissions (allow/ask/deny) + hooks
.claude/hooks/*.sh             hooks bash (actifs) ; *.ps1 = variantes PowerShell (inactives)
.claude/agents/reviewer.md     sous-agent de revue en lecture seule
.github/copilot-instructions.md  résumé pour les surfaces Copilot qui ignorent AGENTS.md
.github/workflows/ci.yml       fmt, clippy -D warnings, nextest, doctests, cargo-deny, règles d'archi
docs/ARCHITECTURE.md           carte du code (style matklad), invariants, préoccupations transverses
docs/INVARIANTS.md             règles non négociables et COMMENT chacune est vérifiée
docs/GLOSSARY.md               vocabulaire (tick, AOI, palette, réconciliation…) avec repères C#/.NET
docs/adr/                      modèle MADR + 6 ADR initiaux au statut « Proposé »
docs/agents/EVALS.md           tâches de référence pour mesurer l'effet des instructions
Cargo.toml                     workspace virtuel, resolver 3, workspace.dependencies, workspace.lints
crates/*                       squelettes (Cargo.toml + lib.rs/main.rs documentés), aucun code de jeu
crates/xtask                   cargo xtask ci | check | deps-check | sync-skills | protocol-check
rustfmt.toml, clippy.toml, deny.toml, rust-toolchain.toml, .cargo/config.toml, .config/nextest.toml
.gitignore, .gitattributes     LF forcé (indispensable pour les scripts bash sous Windows)
```

### Les 12 skills

| Skill | Sert à |
|---|---|
| `rust-workspace-conventions` | crates, dépendances, erreurs, lints, idiomes Rust (repères C#) |
| `add-network-message` | ajouter un message de bout en bout (protocole, version, validation, tests, fuzz) |
| `add-gameplay-system` | système ECS déterministe dans `game_sim`, tests headless |
| `voxel-chunk-work` | coordonnées, palette, meshing, AO, remesh des voisins, streaming |
| `toon-rendering` | matériau toon (ExtendedMaterial), contours, palette, brouillard |
| `server-authority-review` | checklist anti-triche pour tout chemin d'entrée client |
| `persistence-change` | migrations sqlx, transactions d'objets anti-dupe, write-behind |
| `netcode-prediction` | prédiction, réconciliation, interpolation (lightyear) |
| `write-adr` | rédiger ou remplacer un ADR (script `new-adr.sh`) |
| `bevy-upgrade` | montée de version de Bevy et de l'écosystème |
| `performance-profiling` | budgets, Tracy/puffin, benchs avant/après |
| `testing-strategy` | quel test écrire, nextest, proptest, insta, headless, bots, netem |

Les skills respectent la spécification Agent Skills :
- `name` en minuscules et tirets, identique au nom du dossier ;
- `description` à la troisième personne, qui dit quoi **et** quand, en moins de 1024 caractères ;
- corps de moins de 500 lignes, détails dans `references/` ;
- seulement les champs standard `name` et `description`, pour rester portables entre outils.

## Quel outil lit quoi

| Outil | Instructions | Skills | Remarques |
|---|---|---|---|
| **Claude Code** | `CLAUDE.md` (qui importe `AGENTS.md`), puis `crates/*/CLAUDE.md` à la demande | `.claude/skills/` | Quand un CLAUDE.md existe, Claude Code **n'utilise pas** AGENTS.md directement, d'où l'import `@AGENTS.md` et les `CLAUDE.md` de crate. Il ne lit rien sous `.agents/`. Hooks et permissions : `.claude/settings.json`. |
| **Codex** | `AGENTS.md` de la racine jusqu'au dossier courant, concaténés (plafond par défaut : **32 Kio**) | `.agents/skills/` (du dossier courant à la racine) | Vérifier : `codex --ask-for-approval never "Summarize the current instructions."` |
| **GitHub Copilot** | agent cloud, revue de code et CLI : `AGENTS.md` (et CLAUDE.md) ; VS Code Chat : `AGENTS.md` ; chat GitHub.com et Visual Studio : **seulement** `.github/copilot-instructions.md` | Copilot et VS Code supportent les Agent Skills, mais les dossiers exacts n'ont pas été vérifiés (`.github/skills` ou `.claude/skills` selon la surface) | Si besoin, copier aussi les skills dans le dossier documenté par GitHub. |
| **Cursor, Gemini CLI, Zed, Aider…** | `AGENTS.md` (Gemini : régler le fichier de contexte sur AGENTS.md ; Aider : `read: AGENTS.md`) | variable | — |

## Installation dans un dépôt

1. **Copier** le contenu du dossier `voxel-mmo-agents-kit/` à la racine du dépôt (fichiers cachés compris). Sous Windows, décompresser avec un outil qui conserve les fichiers commençant par un point.
2. **Personnaliser** :
   - nom du jeu et résumé dans `AGENTS.md` ;
   - `decision-makers` dans les ADR ;
   - budgets dans la skill `performance-profiling`.
3. **Fins de ligne et droits** (important sous Windows) :
   ```sh
   git add --renormalize .
   git update-index --chmod=+x .claude/hooks/*.sh .agents/skills/write-adr/scripts/*.sh .claude/skills/write-adr/scripts/*.sh
   ```
4. **Outils** :
   ```sh
   rustup toolchain install           # lit rust-toolchain.toml (1.100)
   cargo install cargo-nextest cargo-deny cargo-insta --locked
   cargo install sqlx-cli --no-default-features --features rustls,postgres --locked   # selon l'ADR 0006
   ```
5. **Vérifier** que le squelette compile : `cargo xtask ci` (ou au minimum `cargo check --workspace`, puis `cargo xtask deps-check`).
6. **Valider les ADR** (`docs/adr/`, statut « Proposé ») : passe chacun en « Accepté » ou modifie-le avant de construire dessus. Les points à trancher sont listés à la fin de chaque ADR.
7. **Activer les dépendances** au fur et à mesure : décommenter les lignes des `Cargo.toml` de crate au premier usage réel.
8. **Protéger `main`** sur GitHub : CI obligatoire, revue humaine avant fusion. C'est le dernier mot déterministe.

### Windows

- Claude Code exécute les hooks via bash : Git for Windows (Git Bash) doit être installé. Les scripts n'exigent ni `jq` ni Python : `jq` est utilisé s'il est présent, sinon `sed`.
- Si bash n'est pas disponible, remplace dans `.claude/settings.json` chaque commande `bash "$CLAUDE_PROJECT_DIR/.claude/hooks/X.sh"` par
  `powershell -NoProfile -ExecutionPolicy Bypass -File "$CLAUDE_PROJECT_DIR/.claude/hooks/X.ps1"`.
  Les variantes `.ps1` reprennent la même logique, mais **n'ont pas été testées** dans ce kit : essaie-les une fois avant de t'y fier.
- Pas de liens symboliques dans le kit (droits administrateur nécessaires sous Windows, et Git les extrait en fichiers texte sans `core.symlinks`). C'est pourquoi les skills sont **copiées** et pourquoi `CLAUDE.md` importe `AGENTS.md`.
- Linker rapide : voir les sections commentées de `.cargo/config.toml` (`rust-lld.exe` sous Windows).

## Hooks et permissions Claude Code

| Mécanisme | Effet | Dérogation |
|---|---|---|
| `PreToolUse` → `protect-files.sh` | bloque (exit 2) Edit/Write sur `Cargo.lock`, les migrations SQL déjà commitées, `.github/workflows/`, `.claude/settings.json` et `.claude/hooks/`, la copie générée `.claude/skills/`, ainsi que `.env*`/`secrets/` | lancer Claude Code avec `CLAUDE_ALLOW_PROTECTED=lock,workflows,migrations,agent-config` (au choix). Les secrets ne sont jamais dérogeables. |
| `PostToolUse` → `format-rust.sh` | `rustfmt` sur le `.rs` modifié (silencieux, n'échoue jamais) | — |
| `Stop` → `stop-cargo-check.sh` | `cargo check --workspace --all-targets` si des `.rs`/`.toml` sont modifiés. En cas d'échec, exit 2 et les erreurs sont renvoyées à Claude, qui doit corriger. Claude Code abandonne après 8 blocages consécutifs. | `CLAUDE_SKIP_STOP_CHECK=1` |
| `permissions.deny` | lecture et écriture de `.env*`/`secrets/`, `git push --force`, `rm -rf`, `cargo publish`, `sqlx database drop` | — (les règles deny s'appliquent dans tous les modes) |
| `permissions.ask` | `cargo add/update/remove/install`, `cargo insta accept/review`, `sqlx migrate run/revert`, `git push`, `git reset --hard`… | — |
| `permissions.allow` | commandes cargo de vérification (check, clippy, test, nextest, fmt, xtask, deny…) et git en lecture | — |

Les hooks ne voient que les outils Edit/Write : une commande Bash peut contourner `protect-files`. C'est pour cela qu'il y a aussi des règles `deny`, et qu'il est conseillé d'activer le sandbox de Claude Code (`/sandbox`). Les règles `deny` d'un `settings.json` commité s'appliquent immédiatement. Les règles `allow` et les hooks attendent que le dossier soit marqué comme de confiance.

## Ce qui est appliqué mécaniquement, et ce qui ne l'est pas

Une instruction dans AGENTS.md reste une **recommandation** : le modèle peut ne pas la suivre. Le kit fait donc vérifier mécaniquement tout ce qui peut l'être :

- **Lints** (`[workspace.lints]`) : `unsafe_code = "forbid"`, `unwrap_used`/`expect_used`/`panic` en avertissement (bloquants via `-D warnings` en CI), `indexing_slicing` dans le protocole. `crates/game_sim/clippy.toml` interdit `Instant::now`, `SystemTime::now` et `HashMap`/`HashSet` (déterminisme).
- **xtask** :
  - `deps-check` : serveur sans rendu, client sans persistence, crates purs sans Bevy ;
  - `protocol-check` : un golden de format modifié exige le bump de version et une entrée de changelog ;
  - `sync-skills --check` : les deux copies des skills sont identiques.
- **CI** : tout ce qui précède, plus fmt, nextest, doctests et cargo-deny (licences, CVE, `bincode` interdit).
- **Hooks et permissions** : voir le tableau ci-dessus.
- **Ne repose que sur la revue** (skill `server-authority-review`, sous-agent `reviewer`, toi) : la validation métier des messages clients, les transactions d'objets, l'absence de blocage dans le tick. `docs/INVARIANTS.md` indique pour chaque règle comment elle est vérifiée.

## Maintenir le kit à jour

- **Skills** : modifier uniquement `.agents/skills/`, puis lancer `cargo xtask sync-skills`. La CI échoue si les copies divergent.
- **Une correction demandée deux fois à un agent** : ajoute une ligne précise dans l'`AGENTS.md` concerné. Mieux encore, transforme-la en lint, test, hook ou règle `deny`.
- **Taille** : garder `AGENTS.md` sous 150 lignes (Claude recommande moins de 200 lignes par fichier ; Codex plafonne la chaîne de fichiers à 32 Kio). Pas de majuscules ni de « IMPORTANT » à répétition : ça pousse le modèle à sur-appliquer la règle.
- **Après chaque montée de Bevy** : mettre à jour les versions et les noms d'API dans AGENTS.md, les AGENTS.md de crate et les skills (skill `bevy-upgrade`).
- **Deux fois par an** : relire `ARCHITECTURE.md`, `INVARIANTS.md` et les ADR. Avec Claude Code, `/doctor prompt-audit` signale les instructions obsolètes ou contradictoires.
- **Mesurer** l'effet des changements d'instructions avec `docs/agents/EVALS.md`.

## Ce que dit la recherche, et pourquoi le kit est court

- Gloaguen et al. (*Evaluating AGENTS.md*, ICLR 2026, arXiv:2602.11988) : les fichiers de contexte, rédigés par un LLM ou par des développeurs, n'ont **pas** amélioré en général le taux de réussite, et ont augmenté le coût d'inférence de plus de 20 %. Les vues d'ensemble du dépôt n'aidaient pas. Ce qui aide : documenter les **pratiques non standard** que l'agent ne peut pas deviner.
- Lulla et al. (arXiv:2601.20404) : avec AGENTS.md, le temps d'exécution médian baisse de 28,6 % et les tokens de sortie de 16,6 %, pour un taux d'achèvement comparable.
- Conclusion appliquée ici : AGENTS.md ne contient que les commandes, les invariants propres au projet, les pièges et des pointeurs. Les procédures longues sont dans des skills chargées seulement si nécessaire. Tout ce qui doit toujours arriver est confié à un mécanisme déterministe.

## Limites et points non vérifiés

- **lightyear 0.31** : la doc docs.rs n'a pas été générée (la dernière doc en ligne est la 0.30.1). Les skills demandent de vérifier l'API dans la doc locale (`cargo doc -p lightyear --open`).
- Les versions marquées `VERIFY` dans `Cargo.toml` (sqlx, thiserror, anyhow, tracing, proptest, insta, divan, rand_chacha) n'ont pas été confirmées par la veille.
- Le format exact de `deny.toml` (schéma v2) et les versions des actions GitHub sont à confirmer au premier lancement.
- Les variantes PowerShell des hooks ne sont pas testées. Les dossiers de skills de Copilot et VS Code ne sont pas vérifiés.
- Le squelette a été compilé et passé à clippy avec la toolchain disponible lors de la création (Rust 1.97, `rust-version` abaissé pour l'occasion), sans dépendances externes. Avec Rust 1.100, le lint `cargo::unused_dependencies` s'ajoute.
