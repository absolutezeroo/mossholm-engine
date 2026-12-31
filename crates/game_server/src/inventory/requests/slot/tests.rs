//! What a player makes and throws, asked before it is done: once for all that one action makes, and a refusal leaves
//! every stack where it was.

use std::num::NonZeroU16;
use std::sync::{Arc, Mutex};

use game_content::test_support as packs;
use game_persistence::{PlayerSession, StoredStack};
use game_protocol::{
    Container, FIRST_GRID_SLOT, ItemId, MoveInput, PlayerId, RecipeStop, Seen, SlotRef,
};
use game_sim::{Items, PlayerInput, Recipes, SimPos, Tick};
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};

use super::super::super::asked::{LetsHandle, PickingUp};
use super::super::super::lying::LyingStacks;
use super::super::super::{GroundView, Inventory, InventoryLimits, ItemIds};
use super::super::{SlotActionLimits, UiRequest, UiRequests, apply_ui_requests};
use super::*;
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

    fn lets_throw(&mut self, _: &mut VoxelWorld, throwing: &Throwing<'_>) -> bool {
        let Throwing {
            from, item, count, ..
        } = *throwing;
        self.answer(format!("throw {item} {count} {from:?}"))
    }

    fn decides_picking_up(&self) -> bool {
        false
    }

    fn lets_pick_up(&mut self, _: &mut VoxelWorld, _: &mut GroundView, _: &PickingUp<'_>) -> bool {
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
        .insert_resource(world)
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
        .init_resource::<Containers>()
        .init_resource::<Lying>()
        .init_resource::<LyingLimits>()
        .init_resource::<LyingStacks>()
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
    assert!(game.app.world().resource::<LyingStacks>().is_empty());

    game.keeper.refuses.lock().unwrap().clear();
    game.throw(0, 3);
    assert_eq!(game.keeper.taken().len(), 1);
    assert_eq!(game.stacks(), [(0, LOG.to_owned(), 5)]);
    assert!(!game.app.world().resource::<LyingStacks>().is_empty());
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
