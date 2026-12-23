//! Block components (step B1-6a, ADR 0033, `reports/Modular block components.md`): the
//! `components` and `permutations` fields of a block file, parsed with a position for every
//! error, and checked (every error collected).
//!
//! ```ron
//! // content/mymod/blocks/press.ron
//! (
//!     color: (120, 110, 100),
//!     properties: { "lit": bool },
//!     components: [orientable(family: horizontal), script(id: "mymod:press", params: { "cycle": 200 })],
//!     permutations: [(when: { "lit": true }, components: [script(id: "mymod:press", params: { "cycle": 100 })])],
//! )
//! ```
//!
//! - A component is a variant of [`Component`], a closed set the engine grows (by ADR or
//!   roadmap step); an unknown one is an error naming its file, line and column. Mods add
//!   logic only through `script(id, params)` (server side, ADR 0013): the id `ns:name` in the
//!   pack's namespace or a declared dependency's, the params plain data (booleans, integers,
//!   texts, lists, maps with text keys; never a float), at most [`MAX_PARAM_DEPTH`] deep.
//! - **Traits** generate properties under fixed names: `orientable(family: horizontal)` the
//!   `facing` of four values, `orientable(family: facing)` the `facing` of six,
//!   `orientable(family: axis)` the `axis`, `half` the `half`. A trait's property declared in
//!   `properties` too is an error; traits stay in the root list.
//! - A **permutation** applies its components to the states its `when` matches: a conjunction
//!   over the block's own properties, a value or a list of values each (`{ "lit": true,
//!   "facing": ["north", "south"] }`). Its components replace the root component of the same
//!   kind (a script's kind is its id); two permutations that match one state and set one kind
//!   are an error (never "the later wins"). At most [`MAX_PERMUTATIONS`] per block and
//!   [`MAX_COMPONENTS`] per list.
//!
//! Errors carry their file, line and column: the file is read once with each component kept
//! as raw text (`ron::value::RawValue`, a slice of the file), then each component is parsed
//! alone and its error's position moved back into the file (`components/parse.rs`).

mod becomes;
mod falls;
mod interact;
mod motion;
mod multi_cell;
mod parse;
mod pushes;
mod responds;
mod rules;
mod spreads;
mod timed;

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::is_valid_name;
use serde::{Deserialize, Serialize};

use super::BlockEntry;
use super::properties::PropertyKind;
use super::shapes::{self, LocalFace, ShapeSpec, SupportSpec};
use crate::{ContentError, PackManifest};

pub(super) use becomes::{losses, name_problems as becomes_name_problems, type_remains};
pub use falls::{
    BadLanding, FallRule, InFluid, MAX_FALL_DELAY_MS, MAX_FALL_DISTANCE, MAX_FALL_SPAN,
};
pub(super) use falls::{name_problems as fall_name_problems, type_falls};
pub use interact::{
    InteractAction, InteractRevert, MAX_REVERT_MS, MIN_REVERT_MS, RevertRule, Sneaking,
};
pub(super) use interact::{type_interact, type_revert};
pub(super) use motion::type_motion;
pub(super) use multi_cell::{asks_support, type_multi_cell};
pub use parse::Condition;
pub(super) use parse::{BlockFile, components_of};
pub use pushes::{
    EXTENDED, MAX_PUSH_REACH, MAX_PUSH_STRENGTH, PushReaction, Pushed, PusherRule, PusherState,
    Pushes, Sticks,
};
pub(super) use pushes::{
    every_component, name_problems as push_name_problems, tags_of as push_tags_of,
};
pub use responds::{
    MAX_NEAR, MAX_NEAR_CELLS, MAX_RESPONSE_ACTIONS, MAX_RESPONSE_NAMES, MAX_RESPONSE_TEST_DEPTH,
    MAX_RESPONSE_TESTS, MAX_RESPONSES, MAX_WORD_BYTES, Responds, Response, ResponseAction,
    ResponseChange, ResponseEvent, ResponseRule, ResponseTest, TypeResponses,
};
pub(super) use responds::{
    TagValues, name_problems as responds_name_problems, tags_of as responds_tags_of,
};
pub(super) use spreads::{
    Covers, name_problems as spread_name_problems, tags_of as spread_tags_of,
};
pub use spreads::{
    MAX_COVERS, MAX_SPREAD_MS, MAX_SPREAD_READS, MIN_SPREAD_MS, SpreadReach, SpreadRule, Spreads,
};
pub use timed::{
    MAX_TIMED_JITTER, MAX_TIMED_MS, MAX_TIMED_PERCENT, MAX_TIMED_SPEEDS, MIN_TIMED_MS, Timed,
    TimedEnd, TimedRule, TimedSpan, TimedSpeed,
};
pub(super) use timed::{name_problems as timed_name_problems, tags_of as timed_tags_of};

/// The property names traits generate, and the trait that does.
pub const RESERVED: [(&str, &str); 11] = [
    ("facing", "orientable"),
    ("rotation", "orientable"),
    ("axis", "orientable"),
    ("half", "half"),
    ("half_cell", "half_cell"),
    ("radius", "branching"),
    ("placed", "placed"),
    (game_voxel::PART, "multi_cell"),
    (EXTENDED, "pushes"),
    (game_voxel::FLUID_LEVEL, "fluid"),
    (game_voxel::FLUID_FALLING, "fluid"),
];

/// Most permutations one block may have.
pub const MAX_PERMUTATIONS: usize = 32;
/// Most components one list (the root, or a permutation's) may hold.
pub const MAX_COMPONENTS: usize = 32;
/// Most bytes one component's text may take (a script's params included).
pub const MAX_COMPONENT_BYTES: usize = 4096;
/// Deepest nesting of a script's params (a list or map in a map is depth 2).
pub const MAX_PARAM_DEPTH: usize = 8;

