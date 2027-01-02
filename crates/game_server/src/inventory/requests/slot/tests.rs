//! What a player makes and throws, and what a grid throws as it closes, asked before it is done: once for all that one
//! action makes, and a refusal leaves every stack where it was.

use crate::realm::{MainState as _, RealmBlocks};
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex};

use game_content::test_support as packs;
use game_persistence::{PlayerSession, StoredStack};
use game_protocol::{
    Container, FIRST_GRID_SLOT, ItemId, MoveInput, PlayerId, RecipeStop, Seen, SlotRef,
};
use game_sim::VoxelWorld;
use game_sim::{Items, PlayerInput, Recipes, SimPos, Tick};
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};

use super::super::super::asked::{Answer, LetsHandle, PickingUp};
use super::super::super::lying::LyingStacks;
use super::super::super::{GroundView, Inventory, InventoryLimits, ItemIds};
use super::super::{
    KEPT_IN_TICKS, SlotActionLimits, UiRequest, UiRequests, apply_ui_requests, give_grids_back,
};
use super::*;
use crate::gauges::Dead;
use crate::lying::{Lying, LyingLimits};
use crate::screens::Lists;
use crate::session::SessionPlayer;
use crate::world::{ChunkSaves, WorldClock};

const LOG: &str = "mossholm_survival:oak_log";
const PLANKS: &str = "mossholm_survival:oak_planks";

