# AI agent kit for a voxel survival sandbox in Rust

This kit is a starting point for the repository of a cartoon-style voxel survival sandbox with realistic mechanics, built for large servers (ADR 0029): Bevy 0.20 client, authoritative headless Bevy server, Rust 1.100 / edition 2024. It aims to make coding agents (Claude Code, Codex, GitHub Copilot, Cursor...) **reliable**. To do so, it gives them the exact commands, the project-specific rules and step-by-step procedures. Above all, it mechanically enforces what must always be true: lints, CI, hooks, permissions.

> Once the kit is installed, this file can be moved to `docs/agents/KIT.md` and replaced by your game's README.

## Contents

```
AGENTS.md                      instructions shared by all agents (< 150 lines)
CLAUDE.md                      "@AGENTS.md" + a few lines specific to Claude Code
crates/<crate>/AGENTS.md       local per-crate rules (read by Codex, Copilot...)
crates/<crate>/CLAUDE.md       "@AGENTS.md" so that Claude Code also loads the local rules
.agents/skills/<name>/         13 skills (SKILL.md + references/ + scripts/): SOURCE OF TRUTH
.claude/skills/<name>/         identical copy for Claude Code (which does not read .agents/)
.claude/settings.json          permissions (allow/ask/deny) + hooks
.claude/hooks/*.sh             bash hooks (active); *.ps1 = PowerShell variants (inactive)
.claude/agents/reviewer.md     read-only review subagent
.github/copilot-instructions.md  summary for the Copilot surfaces that ignore AGENTS.md
.github/workflows/ci.yml       fmt, clippy -D warnings, nextest, doctests, cargo-deny, architecture rules
docs/ARCHITECTURE.md           code map (matklad style), invariants, cross-cutting concerns
docs/INVARIANTS.md             non-negotiable rules and HOW each one is checked
docs/GLOSSARY.md               vocabulary (tick, AOI, palette, reconciliation...) with C#/.NET pointers
docs/adr/                      MADR template + the ADRs (index: docs/adr/README.md)
docs/agents/EVALS.md           reference tasks to measure the effect of the instructions
Cargo.toml                     virtual workspace, resolver 3, workspace.dependencies, workspace.lints
crates/*                       the game's crates (map: AGENTS.md, docs/ARCHITECTURE.md)
crates/xtask                   cargo xtask ci | check | deps-check | sync-skills | protocol-check | config-template
rustfmt.toml, clippy.toml, deny.toml, rust-toolchain.toml, .cargo/config.toml, .config/nextest.toml
.gitignore, .gitattributes     LF enforced (essential for bash scripts on Windows)
```

### The 13 skills

