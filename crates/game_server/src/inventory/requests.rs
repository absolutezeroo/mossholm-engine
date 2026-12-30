//! What a player's client asked of its inventory and screens (ADR 0025 and 0071): queued by
//! the intent reader and applied the same tick, in the order asked, at a bounded rate.

use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::recipes::RecipeTable;
use game_content::screens::{MAX_SCREEN_INPUTS, MAX_SCREEN_NAMES, SlotHolder};
use game_persistence::ItemOwner;
use game_protocol::{
    Container, FIRST_GRID_SLOT, FIRST_WORN_SLOT, InputAnswer, InputValue, Seen, SlotAction, SlotRef,
};
use game_sim::{
    Bodies, BodyState, LyingBody, PlayModes, PlayerInput, PlayerMode, SimPos, Tick, VoxelWorld,
};
use game_voxel::{BlockPos, SubBlockPos};

use super::actions::{Made, OpenGrid, OpenScreen, Rejected};
use super::containers::{ContainerTold, Containers};
use super::moves;
use super::sync::Told;
use super::system::{Acted, ItemSystem, OpenContainer, Shown};
use super::worn::{LetsWear, WornJudge};
use super::{Inventory, Takes};
use crate::edit::{EditJudge, Judge, Moving};
use crate::gauges::Dead;
use crate::mechanisms::BlockWorks;
use crate::rate::Bucket;
use crate::screens::{Lists, PackScreens, ScreenDid, ScreenSession, ScreenUsed, Taken};
use crate::session::Placing;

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

/// What the client is told of `action` when it asks for a recipe: which one, and what became of it. Nothing of
/// a grid that was filled, which it sees.
fn told_of_recipe(action: &SlotAction, done: &Result<Acted, Rejected>) -> Option<(u16, Made)> {
    let (SlotAction::Craft { recipe, .. } | SlotAction::FillGrid { recipe, .. }) = action else {
        return None;
    };
    let made = match done {
        Ok(Acted::Made(made)) => *made,
        Ok(_) => return None,
        Err(why) => Made {
            times: 0,
            stop: Some(why.of_recipe()),
        },
    };
    Some((*recipe, made))
}

/// Where a player is and looks, for what it throws.
type Stands = (
    Option<&'static SimPos>,
    Option<&'static BodyState>,
    Option<&'static PlayerInput>,
    Has<Placing>,
    Option<&'static PlayerMode>,
);

