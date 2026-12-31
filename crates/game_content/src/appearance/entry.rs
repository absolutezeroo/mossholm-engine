//! What an appearance file writes: a block's textures, tint, rotations, overlay, parts, offset,
//! connections and fluid look.

use std::collections::BTreeMap;

use game_voxel::{
    BlockId, BlockRegistry, Face,
    appearance::{FluidLook, MAX_OFFSET, Offset},
    light::MAX_LIGHT_LEVEL,
    tiles::Joins,
};
use serde::Deserialize;

use super::layers::Layers;
use super::model::Model;
use super::moving::MovingPart;
use super::particles::ParticlesOfBlock;
use super::playing::{BlockAnimation, BlockGlow};
use super::sounds::SoundsOfBlock;
use super::states::{Drawing, DrawnStates};
use super::turned::file_name_of;
use crate::{blocks::BlockTag, parse_hex_color};

/// One block's appearance, the contents of `assets/blocks/<name>.ron`:
///
/// ```ron
/// // content/ns/assets/blocks/block.ron: the look of `ns:block`
/// (
///     textures: top_bottom_side(top: "block_top", bottom: "base", side: "base"),
///     tint: (faces: [up], color: "#8cb950"),
///     overlay: (texture: "block_side_overlay", faces: [north, south, east, west]),
/// )
/// ```
///
/// As for gameplay files, the block comes from the path (pack id + `:` + file stem). A
/// texture name is the stem of a PNG in the pack's `assets/textures/blocks/` (`"base"` is
/// `base.png`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppearanceEntry {
    /// The texture of each face, by name.
    pub textures: Textures,
    /// The faces multiplied by a tint colour (greyscale textures, such as a top tinted green).
    #[serde(default)]
    pub tint: Option<Tint>,
    /// `random_rotation: [up, down]`: faces turned by a random multiple of 90° chosen from the
    /// block's position (ADR 0022 stage C), so a large flat surface does not show a grid.
    /// Only for textures without an up direction: side faces with baked light from above or
    /// a vertical pattern (an upright log's side, a fringe hanging down) must stay upright.
    /// Rotations only, no mirroring, as Minecraft's random `y` rotations: a mirror would flip
    /// baked lighting.
    #[serde(default)]
    pub random_rotation: Option<Vec<FaceName>>,
    /// `overlay: (texture: "block_side_overlay", faces: [north, south, east, west])`: a texture
    /// with transparency drawn over these faces' own texture (ADR 0022 stage B, amendment of
    /// 2026-12-12). Its opaque texels are multiplied by the block's tint colour (white without
    /// a `tint`); the face's own texture shows through the transparent ones, untinted.
    #[serde(default)]
    pub overlay: Option<Overlay>,
    /// `parts: (base: all("spike_base"), middle: .., tip: ..)`: a tapered stack's
    /// (`tapered`) parts each drawn with their own textures (ADR 0022 amendment of
    /// 2026-12-21), in place of `textures`, which stays its look anywhere a part is not known.
    /// The tint and the random rotations apply to every part; never with an `overlay`.
    #[serde(default)]
    pub parts: Option<Parts>,
    /// `fluid: (translucent: true, fog_color: "#0a1a3c", fog_distance: 48)`: how a fluid
    /// (ADR 0047) looks beside its textures; only on a fluid, which without it is opaque and
    /// hides nearly everything from an eye inside.
    #[serde(default)]
    pub fluid: Option<FluidEntry>,
    /// `translucent: true`: drawn blended with what lies behind it, each texel as opaque as its
    /// alpha says, on a block that is `opaque: false` and not `render: cutout` (ADR 0022,
    /// amendment of 2026-12-23). Only its faces turned to the eye are drawn, and none between two
    /// such blocks unless `connect` says `inner_faces: true`. A fluid says it in `fluid`.
    #[serde(default)]
    pub translucent: bool,
    /// `filled_afar: true`: its holes are closed in the chunks far from the player
    /// (`meshing.fill_holes_from` of the client's settings), each painted as its texture's own
    /// colour in the shade. A thick mass of such blocks is then drawn by its outside alone. On a
    /// block that is `render: cutout` and a whole cube, whose holes are not there to look through:
    /// what stands behind it is hidden.
    #[serde(default)]
    pub filled_afar: bool,
    /// `animation: (speed: 0.5, states: [(when: {"active": false}, speed: 0)])`: how fast this
    /// block plays the animations of its textures (their `.mossmeta` files, ADR 0022 stage C).
    #[serde(default)]
    pub animation: Option<BlockAnimation>,
    /// `glow: (states: [(when: {"active": false}, on: false)])`: in which states the glows of
    /// its textures (their `<name>_glow.png`, [`GLOW_SUFFIX`](crate::texture_meta::GLOW_SUFFIX)) are drawn. Always, without it.
    #[serde(default)]
    pub glow: Option<BlockGlow>,
    /// `connect: (with: same_block, inner_faces: false)`: the blocks its faces join, for its
    /// textures with tiles (their `.mossmeta` files' `tiles`, ADR 0022 stage C). Without it a
    /// block with such a texture joins its own kind, and so does a `translucent` one, without
    /// `inner_faces` (one translucent in some states only joins its own state).
    #[serde(default)]
    pub connect: Option<Connect>,
    /// `offset: (sideways: 2, rotate: true)`: each block of it drawn a little beside its place,
    /// or turned, by its position ([`OffsetEntry`]), so that many of them do not stand in rows.
    #[serde(default)]
    pub offset: Option<OffsetEntry>,
    /// `states: [(when: {"part": "1"}, textures: all("block_upper"))]`: states drawn otherwise
    /// ([`DrawnStates`]). The first entry whose condition a state meets gives its look.
    #[serde(default)]
    pub states: Vec<DrawnStates>,
    /// `moving: [(name: "blades", boxes: [..], motions: [(does: turn(axis: z, ms: 400))])]`:
    /// its parts that turn, slide or grow ([`MovingPart`], ADR 0059), by its state and as time
    /// goes; at most [`MAX_MOVING_PARTS`](game_voxel::appearance::MAX_MOVING_PARTS).
    #[serde(default)]
    pub moving: Vec<MovingPart>,
    /// `model: cross(planes: 2)`: free sheets and boxes drawn beside its `shape` ([`Model`], ADR
    /// 0076).
    #[serde(default)]
    pub model: Option<Model>,
    /// `until: 8`: how many chunks away the `model` is still drawn. The models of a chunk go
    /// together, as far as the farthest of them says; one that says nothing is drawn everywhere.
    #[serde(default)]
    pub until: Option<u16>,
    /// `body: false`: its `shape` is not drawn, its `moving` parts or its `model` are all there is
    /// to see of it.
    /// For a block that hides none of its neighbours' faces.
    #[serde(default = "drawn")]
    pub body: bool,
    /// `particles: (stepped: ["puff"], given_off: [(effect: "smoke", per_s: 2, from: top)])`: the
    /// particles it gives ([`ParticlesOfBlock`], ADR 0083). Without it, those of its own texture when it
    /// is broken, placed, struck, walked on or fallen on.
    #[serde(default)]
    pub particles: Option<ParticlesOfBlock>,
    /// `sounds: (set: "hard", changed: [(when: {"open": true}, sound: "opens")])`: what it sounds like
    /// ([`SoundsOfBlock`], ADR 0084). Without it, the engine pack's usual set.
    #[serde(default)]
    pub sounds: Option<SoundsOfBlock>,
}

