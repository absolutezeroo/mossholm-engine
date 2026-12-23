//! What a scenario must have exercised (`requires` in `bots.ron`): counters, each with the
//! least it must rise by while every bot plays. A run that misses one fails: its tick times
//! are good because the thing to measure never happened.
//!
//! `server.<field>` is a number of the server's interval rows. Any other name is a bots' count,
//! `<behaviour>.<action>.<count>`; the bots have already refused the ones that do not exist.

use super::analysis::plateau_rows;
use crate::json::Json;

type Result<T> = std::result::Result<T, String>;

const SERVER: &str = "server.";

/// Refuses a server counter that `rows`, the server's first interval row, does not have:
/// before the bots start, and not as a "rose by 0" after the run.
pub fn check_names(requires: &[(String, u64)], server_rows: &str) -> Result<()> {
    let rows = plateau_rows(server_rows, "clients", 0, 0)?;
    let first = rows.first().ok_or("the server wrote no interval row")?;
    for (name, _) in requires {
        if let Some(field) = name.strip_prefix(SERVER)
            && first.get(field).and_then(Json::as_f64).is_none()
        {
            return Err(format!(
                "requires: the server's metrics have no number `{field}`"
            ));
        }
    }
    Ok(())
}

/// The requirements the run missed, over the rows with all of `bots` playing, the first
/// `warmup_rows` left out: what happened during the warm-up was not measured.
pub fn missed(
    requires: &[(String, u64)],
    server_rows: &str,
    bots_rows: &str,
    bots: u64,
    warmup_rows: usize,
) -> Result<Vec<String>> {
    let server = plateau_rows(server_rows, "clients", bots, warmup_rows)?;
    let played = plateau_rows(bots_rows, "in_game", bots, warmup_rows)?;
    let mut missed = Vec::new();
    for (name, least) in requires {
        let values: Vec<f64> = match name.strip_prefix(SERVER) {
            Some(field) => server.iter().map(|row| value(row, &[field])).collect(),
            None => {
                let mut path: Vec<&str> = name.split('.').collect();
                path.insert(0, "behaviours");
                path.insert(2.min(path.len()), "intents");
                played.iter().map(|row| value(row, &path)).collect()
            }
        };
        if values.windows(2).any(|pair| pair[1] < pair[0]) {
            missed.push(format!(
                "`{name}` goes up and down: only a counter can be required"
            ));
            continue;
        }
        let rise = match (values.first(), values.last()) {
            (Some(first), Some(last)) => last - first,
            _ => 0.0,
        };
        if rise < *least as f64 {
            missed.push(format!(
                "not exercised: `{name}` rose by {rise} while every bot played, {least} required"
            ));
        }
    }
    Ok(missed)
}

/// 0 when absent: a bots' count is not written before the first action of its kind.
fn value(row: &Json, path: &[&str]) -> f64 {
    row.path(path).and_then(Json::as_f64).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row a second: `(playing, value)`.
    fn server(rows: &[(u64, u64)]) -> String {
        let mut text = String::from("{\"kind\":\"header\"}\n");
        for (clients, steps) in rows {
            text.push_str(&format!(
                "{{\"kind\":\"interval\",\"clients\":{clients},\"fluid_steps\":{steps}}}\n"
            ));
        }
        text
    }

    fn builders(rows: &[(u64, Option<u64>)]) -> String {
        let mut text = String::new();
        for (in_game, accepted) in rows {
            let intents = accepted.map_or(String::new(), |accepted| {
                format!("\"edit_request\":{{\"sent\":900,\"accepted\":{accepted}}}")
            });
            text.push_str(&format!(
                "{{\"kind\":\"interval\",\"in_game\":{in_game},\
                 \"behaviours\":{{\"builder\":{{\"intents\":{{{intents}}}}}}}}}\n"
            ));
        }
        text
    }

    fn requires(name: &str, least: u64) -> Vec<(String, u64)> {
        vec![(name.to_owned(), least)]
    }

    #[test]
    fn a_counter_must_rise_while_every_bot_plays() {
        let steps = requires("server.fluid_steps", 100);
        let missed = |rows: &[(u64, u64)]| missed(&steps, &server(rows), "", 10, 1).unwrap();
        assert!(missed(&[(10, 0), (10, 50), (10, 100), (10, 150)]).is_empty());
        // Never flowed; flowed before every bot played; during the warm-up; not enough.
        for rows in [
            [(10, 0), (10, 0), (10, 0), (10, 0)],
            [(4, 0), (10, 900), (10, 900), (10, 900)],
            [(10, 0), (10, 900), (10, 900), (10, 900)],
            [(10, 0), (10, 10), (10, 50), (10, 109)],
        ] {
            let missed = missed(&rows);
            assert_eq!(missed.len(), 1, "{rows:?}: {missed:?}");
            assert!(missed[0].contains("server.fluid_steps"), "{missed:?}");
        }
        // No row at all with every bot.
        assert_eq!(missed(&[(9, 0), (9, 900)]).len(), 1);
    }

    #[test]
    fn a_level_cannot_be_required() {
        let steps = requires("server.fluid_steps", 1);
        let rows = server(&[(10, 5), (10, 2), (10, 9)]);
        let missed = missed(&steps, &rows, "", 10, 0).unwrap();
        assert!(missed[0].contains("goes up and down"), "{missed:?}");
    }

    #[test]
    fn a_behaviours_count_is_read_in_the_bots_rows() {
        let edits = requires("builder.edit_request.accepted", 20);
        let missed = |rows: &[(u64, Option<u64>)]| {
            missed(&edits, &server(&[(10, 0)]), &builders(rows), 10, 0).unwrap()
        };
        assert!(missed(&[(10, None), (10, Some(5)), (10, Some(20))]).is_empty());
        assert_eq!(missed(&[(10, Some(5)), (10, Some(20))]).len(), 1);
        assert_eq!(missed(&[(10, None), (10, None)]).len(), 1);
    }

    #[test]
    fn a_counter_the_server_does_not_write_stops_the_run_at_its_start() {
        let first = server(&[(0, 0)]);
        assert!(check_names(&requires("server.fluid_steps", 1), &first).is_ok());
        assert!(check_names(&requires("builder.edit_request.accepted", 1), &first).is_ok());
        let error = check_names(&requires("server.fluid_step", 1), &first).unwrap_err();
        assert!(error.contains("fluid_step`"), "{error}");
        assert!(check_names(&[], "").is_err(), "no row to look at");
    }
}