/// One component of a block, as written in its file.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Component {
    /// Trait: the block faces a direction the player chooses when placing it.
    Orientable { family: Family },
    /// Trait: the block takes the top or the bottom half of its cell.
    Half,
    /// Trait (step B3-2b, ADR 0035): a half-cell block, `bottom` or `top` as placed, `double`
    /// when a second half of the same block completes its cell, and since step M1 (ADR 0036
    /// amendment) the vertical halves `north`, `south`, `east`, `west`, placed while sneaking
    /// on a side. Its shapes are written for the bottom half: `top` is them flipped, a
    /// vertical half them turned against its side, `double` both together.
    HalfCell,
    /// A placed block may take this block's cell (a thin cover, a low cross block): shared.
    Replaceable,
    /// The block needs a support (step B1-10): refused where it has none, broken by the server
    /// when it loses it. `side` is a side of the block's local frame, turned with each state;
    /// `area` the part of that face the neighbour must offer (step B3-5a): `full` (the
    /// default, written or not) or `area([(u0, v0, u1, v1)])` as in `support`. Per type (root
    /// list only).
    RequiresSupport {
        side: SupportSide,
        #[serde(default)]
        area: Option<SupportSpec>,
        /// The blocks it may stand on (`on: ["ns:block", "ns:other"]`, full names,
        /// each a block of the pack; step B3-5a); empty or left out: any block offering the
        /// area.
        #[serde(default)]
        on: Vec<String>,
    },
    /// The block connects to the blocks of its group (`namespace:name`, any pack's: connected
    /// blocks of two mods may share one), for the shapes of B3. Per type (root list only).
    Connects { group: String },
    /// The state's collision and selection shapes (step B3-1b, ADR 0034), in the block's local
    /// frame; a field left out keeps its default (`shapes.rs`).
    Shape {
        #[serde(default)]
        collision: Option<ShapeSpec>,
        #[serde(default)]
        selection: Option<ShapeSpec>,
    },
    /// The support the state offers on the faces it names, in the local frame; the others
    /// offer what the collision covers (step B3-1b).
    Support {
        #[serde(deserialize_with = "shapes::unique_faces")]
        faces: BTreeMap<LocalFace, SupportSpec>,
    },
    /// The block forms corners with its neighbours (step B3-6a, ADR 0034's
    /// connections, derived when read): its four corner variants are made at load from its
    /// shape (an outer corner is the shape and the same turned a quarter in common, an inner
    /// one both together), and `BlockRegistry::corner_at` picks one from the front and back
    /// neighbours. Needs `orientable(family: horizontal)`. Per type (root list only).
    Corners,
    /// An interact swings `property` (ADR 0041, a gate): an enum of three values declared in
    /// `properties`, read by position, closed then open toward the front then toward the
    /// back; from closed it opens away from the player, open it closes. The type needs
    /// `orientable(family: horizontal)` (the sides are its facing's). Its one owner (ADR 0041:
    /// one owner per property). Per type (root list only).
    Swing { property: String },
    /// A press (the use key on the block) changes `property`, one declared in `properties`
    /// (ADR 0041, amendment of 2026-12-22): `action` is `toggle` (a `bool`), `cycle()`
    /// (`values`: only those, in that order; `wraps`: true) or `set(value: "...")` (`from`: only
    /// from those). `faces`: the sides of the local frame it answers on, turned with each state
    /// (every one when left out). `sneaking`: `refused` (a sneaking player places against it,
    /// the ordinary), `either` or `required`. `revert: (after_ms: 1500)`: that long after the last
    /// press the property goes back by itself, to the default state's value or to the one `to`
    /// names; a `toggle` then answers at rest only. What changes is the state's: its light, shapes and
    /// looks come from permutations. The property's one owner. Per type (root list only).
    Interact {
        property: String,
        action: InteractAction,
        #[serde(default)]
        faces: Option<Vec<LocalFace>>,
        #[serde(default)]
        sneaking: Sneaking,
        #[serde(default)]
        revert: Option<InteractRevert>,
    },
    /// Its sides join the connected blocks of these groups (ADR 0041: a gate between connected
    /// blocks): its left and right, across its `orientable(family: horizontal)` facing,
    /// whatever its other properties. Each a declared block tag (ADR 0040) in reach. Per type
    /// (root list only).
    Joins { groups: Vec<String> },
    /// A connected block (ADR 0034 amendment of 2026-12-19): its `post` (boxes in
    /// sixteenths, the state's own shapes) and one `arm` toward its local front (north, −Z);
    /// the loader makes its 16 variants, the post with the arm turned toward each side its
    /// neighbours join (`BlockRegistry::connection_mask`: blocks of its `connects` group, and
    /// full faces unless `full_faces: false`); with `straight_post: false` (a wall, the owner's
    /// choice of 2026-12-19) a straight line, joined on two opposite sides only, drops its
    /// post and its arms meet in one smooth wall. Needs `connects`; never with `corners`,
    /// `shape`, `orientable`, `half` or `half_cell`; nothing rises past the cell (one block tall,
    /// the owner's choice). Per type (root list only).
    Connected {
        post: Vec<[u8; 6]>,
        arm: Vec<[u8; 6]>,
        #[serde(default = "joins_full_faces")]
        full_faces: bool,
        #[serde(default = "keeps_its_post")]
        straight_post: bool,
    },
    /// A tapered stack (caves step C7, ADR 0034 amendment): its `base` (the part attached
    /// to the rock), `middle` and `tip` (boxes in sixteenths, authored standing, rising
    /// from the floor); the loader makes each state's variants, the part each segment shows
    /// chosen when read by the cells below and above it (`BlockRegistry::connection_mask`,
    /// blocks of its `connects` group): rock on the attached side and more stack on the other
    /// is the base, stack on both the middle, nothing beyond the tip; `half=top` hangs it from
    /// the ceiling. Needs `half` and `connects`; never with `corners`, `connected`, `shape`,
    /// `orientable` or `half_cell`; nothing rises past the cell. Per type (root list only).
    Tapered {
        base: Vec<[u8; 6]>,
        middle: Vec<[u8; 6]>,
        tip: Vec<[u8; 6]>,
    },
    /// The light the state emits (ADR 0042): `level` from 0 (dark: a permutation turning a
    /// lit state off) to 15, tinted by `color` (sRGB bytes, white when left out), each of red,
    /// green and blue scaled by it (`game_voxel::Emission::of_level`). Per state: a block with
    /// a `lit` property glows through its permutation.
    Light {
        level: u8,
        #[serde(default)]
        color: Option<[u8; 3]>,
    },
    /// The most sky light entering the block (ADR 0042 amendment of 2026-12-20: leaves), a
    /// level from 1 to 14; what it takes from block light is [`Self::Dampens`]. One per block
    /// type.
    SkyCap { level: u8 },
    /// What the state takes from the block light entering it (ADR 0042 amendment of 2026-12-23),
    /// in levels, 0 to 15, on top of the one level light loses from any cell to the next:
    /// `level` from red, green and blue alike, or a channel's own `red`, `green` or `blue` in its
    /// place, so a pane may let one colour through. Per state (one that closes takes more); its
    /// own `light` is never dampened, and the sky's is `sky_cap`.
    Dampens {
        #[serde(default)]
        level: Option<u8>,
        #[serde(default)]
        red: Option<u8>,
        #[serde(default)]
        green: Option<u8>,
        #[serde(default)]
        blue: Option<u8>,
    },
    /// Trait (ADR 0034 amendment of 2026-12-21): a branching block, a structure of branches
    /// of varying thickness that join their own type, whatever a pack grows with it. It
    /// generates the reserved property `radius`, 1 to
    /// [`game_voxel::MAX_BRANCH_RADIUS`] (8, the full cube, the default), each state a centred
    /// core of that half-width in sixteenths; its arms toward its neighbours are derived when
    /// read (`BlockRegistry::branch_arms`: toward the same type at the thinner radius, down
    /// toward a full face). `solid_from` (1 to 9) is the thinnest radius that collides: thinner
    /// branches are selected but walked through (9: nothing collides). Below radius 8 a state
    /// hides nothing and offers no support. Never with `orientable`, `half`, `half_cell`,
    /// `corners`, `connected`, `tapered`, `connects`, `shape`, `support` or
    /// `requires_support`: its shape is its core and arms, and what holds the structure up
    /// is its link to the ground (ADR 0045), not a cell. Per type (root list only).
    Branching { solid_from: u8 },
    /// The block is a member of a structure that falls at once when it loses the ground
    /// (ADR 0045): breaking a member removes, in one server event, every part of the
    /// structure no longer linked to the ground, at most `cap` cells (1 to
    /// [`MAX_COLLAPSE_CELLS`], and never past the server's `collapse_max_cells`), with the
    /// cells it `owns` around its members. Blocks of one `structure` (a `namespace:name` id)
    /// are members together; two members are linked when face neighbours (a branching
    /// member: when its arms join). Server only: clients see the cells change. Per type (root
    /// list only).
    Collapse {
        structure: String,
        cap: u16,
        #[serde(default)]
        owns: Option<CollapseOwns>,
    },
    /// Trait: the block remembers whether a player placed it (the owner's choice of
    /// 2026-12-21, ADR 0045's open point): it generates `placed`, `false` (the default, what
    /// world generation writes) or `true` (`game_sim::placement_state` writes it for a block
    /// a player places). Mechanisms read it: a collapse never takes a placed cell a structure
    /// owns, so a player's build of such blocks stays. Per type (root list only).
    Placed,
    /// Trait (ADR 0047): the block is a fluid. It generates the reserved properties
    /// `fluid_level` (0 a source, 1 to 7 flowing) and `fluid_falling` (the same fluid above it), and every state is
    /// `LIQUID`: never solid nor opaque, kept in a chunk's fluid layer. `spread` says how it
    /// flows (server), `motion` how it moves a body in it (shared, predicted), `contact` what
    /// it does to a body in it (server), `reactions` what it makes with other fluids (server).
    /// Never with another trait nor any shape component:
    /// its cells take the shape its level gives. Per type (root list only).
    Fluid {
        spread: FluidSpread,
        motion: FluidMotionSpec,
        contact: FluidContact,
        #[serde(default)]
        reactions: Vec<FluidReaction>,
    },
    /// A fluid may share the block's cells (ADR 0047): every state whose collision is not
    /// the full cube holds one (`BlockRegistry::holds_fluid`); placed into a fluid it keeps the
    /// fluid, and breaking it leaves the fluid in place. A block without it displaces a fluid.
    /// Never on a fluid. Per type (root list only).
    HoldsFluid,
    /// The block comes down when nothing is left under it (ADR 0045, amendment of 2026-12-22):
    /// the whole run of the same block above it moves in one server event, through air and
    /// `replaceable` blocks, to the first block that stops it. `area` is the part of its
    /// underside that block must offer (`full`, the default, or `area([(u0, v0, u1, v1)])` as in
    /// `support`); `delay_ms` how long it hangs first; `max_distance` the most cells it comes
    /// down, past which it breaks (the server's bound alone when left out); `bad_landing` what
    /// becomes of it on a block that offers less than `area` (`breaks`, the default, `rests`, or
    /// `becomes("ns:block")`); `in_fluid` what a fluid does to it (`sinks`, the default: it goes
    /// down through it; `floats`: it rests on it; `becomes("ns:block")`: it goes down through it
    /// and is that block where it lands in it); `becomes` the block it is once landed. `span` lets
    /// it stay over nothing: at most that many cells sideways, through blocks that span too, to
    /// one that stands on something or to a full side of a block that never falls; past it, it
    /// caves in. `chance` (0.001 to 1, the default) is how likely it is to come down each time
    /// something near it changes, once nothing holds it. A block
    /// placed on one that offers less than `area` stays: only a landing is judged. Server only:
    /// clients see the cells change. Never with `requires_support` (two answers to one lost
    /// support), `half_cell` (a half shares its cell), `branching`, `collapse` (each says what
    /// brings it down) nor on a fluid. Per type (root list only).
    Falls {
        #[serde(default)]
        area: Option<SupportSpec>,
        #[serde(default)]
        delay_ms: u32,
        #[serde(default)]
        max_distance: Option<u16>,
        #[serde(default)]
        bad_landing: BadLanding,
        #[serde(default)]
        in_fluid: InFluid,
        #[serde(default)]
        becomes: Option<String>,
        #[serde(default)]
        span: u8,
        #[serde(default)]
        chance: Option<Chance>,
    },
    /// A fluid flowing into the block's cell washes it away (ADR 0047, step W7): `by` names the
    /// fluids that do (every one when left out). A block a fluid may share a cell with
    /// (`holds_fluid`) stays where it may, so the two never go together; without either a
    /// fluid flows around the block. Server only: clients see the cell change. Never on a
    /// fluid. Per type (root list only).
    Floodable {
        #[serde(default)]
        by: Option<Vec<String>>,
    },
    /// The block left in its place when it goes (ADR 0033, amendment of 2026-12-23), each a full
    /// name: `on_break` when a player breaks it, `on_wash` when a fluid washes it away (with
    /// `floodable`), `on_unsupported` when what held it is gone (with `requires_support`). One at
    /// least; a loss left out leaves nothing. What is left keeps the value of each property both
    /// blocks have, where it has that value too (`keeps: false`: its default state). Nothing is
    /// left where it would not stand, nor, without a player's break to refuse, where one stands.
    /// Shared: a player's break is predicted. Never with `half_cell` (a half shares its cell) nor
    /// on a fluid. Per type (root list only).
    Becomes {
        #[serde(default)]
        on_break: Option<String>,
        #[serde(default)]
        on_wash: Option<String>,
        #[serde(default)]
        on_unsupported: Option<String>,
        #[serde(default)]
        keeps: Option<bool>,
    },
    /// Trait (ADR 0056): the block fills several cells, placed, pressed and broken as one. It
    /// generates `part`: 0 in the cell it is placed in, then one value per cell of `cells`, in
    /// their order, for its permutations (`when: { "part": "1" }`: that part's shape, light...).
    /// A cell is written from the first one in the block's own frame (+X to its right, +Y up, -Z
    /// its front) and turns with the state: 1 to 15 of them, 8 cells away at most, each touching
    /// another part by a face. `anchors`: the parts that may take the cell a placement chose, in
    /// the order they are tried (`[0]` when left out). `replaces: false`: its other parts take no
    /// `replaceable` block's place. `supported_parts`: those that need the block's
    /// `requires_support` (every one when left out, but for a part whose support is another part).
    /// A part that misses one beside it breaks, so whatever takes one takes them all.
    MultiCell {
        cells: Vec<[i8; 3]>,
        #[serde(default)]
        anchors: Option<Vec<u8>>,
        #[serde(default)]
        replaces: Option<bool>,
        #[serde(default)]
        supported_parts: Option<Vec<u8>>,
    },
    /// Trait (ADR 0057): the block pushes those before it, one cell at a time. It generates
    /// `extended`, how far out it is: 0, at rest, to `reach` (1 to 8 cells, 1 when left out). The
    /// states `when` matches (`when: { "on": true }`, never `extended`) want to be out, the others
    /// back. `direction`: the side of the block's local frame it goes out to, turned with each
    /// state (`front`). `strength`: the weight it moves at once (1 to 64, 12). `pulls` (false): it
    /// takes the block before its head along when it goes back. `head` and `shaft`: the blocks it
    /// holds out, by full name, turned as it is, in the last cell it is out to and in those before;
    /// none: they stay empty. `delay_ms` (0 to 60000, 0): how long it waits before it starts, each
    /// way; `step_ms` (0 to 10000, 100): how long one cell takes. Nothing moves when all of it
    /// cannot.
    Pushes {
        when: BTreeMap<String, Condition>,
        #[serde(default)]
        direction: Option<LocalFace>,
        #[serde(default)]
        reach: Option<u8>,
        #[serde(default)]
        strength: Option<u8>,
        #[serde(default)]
        pulls: bool,
        #[serde(default)]
        head: Option<String>,
        #[serde(default)]
        shaft: Option<String>,
        #[serde(default)]
        delay_ms: u32,
        #[serde(default)]
        step_ms: Option<u32>,
    },
    /// How the state takes a push (ADR 0057). `reaction`: `moves` (when left out), `pushed` (it
    /// goes when pushed, nothing pulls it or sticks to it), `breaks` (it leaves nothing) or
    /// `stays` (it stops the push). `weight`: what it takes of a push's strength (1 to 64, 1).
    /// `sticks`: the neighbours it takes along: `none`, `all`, `same` (its own type), `only([..])`
    /// or `but([..])` (full names, or tags: `#ns:tag`); two blocks that both stick go together
    /// only when each takes the other. Without the component a block moves, but a `replaceable`
    /// one breaks, and one that nothing breaks or a member of a structure stays. Per state.
    Push {
        #[serde(default)]
        reaction: PushReaction,
        #[serde(default)]
        weight: Option<u8>,
        #[serde(default)]
        sticks: Sticks,
    },
    /// How the state moves a body walking, jumping or landing on it (ADR 0051): `slip` in
    /// thousandths of slipperiness (600, ordinary ground, to 990), `speed` and `jump` in
    /// thousandths of the ordinary top speed and jump height (up to 2000), `bounce` in
    /// hundredths of the landing speed kept going back up (up to 100), `sneak_bounce` the same
    /// for a sneaking body (0: it lands), `bounce_max` the highest a rebound rises, in blocks
    /// (0 to 64; no cap when left out), `sprint` (true) whether one may sprint on it. A field
    /// left out keeps ordinary ground's value. Per state: a permutation may set it.
    Surface {
        #[serde(default)]
        slip: Option<u16>,
        #[serde(default)]
        speed: Option<u16>,
        #[serde(default)]
        jump: Option<u16>,
        #[serde(default)]
        bounce: Option<u8>,
        #[serde(default)]
        sneak_bounce: Option<u8>,
        #[serde(default)]
        bounce_max: Option<Height>,
        #[serde(default)]
        sprint: Option<bool>,
    },
    /// A body with its feet in the state's cell climbs (ADR 0051). Speeds in blocks per second,
    /// 0 to 20: `up` going up (2.35 when left out), `down` the slide without a key (3; 0 stays
    /// in place), `sideways` (3), `sneak_down` while sneaking (0: holds). `push` (true): walking
    /// into something goes up; `jump` (true): holding jump does, else jump is the ordinary one.
    /// With neither, the block only slows a fall. A block whose collision fills its cell never
    /// lets the feet in. Per state: a permutation's replaces the root's whole.
    Climbable {
        #[serde(default)]
        up: Option<Speed>,
        #[serde(default)]
        down: Option<Speed>,
        #[serde(default)]
        sideways: Option<Speed>,
        #[serde(default)]
        sneak_down: Option<Speed>,
        #[serde(default)]
        push: Option<bool>,
        #[serde(default)]
        jump: Option<bool>,
    },
    /// The state slows a body inside its cell (ADR 0051). `speed` is what is left of the
    /// horizontal speed and `jump` of the jump height, in thousandths (1000 when left out;
    /// `jump: 0`: no jump); `fall` and `rise` the fastest it goes down and up, in blocks per
    /// second (0 to 60, 60 when left out: no limit); `sprint` (true) whether one may sprint in
    /// it, `sneaking` (true) whether it slows a sneaking body too. In several such cells, each
    /// value is the strongest's. Climbing and a lift are not slowed. Per state.
    Drag {
        #[serde(default)]
        speed: Option<u16>,
        #[serde(default)]
        fall: Option<Speed>,
        #[serde(default)]
        rise: Option<Speed>,
        #[serde(default)]
        jump: Option<u16>,
        #[serde(default)]
        sprint: Option<bool>,
        #[serde(default)]
        sneaking: Option<bool>,
    },
    /// The state carries along a body standing on it (ADR 0051): at `speed` blocks per second
    /// (0 to 20, 2 when left out) towards `direction`, a side of the block's local frame turned
    /// with each state (`front`); its own walk adds to it. `walking` (true): also a body that
    /// walks, else only one standing still; `sneaking` (true): also a sneaking one. A state
    /// whose turn points `direction` up or down carries nothing. Per state.
    Carries {
        #[serde(default)]
        speed: Option<Speed>,
        #[serde(default)]
        direction: Option<LocalFace>,
        #[serde(default)]
        walking: Option<bool>,
        #[serde(default)]
        sneaking: Option<bool>,
    },
    /// The state pushes a body in its cell (ADR 0051) to `speed` blocks per second (0 to 20, 5
    /// when left out) towards `direction`, a side of the block's local frame turned with each
    /// state (`up`), in `time_ms` from rest (0 to 10000, 500; 0: at once). `reach` (0 to 16, 0):
    /// also in that many cells before it, until a block that collides; `fades` (false): weaker
    /// with the distance. `floats` (false): a sideways push also holds the body's weight.
    /// `sneaking` (true): also a sneaking body. Walking against it loses its speed, so a strong
    /// one carries a walker back; opposite ones subtract. Per state.
    Lift {
        #[serde(default)]
        speed: Option<Speed>,
        #[serde(default)]
        direction: Option<LocalFace>,
        #[serde(default)]
        time_ms: Option<u16>,
        #[serde(default)]
        reach: Option<u8>,
        #[serde(default)]
        fades: Option<bool>,
        #[serde(default)]
        floats: Option<bool>,
        #[serde(default)]
        sneaking: Option<bool>,
    },
    /// What the block does when something happens to it (ADR 0058): a list of rules, at most 16,
    /// each `(on: [..], when: {..}, if: .., do: [..])`. `on`: what it answers, one of `pressed`,
    /// `changed`, `beside(sides)`, `told(word, from)`, `after(ms)`, `loaded`, `stepped_on`,
    /// `stepped_off`, `entered` and `left`. `when`: the states it answers in (all). `if`: what has
    /// to be true (`beside(blocks, when, sides, at_least)`,
    /// `near(blocks, when, within, up, down, at_least)`, `sky_open`, `filled(by)`, `occupied`,
    /// `chance(percent)`, `all`, `any`, `not`). `do`: `change(property, action)`, as a press
    /// writes it, `turn_into(block, keeps)`, `tell(word, sides)`. An event runs one rule, the
    /// first of the file that answers it; sides are the block's own, turned with its state. The
    /// server alone runs them, where some player holds the chunk. Per type (root list only).
    Responds { rules: Vec<Response> },
    /// The block changes by itself as time passes (ADR 0053), its chunk loaded or not. `property`:
    /// one its file declares, whose values are its stages, in their order (none: it has one stage,
    /// then becomes another block). `stages`: how long each that ends lasts, from a second to a year
    /// (`s(30)`, `min(20)`, `h(2)`, `ms(1500)`), one written alone being every one's. `jitter` (0):
    /// each is up to so many hundredths (50 at most) shorter or longer, drawn for each cell.
    /// `needs`: it waits while one of these does not hold; `speeds`: `(if: .., percent: ..)`, each
    /// that holds makes it slower or faster (1 to 1000, at most 8): the tests of a `responds` but
    /// `occupied` and `chance`. `on_complete`: `stops` in the last stage (the default), `restarts`
    /// from the first, or `becomes(block, keeps)`. `while_unloaded` (true): the time its chunk is
    /// not loaded counts, up to what the server allows. Whatever else changes the property (a
    /// press, a rule) moves it to the beginning of that stage, and it goes on from there. Per type
    /// (root list only).
    Timed {
        #[serde(default)]
        property: Option<String>,
        stages: Vec<TimedSpan>,
        #[serde(default)]
        jitter: u8,
        #[serde(default)]
        needs: Vec<ResponseTest>,
        #[serde(default)]
        speeds: Vec<TimedSpeed>,
        #[serde(default)]
        on_complete: TimedEnd,
        #[serde(default)]
        while_unloaded: Option<bool>,
    },
    /// The block takes the cells around it (ADR 0060): one of `onto` (full names, or tags: `#ns:tag`)
    /// becomes this one, `after` so long (`s(30)`, `min(5)`: a second to a day) with a cover in reach.
    /// `within` (1), `up` (1), `down` (1): how far across, above and below the cover the cell may be,
    /// 4 at most and 512 cells in all; `at_least` (1): how many covers have to reach it. `jitter` (50,
    /// the most): up to so many hundredths shorter or longer, drawn for each cell. `needs`: what a cover needs to count, its
    /// sides its own; `target_needs`: what the cell to take needs, its sides the world's: the tests of
    /// a `responds` but `occupied` and `chance`. `keeps` (true): it takes the values of the properties
    /// both have. A cell is looked at when something changes near it, and when its chunk loads if it
    /// was changed since it was generated: one that nothing changes near stays as it is. The time its
    /// chunk is not loaded does not count. Per type (root list only).
    Spreads {
        onto: Vec<String>,
        #[serde(default = "spreads::one")]
        within: u8,
        #[serde(default = "spreads::one")]
        up: u8,
        #[serde(default = "spreads::one")]
        down: u8,
        #[serde(default)]
        at_least: Option<u16>,
        after: TimedSpan,
        #[serde(default)]
        jitter: Option<u8>,
        #[serde(default)]
        needs: Vec<ResponseTest>,
        #[serde(default)]
        target_needs: Vec<ResponseTest>,
        #[serde(default)]
        keeps: Option<bool>,
    },
    /// A mod's server-side logic (ADR 0013): never read by the client nor by prediction.
    Script {
        id: String,
        #[serde(deserialize_with = "parse::script_params")]
        params: ScriptParam,
    },
}

