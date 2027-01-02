//! What the server follows of a set of packs: the rules of the blocks and items it alone reads, and what it alone
//! reads of the bodies and the skies, gathered once the packs are judged and the blocks have their registry. A component
//! read here and its field go together.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::BlockRegistry;

use super::super::components::{
    Covers, Leads, Matches, Movers, Networks, Pushes, Reservoirs, Responds, ScriptedBlock, Senses,
    Signals, Spreads, StateTouch, Timed, WorkedRule, WorkingBlock, leads, matches_of, moving,
    networks_of, reservoirs_of, senses_of, touches, type_collapse, type_container, type_falls,
    type_flooding, type_fluid_rule, type_keeps_data, type_revert, type_script, type_worked,
};
use super::super::tags::BlockTag;
use super::super::{BlockEntry, CollapseRule, FallRule, Flooding, FluidRule, RevertRule};
use super::shown::Shown;
use crate::bodies::BodyNoises;
use crate::items::ItemRules;
use crate::screens::ScreenDef;
use crate::skies::Daylight;

/// What the blocks of a set of packs do on their own, by type name: server-side data, never in the
/// registry, its snapshot or its hash (clients see the cells change). One value from here to the
/// server's systems: a block mechanism more is a field more, which whoever takes it apart must name.
#[derive(Clone, Debug, Default)]
pub struct ServerRules {
    /// Each block type's `collapse` component (ADR 0045).
    pub collapse: BTreeMap<String, CollapseRule>,
    /// Each fluid type's spread and contact (ADR 0047); its motion is in the registry, shared.
    pub fluids: BTreeMap<String, FluidRule>,
    /// Each `floodable` type and the fluids that wash it away (ADR 0047).
    pub floodable: BTreeMap<String, Flooding>,
    /// Each type whose press goes back by itself (ADR 0041, `interact`'s `revert`).
    pub reverts: BTreeMap<String, RevertRule>,
    /// Each type's `falls` component (ADR 0045).
    pub falls: BTreeMap<String, FallRule>,
    /// The blocks that push, and how blocks take it (ADR 0057).
    pub pushes: Pushes,
    /// What blocks answer to what happens to them (ADR 0058).
    pub responds: Responds,
    /// The blocks that change as time passes (ADR 0053).
    pub timed: Timed,
    /// The blocks that take the cells around them (ADR 0060).
    pub spreads: Spreads,
    /// The blocks that give, carry and read a signal (ADR 0075).
    pub signals: Signals,
    /// The blocks that count what is around them, their items named once the server has read the packs'
    /// tags of them ([`crate::blocks::load_sensed`]).
    pub senses: Senses,
    /// The cores of the structures players build, and the structures, once the server has read them
    /// ([`crate::pack_rules::load_structures`], ADR 0094).
    pub matches: Matches,
    pub structures: crate::structures::PackStructures,
    /// The kinds of network each type offers, and on which faces in each state.
    pub networks: Networks,
    /// What each state of a type that harms or cushions does to bodies, by state index (ADR 0086).
    pub touch: BTreeMap<String, Vec<StateTouch>>,
    /// Where each state of a type that leads to another realm does, by state index (ADR 0109).
    pub leads: BTreeMap<String, Vec<Option<Leads>>>,
    /// The kinds of harm, once the server has read them ([`crate::pack_rules::load_harms`]).
    pub harms: crate::harms::PackHarms,
    /// The statuses, once the server has read them ([`crate::pack_rules::load_statuses`]).
    pub statuses: crate::statuses::PackStatuses,
    /// How dangerous a world may be (ADR 0108), once the server has read them ([`crate::dangers::load_dangers`]).
    pub dangers: crate::dangers::PackDangers,
    /// What the improvements of stacks change (ADR 0107), once the server has read them
    /// ([`crate::improvements::read_improvements`]).
    pub improvements: crate::improvements::PackImprovements,
    /// What flies does where it ends (ADR 0106).
    pub projectiles: crate::projectiles::PackProjectiles,
    /// What the items throw and fly as (ADR 0106).
    pub thrown: crate::items::ThrownItems,
    /// What the items that are consumed do to who consumes them (ADR 0086).
    pub consumed: crate::items::ConsumedItems,
    /// What the items do for whoever has them in hand (ADR 0086).
    pub held: crate::items::HeldItems,
    /// What goes into the items that hold stacks, their items named once the server has read the packs' tags
    /// of them ([`crate::pack_rules::load_holders`]).
    pub holders: crate::items::HolderItems,
    /// What the items do to who is struck with them (ADR 0101).
    pub striking: crate::items::StrikingItems,
    /// What becomes of the items that lie in the world (ADR 0091).
    pub lying: crate::items::LyingItems,
    /// What the file of each item says at all: for whoever checks that it does it.
    pub item_sections: crate::items::ItemSections,
    /// Each type's `script` component: what a mod's script reads of the block (ADR 0050).
    pub scripted: BTreeMap<String, ScriptedBlock>,
    /// Each type's `container` component: the screen, `pack:name`, that shows what a cell of it
    /// holds (ADR 0088).
    pub containers: BTreeMap<String, String>,
    /// Each type's `opens` component: the screen, `pack:name`, that its use opens.
    pub opens: BTreeMap<String, String>,
    /// The types that declare `keeps_data`, by name.
    pub keeps_data: BTreeSet<String>,
    /// The types that work by themselves (ADR 0092), by name.
    pub works: BTreeMap<String, WorkingBlock>,
    /// The rules of the types that what a player holds changes, by name, as their files write them: the
    /// recipes' table has them resolved ([`crate::recipes::RecipeTable::worked`]).
    pub worked: BTreeMap<String, Vec<WorkedRule>>,
    /// What moves without a player: the sides of containers, and the blocks that gather and throw (ADR 0095),
    /// their items named once the server has read the packs' tags of them ([`crate::blocks::load_moved`]).
    pub movers: Movers,
    /// The blocks that keep a fluid, and those that move it (ADR 0098), the fluids they accept named once
    /// every pack is read ([`crate::blocks::load_reservoirs`]).
    pub reservoirs: Reservoirs,
    /// The items that burn in them.
    pub fuels: crate::items::FuelItems,
    /// The items that hold a fluid, as their files write them: the recipes' table has them resolved
    /// ([`crate::recipes::WorkedTable::pours`]).
    pub pouring: crate::items::PouringItems,
    /// The slots of the blocks' containers that say what they take, by screen: `slot_rules` looks
    /// for the items.
    pub accepts: BTreeMap<String, Vec<(std::ops::Range<u16>, crate::screens::Accepts)>>,
    /// What those slots take, once the server has read the recipes and the tags of items.
    pub slots: crate::screens::SlotRules,
    /// How far creatures hear what the bodies do, by the name of the body.
    pub noises: BodyNoises,
    /// The light that falls from the sky of the worlds, for the creatures.
    pub daylight: Daylight,
}

