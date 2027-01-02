//! What is asked before a stack is picked up: of whom, how often, and that a refusal leaves it where it lies.

use crate::realm::{MainState as _, RealmBlocks};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use game_voxel::{BlockId, BlockPos};

use super::super::tests::{
    BLOCK, HERE, OTHER, U, deadly, game, held, join, lying, recorded, still, throw, ticks,
};
use super::super::tests::{BLOCKS, TAKEN_AFTER, TAKEN_BACK_AFTER, packs_say};
use super::*;
use crate::gauges::Dead;
use crate::inventory::GroundView;
use crate::inventory::asked::{Crafting, StackJudge, Throwing};

/// Who is asked: the player, how many of the stack, and whether it was refused to them already.
type Asked = (u32, u32, bool);

#[derive(Clone, Default)]
struct Keeper {
    /// The players nothing is given to.
    refuses: Arc<Mutex<BTreeSet<u32>>>,
    /// How many questions it has left; for ever without a number.
    left: Arc<Mutex<Option<usize>>>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl LetsHandle for Keeper {
    fn lets_craft(&mut self, _: &mut VoxelWorld, _: &Crafting<'_>) -> bool {
        unreachable!("nothing is made here")
    }

    fn lets_throw(&mut self, _: &mut VoxelWorld, _: &Throwing<'_>) -> Answer {
        unreachable!("no action is asked here")
    }

    fn decides_picking_up(&self) -> bool {
        true
    }

    fn lets_pick_up(
        &mut self,
        world: &mut VoxelWorld,
        ground: &mut GroundView,
        picking: &PickingUp<'_>,
    ) -> Answer {
        if let Some(left) = self.left.lock().unwrap().as_mut() {
            let Some(less) = left.checked_sub(1) else {
                return Answer::NotAsked;
            };
            *left = less;
        }
        let PickingUp { who, what, again } = *picking;
        // All there is to read is lent.
        assert!(world.chunk(HERE).is_some());
        let there = ground.stack(what.id.0).unwrap();
        assert_eq!((there.item, there.cell), (what.item.as_str(), what.cell));
        assert!(u32::from(there.count) >= what.count);
        let player = who.player.get();
        self.asked.lock().unwrap().push((player, what.count, again));
        if self.refuses.lock().unwrap().contains(&player) {
            Answer::Refuses
        } else {
            Answer::Lets
        }
    }
}

/// [`game`] with a judge that refuses everything to `refuses`.
fn kept(refuses: &[u32]) -> (App, Keeper) {
    keeping(game(), refuses)
}

fn keeping(mut app: App, refuses: &[u32]) -> (App, Keeper) {
    let keeper = Keeper::default();
    keeper.refuses.lock().unwrap().extend(refuses);
    let judge = Box::new(keeper.clone());
    app.insert_resource(StackJudge(Some(judge)));
    (app, keeper)
}

fn taken(keeper: &Keeper) -> Vec<Asked> {
    std::mem::take(&mut *keeper.asked.lock().unwrap())
}

#[test]
fn one_refused_stays_and_is_asked_about_again_after_a_while() {
    let (mut app, keeper) = kept(&[1]);
    let player = join(&mut app, 1, 5 * U, &[]);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    let before = recorded(&app).len();
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(taken(&keeper), [(1, 9, false)]);
    ticks(&mut app, ASKED_AGAIN_AFTER - 1);
    assert_eq!(taken(&keeper), [], "not at every tick");
    ticks(&mut app, 1);
    assert_eq!(taken(&keeper), [(1, 9, true)]);
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 9)]);
    assert_eq!((held(&app, player), recorded(&app).len()), (vec![], before));
    // Allowed from now on: it comes the next time it is asked about.
    keeper.refuses.lock().unwrap().clear();
    ticks(&mut app, ASKED_AGAIN_AFTER);
    assert_eq!(taken(&keeper), [(1, 9, true)]);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 9)]);
    assert_eq!(lying(&app), []);
}

/// It is kept for whoever may have it, not for whoever stands on it.
#[test]
fn one_refused_to_the_nearest_goes_to_the_next() {
    let (mut app, keeper) = kept(&[1]);
    let thrower = join(&mut app, 9, 20 * U, &[(0, BLOCK, 5)]);
    let near = join(&mut app, 1, 5 * U, &[]);
    let far = join(&mut app, 2, 6 * U, &[]);
    throw(&mut app, thrower, (0, 5), still(5 * U)).unwrap();
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(taken(&keeper), [(1, 5, false), (2, 5, false)]);
    assert_eq!(held(&app, near), []);
    assert_eq!(held(&app, far), [(0, BLOCK.to_owned(), 5)]);
}

/// Asked with as many as would be taken, and not at all for what has no room.
#[test]
fn only_what_has_room_is_asked_about() {
    let (mut app, keeper) = kept(&[]);
    let full = [(0, OTHER, 1), (1, BLOCK, 95), (2, OTHER, 1)];
    let player = join(&mut app, 1, 5 * U, &full);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    ticks(&mut app, TAKEN_AFTER + 40);
    assert_eq!(taken(&keeper), [(1, 4, false)]);
    assert_eq!(held(&app, player).get(1), Some(&(1, BLOCK.to_owned(), 99)));
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 5)]);
}

