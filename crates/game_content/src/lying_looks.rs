//! What the stacks that lie in the world look and sound like (ADR 0091), read from packs.
//!
//! `assets/ui/lying.ron` ([`LyingFile`]) says it of every item, the engine's pack first: a pack read after another
//! changes only the values its file names. An item says its own in `ground: (...)` of its look
//! (`assets/items/<name>.ron`), over all of them.
//!
//! Looks only: neither in the content hash nor sent to clients. How a stack moves is the simulation's.

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use crate::pack::PackManifest;
use crate::{ContentError, LoadError, parse_ron_with};

/// The most bytes one `assets/ui/lying.ron` may have, checked before it is parsed.
pub const MAX_LYING_FILE_BYTES: usize = 16 * 1024;
/// The most copies of an item drawn for one stack.
pub const MAX_LYING_COPIES: usize = 8;
/// The most sounds, and the most particles, of one moment.
pub const MAX_LYING_GIVEN: usize = 8;

/// Contents of a pack's `assets/ui/lying.ron`: what stacks that lie in the world look and sound like.
///
/// ```ron
/// // content/mymod/assets/ui/lying.ron: everything turns twice as fast
/// (all: (turn_s: 3))
/// ```
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct LyingFile {
    /// Every item.
    all: LyingLook,
    /// The items drawn as the block they place, over `all`.
    blocks: LyingLook,
}

/// What a stack that lies in the world looks and sounds like. What is left out is as the packs read before
/// say, and as `all` says of an item.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LyingLook {
    /// Degrees about x, then y, then z, from the item upright: a picture then has its diagonal up.
    pub turn: Option<[f32; 3]>,
    /// How far from the middle of the stack it is drawn, in blocks: -2 to 2 each.
    pub offset: Option<[f32; 3]>,
    /// Times as large as drawn, 0.05 to 4: a picture and a block are a block a side.
    pub size: Option<f32>,
    /// How far above the ground it is held, in blocks, 0 to 2.
    pub lift: Option<f32>,
    /// The seconds it takes to turn once round, 0.2 to 600; 0 keeps it still.
    pub turn_s: Option<f32>,
    /// How far it goes up and down, in blocks, 0 to 1.
    pub bob: Option<f32>,
    /// The seconds it takes to go up and down once, 0.2 to 600.
    pub bob_s: Option<f32>,
    /// How many items the stack must have for one more copy to be drawn each time, in growing order, 7 at
    /// most: `[2, 17]` draws one copy, two from 2 items on, three from 17 on.
    pub copies: Option<Vec<u16>>,
    /// How far apart the copies are, in blocks, 0 to 1.
    pub apart: Option<f32>,
    /// The seconds it takes to fly to who takes it, 0 to 5.
    pub taken_s: Option<f32>,
    /// When it is thrown, or comes out of something.
    pub comes: Option<LyingMoment>,
    /// When it reaches the ground.
    pub lands: Option<LyingMoment>,
    /// When somebody takes it.
    pub taken: Option<LyingMoment>,
    /// When something destroys it.
    pub destroyed: Option<LyingMoment>,
    /// As it flies, thrown or launched, and stuck in a block after that.
    pub flies: FliesLook,
}

/// What an item looks and sounds like as it flies: its head where it goes, or turning over. What is left out is as
/// the packs read before say, and as `all` says of an item.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FliesLook {
    /// Degrees about x, then y, then z, from the item upright with its head where it goes: a picture has its
    /// upper right corner ahead.
    pub turn: Option<[f32; 3]>,
    /// Times as large as drawn, 0.05 to 4; without it, `size` of the stack that lies there.
    pub size: Option<f32>,
    /// How far behind the place where it is its middle is drawn, in times its size, -1 to 1: near 0.5, it touches with
    /// its head; 0, with its middle.
    pub back: Option<f32>,
    /// The seconds it takes to turn over once, 0.05 to 60; 0 keeps its head ahead.
    pub turn_s: Option<f32>,
    /// When it leaves, where it does.
    pub leaves: Option<LyingMoment>,
}

