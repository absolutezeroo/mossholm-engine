//! Which effects a block gives: what happens to it, and what it gives off by itself.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::Face;
use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use super::MAX_STARTED;
use crate::blocks::Condition;
use crate::pack::ENGINE_PACK_ID;

/// What happens to a block that starts particles.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum BlockEvent {
    Broken,
    Placed,
    Struck,
    Stepped,
    Landed,
    Entered,
}

impl BlockEvent {
    pub const ALL: [Self; 6] = [
        Self::Broken,
        Self::Placed,
        Self::Struck,
        Self::Stepped,
        Self::Landed,
        Self::Entered,
    ];

    /// Its name in the files, which is that of the engine pack's effect too.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Broken => "broken",
            Self::Placed => "placed",
            Self::Struck => "struck",
            Self::Stepped => "stepped",
            Self::Landed => "landed",
            Self::Entered => "entered",
        }
    }

    /// The effect of a block that says nothing of this event.
    pub(super) fn usual(self) -> String {
        format!("{ENGINE_PACK_ID}:{}", self.name())
    }
}

/// The particles of a block (ADR 0083). Each list names effects, `name` for one of this pack's
/// `assets/particles/` or `pack:name` for one of a pack it depends on. A list left out is the engine
/// pack's effect of that name, made of the block's own texture; an empty one, `[]`, is nothing.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ParticlesOfBlock {
    /// When it is broken.
    pub broken: Option<Vec<String>>,
    /// When it is placed.
    pub placed: Option<Vec<String>>,
    /// While it is being mined, on the face that is struck.
    pub struck: Option<Vec<String>>,
    /// When someone walks on it.
    pub stepped: Option<Vec<String>>,
    /// When someone falls on it: the harder, the more of them.
    pub landed: Option<Vec<String>>,
    /// When someone gets into it, for a fluid.
    pub entered: Option<Vec<String>>,
    /// What it gives off by itself, as long as it is there.
    pub given_off: Vec<GivenOffFile>,
}

/// What a block gives off by itself: smoke, sparks, what falls from under it, drops that seep through.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenOffFile {
    /// The effect, `name` or `pack:name`.
    pub effect: String,
    /// How often it starts, a second and a block: above 0, to 20. `0.02` is once in 50 seconds.
    pub per_s: f32,
    /// Where it starts.
    #[serde(default)]
    pub from: Side,
    /// The place it starts from, in sixteenths of a block from the block's corner, `(8, 14, 8)`: in
    /// place of all of what `from` says. It turns with the block.
    #[serde(default)]
    pub point: Option<(f32, f32, f32)>,
    /// Whether it needs the cell it goes to, on the side `from` says, to have nothing solid in it.
    #[serde(default = "yes")]
    pub open: bool,
    /// The states it does so in, `{"lit": true}`: every one when left out.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// What must be around the block, all of it: `[(side: top, of: ["ns:fluid"], within: 2)]`.
    #[serde(default)]
    pub needs: Vec<Neighbour>,
}

// Compared as the files wrote them; no number is refused before anything compares it.
impl Eq for ParticlesOfBlock {}
impl Eq for GivenOffFile {}

fn yes() -> bool {
    true
}

/// A side of a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Anywhere in it.
    #[default]
    Inside,
    /// On its top.
    Top,
    /// Under it.
    Bottom,
    /// On one of its four sides, chosen each time.
    Sides,
    /// On one of its six faces, chosen each time.
    Faces,
}

impl Side {
    /// The faces it is one of; none: inside.
    #[must_use]
    pub fn faces(self) -> &'static [Face] {
        const ALL: [Face; 6] = [
            Face::PosX,
            Face::NegX,
            Face::PosZ,
            Face::NegZ,
            Face::PosY,
            Face::NegY,
        ];
        match self {
            Self::Inside => &[],
            Self::Top => &ALL[4..5],
            Self::Bottom => &ALL[5..],
            Self::Sides => &ALL[..4],
            Self::Faces => &ALL,
        }
    }
}

/// What a block has beside it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbour {
    /// On which side: with `sides` or `faces`, on one of them at least.
    pub side: Side,
    /// The blocks or fluids it may be, `pack:name`, in any state.
    pub of: Vec<String>,
    /// How many blocks away at most, 1 to 8: with 2, it goes through one block, whatever that is.
    #[serde(default = "beside")]
    pub within: u8,
}

fn beside() -> u8 {
    1
}

/// [`ParticlesOfBlock`], every name whole and checked.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct BlockParticles {
    events: BTreeMap<BlockEvent, Vec<String>>,
    pub given_off: Vec<GivenOff>,
}

