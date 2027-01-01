//! The content hash of a block registry (ADR 0012): BLAKE3 of one [`CONTENT_HASH_VERSION`]
//! byte followed by the postcard encoding of the definitions in id order (name, flags, map
//! colour), then (version 2, ADR 0033) the block types (name, properties with their
//! values, default, connection group, the blocks it stands on, the
//! declared shape set of each state, and its corner variants' shapes), the state each id names, and
//! the shape tables (ADR 0034). Built from the registry's lists, never from a
//! `HashMap`: the same registry always gives the same hash, on every machine. Version 3 (ADR
//! 0042 amendment of 2026-12-20) adds each block type's sky cap after its light; version 4
//! (ADR 0034 amendment of 2026-12-21) its branching after the sky cap;
//! version 5 (ADR 0047) its fluid motion after the branching; version 6 (ADR 0047's pair
//! rule) whether it holds fluid, after its fluid motion; version 7 (ADR 0051) each state's
//! movement surface after it; version 9 (ADR 0051; 8 had one bit per state) how each
//! state is climbed, then what it does to a body's motion, after those; version 11 (ADR
//! 0041's amendment of 2026-12-22) what a press does, then; version 13 (ADR 0042's amendment
//! of 2026-12-23) what each state takes from block light, then; version 14 (ADR 0033's amendment
//! of 2026-12-23) what the type leaves in its place, then; version 15 (ADR 0056) where the cells
//! of its blocks lie, then. Version 16 (ADR 0023) adds the item types in name order, after the
//! block tags; version 17 (ADR 0021 and 0023) what mining each block type takes, last of the
//! type, and each item's tool, last of the item; version 18 (ADR 0055) the bodies in name order,
//! after the items, and which one players have; version 19 (ADR 0071) the screen definitions in
//! name order, after the bodies; version 20 (ADR 0034's amendment of 2026-12-25) the ramp of each
//! shape; version 22 (ADR 0075) what each block type shows of signals, last of the type (21 was
//! never used); version 23 (ADR 0080 and 0081) the skies' rules in name order, after the screens, and
//! which one worlds have; version 25 (ADR 0086) the names and bounds of the gauges in name order,
//! after the skies; version 26 (ADR 0088) whose slots each screen group shows; version 27 (ADR 0086)
//! how each item is consumed, last of the item; version 28 (ADR 0092) the recipes, after them; version 29
//! (ADR 0093) the field of each state's motion, last of it; version 30 (ADR 0092) what each thing a
//! recipe takes gives back of its uses, last of it, what each item makes its player wait for, last of the
//! item, and what things in hand make of the blocks they are used on, after the recipes; version 31 (ADR 0099)
//! whether what is in hand spares blocks where they break at once, last of each item, and the modes
//! in name order with the one a new world proposes, last of all; version 32 the slots where things are worn that
//! each screen group shows, last of the group; version 33 the name of each after its number; version 34 how
//! statuses let bodies glide; version 35 what players give each screen and what its actions commit them to, last of it;
//! version 38 (ADR 0101) how a bare hand strikes, after the items, and whether the players of each mode strike; version 39
//! (ADR 0071) the lists of each screen, last of it, and the inputs that are a row of one; version 40
//! what of each list is searched and what orders it, last of the list; version 41 (ADR 0097) whether a body holds
//! on to solid blocks, last of what it can, and how, last of the body; version 42 (ADR 0023 and 0091) what
//! each item asks to place its block, all the tools it is, and how its stacks move; version 43 (ADR 0106) what is
//! drawn, thrown and flies; version 44 (ADR 0107) what stacks may carry besides their type, after what flies, and what
//! a recipe puts on the stack it hands on, last of each ingredient. Aliases are never hashed nor sent (a registry and its
//! `BlockRegistry::without_aliases` hash alike).
//!
//! The server stores the hash of a world's registry in the world database and logs when it
//! changes. The hashed bytes, [`encode_preimage`], are also the registry snapshot's payload
//! (`snapshot.rs`): a change of their layout bumps [`CONTENT_HASH_VERSION`] (and
//! `PROTOCOL_VERSION`), and `the_preimage_layout_is_pinned` fails until it does. Block
//! appearances (client-side files) never enter it. The tint fields of ADR 0019 join it later,
//! as a new [`CONTENT_HASH_VERSION`].

use std::fmt;

use game_voxel::{
    BlockRegistry,
    motion::LyingMotion,
    registry::{BlockType, ShapeTables},
};

use crate::bodies::PackBodies;
use crate::gauges::GaugeTable;
use crate::items::{ItemRegistry, Placing, Strikes};
use crate::modes::ModeTable;
use crate::recipes::RecipeTable;
use crate::screens::ScreenDefs;
use crate::skies::PackSkies;

/// Version of the hashed encoding: the first byte hashed, so a change of encoding never
/// collides with an old hash.
pub const CONTENT_HASH_VERSION: u8 = 44;