/// What starts once: where a stack is, or where an item broke.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LyingMoment {
    /// Sounds, files of `assets/sounds/`: `name`, or `pack:name`; 8 at most.
    pub sounds: Vec<String>,
    /// Particles, files of `assets/particles/`: `name`, or `pack:name`; 8 at most.
    pub particles: Vec<String>,
}

impl LyingMoment {
    /// Checks it, `field` of a file of `pack`, and makes its names whole: those without a pack are of `pack`.
    pub(crate) fn check(&mut self, pack: &str, field: &str) -> Result<(), String> {
        for (kind, names) in [
            ("sounds", &mut self.sounds),
            ("particles", &mut self.particles),
        ] {
            if names.len() > MAX_LYING_GIVEN {
                return Err(format!("`{field}.{kind}`: {MAX_LYING_GIVEN} at most"));
            }
            for name in names {
                if !name.contains(':') {
                    *name = format!("{pack}:{name}");
                }
                if !is_valid_name(name) {
                    return Err(format!("`{field}.{kind}`: `{name}` is no `pack:name`"));
                }
            }
        }
        Ok(())
    }
}

impl FliesLook {
    /// This, and `under` where it says nothing.
    fn over(&self, under: &Self) -> Self {
        Self {
            turn: self.turn.or(under.turn),
            size: self.size.or(under.size),
            back: self.back.or(under.back),
            turn_s: self.turn_s.or(under.turn_s),
            leaves: self.leaves.clone().or_else(|| under.leaves.clone()),
        }
    }

    /// Checked, its names whole, as [`LyingLook::checked`].
    fn check(&mut self, pack: &str) -> Result<(), String> {
        for degrees in self.turn.iter().flatten() {
            within("flies.turn", Some(*degrees), -360.0, 360.0)?;
        }
        within("flies.size", self.size, 0.05, 4.0)?;
        within("flies.back", self.back, -1.0, 1.0)?;
        within(
            "flies.turn_s",
            self.turn_s.filter(|&s| s != 0.0),
            0.05,
            60.0,
        )?;
        match &mut self.leaves {
            Some(moment) => moment.check(pack, "flies.leaves"),
            None => Ok(()),
        }
    }
}

/// `value`, of `field`, is from `least` to `most`, if there is one.
fn within(field: &str, value: Option<f32>, least: f32, most: f32) -> Result<(), String> {
    match value {
        // Not `<`: no number is refused too.
        Some(value) if !(least..=most).contains(&value) => {
            Err(format!("`{field}` takes {least} to {most}"))
        }
        _ => Ok(()),
    }
}

impl LyingLook {
    /// This, and `under` where it says nothing.
    #[must_use]
    pub fn over(&self, under: &Self) -> Self {
        Self {
            turn: self.turn.or(under.turn),
            offset: self.offset.or(under.offset),
            size: self.size.or(under.size),
            lift: self.lift.or(under.lift),
            turn_s: self.turn_s.or(under.turn_s),
            bob: self.bob.or(under.bob),
            bob_s: self.bob_s.or(under.bob_s),
            copies: self.copies.clone().or_else(|| under.copies.clone()),
            apart: self.apart.or(under.apart),
            taken_s: self.taken_s.or(under.taken_s),
            comes: self.comes.clone().or_else(|| under.comes.clone()),
            lands: self.lands.clone().or_else(|| under.lands.clone()),
            taken: self.taken.clone().or_else(|| under.taken.clone()),
            destroyed: self.destroyed.clone().or_else(|| under.destroyed.clone()),
            flies: self.flies.over(&under.flies),
        }
    }

    /// How many copies are drawn of a stack of `count` items.
    #[must_use]
    pub fn copies_of(&self, count: u16) -> usize {
        let more = self.copies.iter().flatten();
        1 + more.filter(|&&from| count >= from).count()
    }