pub(super) fn drawn() -> bool {
    true
}

/// How far from its place a block is drawn, see [`AppearanceEntry::offset`]: chosen by its
/// position, the same on every client. Distances in sixteenths of a block, 0 to [`MAX_OFFSET`].
/// Only the look: what it collides with and is aimed at stays. For a block with a `shape` that
/// hides none of its neighbours' faces.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OffsetEntry {
    /// Farthest either way along x, and along z.
    pub sideways: u8,
    /// Farthest down, into the ground.
    pub down: u8,
    /// Farthest up.
    pub up: u8,
    /// Between two places it may take, counted from its own: 1 (anywhere) to [`MAX_OFFSET`].
    pub step: u8,
    /// Also turned about the vertical by a random number of quarter turns, its boxes with its
    /// textures.
    pub rotate: bool,
    /// `false`: each block of a column stands its own way, instead of all alike (what a stack
    /// needs to stay in one piece).
    pub column: bool,
}

// The validation messages spell it out.
const _: () = assert!(MAX_OFFSET == 8);

impl Default for OffsetEntry {
    fn default() -> Self {
        Self {
            sideways: 0,
            down: 0,
            up: 0,
            step: 1,
            rotate: false,
            column: true,
        }
    }
}

impl OffsetEntry {
    /// What is wrong with it, if anything.
    pub(super) fn problem(&self) -> Option<&'static str> {
        let farthest = self.sideways.max(self.down).max(self.up);
        if farthest > MAX_OFFSET || !(1..=MAX_OFFSET).contains(&self.step) {
            return Some(
                "`sideways`, `down` and `up` from 0 to 8 and `step` from 1 to 8, in sixteenths \
                 of a block",
            );
        }
        (farthest < self.step && !self.rotate)
            .then_some("at least one `step` sideways, down or up, or `rotate: true`")
    }

    /// The checked entry as the mesher reads it.
    pub(super) fn offset(self) -> Offset {
        Offset {
            sideways: self.sideways,
            down: self.down,
            up: self.up,
            step: self.step,
            rotate: self.rotate,
            column: self.column,
        }
    }
}

