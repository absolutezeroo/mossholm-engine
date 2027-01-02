//! `pack.ron`: what a pack is, which version, and what it needs.

use std::collections::BTreeSet;

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::renamed::{FormerNames, MAX_FORMER_NAMES, NameKind};
use crate::{ContentError, ParseError, parse_ron_with};

/// Id of the engine pack, the game's name (`core` before; ADR 0039). It defines
/// `mossholm:air` and the engine's built-ins.
pub const ENGINE_PACK_ID: &str = "mossholm";

/// The `api_version`s a pack may be written for: 1, until the scripts' host API exists (ADR
/// 0013). A break of that API adds a number, and drops an old one once this build no longer runs
/// what was written for it.
pub const SUPPORTED_API_VERSIONS: &[u32] = &[1];

/// Longest `title`, in characters: it is the label of a tab.
const MAX_TITLE: usize = 24;

/// Contents of `pack.ron`.
///
/// ```ron
/// (
///     id: "my_mod",
///     version: "1.2.0",
///     api_version: 1,
///     depends: [(id: "mossholm", version: "^0.1")],
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    /// Also the namespace of everything the pack defines (`id:thing`).
    pub id: String,
    /// The pack's own version, as `major.minor.patch`.
    pub version: Version,
    /// Version of the host API scripts are written against, distinct from `PROTOCOL_VERSION`: one
    /// of [`SUPPORTED_API_VERSIONS`], in a pack without scripts too.
    pub api_version: u32,
    /// The version of the shape of what this pack's scripts keep, raised when it changes:
    /// `storage.on_upgrade` then brings a world's data to it. 0 for a pack that says none.
    #[serde(default)]
    pub data_version: u32,
    /// Whether this pack's scripts know that a world has other lands than its main one (ADR 0109): a place then says its `realm`, and
    /// a script that keeps something by its place keeps it with that. Without it they hear of the main land alone: nothing they do
    /// nor protect is elsewhere, and a block that names one of their scripts is placed nowhere else.
    #[serde(default)]
    pub realms: bool,
    /// The packs it needs, each in a range of versions.
    #[serde(default)]
    pub depends: Vec<Dependency>,
    /// Ids this pack had before (ADR 0033): every block `id:path` of the pack also
    /// claims `former:path` as a block alias, so a world's rows written under a former id
    /// resolve to it. Never the pack's own id.
    #[serde(default)]
    pub former_ids: Vec<String>,
    /// The names that what this pack brings had before, so that the worlds there are keep it (a stack in a container, a creature
    /// in a field) under the name it has today. What its `former_ids` changed needs no line here, nor
    /// the item that a block makes: that block's `aliases` say it.
    #[serde(default)]
    pub former_names: FormerNames,
    /// Whether this pack is a game (ADR 0039 amendment): the pack a world is made with, whose
    /// `worldgen.ron` generates it. Never the engine's own name for a game: data says it.
    #[serde(default)]
    pub game: bool,
    /// A game pack's player character: the stem of a file in its `player/characters/` folder
    /// (`player` is `player/characters/player.ron`), never named by engine code.
    #[serde(default)]
    pub player_character: Option<String>,
    /// A game pack's body for its players: the stem of a file in its `bodies/` folder (`player` is
    /// `bodies/player.ron`, ADR 0055); the engine's own without.
    #[serde(default)]
    pub player_body: Option<String>,
    /// A game pack's screen of a player's inventory (ADR 0071): the stem of a file in its
    /// `screens/` folder (`inventory` is `screens/inventory.ron`); none without.
    #[serde(default)]
    pub inventory_screen: Option<String>,
    /// A game pack's sky for its worlds (ADR 0080): the stem of a file in its `world/skies/` folder (`day`
    /// is `world/skies/day.ron`), which gives the day its length and names the weathers; without, it is
    /// noon for ever under a plain sky.
    #[serde(default)]
    pub world_sky: Option<String>,
    /// The mode a game pack proposes for its new worlds (ADR 0099): the stem of a file in its `rules/modes/` folder
    /// (`survival` is `rules/modes/survival.ron`); without, players pay for everything and nothing spares them.
    #[serde(default)]
    pub first_mode: Option<String>,
    /// The pack's name as players read it (its page in the options); its id in words without.
    #[serde(default)]
    pub title: Option<String>,
    /// What a game pack proposes for the stacks a player holds when they die, in the worlds made with
    /// it (ADR 0091): `Keep` (without) or `Drop`. Whoever makes a world may choose the other one.
    #[serde(default)]
    pub on_death: Option<OnDeath>,
}

