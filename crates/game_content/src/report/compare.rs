//! What an update of a pack changes, from the reports of its old and new versions ("Que risque une
//! mise à jour ?"): totals, block types added or removed (and whether an
//! alias claims the removed one: the two are then compared as one), properties and values (how stored
//! keys will resolve, as `assign_block_ids` does), how much a block keeps, states, shapes, supports, connections, aliases, per-state flags (a
//! note), and every component as its file writes it (a note). A change a world's stored rows may
//! not survive as they were is marked as a risk.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::making::{lost, now_had, some};
use super::{BodyReport, ContentReport, PropertyReport, SkyReport, TypeReport};

/// One difference between two reports ([`compare_reports`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Change {
    /// A total of the reports (`what`: ids, block types, preimage bytes...).
    Total {
        what: &'static str,
        old: usize,
        new: usize,
    },
    /// The item types are not what they were, whatever their count.
    ItemsChanged,
    BodyAdded {
        body: String,
    },
    /// A note, as every change of a body: a world stores none.
    BodyRemoved {
        body: String,
    },
    /// One value of a body (ADR 0055); `None`: the engine's own.
    BodyChanged {
        body: String,
        value: String,
        old: Option<String>,
        new: Option<String>,
    },
    /// The body players have; `None`: the engine's own.
    PlayersBodyChanged {
        old: Option<String>,
        new: Option<String>,
    },
    SkyAdded {
        sky: String,
    },
    SkyRemoved {
        sky: String,
    },
    /// A value of a sky's rules; `None`: it says nothing of it.
    SkyChanged {
        sky: String,
        value: String,
        old: Option<String>,
        new: Option<String>,
    },
    /// The sky worlds have; `None`: noon for ever.
    WorldSkyChanged {
        old: Option<String>,
        new: Option<String>,
    },
    LongestKey {
        old: String,
        new: String,
    },
    TypeAdded {
        name: String,
    },
    /// `claimed_by`: the new type that lists it as an alias (its rows resolve there), else its
    /// rows become placeholders.
    TypeRemoved {
        name: String,
        claimed_by: Option<String>,
    },
    /// Stored keys lack it: they take its default.
    PropertyAdded {
        block: String,
        property: String,
        default: String,
    },
    /// A property under a new name, which its block declares: stored keys keep its value.
    PropertyRenamed {
        block: String,
        old: String,
        new: String,
    },
    /// Stored keys still name it: it is ignored when they resolve.
    PropertyRemoved {
        block: String,
        property: String,
    },
    ValueAdded {
        block: String,
        property: String,
        value: String,
    },
    /// Stored keys with it resolve to `resolves_to`: through a value alias, else the default
    /// (a warning at start-up).
    ValueRemoved {
        block: String,
        property: String,
        value: String,
        resolves_to: String,
        through_alias: bool,
    },
    DefaultChanged {
        block: String,
        property: String,
        old: String,
        new: String,
    },
    StatesChanged {
        block: String,
        old: usize,
        new: usize,
    },
    /// Old states that come to a state another one comes to as well: what told them apart is lost. A note:
    /// what lost it is said beside.
    StatesMerged {
        block: String,
        /// How many states fewer they are.
        states: usize,
        /// The first state that lost something, and what it is now.
        first: String,
        into: String,
    },
    /// What bodies meet of `states` of its states changed, each compared with the state its stored key
    /// names now; `first` is the first of them.
    CollisionChanged {
        block: String,
        states: usize,
        first: String,
    },
    /// Its blocks keep more or less than they did; `None`: nothing at all. What is over is never lost.
    CapacityChanged {
        block: String,
        of: Capacity,
        old: Option<u32>,
        new: Option<u32>,
    },
    /// Some state's selection, offered support or occlusion changed, compared likewise.
    ShapesChanged {
        block: String,
    },
    SupportChanged {
        block: String,
        old: String,
        new: String,
    },
    ConnectsChanged {
        block: String,
        old: Option<String>,
        new: Option<String>,
    },
    AliasAdded {
        block: String,
        alias: String,
    },
    /// Rows stored under it no longer resolve to this block.
    AliasRemoved {
        block: String,
        alias: String,
    },
    /// Rows that write a property under it lose its value.
    PropertyAliasRemoved {
        block: String,
        alias: String,
    },
    /// Rows with this former value take the default.
    ValueAliasRemoved {
        block: String,
        property: String,
        alias: String,
    },
    /// A former name of a property, or a former value (`property=value`), that comes to another one than it did.
    AliasMoved {
        block: String,
        alias: String,
        old: String,
        new: String,
    },
    /// The blocks it may stand on (`requires_support`'s `on`) changed; empty means any block.
    SupportOnChanged {
        block: String,
        old: Vec<String>,
        new: Vec<String>,
    },
    TagAdded {
        tag: String,
    },
    /// A tag no pack declares any more: a reader naming it fails to load.
    TagRemoved {
        tag: String,
    },
    /// Blocks joined or left a tag (ADR 0040).
    TagMembersChanged {
        tag: String,
        added: Vec<String>,
        removed: Vec<String>,
    },
    /// The flags of `states` of its states (each compared with the one its stored key names
    /// now, but for those that lost a value) changed (`SOLID`, `BREAKABLE`, `PLACEABLE`...): a note, the per-state lines say which.
    FlagsChanged {
        block: String,
        states: usize,
    },
    /// The light of `states` of its states (compared likewise) changed, emitted or taken
    /// from what enters (ADR 0042): a note, light is derived and never stored.
    LightChanged {
        block: String,
        states: usize,
    },
    /// Its sky cap changed (ADR 0042's amendment of 2026-12-20, leaves): a note, light is
    /// derived; the content hash moves with it.
    SkyCapChanged {
        block: String,
        old: Option<u8>,
        new: Option<u8>,
    },
    /// It became branching, stopped being it, or its `solid_from` changed:
    /// a note, since what placed blocks may lose is their collision, which `CollisionChanged`
    /// reports as a risk.
    BranchingChanged {
        block: String,
        old: Option<u8>,
        new: Option<u8>,
    },
    /// It became a fluid, stopped being one, or its motion changed (ADR 0047): a note, since
    /// a stored fluid state keeps its key (`fluid_level`, `fluid_falling`) and only bodies in it move
    /// differently.
    FluidChanged {
        block: String,
        old: Option<[u16; 7]>,
        new: Option<[u16; 7]>,
    },
    /// It started or stopped holding fluid (ADR 0047): a risk when it stops, since a stored
    /// fluid in one of its cells no longer fits there.
    HoldsFluidChanged {
        block: String,
        now: bool,
    },
    /// What it leaves in its place changed (ADR 0033): a note, since only blocks yet to go leave
    /// something else.
    LeavesChanged {
        block: String,
        old: Option<String>,
        new: Option<String>,
    },
    /// What mining it takes changed (ADR 0021): a note, nothing stored depends on it.
    MiningChanged {
        block: String,
        old: Option<String>,
        new: Option<String>,
    },
    /// Where the cells of its blocks lie changed (ADR 0056): a risk, since a block placed before
    /// misses a part where the new one has it, and breaks when its chunk loads.
    CellsChanged {
        block: String,
        old: Vec<[i32; 3]>,
        new: Vec<[i32; 3]>,
    },
    /// How a block of several cells is placed changed (ADR 0056): a note.
    PlacingChanged {
        block: String,
        old: String,
        new: String,
    },
    /// The movement surface, the climbing or the motion of `states` of its states (compared
    /// likewise) changed (ADR 0051): a note, since stored states keep their keys and only bodies on them move
    /// differently.
    SurfaceChanged {
        block: String,
        states: usize,
    },
    /// What its file writes of a component changed, `None` where it is not written: a note, said
    /// of every component whichever side reads it, beside what the changes above say it does to
    /// placed blocks.
    ComponentChanged {
        block: String,
        component: String,
        old: Option<String>,
        new: Option<String>,
    },
    /// Something could be had and no longer can, as far as the packs' files say.
    NoLongerHad {
        /// An item by its name, or what stands in the world (`block pack:name`, `screen pack:name`).
        name: String,
        because: String,
        /// The items that only it led to.
        with: Vec<String>,
        /// A pack has scripts: one may give what no file does.
        scripted: bool,
    },
    /// These items were there and could not be had.
    NowHad {
        items: Vec<String>,
    },
}

