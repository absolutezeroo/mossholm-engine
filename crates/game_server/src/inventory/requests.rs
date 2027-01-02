//! What a player's client asked of its inventory and screens (ADR 0025 and 0071): queued by
//! the intent reader and applied the same tick, in the order asked, at a bounded rate.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::recipes::RecipeTable;
use game_content::screens::{MAX_SCREEN_INPUTS, MAX_SCREEN_NAMES, SlotHolder};
use game_protocol::{
    Container, FIRST_GRID_SLOT, FIRST_WORN_SLOT, InputAnswer, InputValue, ItemId, Seen, SlotAction,
    SlotRef,
};
use game_sim::{
    Bodies, BodyState, LyingBody, PlayModes, PlayerInput, PlayerMode, SimPos, TICK_HZ, Tick,
    VoxelWorld,
};
use game_voxel::{BlockPos, SubBlockPos};

use super::actions::{OpenGrid, OpenScreen, Rejected};
use super::asked::{Answer, LetsHandle, PlayerItem, PlayerNow, PlayerParts, StackJudge, Throwing};
use super::containers::ContainerTold;
use super::sync::Told;
use super::system::{Acted, ItemSystem};
use super::{Inventory, Takes};
use crate::gauges::Dead;
use crate::mechanisms::BlockWorks;
use crate::rate::Bucket;
use crate::realm::{RealmBlocks, Realms};
use crate::screens::{Lists, OnScreen, PackScreens, ScreenDid, ScreenSession, ScreenUsed, Taken};
use crate::session::Placing;

mod slot;

use slot::SlotActions;

/// Default of `slot_action_burst` in `server.ron`.
pub const DEFAULT_SLOT_ACTION_BURST: u32 = 20;
/// Default of `slot_action_refill_ticks`: ten actions a second once the burst is spent.
pub const DEFAULT_SLOT_ACTION_REFILL_TICKS: u32 = 3;
/// Range of `slot_action_burst`.
pub const SLOT_ACTION_BURST_RANGE: RangeInclusive<u32> = 1..=1_000;
/// Range of `slot_action_refill_ticks`.
pub const SLOT_ACTION_REFILL_TICKS_RANGE: RangeInclusive<u32> = 1..=3_000;
/// Requests kept per player and frame, the rest dropped: far more than a person asks.
pub const MAX_UI_REQUESTS_PER_FRAME: usize = 8;
/// Of those dropped, how many are still answered: one for each thing a client waits for on a screen.
const MAX_LOST: usize = MAX_SCREEN_INPUTS + MAX_SCREEN_NAMES;

/// One thing a client asked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum UiRequest {
    Slot(SlotAction),
    OpenInventory,
    ScreenAction {
        session: u16,
        action: u8,
    },
    ScreenInput {
        session: u16,
        input: u8,
        value: InputValue,
    },
    ScreenConfirm {
        session: u16,
        action: u8,
        offer: u32,
    },
    CloseScreen {
        session: u16,
    },
}

/// A player's action left a container holding more or fewer of an item, for whoever listens.
#[derive(Event, Clone, PartialEq, Eq, Debug)]
pub(crate) struct ContainerUsed {
    pub(crate) player: Entity,
    pub(crate) cell: BlockPos,
    pub(crate) item: String,
    pub(crate) count: u32,
    /// Put there, rather than taken out.
    pub(crate) put: bool,
}

/// The player `player` made a recipe `times` times in the grid of its screen, for whoever listens. Nothing of what a
/// script makes.
#[derive(Event, Clone, PartialEq, Eq, Debug)]
pub(crate) struct ItemsCrafted {
    pub(crate) player: Entity,
    /// The recipe's name.
    pub(crate) recipe: String,
    pub(crate) times: u16,
}

/// The rate of one player's slot actions and screen requests (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlotActionLimits {
    /// Actions in a burst (the bucket's size).
    pub burst: u32,
    /// Ticks per action given back.
    pub refill_ticks: u32,
}

impl Default for SlotActionLimits {
    fn default() -> Self {
        Self {
            burst: DEFAULT_SLOT_ACTION_BURST,
            refill_ticks: DEFAULT_SLOT_ACTION_REFILL_TICKS,
        }
    }
}

/// On a player: the requests read this frame, and what became of the others. They go with the
/// player: what waits when it leaves is done to nothing.
#[derive(Component, Default, Debug)]
pub struct UiRequests {
    queue: Vec<UiRequest>,
    /// Those past the frame's limit whose client waits for an answer.
    lost: Vec<UiRequest>,
    /// Full at the first request.
    bucket: Option<Bucket>,
    /// Requests past the frame's or the rate's limit, not done.
    pub dropped: u32,
    /// Requests that did nothing.
    pub refused: u32,
}

impl UiRequests {
    /// Whether an action on slots waits.
    pub(crate) fn asks_slots(&self) -> bool {
        (self.queue.iter()).any(|request| matches!(request, UiRequest::Slot(_)))
    }

    pub(crate) fn push(&mut self, request: UiRequest) {
        if self.queue.len() < MAX_UI_REQUESTS_PER_FRAME {
            self.queue.push(request);
        } else {
            self.dropped = self.dropped.saturating_add(1);
            let waits = matches!(
                request,
                UiRequest::ScreenInput { .. } | UiRequest::ScreenConfirm { .. }
            );
            if waits && self.lost.len() < MAX_LOST {
                self.lost.push(request);
            }
        }
    }
}

