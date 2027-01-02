//! What the content's blocks do on their own, resolved on the world's ids: one value, from the packs
//! ([`ServerRules`]) to what follows it, the chunks that arrive (`world::SavedBlocks`) and the
//! frames' changes ([`BlockUpdates::follow`](super::BlockUpdates)).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::Resource;
use game_content::blocks::{ScriptedBlock, ServerRules, WorkingBlock};
use game_content::bodies::BodyNoises;
use game_content::improvements::PackImprovements;
use game_content::items::{
    ConsumedItems, FuelItems, HeldItems, HolderItems, LyingItems, StrikingItems, ThrownItems,
};
use game_content::projectiles::PackProjectiles;
use game_content::screens::SlotRules;
use game_content::skies::Daylight;
use game_content::statuses::PackStatuses;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockRegistry};

use super::networks::NetworkRules;
use super::{
    CollapseRules, FallRules, FlowRules, LeadRules, MatchRules, MoverRules, PushRules,
    ReservoirRules, ResponseRules, RevertRules, SenseRules, SignalRules, SpreadRules, TimedRules,
    TimedWorld, TouchRules,
};

/// Each block type's `script` component, by type name: what the scripts read of blocks.
#[derive(Resource, Clone, Default, Debug)]
pub struct BlockScripts(pub(crate) Arc<BTreeMap<String, ScriptedBlock>>);

/// The screen of each block type that holds stacks (`container`, ADR 0088), by type name: no
/// mechanism either.
#[derive(Resource, Clone, Default, Debug)]
pub struct BlockContainers(pub(crate) Arc<BTreeMap<String, String>>);

/// The screen that the use of each block type opens without showing anything of it (`opens`, ADR 0092), by
/// type name: no mechanism either.
#[derive(Resource, Clone, Default, Debug)]
pub struct BlockScreens(pub(crate) Arc<BTreeMap<String, String>>);

/// The blocks that make recipes by themselves (`works`, ADR 0092), by type name, what burns in them, and
/// what the slots of the blocks' containers take: no mechanism either.
#[derive(Resource, Clone, Default, PartialEq, Eq, Debug)]
pub struct BlockWorks(pub(crate) Arc<PackWorks>);

#[derive(Default, PartialEq, Eq, Debug)]
pub(crate) struct PackWorks {
    pub(crate) blocks: BTreeMap<String, WorkingBlock>,
    pub(crate) fuels: FuelItems,
    pub(crate) slots: SlotRules,
}

/// The names of the block types that declare `keeps_data`, the list the rules hand on.
#[derive(Resource, Clone, Default, Debug)]
pub struct BlocksKeeping(pub(crate) Arc<BTreeSet<String>>);

impl BlocksKeeping {
    /// The type of `block`, when it keeps data.
    pub(crate) fn kind_of(
        &self,
        registry: &BlockRegistry,
        block: BlockId,
    ) -> Result<BlockType, &'static str> {
        let kind = registry
            .block_type(block)
            .ok_or("the block keeps no data")?;
        let keeps = (registry.type_name(kind)).is_some_and(|name| self.0.contains(name));
        keeps.then_some(kind).ok_or("the block keeps no data")
    }
}

/// Every block mechanism's rules on a world's ids; none of them does anything by default. Whoever
/// hands them on takes the struct apart without `..`, so that a mechanism more does not compile until
/// each of them says what it does of it.
#[derive(Clone, Debug, Default)]
pub struct ContentRules {
    /// What the mods' scripts read of blocks: no mechanism, kept here to come with the rest.
    pub scripted: BlockScripts,
    /// The blocks that hold stacks, for the inventory to take.
    pub containers: BlockContainers,
    /// The blocks that open a screen of theirs, for the inventory to take too.
    pub opens: BlockScreens,
    /// The block types that keep data of mods.
    pub keeping: BlocksKeeping,
    /// Structures that fall when they lose the ground (ADR 0045); its counters are the world's
    /// resource's, never read here.
    pub collapse: CollapseRules,
    /// How fluids flow (ADR 0047).
    pub flow: Arc<FlowRules>,
    /// The states owed a change back, those of presses (ADR 0041) and those that wait for a rule of
    /// [`Self::responds`] (ADR 0058).
    pub reverts: Arc<RevertRules>,
    /// The blocks that come down when nothing is under them (ADR 0045).
    pub falls: Arc<FallRules>,
    /// The blocks that push (ADR 0057).
    pub pushes: Arc<PushRules>,
    /// What blocks answer to what happens to them (ADR 0058).
    pub responds: Arc<ResponseRules>,
    /// The blocks that change as time passes (ADR 0053).
    pub timed: Arc<TimedRules>,
    /// The blocks that take the cells around them (ADR 0060).
    pub spreads: Arc<SpreadRules>,
    /// The blocks that give, carry and read a signal (ADR 0075).
    pub signals: Arc<SignalRules>,
    /// The blocks that count what is around them.
    pub senses: Arc<SenseRules>,
    /// The cores of the structures players build (ADR 0094).
    pub matches: Arc<MatchRules>,
    /// The blocks that are in networks, and by which faces.
    pub networks: Arc<NetworkRules>,
    /// The blocks that move stacks by themselves, and the sides of containers (ADR 0095).
    pub movers: Arc<MoverRules>,
    /// The blocks that keep a fluid, and those that move it (ADR 0098).
    pub reservoirs: Arc<ReservoirRules>,
    /// What blocks do to bodies, and the kinds of harm (ADR 0086): no mechanism, kept here to come
    /// with the rest.
    pub touch: Arc<TouchRules>,
    /// The blocks that lead to other realms (ADR 0109): likewise.
    pub leads: LeadRules,
    /// The statuses of players (ADR 0086), by name: likewise.
    pub statuses: Arc<PackStatuses>,
    /// What the items that are consumed do (ADR 0086), by name: likewise.
    pub consumed: Arc<ConsumedItems>,
    /// What the items do for whoever has them in hand (ADR 0086), by name: likewise.
    pub held: Arc<HeldItems>,
    /// What goes into the items that hold stacks, by name: likewise.
    pub holders: Arc<HolderItems>,
    /// What the items that strike do (ADR 0101), by name: likewise.
    pub striking: Arc<StrikingItems>,
    /// What the improvements of stacks change (ADR 0107), by name: likewise.
    pub improvements: Arc<PackImprovements>,
    /// What flies does, and what the items throw (ADR 0106), by name: likewise.
    pub projectiles: Arc<PackProjectiles>,
    pub thrown: Arc<ThrownItems>,
    /// What becomes of the items that lie in the world (ADR 0091), by name: likewise.
    pub lying: Arc<LyingItems>,
    /// The blocks that work alone, and what slots take: likewise.
    pub works: BlockWorks,
    /// How far creatures hear what the bodies do, by the name of the body: likewise.
    pub noises: Arc<BodyNoises>,
    /// The light that falls from the open sky, as creatures go by it: likewise.
    pub daylight: Daylight,
}

