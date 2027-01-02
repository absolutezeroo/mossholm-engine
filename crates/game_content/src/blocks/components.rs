//! Block components (ADR 0033, `reports/Modular block components.md`): the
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
mod check;
mod collapse;
mod connects;
mod falls;
mod fluid;
mod generated;
mod interact;
mod leads;
mod light;
mod matches;
mod motion;
mod movers;
mod multi_cell;
mod named;
mod network;
mod parse;
mod pushes;
mod reservoirs;
mod responds;
mod rules;
mod senses;
mod signal;
mod spreads;
mod surface;
mod timed;
mod touch;
mod worked;
mod works;
mod written;

use std::collections::BTreeMap;

use serde::Deserialize;

use super::BlockEntry;
use super::shapes::{self, LocalFace, ShapeSpec, SupportSpec};

pub use crate::condition::Condition;
pub(super) use becomes::{losses, name_problems as becomes_name_problems, type_remains};
pub(super) use check::check;
pub(super) use collapse::type_collapse;
pub use collapse::{CollapseOwns, CollapseRule, MAX_COLLAPSE_CELLS, MAX_OWNED_BLOCKS};
pub(super) use connects::{
    type_branching, type_connects, type_connects_full_faces, type_joins, type_support_on,
    type_swing, type_tapered,
};
pub use falls::{
    BadLanding, FallRule, InFluid, MAX_FALL_DELAY_MS, MAX_FALL_DISTANCE, MAX_FALL_SPAN,
};
pub(super) use falls::{name_problems as fall_name_problems, type_falls};
pub use fluid::{
    Flooding, FluidContact, FluidMotionSpec, FluidOutcome, FluidOutcomes, FluidReaction,
    FluidRenewal, FluidRule, FluidSide, FluidSourceState, FluidSpread, FluidSpreadRule, FluidTurns,
    MAX_FLUID_DELAY_MS, MAX_FLUID_OUTCOMES,
};
pub(super) use fluid::{
    fluid_name_problems, is_fluid, type_flooding, type_fluid, type_fluid_rule, type_holds_fluid,
};
pub(super) use generated::{all_defaults, all_properties};
pub use interact::{
    InteractAction, InteractRevert, MAX_REVERT_MS, MIN_REVERT_MS, RevertRule, Sneaking,
};
pub(super) use interact::{type_interact, type_revert};
pub(super) use leads::leads;
pub use leads::{LEADS_MS_RANGE, Leads, LeadsFor, LeadsTo};
pub(super) use light::{type_dampens, type_light, type_sky_cap};
pub(super) use matches::matches_of;
pub use matches::{MatchRule, Matches};
pub(super) use motion::type_motion;
pub use movers::{
    ContainerSide, MAX_CONTAINER_SIDES, MAX_MOVED, MAX_THROWN_TIMES, MoveRule, Movers, MovingBlock,
    Passes, SideRule, SidedBlock, load_moved,
};
pub(super) use movers::{group_problems, moving};
pub(super) use multi_cell::{asks_support, type_multi_cell};
pub(super) use named::{Named, Turned};
pub(super) use network::networks_of;
pub use network::{NetworkOffer, Networks};
pub(super) use parse::{BlockFile, components_of, start_of};
pub use pushes::{
    EXTENDED, MAX_PUSH_REACH, MAX_PUSH_STRENGTH, PushReaction, Pushed, PusherRule, PusherState,
    Pushes, Sticks,
};
pub(super) use pushes::{
    every_component, name_problems as push_name_problems, tags_of as push_tags_of,
};
pub(super) use reservoirs::reservoirs_of;
pub use reservoirs::{
    FLUID_AMOUNTS, MAX_RESERVOIR_SIDES, PourRule, ReservoirRule, ReservoirSide, ReservoirSideRule,
    Reservoirs, SOURCE_AMOUNT, load_reservoirs,
};
pub use responds::{
    BodyDeed, MAX_BODY_REACH, MAX_EFFECT_NAME_BYTES, MAX_NEAR, MAX_NEAR_CELLS,
    MAX_RESPONSE_ACTIONS, MAX_RESPONSE_NAMES, MAX_RESPONSE_TEST_DEPTH, MAX_RESPONSE_TESTS,
    MAX_RESPONSES, MAX_WORD_BYTES, Responds, Response, ResponseAction, ResponseBodies,
    ResponseChange, ResponseEvent, ResponseRule, ResponseTest, TypeResponses,
};
pub(super) use responds::{
    TagValues, name_problems as responds_name_problems, tags_of as responds_tags_of,
};
pub(super) use senses::senses_of;
pub use senses::{
    Counted, MAX_SENSED_AWAY, MAX_SENSED_CELLS, MAX_SENSED_KEEPS_MS, MAX_SENSED_NAMES,
    MAX_SENSED_SIDE, MAX_SENSED_SPEED, MAX_SENSED_STEPS, SenseRule, Senses, Steps, load_sensed,
};
pub(super) use signal::type_signal;
pub use signal::{
    Hears, MAX_SIGNAL, MAX_SIGNAL_CHANGES, MAX_SIGNAL_DELAY_MS, MAX_SIGNAL_DELAYS,
    MAX_SIGNAL_GIVES, MAX_SIGNAL_READS, Shown, SignalCarried, SignalCarries, SignalCompared,
    SignalCompares, SignalDelay, SignalGiven, SignalGives, SignalRead, SignalReads, SignalRule,
    Signals,
};
pub(super) use spreads::{
    Covers, name_problems as spread_name_problems, tags_of as spread_tags_of,
};
pub use spreads::{
    MAX_COVERS, MAX_SPREAD_MS, MAX_SPREAD_READS, MIN_SPREAD_MS, SpreadReach, SpreadRule, Spreads,
};
pub(super) use surface::{type_climb, type_surface};
pub use timed::{
    MAX_TIMED_JITTER, MAX_TIMED_MS, MAX_TIMED_PERCENT, MAX_TIMED_SPEEDS, MIN_TIMED_MS, Timed,
    TimedEnd, TimedRule, TimedSpan, TimedSpeed,
};
pub(super) use timed::{name_problems as timed_name_problems, tags_of as timed_tags_of};
pub(super) use touch::touches;
pub use touch::{HURTS_MS_RANGE, Hurts, StateTouch};
pub(super) use worked::type_worked;
pub use worked::{MAX_WORKED_RULES, WorkedAbove, WorkedRule};
pub(super) use works::working;
pub use works::{WORK_SPEEDS, WorkGauge, WorkingBlock};
pub(super) use written::written;

