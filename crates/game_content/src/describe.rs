//! What the registry says of one block state (O01-b, reused by O02's
//! block inspector): its canonical key, id, flags and the support each face offers. Pure and
//! read-only, from the registry alone, so the off-game content report and the client (which
//! holds the server's registry) describe a state with the same words, without recoding a rule.

use std::fmt::Write as _;

use game_voxel::{
    BlockFlags, BlockId, BlockRegistry, Face,
    light::{Dampening, Emission},
    motion::Motion,
    shape::FaceSupport,
    surface::{Climb, Surface},
};

/// The faces' names in [`Face::ALL`] order (-X, +X, -Y, +Y, -Z, +Z), as appearance files name
/// them: north is -Z, east +X (`FaceName`).
pub const FACE_NAMES: [&str; 6] = ["west", "east", "down", "up", "north", "south"];

/// Every flag with its name, in bit order.
const FLAGS: [(BlockFlags, &str); 8] = [
    (BlockFlags::SOLID, "SOLID"),
    (BlockFlags::OPAQUE, "OPAQUE"),
    (BlockFlags::BREAKABLE, "BREAKABLE"),
    (BlockFlags::PLACEABLE, "PLACEABLE"),
    (BlockFlags::UNKNOWN, "UNKNOWN"),
    (BlockFlags::LIQUID, "LIQUID"),
    (BlockFlags::REPLACEABLE, "REPLACEABLE"),
    (BlockFlags::CUTOUT, "CUTOUT"),
];

/// One state as the registry sees it ([`describe_state`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StateDescription {
    pub id: BlockId,
    /// Its canonical key (`ns:block[axis=y]`), whatever its row stores (an alias, a former
    /// pack id's `old:block`); a row of no type (a world's placeholder, an untyped
    /// registry) its own name.
    pub key: String,
    /// The id of its state: `id` itself, unless the row is an alias of another state's.
    pub canonical: BlockId,
    pub flags: BlockFlags,
    /// What each face offers a neighbour to stand on, in [`Face::ALL`] order (world faces: a
    /// turned state's turned shapes).
    pub support: [FaceSupport; 6],
    /// The light it emits (ADR 0042).
    pub emission: Emission,
    /// What it takes from the block light entering it (ADR 0042).
    pub dampens: Dampening,
    /// How it moves a body on it (ADR 0051).
    pub surface: Surface,
    /// How a body in its cell climbs, if it does (ADR 0051).
    pub climb: Option<Climb>,
    /// What it does to the motion of a body in it, on it or before it (ADR 0051).
    pub motion: Motion,
}

impl StateDescription {
    /// Its flags' names in bit order ([`flag_names`]).
    #[must_use]
    pub fn flag_names(&self) -> Vec<&'static str> {
        flag_names(self.flags)
    }

    /// Each face's offered support as a word ([`support_name`]), in [`Face::ALL`] order.
    #[must_use]
    pub fn support_names(&self) -> [&'static str; 6] {
        self.support.map(support_name)
    }

    /// The canonical one-line text: `SOLID OPAQUE; offers full on every face` (the content
    /// report's per-state line after the id and key).
    #[must_use]
    pub fn summary(&self) -> String {
        state_summary(
            &self.flag_names(),
            &self.support_names(),
            [self.emission.channels(), self.dampens.channels()],
            surface_values(self.surface),
            self.climb.map(climb_values),
            &motion_words(&self.motion),
        )
    }
}

/// What the registry says of state `id`; `None` for an id it does not have.
#[must_use]
pub fn describe_state(registry: &BlockRegistry, id: BlockId) -> Option<StateDescription> {
    let name = registry.name(id)?;
    Some(StateDescription {
        id,
        key: registry.state_key(id).unwrap_or_else(|| name.to_owned()),
        canonical: registry.canonical(id),
        flags: registry.flags(id),
        support: Face::ALL.map(|face| registry.support_offered(id, face)),
        emission: registry.emission(id),
        dampens: registry.dampening(id),
        surface: registry.surface(id),
        climb: registry.climb(id),
        motion: registry.motion(id),
    })
}

/// The names of the flags set in `flags`, in bit order (`SOLID`, `OPAQUE`, `BREAKABLE`,
/// `PLACEABLE`, `UNKNOWN`, `LIQUID`, `REPLACEABLE`, `CUTOUT`).
#[must_use]
pub fn flag_names(flags: BlockFlags) -> Vec<&'static str> {
    FLAGS
        .iter()
        .filter(|(flag, _)| flags.contains(*flag))
        .map(|&(_, name)| name)
        .collect()
}

/// A face's offered support as a word: `none`, `full` or `footprint` (part of the face).
#[must_use]
pub fn support_name(support: FaceSupport) -> &'static str {
    match support {
        FaceSupport::None => "none",
        FaceSupport::Full => "full",
        FaceSupport::Footprint(_) => "footprint",
    }
}

