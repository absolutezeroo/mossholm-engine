//! `cargo xtask mod-new <id> [--content DIR]`: a new mod (ADR 0050, ADR 0072) as a folder of the
//! content folder, a block that a script answers for, and a test of it. Never writes over a
//! folder that is there.

use std::path::{Path, PathBuf};

use crate::Result;
use crate::content_report::absolute;

pub const USAGE: &str = "mod-new <id> [--content DIR]\n  a new mod in the content folder (default content/): pack.ron, a block, its script and a test.\n  <id>: 1 to 32 of a-z, 0-9 and _, beginning with a letter";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let (id, content) = options(args, &cwd)?;
    let dir = write(&content, &id)?;
    println!(
        "{}\nNext: `cargo xtask mod-test {id}`, then add \"{id}\" to `packs` in server.ron.",
        dir.display()
    );
    Ok(())
}

/// The mod's id and the content folder.
fn options(args: &[String], cwd: &Path) -> Result<(String, PathBuf)> {
    let mut id = None;
    let mut content = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--content" => {
                let value = args
                    .next()
                    .ok_or(format!("mod-new: --content needs a folder\n{USAGE}"))?;
                content = Some(PathBuf::from(absolute(value, cwd)));
            }
            flag if flag.starts_with("--") => {
                return Err(format!("mod-new: unknown option `{flag}`\n{USAGE}"));
            }
            value if id.is_none() => id = Some(value.to_owned()),
            other => return Err(format!("mod-new: one mod only, not `{other}`\n{USAGE}")),
        }
    }
    let id = id.ok_or(format!("mod-new: which mod?\n{USAGE}"))?;
    // A pack's id, and a command's name too: the template adds `/<id>`.
    let fits = id.len() <= 32
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !fits {
        return Err(format!("mod-new: `{id}` is not an id\n{USAGE}"));
    }
    let content = content.unwrap_or_else(|| PathBuf::from(absolute("content", cwd)));
    Ok((id, content))
}

/// Writes the mod `id` in `content`, and says where.
fn write(content: &Path, id: &str) -> Result<PathBuf> {
    if !content.is_dir() {
        return Err(format!("mod-new: no content folder {}", content.display()));
    }
    let dir = content.join(id);
    std::fs::create_dir(&dir).map_err(|e| format!("mod-new: {}: {e}", dir.display()))?;
    for (name, text) in FILES {
        let path = dir.join(name);
        let failed = |e| format!("mod-new: {}: {e}", path.display());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&path, text.replace("{id}", id)).map_err(failed)?;
    }
    Ok(dir)
}

const FILES: [(&str, &str); 4] = [
    (
        "pack.ron",
        r#"// A mod (ADR 0072): loaded beside the world's game when `packs` of server.ron names it.
(
    id: "{id}",
    version: "0.1.0",
    api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")],
)
"#,
    ),
    (
        "blocks/counter.ron",
        r#"// A block that counts the right clicks on it. `use` answers to a press and changes nothing;
// `script` says who reads these params.
(
    color: (200, 150, 60),
    components: [
        interact(action: use),
        script(id: "{id}:main", params: { "greeting": "Hello" }),
    ],
)
"#,
    ),
    (
        "scripts/main.luau",
        r#"-- The script `{id}:main`. What it may use is described in docs/script-api/.
blocks.on_used(function(event)
    local params = blocks.params(event.block)
    if not params then
        return
    end
    local uses = (storage.get("uses") or 0) + 1
    storage.set("uses", uses)
    players.tell(event.player, params.greeting .. " (" .. uses .. ")")
end)

commands.add("{id}")
commands.on_typed(function(event)
    local uses = storage.get("uses") or 0
    players.tell(event.player, "used " .. uses .. " times")
end)
"#,
    ),
    (
        "tests/counter.ron",
        r#"// `cargo xtask mod-test {id}`: what happens, and what the scripts then ask.
[
    Joined(1),
    Used(player: 1, at: (0, 0, 0), block: "{id}:counter"),
    Asks(["players.tell"]),
    Typed(player: 1, name: "{id}"),
    Asks(["players.tell"]),
]
"#,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    #[test]
    fn an_id_is_checked_before_anything_is_written() {
        let cwd = std::env::temp_dir();
        for bad in [
            &[][..],
            &["a", "b"],
            &["../x"],
            &["Ab"],
            &["1a"],
            &["a b"],
            &["a", "--content"],
            &["a", "--out"],
        ] {
            assert!(options(&strings(bad), &cwd).is_err(), "{bad:?}");
        }
        let (id, content) = options(&strings(&["shop_2"]), &cwd).unwrap();
        assert_eq!((id.as_str(), content), ("shop_2", cwd.join("content")));
    }

    #[test]
    fn a_mod_is_written_once_with_its_id_in_it() {
        let content = std::env::temp_dir().join(format!("mod-new-{}", std::process::id()));
        std::fs::create_dir_all(&content).unwrap();
        let dir = write(&content, "shop").unwrap();
        let block = std::fs::read_to_string(dir.join("blocks/counter.ron")).unwrap();
        assert!(block.contains(r#"script(id: "shop:main""#));
        assert!(write(&content, "shop").is_err(), "never written over");
        std::fs::remove_dir_all(&content).unwrap();
    }
}