/// A speed as a pack writes it, in blocks per second (any number a file may hold: checked where
/// it is compiled).
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(transparent)]
pub struct Speed(pub f64);

// Compared as the file wrote it; a NaN is refused before anything compares it.
impl Eq for Speed {}

/// A height as a pack writes it, in blocks (as [`Speed`]: checked where it is compiled).
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(transparent)]
pub struct Height(pub f64);

// As [`Speed`]'s.
impl Eq for Height {}

/// How likely something is, 0 to 1, as a pack writes it (as [`Speed`]: checked where it is
/// compiled).
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(transparent)]
pub struct Chance(pub f64);

// As [`Speed`]'s.
impl Eq for Chance {}

/// The most cells one collapse removes (ADR 0045): the bound of a `collapse` component's
/// `cap`; a server may lower it (`collapse_max_cells`), never raise it.
pub const MAX_COLLAPSE_CELLS: u16 = 4096;

/// The most blocks a `collapse` component's `owns` names.
pub const MAX_OWNED_BLOCKS: usize = 16;

/// The cells a `collapse` member owns (ADR 0045's ownership stamps): cells holding one of
/// `blocks` within the disc `radius` (cells with `dx² + dz² <= r² + r`) and `height` layers up
/// and down of a member whose branching radius is `around` or less (a member that is not
/// branching: always). When members fall, an owned cell stamped by a fallen member and by no
/// member left goes with them. The disc is a feature cover's (`cover_offsets`), so a pack
/// gives its members the cover its generated structures carry.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollapseOwns {
    /// The owned blocks, full names of blocks of the pack.
    pub blocks: Vec<String>,
    /// Members of this branching radius or thinner own cells (1 to 8).
    pub around: u8,
    /// The disc's reach sideways (0 to 4).
    pub radius: u8,
    /// Its reach up and down (0 to 3).
    pub height: u8,
}

