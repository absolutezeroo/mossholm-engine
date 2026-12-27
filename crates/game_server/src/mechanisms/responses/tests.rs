//! What blocks answer, over whole ticks: which rule runs and when, what a chunk not loaded, a player
//! in the way or a full budget does to it, that a chain ends, that players' steps are felt once, and
//! that a world at rest costs nothing.

mod bodies;
mod bounds;
mod cells;
mod looking;
mod shipped;

use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::edit::FrameEdits;
use crate::edit::test_game::{FLOW, Game, START, apply, at, body, told};

/// Each event, test and action of a rule on a block of its own. They all tell one word.
const BLOCKS: [(&str, &str); 33] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "puff.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle), responds(rules: [
            (on: [pressed], do: [particles(effect: \"ns:smoke\"), sounds(sound: \"ns:hiss\")])])])",
    ),
    (
        // Hurts who is on it, slows who is near, as it is pressed.
        "spikes.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle), responds(rules: [
            (on: [pressed], do: [harm(harm: \"ns:cut\", amount: 2),
             give(status: \"ns:slow\", lasts_s: 1, within: 2)])])])",
    ),
    (
        // Tells what is before it, once, when it comes.
        "arrow.ron",
        "(color: (1, 1, 1), components: [orientable(family: facing), responds(rules: [
            (on: [changed], do: [tell(word: \"mossholm:go\", sides: [front])])])])",
    ),
    (
        // The same as the clock, of two cells.
        "beat.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [after(ms: 1000)], when: { \"on\": true }, do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        // Tells every second while it is on.
        "clock.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [after(ms: 1000)], when: { \"on\": true }, do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        "dice.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], if: chance(percent: 50),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // On while it sees the sky, as of the last time it was told to look.
        "dish.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false }, if: sky_open,
             do: [change(property: \"on\", action: toggle)]),
            (on: [told(word: \"mossholm:go\")], when: { \"on\": true }, if: not(sky_open),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "door.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [told(word: \"mossholm:go\")], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Hears behind it only.
        "ear.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            orientable(family: facing), responds(rules: [
            (on: [told(word: \"mossholm:go\", from: [back])],
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Its first rule that answers is the one that runs.
        "first.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 3) }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"stage\": 0 },
             if: beside(blocks: [\"mossholm:rock\"]),
             do: [change(property: \"stage\", action: set(value: \"2\"))]),
            (on: [told(word: \"mossholm:go\")], when: { \"stage\": 0 },
             do: [change(property: \"stage\", action: set(value: \"1\"))]),
            (on: [told(word: \"mossholm:go\")],
             do: [change(property: \"stage\", action: set(value: \"3\"))])])])",
    ),
    (
        // Answers itself for ever.
        "flip.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [changed], do: [change(property: \"on\", action: toggle)])])])",
    ),
    ("flow.ron", FLOW),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    (
        "half.ron",
        "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)])),
            responds(rules: [(on: [told(word: \"mossholm:go\"), changed, loaded],
             do: [turn_into(block: \"mossholm:rock\")])])])",
    ),
    (
        // On while a rock is beside any of its cells.
        "hatch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [beside(), loaded], when: { \"on\": false },
             if: beside(blocks: [\"mossholm:rock\"]),
             do: [change(property: \"on\", action: toggle), tell(word: \"mossholm:go\")]),
            (on: [beside(), loaded], when: { \"on\": true },
             if: not(beside(blocks: [\"mossholm:rock\"])),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "lamp.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Two cells side by side, turned over each time someone comes on them.
        "mat.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(1, 0, 0)]), responds(rules: [
            (on: [stepped_on], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // The same as the dish, of two cells.
        "mast.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false }, if: sky_open,
             do: [change(property: \"on\", action: toggle)]),
            (on: [told(word: \"mossholm:go\")], when: { \"on\": true }, if: not(sky_open),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Closes on what is in it, then says so.
        "mist.ron",
        "(solid: false, opaque: false, color: (1, 1, 1), components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")],
             do: [turn_into(block: \"mossholm:rock\"), tell(word: \"mossholm:go\")])])])",
    ),
    (
        // Half the times 1, and an eighth 2.
        "odds.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 2) }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], if: chance(percent: 50),
             do: [change(property: \"stage\", action: set(value: \"1\"))]),
            (on: [told(word: \"mossholm:go\")],
             if: all([chance(percent: 50), chance(percent: 50)]),
             do: [change(property: \"stage\", action: set(value: \"2\"))])])])",
    ),
    (
        "other.ron",
        "(color: (2, 2, 2), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
    (
        // On while a player is in it.
        "plate.ron",
        "(solid: false, opaque: false, color: (1, 1, 1), properties: { \"on\": bool }, components: [
            shape(collision: empty, selection: boxes([(1, 0, 1, 15, 1, 15)])), responds(rules: [
            (on: [entered], do: [change(property: \"on\", action: set(value: \"true\"))]),
            (on: [left], if: not(occupied),
             do: [change(property: \"on\", action: set(value: \"false\"))])])])",
    ),
    (
        // On while a rock is on its right.
        "probe.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [beside(sides: [right]), loaded], when: { \"on\": false },
             if: beside(blocks: [\"mossholm:rock\"], sides: [right]),
             do: [change(property: \"on\", action: toggle)]),
            (on: [beside(sides: [right]), loaded], when: { \"on\": true },
             if: not(beside(blocks: [\"mossholm:rock\"], sides: [right])),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Hands on what it is told, to whoever told it too.
        "relay.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")],
             do: [change(property: \"on\", action: toggle), tell(word: \"mossholm:go\")])])])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        // On once two rocks are around it, those above it too.
        "scout.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false },
             if: near(blocks: [\"mossholm:rock\"], within: 2, up: 1, at_least: 2),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Turns into what cannot stay where nothing holds it.
        "seed.ron",
        "(color: (1, 1, 1), components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], do: [turn_into(block: \"mossholm:flower\")])])])",
    ),
    (
        "sieve.ron",
        "(opaque: false, color: (1, 1, 1), properties: { \"on\": bool }, components: [
            holds_fluid, shape(collision: boxes([(0, 0, 0, 16, 8, 16)])), responds(rules: [
            (on: [fluid_changed], when: { \"on\": false }, if: filled(by: [\"mossholm:flow\"]),
             do: [change(property: \"on\", action: toggle)]),
            (on: [fluid_changed], when: { \"on\": true }, if: not(filled()),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "switch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle), responds(rules: [
            (on: [pressed], do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        // Two cells: the first waits for both.
        "tall.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [after(ms: 500)], when: { \"on\": true },
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // On for half a second.
        "timer.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false },
             do: [change(property: \"on\", action: toggle)]),
            (on: [after(ms: 500)], when: { \"on\": true },
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // On while a player stands on it.
        "tread.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [stepped_on], do: [change(property: \"on\", action: set(value: \"true\"))]),
            (on: [stepped_off], if: not(occupied),
             do: [change(property: \"on\", action: set(value: \"false\"))])])])",
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);
const ABOVE: ChunkPos = ChunkPos::new(0, 1, 0);
/// Where the tests press.
const AT: BlockPos = START;

/// The cell `x` to the east of [`AT`].
fn east(x: i32) -> BlockPos {
    at(AT.x + x, AT.y, AT.z)
}

impl Game {
    /// One chunk of air.
    fn answering() -> Self {
        let mut game = Self::of(&BLOCKS);
        game.load(HERE, ChunkStorage::default());
        game
    }

    /// One tick, in which the block at `pos` is pressed.
    fn press(&mut self, pos: BlockPos) -> FrameEdits {
        self.presses.push(pos);
        self.tick(&[])
    }

    fn is_on(&self, pos: BlockPos) -> bool {
        self.value(pos, "on") == 1
    }

    /// Rules run, and words told.
    fn ran(&self) -> (u64, u64) {
        let responses = &self.updates.responses;
        (responses.made, responses.told)
    }

    /// The ticks, counted from the next one, of the next `ticks` in which `pos` changes.
    fn changes(&mut self, pos: BlockPos, ticks: u32) -> Vec<u32> {
        let mut found = Vec::new();
        for tick in 0..ticks {
            let before = self.world.block(pos);
            self.tick(&[]);
            if self.world.block(pos) != before {
                found.push(tick);
            }
        }
        found
    }

    /// Presses the switch at `from` and lets what follows be done: whether `pos` is on then.
    fn asked(&mut self, from: BlockPos, pos: BlockPos) -> bool {
        self.press(from);
        self.ticks(5);
        self.is_on(pos)
    }

    /// The chunk goes and comes back at once, as it was.
    fn reload(&mut self, chunk: ChunkPos) {
        let blocks = self.unload(chunk);
        self.load(chunk, blocks);
    }
}

/// A press is answered at the next tick, and what its rule tells at the one after: only the blocks
/// across its sides, and only those that listen.
#[test]
fn a_press_goes_from_block_to_block_a_tick_at_a_time() {
    let mut game = Game::answering();
    game.row(&["switch", "lamp", "lamp", "rock"]);
    let above = at(AT.x, AT.y + 1, AT.z);
    game.set(above, "lamp");
    let frame = game.press(AT);
    assert!(game.is_on(AT), "the press itself waits for nothing");
    assert_eq!(frame.records().count(), 1);
    assert_eq!(game.ran(), (0, 0));

    assert!(!game.tick(&[]).has_changes());
    assert_eq!(game.ran(), (1, 2));

    assert_eq!(game.tick(&[]).records().count(), 2);
    assert_eq!(game.ran(), (3, 2));
    assert!(game.is_on(east(1)) && game.is_on(above));
    assert!(!game.is_on(east(2)), "not beside it");
    assert!(game.residency.is_modified(HERE), "to be saved");
    game.settle();
    assert_eq!(game.ran(), (3, 2));
}

/// The rules are read in the file's order, and one only is run: the first for this event, this
/// state and what is around.
#[test]
fn the_first_rule_that_answers_runs() {
    let mut game = Game::answering();
    game.row(&["switch", "first"]);
    let mut stages = Vec::new();
    for _ in 0..2 {
        game.press(AT);
        game.settle();
        stages.push(game.value(east(1), "stage"));
    }
    assert_eq!(stages, [1, 3]);

    game.row(&["switch", "first", "rock"]);
    game.press(AT);
    game.settle();
    assert_eq!(game.value(east(1), "stage"), 2);
}

/// What a rule leaves is held as any block is, or goes.
#[test]
fn what_takes_the_place_needs_its_support() {
    let mut game = Game::answering();
    let below = at(AT.x + 1, AT.y - 1, AT.z);
    game.row(&["switch", "seed"]);
    game.set(below, "rock");
    game.press(AT);
    game.settle();
    assert_eq!(game.name(east(1)), "flower");

    game.row(&["switch", "seed"]);
    game.set(below, "air");
    game.press(AT);
    game.settle();
    assert_eq!(game.name(east(1)), "air");
}

/// Two draws of one tick are two: what follows one that failed may still succeed.
#[test]
fn draws_are_drawn_apart() {
    let mut game = Game::answering();
    game.set(AT, "odds");
    let rules = Arc::clone(&game.updates.responses.rules);
    let event = Event::Told {
        word: 0,
        from: Face::NegX,
    };
    let mut times = [0; 3];
    for now in 0..2000 {
        let around = Around {
            world: &game.world,
            registry: &game.registry,
            sky: &game.sky,
            bodies: &[],
            now,
        };
        let stage = match rules.judge(around, AT, event) {
            Judged::Runs(run) => {
                let stage = game.registry.state_index(run.to.unwrap()).unwrap();
                usize::from(stage)
            }
            _ => 0,
        };
        times[stage] += 1;
    }
    assert!((900..1100).contains(&times[1]), "{times:?}");
    assert!((200..300).contains(&times[2]), "{times:?}");
}

/// A word is judged in the state its block is in by then: one that comes to listen in the tick it is
/// told hears it, whichever of the two was judged first.
#[test]
fn a_word_waits_for_the_state_that_listens() {
    for timer in [east(1), east(-1)] {
        let mut game = Game::answering();
        game.set(AT, "switch");
        game.tick(&[(timer, "timer[on=true]")]);
        game.ticks(13);
        // Judged at the next tick, the one the timer goes off in.
        game.press(AT);
        game.tick(&[]);
        assert!(!game.is_on(timer));
        game.tick(&[]);
        assert!(game.is_on(timer), "{timer:?}");
    }
}

/// A block tells time as long as it stays in its state: a second is 30 ticks, and the word is heard
/// one later. Nobody there, it stops; a load starts its time again.
#[test]
fn a_clock_runs_where_someone_is() {
    let mut game = Game::answering();
    game.set(east(1), "lamp");
    game.tick(&[(AT, "clock[on=true]")]);
    assert_eq!(game.changes(east(1), 100), [30, 60, 90]);

    // It owes no more than one answer for the time nobody was there.
    game.observed = false;
    assert!(game.changes(east(1), 100).is_empty());
    game.observed = true;
    assert_eq!(game.changes(east(1), 60), [1, 31]);

    game.reload(HERE);
    assert_eq!(game.changes(east(1), 40), [31]);

    game.tick(&[(AT, "clock")]);
    assert!(game.changes(east(1), 100).is_empty());
    assert_eq!(game.updates.scheduled.len(), 0, "at rest it owes nothing");
}

/// A word starts the wait, and what the block is told while it waits does not lengthen it.
#[test]
fn a_timer_goes_back_by_itself() {
    let mut game = Game::answering();
    game.row(&["switch", "timer"]);
    game.press(AT);
    game.ticks(2);
    assert!(game.is_on(east(1)));
    game.press(AT);
    // 500 ms are 15 ticks, one of which has gone.
    assert_eq!(game.changes(east(1), 40), [13]);
    assert!(!game.is_on(east(1)));
}

/// So many times in a hundred, not in turn.
#[test]
fn chance_answers_some_of_the_time() {
    let mut game = Game::answering();
    game.row(&["switch", "dice"]);
    let mut changed = 0;
    for _ in 0..200 {
        game.press(AT);
        let before = game.is_on(east(1));
        game.settle();
        changed += u32::from(game.is_on(east(1)) != before);
    }
    assert!((60..=140).contains(&changed), "{changed}");
}

/// A button on the head's side of a piston does not move it: pushed away it would give up the piston,
/// and drawn back start it again, for ever. On another side it does.
#[test]
fn a_piston_does_not_answer_what_it_pushes() {
    for (piston, side, extends) in [
        ("piston", 1, 0),
        ("sticky_piston", 1, 0),
        ("sticky_piston", -1, 1),
    ] {
        let mut game = Game::with(game_content::test_support::shipped());
        game.load(HERE, ChunkStorage::default());
        let block = |name: &str| format!("mossholm_survival:{name}");
        game.fill(0..16, 4..5, 0..16, &block("stone"));
        game.set(AT, &block(&format!("{piston}[facing=east]")));
        // Its back is against the piston.
        let facing = if side > 0 { "east" } else { "west" };
        let button = east(side);
        game.set(button, &block(&format!("stone_button[facing={facing}]")));
        game.press(button);
        game.ticks(20);
        assert_eq!(game.value(AT, "extended"), extends, "{piston} {side}");
        game.ticks(100);
        assert_eq!(game.value(AT, "extended"), 0, "{piston} {side}");
        assert_eq!(game.value(button, "pressed"), 0, "{piston} {side}");
    }
}

/// A block of the content the world does not know answers nothing, and nothing turns into one.
#[test]
fn a_missing_block_leaves_no_rule() {
    let game = Game::answering();
    let mut content = Responds::default();
    let rule = |block: &str| game_content::blocks::ResponseRule {
        on: vec![ResponseEvent::Changed],
        states: vec![true],
        test: None,
        change: ResponseChange::Into {
            block: block.to_owned(),
            keeps: true,
        },
        tells: Vec::new(),
        particles: Vec::new(),
        sounds: Vec::new(),
        drops: Vec::new(),
        bodies: Vec::new(),
    };
    let answers = |block: &str| TypeResponses {
        turns: vec![CellTurn::IDENTITY],
        rules: vec![rule(block)],
    };
    content
        .types
        .insert("ns:gone".to_owned(), answers("mossholm:rock"));
    assert!(ResponseRules::new(&content, &game.registry).is_empty());
    content
        .types
        .insert("mossholm:rock".to_owned(), answers("ns:gone"));
    let rules = ResponseRules::new(&content, &game.registry);
    let around = Around {
        world: &game.world,
        registry: &game.registry,
        sky: &game.sky,
        bodies: &[],
        now: 0,
    };
    assert_eq!(rules.judge(around, AT, Event::Changed), Judged::Nothing);
    let mut game = game;
    game.set(AT, "rock");
    let around = Around {
        world: &game.world,
        registry: &game.registry,
        sky: &game.sky,
        bodies: &[],
        now: 0,
    };
    let rock = game.id("rock");
    assert_eq!(
        rules.judge(around, AT, Event::Changed),
        Judged::Runs(Run {
            at: AT,
            from: rock,
            to: None,
            tells: Vec::new(),
            particles: Vec::new(),
            sounds: Vec::new(),
            drops: Vec::new(),
            struck: Vec::new(),
        })
    );
}

/// The effects and the sounds of a rule start in its block, once each time it runs, and are not told
/// twice.
#[test]
fn a_rule_starts_particles_and_sounds_in_its_block() {
    let mut game = Game::answering();
    game.set(AT, "puff");
    game.presses.push(AT);
    let (mut started, mut heard) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        let mut frame = game.tick(&[]);
        started.extend(frame.take_particles());
        assert!(frame.take_particles().is_empty());
        heard.extend(frame.take_sounds());
        assert!(frame.take_sounds().is_empty());
    }
    let [one] = started.as_slice() else {
        panic!("{started:?}");
    };
    assert_eq!(one.effect.as_str(), "ns:smoke");
    assert_eq!(one.at, game_protocol::StartsAt::Block(AT));
    let [one] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert_eq!(one.sound.as_str(), "ns:hiss");
    assert_eq!(one.at, game_protocol::StartsAt::Block(AT));
}

/// What a rule does to players is done to those on its block, and with `within` to those near, once
/// each time it runs.
#[test]
fn a_rule_strikes_who_is_on_its_block_or_near() {
    let mut game = Game::answering();
    game.set(AT, "spikes");
    let beside = |x: i32| BlockPos::new(AT.x + x, AT.y + 1, AT.z);
    // On it, then two blocks away, then past what the rule reaches.
    game.bodies = vec![body(beside(0)), body(beside(2)), body(beside(4))];
    game.presses.push(AT);
    let mut struck = Vec::new();
    for _ in 0..5 {
        let mut frame = game.tick(&[]);
        struck.extend(frame.take_struck());
        assert!(frame.take_struck().is_empty());
    }
    let player = |id| PlayerId::new(id).unwrap();
    let cut = BodyDeed::Harm {
        harm: "ns:cut".into(),
        amount: 2_000,
    };
    let slow = BodyDeed::Give {
        status: "ns:slow".into(),
        lasts_ms: Some(1_000),
    };
    assert_eq!(
        struck,
        [
            (player(1), cut),
            (player(1), slow.clone()),
            (player(2), slow)
        ]
    );
}

proptest! {
    /// Whatever stands beside whatever, and wherever players press and stand, it all comes to an
    /// end, and a client that applies what it is told has the server's world.
    #[test]
    fn every_board_comes_to_rest(
        board in prop::collection::vec(0..12_usize, 27),
        presses in prop::collection::vec(0..27_usize, 1..6),
        stands in prop::option::of(0..27_usize),
        per_tick in 1..40_usize,
    ) {
        let names = [
            "air", "rock", "switch", "switch", "lamp", "relay", "first", "mist", "seed", "probe",
            "tread", "arrow[facing=east]",
        ];
        let cell = |index: usize| {
            let index = i32::try_from(index).unwrap();
            at(5 + index % 3, 5 + index / 3 % 3, 5 + index / 9)
        };
        let mut game = Game::answering();
        game.responses.max_chain = 8;
        game.responses.per_tick = per_tick;
        for (index, &name) in board.iter().enumerate() {
            game.set(cell(index), names[name]);
        }
        let mut seen = game.world.clone();
        let mut revisions = BTreeMap::new();
        game.bodies = stands.into_iter().map(|index| body(cell(index))).collect();
        for &press in &presses {
            if game.name(cell(press)) == "switch" {
                game.presses.push(cell(press));
            }
            let frame = game.tick(&[]);
            apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
        }
        // Nobody is in the way any more: nothing is left to wait for.
        game.bodies.clear();
        for _ in 0..5_000 {
            if game.is_calm() {
                break;
            }
            let frame = game.tick(&[]);
            apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
        }
        prop_assert!(game.is_calm());
        prop_assert_eq!(game.updates.responses.dropped, 0);
        for index in 0..27 {
            prop_assert_eq!(seen.cell(cell(index)), game.world.cell(cell(index)));
        }
    }
}
