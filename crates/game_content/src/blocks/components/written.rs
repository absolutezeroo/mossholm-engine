//! A block's components as its file writes them, in one form: what the content report keeps and
//! compares ([`written`]). A comment, a line break or a last comma changes nothing; any argument of
//! any component does, those only the server reads included.

use std::collections::BTreeMap;
use std::iter::Peekable;
use std::str::Chars;

use super::Placed;
use crate::blocks::BlockEntry;

/// The components of `block`, by name (`timed`), those of a permutation by name and condition
/// (`light when lit=true`); several under one name are joined by `; `, in file order.
pub(in crate::blocks) fn written(block: &BlockEntry) -> BTreeMap<String, String> {
    let mut all: BTreeMap<String, String> = BTreeMap::new();
    let mut add = |when: &str, placed: &Placed| {
        let key = format!("{}{when}", placed.component.name());
        let text = all.entry(key).or_default();
        if !text.is_empty() {
            text.push_str("; ");
        }
        text.push_str(&placed.text);
    };
    for placed in &block.components {
        add("", placed);
    }
    for permutation in &block.permutations {
        let when: Vec<String> = permutation
            .when
            .iter()
            .map(|(property, values)| format!("{property}={}", values.join("|")))
            .collect();
        for placed in &permutation.components {
            add(&format!(" when {}", when.join(",")), placed);
        }
    }
    all
}

/// The RON `text` without comments, line breaks nor last commas, one space after `,` and `:`.
/// `text` has been read by `ron`: its strings and comments end.
pub(super) fn canonical(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => while chars.next().is_some_and(|c| c != '\n') {},
            '/' if chars.peek() == Some(&'*') => skip_comment(&mut chars),
            '"' => copy_string(&mut chars, &mut out),
            '\'' => {
                out.push('\'');
                copy_escaped(&mut chars, '\'', &mut out);
            }
            ',' => out.push_str(", "),
            ':' => out.push_str(": "),
            ')' | ']' | '}' => {
                if out.ends_with(", ") {
                    out.truncate(out.len() - 2);
                }
                out.push(c);
            }
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

/// The rest of a `/* */` comment, those nested in it included; its first `/` is taken.
fn skip_comment(chars: &mut Peekable<Chars<'_>>) {
    chars.next();
    let mut depth = 1_usize;
    while depth > 0 {
        match chars.next() {
            Some('/') if chars.next_if_eq(&'*').is_some() => depth += 1,
            Some('*') if chars.next_if_eq(&'/').is_some() => depth -= 1,
            Some(_) => {}
            None => return,
        }
    }
}

/// The rest of a string, as written; its first quote is taken. A raw one (`r"..."`, `r#"..."#`)
/// ends at a quote followed by as many `#` as `out` ends with.
fn copy_string(chars: &mut Peekable<Chars<'_>>, out: &mut String) {
    let hashes = out.chars().rev().take_while(|&c| c == '#').count();
    let raw = hashes > 0 || out.ends_with('r');
    out.push('"');
    if !raw {
        return copy_escaped(chars, '"', out);
    }
    let end = format!("\"{}", "#".repeat(hashes));
    // Past the opening quote: it is no end, whatever `#` the text starts with.
    let start = out.len();
    for c in chars.by_ref() {
        out.push(c);
        if out.get(start..).is_some_and(|text| text.ends_with(&end)) {
            return;
        }
    }
}

/// Copies up to the `end` that no `\` escapes, itself included.
fn copy_escaped(chars: &mut Peekable<Chars<'_>>, end: char, out: &mut String) {
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\\' {
            out.extend(chars.next());
        } else if c == end {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_said_counts() {
        let spread = "timed(\n    // Twenty minutes in all.\n    property: \"age\",\n    \
                      stages: [ min(4) , min(4), ], /* a /* b */ c */\n)";
        let one_line = r#"timed(property:"age",stages:[min(4),min(4)])"#;
        assert_eq!(
            canonical(spread),
            r#"timed(property: "age", stages: [min(4), min(4)])"#
        );
        assert_eq!(canonical(spread), canonical(one_line));
        assert_ne!(canonical(spread), canonical(&one_line.replace('4', "5")));
        assert_eq!(canonical("half"), "half");
    }

    #[test]
    fn a_string_is_kept_as_it_is_written() {
        for text in [
            r#"script(id: "ns:a, b // c")"#,
            r#"script(id: "say \"hi\", /* no")"#,
            r##"script(id: r#"a "quoted" , word"#, params: {"a": 'b'})"##,
            r##"script(id: r#"#a,b"#, params: {"a": r#""#})"##,
            r#"script(id: r"a\", params: {"q": '"', "s": '\''})"#,
        ] {
            assert_eq!(canonical(text), text);
        }
    }
}