/// What becomes of the stacks a player holds when they die. A world says it once, when it is made.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum OnDeath {
    /// They stay with the player.
    #[default]
    Keep,
    /// They lie in the world, where the player died.
    Drop,
}

/// A hard dependency on another pack, within a semver range.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    /// The id of the pack needed.
    pub id: String,
    /// The versions that fit, `^0.1` for any 0.1.x.
    pub version: VersionReq,
}

/// Parses `pack.ron`. Syntax, types, missing and unknown fields and bad semver are reported
/// here, with their position; the id rules are checked by [`crate::blocks::validate`].
pub fn parse_manifest(src: &str) -> Result<PackManifest, ParseError> {
    // implicit_some: the file writes `player_character: "player"`, not `Some("player")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, src)
}

/// `[a-z0-9_]+`: exactly what a namespace may be in a block name.
pub fn is_valid_pack_id(id: &str) -> bool {
    // The block-name rule's own part check, so a valid pack id always makes valid `id:path`
    // names.
    game_voxel::registry::is_valid_name_part(id)
}

impl PackManifest {
    /// The pack's name as players read it: `title`, else its id in words (`my_mod` is
    /// `My mod`).
    #[must_use]
    pub fn display_name(&self) -> String {
        if let Some(title) = &self.title {
            return title.clone();
        }
        let words = self.id.replace('_', " ");
        let mut chars = words.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().chain(chars).collect())
            .unwrap_or_default()
    }

    /// The file of its player character in its `player/characters/` folder (`player.ron`), `None` when it
    /// names none. A name that is no file stem is an error, so never a path.
    pub fn character_file(&self) -> Result<Option<String>, ContentError> {
        match &self.player_character {
            None => Ok(None),
            Some(name) if self.game && is_valid_pack_id(name) => Ok(Some(format!("{name}.ron"))),
            Some(name) => Err(ContentError::PlayerCharacter {
                pack: self.id.clone(),
                name: name.clone(),
            }),
        }
    }

    /// Adds every rule this manifest breaks to `errors`.
    pub fn check(&self, errors: &mut Vec<ContentError>) {
        if !is_valid_pack_id(&self.id) {
            errors.push(ContentError::InvalidPackId(self.id.clone()));
        }
        if !SUPPORTED_API_VERSIONS.contains(&self.api_version) {
            errors.push(ContentError::ApiVersion {
                pack: self.id.clone(),
                found: self.api_version,
            });
        }
        for dep in &self.depends {
            if !is_valid_pack_id(&dep.id) {
                errors.push(ContentError::InvalidDependencyId(dep.id.clone()));
            }
        }
        for former in &self.former_ids {
            if !is_valid_pack_id(former) || *former == self.id {
                errors.push(ContentError::InvalidPackId(former.clone()));
            }
        }
        self.check_former_names(errors);
        if let Some(title) = &self.title
            && (!(1..=MAX_TITLE).contains(&title.chars().count())
                || title.chars().any(char::is_control))
        {
            errors.push(ContentError::PackTitle(self.id.clone()));
        }
        errors.extend(self.character_file().err());
        if let Some(name) = &self.player_body
            && !(self.game && is_valid_pack_id(name))
        {
            errors.push(ContentError::PlayerBody {
                pack: self.id.clone(),
                name: name.clone(),
            });
        }
        if let Some(name) = &self.inventory_screen
            && !(self.game && is_valid_pack_id(name))
        {
            errors.push(ContentError::InventoryScreen {
                pack: self.id.clone(),
                name: name.clone(),
            });
        }
        if let Some(name) = &self.world_sky
            && !(self.game && is_valid_pack_id(name))
        {
            errors.push(ContentError::WorldSky {
                pack: self.id.clone(),
                name: name.clone(),
            });
        }
        if let Some(name) = &self.first_mode
            && !(self.game && is_valid_pack_id(name))
        {
            errors.push(ContentError::FirstMode {
                pack: self.id.clone(),
                name: name.clone(),
            });
        }
        if self.on_death.is_some() && !self.game {
            errors.push(ContentError::OnDeath(self.id.clone()));
        }
    }

    /// That its former names are names, and not too many: what they are names of is judged with all the packs.
    fn check_former_names(&self, errors: &mut Vec<ContentError>) {
        let refused = |kind: NameKind, former: &str, message: String| ContentError::FormerName {
            pack: self.id.clone(),
            field: kind.field(),
            former: former.to_owned(),
            message,
        };
        let mut left = MAX_FORMER_NAMES;
        for kind in NameKind::ALL {
            let names = self.former_names.of(kind);
            for (former, today) in names.iter().take(left) {
                for name in [former, today] {
                    if !is_valid_pack_id(name) && !game_voxel::registry::is_valid_name(name) {
                        errors.push(refused(kind, former, format!("`{name}` is no name")));
                    }
                }
            }
            let Some(rest) = left.checked_sub(names.len()) else {
                let message = format!("more than {MAX_FORMER_NAMES} former names in one pack");
                errors.push(refused(kind, "...", message));
                return;
            };
            left = rest;
        }
    }
}

