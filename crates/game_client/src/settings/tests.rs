//! The client settings: precedence, recovery of a faulty file, unknown fields, version,
//! environment overrides and the deprecated alias, the template, the disk side.

mod fields;
mod files;
mod precedence;
mod repair;

use super::*;

const PATH: &str = "client.ron";

fn env_of(vars: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    let vars = vars.to_vec();
    move |name| {
        vars.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn load(text: &str, env: EnvLookup<'_>) -> LoadedSettings {
    ClientSettings::load(&Sources {
        file: Some((PATH, text)),
        env,
    })
    .unwrap()
}

/// Whether one warning contains every part of `parts`.
fn warned(warnings: &[String], parts: &[&str]) -> bool {
    warnings
        .iter()
        .any(|warning| parts.iter().all(|part| warning.contains(part)))
}

const FAULTY: &str = "(
    version: 1,
    view_distance: 99,
    debug: (
        graph_font_size: \"far\",
        chunk_border_radius: 2,
    ),
    fog: (start_fraction: \"half\"),
)
";

/// A fresh folder under the system temp folder, removed first.
pub(super) fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Every commented default of `template`, uncommented (doc comments stay), and how many.
pub(super) fn uncomment_defaults(template: &str) -> (String, usize) {
    let is_entry = |text: &str| {
        text.ends_with(',')
            && text.split_once(": ").is_some_and(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            })
    };
    let mut count = 0;
    let mut text = String::new();
    for line in template.lines() {
        let entry = line.trim_start();
        let indent = &line[..line.len() - entry.len()];
        match entry.strip_prefix("// ") {
            Some(entry) if indent.len() >= 4 && is_entry(entry) => {
                count += 1;
                text.push_str(&format!("{indent}{entry}\n"));
            }
            _ => text.push_str(&format!("{line}\n")),
        }
    }
    (text, count)
}