/// What a block keeps of what is put in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Capacity {
    /// Its `reservoir` (ADR 0098), in thousandths of a source.
    Fluid,
    /// Its `container` (ADR 0088), in slots.
    Slots,
}

impl Change {
    /// Whether a world's stored rows may not come back as they were: a type removed without
    /// an alias, a value removed without one, an alias removed, geometry changed under
    /// blocks already placed, or less room than what they may hold. Or whether players lose the only way to
    /// something.
    #[must_use]
    pub fn is_risk(&self) -> bool {
        match self {
            Self::TypeRemoved { claimed_by, .. } => claimed_by.is_none(),
            Self::ValueRemoved { through_alias, .. } => !through_alias,
            // A block left a tag, a tag went away, or a support list narrowed: what stood on
            // a block may no longer stand there (ADR 0038 catches it up at the next load).
            Self::SupportOnChanged { old, new, .. } => {
                (old.is_empty() && !new.is_empty()) || old.iter().any(|name| !new.contains(name))
            }
            Self::TagMembersChanged { removed, .. } => !removed.is_empty(),
            Self::TagRemoved { .. } => true,
            Self::HoldsFluidChanged { now, .. } => !now,
            // `None` is below any number: what kept nothing may only keep more.
            Self::CapacityChanged { old, new, .. } => new < old,
            Self::AliasRemoved { .. }
            | Self::PropertyAliasRemoved { .. }
            | Self::ValueAliasRemoved { .. }
            | Self::AliasMoved { .. }
            | Self::CollisionChanged { .. }
            | Self::CellsChanged { .. }
            | Self::ShapesChanged { .. }
            | Self::SupportChanged { .. }
            | Self::PropertyRemoved { .. }
            | Self::NoLongerHad { .. } => true,
            Self::Total { .. }
            | Self::ItemsChanged
            | Self::BodyAdded { .. }
            | Self::BodyRemoved { .. }
            | Self::BodyChanged { .. }
            | Self::PlayersBodyChanged { .. }
            | Self::SkyAdded { .. }
            | Self::SkyRemoved { .. }
            | Self::SkyChanged { .. }
            | Self::WorldSkyChanged { .. }
            | Self::LongestKey { .. }
            | Self::TypeAdded { .. }
            | Self::PropertyAdded { .. }
            | Self::PropertyRenamed { .. }
            | Self::StatesMerged { .. }
            | Self::ValueAdded { .. }
            | Self::DefaultChanged { .. }
            | Self::StatesChanged { .. }
            | Self::ConnectsChanged { .. }
            | Self::AliasAdded { .. }
            | Self::TagAdded { .. }
            | Self::FlagsChanged { .. }
            | Self::LightChanged { .. }
            | Self::SkyCapChanged { .. }
            | Self::BranchingChanged { .. }
            | Self::FluidChanged { .. }
            | Self::LeavesChanged { .. }
            | Self::MiningChanged { .. }
            | Self::PlacingChanged { .. }
            | Self::SurfaceChanged { .. }
            | Self::ComponentChanged { .. }
            | Self::NowHad { .. } => false,
        }
    }
}