impl ServerRules {
    /// The rules of `blocks`, every one of the packs, which passed their checks: nothing is refused here. What other
    /// files of the packs say (structures, harms, statuses, what slots take) is read by the server after, and empty
    /// until then.
    pub(super) fn of(
        blocks: &[&BlockEntry],
        (registry, tags, covers): (&BlockRegistry, &BTreeMap<String, BlockTag>, &Covers),
        (screens, shown, accepts): (
            &BTreeMap<String, ScreenDef>,
            Shown,
            BTreeMap<String, Vec<(std::ops::Range<u16>, crate::screens::Accepts)>>,
        ),
        items: ItemRules,
        (noises, daylight): (BodyNoises, Daylight),
    ) -> Self {
        let all = || blocks.iter().copied();
        let ItemRules {
            consumed,
            lying,
            fuels,
            pouring,
            held,
            holders,
            striking,
            thrown,
            sections: item_sections,
        } = items;
        let Shown {
            containers,
            works,
            opens,
        } = shown;
        let on_screens = all().filter_map(|block| {
            let screen = type_container(block)?;
            Some((block, screens.get(screen)?))
        });
        Self {
            collapse: by_name(all(), type_collapse),
            fluids: by_name(all(), type_fluid_rule),
            floodable: by_name(all(), type_flooding),
            reverts: by_name(all(), type_revert),
            falls: by_name(all(), type_falls),
            pushes: Pushes::of(all(), registry, tags),
            responds: Responds::of(all(), registry, tags),
            timed: Timed::of(all(), registry, tags),
            spreads: Spreads::of(all(), registry, tags, covers),
            signals: Signals::of(all(), registry),
            senses: senses_of(all(), registry),
            matches: matches_of(all()),
            structures: crate::structures::PackStructures::default(),
            networks: networks_of(all(), registry),
            touch: touches(all(), registry),
            leads: leads(all(), registry),
            harms: crate::harms::PackHarms::default(),
            statuses: crate::statuses::PackStatuses::default(),
            dangers: crate::dangers::PackDangers::default(),
            improvements: crate::improvements::PackImprovements::default(),
            consumed,
            held,
            holders,
            striking,
            thrown,
            projectiles: crate::projectiles::PackProjectiles::default(),
            lying,
            item_sections,
            scripted: by_name(all(), type_script),
            containers,
            opens,
            keeps_data: all()
                .filter(|block| type_keeps_data(block))
                .map(|block| block.name.clone())
                .collect(),
            works,
            worked: by_name(all(), type_worked),
            movers: moving(on_screens, registry),
            reservoirs: reservoirs_of(all(), registry),
            fuels,
            pouring,
            accepts,
            slots: crate::screens::SlotRules::default(),
            noises,
            daylight,
        }
    }
}

/// What `read` finds in each of `blocks`, by the name of its type.
fn by_name<'a, T>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    read: impl Fn(&'a BlockEntry) -> Option<T>,
) -> BTreeMap<String, T> {
    blocks
        .filter_map(|block| Some((block.name.clone(), read(block)?)))
        .collect()
}
