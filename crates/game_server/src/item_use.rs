//! A player uses what it holds where nothing else answers (`ClientIntent::UseItem`): the mods'
//! scripts are told ([`ItemUsed`]) and do the rest; the engine gives such a use no effect.
//!
//! One of an item with a `cooldown` starts it, and is refused while its player waits for it or for another of
//! its group (`session::cooldowns`).
//!
//! The request names the last tick its client had simulated and is answered at the next one, once the
//! edits before it are applied, as an emote is. It is refused when its player is dead or may not
//! interact (ADR 0041), when it does not hold the item, and when the block
//! it names is out of reach or in an area that keeps it out.
//!
//! In a mode whose items are free (ADR 0099) a use costs nothing and starts no cooldown.
//!
//! A use may cost some of the item's own (`durability`, `costs: (use: 3)`): they are taken once the
//! scripts ran, in the same frame ([`PaysUses`]), from the very stack that was used, so that a script reads
//! it as it was, at its last use too. No client can move it before: what one asks of its slots is done
//! after the scripts. One who dies or leaves in between pays before the stack goes. One worn out is refused,
//! and so is what could not be saved.
//!
//! One of an item that is `worn` with `by_use` puts it on, in exchange for what is there, when the uses are paid;
//! no script is told of it as a use. The scripts that decide what is worn are asked then, and may refuse. One who
//! dies or leaves first puts nothing on.
//!
//! One of an item that holds stacks and names a `screen` opens it on what is inside (`inventory::opened`), at the
//! same moment and in the same way: no script is told of it as a use.

use std::num::NonZeroU16;

use bevy::log::debug;
use bevy::prelude::*;
use game_net::PlayerAction;
use game_persistence::RealmId;
use game_protocol::ItemId;
use game_sim::{
    Bodies, BodyState, Items, PlayModes, PlayerMode, SimPos, Statuses, TICK_HZ, Tick, body_in,
    hands_of,
};
use game_voxel::{BlockPos, ItemTypeId};
use lightyear::prelude::ControlledBy;

use crate::consuming::Consumes;
use crate::creatures::{TouchesCreature, answer_touches, eat_lying, leave_yields};
use crate::edit::{EditLimits, OwedUses, reaches, settle_edits};
use crate::gauges::Dead;
use crate::inventory::{
    Holders, Inventory, ItemSystem, SelectedSlot, Wearing, WornItems, WornJudge, take_placed,
};
use crate::lying::LyingTurn;
use crate::protected::Areas;
use crate::realm::{InRealm, RealmBlocks, Realms};
use crate::rights::edit_rights;
use crate::rights::{Rights, ServerRights};
use crate::schedule::ServerSet;
use crate::screens::{PackScreens, ScreenSession};
use crate::session::{Cooldowns, Placing, SessionPlayer};
use crate::ticks::is_ahead;
use crate::world::ChunkSaves;

/// Ticks between two uses of a player answered: one asked sooner waits.
const BETWEEN_USES: u32 = TICK_HZ / 5;

/// On a player: the last use its client asked for.
#[derive(Component, Default, Debug)]
pub(crate) struct UsingItem {
    /// Not answered yet, and its client's tick.
    pending: Option<(Tick, ItemTypeId, Option<BlockPos>)>,
    /// The tick the last one was answered.
    answered: Option<Tick>,
    /// What those answered cost, until it is taken: of one frame, whose late ticks may answer several.
    owed: Vec<Owed>,
    /// What those answered put on, until it is: the slot it lies in, and which it is.
    puts_on: Vec<(u16, ItemId)>,
    /// The last stack answered whose screen is to open: the slot it lies in, and which it is.
    opens: Option<(u16, ItemId)>,
    /// The requests refused so far.
    refused: u32,
}

/// Uses to take from one stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Owed {
    slot: u16,
    item: ItemId,
    kind: ItemTypeId,
    uses: u16,
}

impl UsingItem {
    /// It takes the place of the last one asked: constant work, and memory, a message.
    pub(crate) fn ask(&mut self, tick: Tick, item: ItemTypeId, at: Option<BlockPos>) {
        self.pending = Some((tick, item, at));
    }

    /// What was asked is not answered. What is owed of what was answered stays.
    pub(crate) fn cut_short(&mut self) {
        // Read first: a mutable access marks it changed.
        if self.pending.is_some() {
            self.pending = None;
        }
    }

    /// Whether something it used is to be put on before the frame ends.
    pub(crate) fn puts_on(&self) -> bool {
        !self.puts_on.is_empty()
    }

    fn is_due(&self, now: Tick) -> bool {
        self.pending.is_some_and(|(tick, ..)| {
            let soon = (self.answered)
                .is_some_and(|answered| now.0.wrapping_sub(answered.0) < BETWEEN_USES);
            tick != now && !is_ahead(tick, now) && !soon
        })
    }
}

/// The player `player` used `item` on the block at `at`, or on none.
#[derive(Event, Debug)]
pub(crate) struct ItemUsed {
    pub player: Entity,
    pub item: String,
    pub at: Option<BlockPos>,
}

