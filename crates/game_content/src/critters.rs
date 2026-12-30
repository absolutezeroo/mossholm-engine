//! The small life that only makes a place alive (ADR 0103): `assets/critters/<name>.ron` says where critters of a kind
//! appear around the player, how they go about, and which look of `assets/creatures/` they have.
//!
//! Read by the client alone, checked by [`load_critters`]: neither in the content hash nor sent. The server knows none:
//! they are not caught, struck nor fed, and no two players see the same ones. One that lives, eats and dies is a
//! creature ([`crate::creatures`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

pub use crate::between::Between;
use crate::blocks::BlockTag;
use crate::checks::Checks;
use crate::pack::{PackManifest, pack_set};
use crate::particles::{Appears, AppearsFile, MAX_APPEARS};
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

/// The most bytes one file may have, checked before it is parsed.
pub const MAX_CRITTER_FILE_BYTES: usize = 16 * 1024;
/// The most kinds a set of packs has.
pub const MAX_CRITTER_KINDS: usize = 256;
/// The most of one kind around the player at once.
pub const MAX_OF_A_KIND: u8 = 64;
/// The act of the look that one plays as it crawls.
pub const CRAWL: &str = "crawl";

/// One pack's `assets/critters/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct CritterPack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of an `assets/critters/<name>.ron` file: a kind of small life that only makes a place alive. Each player's
/// client has its own around them, and the server none: they cost it nothing, and are not caught, struck nor fed.
///
/// ```ron
/// // content/mymod/assets/critters/flutterer.ron
/// (
///     look: "flutterer",
///     appears: [(per_s: 60, within: 20, hours: (7, 19), over: ["#mymod:blossoms"])],
///     most: 8,
///     flies: (speed: (1, 2), up: (0.5, 2), sways: 0.3),
///     rests: (on: ["#mymod:blossoms"], for_s: (4, 12)),
///     shy: 2.5,
/// )
/// ```
///
/// It flies, crawls, or hangs from what is over it. Its look is a file of `assets/creatures/`: in the air it plays `fly`
/// (and `glide`, with `glides`), at rest `idle`, and as it crawls the act named `crawl`; its colours, its sizes, its
/// sounds and its particles are that file's.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CritterFile {
    /// The critter this one takes the place of, `pack:name`, of a pack this one depends on. With `most: 0`, there are none.
    #[serde(default)]
    replaces: Option<String>,
    /// What it looks like: `name` for `assets/creatures/<name>.ron` of this pack, or `pack:name` for one of a pack it
    /// depends on. No creature needs to have that name.
    look: String,
    /// Where it appears by itself around the player, 1 to 8 places, said as those of particles are. `over` and `under`
    /// may name tags of blocks too, `"#pack:tag"`. When none of them holds any more, for the hour or the weather, it goes.
    appears: Vec<AppearsFile>,
    /// How many of its kind there are around the player at most, 0 to 64.
    #[serde(default = "most")]
    most: u8,
    /// How it flies; it does not without it.
    #[serde(default)]
    flies: Option<Flies>,
    /// How it goes about on the ground; it does not without it.
    #[serde(default)]
    crawls: Option<Crawls>,
    /// Where and how long it rests. One that flies never lands without it.
    #[serde(default)]
    rests: Option<Rests>,
    /// It hangs still from what is over it: it neither flies, crawls nor rests elsewhere. It appears under a block, so
    /// `appears` says which with `under`.
    #[serde(default)]
    hangs: bool,
    /// It flies off from a player nearer than this, in blocks: 0, for never, to 16.
    #[serde(default)]
    shy: f32,
}

const fn most() -> u8 {
    8
}

/// How a critter flies.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flies {
    /// How fast, in blocks a second: a number, or the least and the most, 0.2 to 8. Each has its own.
    pub speed: Between,
    /// How high over what is under it, in blocks, the same way: 0 to 16.
    #[serde(default = "up")]
    pub up: Between,
    /// How far it goes in one flight at most, in blocks: 1 to 32.
    #[serde(default = "far")]
    pub far: f32,
    /// How far it is thrown up and down and from side to side on its way, in blocks: 0 to 2.
    #[serde(default)]
    pub sways: f32,
}

