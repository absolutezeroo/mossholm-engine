//! No file of the repository names someone's home folder, hence their session's name (audit 2,
//! QUALITE-05): the repository is public. `~` says the same. Only a test, so that it runs with the
//! others on every push.

/// The first folder under a home root in `line`: `/Users/<name>/` or `/home/<name>/`, with either
/// slash. The root must begin a path: `site.example/home/page/` is an address.
fn named_home(line: &str) -> Option<&str> {
    let is_slash = |c: char| c == '/' || c == '\\';
    let is_name = |c: char| c.is_alphanumeric() || "._-".contains(c);
    for (at, _) in line.match_indices(is_slash) {
        let before = line[..at].trim_end_matches(is_slash);
        let mut end = before.chars().rev();
        let begins = match end.next() {
            // A drive, as in `D:/`.
            Some(':') => end.next().is_some_and(|c| c.is_ascii_alphabetic()),
            Some(c) => !is_name(c) && c != '~' && c != '}',
            None => true,
        };
        let rest = line[at..].trim_start_matches(is_slash);
        let Some(root) = ["Users", "users", "home"]
            .into_iter()
            .find(|root| rest.starts_with(root))
        else {
            continue;
        };
        let after = &rest[root.len()..];
        let path = after.trim_start_matches(is_slash);
        if !begins || path.len() == after.len() {
            continue;
        }
        let name = path.split(|c| !is_name(c)).next().unwrap_or_default();
        if !name.is_empty() && path[name.len()..].starts_with(is_slash) {
            return Some(name);
        }
    }
    None
}

mod tests {
    use super::named_home;
    use crate::{output, workspace_root};

    /// Names that are nobody's: the example of a library's documentation.
    const NOBODY: &[&str] = &["Alice"];

    #[test]
    fn a_home_folder_is_found_in_every_form() {
        for line in [
            r"see D:\Users\someone\notes",
            "[x](file:///D:/Users/someone/.cargo/a.rs)",
            "(D:/Users/someone/a)",
            "/home/someone/a",
            r"D:\\Users\\someone\\a",
        ] {
            assert_eq!(named_home(line), Some("someone"), "{line}");
        }
        for line in [
            "~/.cargo/registry",
            "https://site.example/home/page/a.pdf",
            "Home/End keys, a home-made one",
            "the folders under /home and /mossholm",
            "$HOME/.cache/cargo",
        ] {
            assert_eq!(named_home(line), None, "{line}");
        }
    }

    /// Only the places are told: the test's own output is public too.
    #[test]
    fn no_file_names_the_home_folder_of_someone() {
        let listed = output("git", &["ls-files", "-z"]).unwrap();
        let mut found = Vec::new();
        for path in listed.split('\0').filter(|path| !path.is_empty()) {
            // This file holds the examples above. Not a text (a picture): nothing to read.
            if path == "crates/xtask/src/home_paths.rs" {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(workspace_root().join(path)) else {
                continue;
            };
            for (number, line) in text.lines().enumerate() {
                if named_home(line).is_some_and(|name| !NOBODY.contains(&name)) {
                    found.push(format!("{path}:{}", number + 1));
                }
            }
        }
        assert!(found.is_empty(), "write `~` instead: {found:#?}");
    }
}