/// After what a player consumes, before what reads what it did.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Uses;

/// What the uses of the frame cost is taken: the scripts run before.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct PaysUses;

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, UsingItem>();
    app.register_required_components::<SessionPlayer, TouchesCreature>()
        .add_systems(
            FixedPostUpdate,
            (answer_uses, take_owed_by_dead)
                .chain()
                .in_set(Uses)
                .after(Consumes)
                .before(crate::creatures::harmed::Dies)
                .before(LyingTurn)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // What was used on creatures after the uses: a use pays first. What they eat, and what they give of it, after that.
            (take_owed, answer_touches, eat_lying, leave_yields)
                .chain()
                .in_set(ServerSet::Intents)
                .in_set(PaysUses)
                .after(take_placed)
                .before(settle_edits)
                .run_if(crate::schedule::running),
        )
        .add_observer(take_owed_by_who_leaves);
}

type User = (
    Entity,
    &'static mut UsingItem,
    &'static mut PlayerAction,
    &'static mut Cooldowns,
    (&'static SimPos, &'static InRealm),
    Option<&'static BodyState>,
    (&'static SessionPlayer, Option<&'static ControlledBy>),
    (Option<&'static Inventory>, Option<&'static mut OwedUses>),
    Option<&'static SelectedSlot>,
    (Option<&'static PlayerMode>, Option<&'static Statuses>),
    Has<Dead>,
);

fn answer_uses(
    tick: Res<'_, Tick>,
    kinds: Option<Res<'_, Items>>,
    (bodies, modes): (Res<'_, Bodies>, PlayModes<'_>),
    (areas, limits): (
        Realms<'_, '_, Option<&'static Areas>>,
        Option<Res<'_, EditLimits>>,
    ),
    (worn, holders): (Option<Res<'_, WornItems>>, Option<Res<'_, Holders>>),
    mut saves: Option<ResMut<'_, ChunkSaves>>,
    server: Option<Res<'_, ServerRights>>,
    rights: Query<'_, '_, &Rights>,
    mut players: Query<'_, '_, User, Without<Placing>>,
    mut commands: Commands<'_, '_>,
) {
    let now = *tick;
    // How many ticks early a request may come: the one before may have been answered late.
    let early = limits.map_or(0, |limits| limits.mining_tolerance_ticks);
    for (
        player,
        mut using,
        mut action,
        mut cooldowns,
        (pos, shown),
        body,
        (session, link),
        (inventory, mut all_owed),
        slot,
        (mode, statuses),
        dead,
    ) in &mut players
    {
        // Read first: a mutable access marks it changed.
        if !using.is_due(now) {
            continue;
        }
        let Some((_, kind, at)) = using.pending.take() else {
            continue;
        };
        using.answered = Some(now);
        let rules = modes.rules(mode);
        let used = (|| {
            if dead {
                return Err("its player is dead");
            }
            let rights = link.and_then(|link| rights.get(link.owner).ok());
            if !edit_rights(server.as_deref(), rights, rules).1 {
                return Err("its player may not interact");
            }
            let item = (kinds.as_deref())
                .and_then(|kinds| kinds.get(kind))
                .ok_or("no such item")?;
            let cooldown = item.cooldown.as_ref().filter(|_| !rules.free_items);
            if cooldown.is_some_and(|it| cooldowns.left(&it.group, now) > early) {
                return Err("its player still waits to use it again");
            }
            let slot = slot.map_or(0, |slot| slot.0);
            let held = (inventory.and_then(|inventory| inventory.get(slot)))
                .filter(|held| held.name == item.name)
                .ok_or("its player holds none")?;
            let puts_on = (worn.as_ref())
                .is_some_and(|worn| worn.0.worn_by_use(&item.name))
                .then_some((slot, held.item));
            let opens = (holders.as_ref())
                .is_some_and(|holders| holders.0.screen(&item.name).is_some())
                .then_some((slot, held.item));
            // A type that came to hold stacks may still be held in piles.
            if opens.is_some() && held.quantity != NonZeroU16::MIN {
                return Err("only a stack of one is opened");
            }
            let owed = if rules.free_items || puts_on.is_some() || opens.is_some() {
                None
            } else {
                let uses = (item.durability.as_ref()).map_or(0, |wears| wears.costs.told);
                let id = held.item;
                // Those of the blocks it mined too.
                let before = all_owed.as_ref().map_or(0, |owed| owed.of(kind));
                let wear = (held.wear).saturating_add(u16::try_from(before).unwrap_or(u16::MAX));
                if uses > 0 && item.is_worn_out(wear) {
                    return Err("it is worn out");
                }
                if uses > 0 && saves.as_ref().is_some_and(|saves| !saves.accepts_edits()) {
                    return Err("what it costs could not be saved");
                }
                (uses > 0).then_some(Owed {
                    slot,
                    item: id,
                    kind,
                    uses,
                })
            };
            if let Some(at) = at {
                let body = hands_of(statuses, now).on(body_in(rules, bodies.of(body)));
                if !reaches(pos.0, &body, at) {
                    return Err("the block is out of reach");
                }
                let kept = (areas.get(shown.0).flatten())
                    .is_some_and(|areas| areas.forbids(Some(session.player), at, true));
                if kept {
                    return Err("the block is in an area that keeps it out");
                }
            }
            Ok((item, owed, puts_on, opens))
        })();
        match used {
            Ok((item, owed, puts_on, opens)) => {
                if let Some((owed, all)) = owed.zip(all_owed.as_mut()) {
                    all.add(owed.kind, owed.uses);
                }
                using.owed.extend(owed);
                // The others see the hand move (ADR 0074).
                action.used = action.used.wrapping_add(1);
                if let Some(cooldown) = item.cooldown.as_ref().filter(|_| !rules.free_items) {
                    cooldowns.start(kind, cooldown, now);
                    if let Some(saves) = saves.as_deref_mut() {
                        Cooldowns::save(&mut cooldowns, saves, *session, now);
                    }
                }
                // One use for one press: the scripts are not told of this one.
                if puts_on.is_some() || opens.is_some() {
                    using.puts_on.extend(puts_on);
                    using.opens = opens.or(using.opens);
                    continue;
                }
                let item = item.name.clone();
                commands.trigger(ItemUsed { player, item, at });
            }
            Err(reason) => {
                using.refused = using.refused.saturating_add(1);
                debug!(?player, reason, "an item not used");
            }
        }
    }
}