/// How a fluid flows (ADR 0047), as Minecraft's rules read it: server data. A step moves the
/// fluid one cell, down first, else sideways toward the nearest way down within
/// `slope_search` cells, losing `drop_off` levels per cell sideways.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidSpread {
    /// The time between two steps of a spreading cell, in milliseconds (1 to
    /// [`MAX_FLUID_DELAY_MS`]).
    pub delay_ms: u32,
    /// The time before an unfed flowing cell thins, in milliseconds (1 to
    /// [`MAX_FLUID_DELAY_MS`]): shorter than `delay_ms` drains faster than it spreads.
    pub drain_delay_ms: u32,
    /// How many levels it loses per cell sideways (1 to 7): its reach is `7 / drop_off` cells.
    pub drop_off: u8,
    /// How far it looks for a way down before spreading evenly (0 to 8 cells; 0: it spreads
    /// evenly).
    pub slope_search: u8,
    /// Whether a new source forms between sources, and how.
    #[serde(default)]
    pub renewable: Option<FluidRenewal>,
}

/// When a flowing cell becomes a source (ADR 0047): `sources` horizontal neighbours are
/// sources (2 to 4) and, with `needs_support`, the cell below is a source or holds it up.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidRenewal {
    pub sources: u8,
    pub needs_support: bool,
}

/// How a fluid moves a body in it (ADR 0047), as a pack writes it: half-lives in
/// milliseconds, terminal speeds in blocks per second (0 to 20). Compiled into
/// [`game_voxel::FluidMotion`].
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidMotionSpec {
    pub half_life_ms: u16,
    pub sprint_half_life_ms: u16,
    pub swim: f64,
    pub sprint: f64,
    pub rise: f64,
    pub sink: f64,
    pub current: f64,
}

impl Eq for FluidMotionSpec {}

impl FluidMotionSpec {
    /// The compiled motion, or what is out of range.
    fn compile(&self) -> Result<game_voxel::FluidMotion, Vec<String>> {
        let mut problems = Vec::new();
        let max_speed = f64::from(game_voxel::MAX_FLUID_SPEED) / 1000.0;
        let mut speed = |name: &str, value: f64| {
            if value.is_finite() && (0.0..=max_speed).contains(&value) {
                // In range: at most 20,000 thousandths, exact for a u16.
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "checked to lie in 0 to 20,000 just above"
                )]
                let thousandths = (value * 1000.0).round() as u16;
                thousandths
            } else {
                problems.push(format!(
                    "`{name}: {value}` is not a speed from 0 to {max_speed} blocks per second"
                ));
                0
            }
        };
        let motion = game_voxel::FluidMotion {
            half_life_ms: self.half_life_ms,
            sprint_half_life_ms: self.sprint_half_life_ms,
            swim: speed("swim", self.swim),
            sprint: speed("sprint", self.sprint),
            rise: speed("rise", self.rise),
            sink: speed("sink", self.sink),
            current: speed("current", self.current),
        };
        for (name, ms) in [
            ("half_life_ms", self.half_life_ms),
            ("sprint_half_life_ms", self.sprint_half_life_ms),
        ] {
            if !(1..=game_voxel::MAX_FLUID_HALF_LIFE_MS).contains(&ms) {
                problems.push(format!(
                    "`{name}: {ms}` is not a time from 1 to {} milliseconds",
                    game_voxel::MAX_FLUID_HALF_LIFE_MS
                ));
            }
        }
        if problems.is_empty() {
            Ok(motion)
        } else {
            Err(problems)
        }
    }
}

/// What a fluid does to a body in it (ADR 0047): server data, acting once health and fire
/// exist.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidContact {
    /// A body whose eyes are in it can breathe.
    pub breathable: bool,
    /// Health points it takes per second from a body in it (0 to 100).
    pub damage: u8,
    /// It sets a body in it on fire.
    pub ignites: bool,
    /// It puts out a burning body in it.
    pub extinguishes: bool,
    /// Falling into it cancels the fall's damage.
    pub resets_fall: bool,
}

/// What a fluid makes where it touches another fluid or a block (ADR 0047, steps W7 and W11):
/// server data. The first of a fluid's reactions that applies acts.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidReaction {
    /// The other: a fluid or a block, a full name.
    pub with: String,
    /// Which cells of the other fluid count; left out with a block.
    #[serde(default)]
    pub with_state: FluidSourceState,
    /// Where the other must be.
    pub side: FluidSide,
    /// Which of this fluid's cells react.
    #[serde(default)]
    pub state: FluidSourceState,
    /// Whose cell is turned. A fluid's cell that a block shares is never turned, nor is a
    /// block's cell of two parts.
    #[serde(default)]
    pub turns: FluidTurns,
    /// What the cell becomes.
    pub gives: FluidOutcomes,
    /// How long the contact lasts before it acts, in milliseconds (0 to
    /// [`MAX_FLUID_DELAY_MS`]; 0: at once). The fluid goes on flowing meanwhile.
    #[serde(default)]
    pub delay_ms: u32,
}

/// Where a reaction looks for the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidSide {
    /// In one of the four cells around.
    Beside,
    Above,
    /// Under it: this fluid lies or fell on the other.
    Below,
    /// In any of the six.
    Any,
}

/// Which cells of a fluid react.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidSourceState {
    #[default]
    Any,
    Source,
    Flowing,
}

/// Which cell a reaction turns.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidTurns {
    /// This fluid's.
    #[default]
    Own,
    /// The one it touches.
    Other,
}

/// What a reaction gives: one name, or one of a list drawn by weight.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluidOutcomes(pub Vec<FluidOutcome>);

/// One of the things a reaction may give, `weight` times as often as one of weight 1.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidOutcome {
    /// A block, or a fluid (its source), a full name.
    pub name: String,
    pub weight: u32,
}

/// The most reactions a fluid has.
pub const MAX_FLUID_REACTIONS: usize = 16;

/// The most things one reaction may give, and the greatest weight of one.
pub const MAX_FLUID_OUTCOMES: usize = 16;
pub const MAX_FLUID_OUTCOME_WEIGHT: u32 = 10_000;

/// The most fluids a `floodable` block names.
pub const MAX_FLOODING_FLUIDS: usize = 16;

/// Which fluids wash a block type away, from its `floodable` (ADR 0047), as the server reads
/// it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Flooding {
    /// These fluids (type names); every one when `None`.
    pub by: Option<Vec<String>>,
}

/// The longest delay of a fluid's step, in milliseconds.
pub const MAX_FLUID_DELAY_MS: u32 = 60_000;

/// A block type's `fluid` trait as the server reads it (ADR 0047): how it flows and what it
/// does to a body in it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluidRule {
    pub spread: FluidSpreadRule,
    pub contact: FluidContact,
    /// What it makes with other fluids, in order: the first that applies.
    pub reactions: Vec<FluidReaction>,
}

/// A fluid's spread, checked (the `Deserialize` form owns no `Copy`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FluidSpreadRule {
    pub delay_ms: u32,
    pub drain_delay_ms: u32,
    pub drop_off: u8,
    pub slope_search: u8,
    pub renewable: Option<FluidRenewal>,
}

/// What is wrong with a `fluid` component on its own.
fn fluid_problems(
    spread: &FluidSpread,
    motion: &FluidMotionSpec,
    contact: &FluidContact,
    reactions: &[FluidReaction],
) -> Vec<String> {
    let mut problems = Vec::new();
    if reactions.len() > MAX_FLUID_REACTIONS {
        problems.push(format!(
            "`reactions` has {} rows, past {MAX_FLUID_REACTIONS}",
            reactions.len()
        ));
    }
    for reaction in reactions {
        let FluidOutcomes(gives) = &reaction.gives;
        if gives.is_empty() || gives.len() > MAX_FLUID_OUTCOMES {
            problems.push(format!(
                "a reaction `gives` {} things: from 1 to {MAX_FLUID_OUTCOMES}",
                gives.len()
            ));
        }
        for outcome in gives {
            if !(1..=MAX_FLUID_OUTCOME_WEIGHT).contains(&outcome.weight) {
                problems.push(format!(
                    "a reaction gives `{}` with `weight: {}`: from 1 to \
                     {MAX_FLUID_OUTCOME_WEIGHT}",
                    outcome.name, outcome.weight
                ));
            }
        }
        if reaction.delay_ms > MAX_FLUID_DELAY_MS {
            problems.push(format!(
                "a reaction's `delay_ms: {}` is past {MAX_FLUID_DELAY_MS} milliseconds",
                reaction.delay_ms
            ));
        }
    }
    for (name, ms) in [
        ("delay_ms", spread.delay_ms),
        ("drain_delay_ms", spread.drain_delay_ms),
    ] {
        if !(1..=MAX_FLUID_DELAY_MS).contains(&ms) {
            problems.push(format!(
                "`spread.{name}: {ms}` is not a time from 1 to {MAX_FLUID_DELAY_MS} milliseconds"
            ));
        }
    }
    if !(1..=game_voxel::MAX_FLUID_LEVEL).contains(&spread.drop_off) {
        problems.push(format!(
            "`spread.drop_off: {}` is not a number of levels from 1 to {}",
            spread.drop_off,
            game_voxel::MAX_FLUID_LEVEL
        ));
    }
    if spread.slope_search > 8 {
        problems.push(format!(
            "`spread.slope_search: {}` is past 8 cells",
            spread.slope_search
        ));
    }
    if let Some(renewal) = spread.renewable
        && !(2..=4).contains(&renewal.sources)
    {
        problems.push(format!(
            "`spread.renewable.sources: {}` is not a number of sources from 2 to 4",
            renewal.sources
        ));
    }
    if let Err(more) = motion.compile() {
        problems.extend(more.into_iter().map(|problem| format!("motion: {problem}")));
    }
    if contact.damage > 100 {
        problems.push(format!(
            "`contact.damage: {}` is past 100 health points per second",
            contact.damage
        ));
    }
    problems
}

/// Its `fluid` trait's shared motion (ADR 0047), `None` without it or when [`check`] reports
/// it.
pub(super) fn type_fluid(block: &BlockEntry) -> Option<game_voxel::FluidMotion> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Fluid { motion, .. } => motion.compile().ok(),
            _ => None,
        })
}

/// Whether it declares `holds_fluid` (ADR 0047).
pub(super) fn type_holds_fluid(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::HoldsFluid))
}

/// Its `fluid` trait's server data (ADR 0047), when it has one.
pub(super) fn type_fluid_rule(block: &BlockEntry) -> Option<FluidRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Fluid {
                spread,
                contact,
                reactions,
                ..
            } => Some(FluidRule {
                spread: FluidSpreadRule {
                    delay_ms: spread.delay_ms,
                    drain_delay_ms: spread.drain_delay_ms,
                    drop_off: spread.drop_off,
                    slope_search: spread.slope_search,
                    renewable: spread.renewable,
                },
                contact: *contact,
                reactions: reactions.clone(),
            }),
            _ => None,
        })
}

/// Its `floodable` component (ADR 0047), when it has one.
pub(super) fn type_flooding(block: &BlockEntry) -> Option<Flooding> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Floodable { by } => Some(Flooding { by: by.clone() }),
            _ => None,
        })
}