/// The property `mount` generates (`game_sim::placement_state` writes it, `shapes::orientation_of`
/// turns by it).
pub(super) const MOUNT: &str = "mount";

/// The property names traits generate, and the trait that does.
pub const RESERVED: [(&str, &str); 12] = [
    ("facing", "orientable"),
    ("rotation", "orientable"),
    ("axis", "orientable"),
    ("half", "half"),
    (MOUNT, "mount"),
    ("half_cell", "half_cell"),
    ("radius", "branching"),
    ("placed", "placed"),
    (game_voxel::registry::PART, "multi_cell"),
    (EXTENDED, "pushes"),
    (game_voxel::fluid::FLUID_LEVEL, "fluid"),
    (game_voxel::fluid::FLUID_FALLING, "fluid"),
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
    /// Trait (ADR 0034 amendment of 2026-12-24): what the block hangs on, chosen by the face
    /// clicked. It generates `mount`: `behind` (the default, upright), `below` (laid on its back)
    /// or `above` (its back against what is over it), beside the horizontal way it faces: twelve
    /// poses, of shapes written once, upright. Needs `orientable(family: horizontal)`; with
    /// `requires_support(side: behind)` it needs the block it was placed on. Per type (root list
    /// only).
    Mount,
    /// Trait (ADR 0035): a half-cell block, `bottom` or `top` as placed, `double`
    /// when a second half of the same block completes its cell, and (ADR 0036 amendment) the vertical halves `north`, `south`, `east`, `west`, placed while sneaking
    /// on a side. Its shapes are written for the bottom half: `top` is them flipped, a
    /// vertical half them turned against its side, `double` both together.
    HalfCell,
    /// A placed block may take this block's cell (a thin cover, a low cross block): shared.
    Replaceable,
    /// The block needs a support: refused where it has none, broken by the server
    /// when it loses it. `side` is a side of the block's local frame, turned with each state;
    /// `area` the part of that face the neighbour must offer: `full` (the
    /// default, written or not) or `area([(u0, v0, u1, v1)])` as in `support`. Per type (root
    /// list only).
    RequiresSupport {
        /// The side its support is on, in the block's own frame: it turns with each state.
        side: SupportSide,
        /// The part of that side the neighbour must offer: `full` (without it too), or `area([(u0,
        /// v0, u1, v1)])` as in `support`.
        #[serde(default)]
        area: Option<SupportSpec>,
        /// The blocks it may stand on (`on: ["ns:block", "ns:other"]`, full names,
        /// each a block of the pack); empty or left out: any block offering the
        /// area.
        #[serde(default)]
        on: Vec<String>,
    },
    /// The block connects to the blocks of its group (`namespace:name`, any pack's: connected
    /// blocks of two mods may share one), for the shapes of B3. Per type (root list only).
    Connects { group: String },
    /// The state's collision and selection shapes (ADR 0034), in the block's local
    /// frame; a field left out keeps its default (`shapes.rs`).
    Shape {
        #[serde(default)]
        collision: Option<ShapeSpec>,
        #[serde(default)]
        selection: Option<ShapeSpec>,
    },
    /// The support the state offers on the faces it names, in the local frame; the others
    /// offer what the collision covers.
    Support {
        #[serde(deserialize_with = "shapes::unique_faces")]
        faces: BTreeMap<LocalFace, SupportSpec>,
    },
    /// The block forms corners with its neighbours (ADR 0034's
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
    /// from those), or `use`, which changes nothing and names no `property`: a mod's script
    /// hears it. `faces`: the sides of the local frame it answers on, turned with each state
    /// (every one when left out). `sneaking`: `refused` (a sneaking player places against it,
    /// the ordinary), `either` or `required`. `revert: (after_ms: 1500)`: that long after the last
    /// press the property goes back by itself, to the default state's value or to the one `to`
    /// names; a `toggle` then answers at rest only. What changes is the state's: its light, shapes and
    /// looks come from permutations. The property's one owner. Per type (root list only).
    Interact {
        /// Every action but `use`, which changes nothing, names one.
        #[serde(default)]
        property: String,
        /// What a press does: `toggle`, `cycle()`, `set(value: "...")` or `use`.
        action: InteractAction,
        /// The faces of the block's own frame a press answers on; every one when left out.
        #[serde(default)]
        faces: Option<Vec<LocalFace>>,
        /// Whether a sneaking player presses it: `refused`, `either` or `required`.
        #[serde(default)]
        sneaking: Sneaking,
        /// The time after which a pressed property goes back by itself, and to which value.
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
    /// post and its arms meet in one smooth wall; with `collides: false` it stops nobody, and is
    /// aimed at all the same. Needs `connects`; never with `corners`,
    /// `shape`, `orientable`, `half` or `half_cell`; nothing rises past the cell (one block tall,
    /// the owner's choice). Per type (root list only).
    Connected {
        post: Vec<[u8; 6]>,
        arm: Vec<[u8; 6]>,
        #[serde(default = "joins_full_faces")]
        full_faces: bool,
        #[serde(default = "keeps_its_post")]
        straight_post: bool,
        #[serde(default = "collides")]
        collides: bool,
    },
    /// A tapered stack (ADR 0034 amendment): its `base` (the part attached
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
    /// green and blue scaled by it (`game_voxel::light::Emission::of_level`). Per state: a block with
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
    /// [`game_voxel::shape::MAX_BRANCH_RADIUS`] (8, the full cube, the default), each state a centred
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
    /// A fluid flowing into the block's cell washes it away (ADR 0047): `by` names the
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
    /// The state draws towards the middle of its cell the stacks that lie in the world around it, or
    /// pushes them away (ADR 0093). `mode`: `attract` or `repel`; `reach`: how far, 1 to 16 blocks from
    /// the middle, a ball, through walls (the stacks themselves stop at them); `strength`: the speed it
    /// adds, in blocks per second each second (2 to 60). `falloff`: `linear` (when left out: nothing is
    /// left where the reach ends) or `none`, which a block that repels cannot have. `max_speed` (0.1 to
    /// 20, 4): past it, it adds nothing. What is drawn weighs nothing, and stays in the middle once
    /// there, or against the block when that one is solid; what is pushed away keeps its weight, so
    /// that lifting it takes a `strength` past 28. All that reach a stack add up; of one chunk, 64
    /// act. Per state: a permutation switches it on and off.
    Field {
        mode: FieldMode,
        reach: u8,
        strength: Speed,
        #[serde(default)]
        falloff: Option<FieldFalloff>,
        #[serde(default)]
        max_speed: Option<Speed>,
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
    /// The block's part in a signal (ADR 0075), of a strength from 1 to 15. `gives`: how strong (`level`)
    /// it gives one in the states `when` matches, to the blocks across `sides`, and by those of
    /// `through` to all that is around the block there, when that one conducts. `carries`: it takes the
    /// strongest of what is given to it, whole, and of what the carriers across its `sides` show, less
    /// its `loss` (1), and `shows` it in an `int(0, 15)` of its own; `climbs` (false): also to and from a
    /// carrier one block up or down, over the edge of the block between them; `points` (false): it gives
    /// what it carries only where it is drawn to go and to the block under it, and through these when they
    /// conduct. `reads`, a list: when one of `at_least` (1) comes across its `sides` and when it goes,
    /// `after_ms` (0) later if it lasted, it writes so in `remembers`, a `bool` of its own, and makes the
    /// changes of `rises` or of `falls`. `compares`: it `shows` the signal that comes by its `sides` as the
    /// one that comes `against` it lets it out. `conducts`: whether a signal given into it by a `through`
    /// side reaches what is around it; a block without a `signal` does when it is a whole opaque one, a
    /// block with one only when it says so. Sides are the block's own, all when none is named, and two
    /// blocks meet when each has the side between them. A block that carries neither gives nor reads. Per
    /// type (root list only).
    Signal {
        #[serde(default)]
        gives: Vec<SignalGiven>,
        #[serde(default)]
        carries: Option<SignalCarried>,
        #[serde(default)]
        reads: Vec<SignalRead>,
        #[serde(default)]
        compares: Option<SignalCompared>,
        #[serde(default)]
        conducts: Option<bool>,
    },
    /// It counts what is in a box around it, and shows how many in a property of its own, which its
    /// `signal` may give and its `responds` may test. `counts`: `players` (those whose steps blocks
    /// feel, any part of the body in the box), `stacks` (those lying with their middle in it), `items`
    /// (all that these stacks hold), `held` (the items in the containers of the box), `fullness` (how full
    /// these containers are) or `fluid` (8 for a cell full of it, one less for each step it flowed).
    /// `only`: which items, full names or tags of them (`#ns:tag`), or which fluids for `fluid`; none
    /// named: all. `came_by`: only the players who came into the box by these sides of it, as long as they
    /// stay; `faster_than`: only those who move faster, in blocks per second. `box`: its lowest cell then its highest, both in it, `(x, y, z, x, y, z)` from the
    /// block's own cell and turned with the block; 16 cells a side at most, no farther than 16, and 64 cells
    /// in all for `held`, `fullness` and `fluid`. `shows`: the
    /// property, a `bool` (one step or none) or an `int(0, n)` with `n` up to 15, that nothing else
    /// writes; `each` (1): how many make one step. For `fullness`, which has no `each`, 0 is empty, the
    /// last step full, and the others share what is between. A higher count shows at once, a lower one once it
    /// lasted `keeps_ms` (500, up to 60000; 0: at once). Walls hide nothing. Per type (root list only).
    Senses {
        counts: Counted,
        #[serde(default)]
        only: Vec<String>,
        #[serde(rename = "box")]
        cells: [i8; 6],
        shows: String,
        #[serde(default = "senses::one")]
        each: u16,
        #[serde(default = "senses::keeps_ms")]
        keeps_ms: u32,
        #[serde(default)]
        came_by: Vec<LocalFace>,
        #[serde(default)]
        faster_than: Option<Speed>,
    },
    /// It is the core of a structure that players build block by block (ADR 0094), and shows whether that
    /// one is there: `structure`, a file of `world/structures/`, `pack:name`; `property`, a `bool` that nothing
    /// else writes. The rest of the block reads it: `light` in a permutation, `works`, `interact`, `signal`,
    /// `responds`. It looks as it is placed, as its chunk comes and as one of the structure's cells changes.
    /// Per type (root list only).
    Matches { structure: String, property: String },
    /// It belongs to networks of blocks against each other, which the server keeps and tells scripts of:
    /// two blocks are of one network of a `kind` (`ns:name`) when each offers it on the face they share.
    /// `sides`: the faces of the block's own frame it offers it on, turned with the block; every one when
    /// none is named. One `network` per kind, 4 at most. Per type (root list only).
    Network {
        kind: String,
        #[serde(default)]
        sides: Vec<LocalFace>,
    },
    /// It harms a body that touches it, on its side, standing on it or in its cell when nothing of it
    /// collides (ADR 0086). `harm`: the kind of harm, `pack:name`, a file of `rules/harms/`; `amount`: how
    /// much it takes each time; `every_ms` (500, from 100 to 600000): how long before it may harm the
    /// same body again, all the blocks of that harm together, but for what takes more as time passes;
    /// `sneaking_safe` (false): a body that sneaks takes none.
    Hurts {
        harm: String,
        #[serde(deserialize_with = "crate::gauges::thousandths")]
        amount: i32,
        #[serde(default = "touch::hurts_every_ms")]
        every_ms: u32,
        #[serde(default)]
        sneaking_safe: bool,
    },
    /// A fall onto it harms less (ADR 0086): by `percent` hundredths, 100 for no harm at all. Of the
    /// blocks a body lands on at once, the one that takes the most counts.
    Cushions { percent: u8 },
    /// The stacks of items that lie against it, on it or in its cell when nothing of it collides are
    /// destroyed (ADR 0091), but those of items that say they survive its `harm` (`pack:name`, a file of
    /// `rules/harms/`) or the one that is a kind of.
    DestroysItems { harm: String },
    /// It leads who is in it to another realm (ADR 0109): in its cell when nothing of it collides, else against it or on it.
    /// `realm`: the full name of a realm of the packs (`pack:name`, a file of `world/realms/`), `"main"` for where one comes in
    /// the main one, or `"back"` for where one was before. In the realm it names, it leads back, so that one block does
    /// for both ways. `for`: whose, when that realm is made on demand, which needs it and a block of its own pack:
    /// `player`, one for each, whom it lets in alone, or `everyone`, one for all. `after_ms` (0, up to 60000): how long one has
    /// to be in it. Only who walks into it goes: who comes out of a realm in one, joins in one, or stood there as it was laid or
    /// put in use, leaves it first. Per state, so that one may be out of use.
    LeadsTo {
        realm: String,
        #[serde(default, rename = "for")]
        whose: Option<LeadsFor>,
        #[serde(default)]
        after_ms: u32,
    },
    /// A mod's server-side logic (ADR 0013): never read by the client nor by prediction.
    /// The script `id` reads `params` with `blocks.params` for this block: the one of the
    /// root list, one in a permutation being read by nothing yet.
    Script {
        id: String,
        #[serde(deserialize_with = "parse::script_params")]
        params: ScriptParam,
    },
    /// The block holds stacks of items, shown by the screen `screen` (`pack:name`) when it is
    /// used: as many slots as the screen's groups `from: Block` count. The stacks belong to the
    /// cell (ADR 0088), and a block that holds any is not broken. Needs `interact(action: use)`
    /// and `push(reaction: stays)`; never with what moves it, replaces it or makes it share
    /// its cell. Per type (root list only).
    /// `sides`: what may pass by each side without a player (ADR 0095), `(from: [up], group: "input", may:
    /// [put])`, the first entry of a side that takes the item being the one it goes by; without it, nothing
    /// goes in or out by itself. A player's hand asks nothing of it.
    Container {
        screen: String,
        #[serde(default)]
        sides: Vec<ContainerSide>,
    },
    /// Using the block opens the screen `screen` (`pack:name`), which shows nothing of the block: a place
    /// to work at, with a slot group `from: Grid` (ADR 0092), or a panel of buttons for a script. It
    /// closes when the block goes or the player walks away. For a block that holds stacks, `container`.
    /// Needs `interact(action: use)`. Per type (root list only).
    Opens { screen: String },
    /// Mods may keep data on the block (`docs/specs/mod-data.md`): it belongs to the block type
    /// in the cell, kept through a change of state and gone with any change of type. Needs
    /// `push(reaction: stays)`; never with what moves it, replaces it or makes it share its
    /// cell. The block's own item, when it gives one as it goes, carries the data, and placed
    /// from the hand puts it back. Per type (root list only).
    KeepsData,
    /// The block makes by itself, out of the slots of its container, the recipes of the kinds of place
    /// that its input `makes` (ADR 0092), whether anybody looks or not. `input`, `output` and `fuel`: the
    /// groups `from: Block` of its screen that it takes from, gives to and burns from; without `fuel` it
    /// needs none. `speed` (100): in percent, 1 to 10000. `takes_s` (10): the seconds of a recipe that
    /// says none. `state` (`{ "lit": true }`): what its properties become while something burns, or while
    /// it works when it burns nothing; then they are as its `default` says. `done` and `burning`: the
    /// `Number` values of its screen that show how far the recipe is, and how much of the fuel is left.
    /// Needs `container`. Per type (root list only).
    Works {
        input: String,
        output: String,
        #[serde(default)]
        fuel: Option<String>,
        #[serde(default = "works::speed")]
        speed: u16,
        #[serde(
            rename = "takes_s",
            default = "works::takes_ms",
            deserialize_with = "crate::seconds::seconds"
        )]
        takes_ms: u32,
        #[serde(default)]
        state: BTreeMap<String, Condition>,
        #[serde(default)]
        done: Option<String>,
        #[serde(default)]
        burning: Option<String>,
    },
    /// The block takes stacks by itself into the group `into` of its own container (ADR 0095), one move
    /// `every_s` seconds (0.4) of up to `count` items (1, 64 at most) of one stack. `from`: its sides, in
    /// their order, where it takes from the container that stands against it, by what the `sides` of that one
    /// let it `take`. `box`: the cells where it picks up what lies in the world, as a `senses` writes them;
    /// what a container gives comes first. `only`: which items, full names or tags of them (`#ns:tag`); none
    /// named: all. In a permutation, it does so in these states alone. Needs a `container`.
    Gathers {
        into: String,
        #[serde(default)]
        from: Vec<LocalFace>,
        #[serde(default, rename = "box")]
        cells: Option<[i8; 6]>,
        #[serde(default)]
        only: Vec<String>,
        #[serde(default = "movers::one")]
        count: u16,
        #[serde(
            rename = "every_s",
            default = "movers::every_ms",
            deserialize_with = "crate::seconds::seconds"
        )]
        every_ms: u32,
    },
    /// The block gives by itself what lies in the group `out_of` of its own container (ADR 0095), one move
    /// `every_s` seconds (0.4) of up to `count` items (1, 64 at most) of one stack. `to`: its sides, in their
    /// order; it puts into the container that stands there, by what the `sides` of that one let it `put`, or
    /// goes on to its next side when nothing goes in. `on_ground` (false): where no container stands and
    /// nothing is in the way, it throws into the world. `only`: which items, full names or tags of them (`#ns:tag`); none named: all.
    /// `times`: it does so that many times, the first at once, each time the block turns to a state that
    /// throws, and no more; without it, as long as it is in one. In a permutation, it does so in these states
    /// alone. Needs a `container`.
    Throws {
        out_of: String,
        to: Vec<LocalFace>,
        #[serde(default)]
        on_ground: bool,
        #[serde(default)]
        only: Vec<String>,
        #[serde(default = "movers::one")]
        count: u16,
        #[serde(
            rename = "every_s",
            default = "movers::every_ms",
            deserialize_with = "crate::seconds::seconds"
        )]
        every_ms: u32,
        #[serde(default)]
        times: Option<u8>,
    },
    /// The block keeps some of one fluid (ADR 0098), counted in thousandths of a source: 1000 is what a
    /// source comes to. It belongs to the cell: a change of state keeps it, and what breaks the block or
    /// puts another one there loses it. `holds`: the most it keeps, up to a million sources. `accepts`:
    /// which fluids, by the full names of their blocks or tags of them (`#ns:tag`); none named: any. It
    /// keeps one fluid at a time, and takes another once empty. `shows`: a property, a `bool` (it holds
    /// some) or an `int(0, n)` with `n` up to 15 (0 is empty, `n` full, and the others share what is
    /// between), that nothing else writes; which fluid it is, the block does not show. `sides`: what may
    /// pass by each side, `(from: [up], may: [put])`; without it, both ways by every side. Needs
    /// `push(reaction: stays)`. Per type (root list only).
    Reservoir {
        holds: u32,
        #[serde(default)]
        accepts: Vec<String>,
        #[serde(default)]
        shows: Option<String>,
        #[serde(default)]
        sides: Vec<ReservoirSide>,
    },
    /// The block fills its own `reservoir` by itself (ADR 0098), one move `every_s` seconds (0.4). `from`:
    /// its sides, in their order, where it takes up to `amount` (250) thousandths of a source from the
    /// `reservoir` that stands against it, by what the `sides` of that one let it `take`. `sources`
    /// (false): it also takes a source that lies there, away from the world, once it has room for all of
    /// it. In a permutation, it does so in these states alone. Needs a `reservoir`.
    Draws {
        from: Vec<LocalFace>,
        #[serde(default)]
        sources: bool,
        #[serde(default = "reservoirs::amount")]
        amount: u32,
        #[serde(
            rename = "every_s",
            default = "movers::every_ms",
            deserialize_with = "crate::seconds::seconds"
        )]
        every_ms: u32,
    },
    /// The block empties its own `reservoir` by itself (ADR 0098), one move `every_s` seconds (0.4). `to`:
    /// its sides, in their order, where it gives up to `amount` (250) thousandths of a source to the
    /// `reservoir` that stands against it, by what the `sides` of that one let it `put`, or goes on to its
    /// next side when nothing goes in. `sources` (false): it also makes a source there, where the fluid may
    /// be and is not a source yet, once it holds one. In a permutation, it does so in these states alone.
    /// Needs a `reservoir`.
    Drains {
        to: Vec<LocalFace>,
        #[serde(default)]
        sources: bool,
        #[serde(default = "reservoirs::amount")]
        amount: u32,
        #[serde(
            rename = "every_s",
            default = "movers::every_ms",
            deserialize_with = "crate::seconds::seconds"
        )]
        every_ms: u32,
    },
    /// What a player holds changes the block when it uses it: at most 16 `rules`, the first that fits being the one.
    /// Each: `by` (an item, a tag of items, or a class of tools), then `into`, the block it becomes, or `set`,
    /// the properties it changes; if wanted, the `faces` pressed, the states it is in (`when`), `above: clear`,
    /// how many of the item it `takes` and what that `leaves`, and what the block `gives`. The block's
    /// `interact` or `swing` comes first where it answers; a player that sneaks does neither. Shared: a
    /// press is predicted. Never on a fluid. Per type (root list only).
    Worked { rules: Vec<WorkedRule> },
}