/// A content hash. `Display` is 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ContentHash(pub [u8; 32]);

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// The hash of the definitions of `registry`, `items`, `bodies`, `screens`, `skies`, `gauges`,
/// `recipes` and `modes`, in id order.
///
/// The bytes hashed after the version are exactly postcard's encoding of a
/// `Vec<(String, u8, [u8; 3])>` (a varint length, then per block a varint length and the
/// name's bytes, the flags byte and the three colour bytes; arrays have no length), written
/// here directly so hashing cannot fail; a test checks them against postcard.
#[expect(
    clippy::too_many_arguments,
    reason = "each part of the content, in the order of the hash"
)]
pub fn content_hash(
    registry: &BlockRegistry,
    items: &ItemRegistry,
    bodies: &PackBodies,
    screens: &ScreenDefs,
    skies: &PackSkies,
    gauges: &GaugeTable,
    recipes: &RecipeTable,
    modes: &ModeTable,
) -> ContentHash {
    hash_preimage(&encode_preimage(
        registry, items, bodies, screens, skies, gauges, recipes, modes,
    ))
}

/// The bytes [`content_hash`] hashes: the version byte, then the definitions (the registry
/// snapshot's payload, and the content cache's files).
#[expect(
    clippy::too_many_arguments,
    reason = "each part of the content, in the order of the hash"
)]
pub fn encode_preimage(
    registry: &BlockRegistry,
    items: &ItemRegistry,
    bodies: &PackBodies,
    screens: &ScreenDefs,
    skies: &PackSkies,
    gauges: &GaugeTable,
    recipes: &RecipeTable,
    modes: &ModeTable,
) -> Vec<u8> {
    let mut out = vec![CONTENT_HASH_VERSION];
    encode(registry, &mut out);
    encode_items(items, &mut out);
    encode_bodies(bodies, &mut out);
    encode_screens(screens, &mut out);
    encode_skies(skies, &mut out);
    encode_gauges(gauges, &mut out);
    encode_recipes(recipes, &mut out);
    encode_modes(modes, &mut out);
    out
}

/// ADR 0099 (version 31): the modes in name order, each its name then its rules as postcard lays
/// [`ModeRules`] out, then an option of the number of the one a new world proposes.
///
/// [`ModeRules`]: crate::modes::ModeRules
pub(crate) fn encode_modes(modes: &ModeTable, out: &mut Vec<u8>) {
    varint(modes.iter().len(), out);
    for (name, rules) in modes.iter() {
        string(name, out);
        // Names, numbers and flags: nothing postcard may refuse.
        out.extend(postcard::to_stdvec(rules).unwrap_or_default());
    }
    match modes.first() {
        None => out.push(0),
        Some(number) => out.extend([1, number]),
    }
}

/// ADR 0092 (version 28): the kinds of places in name order, then the recipes in name order, each as
/// postcard lays [`RecipeKind`] and [`Recipe`] out; then (version 30) the blocks that something in hand works, in
/// name order, each its name then its rules as postcard lays [`Work`] out, and the fluids taken and poured, in name
/// order, each as postcard lays [`PouredFluid`] out.
///
/// [`PouredFluid`]: crate::recipes::PouredFluid
/// [`Work`]: crate::recipes::Work
/// [`RecipeKind`]: crate::recipes::RecipeKind
/// [`Recipe`]: crate::recipes::Recipe
pub(crate) fn encode_recipes(recipes: &RecipeTable, out: &mut Vec<u8>) {
    // Names, numbers and lists: nothing postcard may refuse.
    varint(recipes.kinds().len(), out);
    for kind in recipes.kinds() {
        out.extend(postcard::to_stdvec(kind).unwrap_or_default());
    }
    varint(recipes.recipes().len(), out);
    for recipe in recipes.recipes() {
        out.extend(postcard::to_stdvec(recipe).unwrap_or_default());
    }
    varint(recipes.worked().iter().len(), out);
    for (block, rules) in recipes.worked().iter() {
        string(block, out);
        varint(rules.len(), out);
        for rule in rules {
            out.extend(postcard::to_stdvec(rule).unwrap_or_default());
        }
    }
    let pours = recipes.worked().pours();
    varint(pours.iter().len(), out);
    for fluid in pours.iter() {
        out.extend(postcard::to_stdvec(fluid).unwrap_or_default());
    }
}

/// ADR 0086 (version 25): the gauges in name order, each its name then its bounds as postcard lays
/// [`GaugeBounds`] out. Their rules are the server's alone.
///
/// [`GaugeBounds`]: crate::gauges::GaugeBounds
pub(crate) fn encode_gauges(gauges: &GaugeTable, out: &mut Vec<u8>) {
    varint(gauges.iter().len(), out);
    for (name, bounds) in gauges.iter() {
        string(name, out);
        // Two numbers: nothing postcard may refuse.
        out.extend(postcard::to_stdvec(&bounds).unwrap_or_default());
    }
}

/// ADR 0080 (version 23): the rules of the skies in name order, each its name then its fields as
/// [`SkyRules`] lays them out, then an option of the number of the one worlds have.
///
/// [`SkyRules`]: crate::skies::SkyRules
pub(crate) fn encode_skies(skies: &PackSkies, out: &mut Vec<u8>) {
    varint(skies.iter().len(), out);
    for (name, rules) in skies.iter() {
        string(name, out);
        // Names, numbers and options: nothing postcard may refuse, and what it left out the
        // snapshot's own check would not read back.
        out.extend(postcard::to_stdvec(rules).unwrap_or_default());
    }
    match skies.world_index() {
        None => out.push(0),
        Some(number) => {
            out.push(1);
            varint(usize::from(number), out);
        }
    }
}