/// How what a player throws leaves it, by the server's own position and view of it (ADR 0091). `None` where
/// nothing can lie: it is not placed yet, or its chunk is not loaded; and in a mode that throws nothing.
fn thrown(
    bodies: &Bodies,
    world: &VoxelWorld,
    modes: &PlayModes<'_>,
    (at, body, input, placing, mode): (
        Option<&SimPos>,
        Option<&BodyState>,
        Option<&PlayerInput>,
        bool,
        Option<&PlayerMode>,
    ),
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

/// Whether a judge refuses `action`, one that would change the `container` open or what `player` wears.
fn is_refused(
    items: &ItemSystem<'_, '_>,
    (player, action, screen): (Entity, &SlotAction, &OpenScreen),
    container: Option<Shown<'_>>,
    (edits, wears): (Option<&mut Box<dyn Judge>>, Option<&mut Box<dyn LetsWear>>),
    world: &mut VoxelWorld,
) -> bool {
    let unasked = edits.is_none() && wears.is_none();
    if unasked || matches!(action, SlotAction::SelectHotbar { .. }) {
        return false;
    }
    let Some(would) = items.would_move(player, action, screen, container) else {
        return false;
    };
    let at = container.and_then(|shown| match shown.owner {
        ItemOwner::Block(cell) => Some(cell),
        _ => None,
    });
    if let (Some(judge), Some(cell)) = (edits, at) {
        for change in &would.slots {
            let moving = Moving {
                player: would.player,
                at: cell,
                item: &change.item,
                count: change.count,
                slot: change.slot,
                put: change.put,
            };
            if !judge.lets_move(world, &moving) {
                return true;
            }
        }
    }
    wears.is_some_and(|judge| {
        !items.lets_wear(player, &would.worn, |wearing| {
            judge.lets_wear(world, wearing)
        })
    })
}

/// Tells whoever listens that a player pressed the action of that place, with what its inputs held then: one given
/// later in the same frame changes nothing of it.
fn press(
    commands: &mut Commands<'_, '_>,
    (player, session, screen): (Entity, &ScreenSession, u16),
    screens: &PackScreens,
    action: u8,
) {
    let inputs = (screens.defs.get(screen))
        .map(|(_, definition)| session.inputs(definition))
        .unwrap_or_default();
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
    mut items: ItemSystem<'_, '_>,
    mut containers: ResMut<'_, Containers>,
    // Who else is asked before a container changes or something is worn, and the world they read.
    mut judges: (Option<ResMut<'_, EditJudge>>, Option<ResMut<'_, WornJudge>>),
    mut world: Option<ResMut<'_, VoxelWorld>>,
    (screens, lists, works): (
        Res<'_, PackScreens>,
        Res<'_, Lists>,
        Option<Res<'_, BlockWorks>>,
    ),
    (limits, bodies): (Res<'_, SlotActionLimits>, Option<Res<'_, Bodies>>),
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
                    let recipes = items.recipes.as_deref().map(|recipes| &recipes.0);
                    let screen = OpenScreen {
                        catalogue: rules.catalogue,
                        ..open_screen(&session, &screens, recipes, works.as_deref())
                    };
                    let open = session.container().zip(
                        session
                            .current()
                            .and_then(|screen| screens.defs.get(screen))
                            .map(|(_, screen)| screen.slots_of(SlotHolder::Block)),
                    );
                    // What is inside the stack it opened, taken apart from it.
                    let mut holder = session.holder().and_then(|(number, slot, item)| {
                        let (_, shown) = screens.defs.get(session.current()?)?;
                        let slots = shown.slots_of(SlotHolder::Held);
                        Some((number, items.opened(player, (slot, item), slots)?))
                    });
                    // Asked of the mods before anything changes: one refusal keeps it all.
                    let kept = world.as_mut().is_some_and(|world| {
                        let container = open.and_then(|((number, cell), slots)| {
                            Some(Shown {
                                session: number,
                                owner: ItemOwner::Block(cell),
                                slots,
                                inventory: containers.get(cell)?,
                                takes: None,
                                per_slot: None,
                            })
                        });
                        let held = (holder.as_ref()).map(|(number, holder)| holder.shown(*number));
                        let judges = (
                            judges.0.as_mut().and_then(|judge| judge.0.as_mut()),
                            judges.1.as_mut().and_then(|judge| judge.0.as_mut()),
                        );
                        is_refused(
                            &items,
                            (player, action, &screen),
                            container.or(held),
                            judges,
                            world.bypass_change_detection(),
                        )
                    });
                    let before = open.and_then(|((_, cell), slots)| {
                        Some(moves::totals(containers.get(cell)?, slots))
                    });
                    let container = match open {
                        Some(((number, cell), slots)) => {
                            containers.get_mut(cell).map(|inventory| OpenContainer {
                                session: number,
                                owner: ItemOwner::Block(cell),
                                slots,
                                inventory,
                                takes: None,
                                per_slot: None,
                            })
                        }
                        None => (holder.as_mut()).map(|(number, holder)| holder.open(*number)),
                    };
                    let done = if kept {
                        Err(Rejected::Refused)
                    } else {
                        let thrown = (bodies.as_ref().zip(world.as_ref()))
                            .and_then(|(bodies, world)| thrown(bodies, world, &modes, stands));
                        items.act(player, action, &screen, container, thrown)
                    };
                    if let Some(((_, cell), slots)) = open
                        && let Some((before, now)) = before.zip(containers.get(cell))
                    {
                        let after = moves::totals(now, slots);
                        for (item, count, put) in moves::changes(&before, &after) {
                            commands.trigger(ContainerUsed {
                                player,
                                cell,
                                item,
                                count,
                                put,
                            });
                        }
                    }
                    if let Some((recipe, made)) = told_of_recipe(action, &done) {
                        session.tell_made(recipe, made.times, made.stop);
                    }
                    match done {
                        Ok(Acted::Selected(slot)) => {
                            selected.0 = slot;
                            true
                        }
                        Ok(Acted::Moved | Acted::Made(_)) => true,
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
                    let listed = session.screen(number).filter(|&screen| {
                        screens.defs.get(screen).is_some_and(|(_, screen)| {
                            // One that commits the player says to what.
                            usize::from(action) < screen.actions.len() && !screen.confirms(action)
                        })
                    });
                    if let Some(screen) = listed {
                        // What it held a moment ago may be gone since.
                        if let Some(on) = screens.on(screen, &lists) {
                            session.see_rows(on);
                        }
                        press(&mut commands, (player, &*session, screen), &screens, action);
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
                        if taken == Taken::New {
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
                    if let Some((screen, _)) = stood {
                        press(&mut commands, (player, &*session, screen), &screens, action);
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
/// the player; what may not lie there stays, and is tried again at each tick.
pub(super) fn give_grids_back(
    mut players: Query<'_, '_, (Entity, &mut ScreenSession, Stands), With<Inventory>>,
    mut items: ItemSystem<'_, '_>,
    screens: Res<'_, PackScreens>,
    (bodies, world): (Option<Res<'_, Bodies>>, Option<Res<'_, VoxelWorld>>),
    modes: PlayModes<'_>,
) {
    for (player, mut session, stands) in &mut players {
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
        let thrown = (bodies.as_ref().zip(world.as_ref()))
            .and_then(|(bodies, world)| thrown(bodies, world, &modes, stands));
        items.take_all_back(player, strays, thrown);
        if items.laid_past(player, FIRST_GRID_SLOT).is_empty() {
            session.settle();
        }
    }
}

/// Gives back at once all that lies in a player's grid, the one open included.
#[derive(SystemParam)]
pub(crate) struct GridsBack<'w, 's> {
    stands: Query<'w, 's, Stands>,
    bodies: Option<Res<'w, Bodies>>,
    modes: PlayModes<'w>,
}

impl GridsBack<'_, '_> {
    /// As [`give_grids_back`], for `player` alone; without a `world`, nothing is thrown.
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
        let thrown = (self.bodies.as_ref().zip(world)).and_then(|(bodies, world)| {
            thrown(bodies, world, &self.modes, self.stands.get(player).ok()?)
        });
        items.take_all_back(player, strays, thrown);
    }
}

impl ItemSystem<'_, '_> {
    /// [`Self::take_back`] of each of `strays`.
    fn take_all_back(&mut self, player: Entity, strays: Vec<u16>, thrown: Option<LyingBody>) {
        for slot in strays {
            if !self.take_back(player, slot, thrown) {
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

    /// What lies in the slot `slot` of a grid goes to the inventory of `player`, and what is left of it flies
    /// as `thrown` says. Whether nothing stays there.
    fn take_back(&mut self, player: Entity, slot: u16, thrown: Option<LyingBody>) -> bool {
        let screen = OpenScreen {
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
        };
        let seen = |items: &Self| {
            let (_, inventory) = items.players.get(player).ok()?;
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
        };
        if let Some(from) = seen(self) {
            let back = SlotAction::QuickMove { from };
            // Refused when nothing of it has room.
            let _ = self.act(player, &back, &screen, None, None);
        }
        if let Some(from) = seen(self) {
            let count = from.count;
            let rest = SlotAction::Drop { from, count };
            // Refused where nothing may lie: it stays, and is tried again.
            let _ = self.act(player, &rest, &screen, None, thrown);
        }
        seen(self).is_none()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;
    use std::sync::LazyLock;

    use game_content::items::ItemRegistry;
    use game_persistence::{PlayerSession, StoredStack};
    use game_protocol::{Container, ItemId, PlayerId, RecipeStop, Seen, SlotRef};
    use game_sim::Items;

    use super::super::{Inventory, InventoryLimits, ItemIds};
    use super::*;
    use crate::screens::OnScreen;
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
            .init_resource::<Containers>()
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
            inputs: vec![InputValue::Choice(option)],
        };
        let entered = ScreenDid::Entered {
            input: 0,
            value: InputValue::Choice(1),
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