/// Answers a request that is not done, if its client waits for one on the open screen.
fn turn_down(
    session: &mut ScreenSession,
    (screens, lists): (&PackScreens, &Lists),
    request: &UiRequest,
    why: InputAnswer,
) {
    let (&UiRequest::ScreenInput {
        session: number, ..
    }
    | &UiRequest::ScreenConfirm {
        session: number, ..
    }) = request
    else {
        return;
    };
    let open = session.screen(number);
    let Some(on) = open.and_then(|screen| screens.on(screen, lists)) else {
        return;
    };
    match *request {
        UiRequest::ScreenInput { input, .. } => session.answer(on.definition, input, why),
        UiRequest::ScreenConfirm { action, .. } => session.tell_offer_again(on, action),
        _ => {}
    }
}

/// On a player: the hotbar slot it last selected, one of its inventory's.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct SelectedSlot(pub u16);

/// The screen `session` has open, as its actions go by it.
fn open_screen(
    session: &ScreenSession,
    screens: &PackScreens,
    recipes: Option<&RecipeTable>,
    works: Option<&BlockWorks>,
) -> OpenScreen {
    let shown = session
        .current()
        .and_then(|screen| screens.defs.get(screen));
    let Some((_, screen)) = shown else {
        return OpenScreen::default();
    };
    let groups = screen.slots.iter();
    let grid = screen.grid().map(|grid| OpenGrid {
        columns: u16::from(grid.columns),
        count: grid.count,
        kinds: recipes.map_or_else(Vec::new, |recipes| recipes.kinds_of(grid)),
    });
    OpenScreen {
        groups: groups.map(|group| (group.from, group.count)).collect(),
        worn: (screen.slots.iter())
            .flat_map(|group| group.worn.iter().map(|place| place.number))
            .collect(),
        grid,
        takes: Takes::of(works, session.current()),
        catalogue: false,
    }
}

/// Where a player is and looks, for what it throws.
type Stands = (
    Option<&'static SimPos>,
    Option<&'static BodyState>,
    Option<&'static PlayerInput>,
    Has<Placing>,
    Option<&'static PlayerMode>,
);

/// What a query gives of [`Stands`].
type Standing<'a> = (
    Option<&'a SimPos>,
    Option<&'a BodyState>,
    Option<&'a PlayerInput>,
    bool,
    Option<&'a PlayerMode>,
);

/// How what a player throws leaves it, by the server's own position and view of it (ADR 0091). `None` where
/// nothing can lie: it is not placed yet, or its chunk is not loaded; and in a mode that throws nothing.
fn thrown(
    bodies: &Bodies,
    world: &VoxelWorld,
    modes: &PlayModes<'_>,
    (at, body, input, placing, mode): Standing<'_>,
) -> Option<LyingBody> {
    if !modes.rules(mode).throws {
        return None;
    }
    let (feet, look) = (at?.0, input?.0);
    let eyes = feet.y.saturating_add(bodies.of(body).eyes);
    let thrown = LyingBody::thrown(SubBlockPos::new(feet.x, eyes, feet.z), look.yaw, look.pitch);
    let loaded = world.chunk(thrown.cell().chunk()).is_some();
    (loaded && !placing).then_some(thrown)
}

/// Tells whoever listens that a player pressed the action of that place, with what its inputs held then: one given
/// later in the same frame changes nothing of it.
fn press(
    commands: &mut Commands<'_, '_>,
    (player, session, screen): (Entity, &ScreenSession, u16),
    on: OnScreen<'_>,
    action: u8,
) {
    let inputs = session.inputs(on);
    commands.trigger(ScreenUsed {
        player,
        screen,
        did: ScreenDid::Pressed { action, inputs },
    });
}