| Skill | Used for |
|---|---|
| `rust-workspace-conventions` | crates, dependencies, errors, lints, Rust idioms (C# pointers) |
| `add-network-message` | adding a message end to end (protocol, version, validation, tests, fuzz) |
| `add-gameplay-system` | deterministic ECS system in `game_sim`, headless tests |
| `voxel-chunk-work` | coordinates, palette, meshing, AO, neighbor remesh, streaming |
| `voxel-shading` | plain voxel shading (ADR 0044): terrain and character materials, light, fog |
| `server-authority-review` | anti-cheat checklist for every client input path |
| `persistence-change` | sqlx migrations, anti-dupe item transactions, write-behind |
| `netcode-prediction` | prediction, reconciliation, interpolation (lightyear) |
| `write-adr` | writing or superseding an ADR (`new-adr.sh` script) |
| `bevy-upgrade` | upgrading Bevy and its ecosystem |
| `performance-profiling` | budgets, Tracy/puffin, before/after benchmarks |
| `testing-strategy` | which test to write, nextest, proptest, insta, headless, bots, netem |
| `voxel-character-art` | low poly voxel characters and accessories, Blockbench export |
| `debug-running-game` | local debug channel (`debug_remote`): status, screenshots, camera, keys, telemetry with curl |

The skills follow the Agent Skills specification:
- `name` in lowercase with hyphens, identical to the folder name;
- `description` in the third person, saying what **and** when, in under 1024 characters;
- body under 500 lines, details in `references/`;
- only the standard `name` and `description` fields, to stay portable across tools.

## Which tool reads what

| Tool | Instructions | Skills | Notes |
|---|---|---|---|
| **Claude Code** | `CLAUDE.md` (which imports `AGENTS.md`), then `crates/*/CLAUDE.md` on demand | `.claude/skills/` | When a CLAUDE.md exists, Claude Code **does not use** AGENTS.md directly, hence the `@AGENTS.md` import and the crate `CLAUDE.md` files. It reads nothing under `.agents/`. Hooks and permissions: `.claude/settings.json`. |
| **Codex** | `AGENTS.md` from the root down to the current folder, concatenated (default cap: **32 KiB**) | `.agents/skills/` (from the current folder up to the root) | Check: `codex --ask-for-approval never "Summarize the current instructions."` |
| **GitHub Copilot** | cloud agent, code review and CLI: `AGENTS.md` (and CLAUDE.md); VS Code Chat: `AGENTS.md`; GitHub.com chat and Visual Studio: **only** `.github/copilot-instructions.md` | Copilot and VS Code support Agent Skills, but the exact folders have not been verified (`.github/skills` or `.claude/skills` depending on the surface) | If needed, also copy the skills into the folder documented by GitHub. |
| **Cursor, Gemini CLI, Zed, Aider...** | `AGENTS.md` (Gemini: set the context file to AGENTS.md; Aider: `read: AGENTS.md`) | varies | — |

## Installing in a repository

1. **Copy** the contents of the `voxel-mmo-agents-kit/` folder to the root of the repository (hidden files included). On Windows, unzip with a tool that keeps files starting with a dot.
2. **Customize**:
   - game name and summary in `AGENTS.md`;
   - `decision-makers` in the ADRs;
   - budgets in the `performance-profiling` skill.
3. **Line endings and permissions** (important on Windows):
   ```sh
   git add --renormalize .
   git update-index --chmod=+x .claude/hooks/*.sh .agents/skills/write-adr/scripts/*.sh .claude/skills/write-adr/scripts/*.sh
   ```
4. **Tools**:
   ```sh
   rustup toolchain install           # reads rust-toolchain.toml (1.100)
   cargo install cargo-nextest cargo-deny cargo-insta --locked
   cargo install sqlx-cli --no-default-features --features rustls,postgres --locked   # per ADR 0006
   ```
5. **Check** that the skeleton compiles: `cargo xtask ci` (or at least `cargo check --workspace`, then `cargo xtask deps-check`).
6. **Validate the ADRs** (`docs/adr/`, status "Proposed"): move each one to "Accepted" or change it before building on it. The open questions are listed at the end of each ADR.
7. **Enable dependencies** as you go: uncomment the lines in the crate `Cargo.toml` files at the first real use.
8. **Protect `mossholm/foundation`** (the main branch) on GitHub: required CI, human review before merge. This is the final deterministic word.

### Windows

- Claude Code runs the hooks through bash: Git for Windows (Git Bash) must be installed. The scripts require neither `jq` nor Python: `jq` is used if present, otherwise `sed`.
- If bash is not available, replace in `.claude/settings.json` each command `bash "$CLAUDE_PROJECT_DIR/.claude/hooks/X.sh"` with
  `powershell -NoProfile -ExecutionPolicy Bypass -File "$CLAUDE_PROJECT_DIR/.claude/hooks/X.ps1"`.
  The `.ps1` variants follow the same logic, but **have not been tested** in this kit: try them once before relying on them.
- No symbolic links in the kit (administrator rights required on Windows, and Git checks them out as text files without `core.symlinks`). This is why the skills are **copied** and why `CLAUDE.md` imports `AGENTS.md`.
- Fast linker: see the commented-out sections of `.cargo/config.toml` (`rust-lld.exe` on Windows).

## Claude Code hooks and permissions

| Mechanism | Effect | Override |
|---|---|---|
| `PreToolUse` → `protect-files.sh` | blocks (exit 2) Edit/Write on `Cargo.lock`, already committed SQL migrations, `.github/workflows/`, `.claude/settings.json` and `.claude/hooks/`, the generated `.claude/skills/` copy, as well as `.env*`/`secrets/` | start Claude Code with `CLAUDE_ALLOW_PROTECTED=lock,workflows,migrations,agent-config` (any subset). Secrets can never be overridden. |
| `PostToolUse` → `format-rust.sh` | `rustfmt` on the modified `.rs` (silent, never fails) | — |
| `Stop` → `stop-cargo-check.sh` | `cargo check --workspace --all-targets` if `.rs`/`.toml` files are modified. On failure, exit 2 and the errors are sent back to Claude, which must fix them. Claude Code gives up after 8 consecutive blocks. | `CLAUDE_SKIP_STOP_CHECK=1` |
| `permissions.deny` | reading and writing `.env*`/`secrets/`, `git push --force`, `rm -rf`, `cargo publish`, `sqlx database drop` | — (deny rules apply in every mode) |
| `permissions.ask` | `cargo add/update/remove/install`, `cargo insta accept/review`, `sqlx migrate run/revert`, `git push`, `git reset --hard`... | — |
| `permissions.allow` | cargo verification commands (check, clippy, test, nextest, fmt, xtask, deny...) and read-only git | — |

Hooks only see the Edit/Write tools: a Bash command can bypass `protect-files`. This is why there are also `deny` rules, and why enabling the Claude Code sandbox (`/sandbox`) is recommended. The `deny` rules of a committed `settings.json` apply immediately. The `allow` rules and the hooks wait until the folder is marked as trusted.

## What is mechanically enforced, and what is not

An instruction in AGENTS.md remains a **recommendation**: the model may not follow it. The kit therefore has everything that can be checked mechanically checked mechanically:

- **Lints** (`[workspace.lints]`): `unsafe_code = "forbid"`, `unwrap_used`/`expect_used`/`panic` as warnings (blocking through `-D warnings` in CI), `indexing_slicing` in the protocol. `crates/game_sim/clippy.toml` forbids `Instant::now`, `SystemTime::now` and `HashMap`/`HashSet` (determinism).
- **xtask**:
  - `deps-check`: server without rendering, client without persistence, pure crates without Bevy;
  - `protocol-check`: a modified format golden requires the version bump and a changelog entry;
  - `sync-skills --check`: the two copies of the skills are identical.
- **CI**: everything above, plus fmt, nextest, doctests and cargo-deny (licenses, CVEs, `bincode` forbidden).
- **Hooks and permissions**: see the table above.
- **Relies on review only** (`server-authority-review` skill, `reviewer` subagent, you): business validation of client messages, item transactions, no blocking in the tick. `docs/INVARIANTS.md` states for each rule how it is checked.

## Keeping the kit up to date

- **Skills**: edit only `.agents/skills/`, then run `cargo xtask sync-skills`. CI fails if the copies diverge.
- **A correction asked of an agent twice**: add a precise line to the relevant `AGENTS.md`. Better still, turn it into a lint, test, hook or `deny` rule.
- **Size**: keep `AGENTS.md` under 150 lines (Claude recommends under 200 lines per file; Codex caps the file chain at 32 KiB). No capitals or repeated "IMPORTANT": it pushes the model to over-apply the rule.
- **After each Bevy upgrade**: update the versions and API names in AGENTS.md, the crate AGENTS.md files and the skills (`bevy-upgrade` skill).
- **Twice a year**: reread `ARCHITECTURE.md`, `INVARIANTS.md` and the ADRs. With Claude Code, `/doctor prompt-audit` flags obsolete or contradictory instructions.
- **Measure** the effect of instruction changes with `docs/agents/EVALS.md`.

## What the research says, and why the kit is short

- Gloaguen et al. (*Evaluating AGENTS.md*, ICLR 2026, arXiv:2602.11988): context files, whether written by an LLM or by developers, did **not** improve the success rate in general, and increased inference cost by more than 20%. Repository overviews did not help. What helps: documenting the **non-standard practices** the agent cannot guess.
- Lulla et al. (arXiv:2601.20404): with AGENTS.md, median run time drops by 28.6% and output tokens by 16.6%, for a comparable completion rate.
- Conclusion applied here: AGENTS.md contains only the commands, the project-specific invariants, the pitfalls and pointers. Long procedures live in skills loaded only when needed. Everything that must always happen is handed to a deterministic mechanism.

## Limitations and unverified points

- **lightyear 0.31**: the docs.rs documentation was not generated (the latest online docs are 0.30.1). The skills ask to check the API in the local docs (`cargo doc -p lightyear --open`).
- The versions marked `VERIFY` in `Cargo.toml` (thiserror, anyhow, proptest, insta, and the commented-out sqlx and rand_chacha) were not confirmed by the survey.
- The exact format of `deny.toml` (v2 schema) and the GitHub Actions versions are to be confirmed on the first run.
- The PowerShell variants of the hooks are not tested. The Copilot and VS Code skill folders are not verified.
- The skeleton was compiled and run through clippy with the toolchain available at creation time (Rust 1.97, `rust-version` lowered for the occasion), without external dependencies. With Rust 1.100, the `cargo::unused_dependencies` lint is added.

## License

The source code is under the GNU General Public License, version 3 only (`LICENSE`). Third-party files of the content packs keep their own licences: see each pack's `CREDITS.md` (for the game pack, `content/mossholm_survival/CREDITS.md`). Code adapted from other projects, and the font built into the game, are listed in `THIRD_PARTY_NOTICES.md`.
