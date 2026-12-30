//! `cargo xtask protocol-check`: a change of the wire format since a base branch must come with a
//! `PROTOCOL_VERSION` bump and a changelog entry. And, without any base ([`pins`]): each format's
//! golden bytes are those its version was given to.

pub(crate) mod pins;

use crate::{Result, output};

/// The remote main branch: what `protocol-check` compares with when no base is given.
pub(super) const MAIN_BRANCH: &str = "origin/mossholm/foundation";

/// Folders (and files) of "golden" bytes: `game_protocol`'s messages, and `game_net`'s
/// replicated components, input and lightyear registration order. A changed or deleted golden
/// means a wire format change.
const PROTOCOL_GOLDENS: &[&str] = &[
    "crates/game_protocol/tests/snapshots",
    // The LAN token exchange's pinned bytes (protocol v10), in a file of their own.
    "crates/game_protocol/tests/lan_golden.rs",
    "crates/game_protocol/tests/command_golden.rs",
    // The look on the wire (ADR 0043 amendment of 2026-12-21).
    "crates/game_protocol/tests/appearance_golden.rs",
    "crates/game_net/tests/snapshots",
    // The registry snapshot's payload is the content hash's preimage (protocol v9).
    "crates/game_content/src/snapshot/snapshots",
];

/// The encoded chunk, sent and saved. (The far tile's bytes are only pinned: [`pins`].)
const CHUNK_GOLDENS: &[&str] = &["crates/game_voxel/src/chunk/snapshots"];

/// Sources that define the wire format. Warning only when they change without a snapshot:
/// an internal refactor does not necessarily change the format.
const WIRE_SOURCES: &[&str] = &[
    "crates/game_protocol/src",
    "crates/game_net/src/protocol.rs",
    // Replicated components (`SimPos`, `SimVel`, `MoveState`) and their `SubBlockPos` field.
    "crates/game_sim/src/physics/movement.rs",
    "crates/game_sim/src/physics/player.rs",
    "crates/game_voxel/src/spatial/fixed.rs",
    // The registry snapshot's preimage and its caps (`MAX_SNAPSHOT_*`, `MAX_BLOCK_NAME_LEN`,
    // `BlockFlags::KNOWN`).
    "crates/game_content/src/content_hash.rs",
    "crates/game_content/src/snapshot.rs",
    // Reads it back.
    "crates/game_content/src/snapshot/decode.rs",
    "crates/game_content/src/snapshot/decode/types.rs",
    "crates/game_content/src/snapshot/shapes.rs",
    "crates/game_voxel/src/registry.rs",
    // The chunk and the far tile.
    "crates/game_voxel/src/chunk/codec.rs",
    "crates/game_voxel/src/far.rs",
];

/// Splits `git diff --name-status` output into (added, changed) paths. A changed, deleted or
/// renamed golden proves a format change; an added one is a new format only if a wire source
/// changed too (otherwise it is new coverage of the current format).
fn split_name_status(name_status: &str) -> (Vec<&str>, Vec<&str>) {
    let mut added = Vec::new();
    let mut changed = Vec::new();
    for line in name_status.lines() {
        let mut fields = line.split('\t');
        let status = fields.next().unwrap_or_default();
        // Renames and copies list the old then the new path: report the new one.
        let Some(path) = fields.next_back() else {
            continue;
        };
        if status.starts_with('A') {
            added.push(path);
        } else {
            changed.push(path);
        }
    }
    (added, changed)
}

fn git_diff(args: &[&str], range: &str, paths: &[&str]) -> Result<String> {
    let mut all = vec!["diff"];
    all.extend_from_slice(args);
    all.push(range);
    all.push("--");
    all.extend_from_slice(paths);
    output("git", &all)
}

/// `cargo xtask protocol-check [base | --pins | --pin]`.
pub(super) fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("--pin") => pins::run(true),
        Some("--pins") => pins::run(false),
        base => {
            pins::run(false)?;
            protocol_check(base.unwrap_or(MAIN_BRANCH))
        }
    }
}

/// Whether git knows `base`: a fresh copy of the sources may have no remote branch.
pub(super) fn has_base(base: &str) -> bool {
    let commit = format!("{base}^{{commit}}");
    output("git", &["rev-parse", "--verify", "--quiet", &commit]).is_ok()
}

pub(super) fn protocol_check(base: &str) -> Result<()> {
    let range = format!("{base}...HEAD");
    let goldens = [PROTOCOL_GOLDENS, CHUNK_GOLDENS].concat();
    let snapshots = git_diff(&["--name-status"], &range, &goldens)?;
    let (added, wire_changed) = split_name_status(&snapshots);
    let sources = git_diff(&["--name-only"], &range, WIRE_SOURCES)?;
    let sources = sources.trim();
    // A new golden next to a changed wire source is a new format (new message, component...).
    // A new golden alone only covers the current format: the changelog must still say so.
    let format_changed = !wire_changed.is_empty() || (!added.is_empty() && !sources.is_empty());
    if !format_changed && added.is_empty() {
        if !sources.is_empty() {
            eprintln!(
                "xtask: warning, wire format sources changed without any change to the golden \
                 snapshots ({}):\n{sources}\nIf the wire format changes, add/update the golden \
                 test then increment PROTOCOL_VERSION.",
                goldens.join(", ")
            );
        }
        println!("xtask: wire format unchanged since {base}");
        return Ok(());
    }
    let src_diff = git_diff(&[], &range, &["crates/game_protocol/src"])?;
    let bumped = src_diff
        .lines()
        .any(|l| l.starts_with('+') && l.contains("pub const PROTOCOL_VERSION"));
    let changelog = git_diff(
        &["--name-only"],
        &range,
        &["crates/game_protocol/PROTOCOL_CHANGELOG.md"],
    )?;
    let mut missing = Vec::new();
    if format_changed && !bumped {
        missing.push("increment PROTOCOL_VERSION");
    }
    if changelog.trim().is_empty() {
        missing.push("add an entry to crates/game_protocol/PROTOCOL_CHANGELOG.md");
    }
    let goldens: Vec<&str> = wire_changed.iter().chain(&added).copied().collect();
    if !missing.is_empty() {
        return Err(format!(
            "the wire format goldens changed since {base}; you must: {}.\nGoldens:\n{}\nWire \
             sources:\n{sources}",
            missing.join(" and "),
            goldens.join("\n")
        ));
    }
    if format_changed {
        println!("xtask: protocol change correctly versioned");
    } else {
        println!(
            "xtask: new golden(s) only, documented in the changelog, no wire source changed: \
             coverage of the current format (no PROTOCOL_VERSION bump required):\n{}",
            goldens.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::split_name_status;

    #[test]
    fn added_snapshots_are_split_from_changed_ones() {
        let out = "A\tcrates/game_net/tests/snapshots/new.snap\n\
                   M\tcrates/game_protocol/tests/snapshots/a.snap\n\
                   D\tcrates/game_protocol/tests/snapshots/b.snap\n\
                   R087\tcrates/x/old.snap\tcrates/x/new.snap\n";
        let (added, changed) = split_name_status(out);
        assert_eq!(added, ["crates/game_net/tests/snapshots/new.snap"]);
        assert_eq!(
            changed,
            [
                "crates/game_protocol/tests/snapshots/a.snap",
                "crates/game_protocol/tests/snapshots/b.snap",
                "crates/x/new.snap",
            ]
        );
        assert_eq!(split_name_status(""), (vec![], vec![]));
    }
}
