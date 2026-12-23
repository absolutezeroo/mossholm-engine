//! The rights some bots need (`needs` of a behaviour in `bots.ron`), given on the server's
//! operator console: to those bots alone, by their player's number, which only the server knows
//! before they play. Each bot asks its own number (`/whoami`) and the bots' rows hold what is
//! wanted (`wants` of an interval row). A run that needs no right keeps the console closed.

use std::collections::BTreeSet;
use std::io::Write;

use crate::json::Json;

type Result<T> = std::result::Result<T, String>;

/// A capability for one player.
type Grant = (u64, String);

pub struct Grants<W> {
    console: W,
    given: BTreeSet<Grant>,
}

impl<W: Write> Grants<W> {
    pub fn new(console: W) -> Self {
        Self {
            console,
            given: BTreeSet::new(),
        }
    }

    /// Gives what `bots_rows` asks for and was not given yet.
    pub fn hand_out(&mut self, bots_rows: &str) -> Result<()> {
        for grant in wanted(bots_rows)? {
            if self.given.contains(&grant) {
                continue;
            }
            let (player, capability) = &grant;
            writeln!(self.console, "grant {player} {capability}")
                .and_then(|()| self.console.flush())
                .map_err(|e| format!("the server's console: {e}"))?;
            println!("player {player} may now use {capability}");
            self.given.insert(grant);
        }
        Ok(())
    }
}

/// What the last whole row of `bots_rows` that wants something asks for.
fn wanted(bots_rows: &str) -> Result<Vec<Grant>> {
    let Some((rows, _)) = bots_rows.rsplit_once('\n') else {
        return Ok(Vec::new());
    };
    let Some(row) = rows.lines().rev().find(|row| row.contains("\"wants\"")) else {
        return Ok(Vec::new());
    };
    let row = Json::parse(row).map_err(|e| format!("bots stats: {e}"))?;
    let wants = row.get("wants").and_then(Json::as_object).unwrap_or(&[]);
    let mut grants = Vec::new();
    for (player, capabilities) in wants {
        let player = player
            .parse()
            .map_err(|e| format!("bots stats: player {player}: {e}"))?;
        for capability in capabilities.as_array().unwrap_or(&[]) {
            let capability = capability.as_str().ok_or("bots stats: a wanted right")?;
            grants.push((player, capability.to_owned()));
        }
    }
    Ok(grants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_right_is_given_once_to_the_player_that_wants_it() {
        let mut grants = Grants::new(Vec::new());
        let first = "{\"kind\":\"header\"}\n\
                     {\"kind\":\"interval\",\"wants\":{\"7\":[\"ns.a\",\"ns.b\"]}}\n";
        let next = format!(
            "{first}{{\"kind\":\"interval\",\"wants\":{{\"7\":[\"ns.a\",\"ns.b\"],\"12\":[\"ns.a\"]}}}}\n"
        );
        // The row being written is not read yet.
        for rows in [
            "",
            "{\"kind\":\"int",
            first,
            first,
            &next,
            &format!("{next}{{\"wa"),
        ] {
            grants.hand_out(rows).unwrap();
        }
        assert_eq!(
            String::from_utf8(grants.console).unwrap(),
            "grant 7 ns.a\ngrant 7 ns.b\ngrant 12 ns.a\n"
        );
    }
}
