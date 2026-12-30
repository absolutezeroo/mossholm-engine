//! `world.ron` ([`WorldMeta`]): what made a world, written once at its creation and checked
//! against the configuration at every start ([`WorldMeta::check`]). The program never writes it
//! again; a person may edit one field of it, [`WorldMeta::packs`]. Pure: no I/O apart from
//! reading the clock for a new world's creation date ([`utc_now`]).
//!
//! Deliberately no "last opened" or "opened by" history in it (ADR 0020 amendment of
//! 2026-12-10): the file would change on every start. Mutable world state goes to the world's
//! database.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, Sourced, Template, parse_layer,
};
use game_content::{
    blocks::{FluidRenewal, FluidRule},
    modes::ModeTable,
    pack::OnDeath,
    worldgen::WorldgenSettings,
};
use game_voxel::BlockRegistry;
use game_worldgen::GENERATOR_VERSION;
use serde::{Deserialize, Serialize};

use super::{PackWorldgen, WorldgenFragmentText};

/// Version of the `world.ron` format this build writes and reads. Version 3 (ADR 0039) adds
/// `game_pack`: the world records the game it was made with. Versions 1 and 2 are
/// worlds made before the engine/game split (their game blocks had `mossholm:` keys, which no
/// pack defines any more): refused by their own [`Mismatch::BeforeTheSplit`], never migrated (ADR
/// 0039). Any other version is [`Mismatch::FormatVersion`].
pub const WORLD_FORMAT_VERSION: u32 = 3;

/// The formats of the worlds made before the engine/game split (ADR 0039).
const BEFORE_THE_SPLIT: [u32; 2] = [1, 2];

/// Prefix of [`snapshot_hash`]: the algorithm is part of the value, so a later switch (to the
/// BLAKE3 content hash of ADR 0012, say) cannot be mistaken for an edit.
const HASH_PREFIX: &str = "fnv1a64:";

/// Contents of `world.ron`. Every field is required and unknown keys are refused.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldMeta {
    /// [`WORLD_FORMAT_VERSION`] of the build that created it.
    pub version: u32,
    /// The name the menus show: the player's text for a world made from the menu
    /// (`world::store`, `validate_display_name`), its folder's name for one a server created.
    /// Read as is: a list shows a hand-edited one through `display_name_or`.
    pub name: String,
    /// Creation date, UTC, `YYYY-MM-DDTHH:MM:SSZ`. Information only.
    pub created_utc: String,
    /// The world seed. Never logged above `debug`: it reveals the whole world.
    pub seed: u64,
    /// Whether the capabilities flagged `cheat` (flying, teleporting...) count in this world,
    /// for everyone, the host included (ADR 0031). Chosen at creation, never changed.
    pub allow_cheats: bool,
    /// What becomes of the stacks a player holds when they die (ADR 0091). Chosen at creation, never
    /// changed. Left out by worlds made before it: they stay with the player.
    #[serde(default)]
    pub on_death: OnDeath,
    /// The mode its players start in (ADR 0099), `pack:name`. Chosen at creation, never changed. `None` for a world
    /// made before them, or whose packs had none: [`Self::mode_among`].
    #[serde(default)]
    pub mode: Option<String>,
    /// The game pack this world was made with (ADR 0039): the server loads it, the engine
    /// pack and the packs it depends on, and refuses to open the world with another game.
    pub game_pack: String,
    /// The add-on packs this world plays with, by id (ADR 0072): loaded with its game and all
    /// they depend on. The one field a person may edit while the world is closed: a pack added
    /// brings its blocks, never land (the world generates from its snapshot); one taken out, or no
    /// longer installed, leaves its blocks missing (ADR 0037). One renamed since is found by its
    /// `former_ids`, as `game_pack` is. Left out by worlds made before it: none.
    #[serde(default)]
    pub packs: BTreeSet<String>,
    /// [`GENERATOR_VERSION`] of the build that created it.
    pub worldgen_algorithm: u32,
    /// [`snapshot_hash_with`] of `worldgen`, `worldgen_fragments` and `fluid_spread`.
    pub worldgen_hash: String,
    /// The content pack's `worldgen.ron` at creation, verbatim (comments included): the
    /// settings this world generates with, whatever the pack says later. Text rather than the
    /// parsed settings, so that no float goes through a write and a read.
    pub worldgen: String,
    /// The packs' `world/worldgen/` fragments at creation, verbatim, in load order: merged into
    /// `worldgen` to generate; a mod installed later is not among them, so
    /// it never changes this world's generation. Left out by worlds made before them: none.
    #[serde(default)]
    pub worldgen_fragments: Vec<WorldgenFragmentText>,
    /// How each fluid of the packs spread at creation, by block type name (ADR 0047): the
    /// generator lays fluid that already rests, so a pack that changes how one spreads must not
    /// change the chunks still to come. Left out by worlds made before it: none has a course.
    #[serde(default)]
    pub fluid_spread: BTreeMap<String, RecordedSpread>,
}