/// What a pack says of a body, or that it leaves it to the engine.
fn engines(said: &Option<String>) -> &str {
    said.as_deref().unwrap_or("the engine's")
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Total { what, old, new } => {
                let delta = i128::try_from(*new).unwrap_or(i128::MAX)
                    - i128::try_from(*old).unwrap_or(i128::MAX);
                write!(f, "{what}: {old} -> {new} ({delta:+})")
            }
            Self::ItemsChanged => f.write_str("the item types changed"),
            Self::NoLongerHad {
                name,
                because,
                with,
                scripted,
            } => {
                let name = some(std::slice::from_ref(name), "");
                write!(f, "nobody can have {name} any more: {because}")?;
                if *scripted {
                    f.write_str(" (unless a script gives it)")?;
                }
                if !with.is_empty() {
                    write!(f, "; lost with it: {}", some(with, ", "))?;
                }
                Ok(())
            }
            Self::NowHad { items } => write!(f, "can be had now: {}", some(items, ", ")),
            Self::BodyAdded { body } => write!(f, "body added: {body}"),
            Self::BodyRemoved { body } => write!(f, "body removed: {body}"),
            Self::BodyChanged {
                body,
                value,
                old,
                new,
            } => write!(f, "{body}: {value} {} -> {}", engines(old), engines(new)),
            Self::PlayersBodyChanged { old, new } => {
                write!(f, "players' body: {} -> {}", engines(old), engines(new))
            }
            Self::SkyAdded { sky } => write!(f, "sky added: {sky}"),
            Self::SkyRemoved { sky } => write!(f, "sky removed: {sky}"),
            Self::SkyChanged {
                sky,
                value,
                old,
                new,
            } => {
                let said = |value: &Option<String>| value.clone().unwrap_or("nothing".to_owned());
                write!(f, "{sky}: {value} {} -> {}", said(old), said(new))
            }
            Self::WorldSkyChanged { old, new } => {
                let said = |sky: &Option<String>| sky.clone().unwrap_or("none".to_owned());
                write!(f, "worlds' sky: {} -> {}", said(old), said(new))
            }
            Self::LongestKey { old, new } => write!(
                f,
                "longest key: {} -> {} bytes, {new}",
                old.len(),
                new.len()
            ),
            Self::TypeAdded { name } => write!(f, "block type added: {name}"),
            Self::TypeRemoved {
                name,
                claimed_by: Some(by),
            } => write!(
                f,
                "block type removed: {name}; its rows resolve to {by} through an alias"
            ),
            Self::TypeRemoved {
                name,
                claimed_by: None,
            } => write!(
                f,
                "block type removed: {name}; its rows become placeholders"
            ),
            Self::PropertyAdded {
                block,
                property,
                default,
            } => write!(
                f,
                "{block}: property added: {property}; stored keys take its default {default}"
            ),
            Self::PropertyRenamed { block, old, new } => write!(
                f,
                "{block}: property renamed: {old} -> {new}; stored keys keep its value"
            ),
            Self::PropertyRemoved { block, property } => write!(
                f,
                "{block}: property removed: {property}; stored keys lose its value"
            ),
            Self::ValueAdded {
                block,
                property,
                value,
            } => write!(f, "{block}: value added: {property}={value}"),
            Self::ValueRemoved {
                block,
                property,
                value,
                resolves_to,
                through_alias,
            } => {
                let how = if *through_alias {
                    "through a value alias"
                } else {
                    "the default, without an alias"
                };
                write!(
                    f,
                    "{block}: value removed: {property}={value}; stored keys resolve to \
                     {property}={resolves_to}, {how}"
                )
            }
            Self::DefaultChanged {
                block,
                property,
                old,
                new,
            } => write!(f, "{block}: default of {property}: {old} -> {new}"),
            Self::StatesChanged { block, old, new } => {
                write!(f, "{block}: states: {old} -> {new}")
            }
            Self::StatesMerged {
                block,
                states,
                first,
                into,
            } => write!(
                f,
                "{block}: {states} state(s) fewer among those placed: {first} is {into} now"
            ),
            Self::CollisionChanged {
                block,
                states,
                first,
            } => write!(
                f,
                "{block}: collision changed on {states} state(s), {first} first"
            ),
            Self::CapacityChanged {
                block,
                of,
                old,
                new,
            } => describe_capacity(f, block, *of, [*old, *new]),
            Self::ShapesChanged { block } => write!(
                f,
                "{block}: shapes changed (selection, support or occlusion)"
            ),
            Self::SupportChanged { block, old, new } => {
                write!(f, "{block}: support: {old} -> {new}")
            }
            Self::ConnectsChanged { block, old, new } => write!(
                f,
                "{block}: connects: {} -> {}",
                old.as_deref().unwrap_or("none"),
                new.as_deref().unwrap_or("none")
            ),
            Self::SupportOnChanged { block, old, new } => {
                let list = |names: &[String]| {
                    if names.is_empty() {
                        "any block".to_owned()
                    } else {
                        names.join(", ")
                    }
                };
                write!(f, "{block}: stands on: {} -> {}", list(old), list(new))
            }
            Self::TagAdded { tag } => write!(f, "tag added: {tag}"),
            Self::TagRemoved { tag } => {
                write!(f, "tag removed: {tag}; a reader naming it no longer loads")
            }
            Self::TagMembersChanged {
                tag,
                added,
                removed,
            } => {
                write!(f, "tag {tag}:")?;
                if !added.is_empty() {
                    write!(f, " joined by {}", added.join(", "))?;
                }
                if !removed.is_empty() {
                    write!(f, " left by {}", removed.join(", "))?;
                }
                Ok(())
            }
            Self::AliasAdded { block, alias } => write!(f, "{block}: alias added: {alias}"),
            Self::AliasRemoved { block, alias } => write!(
                f,
                "{block}: alias removed: {alias}; rows stored under it no longer resolve here"
            ),
            Self::PropertyAliasRemoved { block, alias } => write!(
                f,
                "{block}: property alias removed: {alias}; keys that write it lose its value"
            ),
            Self::ValueAliasRemoved {
                block,
                property,
                alias,
            } => write!(
                f,
                "{block}: value alias removed: {property}={alias}; stored keys with it take the default"
            ),
            Self::AliasMoved {
                block,
                alias,
                old,
                new,
            } => write!(
                f,
                "{block}: alias moved: {alias} came to {old}, and comes to {new} now"
            ),
            Self::FlagsChanged { block, states } => {
                write!(f, "{block}: flags changed on {states} state(s)")
            }
            Self::LightChanged { block, states } => {
                write!(f, "{block}: light changed on {states} state(s)")
            }
            Self::SkyCapChanged { block, old, new } => {
                let cap =
                    |cap: &Option<u8>| cap.map_or_else(|| "none".to_owned(), |c| c.to_string());
                write!(f, "{block}: sky cap {} -> {}", cap(old), cap(new))
            }
            Self::BranchingChanged { block, old, new } => {
                let describe = |branching: &Option<u8>| {
                    branching.map_or_else(
                        || "none".to_owned(),
                        |from| format!("collides from radius {from}"),
                    )
                };
                write!(
                    f,
                    "{block}: branching {} -> {}",
                    describe(old),
                    describe(new)
                )
            }
            Self::FluidChanged { block, old, new } => {
                let describe = |fluid: &Option<[u16; 7]>| {
                    fluid
                        .as_ref()
                        .map_or_else(|| "none".to_owned(), super::describe_fluid)
                };
                write!(f, "{block}: fluid {} -> {}", describe(old), describe(new))
            }
            Self::HoldsFluidChanged { block, now } => {
                let what = if *now { "now holds" } else { "no longer holds" };
                write!(f, "{block}: {what} fluid")
            }
            Self::LeavesChanged { block, old, new } => {
                let old = old.as_deref().unwrap_or("nothing");
                let new = new.as_deref().unwrap_or("nothing");
                write!(f, "{block}: leaves {old} -> {new}")
            }
            Self::MiningChanged { block, old, new } => {
                let old = old.as_deref().unwrap_or("at once");
                let new = new.as_deref().unwrap_or("at once");
                write!(f, "{block}: mining {old} -> {new}")
            }
            Self::CellsChanged { block, old, new } => {
                let (old, new) = (super::describe_cells(old), super::describe_cells(new));
                write!(
                    f,
                    "{block}: other cells {old} -> {new}; those placed before break when loaded"
                )
            }
            Self::PlacingChanged { block, old, new } => {
                write!(f, "{block}: placed by {old} -> {new}")
            }
            Self::SurfaceChanged { block, states } => {
                write!(
                    f,
                    "{block}: surface, climbing or motion changed on {states} state(s)"
                )
            }
            Self::ComponentChanged {
                block,
                component,
                old: Some(old),
                new: Some(new),
            } => {
                let (old, new) = what_differs(old, new);
                write!(f, "{block}: component {component}: {old} -> {new}")
            }
            Self::ComponentChanged {
                block,
                component,
                old,
                ..
            } => {
                let what = if old.is_some() { "removed" } else { "added" };
                write!(f, "{block}: component {component} {what}")
            }
        }
    }
}

