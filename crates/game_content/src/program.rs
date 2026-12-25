//! Which build of the program this is: what the title shows, the first line of every log, and what a
//! backup or a measure is signed with. One version for every executable, the workspace's
//! (`Cargo.toml`).

/// The commit a delivered build was made from. `cargo xtask dist` gives it to the compiler; a
/// build made by hand has none, and says so rather than name a commit it may not match.
const COMMIT: Option<&str> = option_env!("MOSSHOLM_COMMIT");

/// `0.1.0 (3f2a9c1d04be)`, or `0.1.0 (development build)`.
#[must_use]
pub fn program_version() -> String {
    version_of(COMMIT)
}

fn version_of(commit: Option<&str>) -> String {
    let commit = commit.unwrap_or("development build");
    format!("{} ({commit})", env!("CARGO_PKG_VERSION"))
}

/// The commit this build was made from, if it is a delivered one.
#[must_use]
pub fn program_commit() -> Option<&'static str> {
    COMMIT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_says_the_commit_it_was_built_from_or_that_it_has_none() {
        let number = env!("CARGO_PKG_VERSION");
        assert_eq!(version_of(Some("abc123")), format!("{number} (abc123)"));
        assert_eq!(version_of(None), format!("{number} (development build)"));
    }
}