/// What the generator reads of how a fluid spreads.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedSpread {
    pub drop_off: u8,
    pub renewable: Option<FluidRenewal>,
}

/// Why a `world.ron` text could not be read.
#[derive(Debug)]
pub(super) enum ReadError {
    /// A format version this build does not read.
    Format(u32),
    /// A world made before the engine/game split (format 1 or 2).
    BeforeTheSplit(u32),
    /// Not a valid file of its version (with line and column).
    Invalid(ConfigError),
}

/// Only the format version, read before the rest so that another format is refused by its
/// version, not by its first unknown field. Unknown keys are ignored here.
#[derive(Deserialize)]
struct FormatProbe {
    version: u32,
}

/// Why an existing world does not open with this configuration and build. Each one says what
/// the world has and what was asked.
#[derive(Clone, PartialEq, Debug)]
pub enum Mismatch {
    /// `world.ron` has another format version (a newer build made it).
    FormatVersion { found: u32 },
    /// The world was made before the engine/game split (ADR 0039): its blocks belong to no
    /// pack any more. It can only be deleted.
    BeforeTheSplit { version: u32 },
    /// The world was made with another game pack than the one loaded.
    GamePack { world: String, loaded: String },
    /// The settings ask for other add-on packs than the world's (ADR 0072).
    Packs {
        world: BTreeSet<String>,
        loaded: BTreeSet<String>,
    },
    /// A newer build's generator made the world. (An older one's opens with a person's consent:
    /// `opening/new_land.rs`.)
    Algorithm { found: u32 },
    /// The snapshot does not match its recorded hash: `world.ron` was edited.
    SnapshotHash { stored: String, computed: String },
    /// The snapshot no longer loads with this build's content (a block it names is gone, a
    /// key was renamed).
    SnapshotInvalid { message: String },
    /// The worldgen fragments the world was made with no longer load: the
    /// packs that wrote them are gone or changed their blocks. Reinstalling them opens it.
    WorldFragments { packs: Vec<String>, message: String },
    /// The loaded packs' worldgen fragments do not merge, so no new world can be made with
    /// them (an existing world never reads them).
    PackFragments { message: String },
    /// The generator refuses the packs' merged settings (a land past the world's height), so no
    /// new world can be made with them.
    PackWorldgen { message: String },
    /// A seed set by the configuration (not the default) differs from the world's. `Display`
    /// shows only the requested one.
    Seed {
        world: u64,
        requested: u64,
        origin: ConfigOrigin,
    },
    /// `allow_cheats` set by the configuration (not the default) differs from the world's:
    /// an operator who asked for no cheats never opens a world that allows them unawares.
    Cheats {
        world: bool,
        requested: bool,
        origin: ConfigOrigin,
    },
    /// `on_death` set by the configuration differs from the world's: nobody loses what they hold in a
    /// world whose operator asked that they keep it.
    OnDeath {
        world: OnDeath,
        requested: OnDeath,
        origin: ConfigOrigin,
    },
    /// `mode` set by the configuration is not the world's, nor another name of it.
    Mode {
        world: Option<String>,
        requested: String,
        origin: ConfigOrigin,
    },
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FormatVersion { found } => write!(
                f,
                "format version: world.ron has {found}, this build reads {WORLD_FORMAT_VERSION} \
                 only (open it with a newer build)"
            ),
            Self::BeforeTheSplit { version } => write!(
                f,
                "made before the engine and game split (world.ron format {version}): its blocks \
                 belong to no pack any more, so it cannot be opened; delete it"
            ),
            Self::GamePack { world, loaded } => write!(
                f,
                "game pack: this world was made with `{world}`, `{loaded}` is loaded (open it \
                 with a content folder where `{world}` is installed; an empty `game_pack` in \
                 server.ron follows the world)"
            ),
            Self::Packs { world, loaded } => write!(
                f,
                "packs: this world plays with {}, the settings ask for {} (without `packs` in \
                 server.ron, the world's own are loaded; to give this world another pack or take \
                 one out, edit `packs` in its world.ron while it is closed)",
                pack_list(world),
                pack_list(loaded)
            ),
            Self::Algorithm { found } => write!(
                f,
                "world generator: this world's land was made by its version {found}, this build has \
                 version {GENERATOR_VERSION} (open it with that newer build)"
            ),
            Self::SnapshotHash { stored, computed } => write!(
                f,
                "worldgen snapshot: its hash is {computed}, world.ron records {stored} (world.ron \
                 was edited: restore it)"
            ),
            Self::SnapshotInvalid { message } => write!(
                f,
                "worldgen snapshot: it no longer loads with this build's content: {message}"
            ),
            Self::WorldFragments { packs, message } => write!(
                f,
                "worldgen fragments of {}: they no longer load (install those packs again, \
                 and keep them in the `packs` of its world.ron): {message}",
                packs.join(", ")
            ),
            Self::PackFragments { message } => write!(
                f,
                "the content packs' worldgen fragments do not merge, so no new world can be \
                 made: {message}"
            ),
            Self::PackWorldgen { message } => write!(
                f,
                "the content packs' world generator settings make no world, so no new world can \
                 be made: {message}"
            ),
            // Never the world's seed: it reveals the whole world (`debug` level only), and
            // whoever set the other one already knows it.
            Self::Seed {
                world: _,
                requested,
                origin,
            } => write!(
                f,
                "seed: {origin} asks for {requested}, which is not this world's seed"
            ),
            Self::Cheats {
                world,
                requested,
                origin,
            } => write!(
                f,
                "allow_cheats: {origin} asks for {requested}, this world allows cheats: {world} \
                 (chosen once, when a world is created; worlds made before the setting allow \
                 them)"
            ),
            Self::OnDeath {
                world,
                requested,
                origin,
            } => write!(
                f,
                "on_death: {origin} asks for {requested:?}, this world has {world:?} (chosen \
                 once, when a world is created; worlds made before the setting have Keep)"
            ),
            Self::Mode {
                world,
                requested,
                origin,
            } => write!(
                f,
                "mode: {origin} asks for `{requested}`, the players of this world start in {} (chosen \
                 once, when a world is created; a player's own changes with /mode)",
                world
                    .as_ref()
                    .map_or_else(|| "no mode".to_owned(), |world| format!("`{world}`"))
            ),
        }
    }
}