/// ADR 0071 (version 19): the screen definitions in name order, each its name then its slot
/// groups, values, actions, inputs, confirmations (version 35) and lists (version 39) as postcard lays [`ScreenDef`] out.
///
/// [`ScreenDef`]: crate::screens::ScreenDef
pub(crate) fn encode_screens(screens: &ScreenDefs, out: &mut Vec<u8>) {
    varint(screens.len(), out);
    for (name, screen) in screens.iter() {
        string(name, out);
        // Names, numbers and flags: nothing postcard may refuse, and what it left out the
        // snapshot's own check would not read back.
        out.extend(postcard::to_stdvec(screen).unwrap_or_default());
    }
}

/// ADR 0055 (version 18): the bodies in name order, each its name then its fields as [`Body`]
/// lays them out, then an option of the number of the one players have.
///
/// [`Body`]: crate::bodies::Body
pub(crate) fn encode_bodies(bodies: &PackBodies, out: &mut Vec<u8>) {
    varint(bodies.iter().len(), out);
    for (name, body) in bodies.iter() {
        string(name, out);
        // Options of numbers and flags: nothing postcard may refuse, and what it left out the
        // snapshot's own check would not read back.
        out.extend(postcard::to_stdvec(body).unwrap_or_default());
    }
    match bodies.players() {
        None => out.push(0),
        Some(number) => {
            out.push(1);
            varint(usize::from(number), out);
        }
    }
}

/// ADR 0023 (version 16): the item types, in name order: name, most per stack, then an option
/// of the uses it takes, one of the name of the block it places, what it asks for that (version 42), its tools, one for each class (a list since
/// version 42), an option of how it is consumed (ADR 0086, version 27) and one of its cooldown (version 30), then whether it
/// spares blocks (version 31), an option of how it strikes (ADR 0101, version 37), how its stacks move (ADR 0091,
/// version 42), then options of how it is drawn, of what it throws and of the number of what it flies as (ADR 0106, version
/// 43). After them all, an
/// option of how a bare hand strikes (version 38), then the projectiles in name order (version 43), each its name then its
/// fields as postcard lays [`Flight`](crate::projectiles::Flight) out.
pub(crate) fn encode_items(items: &ItemRegistry, out: &mut Vec<u8>) {
    varint(items.len(), out);
    for (_, item) in items.iter() {
        string(&item.name, out);
        varint(usize::from(item.max_stack), out);
        match item.uses() {
            None => out.push(0),
            Some(uses) => {
                out.push(1);
                varint(usize::from(uses), out);
            }
        }
        match &item.places {
            None => out.push(0),
            Some(block) => {
                out.push(1);
                string(block, out);
            }
        }
        encode_placing(&item.placing, out);
        varint(item.tools.len(), out);
        for tool in &item.tools {
            string(&tool.class, out);
            out.push(tool.tier);
            varint(usize::from(tool.speed), out);
        }
        match &item.consumed {
            None => out.push(0),
            Some(consumed) => {
                out.push(1);
                varint(usize::try_from(consumed.takes_ms).unwrap_or(0), out);
                // Names and numbers: nothing postcard may refuse.
                out.extend(postcard::to_stdvec(&consumed.while_under).unwrap_or_default());
            }
        }
        match &item.cooldown {
            None => out.push(0),
            Some(cooldown) => {
                out.push(1);
                varint(usize::try_from(cooldown.lasts_ms).unwrap_or(0), out);
                string(&cooldown.group, out);
            }
        }
        out.push(u8::from(item.spares_blocks));
        encode_strikes(item.strikes.as_ref(), out);
        encode_motion(&item.lies, out);
        // Numbers and lists of them: nothing postcard may refuse.
        let thrown = (item.drawn, &item.throws, item.projectile);
        out.extend(postcard::to_stdvec(&thrown).unwrap_or_default());
    }
    encode_strikes(items.hand(), out);
    varint(items.flights().iter().len(), out);
    for (name, flight) in items.flights().iter() {
        string(name, out);
        out.extend(postcard::to_stdvec(flight).unwrap_or_default());
    }
    varint(items.improvements().iter().len(), out);
    for improvement in items.improvements().iter() {
        // Names, numbers and lists of them: nothing postcard may refuse.
        out.extend(postcard::to_stdvec(improvement).unwrap_or_default());
    }
}

/// What an item asks to place its block: how many go, an option of how far, the blocks it goes on.
fn encode_placing(placing: &Placing, out: &mut Vec<u8>) {
    // A number, an option of one and names: nothing postcard may refuse.
    let told = (placing.consumes, placing.range, &placing.on);
    out.extend(postcard::to_stdvec(&told).unwrap_or_default());
}

/// How a stack of an item moves: its weight, an option of what is out of a fluid, its bounce, its slides.
fn encode_motion(motion: &LyingMotion, out: &mut Vec<u8>) {
    varint(usize::from(motion.gravity), out);
    match motion.floats {
        None => out.push(0),
        Some(share) => out.extend([1, share]),
    }
    out.push(motion.bounce);
    varint(usize::from(motion.slides), out);
}

fn encode_strikes(strikes: Option<&Strikes>, out: &mut Vec<u8>) {
    match strikes {
        None => out.push(0),
        Some(strikes) => {
            out.push(1);
            // Numbers: nothing postcard may refuse.
            out.extend(postcard::to_stdvec(strikes).unwrap_or_default());
        }
    }
}

/// BLAKE3 of a preimage.
pub(crate) fn hash_preimage(preimage: &[u8]) -> ContentHash {
    ContentHash(*blake3::hash(preimage).as_bytes())
}

