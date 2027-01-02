use std::collections::HashMap;

use game_persistence::RealmId;

use super::*;

fn cell(x: i32) -> Cell {
    Cell {
        realm: RealmId::MAIN,
        x,
        z: 0,
    }
}

/// A tick: every player notes its cell, then `budget` crossings are handled (the player's
/// indexed cell becomes its cell).
fn tick(
    queue: &mut CrossingQueue<u32>,
    indexed: &mut HashMap<u32, Cell>,
    at: impl Fn(u32) -> Cell,
    budget: usize,
) {
    for (&player, &index) in indexed.iter() {
        queue.note(player, at(player), index);
    }
    for _ in 0..budget {
        let Some((player, cell)) = queue.next(|p| indexed.get(&p).copied()) else {
            break;
        };
        indexed.insert(player, cell);
    }
}

#[test]
fn oscillating_players_during_a_backlog_keep_one_entry_each() {
    // 50 players stepping back and forth across a border every tick, one crossing handled
    // per tick: a lasting backlog.
    let players = 50;
    let mut queue = CrossingQueue::default();
    let mut indexed: HashMap<u32, Cell> = (0..players).map(|p| (p, cell(0))).collect();
    for t in 0..2_000 {
        tick(
            &mut queue,
            &mut indexed,
            |p| cell(i32::from((t + p) % 2 == 0)),
            1,
        );
        assert!(
            queue.len() <= players as usize,
            "{} entries at tick {t}",
            queue.len()
        );
        assert!(queue.waiting() <= players as usize);
    }
}

#[test]
fn a_player_back_in_its_cell_is_skipped_without_using_the_budget() {
    let mut queue = CrossingQueue::default();
    let mut indexed: HashMap<u32, Cell> = [(1, cell(0)), (2, cell(0))].into();
    queue.note(1, cell(1), cell(0));
    queue.note(2, cell(1), cell(0));
    queue.note(1, cell(0), cell(0));
    // Player 1 is back: the one crossing handled is player 2's.
    let next = queue.next(|p| indexed.get(&p).copied());
    assert_eq!(next, Some((2, cell(1))));
    indexed.insert(2, cell(1));
    assert_eq!(queue.next(|p| indexed.get(&p).copied()), None);
    assert_eq!(queue.len(), 0);
}

#[test]
fn a_player_gone_while_queued_is_skipped_and_a_moving_one_keeps_its_latest_cell() {
    let mut queue = CrossingQueue::default();
    queue.note(1, cell(1), cell(0));
    queue.note(2, cell(1), cell(0));
    queue.note(2, cell(5), cell(0));
    queue.forget(1);
    assert_eq!(queue.waiting(), 1);
    assert_eq!(queue.next(|_| Some(cell(0))), Some((2, cell(5))));
    assert_eq!(queue.next(|_| Some(cell(0))), None);
}

#[test]
fn a_player_oscillating_while_its_turn_waits_has_one_entry() {
    // No crossing handled for a while (a backlog ahead of it): the player steps out of its
    // indexed cell and back, again and again.
    let mut queue = CrossingQueue::default();
    for t in 0..100 {
        let at = if t % 2 == 0 { cell(1) } else { cell(0) };
        queue.note(7_u32, at, cell(0));
        assert!(queue.len() <= 1, "{} entries after {t} steps", queue.len());
    }
    assert_eq!(queue.waiting(), 1);
}