/// A change of what a block keeps, and what becomes of what is over.
fn describe_capacity(
    f: &mut fmt::Formatter<'_>,
    block: &str,
    of: Capacity,
    [old, new]: [Option<u32>; 2],
) -> fmt::Result {
    let (what, unit) = match of {
        Capacity::Fluid => ("reservoir", "thousandths of a source"),
        Capacity::Slots => ("container", "slots"),
    };
    let said = |amount: Option<u32>| amount.map_or("none".to_owned(), |amount| amount.to_string());
    write!(f, "{block}: {what}: {} -> {} {unit}", said(old), said(new))?;
    let over = old.unwrap_or(0).saturating_sub(new.unwrap_or(0));
    match (of, new) {
        _ if over == 0 => Ok(()),
        (Capacity::Fluid, Some(_)) => write!(
            f,
            "; a full one keeps {over} too many, and takes no more before it has room"
        ),
        (Capacity::Slots, Some(_)) => write!(
            f,
            "; what lies in the last {over} is kept and not shown, until the block is broken"
        ),
        (_, None) => f.write_str("; what those placed hold stays stored, out of reach"),
    }
}

/// Longest text of a component [`what_differs`] shows whole, and what it keeps of the text both
/// sides share on each side of a difference, in characters.
const SHOWN_WHOLE: usize = 80;
const SHOWN_AROUND: usize = 24;