/// A speed as a pack writes it, in blocks per second (any number a file may hold: checked where
/// it is compiled).
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(transparent)]
pub struct Speed(pub f64);

// Compared as the file wrote it; a NaN is refused before anything compares it.
impl Eq for Speed {}

/// Which way a `field` moves what is around it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldMode {
    /// Towards the middle of the block.
    Attract,
    /// Away from it.
    Repel,
}

/// What the distance takes of a `field`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldFalloff {
    /// Nothing: it is as strong everywhere in its reach.
    None,
    /// The farther the weaker, down to nothing where its reach ends.
    Linear,
}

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
    /// a wall mount, placed against the block clicked.
    Behind,
    /// The block above its top face: a hanging block.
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

/// A type's `script` component, as the server keeps it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScriptedBlock {
    /// The script, `pack:name`.
    pub script: String,
    pub params: ScriptParam,
}

/// The type's `script`, the one of its root list.
pub(in crate::blocks) fn type_script(block: &BlockEntry) -> Option<ScriptedBlock> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Script { id, params } => Some(ScriptedBlock {
                script: id.clone(),
                params: params.clone(),
            }),
            _ => None,
        })
}

/// The type's container screen, the one of its root list.
pub(in crate::blocks) fn type_container(block: &BlockEntry) -> Option<&str> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Container { screen, .. } => Some(screen.as_str()),
            _ => None,
        })
}

