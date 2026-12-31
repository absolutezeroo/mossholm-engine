//! What a pack shows over the game of the player's gauges (ADR 0086) and of what its scripts tell the player:
//! `assets/ui/hud/<name>.ron`, elements as a screen's ([`Element`]) that read gauges by name, or the values of
//! a definition ([`HudLook::shows`]). The files of every pack are shown together; one may take the place of
//! another pack's ([`HudLook::replaces`]).

use std::collections::BTreeSet;

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use super::component::Origins;
use super::load::{LookCheck, error_at, parse};
use super::place::DisplayPlace;
use super::provenance;
use super::{Element, Errors, MAX_SCREEN_FILE_BYTES, MenuSpec, ScreenDef, ScreenLook, SlotLook};
use crate::modes::ModeRule;
use crate::{LoadError, file_stem, pack::PackManifest};

/// The most files one pack may show.
pub const MAX_HUDS: usize = 32;

/// Contents of `assets/ui/hud/<name>.ron`. Only `Panel`, `Text`, `Image` and `Progress` go in it.
/// Where they name a value, it is one of the file it `shows`, else a gauge: `name` of this pack, or `pack:name`. One
/// that the world has not is left out, with what is inside it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudLook {
    /// The displays of other packs this one takes the place of, written `pack:name`.
    #[serde(default)]
    pub replaces: Vec<String>,
    /// What scripts say in it, with `displays`: the file `screens/<name>.ron` of this pack, or `pack:name`, which
    /// has only `values`, none of them an `Item`. It is then shown to the players a script shows it to. It needs a
    /// `place`.
    #[serde(default)]
    pub shows: Option<String>,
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
    /// gauge: `life < 30%`, `breath < max`, `life > min`, `life <= 6`. With `shows`, a number of its file compares so
    /// too, between the bounds it has there, and the name of one of its flags holds while it is on.
    pub root: Element,
}

/// A display that was checked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hud {
    pub replaces: Vec<String>,
    /// The definition whose values it shows, `pack:name`.
    pub shows: Option<String>,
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
        shows,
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
    let shows = shows.map(|name| full_name(&manifest.id, &name));
    match &shows {
        Some(shown) => {
            if !names_one(manifest, shown) {
                let message = format!(
                    "shows `{shown}`: expected the name of a file of `screens/` of this pack, or `pack:name` of one \
                     it depends on"
                );
                errors.push(error_at(file, message));
            }
            if look.place.is_none() {
                errors.push(error_at(file, "`shows` needs a `place`".to_owned()));
            }
        }
        None => {
            for form in std::iter::once(&look.root).chain(&look.short) {
                refuse_flags(form, &manifest.id, &mut |flag| {
                    let message = format!(
                        "`{flag}` is no condition: one word is a rule of the player's mode, or a flag of the file \
                         the display `shows`"
                    );
                    errors.push(error_at(file, message));
                });
            }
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
        Ok(Hud {
            replaces,
            shows,
            look,
        })
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Whether `name` is one a definition or a gauge may have, of the pack `manifest` or of one it depends on. Whether that
/// pack has it is known in a world alone.
fn names_one(manifest: &PackManifest, name: &str) -> bool {
    let reached = |pack: &str| {
        pack == manifest.id
            || manifest
                .depends
                .iter()
                .any(|needed| needed.id.as_str() == pack)
    };
    is_valid_name(name) && name.split_once(':').is_some_and(|(pack, _)| reached(pack))
}

/// Tells `found` of each condition of `element`, or inside it, that only a flag could be.
fn refuse_flags(element: &Element, pack: &str, found: &mut dyn FnMut(&str)) {
    let condition = element.visible_if.as_deref();
    if let Some(HudCondition::Flag(flag)) =
        condition.and_then(|text| HudCondition::parse(pack, text))
    {
        found(&flag);
    }
    for child in &element.children {
        refuse_flags(child, pack, found);
    }
}

/// The full name of the gauge, or of the definition, that a display of `pack` calls `name`.
#[must_use]
pub fn full_name(pack: &str, name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("{pack}:{name}")
    }
}

/// What a text of a display says of a gauge or of a number: its name, and whether it is the highest value it may
/// have now (`life max`) in place of the one it has (`life`).
#[must_use]
pub fn said_of(value: &str) -> (&str, bool) {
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
    /// The flag of this name, of the definition the display shows, is on.
    Flag(String),
    /// What the display calls so, a number of the definition it shows or a gauge, compares so with its mark.
    Compares(String, Compare, Mark),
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
    pub fn holds(self, value: i64, mark: i64) -> bool {
        match self {
            Self::Under => value < mark,
            Self::AtMost => value <= mark,
            Self::Over => value > mark,
            Self::AtLeast => value >= mark,
        }
    }
}

/// What a gauge or a number is compared with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Min,
    Max,
    /// So far from `min` to `max`, in percent.
    Percent(u8),
    /// This much, in the units a pack writes.
    Value(i32),
}