/// Who a block's faces join and what a join does, see [`AppearanceEntry::connect`]; every value
/// is optional.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Connect {
    /// The blocks its faces join; its own kind, without it.
    pub with: ConnectWith,
    /// `false`: nothing is drawn between two joined blocks, where one touches all of the other's
    /// face.
    pub inner_faces: bool,
    /// `false`: a neighbour whose face is hidden by the block in front of it does not join, so
    /// the texture's edge follows what is seen.
    pub under_covers: bool,
}

impl Default for Connect {
    fn default() -> Self {
        Self {
            with: ConnectWith::SameBlock,
            inner_faces: true,
            under_covers: true,
        }
    }
}

/// The blocks joined ([`Connect::with`]).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ConnectWith {
    /// The same block, in any state.
    SameBlock,
    /// The same block in the same state.
    SameState,
    /// `blocks(["ns:block", "ns:other"])`: these ones alone, in any state.
    Blocks(Vec<String>),
    /// `tag("ns:tag")`: every block of this tag ([`PackLooks::tags`](super::PackLooks::tags)).
    Tag(String),
}

impl Connect {
    /// Who the states `ids` of one type join; the ids of `with` in `registry`, a name it does
    /// not have joining nobody. `tags`: at least the one it names.
    pub(super) fn joins(
        &self,
        registry: &BlockRegistry,
        tags: &BTreeMap<String, BlockTag>,
        id: BlockId,
    ) -> Joins {
        let of_types = |names: &[&str]| -> Vec<BlockId> {
            let types: Vec<_> = names
                .iter()
                .filter_map(|name| registry.type_of(name))
                .collect();
            registry
                .ids()
                .filter(|&id| {
                    registry
                        .block_type(id)
                        .is_some_and(|block| types.contains(&block))
                })
                .collect()
        };
        let with = match &self.with {
            ConnectWith::SameState => vec![id],
            ConnectWith::SameBlock => of_types(&[file_name_of(registry, id)]),
            ConnectWith::Blocks(names) => {
                of_types(&names.iter().map(String::as_str).collect::<Vec<_>>())
            }
            ConnectWith::Tag(tag) => tags
                .get(tag)
                .map(|tag| of_types(&tag.members.iter().map(String::as_str).collect::<Vec<_>>()))
                .unwrap_or_default(),
        };
        Joins::new(with, self.inner_faces, self.under_covers)
    }
}