/// Does what each player asked, in the order asked. One whose view was not what the server
/// holds is sent its inventory again, once however many actions said so.
pub(super) fn apply_ui_requests(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &mut UiRequests,
            &mut SelectedSlot,
            &mut ScreenSession,
            Option<&mut Told>,
            Option<&mut ContainerTold>,
            Has<Dead>,
            Stands,
        ),
    >,
    mut commands: Commands<'_, '_>,
    mut slots: SlotActions<'_, '_>,
    (screens, lists): (Res<'_, PackScreens>, Res<'_, Lists>),
    limits: Res<'_, SlotActionLimits>,
    (tick, modes): (Res<'_, Tick>, PlayModes<'_>),
) {
    for (player, mut requests, mut selected, mut session, told, container_told, dead, stands) in
        &mut players
    {
        if requests.queue.is_empty() {
            continue;
        }
        let requests = &mut *requests;
        let bucket = requests
            .bucket
            .get_or_insert_with(|| Bucket::full(*tick, limits.burst, limits.refill_ticks));
        let mut stale = false;
        for request in requests.queue.drain(..) {
            if !bucket.take(*tick) {
                requests.dropped = requests.dropped.saturating_add(1);
                turn_down(
                    &mut session,
                    (&screens, &lists),
                    &request,
                    InputAnswer::TooFast,
                );
                continue;
            }
            // The dead do nothing but close what is open.
            let refused = dead && !matches!(request, UiRequest::CloseScreen { .. });
            let rules = modes.rules(stands.4);
            let done = match request {
                _ if refused => {
                    turn_down(
                        &mut session,
                        (&screens, &lists),
                        &request,
                        InputAnswer::Dead,
                    );
                    false
                }
                UiRequest::Slot(ref action) => {
                    let who = (player, stands);
                    match slots.act(who, action, &mut session, (&screens, &modes), &mut commands) {
                        Ok(Acted::Selected(slot)) => {
                            selected.0 = slot;
                            true
                        }
                        Ok(Acted::Moved | Acted::Threw(_) | Acted::Made(_)) => true,
                        Err(why) => {
                            // Its client moved the stacks already: it is told them again.
                            stale |= matches!(why, Rejected::Stale | Rejected::Refused);
                            // `debug` only: a client could drive a `warn`.
                            debug!(?why, ?action, "slot action refused");
                            false
                        }
                    }
                }
                UiRequest::OpenInventory => {
                    // Its mode's, or the game's.
                    let own = (rules.inventory_screen.as_deref())
                        .and_then(|name| screens.defs.number_of(name));
                    own.or(screens.inventory).is_some_and(|screen| {
                        session.open(screen);
                        true
                    })
                }
                // One the open screen lists is told to whoever listens, any other counted.
                UiRequest::ScreenAction {
                    session: number,
                    action,
                } => {
                    let open = session.screen(number);
                    let found = open.and_then(|open| Some((open, screens.on(open, &lists)?)));
                    let listed = found.filter(|(_, on)| {
                        // One that commits the player says to what.
                        usize::from(action) < on.definition.actions.len()
                            && !on.definition.confirms(action)
                    });
                    if let Some((screen, on)) = listed {
                        // What it held a moment ago may be gone since.
                        session.see_rows(on);
                        press(&mut commands, (player, &*session, screen), on, action);
                    }
                    listed.is_some()
                }
                UiRequest::ScreenInput {
                    session: number,
                    input,
                    value,
                } => {
                    let open = session.screen(number);
                    let found = open.and_then(|open| Some((open, screens.on(open, &lists)?)));
                    let taken = found.map_or(Taken::No, |(screen, on)| {
                        let taken = session.give(on, input, &value);
                        if taken == Taken::New
                            && let Some(asked) = on.definition.inputs.get(usize::from(input))
                        {
                            let value = session.held(on, asked, &value);
                            commands.trigger(ScreenUsed {
                                player,
                                screen,
                                did: ScreenDid::Entered { input, value },
                            });
                        }
                        taken
                    });
                    taken != Taken::No
                }
                UiRequest::ScreenConfirm {
                    session: number,
                    action,
                    offer,
                } => {
                    let open = session.screen(number);
                    let found = open.and_then(|open| Some((open, screens.on(open, &lists)?)));
                    let stood = found.filter(|&(_, on)| session.confirm(on, action, offer));
                    if let Some((screen, on)) = stood {
                        press(&mut commands, (player, &*session, screen), on, action);
                    }
                    stood.is_some()
                }
                UiRequest::CloseScreen { session: number } => {
                    let screen = session.screen(number);
                    if let Some(screen) = screen {
                        session.close(number);
                        commands.trigger(ScreenUsed {
                            player,
                            screen,
                            did: ScreenDid::Closed,
                        });
                    }
                    screen.is_some()
                }
            };
            if !done {
                requests.refused = requests.refused.saturating_add(1);
            }
        }
        for request in std::mem::take(&mut requests.lost) {
            turn_down(
                &mut session,
                (&screens, &lists),
                &request,
                InputAnswer::TooFast,
            );
        }
        if stale {
            if let Some(mut told) = told {
                told.forget();
            }
            if let Some(mut told) = container_told {
                told.forget();
            }
        }
    }
}