/// `flags; offers support`: the flags' names, or `no flags`; the support as `full on every
/// face` when the six faces agree, else each face's (`west footprint, east footprint, ...`).
pub(crate) fn state_summary<F: AsRef<str>, S: AsRef<str>>(
    flags: &[F],
    support: &[S],
    [emits, dampens]: [[u8; 3]; 2],
    surface: [u16; 7],
    climb: Option<ClimbValues>,
    motion: &[String],
) -> String {
    let flags: Vec<&str> = flags.iter().map(AsRef::as_ref).collect();
    let support: Vec<&str> = support.iter().map(AsRef::as_ref).collect();
    let flags = if flags.is_empty() {
        "no flags".to_owned()
    } else {
        flags.join(" ")
    };
    let offers = match support.split_first() {
        Some((first, rest)) if rest.iter().all(|s| s == first) => {
            format!("{first} on every face")
        }
        _ => FACE_NAMES
            .iter()
            .zip(&support)
            .map(|(face, s)| format!("{face} {s}"))
            .collect::<Vec<String>>()
            .join(", "),
    };
    // ADR 0042: the light it emits, only when it emits.
    let light = match emits {
        [0, 0, 0] => String::new(),
        [red, green, blue] => format!("; emits light {red} {green} {blue}"),
    };
    // And what it takes from the light entering it, only when it does.
    let dampened = match dampens {
        [0, 0, 0] => String::new(),
        [red, green, blue] => format!("; dampens light {red} {green} {blue}"),
    };
    // ADR 0051: how it moves a body on it, only when it is no ordinary ground.
    let moves = if surface == surface_values(Surface::DEFAULT) {
        String::new()
    } else {
        let [slip, speed, jump, bounce, sneaking, cap, sprint] = surface;
        let mut line = format!("; surface slip {slip} speed {speed} jump {jump} bounce {bounce}");
        if sneaking > 0 {
            let _ = write!(line, " sneaking {sneaking}");
        }
        if cap != game_voxel::surface::NO_BOUNCE_CAP {
            let _ = write!(line, " up to {cap}");
        }
        if sprint == 0 {
            line.push_str(" no-sprint");
        }
        line
    };
    let climbed = climb.map_or_else(String::new, |([up, down, sideways, sneak_down], by)| {
        let by = match by {
            [true, true] => "push or jump",
            [true, false] => "push",
            [false, true] => "jump",
            [false, false] => "nothing",
        };
        format!("; climbs up {up} down {down} sideways {sideways} sneaking {sneak_down} by {by}")
    });
    let motion: String = motion.iter().map(|words| format!("; {words}")).collect();
    format!("{flags}; offers {offers}{light}{dampened}{moves}{climbed}{motion}")
}

/// What a motion does, one text per part (`carries north at 2000`), none for no motion: speeds in
/// thousandths of a block per second, the exceptions named.
pub(crate) fn motion_words(motion: &Motion) -> Vec<String> {
    let toward = |face: Face| {
        Face::ALL
            .iter()
            .zip(FACE_NAMES)
            .find_map(|(one, name)| (*one == face).then_some(name))
            .unwrap_or("?")
    };
    let with = |mut words: String, notes: &[(bool, &str)]| {
        for (_, note) in notes.iter().filter(|(told, _)| *told) {
            words.push(' ');
            words.push_str(note);
        }
        words
    };
    let drag = motion.drag.map(|drag| {
        with(
            format!(
                "drags to speed {} fall {} rise {} jump {}",
                drag.speed, drag.fall, drag.rise, drag.jump
            ),
            &[
                (!drag.sprint, "no-sprint"),
                (!drag.sneaking, "not-sneaking"),
            ],
        )
    });
    let carry = motion.carry.map(|carry| {
        with(
            format!("carries {} at {}", toward(carry.toward), carry.speed),
            &[
                (!carry.walking, "not-walking"),
                (!carry.sneaking, "not-sneaking"),
            ],
        )
    });
    let lift = motion.lift.map(|lift| {
        with(
            format!(
                "lifts {} at {} in {} ms reach {}",
                toward(lift.toward),
                lift.speed,
                lift.time_ms,
                lift.reach
            ),
            &[
                (lift.fades, "fading"),
                (lift.floats, "floating"),
                (!lift.sneaking, "not-sneaking"),
            ],
        )
    });
    let field = motion.field.map(|field| {
        let (does, sides) = if field.repels {
            ("pushes away", "within")
        } else {
            ("draws", "from within")
        };
        with(
            format!(
                "{does} at {} up to {} {sides} {}",
                field.strength, field.max_speed, field.reach
            ),
            &[(field.fades, "fading")],
        )
    });
    [drag, carry, lift, field].into_iter().flatten().collect()
}

/// A climb in the report's order: its up, down, sideways and sneaking speeds in thousandths of a
/// block per second, then whether pushing and jumping go up.
pub(crate) type ClimbValues = ([u16; 4], [bool; 2]);