/// Two texts of a component as a change shows them: whole when short, else what differs and a few
/// characters around it, `...` for what is left out.
fn what_differs(old: &str, new: &str) -> (String, String) {
    let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let shorter = old.len().min(new.len());
    let end = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(shorter - start)
        .take_while(|(a, b)| a == b)
        .count();
    let cut = |text: &[char]| -> String {
        if old.len().max(new.len()) <= SHOWN_WHOLE {
            return text.iter().collect();
        }
        let from = start.saturating_sub(SHOWN_AROUND);
        let to = (text.len() - end + SHOWN_AROUND).min(text.len());
        let mut shown = String::new();
        if from > 0 {
            shown.push_str("...");
        }
        shown.extend(text.iter().skip(from).take(to - from));
        if to < text.len() {
            shown.push_str("...");
        }
        shown
    };
    (cut(&old), cut(&new))
}

/// What each name says, value by value.
type Said = BTreeMap<String, BTreeMap<String, String>>;

/// What changed from `old` to `new`, by name, value by value: `whole` tells of a name added
/// (`true`) or gone, `value` of a value of one that stays.
fn compare_said(
    (old, new): (&Said, &Said),
    whole: impl Fn(String, bool) -> Change,
    value: impl Fn(String, String, Option<String>, Option<String>) -> Change,
    changes: &mut Vec<Change>,
) {
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for name in names {
        let (Some(before), Some(after)) = (old.get(name), new.get(name)) else {
            changes.push(whole(name.clone(), new.contains_key(name)));
            continue;
        };
        let values: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        for said in values {
            let (old, new) = (before.get(said).cloned(), after.get(said).cloned());
            if old != new {
                changes.push(value(name.clone(), said.clone(), old, new));
            }
        }
    }
}

