//! `target/codemap/index.html`: the map as an interactive graph, one self-contained page
//! (`view.html` with the data inlined as JSON) that opens from disk, offline.

use std::fmt::Write as _;

use super::model::CodeMap;

const TEMPLATE: &str = include_str!("view.html");
const PLACEHOLDER: &str = "__CODEMAP_DATA__";

pub fn render(map: &CodeMap) -> String {
    TEMPLATE.replace(PLACEHOLDER, &data(map))
}

/// `{"crates":[{name,summary,deps}],"modules":[{crate,target,path,file,summary,lines}],
/// "edges":[[from,to,count]]}`, safe inside a `<script>` element.
fn data(map: &CodeMap) -> String {
    let mut out = String::from("{\"crates\":[");
    for (i, krate) in map.crates.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":{},\"summary\":{},\"deps\":{}}}",
            string(&krate.name),
            string(&krate.summary),
            strings(&krate.deps)
        );
    }
    out.push_str("],\"modules\":[");
    for (i, module) in map.modules.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"crate\":{},\"target\":{},\"path\":{},\"file\":{},\"summary\":{},\"lines\":{}}}",
            string(&module.krate),
            string(&module.target),
            strings(&module.path),
            string(&module.file),
            string(&module.summary),
            module.lines
        );
    }
    out.push_str("],\"edges\":[");
    for (i, ((from, to), count)) in map.edges.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "[{from},{to},{count}]");
    }
    out.push_str("]}");
    out
}

fn strings(values: &[String]) -> String {
    let items: Vec<String> = values.iter().map(|v| string(v)).collect();
    format!("[{}]", items.join(","))
}

/// A JSON string literal; `<` escaped too, so no `</script>` can close the element early.
fn string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    #[test]
    fn strings_round_trip_through_json_and_cannot_close_the_script() {
        let tricky = "a \"quote\", a \\ and </script> \n\u{1}é";
        let literal = string(tricky);
        assert!(!literal.contains("</"));
        assert_eq!(Json::parse(&literal).unwrap().as_str(), Some(tricky));
    }

    #[test]
    fn the_template_has_its_placeholder_once() {
        assert_eq!(TEMPLATE.matches(PLACEHOLDER).count(), 1);
    }
}