pub(crate) fn climb_values(climb: Climb) -> ClimbValues {
    (
        [climb.up, climb.down, climb.sideways, climb.sneak_down],
        [climb.push, climb.jump],
    )
}

/// A surface's values in the report's order: slip, speed, jump, bounce, sneaking bounce,
/// the rebound's cap, whether one sprints (0 or 1).
pub(crate) fn surface_values(surface: Surface) -> [u16; 7] {
    [
        surface.slip,
        surface.speed,
        surface.jump,
        u16::from(surface.bounce),
        u16::from(surface.sneak_bounce),
        surface.bounce_max,
        u16::from(surface.sprint),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::assign_block_ids;
    use game_voxel::registry::BlockNameRow;

    #[test]
    fn the_names_follow_the_faces_and_the_flags() {
        assert_eq!(Face::ALL.len(), FACE_NAMES.len());
        // As the appearance files' compass (`FaceName::face`).
        assert_eq!(FACE_NAMES[Face::NegZ as usize], "north");
        assert_eq!(FACE_NAMES[Face::PosX as usize], "east");
        assert_eq!(FACE_NAMES[Face::PosY as usize], "up");
        // Every known flag has a name, and nothing else is one.
        let all = FLAGS
            .iter()
            .fold(BlockFlags::default(), |all, &(flag, _)| all.union(flag));
        assert_eq!(all, BlockFlags::KNOWN);
        assert!(flag_names(BlockFlags::default()).is_empty());
        assert_eq!(
            flag_names(BlockFlags::SOLID.union(BlockFlags::REPLACEABLE)),
            ["SOLID", "REPLACEABLE"]
        );
    }

    #[test]
    fn a_shipped_slab_and_stone_are_described() {
        let registry = crate::test_support::shipped_registry();
        let describe = |key: &str| describe_state(&registry, registry.id_of(key).unwrap()).unwrap();
        let stone = describe("mossholm_survival:stone");
        assert_eq!(stone.key, "mossholm_survival:stone");
        assert_eq!(stone.canonical, stone.id);
        assert_eq!(
            stone.summary(),
            "SOLID OPAQUE BREAKABLE PLACEABLE; offers full on every face"
        );
        // The bottom half: nothing on top, the whole face below, part of each side.
        let bottom = describe("mossholm_survival:cobblestone_slab[half_cell=bottom]");
        assert_eq!(
            bottom.support_names(),
            [
                "footprint",
                "footprint",
                "full",
                "none",
                "footprint",
                "footprint"
            ]
        );
        assert_eq!(
            bottom.summary(),
            "SOLID OPAQUE BREAKABLE PLACEABLE; offers west footprint, east footprint, down \
             full, up none, north footprint, south footprint"
        );
        // Only the default state is placeable; the double slab is a full cube.
        let double = describe("mossholm_survival:cobblestone_slab[half_cell=double]");
        assert_eq!(
            double.summary(),
            "SOLID OPAQUE BREAKABLE; offers full on every face"
        );
        let air = describe_state(&registry, BlockId::AIR).unwrap();
        assert_eq!(air.summary(), "no flags; offers none on every face");
        assert!(describe_state(&registry, BlockId(u16::MAX)).is_none());
    }

    /// A world's rows: an alias row is described by its canonical state's key, a placeholder
    /// by its own name and flags.
    #[test]
    fn a_world_alias_and_placeholder_are_described() {
        // The engine pack's manifest (`former_ids: ["core"]`) with a stone of its own.
        let content = crate::blocks::load_engine_pack(
            crate::test_support::ENGINE_DIR,
            crate::test_support::ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("stone.ron", "(color: (1, 2, 3))"),
            ],
        )
        .unwrap();
        let table: Vec<BlockNameRow> =
            ["core:air", "mossholm:gone", "mossholm:stone", "core:stone"]
                .iter()
                .zip(0..)
                .map(|(name, id)| BlockNameRow {
                    id: BlockId(id),
                    name: (*name).to_owned(),
                })
                .collect();
        let world = assign_block_ids(&content, &table).unwrap().registry;
        let gone = describe_state(&world, BlockId(1)).unwrap();
        assert_eq!(gone.key, "mossholm:gone");
        assert!(gone.flag_names().contains(&"UNKNOWN"));
        let alias = describe_state(&world, BlockId(3)).unwrap();
        assert_eq!(
            (alias.key.as_str(), alias.canonical),
            ("mossholm:stone", BlockId(2))
        );
        // Row 0 keeps the `core` era's name; its key is the current one.
        let air = describe_state(&world, BlockId::AIR).unwrap();
        assert_eq!(
            (world.name(BlockId::AIR), air.key.as_str()),
            (Some("core:air"), "mossholm:air")
        );
        // An alias row is never placeable (`SharedState`).
        assert!(!alias.flag_names().contains(&"PLACEABLE"));
    }
}