/// `a, b`, or words for none.
fn pack_list(packs: &BTreeSet<String>) -> String {
    if packs.is_empty() {
        return "no add-on pack".to_owned();
    }
    let names: Vec<String> = packs.iter().map(|pack| format!("`{pack}`")).collect();
    names.join(", ")
}

impl WorldMeta {
    /// The settings of a world created now from `seed` and the pack's `worldgen.ron` text, its
    /// fluids left out ([`Self::spreading`]) and without add-on packs ([`Self::playing_with`]).
    pub fn new(
        name: &str,
        seed: u64,
        allow_cheats: bool,
        game_pack: &str,
        worldgen: &str,
        fragments: &[WorldgenFragmentText],
        created_utc: String,
    ) -> Self {
        Self {
            version: WORLD_FORMAT_VERSION,
            name: name.to_owned(),
            created_utc,
            seed,
            allow_cheats,
            on_death: OnDeath::Keep,
            mode: None,
            game_pack: game_pack.to_owned(),
            packs: BTreeSet::new(),
            worldgen_algorithm: GENERATOR_VERSION,
            worldgen_hash: snapshot_hash_with(worldgen, fragments, &BTreeMap::new()),
            worldgen: worldgen.to_owned(),
            worldgen_fragments: fragments.to_vec(),
            fluid_spread: BTreeMap::new(),
        }
    }

    /// The same, with the add-on packs it plays with.
    #[must_use]
    pub fn playing_with(mut self, add_ons: &BTreeSet<String>) -> Self {
        self.packs.clone_from(add_ons);
        self
    }

    /// The same, with what becomes of the stacks of who dies.
    #[must_use]
    pub fn on_death(mut self, on_death: OnDeath) -> Self {
        self.on_death = on_death;
        self
    }

