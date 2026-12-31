//! Reads the bodies of a set of packs (`bodies/<name>.ron`, ADR 0055), every error collected. What
//! `game_sim` makes of a body is checked there (`BodyMotion::of`): here, that each file says what
//! it means, within the ranges, and that what it is based on exists.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{
    Body, BodyAir, BodyCan, BodyClimb, BodyCling, BodyFall, BodyFeels, BodyFly, BodyGlide,
    BodyJump, BodyNoise, BodyNoises, BodyPosture, BodyPostures, BodySwim, BodyWalk, blocks,
    half_blocks,
};
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// Most bodies a set of packs may have: each is sent to every client and held by both sides.
pub const MAX_BODIES: usize = 1024;
/// Longest body file, in bytes: one that writes every field with a comment on each is under 8 KiB.
pub const MAX_BODY_FILE_BYTES: usize = 64 * 1024;

/// One pack's `bodies/` folder: the pack's own as messages show it (`content/my_mod`), and its
/// files, `(name in bodies/, contents)`.
#[derive(Clone, Copy, Debug)]
pub struct BodySource<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    pub files: &'a [(S, S)],
}

/// The bodies of a set of packs. The engine's own is not among them: it is what a body says
/// nothing of.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackBodies {
    /// Each with its name (`pack:stem`), sorted by it: the order both sides number them in.
    bodies: Vec<(String, Body)>,
    /// The one players get, by its place in `bodies`; the engine's without.
    players: Option<u16>,
}

/// Why a list of bodies is none (a snapshot's, from a server that may be hostile).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum PackBodiesError {
    #[error("{0} bodies, at most {MAX_BODIES}")]
    TooMany(usize),
    #[error("`{0}` is no name of a body")]
    Name(String),
    #[error("body `{0}` is not after the one before it")]
    Order(String),
    #[error("body `{name}`: {error}")]
    Range {
        name: String,
        error: super::BodyRangeError,
    },
    #[error("players have body {0}, which is not listed")]
    Players(u16),
}

impl PackBodies {
    /// These bodies if they are sorted, each named once and within its ranges, and the players'
    /// is one of them.
    pub fn new(bodies: Vec<(String, Body)>, players: Option<u16>) -> Result<Self, PackBodiesError> {
        if bodies.len() > MAX_BODIES {
            return Err(PackBodiesError::TooMany(bodies.len()));
        }
        let mut before: Option<&str> = None;
        for (name, body) in &bodies {
            if !game_voxel::registry::is_valid_name(name)
                || name.len() > game_voxel::registry::MAX_BLOCK_NAME_LEN
            {
                return Err(PackBodiesError::Name(name.clone()));
            }
            if before.is_some_and(|before| before >= name.as_str()) {
                return Err(PackBodiesError::Order(name.clone()));
            }
            if let Some(&error) = body.out_of_range().first() {
                return Err(PackBodiesError::Range {
                    name: name.clone(),
                    error,
                });
            }
            before = Some(name);
        }
        match players {
            Some(index) if usize::from(index) >= bodies.len() => {
                Err(PackBodiesError::Players(index))
            }
            _ => Ok(Self { bodies, players }),
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Body)> {
        self.bodies.iter().map(|(name, body)| (name.as_str(), body))
    }

    /// The place among [`Self::iter`] of the body players get; `None`: the engine's own.
    #[must_use]
    pub const fn players(&self) -> Option<u16> {
        self.players
    }
}

/// What `load_bodies` reads.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LoadedBodies {
    pub bodies: PackBodies,
    /// For the server alone.
    pub noises: BodyNoises,
}

/// `bodies/<name>.ron`. Every field may be left out: it is then what `based_on` says, or the
/// engine's own.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct BodyFile {
    /// Another body (`pack:name`), of this pack or of one it depends on: what it says holds here
    /// too, field by field, unless this file says otherwise.
    based_on: Option<String>,
    #[serde(rename = "width", deserialize_with = "half_blocks")]
    half_width: Option<i32>,
    #[serde(deserialize_with = "blocks")]
    height: Option<i32>,
    #[serde(deserialize_with = "blocks")]
    eyes: Option<i32>,
    #[serde(deserialize_with = "blocks")]
    reach: Option<i32>,
    postures: BodyPostures,
    walk: BodyWalk,
    air: BodyAir,
    jump: BodyJump,
    fall: BodyFall,
    swim: BodySwim,
    climb: BodyClimb,
    fly: BodyFly,
    glide: BodyGlide,
    feels: BodyFeels,
    can: BodyCan,
    cling: BodyCling,
    /// How far the creatures hear what it does.
    noise: BodyNoise,
}