impl ContentRules {
    /// The rules of `content` on `registry`'s ids, in the world `world` says.
    #[must_use]
    pub fn new(content: &ServerRules, registry: &BlockRegistry, world: TimedWorld) -> Self {
        let ServerRules {
            collapse,
            fluids,
            floodable,
            reverts,
            falls,
            pushes,
            responds,
            timed,
            spreads,
            signals,
            senses,
            matches,
            structures,
            networks,
            touch,
            leads,
            harms,
            statuses,
            consumed,
            held,
            holders,
            striking,
            improvements,
            projectiles,
            thrown,
            lying,
            scripted,
            containers,
            opens,
            keeps_data,
            works,
            movers,
            reservoirs,
            fuels,
            accepts: _,
            slots,
            noises,
            daylight,
            // The world that was opened has them, with the one it is in (`crate::WorldDanger`).
            dangers: _,
            // For whoever checks a pack (`crate::pack_lab`): no rule.
            item_sections: _,
            // Resolved by the recipes' table, where the edits read them.
            worked: _,
            pouring: _,
        } = content;
        let responds = ResponseRules::new(responds, registry);
        let reverts = RevertRules::new(reverts, registry).and_waits(&responds, registry);
        let timed = TimedRules::new(timed, registry, world);
        let spreads = SpreadRules::new(spreads, registry, &timed, &reverts);
        Self {
            collapse: CollapseRules::new(collapse, registry),
            flow: Arc::new(FlowRules::new(fluids, floodable, registry)),
            reverts: Arc::new(reverts),
            falls: Arc::new(FallRules::new(falls, registry)),
            pushes: Arc::new(PushRules::new(pushes, registry)),
            responds: Arc::new(responds),
            timed: Arc::new(timed),
            spreads: Arc::new(spreads),
            // What a signal makes of a block with a script is told to it.
            signals: Arc::new(
                SignalRules::new(signals, registry).telling(scripted.keys(), registry),
            ),
            senses: Arc::new(SenseRules::new(senses, registry)),
            matches: Arc::new(MatchRules::new(matches, structures, registry)),
            networks: Arc::new(NetworkRules::new(networks, registry)),
            movers: Arc::new(MoverRules::new(movers, registry)),
            reservoirs: Arc::new(ReservoirRules::new(reservoirs, registry)),
            touch: Arc::new(TouchRules::new(touch, harms, registry)),
            leads: LeadRules::new(leads, registry),
            statuses: Arc::new(statuses.clone()),
            consumed: Arc::new(consumed.clone()),
            held: Arc::new(held.clone()),
            holders: Arc::new(holders.clone()),
            striking: Arc::new(striking.clone()),
            improvements: Arc::new(improvements.clone()),
            projectiles: Arc::new(projectiles.clone()),
            thrown: Arc::new(thrown.clone()),
            lying: Arc::new(lying.clone()),
            scripted: BlockScripts(Arc::new(scripted.clone())),
            containers: BlockContainers(Arc::new(containers.clone())),
            opens: BlockScreens(Arc::new(opens.clone())),
            keeping: BlocksKeeping(Arc::new(keeps_data.clone())),
            works: BlockWorks(Arc::new(PackWorks {
                blocks: works.clone(),
                fuels: fuels.clone(),
                slots: slots.clone(),
            })),
            noises: Arc::new(noises.clone()),
            daylight: *daylight,
        }
    }
}