    /// The same, with the mode its players start in.
    #[must_use]
    pub fn in_mode(mut self, mode: Option<String>) -> Self {
        self.mode = mode;
        self
    }

    /// The number among `modes` of the one its players start in: the one it names, else, for a world that names
    /// none or one that is not there any more, the one that is nearest to how it was played.
    #[must_use]
    pub fn mode_among(&self, modes: &ModeTable) -> Option<u8> {
        first_mode(self.mode.as_deref(), self.allow_cheats, modes)
    }

    /// The same, recording how the packs' `fluids` spread.
    #[must_use]
    pub fn spreading(mut self, fluids: &BTreeMap<String, FluidRule>) -> Self {
        let recorded = |rule: &FluidRule| RecordedSpread {
            drop_off: rule.spread.drop_off,
            renewable: rule.spread.renewable,
        };
        self.fluid_spread = fluids
            .iter()
            .map(|(name, rule)| (name.clone(), recorded(rule)))
            .collect();
        self.worldgen_hash =
            snapshot_hash_with(&self.worldgen, &self.worldgen_fragments, &self.fluid_spread);
        self
    }

    /// The packs' `fluids` as this world's generator reads them: spreading as they did when it
    /// was made.
    #[must_use]
    pub fn fluids_as_made(
        &self,
        mut fluids: BTreeMap<String, FluidRule>,
    ) -> BTreeMap<String, FluidRule> {
        for (name, recorded) in &self.fluid_spread {
            if let Some(rule) = fluids.get_mut(name) {
                rule.spread.drop_off = recorded.drop_off;
                rule.spread.renewable = recorded.renewable;
            }
        }
        fluids
    }

    /// The text of `world.ron`, each field under a comment. The snapshot is one RON string
    /// (newlines escaped), so the file has a fixed shape whatever the pack's file looks like.
    pub fn render(&self) -> Result<String, ConfigErrors> {
        Template::new(
            "World settings (ADR 0020), written once when this world was created and checked at\n\
             every start. Do not edit it, but for `packs`: the world keeps generating with these,\n\
             and a server configured with another seed, another game or other packs refuses to\n\
             open it rather than change it.",
        )
        .field("version", "Format version of this file.", &self.version)
        .field(
            "name",
            "The world's name, as the menus show it.",
            &self.name,
        )
        .field("created_utc", "Creation date (UTC).", &self.created_utc)
        .field("seed", "World seed.", &self.seed)
        .field(
            "allow_cheats",
            "Whether cheats (flying, teleporting, noclip...) are allowed in this world, for\n\
             everyone, the host included. Chosen when the world was created.",
            &self.allow_cheats,
        )
        .field(
            "on_death",
            "What becomes of the stacks a player holds when they die: Keep, or Drop (they lie\n\
             where the player died). Chosen when the world was created.",
            &self.on_death,
        )
        .field(
            "mode",
            "The mode players start in, a file of a pack's rules/modes/; None for the packs' own first.\n\
             Chosen when the world was created: a player's own changes with /mode.",
            &self.mode,
        )
        .field(
            "game_pack",
            "The game pack this world was made with.",
            &self.game_pack,
        )
        .field(
            "packs",
            "The packs added to the game in this world, by id. This line may be edited while the\n\
             world is closed. A pack added brings its blocks, never new land. Before taking one\n\
             out, know that the blocks it gave are then missing: the world opens only once their\n\
             removal is agreed to, after a backup.",
            &self.packs,
        )
        .field(
            "worldgen_algorithm",
            "Version of the world generator's code that made this world.",
            &self.worldgen_algorithm,
        )
        .field(
            "worldgen_hash",
            "Hash of worldgen, worldgen_fragments and fluid_spread below: an edit of the snapshot\n\
             is detected.",
            &self.worldgen_hash,
        )
        .field(
            "worldgen",
            "The game pack's worldgen.ron when this world was created, verbatim.",
            &self.worldgen,
        )
        .field(
            "worldgen_fragments",
            "The packs' worldgen fragments when this world was created, verbatim, merged into\n\
             worldgen in this order.",
            &self.worldgen_fragments,
        )
        .field(
            "fluid_spread",
            "How the packs' fluids spread when this world was created: new land is laid at rest\n\
             under these rules.",
            &self.fluid_spread,
        )
        .finish()
    }

    /// Parses a `world.ron` of the current format; `path` only names the file in errors (with
    /// line and column).
    pub fn parse(text: &str, path: &str) -> Result<Self, ConfigError> {
        parse_layer(text, path)
    }