/// `$over` where it says something, else `$under`: every field named, so a new one is not
/// forgotten.
macro_rules! over {
    ($type:ident { $($field:ident),* $(,)? }, $over:expr, $under:expr) => {{
        let ($type { $($field),* }, under) = ($over, $under);
        $type { $($field: $field.or(under.$field)),* }
    }};
}

impl Body {
    /// This body, with what it leaves out as `under` says it.
    #[must_use]
    pub fn over(self, under: Self) -> Self {
        let posture = |over: Option<BodyPosture>, under: Option<BodyPosture>| match (over, under) {
            (Some(over), Some(under)) => Some(over!(
                BodyPosture {
                    half_width,
                    height,
                    eyes
                },
                over,
                under
            )),
            (over, under) => over.or(under),
        };
        Self {
            half_width: self.half_width.or(under.half_width),
            height: self.height.or(under.height),
            eyes: self.eyes.or(under.eyes),
            reach: self.reach.or(under.reach),
            postures: BodyPostures {
                sneaking: posture(self.postures.sneaking, under.postures.sneaking),
                swimming: posture(self.postures.swimming, under.postures.swimming),
                flying: posture(self.postures.flying, under.postures.flying),
            },
            walk: over!(
                BodyWalk {
                    speed,
                    sprint,
                    sneak,
                    half_life_ms,
                    step_up,
                    step_down,
                    backward,
                    sideways,
                    stop_half_life_ms,
                    edge_guard,
                },
                self.walk,
                under.walk
            ),
            air: over!(
                BodyAir {
                    speed,
                    sprint,
                    sneak,
                    half_life_ms
                },
                self.air,
                under.air
            ),
            jump: over!(
                BodyJump {
                    height,
                    coyote_ms,
                    buffer_ms,
                    min_height,
                    sprint_boost
                },
                self.jump,
                under.jump
            ),
            fall: over!(
                BodyFall {
                    gravity,
                    falling,
                    max_speed
                },
                self.fall,
                under.fall
            ),
            swim: over!(
                BodySwim {
                    speed,
                    sprint,
                    rise,
                    current,
                    sink,
                    wade_depth,
                    ledge_reach,
                    ledge_kick,
                },
                self.swim,
                under.swim
            ),
            climb: over!(
                BodyClimb {
                    up,
                    down,
                    sideways,
                    sneak_down
                },
                self.climb,
                under.climb
            ),
            fly: over!(
                BodyFly {
                    speed,
                    sprint,
                    vertical,
                    half_life_ms
                },
                self.fly,
                under.fly
            ),
            glide: over!(
                BodyGlide {
                    speed,
                    fall,
                    half_life_ms
                },
                self.glide,
                under.glide
            ),
            feels: over!(
                BodyFeels {
                    slip,
                    bounce,
                    drag,
                    carries,
                    lift
                },
                self.feels,
                under.feels
            ),
            can: over!(
                BodyCan {
                    walk,
                    sprint,
                    sneak,
                    jump,
                    climb,
                    swim,
                    fly,
                    noclip,
                    glide,
                    cling
                },
                self.can,
                under.can
            ),
            cling: over!(BodyCling { speed, sprint }, self.cling, under.cling),
        }
    }
}

impl BodyNoise {
    /// This one, with what it leaves out as `under` says it.
    fn over(self, under: Self) -> Self {
        over!(BodyNoise { step, run, work }, self, under)
    }
}

/// A body as its own file says it.
struct Written {
    file: String,
    based_on: Option<String>,
    body: Body,
    noise: BodyNoise,
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Body {
        at: at.to_owned(),
        message,
    }
}