/// Farthest an eye in a fluid may see ([`FluidEntry::fog_distance`]), in blocks.
pub const MAX_FLUID_FOG_DISTANCE: u16 = 1024;
// The validation message spells it out.
const _: () = assert!(MAX_FLUID_FOG_DISTANCE == 1024);

/// `fluid: (translucent: .., fog_color: .., fog_distance: .., flow: ..)`, see [`AppearanceEntry::fluid`].
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidEntry {
    /// Blended with what lies behind, by the texture's alpha; else drawn opaque, whatever the
    /// texture's alpha.
    #[serde(default)]
    pub translucent: bool,
    /// The colour everything fades to around an eye in the fluid, `#rrggbb`.
    pub fog_color: String,
    /// Where nothing shows any more, in blocks from the eye: 1 to [`MAX_FLUID_FOG_DISTANCE`].
    pub fog_distance: u16,
    /// The texture of its sides and of a surface that runs, drawn along the current (ADR 0047):
    /// painted running down. It repeats over neighbouring blocks. Without it the
    /// fluid's `textures` stay everywhere.
    #[serde(default)]
    pub flow: Option<String>,
}

impl FluidEntry {
    /// The checked entry as the mesher and the client read it.
    pub(super) fn look(&self, layers: &Layers<'_>) -> FluidLook {
        FluidLook {
            translucent: self.translucent,
            fog_color: parse_hex_color(&self.fog_color).unwrap_or_default(),
            fog_distance: self.fog_distance,
            flow: self
                .flow
                .as_deref()
                .and_then(|name| layers.textures.get(name).copied()),
            // The block's, not its look's: `fluid_looks` gives it.
            sky_light: MAX_LIGHT_LEVEL,
        }
    }
}

/// `parts: (base: .., middle: .., tip: ..)`, see [`AppearanceEntry::parts`]: each the
/// textures of one part, as `textures` writes them.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parts {
    pub base: Textures,
    pub middle: Textures,
    pub tip: Textures,
}

impl Parts {
    /// `(name, textures)` of the three parts, in the order of the shapes' parts (base, middle,
    /// tip).
    pub(super) fn all(&self) -> [(&'static str, &Textures); 3] {
        [
            ("base", &self.base),
            ("middle", &self.middle),
            ("tip", &self.tip),
        ]
    }

    pub(super) fn all_mut(&mut self) -> [&mut Textures; 3] {
        [&mut self.base, &mut self.middle, &mut self.tip]
    }
}

impl AppearanceEntry {
    /// Every texture set its looks and its moving parts are drawn from.
    pub(super) fn all_textures(&self) -> impl Iterator<Item = &Textures> {
        let moving = self.moving.iter().flat_map(MovingPart::written);
        self.drawings()
            .flat_map(Drawing::all_textures)
            .chain(moving)
    }

    /// The name of every texture it draws alone (an overlay is composed over its base): its
    /// faces', its model's and its fluid's flow.
    pub(super) fn played_textures(&self) -> impl Iterator<Item = &str> {
        let flow = self.fluid.iter().filter_map(|fluid| fluid.flow.as_deref());
        self.all_textures()
            .flat_map(Textures::slots)
            .map(|(_, name, _)| name)
            .chain(
                self.model
                    .iter()
                    .flat_map(Model::written)
                    .map(String::as_str),
            )
            .chain(flow)
    }
}

/// `overlay: (texture: .., faces: [..])`, see [`AppearanceEntry::overlay`].
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub texture: String,
    pub faces: Vec<FaceName>,
}

