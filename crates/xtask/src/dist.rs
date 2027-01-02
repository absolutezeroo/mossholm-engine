//! `cargo xtask dist`: the game as a player receives it (audit 2, QUALITE-02), std only.
//!
//! One archive for this system, in `target/releases/`: the two executables (the game and the
//! dedicated server, profile `dist`), the packs of `content/`, the licence, the notices and the
//! licence texts of every library linked in ([`notices`]). It is named after the version and the
//! commit, which the executables show too (`game_content::program_version`): the GPL asks that
//! whoever receives a build can have its sources, so one must know which they are.
//!
//! What may go in is judged before anything is built ([`contents`]), and `--check` stops there: only
//! files git tracks, none that a licence keeps out of the repository, a licence text for every
//! library. Files whose licence is not settled refuse the archive, unless it is `--private`: one to
//! try on one's own machines, never to share.
//!
//! The executables hold no path of this machine: the compiler is told other names for its folders,
//! and what it wrote is searched for the real ones.
//!
//! Nothing is published: the archive stays on this machine.

mod contents;
mod notices;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ci::has_cargo_subcommand;
use crate::json::Json;
use crate::{Result, output, workspace_root};

pub const USAGE: &str = "dist [--check | --dry-run] [--private]\n  the game as an archive for this system, in target/releases/ (nothing is published):\n  --check           only judges what would go in (files, licences); builds nothing\n  --dry-run         the same, and lists every file\n  --private         accepts files whose licence is not settled and changes that are not committed:\n                    an archive to try on one's own machines, never to share";

/// The packages delivered, each with its executable of the same name.
const EXECUTABLES: &[&str] = &["game", "game_server"];
/// The file of the libraries' licences, in the archive.
const LICENSES_FILE: &str = "THIRD_PARTY_LICENSES.txt";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Options {
    check: bool,
    list: bool,
    private: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut options = Self::default();
        for arg in args {
            match arg.as_str() {
                "--check" => options.check = true,
                "--dry-run" => {
                    options.check = true;
                    options.list = true;
                }
                "--private" => options.private = true,
                other => return Err(format!("dist: unknown argument `{other}`\n{USAGE}")),
            }
        }
        Ok(options)
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let options = Options::parse(args)?;
    let root = workspace_root();
    let files = contents::files(&root)?;
    let metadata = output("cargo", &["metadata", "--format-version", "1", "--locked"])?;
    let metadata = Json::parse(&metadata).map_err(|e| format!("cargo metadata: {e}"))?;
    let licenses = notices::text(&root, &metadata, EXECUTABLES)?;
    report(&files, &licenses, options.list);
    let unsettled = contents::unsettled(&files, contents::UNSETTLED);
    for (file, why) in &unsettled {
        println!("  licence not settled: {file}: {why}");
    }
    if options.check {
        println!("xtask: what the archive would hold is OK, but for the lines above, if any");
        return Ok(());
    }
    if !unsettled.is_empty() && !options.private {
        return Err(format!(
            "{} files whose licence is not settled: settle them and take them out of `UNSETTLED` \
             (crates/xtask/src/dist/contents.rs), or make an archive to keep with --private",
            unsettled.len()
        ));
    }
    let changes = output("git", &["status", "--porcelain"])?;
    if !changes.trim().is_empty() && !options.private {
        return Err(format!(
            "changes that are not committed: the archive could not say what its sources are:\n{changes}"
        ));
    }
    if !has_cargo_subcommand("deny") {
        return Err(
            "the libraries' licences cannot be judged (cargo install cargo-deny --locked)"
                .to_owned(),
        );
    }
    crate::cargo(&["deny", "check", "licenses"])?;

    let mut commit = output("git", &["rev-parse", "--short=12", "HEAD"])?
        .trim()
        .to_owned();
    if !changes.trim().is_empty() {
        commit.push_str("+changes");
    }
    let target_dir = metadata
        .get("target_directory")
        .and_then(Json::as_str)
        .ok_or("cargo metadata: no `target_directory`")?;
    let mut executables = Vec::new();
    // One at a time: built together, the server would get the client's Bevy, drawing included.
    for package in EXECUTABLES {
        build(&root, package, &commit)?;
        let file = format!("{package}{}", std::env::consts::EXE_SUFFIX);
        executables.push(Path::new(target_dir).join("dist").join(file));
    }
    let paths = machine_paths(&root);
    for executable in &executables {
        let bytes =
            fs::read(executable).map_err(|e| format!("reading {}: {e}", executable.display()))?;
        let found: Vec<&str> = (paths.iter())
            .map(|(path, _)| path.as_str())
            .filter(|path| holds(&bytes, path))
            .collect();
        if !found.is_empty() {
            let told = format!(
                "{} holds paths of this machine: {}",
                executable.display(),
                found.join(", ")
            );
            if !options.private {
                return Err(told);
            }
            println!("xtask: {told}");
        }
    }

    let version = version(&metadata)?;
    let name = archive_name(&version, &commit, options.private);
    let folder = root.join("target").join("releases").join(&name);
    assemble(&root, &folder, &files, &executables, &licenses)?;
    write(&folder.join("README.txt"), &readme(&version, &commit))?;
    let archive = pack(&folder, &name)?;
    println!("xtask: {} (published nowhere)", archive.display());
    Ok(())
}