const fn up() -> Between {
    Between::new(0.5, 2.0)
}

const fn far() -> f32 {
    6.0
}

/// How a critter goes about on the ground.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crawls {
    /// How fast, in blocks a second: a number, or the least and the most, 0.02 to 2. Each has its own.
    pub speed: Between,
    /// How far it goes at a time at most, in blocks: 0.2 to 8.
    #[serde(default = "a_little_way")]
    pub far: f32,
}

const fn a_little_way() -> f32 {
    1.0
}

/// Where a critter rests, and how long.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rests {
    /// The blocks it rests on, or in when nothing holds it back there, `pack:name` or `"#pack:tag"`: on any ground when
    /// left out.
    #[serde(default)]
    pub on: Vec<String>,
    /// How long at a time, in seconds: a number, or the least and the most, 0.5 to 600.
    pub for_s: Between,
}

/// A kind of critter, checked.
#[derive(Clone, PartialEq, Debug)]
pub struct Critter {
    /// The look it has, `pack:name`.
    pub look: String,
    /// Where it appears, each block by its name.
    pub appears: Vec<Appears>,
    pub most: u8,
    pub flies: Option<Flies>,
    pub crawls: Option<Crawls>,
    /// Each block by its name.
    pub rests: Option<Rests>,
    pub hangs: bool,
    pub shy: f32,
}

/// The kinds of a set of packs, by name (`pack:name`): under the name of the one it takes the place of for one that does.
pub type CritterKinds = BTreeMap<String, Arc<Critter>>;