impl Mark {
    /// Where it is between `min` and `max`, of which a unit a pack writes is `unit`: a gauge counts in thousandths, a
    /// number of a definition in ones.
    #[must_use]
    pub fn between(self, (min, max): (i32, i32), unit: i32) -> i64 {
        let (min, max) = (i64::from(min), i64::from(max));
        match self {
            Self::Min => min,
            Self::Max => max,
            Self::Percent(percent) => min + (max - min) * i64::from(percent) / 100,
            Self::Value(value) => i64::from(value) * i64::from(unit),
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
            // A flag is of the display's own definition: never `pack:name`.
            let may_be = !first.contains(':') && is_valid_name(&full_name(pack, first));
            let flag = may_be.then(|| Self::Flag(first.to_owned()));
            return ModeRule::named(first).map(Self::Mode).or(flag);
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
                None => Mark::Value(mark.parse().ok()?),
            },
        };
        if words.next().is_some() {
            return None;
        }
        Some(Self::Compares(first.to_owned(), compare, mark))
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
            (r#"(kind: Text(text: "a.b", with: ["c:life"]))"#, "c:life"),
            (
                r#"(kind: Text(value: "life", with: ["life"]))"#,
                "`with` is of a `text`",
            ),
            (
                r#"(kind: Text(text: "a.b", with: ["a", "a", "a", "a", "a", "a", "a", "a", "a"]))"#,
                "9 names, at most 8",
            ),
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

    /// What scripts say is read by the names of the file it shows, beside the gauges.
    #[test]
    fn a_display_shows_what_a_definition_says() {
        let all = r#"(shows: "quest", place: (at: TopRight), short: (kind: Text(value: "title")), root: (kind: Panel, children: [
            (kind: Text(value: "title")),
            (kind: Text(value: "of max")),
            (kind: Text(text: "a.of", with: ["done", "done max", "title", "b:heat"])),
            (kind: Progress(value: "done"), visible_if: "done < max"),
            (kind: Panel, visible_if: "urgent"),
            (kind: Text(value: "b:heat"), visible_if: "harmed"),
        ]))"#;
        let hud = check(all).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(hud.shows.as_deref(), Some("a:quest"));
        let theirs = check(r#"(shows: "b:quest", place: (at: Top), root: (kind: Panel))"#);
        assert_eq!(theirs.expect("theirs").shows.as_deref(), Some("b:quest"));
        for (src, expected) in [
            (r#"(shows: "quest", root: (kind: Panel))"#, "place"),
            (
                r#"(shows: "c:quest", place: (at: Top), root: (kind: Panel))"#,
                "c:quest",
            ),
            (
                r#"(shows: "Quest", place: (at: Top), root: (kind: Panel))"#,
                "Quest",
            ),
            // Without a file there is no flag, in either form.
            (
                r#"(place: (at: Top), root: (kind: Panel), short: (kind: Panel, visible_if: "urgent"))"#,
                "urgent",
            ),
            (
                r#"(shows: "quest", place: (at: Top), root: (kind: Panel, visible_if: "b:urgent"))"#,
                "condition",
            ),
        ] {
            let error = check(src).expect_err(src);
            assert!(error.contains(expected), "{src}: {error}");
        }
    }

    #[test]
    fn a_mark_is_found_on_any_bounds() {
        let bounds = (-10_000, 30_000);
        for (mark, expected) in [
            (Mark::Min, -10_000),
            (Mark::Max, 30_000),
            (Mark::Percent(0), -10_000),
            (Mark::Percent(25), 0),
            (Mark::Percent(100), 30_000),
            (Mark::Value(6), 6_000),
        ] {
            assert_eq!(mark.between(bounds, 1000), expected, "{mark:?}");
        }
        let widest = (i32::MIN, i32::MAX);
        assert_eq!(Mark::Percent(50).between(widest, 1), -1);
        assert_eq!(
            Mark::Value(i32::MAX).between(widest, 1000),
            i64::from(i32::MAX) * 1000
        );
    }
}
