//! What a pack shows over the game of the player's gauges (ADR 0086): `assets/ui/hud/<name>.ron`,
//! elements as a screen's ([`Element`]) that read gauges by name. The files of every pack are shown
//! together; one may take the place of another pack's ([`HudLook::replaces`]).

use std::collections::BTreeSet;

use serde::Deserialize;

use super::component::Origins;
use super::load::{LookCheck, error_at, parse};
use super::place::DisplayPlace;
use super::provenance;
use super::{Element, Errors, MAX_SCREEN_FILE_BYTES, MenuSpec, ScreenDef, ScreenLook, SlotLook};
use crate::gauges::{GaugeBounds, MAX_GAUGE_VALUE};
use crate::modes::ModeRule;
use crate::{LoadError, file_stem, pack::PackManifest};

/// The most files one pack may show.
pub const MAX_HUDS: usize = 32;

/// Contents of `assets/ui/hud/<name>.ron`. Only `Panel`, `Text`, `Image` and `Progress` go in it.
/// Where they name a value, it is a gauge: `name` of this pack, or `pack:name`. One that the world has
/// not is left out, with what is inside it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudLook {
    /// The displays of other packs this one takes the place of, written `pack:name`.
    #[serde(default)]
    pub replaces: Vec<String>,
    /// Where it would like to be: the game gives it a place there, clear of the others, and the player may
    /// move it. Without it, it is over the whole window and its elements say where they are.
    #[serde(default)]
    pub place: Option<DisplayPlace>,
    /// With a `place`: the same said in less, shown instead when there is no room for all.
    #[serde(default)]
    pub short: Option<Element>,
    /// The outermost element, a `Panel`: with a `place`, no larger than what it holds or than its `layout`
    /// says; without one, over the whole window unless its `layout` says otherwise. In
    /// it, `visible_if` takes the name of a rule of the player's mode that holds or not (`harmed`, ADR 0099) or a comparison of a
    /// gauge: `life < 30%`, `breath < max`, `life > min`, `life <= 6`.
    pub root: Element,
}

/// A display that was checked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hud {
    pub replaces: Vec<String>,
    pub look: ScreenLook,
}

/// What a look says it is of: a display is checked as a menu that has nothing of its own.
pub(super) const HUD: MenuSpec = MenuSpec {
    name: "hud",
    actions: &[],
    required: &[],
    answers: &[],
    values: &[],
    widgets: &[],
    anywhere: &[],
    lists: &[],
    scrolls: false,
    conditions: &[],
    cases: &[],
    slots: &[],
    built_in: "",
};

/// The name of the display in the file `file_name`; `None` when it is not a name one may have.
#[must_use]
pub fn hud_name(file_name: &str) -> Option<&str> {
    file_stem(file_name, "ron")
}

/// Checks the display `src` of the pack `manifest`, whose screen textures and those of every other
/// pack are `textures` ([`super::menu_texture_ids`]).
pub fn check_hud(
    file: &str,
    src: &str,
    manifest: &PackManifest,
    textures: &BTreeSet<String>,
) -> Result<Hud, LoadError> {
    if src.len() > MAX_SCREEN_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_SCREEN_FILE_BYTES}", src.len());
        return Err(LoadError::Invalid(vec![error_at(file, message)]));
    }
    let HudLook {
        replaces,
        place,
        short,
        root,
    } = parse(file, src).map_err(|error| LoadError::Invalid(vec![error]))?;
    let mut look = ScreenLook {
        root,
        backdrop: None,
        slot: SlotLook::default(),
        least_room: None,
        appears: None,
        place,
        short,
    };
    let mut errors = Errors::new();
    for replaced in &replaces {
        if !replaced.contains(':') {
            let message = format!("replaces `{replaced}`: expected `pack:name`");
            errors.push(error_at(file, message));
        }
    }
    LookCheck::run(
        file,
        manifest,
        (textures, &BTreeSet::new()),
        (&ScreenDef::default(), Some(&HUD)),
        (&look, &Origins::default()),
        &mut errors,
    );
    if errors.is_empty() {
        provenance::mark(&mut look, file, &Origins::default(), Vec::new());
        Ok(Hud { replaces, look })
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The full name of the gauge a display of `pack` calls `name`.
#[must_use]
pub fn gauge_name(pack: &str, name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("{pack}:{name}")
    }
}

/// What a text of a display says of a gauge: the gauge, and whether it is the highest value the gauge may
/// have now (`life max`) in place of the one it has (`life`).
#[must_use]
pub fn said_of_gauge(value: &str) -> (&str, bool) {
    match value.strip_suffix(" max") {
        Some(gauge) => (gauge, true),
        None => (value, false),
    }
}

/// When an element of a display is shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum HudCondition {
    /// This rule of the player's mode holds.
    Mode(ModeRule),
    /// The gauge of this full name compares so with its mark.
    Gauge(String, Compare, Mark),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Compare {
    Under,
    AtMost,
    Over,
    AtLeast,
}

impl Compare {
    #[must_use]
    pub fn holds(self, value: i32, mark: i32) -> bool {
        match self {
            Self::Under => value < mark,
            Self::AtMost => value <= mark,
            Self::Over => value > mark,
            Self::AtLeast => value >= mark,
        }
    }
}

/// What a gauge is compared with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Min,
    Max,
    /// So far from `min` to `max`, in percent.
    Percent(u8),
    /// A value, in thousandths.
    Value(i32),
}

