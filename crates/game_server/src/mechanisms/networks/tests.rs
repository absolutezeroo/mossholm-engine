use std::sync::Arc;

use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, Face};

use super::{MEMBERS_READ, NetworkRules, Networks, Offering, bit};

/// A cable of every face, another block of every face, one of up and down only.
const CABLE: BlockId = BlockId(1);
const PUMP: BlockId = BlockId(2);
const PIPE: BlockId = BlockId(3);
const KIND: &str = "ns:power";

fn networks() -> Networks {
    let offering = |block: u16, sides: u8| {
        Some(Offering {
            block: BlockType(block),
            kinds: vec![(0, sides)],
        })
    };
    let rules = NetworkRules {
        kinds: vec![KIND.to_owned()],
        of: vec![
            None,
            offering(1, 0b11_1111),
            offering(2, 0b11_1111),
            offering(3, bit(Face::PosY) | bit(Face::NegY)),
        ],
    };
    let networks = Networks::default();
    networks.follow(&Arc::new(rules));
    networks
}

fn at(x: i32, z: i32) -> BlockPos {
    BlockPos::new(x, 0, z)
}

fn put(networks: &Networks, cells: impl IntoIterator<Item = BlockPos>, block: BlockId) {
    networks.set(cells.into_iter().map(|pos| (pos, Some(block))));
}

fn take(networks: &Networks, cells: impl IntoIterator<Item = BlockPos>) {
    networks.set(cells.into_iter().map(|pos| (pos, None)));
}

fn changed(networks: &Networks) -> Vec<u32> {
    let changed = networks.take_changed();
    changed.iter().map(|one| one.network).collect()
}

fn number(networks: &Networks, pos: BlockPos) -> u32 {
    networks.at(pos, KIND).expect("the block is in a network")
}

#[test]
fn blocks_against_each_other_are_one_network_and_the_largest_keeps_its_number() {
    let networks = networks();
    put(&networks, [at(0, 0), at(1, 0)], CABLE);
    put(&networks, [at(3, 0)], CABLE);
    let (large, small) = (number(&networks, at(0, 0)), number(&networks, at(3, 0)));
    assert_ne!(large, small);
    put(&networks, [at(2, 0)], PUMP);
    for x in 0..4 {
        assert_eq!(number(&networks, at(x, 0)), large);
    }
    assert_eq!(networks.count(large, None), 4);
    assert_eq!(networks.count(large, Some(BlockType(2))), 1);
    assert_eq!(networks.count(small, None), 0);
    assert_eq!(changed(&networks), [large]);
    assert_eq!(networks.at(at(0, 0), "ns:other"), None);
}

#[test]
fn a_face_not_offered_joins_nothing() {
    let networks = networks();
    put(&networks, [at(0, 0)], PIPE);
    put(&networks, [at(1, 0)], CABLE);
    assert_ne!(number(&networks, at(0, 0)), number(&networks, at(1, 0)));
    put(&networks, [BlockPos::new(0, 1, 0)], PIPE);
    assert_eq!(
        number(&networks, at(0, 0)),
        number(&networks, BlockPos::new(0, 1, 0))
    );
}

#[test]
fn a_cut_leaves_the_number_to_the_largest_piece() {
    // Whichever side is walked first is the longer one.
    for (short, long) in [(-1, 6), (1, -6)] {
        let networks = networks();
        let line = |from: i32, to: i32| (from.min(to)..=from.max(to)).map(|x| at(x, 0));
        put(&networks, line(short, long), CABLE);
        let whole = number(&networks, at(0, 0));
        take(&networks, [at(0, 0)]);
        let kept = number(&networks, at(long, 0));
        let cut = number(&networks, at(short, 0));
        assert_eq!(kept, whole);
        assert_ne!(cut, whole);
        assert_eq!(networks.count(kept, None), 6);
        assert_eq!(networks.count(cut, None), 1);
        assert_eq!(changed(&networks), [whole, cut]);
    }
}

