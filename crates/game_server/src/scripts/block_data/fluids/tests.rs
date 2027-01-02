//! What a call asks of the fluids blocks keep: all of an amount or none, judged after what it asked before.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_script::{FluidsMoveCommand, FluidsPutCommand, FluidsTakeCommand};
use game_voxel::ChunkStorage;

use super::*;
use crate::edit::test_game::FLOW;
use crate::world::ChunkSaves;
use game_persistence::RealmId;

const AT: i32 = 1;
const BESIDE: i32 = 2;
const ONE: &str = "mossholm:one";
const TWO: &str = "mossholm:two";

struct Blocks {
    world: VoxelWorld,
    registry: BlockRegistry,
    rules: ReservoirRules,
    fluids: BlockFluids,
    updates: ReservoirUpdates,
    saves: ChunkSaves,
}

impl Blocks {
    /// A chunk full of a block that keeps 1000 of any fluid.
    fn new() -> Self {
        let mut loaded = game_content::blocks::load_packs(&[game_content::blocks::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                ("one.ron", FLOW),
                ("plain.ron", "(color: (2, 2, 2))"),
                (
                    "tank.ron",
                    "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 1000)])",
                ),
                ("two.ron", FLOW),
                (
                    "vat.ron",
                    "(color: (1, 1, 1), components: [push(reaction: stays),
                        reservoir(holds: 4000, accepts: [\"mossholm:two\"])])",
                ),
            ],
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        }])
        .unwrap();
        loaded.rules.reservoirs = game_content::blocks::load_reservoirs(&loaded).unwrap();
        let registry = loaded.registry;
        let rules = ReservoirRules::new(&loaded.rules.reservoirs, &registry);
        let mut world = VoxelWorld::default();
        let tank = registry.id_of("mossholm:tank").unwrap();
        world.insert_chunk(cell(AT).chunk(), ChunkStorage::Uniform(tank));
        Self {
            world,
            registry,
            rules,
            fluids: BlockFluids::default(),
            updates: ReservoirUpdates::default(),
            saves: ChunkSaves::default(),
        }
    }

    fn pour(&self, planned: &mut Planned, command: &Command) -> Result<(), String> {
        planned.pour(
            (&self.fluids, &self.rules),
            (&self.world, &self.registry),
            command,
        )
    }

    fn places(&self, planned: &mut Planned, x: i32, name: &str) {
        let to = self.registry.id_of(name).unwrap();
        planned.places((&self.world, &self.registry), cell(x), to);
    }

    /// Several commands, made if none is refused.
    fn call(&mut self, commands: &[Command]) -> Result<(), String> {
        let mut planned = Planned::default();
        for command in commands {
            self.pour(&mut planned, command)?;
        }
        for poured in planned.poured.into_values() {
            poured.make(
                &mut self.fluids,
                &mut self.updates,
                &mut self.saves.of_mut(RealmId::MAIN),
            );
        }
        Ok(())
    }

    fn held(&self, x: i32) -> Option<(&str, u32)> {
        let held = self.fluids.get(cell(x))?;
        Some((held.fluid.as_str(), held.amount.get()))
    }
}

fn cell(x: i32) -> BlockPos {
    BlockPos::new(x, 2, 3)
}

fn pos(x: i32) -> Pos {
    Pos {
        x,
        y: 2,
        z: 3,
        realm: None,
    }
}

fn put(x: i32, fluid: &str, amount: u32) -> Command {
    Command::FluidsPut(FluidsPutCommand {
        at: pos(x),
        fluid: fluid.to_owned(),
        amount,
    })
}

fn take(x: i32, fluid: &str, amount: u32) -> Command {
    Command::FluidsTake(FluidsTakeCommand {
        at: pos(x),
        fluid: fluid.to_owned(),
        amount,
    })
}

fn moves(x: i32, to: i32, amount: u32) -> Command {
    Command::FluidsMove(FluidsMoveCommand {
        at: pos(x),
        to: pos(to),
        amount,
    })
}

#[test]
fn an_amount_goes_in_and_out_whole_or_not_at_all() {
    let mut blocks = Blocks::new();
    blocks.call(&[put(AT, ONE, 600)]).unwrap();
    assert!(blocks.call(&[put(AT, ONE, 401)]).is_err());
    assert!(blocks.call(&[put(AT, ONE, u32::MAX)]).is_err());
    assert!(blocks.call(&[put(AT, TWO, 1)]).is_err(), "one at a time");
    assert!(blocks.call(&[take(AT, ONE, 601)]).is_err());
    assert!(blocks.call(&[take(AT, TWO, 1)]).is_err());
    assert_eq!(blocks.held(AT), Some((ONE, 600)));
    blocks.call(&[put(AT, ONE, 400)]).unwrap();
    blocks.call(&[take(AT, ONE, 1_000)]).unwrap();
    assert_eq!(blocks.held(AT), None);
    // Empty, it takes the other.
    blocks.call(&[put(AT, TWO, 1)]).unwrap();
    assert_eq!(blocks.held(AT), Some((TWO, 1)));
}