/// Which texture goes on which face. Compass names follow Minecraft: north is -Z, south +Z,
/// east +X, west -X, up +Y, down -Y. They name the block's default orientation, which is its
/// local frame (ADR 0034: front -Z, right +X), so `front`, `back`, `right` and `left` may be
/// written for `north`, `south`, `east` and `west`; every state shows them turned
/// as its shapes are (`oriented`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Textures {
    /// `all("base")`: the same texture on the six faces.
    All(String),
    /// `top_bottom_side(top: .., bottom: .., side: ..)`: logs, blocks with a distinct top.
    TopBottomSide {
        top: String,
        bottom: String,
        side: String,
    },
    /// `faces(north: .., south: .., east: .., west: .., up: .., down: ..)`, or with `front`,
    /// `back`, `right`, `left`.
    Faces {
        #[serde(alias = "front")]
        north: String,
        #[serde(alias = "back")]
        south: String,
        #[serde(alias = "right")]
        east: String,
        #[serde(alias = "left")]
        west: String,
        up: String,
        down: String,
    },
}

/// `tint: (faces: [up], color: "#9aa82e")`: the faces multiplied by `color`, the block's
/// default tint until biome tint replaces it (ADR 0019).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tint {
    /// The faces coloured; the others keep their texture's own colours.
    pub faces: Vec<FaceName>,
    /// sRGB `#rrggbb`, lowercase.
    pub color: String,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceName {
    #[serde(alias = "front")]
    North,
    #[serde(alias = "back")]
    South,
    #[serde(alias = "right")]
    East,
    #[serde(alias = "left")]
    West,
    Up,
    Down,
}

impl FaceName {
    pub(super) const ALL: [Self; 6] = [
        Self::North,
        Self::South,
        Self::East,
        Self::West,
        Self::Up,
        Self::Down,
    ];

    pub fn face(self) -> Face {
        match self {
            Self::North => Face::NegZ,
            Self::South => Face::PosZ,
            Self::East => Face::PosX,
            Self::West => Face::NegX,
            Self::Up => Face::PosY,
            Self::Down => Face::NegY,
        }
    }
}

pub(super) const SIDES: [Face; 4] = [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ];
pub(super) const ALL_FACES: [Face; 6] = [
    Face::NegX,
    Face::PosX,
    Face::NegY,
    Face::PosY,
    Face::NegZ,
    Face::PosZ,
];

impl Textures {
    /// Every name prefixed with `pack:`, once the file was checked against its pack's textures:
    /// layers are named by pack, as blocks are (ADR 0039 amendment), so two packs may both
    /// ship `base.png`.
    pub(super) fn qualify(&mut self, pack: &str) {
        let names: Vec<&mut String> = match self {
            Self::All(name) => vec![name],
            Self::TopBottomSide { top, bottom, side } => vec![top, bottom, side],
            Self::Faces {
                north,
                south,
                east,
                west,
                up,
                down,
            } => vec![north, south, east, west, up, down],
        };
        for name in names {
            *name = format!("{pack}:{name}");
        }
    }

    /// `(field path, texture name, faces it covers)`, one entry per name written in the file.
    pub(super) fn slots(&self) -> Vec<(&'static str, &str, &'static [Face])> {
        match self {
            Self::All(name) => vec![("textures", name, &ALL_FACES)],
            Self::TopBottomSide { top, bottom, side } => vec![
                ("textures.top", top, &[Face::PosY]),
                ("textures.bottom", bottom, &[Face::NegY]),
                ("textures.side", side, &SIDES),
            ],
            Self::Faces {
                north,
                south,
                east,
                west,
                up,
                down,
            } => vec![
                ("textures.north", north, &[Face::NegZ]),
                ("textures.south", south, &[Face::PosZ]),
                ("textures.east", east, &[Face::PosX]),
                ("textures.west", west, &[Face::NegX]),
                ("textures.up", up, &[Face::PosY]),
                ("textures.down", down, &[Face::NegY]),
            ],
        }
    }

    /// The texture name written for `face`.
    pub(super) fn texture_of(&self, face: Face) -> &str {
        self.slots()
            .into_iter()
            .find(|(_, _, faces)| faces.contains(&face))
            .map_or("", |(_, name, _)| name)
    }
}
