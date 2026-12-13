//! Completion of command names (step D5-10, ADR 0031 "completion, first phase"): Tab
//! completes the first word of the line against the names the server says the player may run
//! (`WorldToClient::CommandNames`). Pure: the console applies the answer to its field.

/// What Tab does to a line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Completion {
    /// Nothing to complete: past the first word, no name starts so, or already whole and
    /// alone.
    None,
    /// The line becomes this (the name completed, a space after it when it is the only one).
    Line(String),
    /// Several names start so: the line becomes their longest common prefix (perhaps
    /// unchanged), and these are shown.
    Choices { line: String, names: Vec<String> },
}

/// Completes `line`'s first word against `names` (sorted or not: the choices come out
/// sorted). A leading `/` is kept; only a line with no space yet is completed.
pub fn complete(line: &str, names: &[String]) -> Completion {
    let (slash, word) = match line.strip_prefix('/') {
        Some(rest) => ("/", rest),
        None => ("", line),
    };
    if word.contains(char::is_whitespace) {
        return Completion::None;
    }
    let mut matches: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| name.starts_with(word))
        .collect();
    matches.sort_unstable();
    matches.dedup();
    match matches.as_slice() {
        [] => Completion::None,
        [only] => Completion::Line(format!("{slash}{only} ")),
        [first, rest @ ..] => {
            let common = rest
                .iter()
                .fold(*first, |prefix, name| common_prefix(prefix, name));
            Completion::Choices {
                line: format!("{slash}{common}"),
                names: matches.iter().map(|name| (*name).to_owned()).collect(),
            }
        }
    }
}

/// The longest common prefix of `a` and `b`, on a character boundary.
fn common_prefix<'a>(a: &'a str, b: &str) -> &'a str {
    let end = a
        .char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or_else(|| a.len().min(b.len()), |((index, _), _)| index);
    a.get(..end).unwrap_or_default()
}

#[cfg(test)]
mod tests;
