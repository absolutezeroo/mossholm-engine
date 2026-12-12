<!-- For the Copilot surfaces that do not read AGENTS.md (chat on GitHub.com, Visual Studio).
The Copilot cloud agent, Copilot CLI and VS Code already read AGENTS.md: this file is only a summary of it. -->

# Copilot instructions

The source of truth is the root `AGENTS.md`, with each crate's `AGENTS.md`. Summary:

- Voxel survival sandbox with realistic mechanics, built for large servers (100 players with ease, 1000 as the target; ADR 0029), in Rust 2024: Bevy 0.20 client, **authoritative** headless Bevy server, **deterministic** shared simulation `game_sim`.
- Cost model (ADR 0029, INV-30): the server's cost follows player activity, never the size of the loaded world (no random ticks; lasting processes caught up when observed; block updates on events).
- Check with `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo nextest run --workspace --locked`; full local CI: `cargo xtask ci`.
- Never trust the client: every message is bounded, rate-limited and validated on the server side.
- No `unwrap`/`expect`/`panic!` in `game_protocol`, `game_server`, `game_persistence` outside tests. No `unsafe`.
- Any wire format change: `PROTOCOL_VERSION` + 1, `PROTOCOL_CHANGELOG.md`, golden test. Variants added at the end.
- Item or currency transfers: a single SQL transaction. Committed migrations are never modified.
- Every tunable in a validated config file (ADR 0020); no new `std::env::var` outside the config layer.
- Detailed procedures: `.agents/skills/*/SKILL.md`. Decisions: `docs/adr/`.
- Everything written into the repository is in English (code, comments, docs); answer the developer in French.