/// The postcard bytes of the definitions (see [`content_hash`]): postcard's layout of
/// `snapshot::ContentPreimage` (blocks, types, rows), written by hand so it cannot fail.
fn encode(registry: &BlockRegistry, out: &mut Vec<u8>) {
    varint(registry.len(), out);
    for (_, name, flags, color) in registry.iter() {
        string(name, out);
        out.push(flags.0);
        out.extend_from_slice(&color);
    }
    let types = registry.type_defs();
    varint(types.len(), out);
    for (number, def) in (0..=u16::MAX).map(BlockType).zip(&types) {
        string(&def.name, out);
        varint(def.properties.len(), out);
        for property in &def.properties {
            string(&property.name, out);
            varint(property.values.len(), out);
            for value in &property.values {
                string(value, out);
            }
        }
        varint(def.default.len(), out);
        for value in &def.default {
            varint(usize::from(*value), out);
        }
        // Its connection group (an option). What a state needs to stand is in its shape set.
        match &def.connects {
            None => out.push(0),
            Some(group) => {
                out.push(1);
                string(group, out);
            }
        }
        // The block types it may stand on (sorted names; none: any).
        varint(def.support_on.len(), out);
        for name in &def.support_on {
            string(name, out);
        }
        // Each state's declared shape set (none: the flags' meaning).
        let sets = registry.type_shape_sets(number);
        varint(sets.len(), out);
        for set in sets {
            varint(usize::from(*set), out);
        }
        // Each state's corner variants (none: it forms no corners), the collision
        // then the selection shape of each corner.
        let corners = registry.type_corner_shapes(number);
        varint(corners.len(), out);
        for state in corners {
            for [collision, selection] in state {
                varint(usize::from(*collision), out);
                varint(usize::from(*selection), out);
            }
        }
        // ADR 0034 amendment of 2026-12-19: each state's connected variants (none: it
        // connects to nothing), per mask its collision then its selection shape, then whether
        // its sides connect to full faces.
        let connections = registry.type_connection_shapes(number);
        varint(connections.len(), out);
        for state in connections {
            for [collision, selection] in state {
                varint(usize::from(*collision), out);
                varint(usize::from(*selection), out);
            }
        }
        out.push(connection_flags(registry, number));
        // ADR 0041: the property an interact swings (an option of its index).
        match registry.type_swing(number) {
            None => out.push(0),
            Some(index) => out.extend_from_slice(&[1, index]),
        }
        // ADR 0041: the groups its sides join (sorted names).
        let joins = registry.type_joins(number);
        varint(joins.len(), out);
        for group in joins {
            string(group, out);
        }
        // ADR 0042: each state's light (red, green, blue), none when no state emits.
        let light = registry.type_light(number);
        varint(light.len(), out);
        for emission in light {
            out.extend_from_slice(&emission.channels());
        }
        // ADR 0042 amendment of 2026-12-20 (version 3): its sky cap, an option of one byte.
        match registry.type_sky_cap(number) {
            None => out.push(0),
            Some(level) => out.extend_from_slice(&[1, level]),
        }
        // Its branching, an option of `solid_from` and each
        // state's radius.
        match registry.type_branching(number) {
            None => out.push(0),
            Some(branching) => {
                out.extend_from_slice(&[1, branching.solid_from]);
                varint(branching.radii.len(), out);
                out.extend_from_slice(&branching.radii);
            }
        }
        // ADR 0047 (version 5): its fluid motion, an option of seven `u16` varints.
        match registry.type_fluid(number) {
            None => out.push(0),
            Some(motion) => {
                out.push(1);
                for value in fluid_values(motion) {
                    varint(usize::from(value), out);
                }
            }
        }
        // ADR 0047 (version 6): whether it holds fluid, a postcard `bool`.
        out.push(u8::from(registry.type_holds_fluid(number)));
        // ADR 0051 (version 7): each state's movement surface (slip, speed, jump as varints,
        // bounce as one byte; version 10: then the sneaking bounce as one, the rebound's cap as a
        // varint and `sprint` as a `bool`), none when every state is ordinary ground.
        let surfaces = registry.type_surface(number);
        varint(surfaces.len(), out);
        for surface in surfaces {
            varint(usize::from(surface.slip), out);
            varint(usize::from(surface.speed), out);
            varint(usize::from(surface.jump), out);
            out.extend_from_slice(&[surface.bounce, surface.sneak_bounce]);
            varint(usize::from(surface.bounce_max), out);
            out.push(u8::from(surface.sprint));
        }
        // ADR 0051 (version 9): how each state is climbed (an option of its four speeds as
        // varints, then `push` and `jump` as `bool`s), none when no state is.
        let climbs = registry.type_climb(number);
        varint(climbs.len(), out);
        for climb in climbs {
            let Some(climb) = climb else {
                out.push(0);
                continue;
            };
            out.push(1);
            for speed in [climb.up, climb.down, climb.sideways, climb.sneak_down] {
                varint(usize::from(speed), out);
            }
            out.extend_from_slice(&[u8::from(climb.push), u8::from(climb.jump)]);
        }
        // ADR 0051 (version 9): what each state does to a body's motion, none when no state
        // does anything.
        let motions = registry.type_motion(number);
        varint(motions.len(), out);
        for motion in motions {
            write_motion(motion, out);
        }
        // ADR 0041 (version 11): what a press does.
        write_interact(registry.type_interact(number), out);
        // ADR 0042 amendment of 2026-12-23 (version 13): what each state takes from block light
        // (red, green, blue), none when no state does.
        let dampens = registry.type_dampening(number);
        varint(dampens.len(), out);
        for taken in dampens {
            out.extend_from_slice(&taken.channels());
        }
        // ADR 0033's amendment of 2026-12-23 (version 14): what it leaves in its place.
        write_remains(registry.type_remains(number), out);
        // ADR 0056 (version 15): where the cells of its blocks lie.
        write_multi_cell(registry.type_multi_cell(number), out);
        // ADR 0021 (version 17): what mining it takes.
        write_mining(registry.type_mining(number), out);
        // ADR 0075 (version 22): what it shows of the signals it has a part in.
        write_signal(registry.type_signal(number), out);
    }
    // The state each id names: none for an untyped registry (no row list at all).
    if types.is_empty() {
        varint(0, out);
    } else {
        varint(registry.len(), out);
        for id in registry.ids() {
            match (registry.block_type(id), registry.state_index(id)) {
                (Some(block), Some(index)) => {
                    out.push(1);
                    varint(usize::from(block.0), out);
                    varint(usize::from(index), out);
                }
                _ => out.push(0),
            }
        }
    }
    encode_shape_tables(registry.shape_tables(), out);
    // ADR 0040: the block tags shared code reads, by name, each with its members as type
    // numbers (sorted by name, as the registry keeps them).
    let tags = registry.tag_defs();
    varint(tags.len(), out);
    for tag in tags {
        string(&tag.name, out);
        varint(tag.members.len(), out);
        for member in &tag.members {
            let number = registry.type_of(member).map_or(0, |block| block.0);
            varint(usize::from(number), out);
        }
    }
}