#[test]
fn what_moves_leaves_one_and_enters_the_other() {
    let mut blocks = Blocks::new();
    assert!(blocks.call(&[moves(AT, BESIDE, 1)]).is_err(), "nothing");
    blocks
        .call(&[put(AT, ONE, 700), put(BESIDE, ONE, 500)])
        .unwrap();
    assert!(blocks.call(&[moves(AT, BESIDE, 501)]).is_err(), "no room");
    assert!(blocks.call(&[moves(BESIDE, AT, 501)]).is_err(), "too much");
    assert!(blocks.call(&[moves(AT, AT, 1)]).is_err(), "itself");
    blocks.call(&[moves(AT, BESIDE, 500)]).unwrap();
    assert_eq!(
        [AT, BESIDE].map(|x| blocks.held(x)),
        [Some((ONE, 200)), Some((ONE, 1_000))]
    );
}

/// Each command is judged on what those before it leave, and one refused leaves everything as it was.
#[test]
fn a_call_is_judged_in_its_order_and_made_whole() {
    let mut blocks = Blocks::new();
    blocks
        .call(&[
            put(AT, ONE, 1_000),
            moves(AT, BESIDE, 1_000),
            put(AT, TWO, 5),
        ])
        .unwrap();
    assert_eq!(blocks.held(BESIDE), Some((ONE, 1_000)));
    assert!(
        blocks
            .call(&[take(BESIDE, ONE, 1_000), take(AT, TWO, 6)])
            .is_err()
    );
    assert_eq!(
        [AT, BESIDE].map(|x| blocks.held(x)),
        [Some((TWO, 5)), Some((ONE, 1_000))]
    );
}

#[test]
fn only_a_block_that_takes_that_fluid_gets_some() {
    let blocks = Blocks::new();
    let mut planned = Planned::default();
    assert!(blocks.pour(&mut planned, &put(AT, ONE, 0)).is_err());
    for name in ["mossholm:plain", "mossholm:one[level=0]", "", "ns:none"] {
        assert!(blocks.pour(&mut planned, &put(AT, name, 1)).is_err());
    }
    for x in [1_000, i32::MAX] {
        assert!(blocks.pour(&mut planned, &put(x, ONE, 1)).is_err());
    }
    blocks.places(&mut planned, AT, "mossholm:vat");
    assert!(blocks.pour(&mut planned, &put(AT, ONE, 1)).is_err());
    assert_eq!(blocks.pour(&mut planned, &put(AT, TWO, 4_000)), Ok(()));
    blocks.places(&mut planned, AT, "mossholm:plain");
    assert!(blocks.pour(&mut planned, &put(AT, TWO, 1)).is_err());
}

/// A block another replaces within the call takes what it held with it.
#[test]
fn a_block_replaced_on_the_way_is_empty() {
    let mut blocks = Blocks::new();
    blocks.call(&[put(AT, ONE, 600)]).unwrap();
    let mut planned = Planned::default();
    blocks.places(&mut planned, AT, "mossholm:plain");
    blocks.places(&mut planned, AT, "mossholm:tank");
    assert!(blocks.pour(&mut planned, &take(AT, ONE, 1)).is_err());
    assert_eq!(blocks.pour(&mut planned, &put(AT, TWO, 1_000)), Ok(()));
    // And what the call put in it goes with it.
    blocks.places(&mut planned, AT, "mossholm:plain");
    assert!(planned.poured.is_empty());
}

/// A fluid the content lost can be taken out, by its name, and goes nowhere else.
#[test]
fn a_fluid_of_no_pack_can_only_be_taken_out() {
    let mut blocks = Blocks::new();
    let kind = blocks.registry.type_of("mossholm:tank").unwrap();
    let lost = "ns:lost";
    blocks.fluids.set(
        (cell(AT), kind),
        lost,
        300,
        &mut blocks.saves.of_mut(RealmId::MAIN),
    );
    assert!(blocks.call(&[moves(AT, BESIDE, 100)]).is_err());
    assert!(blocks.call(&[put(AT, lost, 100)]).is_err());
    blocks.call(&[take(AT, lost, 100)]).unwrap();
    assert_eq!(blocks.held(AT), Some((lost, 200)));
}
