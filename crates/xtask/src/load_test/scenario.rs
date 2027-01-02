//! What a run's bots play, as `game_bots --describe` says it: `xtask` cannot read `bots.ron`
//! (std only), and only the bots know the values the file leaves out.
//!
//! Its key goes in the run's plan instead of the file's name: a mix edited in place, or a
//! default changed in the code, is another load and must not compare with the earlier runs.

use std::path::Path;
use std::process::Command;

use crate::json::Json;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    /// Changes with anything that changes what the bots do, their number and seed apart (the
    /// plan names those).
    pub key: String,
    /// How many bots of the run play each behaviour.
    pub bots: Vec<(String, u64)>,
    /// The counters the run must raise, each with the least it must rise by.
    pub requires: Vec<(String, u64)>,
    /// Some bots need rights (`grants.rs`): the world must allow cheats.
    pub needs_rights: bool,
    /// The mode the run's world starts in, empty for the one its packs propose.
    pub mode: String,
    /// The packs that world adds to the game, and numbers for the server's settings: the bots checked that they are names.
    pub packs: Vec<String>,
    pub settings: Vec<(String, u64)>,
    /// The first bot's client id, the others following it.
    pub first_id: u64,
}

impl Scenario {
    pub fn parse(text: &str) -> Result<Self> {
        let json = Json::parse(text)?;
        let key = json
            .get("key")
            .and_then(Json::as_str)
            .filter(|key| !key.is_empty())
            .ok_or("no `key`")?;
        let numbers = |member: &str| -> Result<Vec<(String, u64)>> {
            json.get(member)
                .and_then(Json::as_object)
                .ok_or_else(|| format!("no `{member}`"))?
                .iter()
                .map(|(name, number)| {
                    let number = number
                        .as_f64()
                        .ok_or_else(|| format!("{member}: `{name}` is not a number"))?;
                    Ok((name.clone(), number as u64))
                })
                .collect()
        };
        Ok(Self {
            key: key.to_owned(),
            bots: numbers("bots")?,
            requires: numbers("requires")?,
            needs_rights: json
                .get("needs_rights")
                .and_then(Json::as_bool)
                .ok_or("no `needs_rights`")?,
            mode: json
                .get("mode")
                .and_then(Json::as_str)
                .ok_or("no `mode`")?
                .to_owned(),
            packs: (json.get("packs").and_then(Json::as_array))
                .ok_or("no `packs`")?
                .iter()
                .map(|id| Ok(id.as_str().ok_or("packs: not a name")?.to_owned()))
                .collect::<Result<_>>()?,
            settings: numbers("settings")?,
            first_id: json
                .get("first_id")
                .and_then(Json::as_f64)
                .ok_or("no `first_id`")? as u64,
        })
    }

    /// Asks the bots' program, with the run's own arguments: a wrong `bots.ron` stops the run
    /// here, before its server starts.
    pub fn read(game_bots: &Path, folder: &Path, args: &[String]) -> Result<Self> {
        let output = Command::new(game_bots)
            .args(args)
            .arg("--describe")
            .current_dir(folder)
            .output()
            .map_err(|e| format!("{}: {e}", game_bots.display()))?;
        if !output.status.success() {
            return Err(format!(
                "the bots refuse their configuration:\n{}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        Self::parse(&text).map_err(|e| format!("game_bots --describe: {e}: {}", text.trim()))
    }
}

impl std::fmt::Display for Scenario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:", self.key)?;
        for (i, (name, count)) in self.bots.iter().enumerate() {
            let separator = if i == 0 { "" } else { "," };
            write!(f, "{separator} {count} {name}")?;
        }
        Ok(())
    }
}