    /// Reads a `world.ron` of the current format; one made before the engine/game split, or
    /// of another format, is told apart by its version alone.
    pub(super) fn read(text: &str, path: &str) -> Result<Self, ReadError> {
        match format_version(text, path).map_err(ReadError::Invalid)? {
            WORLD_FORMAT_VERSION => Self::parse(text, path).map_err(ReadError::Invalid),
            found if BEFORE_THE_SPLIT.contains(&found) => Err(ReadError::BeforeTheSplit(found)),
            found => Err(ReadError::Format(found)),
        }
    }

    /// Why this build cannot go on with this world, if it cannot: a newer version of the generator
    /// made it. The world list asks it too, before a world is opened.
    pub(crate) fn algorithm_mismatch(&self) -> Option<Mismatch> {
        (self.worldgen_algorithm > GENERATOR_VERSION).then_some(Mismatch::Algorithm {
            found: self.worldgen_algorithm,
        })
    }

    /// Checks this world against what the configuration asks for and what this build can do,
    /// listing every mismatch. `Ok` gives the settings to generate with: the snapshot, parsed
    /// and validated against `registry`.
    ///
    /// A seed at its code default is not a request: only a seed set by a file or a variable
    /// must match. The pack's own settings are never compared: a world keeps the land it was
    /// made with, whatever the pack became.
    pub fn check(
        &self,
        seed: &Sourced<u64>,
        allow_cheats: &Sourced<bool>,
        on_death: &Sourced<Option<OnDeath>>,
        mode: &Sourced<Option<String>>,
        pack: &PackWorldgen,
        registry: &BlockRegistry,
    ) -> Result<WorldgenSettings, Vec<Mismatch>> {
        let mut mismatches = Vec::new();
        // A pack renamed since is the same pack.
        let today = |id: &String| pack.packs.former.today(id).to_owned();
        let (game, packs): (String, BTreeSet<String>) = (
            today(&self.game_pack),
            self.packs.iter().map(today).collect(),
        );
        if game != pack.pack {
            mismatches.push(Mismatch::GamePack {
                world: game,
                loaded: pack.pack.clone(),
            });
        } else if packs != pack.packs.add_ons {
            mismatches.push(Mismatch::Packs {
                world: packs,
                loaded: pack.packs.add_ons.clone(),
            });
        }
        let computed =
            snapshot_hash_with(&self.worldgen, &self.worldgen_fragments, &self.fluid_spread);
        if computed != self.worldgen_hash {
            mismatches.push(Mismatch::SnapshotHash {
                stored: self.worldgen_hash.clone(),
                computed,
            });
        }
        mismatches.extend(self.algorithm_mismatch());
        if seed.origin != ConfigOrigin::Default && seed.value != self.seed {
            mismatches.push(Mismatch::Seed {
                world: self.seed,
                requested: seed.value,
                origin: seed.origin.clone(),
            });
        }
        if allow_cheats.origin != ConfigOrigin::Default && allow_cheats.value != self.allow_cheats {
            mismatches.push(Mismatch::Cheats {
                world: self.allow_cheats,
                requested: allow_cheats.value,
                origin: allow_cheats.origin.clone(),
            });
        }
        if let Some(requested) = on_death.value
            && on_death.origin != ConfigOrigin::Default
            && requested != self.on_death
        {
            mismatches.push(Mismatch::OnDeath {
                world: self.on_death,
                requested,
                origin: on_death.origin.clone(),
            });
        }
        if let Some(requested) = &mode.value
            && mode.origin != ConfigOrigin::Default
        {
            let named = (self.mode.as_deref()).map(|mode| pack.packs.former.renamed(mode));
            let own = first_mode(named.as_deref(), self.allow_cheats, &pack.content.modes);
            if own.is_none() || pack.content.modes.named(requested) != own {
                mismatches.push(Mismatch::Mode {
                    world: (own.and_then(|own| pack.content.modes.get(own)))
                        .map(|(name, _)| name.to_owned()),
                    requested: requested.clone(),
                    origin: mode.origin.clone(),
                });
            }
        }
        let settings = match game_content::worldgen::load_worldgen(&self.worldgen, registry) {
            Ok(settings) => Some(settings),
            Err(e) => {
                mismatches.push(Mismatch::SnapshotInvalid {
                    message: e.to_string(),
                });
                None
            }
        };
        // Its own fragments merged: the pack's are never compared, so a
        // mod installed or removed since changes nothing here.
        let settings = settings.and_then(|settings| {
            let sources: Vec<game_content::worldgen::FragmentSource<'_>> = self
                .worldgen_fragments
                .iter()
                .map(|f| game_content::worldgen::FragmentSource {
                    pack: &f.pack,
                    file: &f.file,
                    text: &f.text,
                })
                .collect();
            if sources.is_empty() {
                return Some(settings);
            }
            match game_content::worldgen::merge_worldgen(&settings, &sources, registry) {
                Ok(merged) => Some(merged),
                Err(e) => {
                    let mut packs: Vec<String> = self
                        .worldgen_fragments
                        .iter()
                        .map(|f| f.pack.clone())
                        .collect();
                    packs.dedup();
                    mismatches.push(Mismatch::WorldFragments {
                        packs,
                        message: e.to_string(),
                    });
                    None
                }
            }
        });
        match settings {
            Some(settings) if mismatches.is_empty() => Ok(settings),
            _ => Err(mismatches),
        }
    }
}

