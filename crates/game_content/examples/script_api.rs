//! `cargo xtask script-api [--check]`: writes (or checks) the files of the script API
//! (`game_content::script_api`).

use std::path::Path;
use std::process::ExitCode;

#[expect(
    clippy::print_stderr,
    clippy::print_stdout,
    reason = "a command line tool"
)]
fn main() -> ExitCode {
    let check = std::env::args().any(|arg| arg == "--check");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut stale = false;
    for (path, contents) in game_content::script_api::files() {
        let target = root.join(path);
        if std::fs::read_to_string(&target).is_ok_and(|old| old == contents) {
            continue;
        }
        if check {
            eprintln!("{path} is out of date: run `cargo xtask script-api` and commit it");
            stale = true;
            continue;
        }
        let parent = target.parent().map(std::fs::create_dir_all);
        if let Err(error) = parent
            .unwrap_or(Ok(()))
            .and_then(|()| std::fs::write(&target, contents))
        {
            eprintln!("{path}: {error}");
            return ExitCode::FAILURE;
        }
        println!("wrote {path}");
    }
    if stale {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