/// What changed in the bodies: whose the players have, then each by name, value by value.
fn compare_bodies(old: &[BodyReport], new: &[BodyReport], changes: &mut Vec<Change>) {
    let players = |bodies: &[BodyReport]| {
        let own = bodies.iter().find(|body| body.players);
        own.map(|body| body.name.clone())
    };
    let (before, after) = (players(old), players(new));
    if before != after {
        changes.push(Change::PlayersBodyChanged {
            old: before,
            new: after,
        });
    }
    let said = |bodies: &[BodyReport]| -> Said {
        (bodies.iter())
            .map(|body| (body.name.clone(), body.values.iter().cloned().collect()))
            .collect()
    };
    compare_said(
        (&said(old), &said(new)),
        |body, added| match added {
            true => Change::BodyAdded { body },
            false => Change::BodyRemoved { body },
        },
        |body, value, old, new| Change::BodyChanged {
            body,
            value,
            old,
            new,
        },
        changes,
    );
}

/// What changed in the skies, likewise: the one worlds have first.
fn compare_skies(old: &[SkyReport], new: &[SkyReport], changes: &mut Vec<Change>) {
    let world = |skies: &[SkyReport]| {
        let own = skies.iter().find(|sky| sky.world);
        own.map(|sky| sky.name.clone())
    };
    let (before, after) = (world(old), world(new));
    if before != after {
        changes.push(Change::WorldSkyChanged {
            old: before,
            new: after,
        });
    }
    let said = |skies: &[SkyReport]| -> Said {
        (skies.iter())
            .map(|sky| (sky.name.clone(), sky.values.iter().cloned().collect()))
            .collect()
    };
    compare_said(
        (&said(old), &said(new)),
        |sky, added| match added {
            true => Change::SkyAdded { sky },
            false => Change::SkyRemoved { sky },
        },
        |sky, value, old, new| Change::SkyChanged {
            sky,
            value,
            old,
            new,
        },
        changes,
    );
}

/// What changed from `old` to `new`: totals first, then each block type by name, each in a
/// fixed order of checks.
#[must_use]
pub fn compare_reports<'a>(old: &'a ContentReport, new: &'a ContentReport) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut total = |what: &'static str, old: usize, new: usize| {
        if old != new {
            changes.push(Change::Total { what, old, new });
        }
    };
    total("ids", old.ids, new.ids);
    total("block types", old.types, new.types);
    total("item types", old.items, new.items);
    total("preimage bytes", old.preimage_bytes, new.preimage_bytes);
    total("shape sets", old.shape_sets, new.shape_sets);
    if let (Some(old), Some(new)) = (old.texture_layers, new.texture_layers) {
        total("texture layers", old, new);
    }
    if old.item_table_digest != new.item_table_digest {
        changes.push(Change::ItemsChanged);
    }
    changes.extend(lost(&old.making, &new.making).into_iter().map(|lost| {
        let super::making::Lost {
            name,
            because,
            with,
        } = lost;
        Change::NoLongerHad {
            name,
            because,
            with,
            scripted: new.making.scripted,
        }
    }));
    let items = now_had(&old.making, &new.making);
    if !items.is_empty() {
        changes.push(Change::NowHad { items });
    }
    compare_bodies(&old.bodies, &new.bodies, &mut changes);
    compare_skies(&old.skies, &new.skies, &mut changes);
    if old.longest_key != new.longest_key {
        changes.push(Change::LongestKey {
            old: old.longest_key.clone(),
            new: new.longest_key.clone(),
        });
    }
    // Indexes by name: a pack may have thousands of types.
    let by_name = |report: &'a ContentReport| -> BTreeMap<&'a str, &'a TypeReport> {
        report
            .blocks
            .iter()
            .map(|block| (block.name.as_str(), block))
            .collect()
    };
    let (before, after) = (by_name(old), by_name(new));
    let claimed: BTreeMap<&str, &str> = new
        .blocks
        .iter()
        .flat_map(|block| {
            block
                .aliases
                .iter()
                .map(|alias| (alias.as_str(), block.name.as_str()))
        })
        .collect();
    let names: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
    for name in names {
        match (before.get(name), after.get(name)) {
            (None, Some(_)) => changes.push(Change::TypeAdded {
                name: name.to_owned(),
            }),
            (Some(old_type), None) => {
                let claimed_by = claimed.get(name);
                changes.push(Change::TypeRemoved {
                    name: name.to_owned(),
                    claimed_by: claimed_by.map(|&by| by.to_owned()),
                });
                // Its placed blocks are of the type that claims it: compared as one that stayed.
                if let Some(new_type) = claimed_by.and_then(|by| after.get(by)) {
                    compare_type(old_type, new_type, &mut changes);
                }
            }
            (Some(old_type), Some(new_type)) => compare_type(old_type, new_type, &mut changes),
            (None, None) => {}
        }
    }
    let tags = |report: &'a ContentReport| -> BTreeMap<&'a str, &'a [String]> {
        report
            .tags
            .iter()
            .map(|tag| (tag.id.as_str(), tag.members.as_slice()))
            .collect()
    };
    let (before, after) = (tags(old), tags(new));
    let ids: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
    for id in ids {
        let tag = id.to_owned();
        match (before.get(id), after.get(id)) {
            (None, Some(_)) => changes.push(Change::TagAdded { tag }),
            (Some(_), None) => changes.push(Change::TagRemoved { tag }),
            (Some(old), Some(new)) if old != new => {
                let missing = |from: &[String], to: &[String]| -> Vec<String> {
                    from.iter()
                        .filter(|name| !to.contains(name))
                        .cloned()
                        .collect()
                };
                changes.push(Change::TagMembersChanged {
                    tag,
                    added: missing(new, old),
                    removed: missing(old, new),
                });
            }
            _ => {}
        }
    }
    changes
}