/// Closes the screens of the stacks that moved since they were opened (`opened`), then gives back to each
/// inventory what lies in a grid that is no longer the one open (ADR 0092): the screen closed or another opened,
/// however that came, or the player is back from a stop that found it full. What has no room is thrown before
/// the player; what may not lie there, or whoever is asked refuses, stays, and is tried again at each tick: it comes
/// back as soon as there is room. Nobody is asked about one who is dead, whose things are left anyway. The world is
/// taken to be written because whoever is asked is lent it.
pub(super) fn give_grids_back(
    mut players: Query<'_, '_, (Entity, &mut ScreenSession, Stands, Has<Dead>), With<Inventory>>,
    mut items: ItemSystem<'_, '_>,
    screens: Res<'_, PackScreens>,
    (bodies, mut worlds): (
        Option<Res<'_, Bodies>>,
        Realms<'_, '_, Option<&'static mut RealmBlocks>>,
    ),
    (modes, tick): (PlayModes<'_>, Res<'_, Tick>),
    (mut judge, about): (Option<ResMut<'_, StackJudge>>, Query<'_, '_, PlayerParts>),
    mut kept_in: Local<'_, KeptIn>,
) {
    kept_in.forget(|player| players.contains(player));
    for (player, mut session, stands, dead) in &mut players {
        // It opened a stack that is no more where it was.
        if (session.holder()).is_some_and(|(_, slot, item)| !items.is_there(player, (slot, item))) {
            session.dismiss();
        }
        if items.laid_past(player, FIRST_GRID_SLOT).is_empty() {
            if session.just_opened() {
                session.settle();
            }
            continue;
        }
        // Of a grid opened in place of another, all is what the other held.
        let open = open_screen(&session, &screens, None, None).grid;
        let kept = open.filter(|_| !session.just_opened());
        let kept = kept.map_or(0, |grid| grid.count);
        let strays = items.laid_past(player, FIRST_GRID_SLOT.saturating_add(kept));
        if strays.is_empty() {
            continue;
        }
        let mut world = worlds.get_mut(items.realm_of(player)).flatten();
        let thrown = (bodies.as_ref().zip(world.as_ref()))
            .and_then(|(bodies, world)| thrown(bodies, world, &modes, stands));
        let judge = judge.as_mut().and_then(|judge| judge.0.as_mut());
        let judge = judge.filter(|_| !dead && thrown.is_some());
        let world = world.as_mut().map(|world| world.bypass_change_detection());
        if let Some((judge, world)) = judge.zip(world) {
            for slot in strays {
                if items.bring_back(player, slot) {
                    continue;
                }
                let who = about.get(player).ok();
                let lets = kept_in.lets(judge, world, &items, who, (slot, *tick));
                if !lets || !items.throw_out(player, slot, thrown) {
                    break;
                }
            }
        } else {
            items.take_all_back(player, strays, thrown);
        }
        if items.laid_past(player, FIRST_GRID_SLOT).is_empty() {
            session.settle();
        }
    }
}

/// The ticks before a stack refused as its grid closed is asked about again.
const KEPT_IN_TICKS: u32 = 2 * TICK_HZ;

/// The last stack of each player that was refused as a grid gave it back, which stays there, and the tick it was: it
/// is not asked about at every one.
#[derive(Default)]
pub(super) struct KeptIn(BTreeMap<Entity, (ItemId, u32)>);

impl KeptIn {
    /// Those of the players that are not `there` any more are forgotten.
    fn forget(&mut self, there: impl Fn(Entity) -> bool) {
        self.0.retain(|&player, _| there(player));
    }

    /// Whether what lies in the slot `slot` of the grid of the player `who` may be thrown at `tick`: `judge` answers,
    /// and is not asked again for [`KEPT_IN_TICKS`] when it refuses.
    fn lets(
        &mut self,
        judge: &mut Box<dyn LetsHandle>,
        world: &mut VoxelWorld,
        items: &ItemSystem<'_, '_>,
        who: Option<PlayerItem<'_>>,
        (slot, tick): (u16, Tick),
    ) -> bool {
        // Not in the world yet: it stays.
        let Some(who) = who else {
            return false;
        };
        let player = who.0;
        let Ok((session, inventory)) = items.players.get(player) else {
            return false;
        };
        let Some(held) = inventory.get(slot) else {
            return true;
        };
        let refused = (self.0.get(&player)).filter(|(item, _)| *item == held.item);
        if refused.is_some_and(|(_, at)| tick.0.wrapping_sub(*at) < KEPT_IN_TICKS) {
            return false;
        }
        let throwing = Throwing {
            player: session.player,
            from: Some(slot),
            item: &held.name,
            count: held.quantity.get(),
            inventory,
            who: Some(PlayerNow::of(who, inventory)),
            again: refused.is_some(),
        };
        match judge.lets_throw(world, &throwing) {
            Answer::Lets => {
                self.0.remove(&player);
                true
            }
            Answer::Refuses => {
                self.0.insert(player, (held.item, tick.0));
                false
            }
            // At the next tick.
            Answer::NotAsked => false,
        }
    }
}

/// Gives back at once all that lies in a player's grid, the one open included.
#[derive(SystemParam)]
pub(crate) struct GridsBack<'w, 's> {
    stands: Query<'w, 's, Stands>,
    bodies: Option<Res<'w, Bodies>>,
    modes: PlayModes<'w>,
    judge: Option<Res<'w, StackJudge>>,
}

impl GridsBack<'_, '_> {
    /// As [`give_grids_back`], for `player` alone; without a `world`, nothing is thrown. Nor is anything where somebody
    /// is to be asked first, whom the caller may hold: it stays in the grid, for the caller to keep.
    pub(crate) fn give_back(
        &self,
        player: Entity,
        items: &mut ItemSystem<'_, '_>,
        world: Option<&VoxelWorld>,
    ) {
        let strays = items.laid_past(player, FIRST_GRID_SLOT);
        if strays.is_empty() {
            return;
        }
        let asks = (self.judge.as_ref()).is_some_and(|judge| judge.0.is_some());
        let world = world.filter(|_| !asks);
        let thrown = (self.bodies.as_ref().zip(world)).and_then(|(bodies, world)| {
            thrown(bodies, world, &self.modes, self.stands.get(player).ok()?)
        });
        items.take_all_back(player, strays, thrown);
    }
}

impl ItemSystem<'_, '_> {
    /// Each of `strays` goes [back](Self::bring_back), or [flies](Self::throw_out).
    fn take_all_back(&mut self, player: Entity, strays: Vec<u16>, thrown: Option<LyingBody>) {
        for slot in strays {
            if !self.bring_back(player, slot) && !self.throw_out(player, slot, thrown) {
                // No room anywhere: the others wait too, rather than each being tried at every tick.
                break;
            }
        }
    }

    /// The slots of its grid from `first` on where `player` has something.
    fn laid_past(&self, player: Entity, first: u16) -> Vec<u16> {
        let Ok((_, inventory)) = self.players.get(player) else {
            return Vec::new();
        };
        let laid = inventory.stacks.range(first..FIRST_WORN_SLOT);
        laid.map(|(&slot, _)| slot).collect()
    }

    /// What lies in the slot `slot` of a grid of `player`, as one who asks for it says it.
    fn seen_in(&self, player: Entity, slot: u16) -> Option<Seen> {
        let (_, inventory) = self.players.get(player).ok()?;
        let held = inventory.get(slot)?;
        Some(Seen {
            at: SlotRef {
                container: Container::Player,
                slot,
            },
            item: held.item,
            count: held.quantity,
            revision: inventory.revision(),
        })
    }

    /// The screen of a grid up to `slot`, for what lies there to leave it.
    fn grid_of(&self, slot: u16) -> OpenScreen {
        OpenScreen {
            groups: vec![
                (SlotHolder::Player, self.limits.slots),
                (SlotHolder::Grid, 0),
            ],
            worn: Vec::new(),
            grid: Some(OpenGrid {
                columns: 1,
                count: slot.saturating_sub(FIRST_GRID_SLOT).saturating_add(1),
                kinds: Vec::new(),
            }),
            takes: Takes::default(),
            catalogue: false,
        }
    }

    /// What lies in the slot `slot` of a grid goes to the inventory of `player`, or what of it has room. Whether
    /// nothing stays there.
    fn bring_back(&mut self, player: Entity, slot: u16) -> bool {
        if let Some(from) = self.seen_in(player, slot) {
            let back = SlotAction::QuickMove { from };
            // Refused when nothing of it has room.
            let _ = self.act(player, &back, &self.grid_of(slot), None, None);
        }
        self.seen_in(player, slot).is_none()
    }

    /// What lies there flies as `thrown` says. Whether nothing stays there.
    fn throw_out(&mut self, player: Entity, slot: u16, thrown: Option<LyingBody>) -> bool {
        if let Some(from) = self.seen_in(player, slot) {
            let count = from.count;
            let rest = SlotAction::Drop { from, count };
            // Refused where nothing may lie: it stays, and is tried again.
            let left = self.act(player, &rest, &self.grid_of(slot), None, thrown);
            // The grid closed: the player threw nothing.
            if let Ok(Acted::Threw(threw)) = left
                && let Some(mut floor) = self.ground.open(self.realm_of(player))
            {
                floor.not_thrown(threw.id);
            }
        }
        self.seen_in(player, slot).is_none()
    }
}

#[cfg(test)]
mod tests {
    use crate::realm::MainState as _;
    use std::num::NonZeroU16;
    use std::sync::LazyLock;

    use bevy::ecs::system::RunSystemOnce as _;
    use game_content::items::ItemRegistry;
    use game_persistence::{PlayerSession, StoredStack};
    use game_protocol::{Container, ItemId, PlayerId, RecipeStop, Seen, SlotRef};
    use game_sim::Items;

    use super::super::lying::LyingStacks;
    use super::super::{Containers, Inventory, InventoryLimits, ItemIds};
    use super::*;
    use crate::lying::Lying;
    use crate::screens::Held;
    use crate::session::SessionPlayer;
    use crate::world::ChunkSaves;

    static ITEMS: LazyLock<ItemRegistry> =
        LazyLock::new(|| game_content::test_support::shipped().items);

    /// A player holding ten of a block, its actions applied at each update.
    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.insert_resource(Items(ITEMS.clone()))
            .insert_resource(ItemIds::default())
            .insert_resource(InventoryLimits {
                slots: 9,
                ..InventoryLimits::default()
            })
            .insert_resource(SlotActionLimits {
                burst: 5,
                refill_ticks: 10,
            })
            .init_resource::<ChunkSaves>()
            .init_resource::<Tick>()
            .init_resource::<PackScreens>()
            .init_resource::<Lists>()
            .init_main::<Containers>()
            .add_systems(Update, apply_ui_requests);
        let session = SessionPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::FIRST,
        };
        let inventory = Inventory::from_stored(vec![StoredStack {
            item: ItemId::new(1).unwrap(),
            name: "mossholm_survival:amethyst_block".to_owned(),
            quantity: NonZeroU16::new(10).unwrap(),
            slot: 0,
            wear: 0,
            data: None,
            inside: Vec::new(),
        }]);
        let player = app.world_mut().spawn((session, inventory)).id();
        (app, player)
    }

    fn ask(app: &mut App, player: Entity, action: &SlotAction, times: usize) {
        let mut requests = app.world_mut().get_mut::<UiRequests>(player).unwrap();
        for _ in 0..times {
            requests.push(UiRequest::Slot(action.clone()));
        }
    }

    /// `(dropped, refused)`.
    fn counted(app: &App, player: Entity) -> (u32, u32) {
        let requests = app.world().get::<UiRequests>(player).unwrap();
        (requests.dropped, requests.refused)
    }

    fn request(app: &mut App, player: Entity, request: UiRequest) {
        let mut requests = app.world_mut().get_mut::<UiRequests>(player).unwrap();
        requests.push(request);
        app.update();
    }

    fn open_screen(app: &App, player: Entity, session: u16) -> Option<u16> {
        app.world()
            .get::<ScreenSession>(player)
            .unwrap()
            .screen(session)
    }

    /// The shipped inventory screen lists no action: every action is refused, as anything asked
    /// of a session never opened or closed.
    #[test]
    fn screens_are_opened_and_closed_by_session() {
        let (mut app, player) = app();
        let screens = game_content::test_support::shipped().screens;
        let inventory = screens.number_of("mossholm_survival:inventory").unwrap();
        app.insert_resource(PackScreens {
            defs: screens,
            inventory: Some(inventory),
        });
        let action = |session| UiRequest::ScreenAction { session, action: 0 };
        request(&mut app, player, action(1));
        request(&mut app, player, UiRequest::OpenInventory);
        assert_eq!(open_screen(&app, player, 1), Some(inventory));
        assert_eq!(counted(&app, player), (0, 1));
        // The action index is past what the screen lists.
        request(&mut app, player, action(1));
        app.world_mut().resource_mut::<Tick>().0 = 100;
        request(&mut app, player, UiRequest::CloseScreen { session: 2 });
        assert_eq!(open_screen(&app, player, 1), Some(inventory));
        request(&mut app, player, UiRequest::CloseScreen { session: 1 });
        assert_eq!(open_screen(&app, player, 1), None);
        assert_eq!(counted(&app, player), (0, 3));
    }

    /// Its screen is closed as it dies, but its client may not know yet, or a request cross it.
    #[test]
    fn a_dead_player_may_only_close_its_screen() {
        let (mut app, player) = app();
        let screens = game_content::test_support::shipped().screens;
        let inventory = screens.number_of("mossholm_survival:inventory");
        app.insert_resource(PackScreens {
            defs: screens,
            inventory,
        });
        request(&mut app, player, UiRequest::OpenInventory);
        app.world_mut().entity_mut(player).insert(Dead::default());
        ask(&mut app, player, &SlotAction::SelectHotbar { slot: 2 }, 1);
        app.update();
        let selected = app.world().get::<SelectedSlot>(player);
        assert_ne!(selected, Some(&SelectedSlot(2)));
        request(&mut app, player, UiRequest::CloseScreen { session: 1 });
        assert_eq!(open_screen(&app, player, 1), None);
        request(&mut app, player, UiRequest::OpenInventory);
        assert_eq!(open_screen(&app, player, 2), None);
        assert_eq!(counted(&app, player), (0, 2));
    }

    /// A player with a screen open that asks for a way and has two buttons, `leave` and `go`: what it did there is
    /// kept in [`Did`].
    fn asked() -> (App, Entity) {
        use game_content::screens::{ConfirmDef, InputDef, InputKind, ScreenDef, ScreenDefs};

        let (mut app, player) = app();
        let names = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
        let screen = ScreenDef {
            actions: names(&["leave", "go"]),
            inputs: vec![InputDef {
                name: "way".to_owned(),
                kind: InputKind::Choice {
                    options: names(&["left", "right"]),
                    start: None,
                },
                reasons: Vec::new(),
            }],
            confirms: vec![ConfirmDef {
                action: "go".to_owned(),
                of: names(&["way"]),
            }],
            ..ScreenDef::default()
        };
        app.insert_resource(PackScreens {
            defs: ScreenDefs::new([("m:way".to_owned(), screen)].into()),
            inventory: Some(0),
        })
        .init_resource::<Did>()
        .add_observer(|used: On<'_, '_, ScreenUsed>, mut did: ResMut<'_, Did>| {
            did.0.push(used.did.clone());
        });
        request(&mut app, player, UiRequest::OpenInventory);
        (app, player)
    }

    #[derive(Resource, Default)]
    struct Did(Vec<ScreenDid>);

    fn way(option: u8) -> UiRequest {
        UiRequest::ScreenInput {
            session: 1,
            input: 0,
            value: InputValue::Choice(option),
        }
    }

    fn go(offer: u32) -> UiRequest {
        UiRequest::ScreenConfirm {
            session: 1,
            action: 1,
            offer,
        }
    }

    /// All in one frame: each press is told with what the inputs held at that moment.
    #[test]
    fn what_is_given_and_pressed_is_told_in_order() {
        let (mut app, player) = asked();
        let leave = UiRequest::ScreenAction {
            session: 1,
            action: 0,
        };
        let mut requests = app.world_mut().get_mut::<UiRequests>(player).unwrap();
        for asked in [leave.clone(), way(1), way(1), leave] {
            requests.push(asked);
        }
        app.update();
        let pressed = |option| ScreenDid::Pressed {
            action: 0,
            inputs: vec![Held::Choice(option)],
        };
        let entered = ScreenDid::Entered {
            input: 0,
            value: Held::Choice(1),
        };
        let did = &app.world().resource::<Did>().0;
        assert_eq!(*did, [pressed(0), entered, pressed(1)]);
        assert_eq!(counted(&app, player), (0, 0));
    }

    /// Nor is it pressed as an ordinary action, on another session, twice, or before there is an offer.
    #[test]
    fn an_action_that_commits_is_taken_for_its_offer_alone() {
        let (mut app, player) = asked();
        app.world_mut().resource_mut::<Tick>().0 = 100;
        let plain = UiRequest::ScreenAction {
            session: 1,
            action: 1,
        };
        request(&mut app, player, plain);
        request(&mut app, player, go(9));
        let elsewhere = UiRequest::ScreenConfirm {
            session: 2,
            action: 1,
            offer: 1,
        };
        request(&mut app, player, elsewhere);
        assert!(app.world().resource::<Did>().0.is_empty());
        assert_eq!(counted(&app, player), (0, 3));
        app.world_mut().resource_mut::<Tick>().0 = 200;
        request(&mut app, player, go(1));
        request(&mut app, player, go(1));
        assert_eq!(app.world().resource::<Did>().0.len(), 1);
        assert_eq!(counted(&app, player), (0, 4));
    }

    /// Past the frame's and the rate's limits too, and once dead: a client never waits for nothing.
    #[test]
    fn what_a_client_waits_for_is_always_answered() {
        let (mut app, player) = asked();
        let session = |app: &App| app.world().get::<ScreenSession>(player).unwrap().clone();
        let mut expected = session(&app);
        let definition = {
            let screens = app.world().resource::<PackScreens>();
            screens.defs.get(0).unwrap().1.clone()
        };
        // Four of the ten are left by the burst, eight are kept of the frame's.
        let mut requests = app.world_mut().get_mut::<UiRequests>(player).unwrap();
        for option in [1, 0, 1, 0, 1, 0, 1, 0, 1, 0] {
            requests.push(way(option));
        }
        app.update();
        let lists = Lists::default();
        let on = OnScreen {
            definition: &definition,
            lists: &lists,
        };
        for option in [1, 0, 1, 0] {
            expected.give(on, 0, &InputValue::Choice(option));
        }
        for _ in 0..6 {
            expected.answer(&definition, 0, InputAnswer::TooFast);
        }
        assert_eq!(session(&app), expected);
        assert_eq!(counted(&app, player), (6, 0));

        app.world_mut().resource_mut::<Tick>().0 = 1_000;
        app.world_mut().entity_mut(player).insert(Dead::default());
        request(&mut app, player, way(1));
        expected.answer(&definition, 0, InputAnswer::Dead);
        assert_eq!(session(&app), expected);
        assert_eq!(counted(&app, player), (6, 1));
    }

    #[test]
    fn nothing_opens_without_an_inventory_screen() {
        let (mut app, player) = app();
        request(&mut app, player, UiRequest::OpenInventory);
        assert_eq!(open_screen(&app, player, 1), None);
        assert_eq!(counted(&app, player), (0, 1));
    }

    #[test]
    fn actions_past_the_frames_and_the_rates_limit_are_dropped() {
        let (mut app, player) = app();
        let select = SlotAction::SelectHotbar { slot: 2 };
        // Eight kept of twelve, five of them taken.
        ask(&mut app, player, &select, 12);
        app.update();
        assert_eq!(counted(&app, player), (4 + 3, 0));
        assert_eq!(
            app.world().get::<SelectedSlot>(player),
            Some(&SelectedSlot(2))
        );
        // Two tokens back after twenty ticks.
        app.world_mut().resource_mut::<Tick>().0 = 20;
        ask(&mut app, player, &select, 3);
        app.update();
        assert_eq!(counted(&app, player), (4 + 3 + 1, 0));
    }

    /// Each recipe asked for on an open screen is answered, done or not; a grid filled is not.
    #[test]
    fn what_becomes_of_a_recipe_is_told() {
        let (mut app, player) = app();
        app.insert_resource(InventoryLimits {
            slots: 36,
            ..InventoryLimits::default()
        });
        let shipped = game_content::test_support::shipped();
        let inventory = shipped.screens.number_of("mossholm_survival:inventory");
        app.insert_resource(PackScreens {
            defs: shipped.screens,
            inventory,
        });
        let recipes = game_content::test_support::shipped_recipes();
        let number = |name: &str| {
            let mut all = (0..=u16::MAX).zip(recipes.recipes());
            all.find(|(_, recipe)| recipe.name == format!("mossholm_survival:{name}"))
                .unwrap()
                .0
        };
        let (bench, pick) = (number("workbench"), number("wooden_pickaxe"));
        app.insert_resource(game_sim::Recipes(recipes));
        let planks = StoredStack {
            item: ItemId::new(2).unwrap(),
            name: "mossholm_survival:oak_planks".to_owned(),
            quantity: NonZeroU16::new(8).unwrap(),
            slot: 1,
            wear: 0,
            data: None,
            inside: Vec::new(),
        };
        let mut held = app.world_mut().get_mut::<Inventory>(player).unwrap();
        *held = Inventory::from_stored(vec![planks]);
        let fill = |recipe| SlotAction::FillGrid { recipe, times: 2 };
        let craft = |recipe| SlotAction::Craft {
            recipe,
            times: u16::MAX,
            to: None,
        };
        // Nobody to tell without a screen.
        request(&mut app, player, UiRequest::Slot(craft(bench)));
        request(&mut app, player, UiRequest::OpenInventory);
        let mut expected = app.world().get::<ScreenSession>(player).unwrap().clone();
        for action in [fill(bench), craft(bench), craft(bench), fill(pick)] {
            app.world_mut().resource_mut::<Tick>().0 += 100;
            request(&mut app, player, UiRequest::Slot(action));
        }
        expected.tell_made(bench, 2, Some(RecipeStop::Lacking));
        expected.tell_made(bench, 0, Some(RecipeStop::Changed));
        expected.tell_made(pick, 0, Some(RecipeStop::NotHere));
        assert_eq!(app.world().get::<ScreenSession>(player), Some(&expected));
    }

    /// A quick move goes by the groups of the screen the player has open: none, no move.
    #[test]
    fn a_quick_move_needs_an_open_screen_and_goes_to_its_other_group() {
        let (mut app, player) = app();
        app.insert_resource(InventoryLimits {
            slots: 36,
            ..InventoryLimits::default()
        });
        let screens = game_content::test_support::shipped().screens;
        let inventory = screens.number_of("mossholm_survival:inventory").unwrap();
        app.insert_resource(PackScreens {
            defs: screens,
            inventory: Some(inventory),
        });
        let held = app.world().get::<Inventory>(player).unwrap().clone();
        let quick = UiRequest::Slot(SlotAction::QuickMove {
            from: Seen {
                at: SlotRef {
                    container: Container::Player,
                    slot: 0,
                },
                item: ItemId::new(1).unwrap(),
                count: NonZeroU16::new(10).unwrap(),
                revision: held.revision(),
            },
        });
        request(&mut app, player, quick.clone());
        assert_eq!(app.world().get::<Inventory>(player), Some(&held));
        assert_eq!(counted(&app, player), (0, 1));

        request(&mut app, player, UiRequest::OpenInventory);
        request(&mut app, player, quick);
        // The first slot of the second group, after the nine of the first.
        let slots: Vec<u16> = app
            .world()
            .get::<Inventory>(player)
            .unwrap()
            .iter()
            .map(|(slot, _)| slot)
            .collect();
        assert_eq!(slots, [9]);
        assert_eq!(counted(&app, player), (0, 1));
    }

    /// `app()` with the shipped inventory screen, whose grid holds what is asked, given back as it closes.
    fn with_a_grid(stacks: &[(u16, u16)]) -> (App, Entity) {
        let (mut app, player) = app();
        let screens = game_content::test_support::shipped().screens;
        app.insert_resource(PackScreens {
            inventory: screens.number_of("mossholm_survival:inventory"),
            defs: screens,
        })
        .add_systems(Update, give_grids_back.after(apply_ui_requests));
        let stored = stacks.iter().map(|&(slot, quantity)| StoredStack {
            item: ItemId::new(u64::from(slot) + 1).unwrap(),
            name: "mossholm_survival:amethyst_block".to_owned(),
            quantity: NonZeroU16::new(quantity).unwrap(),
            slot,
            wear: 0,
            data: None,
            inside: Vec::new(),
        });
        let inventory = Inventory::from_stored(stored.collect());
        app.world_mut().entity_mut(player).insert(inventory);
        (app, player)
    }

    fn slots(app: &App, player: Entity) -> Vec<(u16, u16)> {
        let inventory = app.world().get::<Inventory>(player).unwrap();
        let stacks = inventory.iter();
        stacks
            .map(|(slot, held)| (slot, held.quantity.get()))
            .collect()
    }

    fn laid(app: &App, player: Entity, from: u16, to: u16) -> UiRequest {
        let inventory = app.world().get::<Inventory>(player).unwrap();
        let stack = inventory.get(from).unwrap();
        let at = |slot| SlotRef {
            container: Container::Player,
            slot,
        };
        UiRequest::Slot(SlotAction::Move {
            from: Seen {
                at: at(from),
                item: stack.item,
                count: stack.quantity,
                revision: inventory.revision(),
            },
            to: at(to),
            count: NonZeroU16::new(4).unwrap(),
        })
    }

    #[test]
    fn what_lies_in_a_grid_comes_back_when_its_screen_closes() {
        let (mut app, player) = with_a_grid(&[(0, 10)]);
        // No grid is open yet.
        let lay = laid(&app, player, 0, FIRST_GRID_SLOT);
        request(&mut app, player, lay.clone());
        assert_eq!(slots(&app, player), [(0, 10)]);
        request(&mut app, player, UiRequest::OpenInventory);
        request(&mut app, player, lay);
        app.update();
        assert_eq!(slots(&app, player), [(0, 6), (FIRST_GRID_SLOT, 4)]);
        request(&mut app, player, UiRequest::CloseScreen { session: 1 });
        assert_eq!(slots(&app, player), [(0, 10)]);
    }

    #[test]
    fn what_a_stop_left_in_a_grid_comes_back_with_the_player_and_before_another_opens() {
        let (mut app, player) = with_a_grid(&[(1, 2), (FIRST_GRID_SLOT + 80, 3)]);
        app.update();
        assert_eq!(slots(&app, player), [(1, 5)]);
        let (mut app, player) = with_a_grid(&[(1, 2), (FIRST_GRID_SLOT, 3)]);
        request(&mut app, player, UiRequest::OpenInventory);
        assert_eq!(slots(&app, player), [(1, 5)]);
    }

    /// Nothing can be thrown here, with no world: it is lost no more than anywhere else.
    #[test]
    fn what_has_nowhere_to_go_stays_until_it_has() {
        let shipped = ITEMS.id_of("mossholm_survival:amethyst_block").unwrap();
        let full = ITEMS.get(shipped).unwrap().max_stack;
        let mut stacks: Vec<(u16, u16)> = (0..9).map(|slot| (slot, full)).collect();
        stacks.push((FIRST_GRID_SLOT, 3));
        let (mut app, player) = with_a_grid(&stacks);
        app.update();
        assert_eq!(slots(&app, player), stacks);
        app.insert_resource(InventoryLimits {
            slots: 10,
            ..InventoryLimits::default()
        });
        app.update();
        assert_eq!(slots(&app, player).last(), Some(&(9, 3)));
    }

    /// What a closing grid has no room for flies out, and no player threw it: a script does not take it for a
    /// throw.
    #[test]
    fn what_a_closing_grid_throws_has_no_source() {
        let block = ITEMS.id_of("mossholm_survival:amethyst_block").unwrap();
        let full = ITEMS.get(block).unwrap().max_stack;
        let mut stacks: Vec<(u16, u16)> = (0..9).map(|slot| (slot, full)).collect();
        stacks.push((FIRST_GRID_SLOT, 3));
        let (mut app, player) = with_a_grid(&stacks);
        app.insert_resource(ItemIds::of(1000..u64::MAX))
            .insert_resource(crate::world::WorldClock::at(1000))
            .init_main::<Lying>()
            .init_resource::<crate::lying::LyingLimits>()
            .init_main::<LyingStacks>();
        let body = LyingBody::still(SubBlockPos::from_block(BlockPos::new(5, 0, 5)));
        let closes = move |mut items: ItemSystem<'_, '_>| {
            items.take_all_back(player, vec![FIRST_GRID_SLOT], Some(body));
            items.laid_past(player, FIRST_GRID_SLOT)
        };
        assert_eq!(
            app.world_mut().run_system_once(closes).unwrap(),
            Vec::<u16>::new()
        );
        let lying = app.world().main_state::<Lying>().unwrap();
        let sources: Vec<_> = (lying.in_chunk(BlockPos::new(5, 0, 5).chunk()))
            .map(|(_, id)| lying.get(id).unwrap().source)
            .collect();
        assert_eq!(sources, [None]);
    }

    #[test]
    fn nothing_moves_while_the_world_saves_nothing() {
        let (mut app, player) = app();
        let before = app.world().get::<Inventory>(player).unwrap().clone();
        app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
        let part = SlotAction::Move {
            from: Seen {
                at: SlotRef {
                    container: Container::Player,
                    slot: 0,
                },
                item: ItemId::new(1).unwrap(),
                count: NonZeroU16::new(10).unwrap(),
                revision: before.revision(),
            },
            to: SlotRef {
                container: Container::Player,
                slot: 1,
            },
            count: NonZeroU16::new(4).unwrap(),
        };
        ask(&mut app, player, &part, 1);
        app.update();
        assert_eq!(app.world().get::<Inventory>(player), Some(&before));
        assert_eq!(counted(&app, player), (0, 1));
        assert!(
            app.world()
                .resource::<ChunkSaves>()
                .pending_item_ops()
                .is_empty()
        );
    }
}