    /// Checked, its names whole: those without a pack are of `pack`.
    pub(crate) fn checked(mut self, pack: &str) -> Result<Self, String> {
        for degrees in self.turn.iter().flatten() {
            within("turn", Some(*degrees), -360.0, 360.0)?;
        }
        for blocks in self.offset.iter().flatten() {
            within("offset", Some(*blocks), -2.0, 2.0)?;
        }
        within("size", self.size, 0.05, 4.0)?;
        within("lift", self.lift, 0.0, 2.0)?;
        within("turn_s", self.turn_s.filter(|&s| s != 0.0), 0.2, 600.0)?;
        within("bob", self.bob, 0.0, 1.0)?;
        within("bob_s", self.bob_s, 0.2, 600.0)?;
        within("apart", self.apart, 0.0, 1.0)?;
        within("taken_s", self.taken_s, 0.0, 5.0)?;
        if let Some(copies) = &self.copies {
            let grows = copies.is_sorted_by(|one, next| one < next);
            if copies.len() >= MAX_LYING_COPIES || !grows || copies.first() == Some(&0) {
                return Err(format!(
                    "`copies` takes at most {} counts of items, from 1, in growing order",
                    MAX_LYING_COPIES - 1
                ));
            }
        }
        let moments = [
            ("comes", &mut self.comes),
            ("lands", &mut self.lands),
            ("taken", &mut self.taken),
            ("destroyed", &mut self.destroyed),
        ];
        for (field, moment) in moments {
            if let Some(moment) = moment {
                moment.check(pack, field)?;
            }
        }
        self.flies.check(pack)?;
        Ok(self)
    }
}

/// What the packs say of every stack that lies in the world.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct LyingLooks {
    all: LyingLook,
    blocks: LyingLook,
}

impl LyingLooks {
    /// The look of an item whose own file says `own`; `as_block`: it is drawn as the block it places.
    #[must_use]
    pub fn of(&self, own: Option<&LyingLook>, as_block: bool) -> LyingLook {
        let all = if as_block {
            self.blocks.over(&self.all)
        } else {
            self.all.clone()
        };
        own.map_or(all.clone(), |own| own.over(&all))
    }
}

