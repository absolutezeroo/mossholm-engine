//! Every block mechanism at once: its rules reach what follows them, and a chunk that holds a block of
//! each brings what they owe and takes it away. A mechanism more gets a block here.

use crate::realm::MainState as _;
use std::sync::Arc;

use bevy::prelude::*;
use game_voxel::{ChunkPos, ChunkStorage, LocalPos};

use super::{BlockCounters, BlockUpdates};
use crate::edit::test_game::{FLOW, Game, START};
use crate::mechanisms::{CollapseRules, ContentRules, TimedWorld};
use crate::world::{ChunkCells, SavedBlocks, WorldBlocks};

const BLOCKS: [(&str, &str); 16] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("bare.ron", "(color: (1, 1, 1))"),
    (
        "bell.ron",
        "(color: (1, 1, 1), components: [responds(rules: [
            (on: [loaded], do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        "bud.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 1) }, components: [
            timed(property: \"stage\", stages: [min(30)], needs: [sky_open])])",
    ),
    (
        "button.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle, revert: (after_ms: 1000))])",
    ),
    (
        "core.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool }, components: [
            matches(structure: \"mossholm:pair\", property: \"formed\")])",
    ),
    (
        "cover.ron",
        "(color: (1, 1, 1), components: [
            spreads(onto: [\"mossholm:bare\"], after: s(1), jitter: 0)])",
    ),
    ("flow.ron", FLOW),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    ("heap.ron", "(color: (1, 1, 1), components: [falls()])"),
    (
        "mover.ron",
        "(color: (1, 1, 1), components: [
            interact(action: use), push(reaction: stays), container(screen: \"mossholm:box\"),
            gathers(into: \"in\", from: [up])])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            orientable(family: facing), pushes(when: { \"on\": true })])",
    ),
    (
        "scale.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            senses(counts: stacks, box: (0, 1, 0, 0, 1, 0), shows: \"on\")])",
    ),
    (
        "tank.ron",
        "(color: (1, 1, 1), properties: { \"full\": bool }, components: [
            push(reaction: stays), reservoir(holds: 1000, shows: \"full\"), draws(from: [up])])",
    ),
    (
        "trunk.ron",
        "(color: (1, 1, 1), components: [collapse(structure: \"test:growth\", cap: 12)])",
    ),
    (
        "wire.ron",
        "(color: (1, 1, 1), properties: { \"power\": int(0, 15) }, components: [
            signal(carries: (shows: \"power\"))])",
    ),
];

const STRUCTURES: [(&str, &str); 1] = [(
    "pair.ron",
    r#"(keys: { "C": block(of: ["mossholm:core"]), "B": block(of: ["mossholm:bare"]) },
        layers: [["CB"]], core: "C")"#,
)];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

/// The rules the packs give are those the arriving chunks and the frames follow, all of them.
#[test]
fn every_rule_goes_where_it_is_read() {
    let mut game = Game::built(&BLOCKS, &STRUCTURES);
    game.time(TimedWorld::default());
    let SavedBlocks::Of { rules, .. } = &game.saved else {
        panic!("made with its registry");
    };
    let ContentRules {
        scripted: _,
        containers: _,
        opens: _,
        works: _,
        keeping: _,
        collapse,
        flow,
        reverts,
        falls,
        pushes,
        responds,
        timed,
        spreads,
        signals,
        senses,
        matches,
        // Tested where they are built: the game here has no block in one.
        networks: _,
        movers,
        reservoirs,
        touch: _,
        leads: _,
        statuses: _,
        improvements: _,
        consumed: _,
        held: _,
        holders: _,
        striking: _,
        projectiles: _,
        thrown: _,
        lying: _,
        noises: _,
        daylight: _,
    } = &**rules;
    let empty = [
        collapse.is_empty(),
        flow.is_empty(),
        reverts.is_empty(),
        falls.is_empty(),
        pushes.is_empty(),
        responds.is_empty(),
        timed.is_empty(),
        spreads.is_empty(),
        signals.is_empty(),
        senses.is_empty(),
        matches.is_empty(),
        movers.is_empty(),
        reservoirs.is_empty(),
    ];
    assert_eq!(empty, [false; 13], "each has its block here");

    let mut app = App::new();
    let blocks = SavedBlocks::of(Arc::new(game.registry.clone()));
    app.insert_resource(WorldBlocks(blocks));
    crate::insert_content_rules(&mut app, Arc::clone(rules));
    let world = app.world();
    let SavedBlocks::Of { rules: held, .. } = &world.resource::<WorldBlocks>().0 else {
        panic!("made with its registry");
    };
    assert!(Arc::ptr_eq(held, rules));
    assert!(!world.resource::<CollapseRules>().is_empty());
    let updates = world.main_state::<BlockUpdates>().unwrap();
    assert!(Arc::ptr_eq(flow, &updates.flow.rules));
    assert!(Arc::ptr_eq(reverts, &updates.scheduled.reverts));
    assert!(Arc::ptr_eq(falls, &updates.falls.rules));
    assert!(Arc::ptr_eq(pushes, &updates.pushes.rules));
    assert!(Arc::ptr_eq(responds, &updates.responses.rules));
    assert!(Arc::ptr_eq(timed, &updates.timed.rules));
    assert!(Arc::ptr_eq(spreads, &updates.spreads.rules));
    assert!(Arc::ptr_eq(signals, &updates.signals.rules));
    assert!(Arc::ptr_eq(senses, &updates.senses.rules));
    assert!(Arc::ptr_eq(matches, &updates.matches.rules));
    assert!(Arc::ptr_eq(movers, &updates.movers.rules));
    assert!(Arc::ptr_eq(reservoirs, &updates.reservoirs.rules));

    for may_flow in [false, true] {
        let mut app = App::new();
        let blocks = SavedBlocks::of(Arc::new(game.registry.clone()));
        app.insert_resource(WorldBlocks(
            blocks
                .judging_generated(!may_flow)
                .distrusting_fluid(may_flow),
        ));
        crate::insert_content_rules(&mut app, Arc::clone(rules));
        let updates = app.world().main_state::<BlockUpdates>().unwrap();
        assert_eq!(updates.flow.distrusts_generated, may_flow);
    }
}

/// What waits, mechanism by mechanism.
fn waiting(game: &Game) -> [usize; 18] {
    let all = BlockCounters::of(&game.updates);
    [
        all.support_candidates,
        all.support_waiting,
        all.support_held,
        all.fluid_waiting,
        all.scheduled_waiting,
        all.falls_waiting,
        all.pushes_waiting,
        all.responses_waiting,
        all.timed_waiting,
        all.timed_checking,
        all.spreads_waiting,
        all.spreads_checking,
        all.signals_waiting,
        all.signals_parked,
        all.senses_waiting,
        all.matches_waiting,
        all.movers_waiting,
        all.reservoirs_waiting,
    ]
}

#[test]
fn a_chunk_brings_what_each_mechanism_owes_and_takes_it_away() {
    let mut game = Game::built(&BLOCKS, &STRUCTURES);
    game.time(TimedWorld::default());
    let mut cells = ChunkCells::from(ChunkStorage::default());
    let row = |x| LocalPos::new(x, 16, 16).unwrap();
    let blocks = [
        "flower",
        "heap",
        "press[facing=east,on=true]",
        "button[on=true]",
        "bell",
        "bud",
    ];
    for (x, name) in (2..).step_by(3).zip(blocks) {
        cells.blocks.set(row(x), game.id(name));
    }
    cells.blocks.set(row(20), game.id("cover"));
    cells.blocks.set(row(21), game.id("bare"));
    // Lit by nothing.
    cells.blocks.set(row(28), game.id("wire[power=7]"));
    cells.blocks.set(row(30), game.id("scale"));
    // It has nothing beside it.
    cells.blocks.set(row(18), game.id("core"));
    cells.blocks.set(row(23), game.id("mover"));
    cells.blocks.set(row(16), game.id("tank"));
    let mut fluids = ChunkStorage::default();
    fluids.set(row(25), game.id("flow"));
    cells.fluids = Some(fluids);
    game.load(HERE, cells);
    // The three first are judged by the catch-up: one without its support, one with nothing under it,
    // one that is not where it wants to be.
    assert_eq!(
        waiting(&game),
        [3, 0, 0, 1, 1, 0, 0, 1, 1, 1, 0, 1, 1, 0, 1, 1, 1, 2]
    );

    // And what only a frame makes wait.
    game.updates.catch_up.park(START, ChunkPos::new(0, 1, 0));
    game.updates.catch_up.hold(START);
    game.updates.falls.turns.add(START, game.now);
    game.updates.pushes.turns.add(START, game.now);
    game.updates
        .signals
        .park(START, 0, Some(ChunkPos::new(0, 1, 0)));
    assert_eq!(
        waiting(&game),
        [3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 2]
    );

    game.unload(HERE);
    assert_eq!(waiting(&game), [0; 18]);
    assert_eq!(game.stored[&HERE].released, Some(game.clock));
}