/// What was asked, as text; and what is refused, by how it begins.
#[derive(Clone, Default)]
struct Keeper {
    refuses: Arc<Mutex<Vec<&'static str>>>,
    /// It has nothing left to be asked with.
    spent: Arc<Mutex<bool>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Keeper {
    fn answer(&self, asked: String) -> bool {
        let refuses = self.refuses.lock().unwrap();
        let lets = !refuses.iter().any(|begins| asked.starts_with(begins));
        self.asked.lock().unwrap().push(asked);
        lets
    }

    fn taken(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

impl LetsHandle for Keeper {
    fn lets_craft(&mut self, _: &mut VoxelWorld, crafting: &Crafting<'_>) -> bool {
        // As it is before anything is done.
        assert!(crafting.inventory.get(FIRST_GRID_SLOT).is_some());
        self.answer(format!("make {} {}", crafting.recipe, crafting.times))
    }

    fn lets_throw(&mut self, _: &mut VoxelWorld, throwing: &Throwing<'_>) -> Answer {
        if *self.spent.lock().unwrap() {
            return Answer::NotAsked;
        }
        let Throwing {
            from, item, count, ..
        } = *throwing;
        let again = if throwing.again { " again" } else { "" };
        if self.answer(format!("throw {item} {count} {from:?}{again}")) {
            Answer::Lets
        } else {
            Answer::Refuses
        }
    }

    fn decides_picking_up(&self) -> bool {
        false
    }

    fn lets_pick_up(
        &mut self,
        _: &mut VoxelWorld,
        _: &mut GroundView,
        _: &PickingUp<'_>,
    ) -> Answer {
        unreachable!("nothing is picked up here")
    }
}

struct Game {
    app: App,
    player: Entity,
    keeper: Keeper,
}

/// A player in a loaded chunk with 8 of [`LOG`] in its first slot, its inventory's screen open.
fn game() -> Game {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let shipped = packs::shipped();
    let inventory = shipped.screens.number_of("mossholm_survival:inventory");
    let keeper = Keeper::default();
    let mut app = App::new();
    app.insert_resource(Items(shipped.items))
        .insert_resource(Recipes(packs::shipped_recipes()))
        .insert_resource(PackScreens {
            defs: shipped.screens,
            inventory,
        })
        .insert_main(RealmBlocks(world))
        .insert_resource(ItemIds::default())
        .insert_resource(InventoryLimits {
            slots: 36,
            ..InventoryLimits::default()
        })
        .insert_resource(SlotActionLimits {
            burst: 100,
            refill_ticks: 1,
        })
        .insert_resource(WorldClock::at(1000))
        .insert_resource(StackJudge(Some(Box::new(keeper.clone()))))
        .init_resource::<Bodies>()
        .init_resource::<ChunkSaves>()
        .init_resource::<Tick>()
        .init_resource::<Lists>()
        .init_main::<Containers>()
        .init_main::<Lying>()
        .init_resource::<LyingLimits>()
        .init_main::<LyingStacks>()
        .add_systems(Update, apply_ui_requests);
    let session = SessionPlayer {
        player: PlayerId::new(1).unwrap(),
        session: PlayerSession::FIRST,
    };
    let held = Inventory::from_stored(vec![StoredStack {
        item: ItemId::new(1 << 40).unwrap(),
        name: LOG.to_owned(),
        quantity: NonZeroU16::new(8).unwrap(),
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }]);
    let middle = 16 * SUB_BLOCK_UNITS;
    let at = SimPos(SubBlockPos::new(middle, middle, middle));
    let looks = PlayerInput(MoveInput::default());
    let player = app.world_mut().spawn((session, held, at, looks)).id();
    let mut game = Game {
        app,
        player,
        keeper,
    };
    game.request(UiRequest::OpenInventory);
    game
}

impl Game {
    fn request(&mut self, request: UiRequest) {
        let mut requests = (self.app.world_mut())
            .get_mut::<UiRequests>(self.player)
            .unwrap();
        requests.push(request);
        self.app.update();
    }

    fn held(&self) -> &Inventory {
        self.app.world().get::<Inventory>(self.player).unwrap()
    }

    /// `(slot, item, how many)` of all it holds.
    fn stacks(&self) -> Vec<(u16, String, u16)> {
        let all = self.held().all();
        all.map(|(slot, held)| (slot, held.name.clone(), held.quantity.get()))
            .collect()
    }

    fn recorded(&self) -> usize {
        let saves = self.app.world().resource::<ChunkSaves>();
        saves.pending_item_ops().len()
    }

    fn refused(&self) -> u32 {
        let requests = self.app.world().get::<UiRequests>(self.player);
        requests.unwrap().refused
    }

    /// The number of the recipe of [`PLANKS`].
    fn planks(&self) -> u16 {
        let recipes = self.app.world().resource::<Recipes>();
        let mut all = (0..=u16::MAX).zip(recipes.0.recipes());
        all.find(|(_, recipe)| recipe.name == PLANKS).unwrap().0
    }

    fn throw(&mut self, slot: u16, count: u16) {
        let held = self.held();
        let there = held.get(slot).unwrap();
        let from = Seen {
            at: SlotRef {
                container: Container::Player,
                slot,
            },
            item: there.item,
            count: there.quantity,
            revision: held.revision(),
        };
        let count = NonZeroU16::new(count).unwrap();
        self.request(UiRequest::Slot(SlotAction::Drop { from, count }));
    }
}

/// Asked once for the eight made at once, not as the grid is filled; refused, the grid keeps all it holds, and its
/// player is told why nothing came.
#[test]
fn a_recipe_is_asked_about_once_for_all_that_is_made_of_it() {
    let mut game = game();
    let recipe = game.planks();
    game.request(UiRequest::Slot(SlotAction::FillGrid { recipe, times: 8 }));
    assert_eq!(game.keeper.taken(), Vec::<String>::new());
    let (before, recorded) = (game.stacks(), game.recorded());
    assert!(before.iter().all(|&(slot, ..)| slot >= FIRST_GRID_SLOT));

    game.keeper.refuses.lock().unwrap().push("make");
    let craft = UiRequest::Slot(SlotAction::Craft {
        recipe,
        times: u16::MAX,
        to: None,
    });
    let mut expected = (game.app.world())
        .get::<ScreenSession>(game.player)
        .unwrap()
        .clone();
    game.request(craft.clone());
    assert_eq!(game.keeper.taken(), [format!("make {PLANKS} 8")]);
    assert_eq!((game.stacks(), game.recorded()), (before, recorded));
    assert_eq!(game.refused(), 1);
    expected.tell_made(recipe, 0, Some(RecipeStop::Refused));
    let session = game.app.world().get::<ScreenSession>(game.player);
    assert_eq!(session, Some(&expected));

    game.keeper.refuses.lock().unwrap().clear();
    game.request(craft.clone());
    assert_eq!(game.keeper.taken(), [format!("make {PLANKS} 8")]);
    let made: u16 = game.stacks().iter().map(|&(.., count)| count).sum();
    assert_eq!(made, 32);
    // Nothing is left to make any of: there is nothing to ask.
    game.request(craft);
    assert_eq!(game.keeper.taken(), Vec::<String>::new());
}

#[test]
fn what_is_thrown_is_asked_about_and_stays_when_it_is_refused() {
    let mut game = game();
    game.keeper.refuses.lock().unwrap().push("throw");
    let before = (game.stacks(), game.recorded());
    game.throw(0, 3);
    assert_eq!(game.keeper.taken(), [format!("throw {LOG} 3 Some(0)")]);
    assert_eq!((game.stacks(), game.recorded()), before);
    assert!(
        game.app
            .world()
            .main_state::<LyingStacks>()
            .unwrap()
            .is_empty()
    );

    game.keeper.refuses.lock().unwrap().clear();
    game.throw(0, 3);
    assert_eq!(game.keeper.taken().len(), 1);
    assert_eq!(game.stacks(), [(0, LOG.to_owned(), 5)]);
    assert!(
        !game
            .app
            .world()
            .main_state::<LyingStacks>()
            .unwrap()
            .is_empty()
    );
}

/// [`game`] with its screen closed, its one slot full, and 3 of [`LOG`] in the grid that closed.
fn closed_on_a_full_inventory() -> Game {
    let mut game = game();
    game.request(UiRequest::CloseScreen { session: 1 });
    let stored = [(0, PLANKS, 1 << 41, 1), (FIRST_GRID_SLOT, LOG, 1 << 40, 3)];
    let stored = stored.map(|(slot, name, item, quantity)| StoredStack {
        item: ItemId::new(item).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    });
    let held = Inventory::from_stored(stored.to_vec());
    (game.app.world_mut().entity_mut(game.player)).insert(held);
    game.app
        .insert_resource(InventoryLimits {
            slots: 1,
            ..InventoryLimits::default()
        })
        .add_systems(Update, give_grids_back.after(apply_ui_requests));
    game
}

impl Game {
    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            let now = self.app.world().resource::<Tick>().0;
            self.app.insert_resource(Tick(now + 1));
            self.app.update();
        }
    }

    fn laid(&self) -> Option<u16> {
        let held = self.held().get(FIRST_GRID_SLOT)?;
        Some(held.quantity.get())
    }

    fn lies(&self) -> bool {
        !self
            .app
            .world()
            .main_state::<LyingStacks>()
            .unwrap()
            .is_empty()
    }
}

/// Refused, what a closing grid has no room for stays in it, as where nothing may lie: neither lost nor thrown, and
/// not asked about at every tick.
#[test]
fn what_a_closing_grid_would_throw_is_asked_about() {
    let mut game = closed_on_a_full_inventory();
    game.keeper.refuses.lock().unwrap().push("throw");
    let before = (game.stacks(), game.recorded());
    let question = format!("throw {LOG} 3 Some({FIRST_GRID_SLOT})");
    game.ticks(1);
    assert_eq!(game.keeper.taken(), [question.as_str()]);
    game.ticks(KEPT_IN_TICKS - 1);
    assert_eq!(game.keeper.taken(), Vec::<String>::new());
    game.ticks(1);
    assert_eq!(game.keeper.taken(), [format!("{question} again")]);
    assert_eq!((game.stacks(), game.recorded()), before);
    assert!(!game.lies());

    // Allowed from now on, it goes the next time it is asked about.
    game.keeper.refuses.lock().unwrap().clear();
    game.ticks(KEPT_IN_TICKS);
    assert_eq!(game.keeper.taken().len(), 1);
    assert_eq!(game.laid(), None);
    assert!(game.lies());
}

/// The player is not locked: whatever makes room brings it back, without a question.
#[test]
fn what_was_refused_comes_back_from_the_grid_once_there_is_room() {
    let mut game = closed_on_a_full_inventory();
    game.keeper.refuses.lock().unwrap().push("throw");
    game.ticks(1);
    assert_eq!(game.laid(), Some(3));
    game.app.insert_resource(InventoryLimits {
        slots: 2,
        ..InventoryLimits::default()
    });
    game.ticks(1);
    let expected = [(0, PLANKS.to_owned(), 1), (1, LOG.to_owned(), 3)];
    assert_eq!(game.stacks(), expected);
    assert_eq!(game.keeper.taken().len(), 1);
}

/// A tick with nothing left to ask with is no refusal: it is asked at the next, as for the first time.
#[test]
fn what_could_not_be_asked_about_waits_for_the_next_tick() {
    let mut game = closed_on_a_full_inventory();
    *game.keeper.spent.lock().unwrap() = true;
    game.ticks(3);
    assert_eq!((game.laid(), game.lies()), (Some(3), false));
    *game.keeper.spent.lock().unwrap() = false;
    game.ticks(1);
    let question = format!("throw {LOG} 3 Some({FIRST_GRID_SLOT})");
    assert_eq!(game.keeper.taken(), [question]);
    assert_eq!((game.laid(), game.lies()), (None, true));
}

/// What a dead player held is left anyway: nobody is asked, and nothing stays behind.
#[test]
fn the_grid_of_the_dead_is_not_asked_about() {
    let mut game = closed_on_a_full_inventory();
    game.keeper.refuses.lock().unwrap().push("throw");
    (game.app.world_mut().entity_mut(game.player)).insert(Dead::default());
    game.ticks(1);
    assert_eq!(game.keeper.taken(), Vec::<String>::new());
    assert_eq!((game.laid(), game.lies()), (None, true));
}

/// Where nothing can lie nothing is thrown, and a request that is wrong does nothing: nobody is asked.
#[test]
fn what_would_not_be_thrown_is_not_asked_about() {
    let mut game = game();
    game.throw(0, 9);
    let above = SubBlockPos::new(0, 64 * SUB_BLOCK_UNITS, 0);
    let mut player = game.app.world_mut().entity_mut(game.player);
    player.insert(SimPos(above));
    game.throw(0, 3);
    assert_eq!(game.keeper.taken(), Vec::<String>::new());
    assert_eq!(game.stacks(), [(0, LOG.to_owned(), 8)]);
    assert_eq!(game.refused(), 2);
}