/// What is wrong with the names `block`'s fluid reactions and `floodable` give, once every
/// pack is loaded (`named` answers what a name is, `None` for no block): a pack may name
/// another's blocks.
pub(super) fn fluid_name_problems<'a>(
    block: &BlockEntry,
    named: impl Fn(&str) -> Option<Named<'a>>,
    turned: &Turned,
) -> Vec<ContentError> {
    let is_fluid = |name: &str| named(name).map(|named| named.fluid);
    let mut errors = Vec::new();
    for placed in &block.components {
        let mut report = |message: String| {
            errors.push(ContentError::Component {
                file: block.file.clone(),
                line: placed.line,
                col: placed.col,
                at: placed.component.name().to_owned(),
                message,
            });
        };
        match &placed.component {
            Component::Fluid { reactions, .. } => {
                for reaction in reactions {
                    for message in reaction_problems(&block.name, reaction, &named, turned) {
                        report(message);
                    }
                }
            }
            Component::Floodable { by: Some(by) } => {
                if by.is_empty() || by.len() > MAX_FLOODING_FLUIDS {
                    report(format!(
                        "`by` names {} fluids: from 1 to {MAX_FLOODING_FLUIDS}, or left out for \
                         every one",
                        by.len()
                    ));
                }
                for name in by.iter().filter(|name| is_fluid(name) != Some(true)) {
                    report(format!(
                        "`by` names `{name}`, which is no fluid of the packs"
                    ));
                }
            }
            _ => {}
        }
    }
    errors
}

/// What is wrong with the names of one reaction of the fluid `own`.
fn reaction_problems<'a>(
    own: &str,
    reaction: &FluidReaction,
    named: &impl Fn(&str) -> Option<Named<'a>>,
    turned: &Turned,
) -> Vec<String> {
    let with = &reaction.with;
    let Some(other) = named(with).filter(|_| with != own) else {
        return vec![format!(
            "a reaction `with` `{with}`, which is no other fluid nor block of the packs"
        )];
    };
    let mut problems = Vec::new();
    if !other.fluid && reaction.with_state != FluidSourceState::Any {
        problems.push(format!(
            "a reaction's `with_state` is for a fluid, and `{with}` is a block"
        ));
    }
    let (from, turns_a_flow) = match reaction.turns {
        FluidTurns::Own => (own, reaction.state != FluidSourceState::Source),
        FluidTurns::Other => (
            with.as_str(),
            other.fluid && reaction.with_state != FluidSourceState::Source,
        ),
    };
    for FluidOutcome { name, .. } in &reaction.gives.0 {
        let Some(given) = named(name) else {
            problems.push(format!(
                "a reaction `gives` `{name}`, which is no block of the packs"
            ));
            continue;
        };
        // A fluid turned into nothing would stay as it is, and turn again for ever.
        if name == game_voxel::AIR_NAME && (reaction.turns == FluidTurns::Own || other.fluid) {
            problems.push(format!(
                "a reaction `gives` `{name}` in place of a fluid, which nothing takes the place \
                 of: only a block goes this way (`turns: other`)"
            ));
        }
        // A flow that became another fluid would run dry, the first flow in again, and so on
        // for ever.
        if given.fluid && turns_a_flow {
            problems.push(format!(
                "a reaction `gives` the fluid `{name}` in place of a flow: a fluid takes the \
                 place of a source (`{}: source`) or of a block",
                match reaction.turns {
                    FluidTurns::Own => "state",
                    FluidTurns::Other => "with_state",
                }
            ));
        }
        // Gone as soon as it is made, the reaction would come again for ever.
        if let Some(why) = given.fleeting {
            problems.push(format!(
                "a reaction `gives` `{name}`, which has `{why}`: the block a fluid makes stays \
                 by itself and keeps fluids out"
            ));
        }
        if turned.leads(name, from) {
            problems.push(format!(
                "a reaction turns `{from}` into `{name}`, which reactions turn back into \
                 `{from}`: they would go on for ever"
            ));
        }
    }
    problems
}

/// What turns into what, by type name: by the reactions of every pack ([`Turned::of`]), or by its
/// blocks' losses ([`losses`]), or by the covers that take them ([`Covers`]).
#[derive(Default, Debug)]
pub(super) struct Turned(BTreeMap<String, BTreeSet<String>>);

impl Turned {
    pub(super) fn of<'a>(blocks: impl Iterator<Item = &'a BlockEntry>) -> Self {
        let mut turned = Self::default();
        for block in blocks {
            for placed in &block.components {
                let Component::Fluid { reactions, .. } = &placed.component else {
                    continue;
                };
                for reaction in reactions {
                    let from = match reaction.turns {
                        FluidTurns::Own => &block.name,
                        FluidTurns::Other => &reaction.with,
                    };
                    for given in &reaction.gives.0 {
                        turned.add(from, &given.name);
                    }
                }
            }
        }
        turned
    }

    fn add(&mut self, from: &str, into: &str) {
        let known = self.0.entry(from.to_owned()).or_default();
        known.insert(into.to_owned());
    }

    /// Whether `from` is `to` or is turned into it, however many turns later.
    fn leads(&self, from: &str, to: &str) -> bool {
        self.reached(from).contains(to)
    }

    /// `from`, and all it is turned into, however many turns later.
    fn reached<'a>(&'a self, from: &'a str) -> BTreeSet<&'a str> {
        let mut seen = BTreeSet::from([from]);
        let mut next = vec![from];
        while let Some(name) = next.pop() {
            for into in self.0.get(name).into_iter().flatten() {
                if seen.insert(into) {
                    next.push(into);
                }
            }
        }
        seen
    }
}

/// What a fluid's reaction, `floodable` and `becomes` need to know of a block they name.
#[derive(Clone, Copy, Debug)]
pub(super) struct Named<'a> {
    block: &'a BlockEntry,
    fluid: bool,
    /// Whether a fluid may wash it away.
    floodable: bool,
    /// A component by which the block would not stay where a reaction makes it.
    fleeting: Option<&'static str>,
}

impl<'a> Named<'a> {
    pub(super) fn of(block: &'a BlockEntry) -> Self {
        let lists = block
            .permutations
            .iter()
            .map(|permutation| &permutation.components);
        let fleeting = ["floodable", "requires_support", "holds_fluid", "multi_cell"];
        Self {
            block,
            fluid: is_fluid(block),
            floodable: type_flooding(block).is_some(),
            fleeting: std::iter::once(&block.components)
                .chain(lists)
                .flatten()
                .map(|placed| placed.component.name())
                .find(|name| fleeting.contains(name)),
        }
    }
}

/// Whether `block` has the `fluid` trait.
pub(super) fn is_fluid(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Fluid { .. }))
}

/// A block type's `collapse` component (ADR 0045), as the server reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CollapseRule {
    pub structure: String,
    pub cap: u16,
    pub owns: Option<CollapseOwns>,
}

/// Which directions an `orientable` block may face, and the property it generates.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// `facing`: `north`, `east`, `south`, `west` (a block with a front, upright).
    Horizontal,
    /// `facing`: the six faces (a dispenser, a piston).
    Facing,
    /// `axis`: `x`, `y`, `z` (a log, a pillar).
    Axis,
    /// `rotation`, in sixteenths of a turn from north, clockwise seen from above (`4` is east):
    /// every second one, eight ways to face. Between two quarter turns only the look turns: what
    /// the block collides with, offers and is aimed at makes the nearest quarter turn.
    EightWay,
    /// `rotation`: all sixteen.
    SixteenWay,
}

impl Family {
    /// Whether it also turns by less than a quarter turn.
    pub(super) const fn turns_finely(self) -> bool {
        match self {
            Self::EightWay | Self::SixteenWay => true,
            Self::Horizontal | Self::Facing | Self::Axis => false,
        }
    }
}

/// Where a `requires_support` block's support is, in its local frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportSide {
    /// The block below its bottom face (up when its state is turned upside down).
    Below,
    /// The block behind its back face (+Z of the local frame, the side opposite its front):
    /// a wall mount, placed against the block clicked (step B3-5b).
    Behind,
    /// The block above its top face: a hanging block (step B3-5b).
    Above,
}

impl SupportSide {
    /// The face of the local frame this side is.
    #[must_use]
    pub const fn local_face(self) -> LocalFace {
        match self {
            Self::Below => LocalFace::Down,
            Self::Behind => LocalFace::Back,
            Self::Above => LocalFace::Up,
        }
    }
}

/// A script's parameter: plain data a WIT record can hold (ADR 0013: no float).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ScriptParam {
    Bool(bool),
    Int(i64),
    Text(String),
    List(Vec<ScriptParam>),
    Map(BTreeMap<String, ScriptParam>),
}

/// Where a component's data goes (ADR 0033 "Scope"). Every component is classified by
/// [`scope`]'s exhaustive `match`: a new variant does not compile until its scope is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// Generates properties; root list only.
    Trait,
    /// Read by `game_sim`, the mesher, the snapshot and the hash: predicted.
    Shared,
    /// Server only (scripts): never sent, never predicted.
    Server,
}

/// The scope of `component` (no `_` arm: keep it so).
#[must_use]
pub const fn scope(component: &Component) -> Scope {
    match component {
        Component::Orientable { .. }
        | Component::Half
        | Component::HalfCell
        | Component::Branching { .. }
        | Component::Placed
        | Component::MultiCell { .. }
        | Component::Pushes { .. }
        | Component::Fluid { .. } => Scope::Trait,
        Component::Replaceable
        | Component::RequiresSupport { .. }
        | Component::Connects { .. }
        | Component::Shape { .. }
        | Component::Support { .. }
        | Component::Corners
        | Component::Swing { .. }
        | Component::Interact { .. }
        | Component::Joins { .. }
        | Component::Connected { .. }
        | Component::Tapered { .. }
        | Component::Light { .. }
        | Component::Dampens { .. }
        | Component::Becomes { .. }
        | Component::Surface { .. }
        | Component::Climbable { .. }
        | Component::Drag { .. }
        | Component::Carries { .. }
        | Component::Lift { .. }
        | Component::SkyCap { .. }
        | Component::HoldsFluid => Scope::Shared,
        Component::Script { .. }
        | Component::Collapse { .. }
        | Component::Falls { .. }
        | Component::Push { .. }
        | Component::Responds { .. }
        | Component::Timed { .. }
        | Component::Spreads { .. }
        | Component::Floodable { .. } => Scope::Server,
    }
}