/// What the archive holds, by top folder, or file by file.
fn report(files: &[contents::File], licenses: &str, every_file: bool) {
    println!("in the archive:");
    for name in EXECUTABLES {
        println!("  {name} (built with the profile `dist`)");
    }
    println!("  README.txt");
    println!("  {LICENSES_FILE} ({} KiB)", licenses.len() / 1024);
    if every_file {
        for file in files {
            println!("  {} ({} bytes)", file.path, file.bytes);
        }
        return;
    }
    let mut groups: Vec<(String, usize, u64)> = Vec::new();
    for file in files {
        let mut parts = file.path.split('/');
        let group = match (parts.next(), parts.next(), parts.next()) {
            (Some(top), Some(pack), Some(_)) => format!("{top}/{pack}/"),
            _ => file.path.clone(),
        };
        match groups.last_mut() {
            Some((last, count, bytes)) if *last == group => {
                *count += 1;
                *bytes += file.bytes;
            }
            _ => groups.push((group, 1, file.bytes)),
        }
    }
    for (group, count, bytes) in groups {
        println!("  {group} ({count} files, {} KiB)", bytes / 1024);
    }
}

fn build(root: &Path, package: &str, commit: &str) -> Result<()> {
    let args = ["build", "--profile", "dist", "--locked", "-p", package];
    println!("$ MOSSHOLM_COMMIT={commit} cargo {}", args.join(" "));
    let status = Command::new("cargo")
        .args(args)
        .env("MOSSHOLM_COMMIT", commit)
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags(&machine_paths(root)))
        .current_dir(root)
        .status()
        .map_err(|e| format!("failed to run `cargo`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the build of {package} failed ({status})"))
    }
}

/// The folders of this machine the compiler writes in what it builds (the places of panics, the
/// assets built in), each with the name it writes instead. The compiler takes the last one that
/// matches: from the widest to the narrowest.
fn machine_paths(root: &Path) -> Vec<(String, &'static str)> {
    let from_env = |name: &str| std::env::var(name).ok().filter(|path| path.len() > 1);
    let home = from_env("HOME").or_else(|| from_env("USERPROFILE"));
    [
        (home, "/home"),
        (from_env("CARGO_HOME"), "/cargo"),
        (Some(root.display().to_string()), "/mossholm"),
    ]
    .into_iter()
    .filter_map(|(path, name)| Some((path?, name)))
    .collect()
}

/// The compiler's flags for [`machine_paths`], as cargo takes them when one may hold a space.
fn rustflags(paths: &[(String, &'static str)]) -> String {
    let flags: Vec<String> = paths
        .iter()
        .map(|(path, name)| format!("--remap-path-prefix={path}={name}"))
        .collect();
    flags.join("\u{1f}")
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len().max(1))
        .any(|window| window == text.as_bytes())
}

/// The version of the game, the workspace's.
fn version(metadata: &Json) -> Result<String> {
    metadata
        .get("packages")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .find(|package| package.get("name").and_then(Json::as_str) == Some("game"))
        .and_then(|package| package.get("version"))
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "cargo metadata: no version of `game`".to_owned())
}

fn archive_name(version: &str, commit: &str, private: bool) -> String {
    format!(
        "mossholm-{version}-{commit}-{}-{}{}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        if private { "-private" } else { "" }
    )
}