/// The shape tables (ADR 0034), as the registry built them: the shapes (each a
/// list of boxes, six raw bytes per box: `min` then `max`, then the byte of its ramp), the footprints (16 rows, each a
/// `u16` varint) and the sets (collision, selection, six supports as varints, the occlusion
/// byte, then the needed face byte and the needed area as a varint).
fn encode_shape_tables(tables: &ShapeTables, out: &mut Vec<u8>) {
    varint(tables.shapes().len(), out);
    for shape in tables.shapes() {
        varint(shape.boxes().len(), out);
        for one in shape.boxes() {
            out.extend_from_slice(&one.min);
            out.extend_from_slice(&one.max);
        }
        out.push(shape.ramp_code());
    }
    varint(tables.footprints().len(), out);
    for footprint in tables.footprints() {
        for row in footprint.0 {
            varint(usize::from(row), out);
        }
    }
    varint(tables.sets().len(), out);
    for set in tables.sets() {
        varint(usize::from(set.collision), out);
        varint(usize::from(set.selection), out);
        for support in set.support {
            varint(usize::from(support), out);
        }
        out.push(set.occludes);
        // What the state needs to stand (0, or 1 + a face) and the area.
        out.push(set.needs);
        varint(usize::from(set.needs_area), out);
    }
}

/// A postcard string: its byte length, then its bytes.
fn string(text: &str, out: &mut Vec<u8>) {
    varint(text.len(), out);
    out.extend_from_slice(text.as_bytes());
}

/// A type's press (ADR 0041): 0 for none, else 1, its property's index, per value an option of
/// the one written, the faces per state (or none), and its sneaking byte.
pub(crate) fn write_interact(interact: Option<&game_voxel::interact::Interact>, out: &mut Vec<u8>) {
    let Some(interact) = interact else {
        out.push(0);
        return;
    };
    out.extend_from_slice(&[1, interact.property]);
    varint(interact.next.len(), out);
    for next in &interact.next {
        match next {
            None => out.push(0),
            Some(value) => out.extend_from_slice(&[1, *value]),
        }
    }
    varint(interact.faces.len(), out);
    out.extend_from_slice(&interact.faces);
    out.push(interact.sneaking as u8);
}

/// What a type leaves in its place (ADR 0033): an option of three optional names, by
/// `game_voxel::registry::Loss`, then whether the properties both have are kept, a `bool`.
pub(crate) fn write_remains(remains: Option<&game_voxel::registry::Remains>, out: &mut Vec<u8>) {
    let Some(remains) = remains else {
        out.push(0);
        return;
    };
    out.push(1);
    for left in &remains.left {
        match left {
            None => out.push(0),
            Some(name) => {
                out.push(1);
                string(name, out);
            }
        }
    }
    out.push(u8::from(remains.keeps));
}

/// Where the cells of a type's blocks lie (ADR 0056): an option of each state's, three signed
/// bytes, the parts a placement may start from, a byte each, and whether the others replace, a
/// `bool`.
pub(crate) fn write_multi_cell(
    multi_cell: Option<&game_voxel::registry::MultiCell>,
    out: &mut Vec<u8>,
) {
    let Some(multi_cell) = multi_cell else {
        out.push(0);
        return;
    };
    out.push(1);
    varint(multi_cell.cells.len(), out);
    for cell in &multi_cell.cells {
        out.extend_from_slice(&cell.map(i8::cast_unsigned));
    }
    varint(multi_cell.anchors.len(), out);
    out.extend_from_slice(&multi_cell.anchors);
    out.push(u8::from(multi_cell.replaces));
}