/// A heap is asked about in turns: no tick has more questions than its share, and none of the heap is forgotten.
#[test]
fn a_heap_is_asked_about_over_several_ticks() {
    let (mut app, keeper) = kept(&[1]);
    join(&mut app, 1, 5 * U, &[]);
    let more = u16::try_from(MOST_ASKED).unwrap() + 6;
    // Full ones: none joins another.
    let stacks: Vec<(u16, &str, u16)> = (0..more).map(|slot| (slot, BLOCK, 99)).collect();
    // Its number keeps their ids apart from those of the first player.
    let thrower = join(&mut app, 100, 20 * U, &stacks);
    for slot in 0..more {
        throw(&mut app, thrower, (slot, 99), still(5 * U)).unwrap();
    }
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(taken(&keeper).len(), MOST_ASKED);
    ticks(&mut app, 1);
    assert_eq!(taken(&keeper).len(), 6);
    ticks(&mut app, 1);
    assert_eq!(taken(&keeper), []);
    assert_eq!(lying(&app).len(), usize::from(more));
}

/// One in reach from afar is asked about once nothing hides it: scripts hear of those alone that would be taken.
#[test]
fn what_lies_behind_a_wall_is_not_asked_about() {
    let stone = BLOCKS.id_of("mossholm_survival:stone").unwrap();
    let wall = [(0, 15), (0, 16), (1, 15), (1, 16)].map(|(y, z)| BlockPos::new(6, y, z));
    let (mut app, keeper) = kept(&[]);
    packs_say(&mut app, "(taken_within: Some(4))");
    for pos in wall {
        (app.world_mut().main_state_mut::<RealmBlocks>().unwrap()).set_block(pos, stone);
    }
    let player = join(&mut app, 1, 5 * U, &[]);
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(8 * U)).unwrap();
    ticks(&mut app, TAKEN_AFTER + 40);
    assert_eq!((taken(&keeper), held(&app, player)), (vec![], vec![]));
    for pos in wall {
        (app.world_mut().main_state_mut::<RealmBlocks>().unwrap()).set_block(pos, BlockId::AIR);
    }
    ticks(&mut app, 40);
    assert_eq!(taken(&keeper), [(1, 9, false)]);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 9)]);
}

/// A tick with nothing left to ask with refuses nothing: what was not asked about is at the next, for the first time.
#[test]
fn what_could_not_be_asked_about_is_no_refusal() {
    let (mut app, keeper) = kept(&[]);
    let player = join(&mut app, 1, 5 * U, &[]);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9), (1, OTHER, 1)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    throw(&mut app, thrower, (1, 1), still(5 * U)).unwrap();
    *keeper.left.lock().unwrap() = Some(0);
    ticks(&mut app, TAKEN_AFTER + 3);
    assert_eq!((taken(&keeper), lying(&app).len()), (vec![], 2));
    *keeper.left.lock().unwrap() = Some(1);
    ticks(&mut app, 1);
    assert_eq!((taken(&keeper).len(), lying(&app).len()), (1, 1));
    *keeper.left.lock().unwrap() = None;
    ticks(&mut app, 1);
    let last = taken(&keeper);
    assert!(matches!(last[..], [(1, _, false)]), "{last:?}");
    assert_eq!(held(&app, player).len(), 2);
}

/// What it threw and may not have back waits for others; and once it leaves, nobody is asked for it.
#[test]
fn a_player_that_leaves_is_asked_about_no_more() {
    let (mut app, keeper) = kept(&[1]);
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, player, (0, 9), still(5 * U)).unwrap();
    ticks(&mut app, TAKEN_BACK_AFTER);
    assert_eq!(taken(&keeper), [(1, 9, false)]);
    app.world_mut().entity_mut(player).despawn();
    ticks(&mut app, 2 * ASKED_AGAIN_AFTER);
    assert_eq!(taken(&keeper), []);
    let other = join(&mut app, 2, 5 * U, &[]);
    ticks(&mut app, 1);
    assert_eq!(taken(&keeper), [(2, 9, false)]);
    assert_eq!(held(&app, other), [(0, BLOCK.to_owned(), 9)]);
}

/// Nobody is asked whether a death may leave what it leaves; whoever picks it up is, as for any other.
#[test]
fn what_a_death_leaves_is_asked_about_as_it_is_picked_up_alone() {
    let (mut app, keeper) = keeping(deadly(), &[2]);
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9)]);
    ticks(&mut app, 3);
    app.world_mut().entity_mut(player).insert(Dead::default());
    ticks(&mut app, 1);
    assert_eq!(held(&app, player), []);
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 9)]);
    join(&mut app, 2, 5 * U, &[]);
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(taken(&keeper), [(2, 9, false)]);
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 9)]);
}