impl Component {
    /// Its name as files write it (every script is `script`), and as the combination rules
    /// (`rules.rs`) name it.
    const fn name(&self) -> &'static str {
        match self {
            Self::Orientable { .. } => "orientable",
            Self::Half => "half",
            Self::HalfCell => "half_cell",
            Self::Replaceable => "replaceable",
            Self::RequiresSupport { .. } => "requires_support",
            Self::Connects { .. } => "connects",
            Self::Shape { .. } => "shape",
            Self::Support { .. } => "support",
            Self::Corners => "corners",
            Self::Swing { .. } => "swing",
            Self::Interact { .. } => "interact",
            Self::Joins { .. } => "joins",
            Self::Connected { .. } => "connected",
            Self::Tapered { .. } => "tapered",
            Self::Light { .. } => "light",
            Self::SkyCap { .. } => "sky_cap",
            Self::Dampens { .. } => "dampens",
            Self::Branching { .. } => "branching",
            Self::Collapse { .. } => "collapse",
            Self::Placed => "placed",
            Self::Fluid { .. } => "fluid",
            Self::HoldsFluid => "holds_fluid",
            Self::Falls { .. } => "falls",
            Self::Floodable { .. } => "floodable",
            Self::Becomes { .. } => "becomes",
            Self::MultiCell { .. } => "multi_cell",
            Self::Pushes { .. } => "pushes",
            Self::Push { .. } => "push",
            Self::Surface { .. } => "surface",
            Self::Climbable { .. } => "climbable",
            Self::Drag { .. } => "drag",
            Self::Carries { .. } => "carries",
            Self::Lift { .. } => "lift",
            Self::Responds { .. } => "responds",
            Self::Timed { .. } => "timed",
            Self::Spreads { .. } => "spreads",
            Self::Script { .. } => "script",
        }
    }

    /// What a permutation's component replaces: its name, or a script's id.
    fn kind(&self) -> String {
        match self {
            Self::Script { id, .. } => format!("script({id})"),
            other => other.name().to_owned(),
        }
    }

    /// Whether the component is one per block type, never per state (traits, which generate
    /// the properties; `requires_support` and `connects`, carried by the type): root only.
    const fn per_type(&self) -> bool {
        matches!(
            self,
            Self::Orientable { .. }
                | Self::Half
                | Self::HalfCell
                | Self::RequiresSupport { .. }
                | Self::Connects { .. }
                | Self::Corners
                | Self::Swing { .. }
                | Self::Interact { .. }
                | Self::Joins { .. }
                | Self::Connected { .. }
                | Self::Tapered { .. }
                | Self::SkyCap { .. }
                | Self::Branching { .. }
                | Self::Collapse { .. }
                | Self::Placed
                | Self::Fluid { .. }
                | Self::HoldsFluid
                | Self::Falls { .. }
                | Self::Floodable { .. }
                | Self::Becomes { .. }
                | Self::MultiCell { .. }
                | Self::Pushes { .. }
                | Self::Responds { .. }
                | Self::Timed { .. }
                | Self::Spreads { .. }
        )
    }

    /// The property a trait generates: its name, values in canonical order and default.
    fn generated(&self) -> Option<(&'static str, PropertyKind, &'static str)> {
        let values = |values: &[&str]| {
            PropertyKind::Enum(values.iter().map(|value| (*value).to_owned()).collect())
        };
        match self {
            Self::Orientable {
                family: Family::Horizontal,
            } => Some((
                "facing",
                values(&["north", "east", "south", "west"]),
                "north",
            )),
            Self::Orientable {
                family: Family::Facing,
            } => Some((
                "facing",
                values(&["down", "up", "north", "east", "south", "west"]),
                "north",
            )),
            Self::Orientable {
                family: Family::Axis,
            } => Some(("axis", values(&["x", "y", "z"]), "y")),
            // The same value is the same way in both, so a block may go from eight to sixteen.
            Self::Orientable {
                family: Family::EightWay,
            } => Some((
                "rotation",
                values(&["0", "2", "4", "6", "8", "10", "12", "14"]),
                "0",
            )),
            Self::Orientable {
                family: Family::SixteenWay,
            } => Some(("rotation", PropertyKind::Int(0, 15), "0")),
            Self::Half => Some(("half", values(&["bottom", "top"]), "bottom")),
            // Vertical halves (step M1, ADR 0036 amendment of 2026-12-18) after the first three,
            // so the keys a world already holds keep their meaning.
            Self::HalfCell => Some((
                "half_cell",
                values(&["bottom", "top", "double", "north", "south", "east", "west"]),
                "bottom",
            )),
            // Thin to thick, so a world's stored keys keep their meaning if a later version
            // ever widens the range; the full cube is what a player would hold.
            Self::Branching { .. } => Some((
                "radius",
                PropertyKind::Int(1, game_voxel::MAX_BRANCH_RADIUS),
                "8",
            )),
            Self::Placed => Some(("placed", PropertyKind::Bool, "false")),
            Self::MultiCell { cells, .. } => Some(multi_cell::generated(cells)),
            Self::Pushes { reach, .. } => Some(pushes::generated(*reach)),
            Self::Replaceable
            | Self::RequiresSupport { .. }
            | Self::Connects { .. }
            | Self::Shape { .. }
            | Self::Support { .. }
            | Self::Corners
            | Self::Swing { .. }
            | Self::Interact { .. }
            | Self::Joins { .. }
            | Self::Connected { .. }
            | Self::Tapered { .. }
            | Self::Light { .. }
            | Self::Surface { .. }
            | Self::Climbable { .. }
            | Self::Drag { .. }
            | Self::Carries { .. }
            | Self::Lift { .. }
            | Self::SkyCap { .. }
            | Self::Dampens { .. }
            | Self::Collapse { .. }
            | Self::Fluid { .. }
            | Self::HoldsFluid
            | Self::Falls { .. }
            | Self::Floodable { .. }
            | Self::Becomes { .. }
            | Self::Push { .. }
            | Self::Responds { .. }
            | Self::Timed { .. }
            | Self::Spreads { .. }
            | Self::Script { .. } => None,
        }
    }

    /// Every property the component generates: a trait's one, or a fluid's two (ADR 0047:
    /// `fluid_level` from a source to its thinnest, and `fluid_falling`).
    fn generated_all(&self) -> Vec<(&'static str, PropertyKind, &'static str)> {
        match self {
            Self::Fluid { .. } => vec![
                (
                    game_voxel::FLUID_LEVEL,
                    PropertyKind::Int(0, game_voxel::MAX_FLUID_LEVEL),
                    "0",
                ),
                (game_voxel::FLUID_FALLING, PropertyKind::Bool, "false"),
            ],
            other => other.generated().into_iter().collect(),
        }
    }
}

/// A component and where its text starts in the file (1-based).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Placed {
    pub component: Component,
    pub line: usize,
    pub col: usize,
}

/// A permutation: its condition (property → the values it matches) and its components.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Permutation {
    pub when: BTreeMap<String, Vec<String>>,
    pub components: Vec<Placed>,
}

/// The block's properties: those its file declares and those its traits generate.
pub(super) fn all_properties(block: &BlockEntry) -> BTreeMap<String, PropertyKind> {
    let mut properties = block.properties.clone();
    for (name, kind, _) in block
        .components
        .iter()
        .flat_map(|placed| placed.component.generated_all())
    {
        properties.entry(name.to_owned()).or_insert(kind);
    }
    properties
}

/// The blocks it may stand on (`requires_support`'s `on`), sorted and each once.
pub(super) fn type_support_on(block: &BlockEntry) -> Vec<String> {
    let mut on: Vec<String> = block
        .components
        .iter()
        .filter_map(|placed| match &placed.component {
            Component::RequiresSupport { on, .. } => Some(on.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    on.sort();
    on.dedup();
    on
}

/// The block's connection group, from its root components (what it needs to stand is each
/// state's, compiled with its shapes since step B3-5a: `shapes::compile`).
pub(super) fn type_connects(block: &BlockEntry) -> Option<String> {
    let mut connects = None;
    for placed in &block.components {
        match &placed.component {
            Component::Connects { group } => connects = Some(group.clone()),
            Component::Orientable { .. }
            | Component::Half
            | Component::HalfCell
            | Component::Replaceable
            | Component::RequiresSupport { .. }
            | Component::Shape { .. }
            | Component::Support { .. }
            | Component::Corners
            | Component::Swing { .. }
            | Component::Interact { .. }
            | Component::Joins { .. }
            | Component::Connected { .. }
            | Component::Tapered { .. }
            | Component::Light { .. }
            | Component::Surface { .. }
            | Component::Climbable { .. }
            | Component::Drag { .. }
            | Component::Carries { .. }
            | Component::Lift { .. }
            | Component::SkyCap { .. }
            | Component::Dampens { .. }
            | Component::Branching { .. }
            | Component::Collapse { .. }
            | Component::Placed
            | Component::Fluid { .. }
            | Component::HoldsFluid
            | Component::Falls { .. }
            | Component::Floodable { .. }
            | Component::Becomes { .. }
            | Component::MultiCell { .. }
            | Component::Pushes { .. }
            | Component::Push { .. }
            | Component::Responds { .. }
            | Component::Timed { .. }
            | Component::Spreads { .. }
            | Component::Script { .. } => {}
        }
    }
    connects
}

/// Its `sky_cap` level (ADR 0042 amendment of 2026-12-20), the last one written; a level
/// outside 1 to 14 is reported by [`check`] and caps nothing here.
pub(super) fn type_sky_cap(block: &BlockEntry) -> Option<u8> {
    block
        .components
        .iter()
        .rev()
        .find_map(|placed| match placed.component {
            Component::SkyCap { level } => Some(level),
            _ => None,
        })
        .filter(|level| (1..game_voxel::MAX_LIGHT_LEVEL).contains(level))
}

/// Its `branching` (forests stage B2, ADR 0034 amendment of 2026-12-21): each state's
/// radius, read from its `radius` value, and the thinnest radius that collides. `None`
/// without the component, or when [`check`] reports its `solid_from`.
pub(super) fn type_branching(
    block: &BlockEntry,
    def: &game_voxel::BlockTypeDef,
) -> Option<game_voxel::Branching> {
    let solid_from = block
        .components
        .iter()
        .find_map(|placed| match placed.component {
            Component::Branching { solid_from } => Some(solid_from),
            _ => None,
        })
        .filter(|solid_from| (1..=game_voxel::MAX_BRANCH_RADIUS + 1).contains(solid_from))?;
    let radii = (0..def.state_keys().len())
        .map(|index| {
            state_values(def, index)
                .get("radius")
                .and_then(|value| value.parse::<u8>().ok())
        })
        .collect::<Option<Vec<u8>>>()?;
    Some(game_voxel::Branching { radii, solid_from })
}

/// Its `collapse` component (ADR 0045), when it has one.
pub(super) fn type_collapse(block: &BlockEntry) -> Option<CollapseRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Collapse {
                structure,
                cap,
                owns,
            } => Some(CollapseRule {
                structure: structure.clone(),
                cap: *cap,
                owns: owns.clone(),
            }),
            _ => None,
        })
}

/// What is wrong with a `collapse` component on its own (its `owns` names are checked
/// against the pack by `validate`).
fn collapse_problems(structure: &str, cap: u16, owns: Option<&CollapseOwns>) -> Vec<String> {
    let mut problems = Vec::new();
    if !is_valid_name(structure) || structure.len() > game_voxel::MAX_BLOCK_NAME_LEN {
        problems.push(format!(
            "structure `{structure}` is not a `namespace:name` id"
        ));
    }
    if !(1..=MAX_COLLAPSE_CELLS).contains(&cap) {
        problems.push(format!(
            "`cap: {cap}` is not a number of cells from 1 to {MAX_COLLAPSE_CELLS}"
        ));
    }
    if let Some(owns) = owns {
        if owns.blocks.is_empty() || owns.blocks.len() > MAX_OWNED_BLOCKS {
            problems.push(format!(
                "`owns` names {} blocks: from 1 to {MAX_OWNED_BLOCKS}",
                owns.blocks.len()
            ));
        }
        if !(1..=game_voxel::MAX_BRANCH_RADIUS).contains(&owns.around) {
            problems.push(format!(
                "`around: {}` is not a radius from 1 to {}",
                owns.around,
                game_voxel::MAX_BRANCH_RADIUS
            ));
        }
        if owns.radius > 4 {
            problems.push(format!("`radius: {}` is past 4", owns.radius));
        }
        if owns.height > 3 {
            problems.push(format!("`height: {}` is past 3", owns.height));
        }
    }
    problems
}