/// The screen that using the type opens without showing anything of it, the one of its root list.
pub(in crate::blocks) fn type_opens(block: &BlockEntry) -> Option<&str> {
    let mut placed = block.components.iter();
    placed.find_map(|placed| match &placed.component {
        Component::Opens { screen } => Some(screen.as_str()),
        _ => None,
    })
}

/// Whether the type declares `keeps_data`, in its root list.
pub(in crate::blocks) fn type_keeps_data(block: &BlockEntry) -> bool {
    (block.components.iter()).any(|placed| matches!(placed.component, Component::KeepsData))
}

/// Where a component's data goes (ADR 0033 "Scope"). Every component is classified by
/// [`scope`]'s exhaustive `match`: a new variant does not compile until its scope is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// Generates properties; root list only.
    Trait,
    /// Read by `game_sim`, the mesher, the snapshot and the hash: predicted.
    Shared,
    /// Server only (scripts): never sent, never predicted. But for where wires are drawn to a block with
    /// a `signal` (`type_signal`), which is shared; how strong a signal is and what it does is not.
    Server,
}

/// The scope of `component` (no `_` arm: keep it so).
#[must_use]
pub const fn scope(component: &Component) -> Scope {
    match component {
        Component::Orientable { .. }
        | Component::Half
        | Component::Mount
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
        | Component::Field { .. }
        | Component::SkyCap { .. }
        | Component::Worked { .. }
        | Component::HoldsFluid => Scope::Shared,
        Component::Script { .. }
        | Component::Hurts { .. }
        | Component::Cushions { .. }
        | Component::DestroysItems { .. }
        | Component::LeadsTo { .. }
        | Component::Container { .. }
        | Component::Opens { .. }
        | Component::KeepsData
        | Component::Works { .. }
        | Component::Gathers { .. }
        | Component::Throws { .. }
        | Component::Reservoir { .. }
        | Component::Draws { .. }
        | Component::Drains { .. }
        | Component::Collapse { .. }
        | Component::Falls { .. }
        | Component::Push { .. }
        | Component::Responds { .. }
        | Component::Timed { .. }
        | Component::Spreads { .. }
        | Component::Signal { .. }
        | Component::Senses { .. }
        | Component::Matches { .. }
        | Component::Network { .. }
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
            Self::Mount => MOUNT,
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
            Self::Field { .. } => "field",
            Self::Responds { .. } => "responds",
            Self::Timed { .. } => "timed",
            Self::Spreads { .. } => "spreads",
            Self::Signal { .. } => "signal",
            Self::Senses { .. } => "senses",
            Self::Matches { .. } => "matches",
            Self::Network { .. } => "network",
            Self::Hurts { .. } => "hurts",
            Self::Cushions { .. } => "cushions",
            Self::DestroysItems { .. } => "destroys_items",
            Self::LeadsTo { .. } => "leads_to",
            Self::Script { .. } => "script",
            Self::Container { .. } => "container",
            Self::Opens { .. } => "opens",
            Self::KeepsData => "keeps_data",
            Self::Works { .. } => "works",
            Self::Gathers { .. } => "gathers",
            Self::Throws { .. } => "throws",
            Self::Reservoir { .. } => "reservoir",
            Self::Draws { .. } => "draws",
            Self::Drains { .. } => "drains",
            Self::Worked { .. } => "worked",
        }
    }

    /// What a permutation's component replaces: its name, or a script's id.
    fn kind(&self) -> String {
        match self {
            Self::Script { id, .. } => format!("script({id})"),
            Self::Network { kind, .. } => format!("network({kind})"),
            other => other.name().to_owned(),
        }
    }

    /// Whether the component is one per block type, never per state (traits, which generate
    /// the properties; `requires_support` and `connects`, carried by the type): root only.
    const fn per_type(&self) -> bool {
        // No `_` arm: a new component is classed here, or it does not compile.
        match self {
            Self::Orientable { .. }
            | Self::Half
            | Self::Mount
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
            | Self::Signal { .. }
            | Self::Senses { .. }
            | Self::Matches { .. }
            | Self::Network { .. }
            | Self::Container { .. }
            | Self::Opens { .. }
            | Self::KeepsData
            | Self::Works { .. }
            | Self::Reservoir { .. }
            | Self::Worked { .. } => true,
            Self::Replaceable
            | Self::Shape { .. }
            | Self::Support { .. }
            | Self::Light { .. }
            | Self::Dampens { .. }
            | Self::Push { .. }
            | Self::Surface { .. }
            | Self::Climbable { .. }
            | Self::Drag { .. }
            | Self::Carries { .. }
            | Self::Lift { .. }
            | Self::Field { .. }
            | Self::Hurts { .. }
            | Self::Cushions { .. }
            | Self::DestroysItems { .. }
            | Self::LeadsTo { .. }
            | Self::Gathers { .. }
            | Self::Throws { .. }
            | Self::Draws { .. }
            | Self::Drains { .. }
            | Self::Script { .. } => false,
        }
    }
}

/// A component and where its text starts in the file (1-based).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Placed {
    pub component: Component,
    pub line: usize,
    pub col: usize,
    /// What the file says, in one form (`written.rs`), for the content report.
    pub text: String,
}

/// A permutation: its condition (property → the values it matches) and its components.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Permutation {
    pub when: BTreeMap<String, Vec<String>>,
    pub components: Vec<Placed>,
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

/// The default of `connected`'s `collides`.
const fn collides() -> bool {
    true
}

/// The values of state `index` of `def`, by property name (the last property fastest, ADR 0033
/// order).
pub(crate) fn state_values(
    def: &game_voxel::registry::BlockTypeDef,
    index: usize,
) -> BTreeMap<&str, &str> {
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
    def: &game_voxel::registry::BlockTypeDef,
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

#[cfg(test)]
mod tests;