/// The kinds of critters of `packs`, every error collected. `tags`: those of their blocks ([`crate::blocks::block_tags`]).
/// That a look is there is seen as one is drawn.
pub fn load_critters<S: AsRef<str>>(
    packs: &[CritterPack<'_, S>],
    tags: &BTreeMap<String, BlockTag>,
) -> Result<CritterKinds, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut errors = Vec::new();
    let mut kinds = BTreeMap::new();
    // Those that take the place of one of another pack, each with its file.
    let mut instead: BTreeMap<String, (String, Critter)> = BTreeMap::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let needs = pack_set(&manifests, [id]);
        for (file_name, text) in pack.files {
            let file_name = file_name.as_ref();
            let file = format!("{}/assets/critters/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let read = match parsed(&file, text.as_ref()) {
                Ok(read) => read,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let mut checks = Checks {
                at: file.clone(),
                pack: id,
                needs: &needs,
                errors: &mut errors,
                problem,
            };
            let replaces = (read.replaces.as_ref()).map(|other| checks.replaces(other));
            let Some(critter) = checks.critter(read, tags) else {
                continue;
            };
            match replaces {
                None => {
                    kinds.insert(format!("{id}:{stem}"), critter);
                }
                // Refused, and said.
                Some(None) => {}
                Some(Some(other)) => {
                    let at = format!("{file}: replaces `{other}`");
                    if let Some((before, _)) = instead.insert(other, (file, critter)) {
                        let message = format!("{before} replaces it too: only one may");
                        errors.push(problem(&at, message));
                    }
                }
            }
        }
    }
    kinds.extend((instead.into_iter()).map(|(name, (_, critter))| (name, critter)));
    if kinds.len() > MAX_CRITTER_KINDS {
        let message = format!("{} kinds, at most {MAX_CRITTER_KINDS}", kinds.len());
        errors.push(problem("assets/critters", message));
    }
    if errors.is_empty() {
        Ok((kinds.into_iter())
            .map(|(name, critter)| (name, Arc::new(critter)))
            .collect())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Critter {
        at: at.to_owned(),
        message,
    }
}

fn parsed(file: &str, text: &str) -> Result<CritterFile, ContentError> {
    if text.len() > MAX_CRITTER_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_CRITTER_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `hours: (7, 19)`, not `Some((7, 19))`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

impl Checks<'_> {
    /// `file` checked; `None` when it has no look to be drawn by.
    fn critter(&mut self, file: CritterFile, tags: &BTreeMap<String, BlockTag>) -> Option<Critter> {
        self.count("appears", file.appears.len(), 1..=MAX_APPEARS);
        if file.most > MAX_OF_A_KIND {
            self.refuse(format!(
                "`most` is {}, expected 0 to {MAX_OF_A_KIND}",
                file.most
            ));
        }
        let place = self.at.clone();
        let appears = (file.appears.into_iter().enumerate())
            .map(|(i, mut appears)| {
                self.at = format!("{place}: appears[{i}]");
                // Whole before the rest is checked, which knows no tag.
                let (over, under) = (
                    std::mem::take(&mut appears.over),
                    std::mem::take(&mut appears.under),
                );
                let checked = self.appears(appears);
                Appears {
                    over: self.blocks("over", over, tags),
                    under: self.blocks("under", under, tags),
                    ..checked
                }
            })
            .collect();
        self.at = place;
        if let Some(flies) = file.flies {
            self.span("flies.speed", flies.speed, 0.2..=8.0);
            self.span("flies.up", flies.up, 0.0..=16.0);
            self.within("flies.far", flies.far, 1.0..=32.0);
            self.within("flies.sways", flies.sways, 0.0..=2.0);
        }
        if let Some(crawls) = file.crawls {
            self.span("crawls.speed", crawls.speed, 0.02..=2.0);
            self.within("crawls.far", crawls.far, 0.2..=8.0);
        }
        let rests = file.rests.map(|rests| {
            self.span("rests.for_s", rests.for_s, 0.5..=600.0);
            Rests {
                on: self.blocks("rests.on", rests.on, tags),
                ..rests
            }
        });
        let moves = file.flies.is_some() || file.crawls.is_some();
        if file.hangs && (moves || rests.is_some()) {
            self.refuse("`hangs`: one that does neither flies, crawls nor rests".to_owned());
        }
        if !file.hangs && !moves {
            self.refuse("expected one of `flies`, `crawls` and `hangs`".to_owned());
        }
        self.within("shy", file.shy, 0.0..=16.0);
        Some(Critter {
            look: self.name("look", &file.look)?,
            appears,
            most: file.most,
            flies: file.flies,
            crawls: file.crawls,
            rests,
            hangs: file.hangs,
            shy: file.shy,
        })
    }

    /// Blocks by their names, those of the tags among `names` in place of each.
    fn blocks(
        &mut self,
        field: &str,
        names: Vec<String>,
        tags: &BTreeMap<String, BlockTag>,
    ) -> Vec<String> {
        let (tagged, own): (Vec<_>, Vec<_>) =
            (names.into_iter()).partition(|name| name.starts_with('#'));
        self.count(field, tagged.len(), 0..=16);
        let mut all = self.names(field, own);
        for name in tagged {
            let Some(whole) = self.name(field, name.trim_start_matches('#')) else {
                continue;
            };
            // Nowhere is not anywhere: a list left with nothing would be that.
            match tags.get(&whole).filter(|tag| !tag.members.is_empty()) {
                Some(tag) => all.extend(tag.members.iter().cloned()),
                None => self.refuse(format!("`{field}`: no block joins `#{whole}`")),
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::pack::parse_manifest;
    use crate::test_support::{
        GAME_CREATURE_LOOK_FILES, GAME_CRITTER_FILES, GAME_DIR, GAME_MANIFEST,
    };

    const OTHER: &str = r#"(id: "other", version: "0.1.0", api_version: 1)"#;
    const MINE: &str = r#"(id: "mine", version: "0.1.0", api_version: 1,
        depends: [(id: "other", version: "*")])"#;

    fn tags() -> BTreeMap<String, BlockTag> {
        let tag = |members: &[&str]| BlockTag {
            declared_in: "other/tags/blocks/some.ron".to_owned(),
            description: String::new(),
            members: members.iter().map(|&name| name.to_owned()).collect(),
        };
        BTreeMap::from([
            ("other:some".to_owned(), tag(&["mine:two", "other:one"])),
            ("other:none".to_owned(), tag(&[])),
        ])
    }

    /// Those of `other`, then of `mine`, which depends on it.
    fn load(other: &[(&str, &str)], mine: &[(&str, &str)]) -> Result<CritterKinds, String> {
        let [first, second] = [OTHER, MINE].map(|manifest| parse_manifest(manifest).unwrap());
        let pack = |dir, manifest, files| CritterPack {
            dir,
            manifest,
            files,
        };
        let packs = [pack("other", &first, other), pack("mine", &second, mine)];
        load_critters(&packs, &tags()).map_err(|error| error.to_string())
    }

    const PLAIN: &str = r#"(look: "it", appears: [(per_s: 1)], flies: (speed: 1))"#;

    #[test]
    fn one_is_read_whole() {
        let text = r##"(
            look: "other:it",
            appears: [(per_s: 60, within: 20, hours: (7, 19), over: ["mine:three", "#other:some"])],
            most: 3,
            flies: (speed: (1, 2), sways: 0.3),
            crawls: (speed: 0.1),
            rests: (on: ["#other:some"], for_s: (4, 12)),
            shy: 2.5,
        )"##;
        let kinds = load(&[], &[("one.ron", text)]).unwrap();
        let one = &kinds["mine:one"];
        assert_eq!((one.look.as_str(), one.most, one.shy), ("other:it", 3, 2.5));
        assert_eq!(one.appears[0].over, ["mine:three", "mine:two", "other:one"]);
        assert_eq!(one.appears[0].hours, Some((7.0, 19.0)));
        assert_eq!(one.rests.as_ref().unwrap().on, ["mine:two", "other:one"]);
        assert_eq!(one.flies.unwrap().up, up());
        assert!(one.crawls.is_some() && !one.hangs);
    }

    #[test]
    fn another_pack_takes_the_place_of_one() {
        let none =
            r#"(replaces: "other:one", look: "it", appears: [(per_s: 1)], most: 0, hangs: true)"#;
        let kinds = load(&[("one.ron", PLAIN)], &[("still.ron", none)]).unwrap();
        assert_eq!(kinds.keys().collect::<Vec<_>>(), ["other:one"]);
        assert_eq!(kinds["other:one"].most, 0);
    }

    #[test]
    fn what_is_wrong_is_said() {
        let long = format!("//{}\n{PLAIN}", "x".repeat(MAX_CRITTER_FILE_BYTES));
        for (name, text, said) in [
            (
                "a.ron",
                r#"(look: "it", appears: [], hangs: true)"#,
                "`appears`: 0 entries",
            ),
            (
                "a.ron",
                r#"(look: "it", appears: [(per_s: 1)])"#,
                "expected one of",
            ),
            (
                "a.ron",
                r#"(look: "it", appears: [(per_s: 1)], hangs: true, flies: (speed: 1))"#,
                "`hangs`",
            ),
            (
                "a.ron",
                r#"(look: "third:it", appears: [(per_s: 1)], hangs: true)"#,
                "`look`",
            ),
            (
                "a.ron",
                r##"(look: "it", appears: [(per_s: 1, under: ["#other:none"])], hangs: true)"##,
                "appears[0]: `under`: no block joins `#other:none`",
            ),
            (
                "a.ron",
                r##"(look: "it", appears: [(per_s: 1, under: ["#nothing"])], hangs: true)"##,
                "`#mine:nothing`",
            ),
            (
                "a.ron",
                r#"(look: "it", appears: [(per_s: 1)], flies: (speed: 40))"#,
                "`flies.speed` is 40",
            ),
            (
                "a.ron",
                r#"(look: "it", appears: [(per_s: 1)], flies: (speed: 1), most: 65)"#,
                "`most` is 65",
            ),
            ("a.ron", &long, "bytes"),
            ("A.ron", PLAIN, "A.ron"),
        ] {
            let error = load(&[], &[(name, text)]).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
        }
    }

    /// Each shipped one is read, and has its look.
    #[test]
    fn the_shipped_ones_have_their_looks() {
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let tags = crate::test_support::shipped().tags;
        let kinds = load_critters(
            &[CritterPack {
                dir: GAME_DIR,
                manifest: &manifest,
                files: &GAME_CRITTER_FILES[..],
            }],
            &tags,
        )
        .unwrap();
        assert!(kinds.len() >= 4);
        let looks: BTreeSet<String> = (GAME_CREATURE_LOOK_FILES.iter())
            .map(|(file, _)| format!("{}:{}", manifest.id, file.trim_end_matches(".ron")))
            .collect();
        for (name, kind) in &kinds {
            assert!(looks.contains(&kind.look), "{name}: {}", kind.look);
        }
    }
}