/// The property its `swing` names (ADR 0041), as an index into `properties` (the type's, its
/// traits' included): a property the file declares, an enum of exactly three values, on a
/// block with `orientable(family: horizontal)`; each mistake an error at the component's line.
pub(super) fn type_swing(
    block: &BlockEntry,
    properties: &[game_voxel::PropertyDef],
) -> Result<Option<u8>, Vec<ContentError>> {
    let Some(placed) = block
        .components
        .iter()
        .find(|placed| matches!(placed.component, Component::Swing { .. }))
    else {
        return Ok(None);
    };
    let Component::Swing { property } = &placed.component else {
        return Ok(None);
    };
    let error = |message: String| {
        vec![ContentError::Component {
            file: block.file.clone(),
            line: placed.line,
            col: placed.col,
            at: "swing".to_owned(),
            message,
        }]
    };
    // Its need of `orientable(family: horizontal)` is a combination rule (`rules.rs`).
    if !block.properties.contains_key(property) {
        return Err(error(format!(
            "`swing` names `{property}`, which is no property declared in `properties`"
        )));
    }
    let index = properties
        .iter()
        .position(|def| def.name == *property)
        .and_then(|index| u8::try_from(index).ok());
    match (index, properties.iter().find(|def| def.name == *property)) {
        (Some(index), Some(def)) if def.values.len() == 3 => Ok(Some(index)),
        _ => Err(error(format!(
            "`swing` needs `{property}` to be an enum of three values: closed, then open toward \
             the front, then toward the back"
        ))),
    }
}

/// The groups its sides join (ADR 0041, `joins`), sorted and each once; on a block without
/// `orientable(family: horizontal)` an error at the component's line (its sides are its
/// facing's).
pub(super) fn type_joins(block: &BlockEntry) -> Result<Vec<String>, Vec<ContentError>> {
    let Some(placed) = block
        .components
        .iter()
        .find(|placed| matches!(placed.component, Component::Joins { .. }))
    else {
        return Ok(Vec::new());
    };
    let Component::Joins { groups } = &placed.component else {
        return Ok(Vec::new());
    };
    // Its need of `orientable(family: horizontal)` is a combination rule (`rules.rs`).
    let mut sorted = groups.clone();
    sorted.sort();
    sorted.dedup();
    let problem = if sorted.len() != groups.len() {
        Some("`joins` names a group twice".to_owned())
    } else if sorted.len() > game_voxel::MAX_JOINS || sorted.is_empty() {
        Some(format!(
            "`joins` names one to {} groups",
            game_voxel::MAX_JOINS
        ))
    } else {
        None
    };
    match problem {
        Some(message) => Err(vec![ContentError::Component {
            file: block.file.clone(),
            line: placed.line,
            col: placed.col,
            at: "joins".to_owned(),
            message,
        }]),
        None => Ok(sorted),
    }
}

/// The default of `connected`'s `full_faces`: a connected block joins a full face beside it
/// (the owner's choice of 2026-12-19).
const fn joins_full_faces() -> bool {
    true
}

/// The default of `connected`'s `straight_post`: a connected block shows its post everywhere.
const fn keeps_its_post() -> bool {
    true
}

/// Whether the type's sides join full faces: its `connected` component's choice, `false`
/// without one.
pub(super) fn type_connects_full_faces(block: &BlockEntry) -> bool {
    block.components.iter().any(|placed| {
        matches!(
            placed.component,
            Component::Connected {
                full_faces: true,
                ..
            }
        )
    })
}

/// Whether the type is a tapered stack (`tapered`): its variants read the cells below
/// and above it.
pub(super) fn type_tapered(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Tapered { .. }))
}

/// The block's default values: its traits' defaults, then those its file declares.
pub(super) fn all_defaults(block: &BlockEntry) -> BTreeMap<String, String> {
    let mut defaults: BTreeMap<String, String> = block
        .components
        .iter()
        .flat_map(|placed| placed.component.generated_all())
        .map(|(name, _, default)| (name.to_owned(), default.to_owned()))
        .collect();
    defaults.extend(block.default.clone());
    defaults
}

/// Every component rule `block` breaks (empty = valid): traits root-only, once each, their
/// properties not declared again; one component of a kind per list; the caps; script ids;
/// permutation conditions naming the block's properties and values; no two permutations
/// setting one kind for one state.
pub(super) fn check(pack: &PackManifest, block: &BlockEntry) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let error = |placed: Option<&Placed>, at: String, message: String| ContentError::Component {
        file: block.file.clone(),
        line: placed.map_or(0, |placed| placed.line),
        col: placed.map_or(0, |placed| placed.col),
        at,
        message,
    };
    if block.permutations.len() > MAX_PERMUTATIONS {
        errors.push(error(
            None,
            "permutations".to_owned(),
            format!("more than {MAX_PERMUTATIONS} permutations"),
        ));
    }
    let lists = std::iter::once(("components".to_owned(), &block.components)).chain(
        block
            .permutations
            .iter()
            .enumerate()
            .map(|(index, permutation)| {
                (
                    format!("permutations[{index}].components"),
                    &permutation.components,
                )
            }),
    );
    for (list_at, list) in lists {
        let root = list_at == "components";
        if list.len() > MAX_COMPONENTS {
            errors.push(error(
                None,
                list_at.clone(),
                format!("more than {MAX_COMPONENTS} components"),
            ));
        }
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for (index, placed) in list.iter().enumerate() {
            let at = format!("{list_at}[{index}]");
            let kind = placed.component.kind();
            if let Some(first) = kinds.insert(kind.clone(), index) {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!("`{kind}` is already {list_at}[{first}]"),
                ));
            }
            if placed.component.per_type() && !root {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!("`{kind}` is the same for every state: it belongs in the root `components` list"),
                ));
            }
            if let Component::Connects { group } = &placed.component
                && (!is_valid_name(group) || group.len() > game_voxel::MAX_BLOCK_NAME_LEN)
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!("connection group `{group}` is not a `namespace:name` id"),
                ));
            }
            if let Component::Light { level, .. } = &placed.component
                && *level > game_voxel::MAX_LIGHT_LEVEL
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!(
                        "light level {level} is past {}",
                        game_voxel::MAX_LIGHT_LEVEL
                    ),
                ));
            }
            if let Component::SkyCap { level } = &placed.component
                && !(1..game_voxel::MAX_LIGHT_LEVEL).contains(level)
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!(
                        "sky cap {level} is not a level from 1 to {}",
                        game_voxel::MAX_LIGHT_LEVEL - 1
                    ),
                ));
            }
            if let Component::Dampens {
                level,
                red,
                green,
                blue,
            } = &placed.component
            {
                let levels = [
                    ("level", level),
                    ("red", red),
                    ("green", green),
                    ("blue", blue),
                ];
                if levels.iter().all(|(_, taken)| taken.is_none()) {
                    errors.push(error(
                        Some(placed),
                        at.clone(),
                        "`dampens` takes nothing: give it a `level`, or a channel's (`red`, \
                         `green`, `blue`)"
                            .to_owned(),
                    ));
                }
                for (name, taken) in levels {
                    if let Some(taken) = taken.filter(|taken| *taken > game_voxel::MAX_LIGHT_LEVEL)
                    {
                        errors.push(error(
                            Some(placed),
                            at.clone(),
                            format!("{name}: {taken} is past {}", game_voxel::MAX_LIGHT_LEVEL),
                        ));
                    }
                }
            }
            if let Component::Surface { .. } = &placed.component {
                for message in surface_problems(&placed.component) {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            for message in becomes::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in multi_cell::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in falls::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in pushes::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in responds::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in timed::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in spreads::problems(block, &placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            for message in motion::problems(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            if let Some(Err(problems)) = climb_of(&placed.component) {
                for message in problems {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            if let Component::Branching { solid_from } = &placed.component
                && !(1..=game_voxel::MAX_BRANCH_RADIUS + 1).contains(solid_from)
            {
                errors.push(error(
                    Some(placed),
                    at.clone(),
                    format!(
                        "`solid_from: {solid_from}` is not a radius from 1 to {} (or {}: \
                         nothing collides)",
                        game_voxel::MAX_BRANCH_RADIUS,
                        game_voxel::MAX_BRANCH_RADIUS + 1
                    ),
                ));
            }
            if let Component::Collapse {
                structure,
                cap,
                owns,
            } = &placed.component
            {
                for message in collapse_problems(structure, *cap, owns.as_ref()) {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            if let Component::Fluid {
                spread,
                motion,
                contact,
                reactions,
            } = &placed.component
            {
                for message in fluid_problems(spread, motion, contact, reactions) {
                    errors.push(error(Some(placed), at.clone(), message));
                }
            }
            if let Some(message) = shapes::problem(&placed.component) {
                errors.push(error(Some(placed), at.clone(), message));
            }
            if let Component::Script { id, .. } = &placed.component
                && let Some(message) = script_id_problem(pack, id)
            {
                errors.push(error(Some(placed), at, message));
            }
        }
    }
    // Trait property names are reserved (as other engines reserve their states): a plain
    // property of that name would read as the trait's to `placement_state`, which knows the
    // traits by them.
    for property in block.properties.keys() {
        if let Some((_, owner)) = RESERVED.iter().find(|(name, _)| name == property) {
            errors.push(error(
                None,
                "properties".to_owned(),
                format!("`{property}` is reserved: the `{owner}` trait generates it"),
            ));
        }
    }
    // Two traits generating one property (`orientable` twice is caught above as one kind).
    let generated: Vec<&str> = block
        .components
        .iter()
        .flat_map(|placed| placed.component.generated_all())
        .map(|(name, _, _)| name)
        .collect();
    for (index, name) in generated.iter().enumerate() {
        if generated
            .get(..index)
            .is_some_and(|before| before.contains(name))
        {
            errors.push(error(
                None,
                "components".to_owned(),
                format!("two traits generate `{name}`"),
            ));
        }
    }
    // Which components go together (`rules.rs`), judged over every list.
    for problem in rules::problems(block) {
        errors.push(error(Some(problem.placed), problem.at, problem.message));
    }
    // A fluid (ADR 0047) is never solid nor opaque: a flag of its file, not a combination
    // (what it never goes with is its row in `rules.rs`).
    let fluid = block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Fluid { .. }));
    if fluid && (block.solid || block.opaque) {
        errors.push(error(
            None,
            "components".to_owned(),
            "a `fluid` is never `solid` nor `opaque`: bodies move through it and its \
             neighbours show through it"
                .to_owned(),
        ));
    }
    if fluid && block.placeable {
        errors.push(error(
            None,
            "placeable".to_owned(),
            "a `fluid` is never placed as a block: it fills the cell of one (write \
             `placeable: false`)"
                .to_owned(),
        ));
    }
    errors.extend(check_permutations(block, &error));
    errors
}

/// Why `id` cannot name a script of this pack, if it cannot.
fn script_id_problem(pack: &PackManifest, id: &str) -> Option<String> {
    let Some((namespace, _)) = id.split_once(':').filter(|_| is_valid_name(id)) else {
        return Some(format!("script id `{id}` is not a `namespace:name` id"));
    };
    let known = namespace == pack.id || pack.depends.iter().any(|dep| dep.id == namespace);
    (!known).then(|| {
        format!("script id `{id}`: `{namespace}` is neither this pack nor one of its dependencies")
    })
}

/// The permutations' conditions, and their conflicts: for each pair setting one kind, their
/// conditions overlap when every property both constrain shares a value (a property only one
/// constrains leaves the other's states free).
fn check_permutations(
    block: &BlockEntry,
    error: &dyn Fn(Option<&Placed>, String, String) -> ContentError,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let properties = all_properties(block);
    for (index, permutation) in block.permutations.iter().enumerate() {
        let at = format!("permutations[{index}].when");
        let first = permutation.components.first();
        if permutation.when.is_empty() {
            errors.push(error(
                first,
                at.clone(),
                "an empty condition matches every state: put its components in the root list"
                    .to_owned(),
            ));
        }
        for (property, values) in &permutation.when {
            let Some(kind) = properties.get(property) else {
                errors.push(error(
                    first,
                    at.clone(),
                    format!("the block has no property `{property}`"),
                ));
                continue;
            };
            let known = kind.values();
            for value in values.iter().filter(|value| !known.contains(value)) {
                errors.push(error(
                    first,
                    at.clone(),
                    format!("`{value}` is not a value of `{property}`"),
                ));
            }
            if values.is_empty() {
                errors.push(error(
                    first,
                    at.clone(),
                    format!("`{property}` lists no value"),
                ));
            }
        }
    }
    for (index, later) in block.permutations.iter().enumerate() {
        for (earlier_index, earlier) in block.permutations.iter().enumerate().take(index) {
            if !overlap(&earlier.when, &later.when) {
                continue;
            }
            for placed in &later.components {
                let kind = placed.component.kind();
                if earlier
                    .components
                    .iter()
                    .any(|other| other.component.kind() == kind)
                {
                    errors.push(error(
                        Some(placed),
                        format!("permutations[{index}]"),
                        format!(
                            "permutations[{earlier_index}] also sets `{kind}` for some state \
                             both match"
                        ),
                    ));
                }
            }
        }
    }
    errors
}

/// Each state's light of `block`'s type `def` (ADR 0042), in state index order: its `light`
/// component's emission, none without one. A level past 15 is reported by [`check`] and
/// emits nothing here.
pub(super) fn type_light(
    block: &BlockEntry,
    def: &game_voxel::BlockTypeDef,
) -> Vec<game_voxel::Emission> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(|component| match component {
                    Component::Light { level, color } => {
                        game_voxel::Emission::of_level(*level, color.unwrap_or([u8::MAX; 3]))
                    }
                    _ => None,
                })
                .unwrap_or(game_voxel::Emission::NONE)
        })
        .collect()
}