/// The property of `old` that the stored values of `name`, a property of `new`, come from: its own, or the
/// first that `new` says had another name.
fn source_of<'a>(old: &'a TypeReport, new: &TypeReport, name: &str) -> Option<&'a PropertyReport> {
    let named = |name: &str| old.properties.iter().find(|property| property.name == name);
    named(name).or_else(|| {
        (new.property_aliases.iter())
            .filter(|alias| alias.to == name)
            .find_map(|alias| named(&alias.from))
    })
}

/// What becomes of the stored values of each property of `old`.
fn compare_properties(
    old: &TypeReport,
    new: &TypeReport,
    block: &dyn Fn() -> String,
    changes: &mut Vec<Change>,
) {
    let mut kept: BTreeSet<&str> = BTreeSet::new();
    for after in &new.properties {
        let Some(before) = source_of(old, new, &after.name) else {
            changes.push(Change::PropertyAdded {
                block: block(),
                property: after.name.clone(),
                default: after.default.clone(),
            });
            continue;
        };
        kept.insert(&before.name);
        if before.name != after.name {
            changes.push(Change::PropertyRenamed {
                block: block(),
                old: before.name.clone(),
                new: after.name.clone(),
            });
        }
        for value in &before.values {
            if after.values.contains(value) {
                continue;
            }
            let alias = new
                .value_aliases
                .iter()
                .find(|alias| alias.property == after.name && alias.from == *value);
            changes.push(Change::ValueRemoved {
                block: block(),
                property: after.name.clone(),
                value: value.clone(),
                resolves_to: alias.map_or_else(|| after.default.clone(), |a| a.to.clone()),
                through_alias: alias.is_some(),
            });
        }
        for value in &after.values {
            if !before.values.contains(value) {
                changes.push(Change::ValueAdded {
                    block: block(),
                    property: after.name.clone(),
                    value: value.clone(),
                });
            }
        }
        if before.default != after.default {
            changes.push(Change::DefaultChanged {
                block: block(),
                property: after.name.clone(),
                old: before.default.clone(),
                new: after.default.clone(),
            });
        }
        // Values an older pack still had, which worlds may hold.
        let now = |value: &str| {
            let mut aliases = new.value_aliases.iter();
            aliases.find(|alias| alias.property == after.name && alias.from == value)
        };
        for former in &old.value_aliases {
            if former.property != before.name || after.values.contains(&former.from) {
                continue;
            }
            let Some(alias) = now(&former.from) else {
                changes.push(Change::ValueAliasRemoved {
                    block: block(),
                    property: after.name.clone(),
                    alias: former.from.clone(),
                });
                continue;
            };
            // Where the blocks that took the old target are today.
            let expected = if after.values.contains(&former.to) {
                &former.to
            } else {
                now(&former.to).map_or(&after.default, |alias| &alias.to)
            };
            if alias.to != *expected {
                changes.push(Change::AliasMoved {
                    block: block(),
                    alias: format!("{}={}", after.name, former.from),
                    old: expected.clone(),
                    new: alias.to.clone(),
                });
            }
        }
    }
    for gone in &old.properties {
        if !kept.contains(gone.name.as_str()) {
            changes.push(Change::PropertyRemoved {
                block: block(),
                property: gone.name.clone(),
            });
        }
    }
    let has = |name: &str| new.properties.iter().any(|property| property.name == name);
    let now = |name: &str| new.property_aliases.iter().find(|alias| alias.from == name);
    for former in &old.property_aliases {
        if has(&former.from) {
            continue;
        }
        let Some(alias) = now(&former.from) else {
            changes.push(Change::PropertyAliasRemoved {
                block: block(),
                alias: former.from.clone(),
            });
            continue;
        };
        // What the property it named is called today.
        let expected = if has(&former.to) {
            &former.to
        } else {
            now(&former.to).map_or(&former.to, |alias| &alias.to)
        };
        if alias.to != *expected {
            changes.push(Change::AliasMoved {
                block: block(),
                alias: former.from.clone(),
                old: expected.clone(),
                new: alias.to.clone(),
            });
        }
    }
}