impl Mark {
    /// Where it is on a gauge of these bounds, in thousandths.
    #[must_use]
    pub fn on(self, bounds: GaugeBounds) -> i32 {
        match self {
            Self::Min => bounds.min,
            Self::Max => bounds.max,
            Self::Percent(percent) => {
                let room = i64::from(bounds.max) - i64::from(bounds.min);
                let at = i64::from(bounds.min) + room * i64::from(percent) / 100;
                // Between the bounds, which are `i32`s.
                i32::try_from(at).unwrap_or(bounds.max)
            }
            Self::Value(value) => value,
        }
    }
}

impl HudCondition {
    /// The condition `text` of a display of `pack`; `None` when it is not one.
    #[must_use]
    pub fn parse(pack: &str, text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let first = words.next()?;
        let Some(compare) = words.next() else {
            return ModeRule::named(first).map(Self::Mode);
        };
        let compare = match compare {
            "<" => Compare::Under,
            "<=" => Compare::AtMost,
            ">" => Compare::Over,
            ">=" => Compare::AtLeast,
            _ => return None,
        };
        let mark = match words.next()? {
            "min" => Mark::Min,
            "max" => Mark::Max,
            mark => match mark.strip_suffix('%') {
                Some(percent) => {
                    Mark::Percent(percent.parse().ok().filter(|percent| *percent <= 100)?)
                }
                None => {
                    let value = mark.parse::<i32>().ok()?.checked_mul(1000)?;
                    Mark::Value(Some(value).filter(|value| value.abs() <= MAX_GAUGE_VALUE)?)
                }
            },
        };
        if words.next().is_some() {
            return None;
        }
        Some(Self::Gauge(gauge_name(pack, first), compare, mark))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;

    fn check(root: &str) -> Result<Hud, String> {
        let manifest = parse_manifest(
            r#"(id: "a", version: "0.1.0", api_version: 1, depends: [(id: "b", version: "^0.1")])"#,
        )
        .expect("test manifest");
        let textures = BTreeSet::from(["a:bar".to_owned(), "b:bar".to_owned()]);
        check_hud("a/assets/ui/hud/x.ron", root, &manifest, &textures)
            .map_err(|error| error.to_string())
    }

    fn in_root(child: &str) -> String {
        format!("(root: (kind: Panel, children: [{child}]))")
    }

    #[test]
    fn a_display_reads_the_gauges_of_its_pack_and_of_those_it_needs() {
        for child in [
            r#"(kind: Text(value: "life"))"#,
            r#"(kind: Text(value: "life max"))"#,
            r#"(kind: Text(value: "b:heat"), visible_if: "b:heat > 50%")"#,
            r#"(kind: Progress(value: "life"), layout: (width: Px(90), height: Px(6)))"#,
            r#"(kind: Image(texture: "bar", fill: (value: "life", toward: Right)), layout: (width: Px(90), height: Px(9)), visible_if: "harmed")"#,
        ] {
            check(&in_root(child)).unwrap_or_else(|error| panic!("{child}: {error}"));
        }
        let hud = check(r#"(replaces: ["b:life"], root: (kind: Panel))"#).expect("replaces");
        assert_eq!(hud.replaces, ["b:life"]);
    }

    #[test]
    fn what_is_not_a_displays_is_refused() {
        for (child, expected) in [
            (r#"(kind: Text(value: "c:life"))"#, "c:life"),
            (r#"(kind: Text(value: "Life"))"#, "Life"),
            (r#"(kind: Text(value: "life min"))"#, "life min"),
            (r#"(kind: Progress(value: "life max"))"#, "life max"),
            (r#"(kind: Progress())"#, "value"),
            (r#"(kind: Button(on_click: []))"#, "only"),
            (r#"(kind: Slot(group: "bar", index: 0))"#, "only"),
            (r#"(kind: Panel, visible_if: "life")"#, "condition"),
            (r#"(kind: Panel, visible_if: "life < 101%")"#, "condition"),
            (
                r#"(kind: Panel, visible_if: "life < max max")"#,
                "condition",
            ),
            (r#"(kind: Panel, visible_if: "c:life < max")"#, "condition"),
            (
                r#"(kind: Panel, visible_if: "life < 9999999999")"#,
                "condition",
            ),
        ] {
            let error = check(&in_root(child)).expect_err(child);
            assert!(error.contains(expected), "{child}: {error}");
        }
        assert!(check(r#"(replaces: ["life"], root: (kind: Panel))"#).is_err());
        assert!(check(r#"(root: (kind: Text(value: "life")))"#).is_err());
        assert!(check(r#"(root: (kind: Panel), roots: 1)"#).is_err());
    }

    #[test]
    fn a_mark_is_found_on_any_bounds() {
        let bounds = GaugeBounds {
            min: -10_000,
            max: 30_000,
        };
        for (mark, expected) in [
            (Mark::Min, -10_000),
            (Mark::Max, 30_000),
            (Mark::Percent(0), -10_000),
            (Mark::Percent(25), 0),
            (Mark::Percent(100), 30_000),
            (Mark::Value(6_000), 6_000),
        ] {
            assert_eq!(mark.on(bounds), expected, "{mark:?}");
        }
        let widest = GaugeBounds {
            min: -MAX_GAUGE_VALUE,
            max: MAX_GAUGE_VALUE,
        };
        assert_eq!(Mark::Percent(50).on(widest), 0);
    }
}