/// What `files` say, each the `assets/ui/lying.ron` of a pack, its folder as messages show it, in the order the
/// packs are read; every error collected.
pub fn load_lying_looks<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a PackManifest, &'a str)>,
) -> Result<LyingLooks, LoadError> {
    let mut looks = LyingLooks::default();
    let mut errors = Vec::new();
    for (dir, manifest, text) in files {
        let at = format!("{dir}/assets/ui/lying.ron");
        match read(&manifest.id, &at, text) {
            Ok(file) => {
                looks.all = file.all.over(&looks.all);
                looks.blocks = file.blocks.over(&looks.blocks);
            }
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        Ok(looks)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn read(pack: &str, at: &str, text: &str) -> Result<LyingFile, ContentError> {
    let refused = |message: String| ContentError::ItemLook {
        at: at.to_owned(),
        message,
    };
    if text.len() > MAX_LYING_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_LYING_FILE_BYTES}", text.len());
        return Err(refused(message));
    }
    // `implicit_some`: a file writes `size: 0.5`, not `Some(0.5)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let file: LyingFile = parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: at.to_owned(),
        error,
    })?;
    let checked = |field: &str, look: LyingLook| {
        look.checked(pack)
            .map_err(|wrong| refused(format!("`{field}`: {wrong}")))
    };
    Ok(LyingFile {
        all: checked("all", file.all)?,
        blocks: checked("blocks", file.blocks)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;
    use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};

    fn load(files: &[(&str, &str)]) -> Result<LyingLooks, String> {
        let packs: Vec<PackManifest> = files
            .iter()
            .map(|(id, _)| {
                let text = format!(r#"(id: "{id}", version: "0.1.0", api_version: 1)"#);
                parse_manifest(&text).unwrap()
            })
            .collect();
        let files = files.iter().zip(&packs);
        load_lying_looks(files.map(|(&(id, text), manifest)| (id, manifest, text)))
            .map_err(|error| error.to_string())
    }

    #[test]
    fn each_says_only_what_it_changes() {
        let looks = load(&[
            (
                "a",
                "(all: (size: 0.5, turn_s: 4, comes: (sounds: [\"puff\"])), blocks: (size: 0.25))",
            ),
            ("b", "(all: (turn_s: 0))"),
        ])
        .unwrap();
        let item = looks.of(None, false);
        assert_eq!((item.size, item.turn_s), (Some(0.5), Some(0.0)));
        assert_eq!(item.comes.unwrap().sounds, ["a:puff"]);
        let block = looks.of(None, true);
        assert_eq!((block.size, block.turn_s), (Some(0.25), Some(0.0)));
        let own = LyingLook {
            size: Some(1.0),
            ..LyingLook::default()
        };
        assert_eq!(looks.of(Some(&own), true).size, Some(1.0));
        assert_eq!(looks.of(Some(&own), true).turn_s, Some(0.0));
    }

    /// One value of what flies is changed, the others stay.
    #[test]
    fn what_flies_is_said_a_value_at_a_time() {
        let looks = load(&[
            ("a", "(all: (flies: (back: 0.4, turn_s: 0)))"),
            (
                "b",
                "(all: (flies: (turn_s: 0.5, leaves: (sounds: [\"whoosh\"]))))",
            ),
        ])
        .unwrap();
        let flies = looks.of(None, true).flies;
        assert_eq!((flies.back, flies.turn_s), (Some(0.4), Some(0.5)));
        assert_eq!(flies.leaves.unwrap().sounds, ["b:whoosh"]);
    }

    #[test]
    fn copies_grow_with_the_stack() {
        let look = LyingLook {
            copies: Some(vec![2, 17]),
            ..LyingLook::default()
        };
        assert_eq!(
            [1, 2, 16, 17, 999].map(|n| look.copies_of(n)),
            [1, 2, 2, 3, 3]
        );
        assert_eq!(LyingLook::default().copies_of(999), 1);
    }

    #[test]
    fn values_out_of_bounds_are_refused() {
        for wrong in [
            "(all: (size: 0))",
            "(all: (size: NaN))",
            "(all: (turn_s: 0.1))",
            "(all: (lift: -1))",
            "(all: (copies: [0]))",
            "(all: (copies: [5, 5]))",
            "(all: (copies: [1, 2, 3, 4, 5, 6, 7, 8]))",
            "(all: (lands: (sounds: [\"No Name\"])))",
            "(blocks: (offset: (0, 3, 0)))",
            "(all: (flies: (back: 2)))",
            "(all: (flies: (turn_s: 0.01)))",
            "(all: (flies: (leaves: (sounds: [\"No Name\"]))))",
            "(size: 1)",
        ] {
            assert!(load(&[("a", wrong)]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_engines_own_file_says_everything() {
        let manifest = parse_manifest(ENGINE_MANIFEST).unwrap();
        let text = include_str!("../../../content/mossholm/assets/ui/lying.ron");
        let looks = load_lying_looks([(ENGINE_DIR, &manifest, text)]).unwrap();
        for as_block in [false, true] {
            let look = looks.of(None, as_block);
            assert!(look.turn.is_some() && look.size.is_some() && look.lift.is_some());
            assert!(look.turn_s.is_some() && look.bob.is_some() && look.bob_s.is_some());
            assert!(look.copies.is_some() && look.apart.is_some() && look.taken_s.is_some());
            assert!(look.comes.is_some() && look.taken.is_some());
            let flies = look.flies;
            assert!(flies.turn.is_some() && flies.back.is_some() && flies.turn_s.is_some());
        }
    }
}