/// The changes of one block type present in both reports, under another name in the new one when that one
/// claims it.
fn compare_type(old: &TypeReport, new: &TypeReport, changes: &mut Vec<Change>) {
    let renamed = old.name != new.name;
    let called = if renamed {
        format!("{} (was {})", new.name, old.name)
    } else {
        new.name.clone()
    };
    let block = || called.clone();
    compare_properties(old, new, &block, changes);
    for (of, old, new) in [
        (Capacity::Fluid, old.reservoir, new.reservoir),
        (Capacity::Slots, old.slots, new.slots),
    ] {
        if old != new {
            changes.push(Change::CapacityChanged {
                block: block(),
                of,
                old,
                new,
            });
        }
    }
    if old.states != new.states {
        changes.push(Change::StatesChanged {
            block: block(),
            old: old.states,
            new: new.states,
        });
    }
    super::stored::compare_states(old, new, &called, changes);
    if old.support != new.support {
        changes.push(Change::SupportChanged {
            block: block(),
            old: old.support.clone(),
            new: new.support.clone(),
        });
    }
    if old.support_on != new.support_on {
        changes.push(Change::SupportOnChanged {
            block: block(),
            old: old.support_on.clone(),
            new: new.support_on.clone(),
        });
    }
    if old.connects != new.connects {
        changes.push(Change::ConnectsChanged {
            block: block(),
            old: old.connects.clone(),
            new: new.connects.clone(),
        });
    }
    for alias in &new.aliases {
        // One renamed: the new name's own aliases are said of the type that had it, if any.
        if !renamed && !old.aliases.contains(alias) {
            changes.push(Change::AliasAdded {
                block: block(),
                alias: alias.clone(),
            });
        }
    }
    for alias in &old.aliases {
        if !new.aliases.contains(alias) {
            changes.push(Change::AliasRemoved {
                block: block(),
                alias: alias.clone(),
            });
        }
    }
    if old.sky_cap != new.sky_cap {
        changes.push(Change::SkyCapChanged {
            block: block(),
            old: old.sky_cap,
            new: new.sky_cap,
        });
    }
    if old.branching != new.branching {
        changes.push(Change::BranchingChanged {
            block: block(),
            old: old.branching,
            new: new.branching,
        });
    }
    if old.fluid != new.fluid {
        changes.push(Change::FluidChanged {
            block: block(),
            old: old.fluid,
            new: new.fluid,
        });
    }
    if old.holds_fluid != new.holds_fluid {
        changes.push(Change::HoldsFluidChanged {
            block: block(),
            now: new.holds_fluid,
        });
    }
    if old.leaves != new.leaves {
        changes.push(Change::LeavesChanged {
            block: block(),
            old: old.leaves.clone(),
            new: new.leaves.clone(),
        });
    }
    if old.mining != new.mining {
        changes.push(Change::MiningChanged {
            block: block(),
            old: old.mining.clone(),
            new: new.mining.clone(),
        });
    }
    if old.cells != new.cells {
        changes.push(Change::CellsChanged {
            block: block(),
            old: old.cells.clone(),
            new: new.cells.clone(),
        });
    } else if old.placed_by != new.placed_by {
        changes.push(Change::PlacingChanged {
            block: block(),
            old: old.placed_by.clone(),
            new: new.placed_by.clone(),
        });
    }
    compare_components(old, new, &called, changes);
}

/// The components of a block type written in either report and not the same in both.
fn compare_components(old: &TypeReport, new: &TypeReport, block: &str, changes: &mut Vec<Change>) {
    let names: BTreeSet<&String> = old.components.keys().chain(new.components.keys()).collect();
    for name in names {
        let (before, after) = (old.components.get(name), new.components.get(name));
        if before != after {
            changes.push(Change::ComponentChanged {
                block: block.to_owned(),
                component: name.clone(),
                old: before.cloned(),
                new: after.cloned(),
            });
        }
    }
}

/// The changes as text, one per line, each marked `risk` or `note` ([`Change::is_risk`]).
#[must_use]
pub fn render_changes(changes: &[Change]) -> String {
    if changes.is_empty() {
        return "no change since the old report\n".to_owned();
    }
    let risks = changes.iter().filter(|c| c.is_risk()).count();
    let mut out = format!(
        "{} change(s) since the old report, {risks} risk(s)\n",
        changes.len()
    );
    for change in changes {
        let mark = if change.is_risk() { "risk" } else { "note" };
        out.push_str(&format!("{mark}  {change}\n"));
    }
    out
}