/// What mining a type takes (ADR 0021): an option of its ticks (a varint), an option of its tool
/// class, the tier (a byte), whether it needs that tool (a `bool`) and the wrong-tool percent (a
/// varint).
pub(crate) fn write_mining(mining: Option<&game_voxel::mining::Mining>, out: &mut Vec<u8>) {
    let Some(mining) = mining else {
        out.push(0);
        return;
    };
    out.push(1);
    varint(usize::from(mining.ticks), out);
    match &mining.tool {
        None => out.push(0),
        Some(class) => {
            out.push(1);
            string(class, out);
        }
    }
    out.extend_from_slice(&[mining.tier, u8::from(mining.requires_tool)]);
    varint(usize::from(mining.wrong_tool), out);
}

/// What a type shows of signals (ADR 0075): an option of the sides wires join each state by (a varint
/// count, then a byte a state) and whether it conducts them, points and climbs (three `bool`s).
pub(crate) fn write_signal(signal: Option<&game_voxel::registry::SignalShape>, out: &mut Vec<u8>) {
    let Some(signal) = signal else {
        out.push(0);
        return;
    };
    out.push(1);
    varint(signal.joins.len(), out);
    out.extend_from_slice(&signal.joins);
    out.extend([signal.conducts, signal.points, signal.climbs].map(u8::from));
    varint(signal.lies.len(), out);
    out.extend(signal.lies.iter().map(|&side| side as u8));
}

/// A motion (ADR 0051): an option each of its drag (four `u16` varints, two `bool`s), its carry
/// (the direction's index, a varint, two `bool`s), its lift (the direction's index, two
/// varints, the reach's byte, three `bool`s) and its field (ADR 0093: whether it repels, the reach's
/// byte, the strength's varint, whether it fades, the speed's varint).
pub(crate) fn write_motion(motion: &game_voxel::motion::Motion, out: &mut Vec<u8>) {
    if let Some(drag) = motion.drag {
        out.push(1);
        for value in [drag.speed, drag.fall, drag.rise, drag.jump] {
            varint(usize::from(value), out);
        }
        out.extend_from_slice(&[u8::from(drag.sprint), u8::from(drag.sneaking)]);
    } else {
        out.push(0);
    }
    if let Some(carry) = motion.carry {
        out.extend_from_slice(&[1, carry.toward as u8]);
        varint(usize::from(carry.speed), out);
        out.extend_from_slice(&[u8::from(carry.walking), u8::from(carry.sneaking)]);
    } else {
        out.push(0);
    }
    if let Some(lift) = motion.lift {
        out.extend_from_slice(&[1, lift.toward as u8]);
        varint(usize::from(lift.speed), out);
        varint(usize::from(lift.time_ms), out);
        out.extend_from_slice(&[
            lift.reach,
            u8::from(lift.fades),
            u8::from(lift.floats),
            u8::from(lift.sneaking),
        ]);
    } else {
        out.push(0);
    }
    if let Some(field) = motion.field {
        out.extend_from_slice(&[1, u8::from(field.repels), field.reach]);
        varint(usize::from(field.strength), out);
        out.push(u8::from(field.fades));
        varint(usize::from(field.max_speed), out);
    } else {
        out.push(0);
    }
}

/// Unsigned LEB128, postcard's varint for lengths.
/// A fluid motion's values in their encoded order (the snapshot's tuple order).
pub(crate) const fn fluid_values(motion: &game_voxel::fluid::FluidMotion) -> [u16; 7] {
    [
        motion.half_life_ms,
        motion.sprint_half_life_ms,
        motion.swim,
        motion.sprint,
        motion.rise,
        motion.sink,
        motion.current,
    ]
}

fn varint(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let low = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(low);
            return;
        }
        out.push(low | 0x80);
    }
}