/// [`WorldMeta::mode_among`], of a world that names `mode`.
fn first_mode(mode: Option<&str>, cheats: bool, modes: &ModeTable) -> Option<u8> {
    mode.and_then(|mode| modes.number(mode))
        .or_else(|| modes.of_unnamed_world(cheats))
}

/// The `version` field of a `world.ron` text, whatever its other fields.
fn format_version(text: &str, path: &str) -> Result<u32, ConfigError> {
    parse_layer::<FormatProbe>(text, path).map(|probe| probe.version)
}

/// Hash of a `worldgen.ron` text: `fnv1a64:` and 16 hex digits. Detects edits and accidents,
/// not tampering (nothing secret depends on it). Stable: written here, like the goldens'
/// hash of `game_worldgen`, never `std`'s `DefaultHasher`.
pub fn snapshot_hash(text: &str) -> String {
    format!("{HASH_PREFIX}{:016x}", fnv1a64(text.as_bytes()))
}

/// [`snapshot_hash`] of a `worldgen.ron` text, its fragments and its fluids'
/// spread: of the text alone when there is neither (so a world made before them keeps its
/// hash), else of the text then each fragment's pack, file and text, then each fluid's name and
/// numbers, separated by NUL bytes.
pub fn snapshot_hash_with(
    text: &str,
    fragments: &[WorldgenFragmentText],
    fluid_spread: &BTreeMap<String, RecordedSpread>,
) -> String {
    let mut all = text.to_owned();
    for fragment in fragments {
        for part in [&fragment.pack, &fragment.file, &fragment.text] {
            all.push('\0');
            all.push_str(part);
        }
    }
    for (
        name,
        RecordedSpread {
            drop_off,
            renewable,
        },
    ) in fluid_spread
    {
        let renewable = renewable.map(|r| (r.sources, r.needs_support));
        let (sources, needs_support) = renewable.unwrap_or_default();
        // No source forms from none: 0 stands for "not renewable".
        all.push_str(&format!("\0{name}\0{drop_off}\0{sources}\0{needs_support}"));
    }
    snapshot_hash(&all)
}

/// FNV-1a, 64 bits (offset basis and prime of the reference).
pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// Now, UTC, as [`format_utc`] writes it. A clock before 1970 reads as 1970.
pub(crate) fn utc_now() -> String {
    format_utc(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    )
}

/// `YYYY-MM-DDTHH:MM:SSZ` (ISO 8601, UTC) of a Unix time in seconds. No date crate for one
/// line of information: the civil date comes from Howard Hinnant's `civil_from_days`.
pub(super) fn format_utc(unix_seconds: u64) -> String {
    let (days, seconds) = (unix_seconds / 86_400, unix_seconds % 86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    )
}

/// `(year, month, day)` of a count of days since 1970-01-01 (proleptic Gregorian calendar).
/// Eras of 400 years (146,097 days) starting on March 1st, so the leap day ends a year.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    // Days since 0000-03-01.
    let z = days + 719_468;
    let era = z / 146_097;
    // Day of the era, 0 to 146,096; year of the era, 0 to 399.
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    // Day of the year starting on March 1st, 0 to 365; its month from March, 0 to 11.
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = era * 400 + yoe + u64::from(month <= 2);
    (year, month, day)
}