/// [`GivenOffFile`], checked.
pub type GivenOff = GivenOffFile;

impl BlockParticles {
    /// The effects of `event`; `None` when the block says nothing of it.
    #[must_use]
    pub fn at(&self, event: BlockEvent) -> Option<&[String]> {
        self.events.get(&event).map(Vec::as_slice)
    }

    /// Every effect it names, and where.
    pub(super) fn named(&self) -> impl Iterator<Item = (String, &str)> {
        let events = self.events.iter().flat_map(|(event, names)| {
            let field = event.name();
            names
                .iter()
                .map(move |name| (field.to_owned(), name.as_str()))
        });
        let given = self.given_off.iter().enumerate();
        events.chain(given.map(|(i, given)| (format!("given_off[{i}]"), given.effect.as_str())))
    }
}

/// `name`, or `pack:name`, whole; why not if it is none, or of a pack that `pack` does not need.
pub(super) fn whole_name(
    name: &str,
    pack: &str,
    needs: &BTreeSet<String>,
) -> Result<String, String> {
    let whole = if name.contains(':') {
        name.to_owned()
    } else {
        format!("{pack}:{name}")
    };
    if !is_valid_name(&whole) {
        return Err(format!("`{name}`: expected `name` or `pack:name`"));
    }
    let of = whole.split(':').next().unwrap_or_default();
    if of != ENGINE_PACK_ID && !needs.contains(of) {
        return Err(format!("`{name}`: pack `{pack}` does not depend on `{of}`"));
    }
    Ok(whole)
}

impl ParticlesOfBlock {
    /// Checked: what is wrong is pushed in `errors`, each with the field it is in.
    pub(super) fn checked(
        self,
        pack: &str,
        needs: &BTreeSet<String>,
        errors: &mut Vec<(String, String)>,
    ) -> BlockParticles {
        let mut events = BTreeMap::new();
        let said = [
            (BlockEvent::Broken, self.broken),
            (BlockEvent::Placed, self.placed),
            (BlockEvent::Struck, self.struck),
            (BlockEvent::Stepped, self.stepped),
            (BlockEvent::Landed, self.landed),
            (BlockEvent::Entered, self.entered),
        ];
        for (event, names) in said {
            let Some(names) = names else { continue };
            if names.len() > MAX_STARTED {
                let message = format!("{} effects, at most {MAX_STARTED}", names.len());
                errors.push((event.name().to_owned(), message));
            }
            let mut whole = Vec::new();
            for name in names {
                match whole_name(&name, pack, needs) {
                    Ok(name) => whole.push(name),
                    Err(message) => errors.push((event.name().to_owned(), message)),
                }
            }
            events.insert(event, whole);
        }
        if self.given_off.len() > super::MAX_GIVEN_OFF {
            let message = format!(
                "{} entries, at most {}",
                self.given_off.len(),
                super::MAX_GIVEN_OFF
            );
            errors.push(("given_off".to_owned(), message));
        }
        let mut given_off = Vec::new();
        for (i, mut given) in self.given_off.into_iter().enumerate() {
            let at = format!("given_off[{i}]");
            let mut refuse = |message: String| errors.push((at.clone(), message));
            match whole_name(&given.effect, pack, needs) {
                Ok(name) => given.effect = name,
                Err(message) => refuse(message),
            }
            // Not `<=`: no number is refused too.
            if !(given.per_s > 0.0 && given.per_s <= 20.0) {
                refuse(format!(
                    "`per_s` is {}, expected above 0, to 20",
                    given.per_s
                ));
            }
            if let Some((x, y, z)) = given.point
                && ![x, y, z].iter().all(|c| (-16.0..=32.0).contains(c))
            {
                refuse("`point`: expected -16 to 32 each".to_owned());
            }
            if given.needs.len() > MAX_STARTED {
                refuse(format!("`needs`: at most {MAX_STARTED}"));
            }
            for need in &given.needs {
                if need.side == Side::Inside {
                    refuse("`needs`: `side` is a side, not `inside`".to_owned());
                }
                if !(1..=8).contains(&need.within) {
                    refuse(format!("`within` is {}, expected 1 to 8", need.within));
                }
                if need.of.is_empty() || !need.of.iter().all(|name| is_valid_name(name)) {
                    refuse("`of`: expected the names of blocks, `pack:name`".to_owned());
                }
            }
            given_off.push(given);
        }
        BlockParticles { events, given_off }
    }
}