#[test]
fn a_loop_cut_once_stays_one_and_twice_is_two() {
    let networks = networks();
    let ring: Vec<BlockPos> = (0..4)
        .flat_map(|step| [at(step, 0), at(4, step), at(4 - step, 4), at(0, 4 - step)])
        .collect();
    put(&networks, ring.iter().copied(), CABLE);
    let whole = number(&networks, at(0, 0));
    take(&networks, [at(2, 0)]);
    assert_eq!(number(&networks, at(1, 0)), whole);
    assert_eq!(number(&networks, at(3, 0)), whole);
    assert_eq!(networks.count(whole, None), 15);
    take(&networks, [at(2, 4)]);
    assert_ne!(number(&networks, at(1, 0)), number(&networks, at(3, 0)));
}

/// A whole chunk going is one change: every piece it leaves is found.
#[test]
fn many_blocks_gone_at_once_leave_each_piece_its_network() {
    let networks = networks();
    put(&networks, (0..20).map(|x| at(x, 0)), CABLE);
    take(&networks, [at(3, 0), at(4, 0), at(10, 0)]);
    let pieces = [number(&networks, at(0, 0)), number(&networks, at(5, 0))];
    let last = number(&networks, at(19, 0));
    assert_ne!(pieces[0], pieces[1]);
    assert_ne!(pieces[1], last);
    assert_eq!(networks.count(pieces[0], None), 3);
    assert_eq!(networks.count(pieces[1], None), 5);
    assert_eq!(networks.count(last, None), 9);
    let chunk = at(0, 0).chunk();
    networks.unloaded(chunk);
    for piece in [pieces[0], pieces[1], last] {
        assert_eq!(networks.count(piece, None), 0);
    }
    assert_eq!(changed(&networks), [0_u32; 0]);
}

#[test]
fn a_block_that_turns_into_another_keeps_the_network_and_tells_it() {
    let networks = networks();
    put(&networks, [at(0, 0), at(1, 0)], CABLE);
    let whole = number(&networks, at(0, 0));
    changed(&networks);
    put(&networks, [at(0, 0)], CABLE);
    assert_eq!(changed(&networks), [0_u32; 0]);
    put(&networks, [at(0, 0)], PUMP);
    assert_eq!(number(&networks, at(0, 0)), whole);
    assert_eq!(changed(&networks), [whole]);
    networks.set_quietly([(at(0, 0), Some(CABLE))]);
    assert_eq!(changed(&networks), [0_u32; 0]);
}

/// A network told of that a quiet change joins to another, or cuts, is still told of.
#[test]
fn a_quiet_change_keeps_what_was_to_be_told() {
    let networks = networks();
    put(&networks, [at(0, 0), at(1, 0)], CABLE);
    put(&networks, [at(3, 0)], CABLE);
    let large = number(&networks, at(0, 0));
    changed(&networks);
    put(&networks, [at(3, 0)], PUMP);
    networks.set_quietly([(at(2, 0), Some(CABLE))]);
    assert_eq!(changed(&networks), [large]);
    put(&networks, [at(3, 0)], CABLE);
    networks.set_quietly([(at(2, 0), None)]);
    assert_eq!(changed(&networks), [large, number(&networks, at(3, 0))]);
}

#[test]
fn members_come_a_page_at_a_time() {
    let networks = networks();
    let long = i32::try_from(MEMBERS_READ).expect("a page fits") + 10;
    put(&networks, (0..long).map(|x| at(x, 0)), CABLE);
    let whole = number(&networks, at(0, 0));
    let first = networks.members(whole, None, None);
    let rest = networks.members(whole, None, first.last().copied());
    assert_eq!((first.len(), rest.len()), (MEMBERS_READ, 10));
    assert_eq!(first.first(), Some(&at(0, 0)));
    assert_eq!(rest.last(), Some(&at(long - 1, 0)));
    assert_eq!(networks.members(whole, Some(BlockType(2)), None), []);
}