/// The ids of the engine pack, of `roots` and of every pack they depend on, directly or not. A
/// dependency absent from `manifests` is in it: [`load_packs`](crate::blocks::load_packs) reports it.
#[must_use]
pub fn pack_set<'a>(
    manifests: &[PackManifest],
    roots: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut todo = vec![ENGINE_PACK_ID.to_owned()];
    todo.extend(roots.into_iter().map(str::to_owned));
    while let Some(id) = todo.pop() {
        if let Some(manifest) = manifests.iter().find(|manifest| manifest.id == id)
            && !set.contains(&id)
        {
            todo.extend(manifest.depends.iter().map(|dep| dep.id.clone()));
        }
        set.insert(id);
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a game pack names its player character, by a file stem (ADR 0039 amendment).
    #[test]
    fn a_game_pack_names_its_player_character() {
        let check = |src: &str| {
            let mut errors = Vec::new();
            parse_manifest(src).unwrap().check(&mut errors);
            errors
        };
        let game = r#"(id: "survival", version: "1.0.0", api_version: 1, game: true,
                       player_character: "player")"#;
        assert_eq!(
            parse_manifest(game).unwrap().character_file(),
            Ok(Some("player.ron".to_owned()))
        );
        let faceless = r#"(id: "survival", version: "1.0.0", api_version: 1, game: true)"#;
        assert_eq!(parse_manifest(faceless).unwrap().character_file(), Ok(None));
        assert!(check(game).is_empty() && check(faceless).is_empty());
        let refused = |pack: &str, name: &str| ContentError::PlayerCharacter {
            pack: pack.into(),
            name: name.into(),
        };
        assert_eq!(
            check(r#"(id: "addon", version: "1.0.0", api_version: 1, player_character: "elf")"#),
            [refused("addon", "elf")]
        );
        assert_eq!(
            check(
                r#"(id: "survival", version: "1.0.0", api_version: 1, game: true,
                    player_character: "../elf")"#
            ),
            [refused("survival", "../elf")]
        );
    }

    /// Only a game pack names its players' body, by a file stem (ADR 0055).
    #[test]
    fn a_game_pack_names_its_players_body() {
        let errors = |rest: &str| {
            let src = format!(r#"(id: "pack", version: "1.0.0", api_version: 1, {rest})"#);
            let mut errors = Vec::new();
            parse_manifest(&src).unwrap().check(&mut errors);
            errors
        };
        assert_eq!(errors(r#"game: true, player_body: "small""#), []);
        for (rest, name) in [
            (r#"player_body: "small""#, "small"),
            (r#"game: true, player_body: "../small""#, "../small"),
        ] {
            let refused = ContentError::PlayerBody {
                pack: "pack".into(),
                name: name.into(),
            };
            assert_eq!(errors(rest), [refused]);
        }
    }

    #[test]
    fn a_pack_is_shown_by_its_title_else_by_its_id() {
        let named = |title: &str| {
            let src = format!(r#"(id: "my_mod", version: "1.0.0", api_version: 1 {title})"#);
            let manifest = parse_manifest(&src).unwrap();
            let mut errors = Vec::new();
            manifest.check(&mut errors);
            (manifest.display_name(), errors)
        };
        assert_eq!(named(""), ("My mod".to_owned(), Vec::new()));
        assert_eq!(
            named(r#", title: "Big Mod""#),
            ("Big Mod".to_owned(), Vec::new())
        );
        for bad in ["", "a title far too long for a tab"] {
            let (_, errors) = named(&format!(r#", title: "{bad}""#));
            assert_eq!(errors, [ContentError::PackTitle("my_mod".to_owned())]);
        }
    }

    /// Failed before: any number was taken, so a pack written for another API loaded
    /// and failed later, or not at all.
    #[test]
    fn an_api_version_this_build_does_not_know_is_refused() {
        let check = |version: u32| {
            let src = format!(r#"(id: "my_mod", version: "1.0.0", api_version: {version})"#);
            let mut errors = Vec::new();
            parse_manifest(&src).unwrap().check(&mut errors);
            errors
        };
        for supported in SUPPORTED_API_VERSIONS {
            assert_eq!(check(*supported), []);
        }
        for found in [0, 2, u32::MAX] {
            let errors = check(found);
            let pack = "my_mod".to_owned();
            assert_eq!(errors, [ContentError::ApiVersion { pack, found }]);
            assert_eq!(
                errors[0].to_string(),
                format!(
                    "pack `my_mod` is written for `api_version: {found}`, and this build supports \
                     only [1]"
                )
            );
        }
    }

    #[test]
    fn parses_a_full_manifest() {
        let m = parse_manifest(
            r#"(id: "my_mod", version: "1.2.0", api_version: 3,
                depends: [(id: "mossholm", version: "^0.1")])"#,
        )
        .unwrap();
        assert_eq!(m.id, "my_mod");
        assert_eq!(m.version, Version::new(1, 2, 0));
        assert_eq!(m.api_version, 3);
        assert_eq!(m.depends.len(), 1);
        assert!(m.depends[0].version.matches(&Version::new(0, 1, 7)));
        assert!(!m.depends[0].version.matches(&Version::new(0, 2, 0)));
    }

    #[test]
    fn depends_defaults_to_empty() {
        let m = parse_manifest(r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#).unwrap();
        assert!(m.depends.is_empty());
    }

    #[test]
    fn missing_field_is_rejected() {
        let err = parse_manifest(r#"(id: "mossholm", version: "0.1.0")"#).unwrap_err();
        assert!(err.message.contains("api_version"), "{err}");
    }

    #[test]
    fn unknown_field_is_rejected_with_position() {
        let err =
            parse_manifest("(\n    id: \"core\",\n    version: \"0.1.0\",\n    api_versoin: 1,\n)")
                .unwrap_err();
        assert!(err.message.contains("api_versoin"), "{err}");
        assert_eq!(err.line, 4, "{err}");
    }

    #[test]
    fn bad_semver_is_rejected_with_position() {
        // Semver errors come through serde, so they carry the position of the bad string.
        for (src, line) in [
            ("(\n id: \"core\",\n version: \"1.0\",\n api_version: 1)", 3),
            (
                "(\n id: \"m\",\n version: \"1.0.0\",\n api_version: 1,\n depends: [(id: \"core\", version: \">>1\")])",
                5,
            ),
        ] {
            let err = parse_manifest(src).unwrap_err();
            assert_eq!(err.line, line, "{err}");
        }
    }

    #[test]
    fn pack_ids() {
        for ok in ["core", "my_mod", "mod2"] {
            assert!(is_valid_pack_id(ok), "{ok}");
        }
        for bad in ["", "Core", "my-mod", "a:b", "my mod"] {
            assert!(!is_valid_pack_id(bad), "{bad}");
        }
    }
}
