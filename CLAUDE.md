@AGENTS.md

<!-- Claude Code reads CLAUDE.md and not AGENTS.md when both exist: the import above avoids
any duplication. No symbolic link (Windows). Keep this file short. -->

## Claude Code specifics

- Skills: `.claude/skills/`, which is a copy of `.agents/skills/` (the source of truth). Edit `.agents/skills/` then run `cargo xtask sync-skills`. CI checks that both are identical.
- Hooks (`.claude/settings.json`):
  - after each Edit/Write of a `.rs` file, `rustfmt` runs automatically;
  - after each Edit/Write under `.agents/skills/`, `cargo xtask sync-skills` regenerates `.claude/skills/` (a deletion done through Bash is not seen: run it by hand);
  - before Edit/Write, `protect-files` blocks `Cargo.lock`, already committed migrations, `.github/workflows/`, `.env*`/`secrets/`, the `.claude/` config and the `.claude/skills/` copy. If the task really requires it, ask the user;
  - at the end of a turn, the Stop hook runs `cargo check --workspace --all-targets`, unless `CLAUDE_SKIP_STOP_CHECK=1`, which the owner's local settings set since agents do not compile here. If it blocks you, fix the displayed error instead of working around the hook.
  - at session start, once a day, `cargo xtask target-gc` runs in the background (output in `target/target-gc.log`; `CLAUDE_SKIP_TARGET_GC=1` skips it).
- Plugins enabled for this project (`enabledPlugins` in `.claude/settings.json`): `context7` (up-to-date library docs; docs.rs and the official migration guides remain the reference), `pr-review-toolkit` (specialized review agents, complementing `reviewer`). `ponytail` is disabled here: its "shortest diff" rule conflicts with this project's quality bar. Plugins with nothing to do in a Rust game (web tooling, generic process skills) stay disabled here too: they crowd the skill list and hide this project's skills.
- Code navigation: to find a definition, every reference or caller of a symbol, a trait's implementations, or the type of an expression, use the `LSP` tool (rust-analyzer, component of `rust-toolchain.toml`; it is deferred: load it with ToolSearch `select:LSP`) before Grep. Grep stays right for text, comments, strings and non-Rust files.
- Skill descriptions (`.agents/skills/*/SKILL.md`) start with their trigger ("Use when…") and stay under 400 characters: the skill list is shortened when many plugins are enabled, and a trigger placed at the end is cut.
- Per-crate rules are in `crates/<crate>/AGENTS.md`, imported by `crates/<crate>/CLAUDE.md` (loaded when you touch a file of the crate).
- Before declaring done a change that adds a feature or a rule of the game, or that touches a client message, a server handler or persistence, run the `reviewer` subagent (`.claude/agents/reviewer.md`) for a fresh-eyes review.
- At the end of a branch whose `cargo xtask quality diff` holds a REVIEW or IMPORTANT signal, or that adds a module or a `pub` item to a crate's root, run the `maintainer` subagent (`.claude/agents/maintainer.md`) once. Give it the folder of the tree and a file with the patch and the commits' messages (`git log -p --reverse <from>..<head>` into your temporary folder): it runs no git. Check each finding in the code before you act on it.
- **An animal or a monster asked for goes through three agents, one after the other, without the owner asking for each** (their choice, 2027-01-02): `modeller` (its body) → `animator` (how it moves) → `painter` (its coat). Never two at once: they work in the same tree. Give each the folder of the tree, what the owner asked in their own words, and the whole report of the one before; open its sheet yourself and commit before the next one. When one asks something of the one before, send it back once. Then show the owner the last sheet and the films: nothing enters a pack before their yes. One that only moves badly starts at `animator`, one badly painted at `painter`.
- Large undertaking (new module: inventory, trading, combat, chunk streaming…): start with in-depth research (skill `anthropic-skills:deep-research`) on best practices and the state of the ecosystem, present the sourced synthesis, then switch to plan mode, write the plan in a `SPEC.md`, then implement crate by crate. If the context was compacted, the task was probably too big: split it.
