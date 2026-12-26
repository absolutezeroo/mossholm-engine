//! `cargo xtask mossmeta <file.png.mcmeta>...`: rewrites the animation metadata of an existing
//! texture pack (Minecraft's `.mcmeta`, JSON, times in ticks of 50 ms) as our `.mossmeta` (RON,
//! times in milliseconds: `game_content::texture_meta::TextureMeta`). The game reads only the latter.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::json::Json;

pub const USAGE: &str = "mossmeta <file.png.mcmeta>... [--out DIR]\n  \
    writes <file>.mossmeta (beside the source, or in DIR) from a Minecraft animation file;\n  \
    an existing file is never replaced; copy the PNG strip beside it yourself";

/// Milliseconds in one of the source's ticks.
const TICK_MS: f64 = 50.0;

pub fn run(args: &[String]) -> Result<()> {
    let mut sources = Vec::new();
    let mut out = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--out" {
            let dir = args.next().ok_or("--out needs a folder")?;
            out = Some(PathBuf::from(dir));
        } else {
            sources.push(PathBuf::from(arg));
        }
    }
    if sources.is_empty() {
        return Err(format!("nothing to convert\n{USAGE}"));
    }
    for source in &sources {
        let target = target_of(source, out.as_deref())?;
        let text = std::fs::read_to_string(source)
            .map_err(|e| format!("reading {}: {e}", source.display()))?;
        let converted = convert(&text).map_err(|e| format!("{}: {e}", source.display()))?;
        if target.exists() {
            return Err(format!("{} exists already", target.display()));
        }
        std::fs::write(&target, converted)
            .map_err(|e| format!("writing {}: {e}", target.display()))?;
        println!("{} -> {}", source.display(), target.display());
    }
    Ok(())
}

fn target_of(source: &Path, out: Option<&Path>) -> Result<PathBuf> {
    let stem = source
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".png.mcmeta"))
        .ok_or_else(|| format!("{}: not a `.png.mcmeta` file", source.display()))?;
    let name = format!("{stem}.mossmeta");
    Ok(match out {
        Some(dir) => dir.join(name),
        None => source.with_file_name(name),
    })
}

/// The `.mossmeta` text of a `.mcmeta` one. What has no equivalent is an error, never dropped.
fn convert(text: &str) -> Result<String> {
    let json = Json::parse(text)?;
    let animation = json
        .get("animation")
        .and_then(Json::as_object)
        .ok_or("no `animation` in it")?;
    let (mut frame_ms, mut interpolate, mut order) = (TICK_MS, false, None);
    for (key, value) in animation {
        match key.as_str() {
            "frametime" => frame_ms = ms(value)?,
            "interpolate" => interpolate = value.as_bool().ok_or("`interpolate`: not a boolean")?,
            "frames" => order = Some(frames(value)?),
            other => return Err(format!("`{other}` has no equivalent")),
        }
    }
    let mut out = format!("(\n    animation: (\n        frame_ms: {frame_ms},\n");
    if let Some(order) = order {
        let _ = writeln!(out, "        order: {order},");
    }
    if interpolate {
        out.push_str("        interpolate: true,\n");
    }
    out.push_str("    ),\n)\n");
    Ok(out)
}

fn ms(ticks: &Json) -> Result<f64> {
    ticks
        .as_f64()
        .filter(|ticks| *ticks >= 1.0 && ticks.fract() == 0.0)
        .map(|ticks| ticks * TICK_MS)
        .ok_or_else(|| "a time is not a whole number of ticks".to_owned())
}

/// `list([..])`, or `steps([..])` when a frame has its own time.
fn frames(value: &Json) -> Result<String> {
    let items = value.as_array().ok_or("`frames`: not a list")?;
    let index = |json: &Json| {
        json.as_f64()
            .filter(|index| *index >= 0.0 && index.fract() == 0.0)
            .ok_or_else(|| "a frame is not a whole number".to_owned())
    };
    let steps = items
        .iter()
        .map(|item| match item.as_object() {
            Some(_) => {
                let frame = index(item.get("index").ok_or("a frame without `index`")?)?;
                Ok((frame, item.get("time").map(ms).transpose()?))
            }
            None => Ok((index(item)?, None)),
        })
        .collect::<Result<Vec<_>>>()?;
    let timed = steps.iter().any(|(_, time)| time.is_some());
    let shown: Vec<String> = steps
        .iter()
        .map(|(frame, time)| match time {
            Some(ms) => format!("(frame: {frame}, ms: {ms})"),
            None if timed => format!("(frame: {frame})"),
            None => frame.to_string(),
        })
        .collect();
    let kind = if timed { "steps" } else { "list" };
    Ok(format!("{kind}([{}])", shown.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_animation_is_rewritten_in_milliseconds() {
        assert_eq!(
            convert(r#"{"animation": {"frametime": 2}}"#).unwrap(),
            "(\n    animation: (\n        frame_ms: 100,\n    ),\n)\n"
        );
        assert_eq!(
            convert(r#"{"animation": {"interpolate": true, "frames": [0, 1, 0]}}"#).unwrap(),
            "(\n    animation: (\n        frame_ms: 50,\n        order: list([0, 1, 0]),\n        \
             interpolate: true,\n    ),\n)\n"
        );
        let timed = convert(r#"{"animation": {"frames": [{"index": 0, "time": 30}, 1]}}"#).unwrap();
        assert!(
            timed.contains("order: steps([(frame: 0, ms: 1500), (frame: 1)]),"),
            "{timed}"
        );
    }

    #[test]
    fn what_has_no_equivalent_is_refused() {
        for text in [
            r#"{"texture": {"blur": true}}"#,
            r#"{"animation": {"width": 16}}"#,
            r#"{"animation": {"frametime": 0}}"#,
            r#"{"animation": {"frames": [-1]}}"#,
        ] {
            assert!(convert(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_file_keeps_its_name() {
        assert_eq!(
            target_of(Path::new("a/belt.png.mcmeta"), Some(Path::new("b"))).unwrap(),
            Path::new("b").join("belt.mossmeta")
        );
        assert!(target_of(Path::new("a/belt.png"), None).is_err());
    }
}