/// A player that owes uses, and what is counted of them.
type Owing = (
    Entity,
    &'static mut UsingItem,
    Option<&'static mut OwedUses>,
);

/// Puts on what the uses of the frame put on, where nobody asked refuses it, opens the screens they open, and
/// takes what they cost, in their order.
fn take_owed(
    mut players: Query<'_, '_, Owing>,
    mut items: ItemSystem<'_, '_>,
    mut judge: Option<ResMut<'_, WornJudge>>,
    mut worlds: Realms<'_, '_, Option<&'static mut RealmBlocks>>,
    (screens, mut sessions): (
        Option<Res<'_, PackScreens>>,
        Query<'_, '_, &mut ScreenSession>,
    ),
) {
    let mut lets = |realm: RealmId, wearing: &Wearing<'_>| {
        let Some(judge) = judge.as_mut().and_then(|judge| judge.0.as_mut()) else {
            return true;
        };
        // Without the world it reads, who decides cannot be asked.
        (worlds.get_mut(realm).flatten())
            .is_some_and(|mut world| judge.lets_wear(world.bypass_change_detection(), wearing))
    };
    for mut owing in &mut players {
        // Read first: a mutable access marks it changed.
        if owing.1.puts_on() {
            let realm = items.realm_of(owing.0);
            let mut lets = |wearing: &Wearing<'_>| lets(realm, wearing);
            for what in std::mem::take(&mut owing.1.puts_on) {
                items.put_on(owing.0, what, &mut lets);
            }
        }
        if owing.1.opens.is_some()
            && let Some(at) = owing.1.opens.take()
            && let Some(screen) =
                (screens.as_ref()).and_then(|screens| items.screen_of_use(owing.0, at, screens))
            && let Ok(mut session) = sessions.get_mut(owing.0)
        {
            session.open_holder(screen, at);
        }
        pays(owing, &mut items);
    }
}

/// One who died in a later tick of the same frame pays before their stacks lie on the ground.
fn take_owed_by_dead(mut dead: Query<'_, '_, Owing, With<Dead>>, mut items: ItemSystem<'_, '_>) {
    for owing in &mut dead {
        pays(owing, &mut items);
    }
}

/// And one whose link goes before the frame's uses are paid.
fn take_owed_by_who_leaves(
    left: On<'_, '_, Remove<UsingItem>>,
    mut players: Query<'_, '_, Owing>,
    mut items: ItemSystem<'_, '_>,
) {
    if let Ok(owing) = players.get_mut(left.entity) {
        pays(owing, &mut items);
    }
}

/// Takes what a player's uses of the frame cost, from the stacks that were used. What they were to put on or to open is
/// not, if it was not yet.
pub(crate) fn pays(
    (player, mut using, mut all): (Entity, Mut<'_, UsingItem>, Option<Mut<'_, OwedUses>>),
    items: &mut ItemSystem<'_, '_>,
) {
    // Read first: a mutable access marks it changed.
    if using.owed.is_empty() && using.puts_on.is_empty() && using.opens.is_none() {
        return;
    }
    // Put on or opened already, or by one who died or left before it was.
    using.puts_on.clear();
    using.opens = None;
    for owed in std::mem::take(&mut using.owed) {
        items.take_uses(player, (owed.slot, owed.item), owed.uses);
        if let Some(all) = all.as_mut() {
            all.settled(owed.kind, owed.uses);
        }
    }
}

#[cfg(test)]
mod tests;