/// A type's connection flags, one byte: bit 0 its sides join full faces (`connected`), bit 1
/// its variants read the cells below and above (`tapered`). A `connected`
/// type's byte is what it was (0 or 1): no layout moved.
pub(crate) fn connection_flags(
    registry: &BlockRegistry,
    number: game_voxel::registry::BlockType,
) -> u8 {
    u8::from(registry.type_connects_full_faces(number))
        | u8::from(registry.type_connects_vertically(number)) << 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::Body;
    use crate::improvements::{Improvement, ImprovementTable};
    use crate::items::ItemType;
    use game_voxel::{
        AIR_NAME, BlockFlags, BlockId,
        registry::{BlockDef, BlockTypeDef, PropertyDef},
    };

    fn core() -> BlockRegistry {
        crate::test_support::shipped_registry()
    }

    #[test]
    fn the_encoding_is_postcards() {
        let registry = core();
        let mut ours = Vec::new();
        encode(&registry, &mut ours);
        let preimage = crate::snapshot::ContentPreimage::of(&registry);
        assert_eq!(ours, postcard::to_stdvec(&preimage).unwrap());
        // An untyped registry: no type, no row.
        let untyped = BlockRegistry::new(vec![BlockDef {
            name: AIR_NAME.to_owned(),
            flags: BlockFlags::default(),
            color: [0; 3],
        }])
        .unwrap();
        let mut ours = Vec::new();
        encode(&untyped, &mut ours);
        let preimage = crate::snapshot::ContentPreimage::of(&untyped);
        assert_eq!(ours, postcard::to_stdvec(&preimage).unwrap());
        // Review of K2: a type with surfaces (ADR 0051), one per state, a value past one
        // varint byte included.
        let surfaced = crate::blocks::load_engine_pack(
            crate::test_support::ENGINE_DIR,
            crate::test_support::ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "floor.ron",
                    r#"(color: (1, 1, 1), properties: { "wet": bool }, components: [surface(slip: 980, bounce: 40, sneak_bounce: 20, bounce_max: 2.5, sprint: false), climbable(up: 5), drag(speed: 300), carries(speed: 3), lift(reach: 2), field(mode: attract, reach: 6, strength: 8), requires_support(side: below), becomes(on_break: "mossholm:slab", on_unsupported: "mossholm:slab", keeps: false)], permutations: [(when: { "wet": true }, components: [surface(speed: 300, jump: 2000)])])"#,
                ),
                ("slab.ron", "(color: (1, 1, 1))"),
                (
                    "tall.ron",
                    "(color: (1, 1, 1), components: [half, multi_cell(cells: [(0, 1, 0)], anchors: [0, 1], replaces: false)])",
                ),
            ],
        )
        .unwrap();
        let floor = surfaced.type_of("mossholm:floor").unwrap();
        assert_eq!(surfaced.type_surface(floor).len(), 2);
        let mut ours = Vec::new();
        encode(&surfaced, &mut ours);
        let preimage = crate::snapshot::ContentPreimage::of(&surfaced);
        assert_eq!(ours, postcard::to_stdvec(&preimage).unwrap());
    }

    type ToolTuple = (String, u8, u16);
    type ConsumedTuple = (u32, Vec<(String, i32)>);
    type ItemTuple = (
        (
            String,
            u16,
            Option<u16>,
            Option<String>,
            (u16, Option<i32>, Vec<String>),
        ),
        Vec<ToolTuple>,
        Option<ConsumedTuple>,
        Option<(u32, String)>,
        bool,
        Option<crate::items::Strikes>,
        (u16, Option<u8>, u8, u16),
        ThrownTuple,
    );
    type ThrownTuple = (Option<(u32, u32)>, Option<(Vec<u16>, u32)>, Option<u16>);

    #[test]
    fn the_items_encoding_is_postcards() {
        let mut shipped = crate::test_support::shipped();
        let mut types: Vec<_> = shipped.items.iter().map(|(_, item)| item.clone()).collect();
        types[0].cooldown = Some(crate::items::Cooldown {
            lasts_ms: 30_000,
            group: "a:horns".to_owned(),
        });
        types[0].strikes = Some(crate::items::Strikes {
            reach: 12_288,
            chain_ms: 600,
            blows: vec![crate::items::StrikeBlow {
                arc: 90,
                every_ms: 500,
                lands_ms: 150,
            }],
        });
        types[0].projectile = Some(1);
        types[1].drawn = Some(crate::items::Drawn {
            least_ms: 200,
            full_ms: 1000,
        });
        types[1].throws = Some(crate::items::Throws {
            takes: vec![game_voxel::ItemTypeId(0)],
            speed: 40_000,
        });
        let flight = |shows: Option<&str>| crate::projectiles::Flight {
            gravity: 300,
            drag: 1,
            size: 409,
            lasts_ms: 60_000,
            bounces: Some(crate::projectiles::Bounces {
                percent: 60,
                times: 3,
            }),
            through: vec!["a:reed".to_owned()],
            shows: shows.map(str::to_owned),
        };
        let flights = vec![
            ("a:dart".to_owned(), flight(None)),
            ("a:spark".to_owned(), flight(Some("a:shard"))),
        ];
        let table = crate::projectiles::FlightTable::new(flights.clone()).unwrap();
        let hand = shipped.items.hand().cloned();
        assert!(hand.is_some());
        let items = ItemRegistry::new(types, &shipped.registry).unwrap();
        let items = items.with_hand(hand.clone()).unwrap();
        shipped.items = items.with_flights(table).unwrap();
        let improvement = |name: &str, excludes: &[u16]| Improvement {
            name: name.to_owned(),
            levels: 5,
            on: vec![game_voxel::ItemTypeId(0), game_voxel::ItemTypeId(300)],
            excludes: excludes.to_vec(),
        };
        let improvements = vec![improvement("a:blunt", &[1]), improvement("a:keen", &[0])];
        let table = ImprovementTable::new(improvements.clone(), 301).unwrap();
        shipped.items.set_improvements(table);
        let mut ours = Vec::new();
        encode_items(&shipped.items, &mut ours);
        assert!(
            shipped
                .items
                .iter()
                .any(|(_, item)| item.consumed.is_some())
        );
        let mirror: Vec<ItemTuple> = shipped
            .items
            .iter()
            .map(
                |(
                    _,
                    ItemType {
                        name,
                        max_stack,
                        durability,
                        places,
                        placing,
                        tools,
                        consumed,
                        cooldown,
                        holds: _,
                        spares_blocks,
                        strikes,
                        lies,
                        drawn,
                        throws,
                        projectile,
                    },
                )| {
                    let tools: Vec<_> = (tools.iter())
                        .map(|tool| (tool.class.clone(), tool.tier, tool.speed))
                        .collect();
                    let consumed = (consumed.as_ref())
                        .map(|consumed| (consumed.takes_ms, consumed.while_under.clone()));
                    let uses = durability.as_ref().map(|durability| durability.max);
                    let placing = (placing.consumes, placing.range, placing.on.clone());
                    let first = (name.clone(), *max_stack, uses, places.clone(), placing);
                    let cooldown = (cooldown.as_ref())
                        .map(|cooldown| (cooldown.lasts_ms, cooldown.group.clone()));
                    let strikes = strikes.clone();
                    let lies = (lies.gravity, lies.floats, lies.bounce, lies.slides);
                    let drawn = drawn.map(|drawn| (drawn.least_ms, drawn.full_ms));
                    let throws = (throws.as_ref()).map(|throws| {
                        let takes = throws.takes.iter().map(|item| item.0).collect();
                        (takes, throws.speed)
                    });
                    (
                        first,
                        tools,
                        consumed,
                        cooldown,
                        *spares_blocks,
                        strikes,
                        lies,
                        (drawn, throws, *projectile),
                    )
                },
            )
            .collect();
        assert_eq!(
            ours,
            postcard::to_stdvec(&(mirror, hand, flights, improvements)).unwrap()
        );
    }

    /// Which one players have included: a `u16` postcard writes as our varint.
    #[test]
    fn the_bodies_encoding_is_postcards() {
        let body = Body {
            height: Some(4096),
            ..Body::default()
        };
        let names = ["a:a", "a:b"].map(|name| (name.to_owned(), body));
        for players in [None, Some(1)] {
            let mut ours = Vec::new();
            encode_bodies(
                &PackBodies::new(names.to_vec(), players).unwrap(),
                &mut ours,
            );
            assert_eq!(
                ours,
                postcard::to_stdvec(&(names.to_vec(), players)).unwrap()
            );
        }
    }

    #[test]
    fn varints_match_postcard() {
        for value in [0_usize, 1, 127, 128, 300, 16_383, 16_384, 65_536, 2_097_152] {
            let mut ours = Vec::new();
            varint(value, &mut ours);
            // A sequence of `value` units (zero bytes each) encodes as its length alone.
            assert_eq!(
                ours,
                postcard::to_stdvec(&vec![(); value]).unwrap(),
                "{value}"
            );
        }
    }

    #[test]
    fn same_registry_same_hash_and_any_change_shows() {
        let registry = core();
        let hash = content_hash(
            &registry,
            &ItemRegistry::default(),
            &PackBodies::default(),
            &ScreenDefs::default(),
            &PackSkies::default(),
            &GaugeTable::default(),
            &RecipeTable::default(),
            &crate::modes::ModeTable::default(),
        );
        assert_eq!(
            content_hash(
                &core(),
                &ItemRegistry::default(),
                &PackBodies::default(),
                &ScreenDefs::default(),
                &PackSkies::default(),
                &GaugeTable::default(),
                &RecipeTable::default(),
                &crate::modes::ModeTable::default(),
            ),
            hash
        );
        assert_eq!(hash.to_string().len(), 64);
        let defs = |registry: &BlockRegistry| -> Vec<BlockDef> {
            registry
                .iter()
                .map(|(_, name, flags, color)| BlockDef {
                    name: name.to_owned(),
                    flags,
                    color,
                })
                .collect()
        };
        // The content's own blocks name some.
        let (types, tags) = (registry.type_defs(), registry.tag_defs().to_vec());
        let changed = |change: &dyn Fn(&mut Vec<BlockDef>, &mut Vec<BlockTypeDef>)| {
            let (mut list, mut types) = (defs(&registry), types.clone());
            change(&mut list, &mut types);
            content_hash(
                &BlockRegistry::with_types_and_tags(list, types, tags.clone()).unwrap(),
                &ItemRegistry::default(),
                &PackBodies::default(),
                &ScreenDefs::default(),
                &PackSkies::default(),
                &GaugeTable::default(),
                &RecipeTable::default(),
                &crate::modes::ModeTable::default(),
            )
        };
        assert_ne!(changed(&|list, _| list[1].color[0] ^= 1), hash);
        assert_ne!(
            changed(&|list, _| list[1].flags = BlockFlags(list[1].flags.0 ^ 1)),
            hash
        );
        assert_ne!(changed(&|list, _| list.swap(1, 2)), hash);
        let lamp = |list: &mut Vec<BlockDef>, types: &mut Vec<BlockTypeDef>, values: [&str; 2]| {
            for value in values {
                list.push(BlockDef {
                    name: format!("mossholm:zzz[lit={value}]"),
                    flags: BlockFlags::default(),
                    color: [0; 3],
                });
            }
            types.push(BlockTypeDef {
                name: "mossholm:zzz".to_owned(),
                properties: vec![PropertyDef {
                    name: "lit".to_owned(),
                    values: values.map(str::to_owned).to_vec(),
                }],
                default: vec![0],
                ..BlockTypeDef::default()
            });
        };
        let with_lamp = changed(&|list, types| lamp(list, types, ["false", "true"]));
        assert_ne!(with_lamp, hash);
        // Version 2: a type's properties count, not only the names of its states.
        assert_ne!(
            changed(&|list, types| {
                lamp(list, types, ["false", "true"]);
                if let Some(def) = types.last_mut() {
                    def.default = vec![1];
                }
            }),
            with_lamp
        );
        // Aliases never count (a world's registry has none).
        assert_eq!(
            changed(&|_, types| types[1].aliases.push("mossholm:old".to_owned())),
            hash
        );
        assert_eq!(changed(&|_, _| {}), hash);
        assert_eq!(registry.name(BlockId::AIR), Some(AIR_NAME));
    }
}