/// What each state of `block`'s type `def` takes from block light (ADR 0042 amendment of
/// 2026-12-23), in state index order: its `dampens`, nothing without one. A level past 15 is
/// reported by [`check`] and takes nothing here.
pub(super) fn type_dampens(
    block: &BlockEntry,
    def: &game_voxel::BlockTypeDef,
) -> Vec<game_voxel::Dampening> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(|component| match component {
                    Component::Dampens {
                        level,
                        red,
                        green,
                        blue,
                    } => {
                        let of = |channel: &Option<u8>| channel.or(*level).unwrap_or(0);
                        game_voxel::Dampening::new(of(red), of(green), of(blue))
                    }
                    _ => None,
                })
                .unwrap_or(game_voxel::Dampening::NONE)
        })
        .collect()
}

/// A `surface` component's values, ordinary ground's for a field left out; `None` for any
/// other component.
fn surface_of(component: &Component) -> Option<game_voxel::Surface> {
    let Component::Surface {
        slip,
        speed,
        jump,
        bounce,
        sneak_bounce,
        bounce_max,
        sprint,
    } = component
    else {
        return None;
    };
    let ground = game_voxel::Surface::DEFAULT;
    Some(game_voxel::Surface {
        slip: slip.unwrap_or(ground.slip),
        speed: speed.unwrap_or(ground.speed),
        jump: jump.unwrap_or(ground.jump),
        bounce: bounce.unwrap_or(ground.bounce),
        sneak_bounce: sneak_bounce.unwrap_or(ground.sneak_bounce),
        // One out of range is no cap here, and an error of `surface_problems`.
        bounce_max: bounce_max
            .and_then(|Height(blocks)| thousandths(blocks, game_voxel::MAX_BOUNCE_HEIGHT))
            .unwrap_or(ground.bounce_max),
        sprint: sprint.unwrap_or(ground.sprint),
    })
}

/// What is wrong with a `surface` component's values (ADR 0051), one message per field out of
/// its range.
fn surface_problems(component: &Component) -> Vec<String> {
    let Some(surface) = surface_of(component) else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if !(game_voxel::MIN_SLIP..=game_voxel::MAX_SLIP).contains(&surface.slip) {
        problems.push(format!(
            "`slip: {}` is not a slipperiness from {} (ordinary ground) to {}",
            surface.slip,
            game_voxel::MIN_SLIP,
            game_voxel::MAX_SLIP
        ));
    }
    for (field, value) in [("speed", surface.speed), ("jump", surface.jump)] {
        if value > game_voxel::MAX_SURFACE_FACTOR {
            problems.push(format!(
                "`{field}: {value}` is past {} (thousandths of the ordinary)",
                game_voxel::MAX_SURFACE_FACTOR
            ));
        }
    }
    for (field, value) in [
        ("bounce", surface.bounce),
        ("sneak_bounce", surface.sneak_bounce),
    ] {
        if value > game_voxel::MAX_BOUNCE {
            problems.push(format!(
                "`{field}: {value}` is past {} (hundredths of the landing speed)",
                game_voxel::MAX_BOUNCE
            ));
        }
    }
    if let Component::Surface {
        bounce_max: Some(Height(blocks)),
        ..
    } = component
        && thousandths(*blocks, game_voxel::MAX_BOUNCE_HEIGHT).is_none()
    {
        problems.push(format!(
            "`bounce_max: {blocks}` is not a height from 0 to {} blocks",
            f64::from(game_voxel::MAX_BOUNCE_HEIGHT) / 1000.0
        ));
    }
    problems
}

/// Each state's movement surface (ADR 0051), in state index order: its `surface` component,
/// or ordinary ground. The registry keeps none when every state is ordinary ground.
pub(super) fn type_surface(
    block: &BlockEntry,
    def: &game_voxel::BlockTypeDef,
) -> Vec<game_voxel::Surface> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(surface_of)
                .unwrap_or(game_voxel::Surface::DEFAULT)
        })
        .collect()
}

/// The speed a file wrote in field `name` in thousandths of a block per second, `ordinary` when
/// left out; past `max` (or below 0, or no number), a message in `problems`.
fn speed_of(
    name: &str,
    written: Option<Speed>,
    ordinary: u16,
    max: u16,
    problems: &mut Vec<String>,
) -> u16 {
    let Some(Speed(value)) = written else {
        return ordinary;
    };
    thousandths(value, max).unwrap_or_else(|| {
        problems.push(format!(
            "`{name}: {value}` is not a speed from 0 to {} blocks per second",
            f64::from(max) / 1000.0
        ));
        ordinary
    })
}

/// `value` in thousandths, to the nearest; `None` outside 0 to `max` thousandths, or no number.
fn thousandths(value: f64, max: u16) -> Option<u16> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to lie in 0 to `max`, a `u16`, which a NaN does not"
    )]
    (0.0..=f64::from(max) / 1000.0)
        .contains(&value)
        .then(|| (value * 1000.0).round() as u16)
}

/// A `climbable` component's climb, the ordinary one's value for a field left out, or one
/// message per speed out of range; `None` for any other component.
fn climb_of(component: &Component) -> Option<Result<game_voxel::Climb, Vec<String>>> {
    let Component::Climbable {
        up,
        down,
        sideways,
        sneak_down,
        push,
        jump,
    } = component
    else {
        return None;
    };
    let ordinary = game_voxel::Climb::DEFAULT;
    let mut problems = Vec::new();
    let mut speed = |name: &str, written: Option<Speed>, ordinary: u16| {
        speed_of(
            name,
            written,
            ordinary,
            game_voxel::MAX_CLIMB_SPEED,
            &mut problems,
        )
    };
    let climb = game_voxel::Climb {
        up: speed("up", *up, ordinary.up),
        down: speed("down", *down, ordinary.down),
        sideways: speed("sideways", *sideways, ordinary.sideways),
        sneak_down: speed("sneak_down", *sneak_down, ordinary.sneak_down),
        push: push.unwrap_or(ordinary.push),
        jump: jump.unwrap_or(ordinary.jump),
    };
    Some(if problems.is_empty() {
        Ok(climb)
    } else {
        Err(problems)
    })
}

/// How each state is climbed (ADR 0051), in state index order: its `climbable` component. The
/// registry keeps none when no state is.
pub(super) fn type_climb(
    block: &BlockEntry,
    def: &game_voxel::BlockTypeDef,
) -> Vec<Option<game_voxel::Climb>> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(climb_of)
                .and_then(Result::ok)
        })
        .collect()
}

/// The values of state `index` of `def`, by property name (the last property fastest, ADR 0033
/// order).
pub(super) fn state_values(def: &game_voxel::BlockTypeDef, index: usize) -> BTreeMap<&str, &str> {
    let mut rest = index;
    let mut values = BTreeMap::new();
    for property in def.properties.iter().rev() {
        let count = property.values.len().max(1);
        if let Some(value) = property.values.get(rest % count) {
            values.insert(property.name.as_str(), value.as_str());
        }
        rest /= count;
    }
    values
}

/// The components state `index` of `block`'s type `def` has: the root list, each replaced
/// by the component of its kind a matching permutation sets (checked: at most one).
pub(super) fn of_state<'a>(
    block: &'a BlockEntry,
    def: &game_voxel::BlockTypeDef,
    index: usize,
) -> Vec<&'a Component> {
    let values = state_values(def, index);
    let matches = |permutation: &Permutation| {
        permutation.when.iter().all(|(property, accepted)| {
            values
                .get(property.as_str())
                .is_some_and(|value| accepted.iter().any(|one| one == value))
        })
    };
    let mut components: Vec<&Component> = block
        .components
        .iter()
        .map(|placed| &placed.component)
        .collect();
    for permutation in block.permutations.iter().filter(|p| matches(p)) {
        for placed in &permutation.components {
            let kind = placed.component.kind();
            match components.iter_mut().find(|c| c.kind() == kind) {
                Some(slot) => *slot = &placed.component,
                None => components.push(&placed.component),
            }
        }
    }
    components
}

/// Whether some state matches both conditions.
fn overlap(a: &BTreeMap<String, Vec<String>>, b: &BTreeMap<String, Vec<String>>) -> bool {
    a.iter().all(|(property, values)| {
        b.get(property)
            .is_none_or(|others| values.iter().any(|value| others.contains(value)))
    })
}

#[cfg(test)]
mod tests;