fn readme(version: &str, commit: &str) -> String {
    format!(
        "Mossholm {version}, commit {commit}\n\n\
         Start `game`. It needs the `content` folder beside it. `game_server` is the dedicated\n\
         server: it writes its settings in `server.ron`, in the folder it is started from.\n\n\
         Your worlds, your settings and the game's log are in your own data folder, never here:\n\
         another version can take the place of this folder.\n\n\
         Mossholm is free software under the GNU General Public License, version 3 only (LICENSE).\n\
         Its sources are those of the commit above. The packs' third-party files: the CREDITS.md\n\
         of each pack in `content`. The code adapted from other projects and the libraries:\n\
         THIRD_PARTY_NOTICES.md and {LICENSES_FILE}.\n"
    )
}

/// The archive's folder, made anew.
fn assemble(
    root: &Path,
    folder: &Path,
    files: &[contents::File],
    executables: &[PathBuf],
    licenses: &str,
) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|e| format!("clearing {}: {e}", folder.display()))?;
    }
    let copy = |from: &Path, to: &Path| -> Result<()> {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        fs::copy(from, to)
            .map(|_| ())
            .map_err(|e| format!("copying {}: {e}", from.display()))
    };
    for file in files {
        copy(&root.join(&file.path), &folder.join(&file.path))?;
    }
    for executable in executables {
        let name = executable.file_name().ok_or("an executable without name")?;
        copy(executable, &folder.join(name))?;
    }
    write(&folder.join(LICENSES_FILE), licenses)
}

fn write(path: &Path, text: &str) -> Result<()> {
    fs::write(path, text).map_err(|e| format!("writing {}: {e}", path.display()))
}

/// Archives `folder` beside it with the system's `tar`: a `.zip` on Windows, whose own `tar` writes
/// them, a `.tar.gz` elsewhere.
fn pack(folder: &Path, name: &str) -> Result<PathBuf> {
    let parent = folder
        .parent()
        .ok_or("the archive's folder has no parent")?;
    let (program, flags, extension) = if cfg!(windows) {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        // By its path: another `tar` first in the PATH may not know the format.
        let tar = Path::new(&system).join("System32").join("tar.exe");
        (tar, "-acf", "zip")
    } else {
        (PathBuf::from("tar"), "-czf", "tar.gz")
    };
    let archive = format!("{name}.{extension}");
    let status = Command::new(&program)
        .args([flags, &archive, name])
        .current_dir(parent)
        .status()
        .map_err(|e| format!("failed to run {}: {e}", program.display()))?;
    if status.success() {
        Ok(parent.join(archive))
    } else {
        Err(format!("{} failed ({status})", program.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_are_read() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
            Options::parse(&args)
        };
        assert_eq!(parse(&[]).unwrap(), Options::default());
        let dry = parse(&["--dry-run"]).unwrap();
        assert!(dry.check && dry.list && !dry.private);
        assert!(parse(&["--publish"]).is_err());
    }

    /// The narrowest folder last: the compiler takes the last prefix that matches, and the
    /// repository is often in the home folder.
    #[test]
    fn the_compiler_writes_no_folder_of_this_machine() {
        let root = Path::new("/somewhere/of mine/game");
        let paths = machine_paths(root);
        assert_eq!(
            paths.last().map(|(path, name)| (path.as_str(), *name)),
            Some(("/somewhere/of mine/game", "/mossholm"))
        );
        let flags = rustflags(&paths);
        assert!(flags.ends_with("--remap-path-prefix=/somewhere/of mine/game=/mossholm"));
        assert_eq!(flags.split('\u{1f}').count(), paths.len());
        assert!(holds(
            b"at /somewhere/of mine/game/src",
            &paths.last().unwrap().0
        ));
        assert!(!holds(b"at /mossholm/src", &paths.last().unwrap().0));
    }

    #[test]
    fn a_private_archive_says_so_in_its_name() {
        assert!(archive_name("0.1.0", "abc", true).ends_with("-private"));
        let shared = archive_name("0.1.0", "abc", false);
        assert!(shared.starts_with("mossholm-0.1.0-abc-") && !shared.contains("private"));
        assert!(readme("0.1.0", "abc").contains("commit abc"));
    }
}
