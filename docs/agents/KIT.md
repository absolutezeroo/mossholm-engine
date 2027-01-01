# How coding agents are set up here

What makes coding agents (Claude Code, Codex, GitHub Copilot, Cursor...) reliable in this repository: the exact commands, the project's own rules, step-by-step procedures, and above all mechanical checks (lints, CI, hooks, permissions) of what must always be true.

## Contents

```
AGENTS.md                      instructions shared by all agents
CLAUDE.md                      "@AGENTS.md" + what is specific to Claude Code
crates/<crate>/AGENTS.md       local rules of the crate (read by Codex, Copilot...)
crates/<crate>/CLAUDE.md       "@AGENTS.md" so that Claude Code also loads the local rules
.agents/skills/<name>/         the skills (SKILL.md, references/, scripts/): SOURCE OF TRUTH
.claude/skills/<name>/         identical copy for Claude Code (which does not read .agents/)
.claude/settings.json          permissions (allow/ask/deny) + hooks
.claude/hooks/*.sh             bash hooks (active); *.ps1 = PowerShell variants (inactive, never tested)
.claude/agents/reviewer.md     read-only review subagent
.github/copilot-instructions.md  summary for the Copilot surfaces that ignore AGENTS.md
docs/agents/EVALS.md           reference tasks to measure the effect of the instructions
```

The skills and what each is for: the end of `AGENTS.md`. They follow the Agent Skills specification: `name` in lowercase with hyphens, the folder's name; a `description` that says what **and** when; a body under 500 lines, details in `references/`; only these two fields, to stay portable.

## Which tool reads what

| Tool | Instructions | Skills | Notes |
|---|---|---|---|
| **Claude Code** | `CLAUDE.md` (which imports `AGENTS.md`), then `crates/*/CLAUDE.md` on demand | `.claude/skills/` | When a CLAUDE.md exists, Claude Code **does not use** AGENTS.md directly, hence the `@AGENTS.md` import and the crate `CLAUDE.md` files. It reads nothing under `.agents/`. Hooks and permissions: `.claude/settings.json`. |
| **Codex** | `AGENTS.md` from the root down to the current folder, concatenated (default cap: **32 KiB**) | `.agents/skills/` (from the current folder up to the root) | Check: `codex --ask-for-approval never "Summarize the current instructions."` |
| **GitHub Copilot** | cloud agent, code review and CLI: `AGENTS.md` (and CLAUDE.md); VS Code Chat: `AGENTS.md`; GitHub.com chat and Visual Studio: **only** `.github/copilot-instructions.md` | Copilot and VS Code support Agent Skills, but the exact folders have not been verified (`.github/skills` or `.claude/skills` depending on the surface) | If needed, also copy the skills into the folder documented by GitHub. |
| **Cursor, Gemini CLI, Zed, Aider...** | `AGENTS.md` (Gemini: set the context file to AGENTS.md; Aider: `read: AGENTS.md`) | varies | — |

## Windows

- Claude Code runs the hooks through bash: Git for Windows (Git Bash) must be installed. The scripts need neither `jq` nor Python: `jq` is used if present, otherwise `sed`.
- No symbolic links (administrator rights on Windows, and Git checks them out as text files without `core.symlinks`): the skills are **copied**, and `CLAUDE.md` imports `AGENTS.md`.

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

An instruction in AGENTS.md remains a **recommendation**: the model may not follow it. What can be checked mechanically is:

- **Lints** (`[workspace.lints]`, blocking in CI) and the `clippy.toml` of the crates that must be deterministic (no clock, no hashed collection).
- **`cargo xtask ci`** and `.github/workflows/ci.yml`: the checks listed in `docs/COMMANDS.md`, "Full CI locally". The local one also lints and tests the builds with `debug_remote` and `load_test`; the one on GitHub also runs `protocol-check` and tests on Linux and Windows.
- **Hooks and permissions**: the table above.
- **By review only** (skill `server-authority-review`, subagent `reviewer`, the owner): the business validation of client messages, item transactions, no blocking in the tick. `docs/INVARIANTS.md` says for each rule how it is checked.

## Keeping it up to date

- **Skills**: edit only `.agents/skills/`, then `cargo xtask sync-skills`. CI fails if the copies diverge.
- **A correction asked of an agent twice**: add a precise line to the relevant `AGENTS.md`. Better, turn it into a lint, a test, a hook or a `deny` rule.
- **Size**: `AGENTS.md` is loaded in every context (Codex caps the chain of files at 32 KiB by default). The root file stays under 24 KiB: what a command does in full goes to `docs/COMMANDS.md`. With the longest crate file (`game_client`, 21 KiB on 2027-01-01) the chain still passes the cap, and what is past it is not read: raise `project_doc_max_bytes` in its configuration. Rules and pointers only; no capitals nor repeated "IMPORTANT", which push the model to over-apply a rule.
- **Measure** the effect of a change of the instructions with `docs/agents/EVALS.md`.

## What the research says, and why the instructions are short

- Gloaguen et al. (*Evaluating AGENTS.md*, ICLR 2026, arXiv:2602.11988): context files, whether written by an LLM or by developers, did **not** improve the success rate in general, and increased inference cost by more than 20%. Repository overviews did not help. What helps: documenting the **non-standard practices** the agent cannot guess.
- Lulla et al. (arXiv:2601.20404): with AGENTS.md, median run time drops by 28.6% and output tokens by 16.6%, for a comparable completion rate.
- Conclusion applied here: AGENTS.md contains only the commands, the project-specific invariants, the pitfalls and pointers. Long procedures live in skills loaded only when needed. Everything that must always happen is handed to a deterministic mechanism.