/// Every body of `packs`, each with what it is based on, and the one the game pack gives players
/// (`player_body`).
pub fn load_bodies<S: AsRef<str>>(packs: &[BodySource<'_, S>]) -> Result<LoadedBodies, LoadError> {
    let mut errors = Vec::new();
    let mut written: BTreeMap<String, Written> = BTreeMap::new();
    // Bodies whose file is there but is not read: what names them is not at fault.
    let mut broken: Vec<String> = Vec::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/bodies/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match read(&file, text, &name) {
                Ok((one, ranges)) => {
                    errors.extend(ranges);
                    if let Some(parent) = &one.based_on
                        && let Err(message) = reachable(pack.manifest, parent)
                    {
                        errors.push(problem(&one.file, message));
                    }
                    written.insert(name, one);
                }
                Err(error) => {
                    errors.push(error);
                    broken.push(name);
                }
            }
        }
    }
    for one in written.values() {
        if let Some(parent) = &one.based_on
            && !written.contains_key(parent)
            && !broken.contains(parent)
        {
            let message = format!("`based_on: \"{parent}\"`: no loaded pack has this body");
            errors.push(problem(&one.file, message));
        }
    }
    let mut bodies = Vec::with_capacity(written.len());
    let mut noises = BodyNoises::new();
    for name in written.keys() {
        match resolved(&written, name) {
            Ok((body, noise)) => {
                bodies.push((name.clone(), body));
                if noise != BodyNoise::default() {
                    noises.insert(name.clone(), noise);
                }
            }
            Err(error) => errors.push(error),
        }
    }
    let mut players = None;
    // Only a game pack names one, and a set of packs has one game (`PackManifest::check`).
    for pack in packs {
        let Some(stem) = &pack.manifest.player_body else {
            continue;
        };
        let name = format!("{}:{stem}", pack.manifest.id);
        players = written
            .keys()
            .position(|one| *one == name)
            .and_then(|index| u16::try_from(index).ok());
        if players.is_none() && !broken.contains(&name) {
            errors.push(problem(
                &format!("{}/pack.ron", pack.dir),
                format!("`player_body: \"{stem}\"`: the pack has no `bodies/{stem}.ron`"),
            ));
        }
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let bodies = PackBodies::new(bodies, players)
        .map_err(|error| LoadError::Invalid(vec![problem("bodies", error.to_string())]))?;
    Ok(LoadedBodies { bodies, noises })
}

/// The body `text` writes, and each of its values out of range.
fn read(file: &str, text: &str, name: &str) -> Result<(Written, Vec<ContentError>), ContentError> {
    if text.len() > MAX_BODY_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_BODY_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    if name.len() > game_voxel::registry::MAX_BLOCK_NAME_LEN {
        let message = format!(
            "the body's name `{name}` is {} bytes, at most {}",
            name.len(),
            game_voxel::registry::MAX_BLOCK_NAME_LEN
        );
        return Err(problem(file, message));
    }
    // implicit_some: a file writes `height: 1.8`, not `Some(1.8)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let BodyFile {
        based_on,
        half_width,
        height,
        eyes,
        reach,
        postures,
        walk,
        air,
        jump,
        fall,
        swim,
        climb,
        fly,
        glide,
        feels,
        can,
        cling,
        noise,
    } = parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })?;
    let body = Body {
        half_width,
        height,
        eyes,
        reach,
        postures,
        walk,
        air,
        jump,
        fall,
        swim,
        climb,
        fly,
        glide,
        feels,
        can,
        cling,
    };
    let ranges = body
        .out_of_range()
        .into_iter()
        .chain(noise.out_of_range())
        .map(|error| problem(file, error.to_string()))
        .collect();
    let written = Written {
        file: file.to_owned(),
        based_on,
        body,
        noise,
    };
    Ok((written, ranges))
}

/// Whether a file of `pack` may name `parent`: its own body, or one of a pack it depends on (so it
/// is there whatever else is installed).
fn reachable(pack: &PackManifest, parent: &str) -> Result<(), String> {
    let Some((namespace, _)) = parent
        .split_once(':')
        .filter(|_| game_voxel::registry::is_valid_name(parent))
    else {
        return Err(format!(
            "`based_on: \"{parent}\"` is no name of a body, `pack:name`"
        ));
    };
    if namespace == pack.id || pack.depends.iter().any(|dep| dep.id == namespace) {
        Ok(())
    } else {
        Err(format!(
            "`based_on: \"{parent}\"`: pack `{}` does not depend on `{namespace}`",
            pack.id
        ))
    }
}

/// The body `name` and its noise, with all it is based on, nearest first. One based on itself is told once, at the
/// first by name of those that go round; one that is not there was told where it is named.
fn resolved(
    written: &BTreeMap<String, Written>,
    name: &str,
) -> Result<(Body, BodyNoise), ContentError> {
    let (mut body, mut noise) = (Body::default(), BodyNoise::default());
    let mut chain: Vec<&str> = Vec::new();
    let mut next = Some(name);
    while let Some(one) = next {
        let Some((one, from)) = written.get_key_value(one) else {
            break;
        };
        if chain.contains(&one.as_str()) {
            if one == name && chain.iter().min() == Some(&name) {
                chain.push(name);
                let message = format!("bodies based on each other: {}", chain.join(" > "));
                return Err(problem(&from.file, message));
            }
            break;
        }
        chain.push(one);
        body = body.over(from.body);
        noise = noise.over(from.noise);
        next = from.based_on.as_deref();
    }
    Ok((body, noise))
}

#[cfg(test)]
mod tests;
