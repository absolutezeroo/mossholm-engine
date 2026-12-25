//! Where a program looks for the content folder when no setting names it. The pure half: the
//! caller gives its executable's path and reads the disk.

use std::path::{Path, PathBuf};

use super::{ConfigError, ConfigOrigin, Sourced};

/// Name of the content folder, beside a built game's executable as in the repository.
const FOLDER: &str = "content";

/// The folders looked at for the packs when neither a file nor a variable sets `content_dir`,
/// first to last. The server and the client look in the same ones.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DefaultContentDirs(Vec<PathBuf>);

impl DefaultContentDirs {
    /// Where a program finds the repository, when no content is beside its executable. A
    /// development build (`cargo run` and the tests, whose executable is in a build folder, anywhere
    /// on the disk) knows the sources it was compiled from.
    #[cfg(debug_assertions)]
    pub const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    /// A release build may be carried to another machine: it holds no path of the one that built it
    /// (audit 2, QUALITE-11), and looks in the folder it is started from, which is the repository
    /// for `cargo run --release` and the measuring tools.
    #[cfg(not(debug_assertions))]
    pub const SOURCES: &str = ".";

    /// The folders of the program at `executable`: `content/` beside it, where a delivered game has
    /// it, then the one of [`Self::SOURCES`].
    #[must_use]
    pub fn of(executable: Option<&Path>) -> Self {
        Self::new(executable, Path::new(Self::SOURCES))
    }

    fn new(executable: Option<&Path>, sources: &Path) -> Self {
        let beside = executable.and_then(Path::parent);
        Self(
            beside
                .into_iter()
                .chain([sources])
                .map(|folder| folder.join(FOLDER))
                .collect(),
        )
    }

    /// The first one that is a folder. When none is, the first of all, where a built game's
    /// content goes: [`check`](Self::check) refuses it with the reason.
    pub fn choose(&self, is_folder: impl Fn(&Path) -> bool) -> PathBuf {
        self.0
            .iter()
            .find(|dir| is_folder(dir))
            .or(self.0.first())
            .cloned()
            .unwrap_or_default()
    }

    /// Refuses a `content_dir` left at its default when no folder was found, naming each one
    /// looked at. A folder the player named is theirs: reading it says what is wrong with it.
    pub fn check(
        &self,
        content_dir: &Sourced<PathBuf>,
        is_folder: impl Fn(&Path) -> bool,
    ) -> Result<(), ConfigError> {
        if content_dir.origin != ConfigOrigin::Default || is_folder(&content_dir.value) {
            return Ok(());
        }
        let looked_at: String = self
            .0
            .iter()
            .map(|dir| format!("\n  - {}", dir.display()))
            .collect();
        Err(ConfigError {
            field: "content_dir".to_owned(),
            origin: ConfigOrigin::Default,
            message: format!(
                "the game's `{FOLDER}` folder was not found. Copy it beside the executable, or \
                 name it with `content_dir` or VOXEL_CONTENT_DIR. Looked at:{looked_at}"
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> DefaultContentDirs {
        DefaultContentDirs::new(Some(Path::new("games/game.exe")), Path::new("sources"))
    }

    fn beside() -> PathBuf {
        Path::new("games").join("content")
    }

    fn repository() -> PathBuf {
        Path::new("sources").join("content")
    }

    /// Failed before: only the folder of the machine that compiled the game was known, so a
    /// built game did not start anywhere else.
    #[test]
    fn a_built_game_takes_the_content_beside_it() {
        // Another machine: the sources are not there.
        assert_eq!(dirs().choose(|dir| dir == beside()), beside());
        // The machine that built it: its own content still comes first.
        assert_eq!(dirs().choose(|_| true), beside());
    }

    #[test]
    fn a_program_run_from_its_build_folder_takes_the_repositorys_content() {
        assert_eq!(dirs().choose(|dir| dir == repository()), repository());
        // The system does not always tell where the executable is.
        let unknown = DefaultContentDirs::new(None, Path::new("sources"));
        assert_eq!(unknown.choose(|_| true), repository());
    }

    #[test]
    fn content_found_nowhere_is_refused_with_every_folder_looked_at() {
        let chosen = Sourced::new(dirs().choose(|_| false), ConfigOrigin::Default);
        assert_eq!(chosen.value, beside());
        let error = dirs().check(&chosen, |_| false).unwrap_err().to_string();
        for dir in [beside(), repository()] {
            assert!(error.contains(&dir.display().to_string()), "{error}");
        }
        assert!(error.contains("VOXEL_CONTENT_DIR"), "{error}");
        assert_eq!(dirs().check(&chosen, |_| true), Ok(()));
    }

    /// A folder the player named fails where it is read, under its own name.
    #[test]
    fn a_named_folder_is_not_judged_here() {
        let named = Sourced::new(
            PathBuf::from("elsewhere"),
            ConfigOrigin::Env {
                name: "VOXEL_CONTENT_DIR",
            },
        );
        assert_eq!(dirs().check(&named, |_| false), Ok(()));
    }
}
