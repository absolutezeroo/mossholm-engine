//! What the client makes of what it is told of creatures: the way between two messages is the server's,
//! corrections are not seen, and a server may say anything.

use game_content::test_support::shipped;
use game_sim::BodyMotion;
use game_voxel::{BlockPos, ChunkPos, ChunkStorage};

use super::*;

const U: i32 = SUB_BLOCK_UNITS;
const ID: CreatureId = CreatureId(1);
const FRAME: f32 = 1.0 / 60.0;

struct Field {
    world: VoxelWorld,
    blocks: BlockRegistry,
    bodies: Bodies,
}

impl Field {
    /// A chunk of the game's, its floor at height 0.
    fn new() -> Self {
        let loaded = shipped();
        let stone = loaded.registry.id_of("mossholm_survival:stone").unwrap();
        let mut world = VoxelWorld::default();
        for y in -1..=0 {
            world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::default());
        }
        for z in 0..32 {
            for x in 0..32 {
                world.set_block(BlockPos::new(x, -1, z), stone);
            }
        }
        Self {
            world,
            bodies: Bodies::of_packs(&loaded.bodies).unwrap(),
            blocks: loaded.registry,
        }
    }

    fn land(&self) -> Land<'_> {
        Land {
            world: &self.world,
            blocks: &self.blocks,
            bodies: &self.bodies,
        }
    }

    fn cow(&self) -> BodyId {
        self.bodies.named("mossholm_survival:cow").unwrap()
    }

    fn here(&self, pos: SubBlockPos, input: MoveInput) -> CreatureEvent {
        CreatureEvent::Here {
            id: ID,
            kind: CreatureName::new("mossholm_survival:cow").unwrap(),
            body: self.cow().0,
            state: standing(pos),
            input,
            own: 0,
        }
    }
}

impl Creatures {
    /// Told so with no player there.
    fn hears(&mut self, event: CreatureEvent) {
        self.told(event, &Bodies::default(), std::iter::empty);
    }
}

fn standing(pos: SubBlockPos) -> CreatureState {
    CreatureState {
        pos,
        on_ground: true,
        ..CreatureState::default()
    }
}

fn middle() -> SubBlockPos {
    SubBlockPos::new(16 * U, 0, 24 * U)
}

/// Towards −Z.
fn walks() -> MoveInput {
    MoveInput {
        buttons: MoveInput::FORWARD,
        ..MoveInput::default()
    }
}

fn at(creatures: &Creatures) -> Vec3 {
    creatures.drawn().next().unwrap().2
}

/// Its input held, it goes where the simulation takes it, a little each frame, and stands still once told to.
#[test]
fn one_goes_its_way_between_two_messages() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    creatures.hears(field.here(middle(), walks()));
    let mut last = at(&creatures);
    for _ in 0..120 {
        creatures.advance(FRAME, field.land());
        let now = at(&creatures);
        assert!(
            now.z < last.z + 1e-4 && last.z - now.z < 0.2,
            "{last} {now}"
        );
        assert!(now.y.abs() < 1e-3);
        last = now;
    }
    assert!(last.z < 23.0, "{last}");

    let state = creatures.all[&ID].state;
    let event = CreatureEvent::Does {
        id: ID,
        state: state.into(),
        input: MoveInput::default(),
    };
    creatures.hears(event);
    for _ in 0..240 {
        creatures.advance(FRAME, field.land());
    }
    assert!(!creatures.all[&ID].moves);
    let rest = at(&creatures);
    creatures.advance(FRAME, field.land());
    let ground = sub_block_to_vec3(creatures.all[&ID].state.pos);
    assert!(rest.abs_diff_eq(ground, 1e-4), "{rest} {ground}");
    assert!(at(&creatures).abs_diff_eq(rest, 1e-4));
}

/// The client's way is the server's, tick by tick.
#[test]
fn it_is_stepped_as_the_server_steps_it() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    creatures.hears(field.here(middle(), walks()));
    let mut state = PlayerState::from(standing(middle()));
    let held = BodyState {
        body: field.cow(),
        ..BodyState::default()
    };
    let mut turns = creatures.turns;
    let mut ticks = 0;
    for _ in 0..180 {
        ticks += turns.pass(FRAME).ticks_of(ID.0);
        creatures.advance(FRAME, field.land());
    }
    assert!((89..=91).contains(&ticks), "{ticks}");
    for _ in 0..ticks {
        step_player(
            &mut state,
            field.bodies.motion(Some(&held)),
            walks(),
            &field.world,
            &field.blocks,
        );
    }
    assert_eq!(creatures.all[&ID].state, state);
}

#[test]
fn a_correction_fades_and_a_far_one_jumps() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    creatures.hears(field.here(middle(), MoveInput::default()));
    let from = at(&creatures);
    let does = |x| CreatureEvent::Does {
        id: ID,
        state: standing(SubBlockPos::new(x, 0, 24 * U)),
        input: MoveInput::default(),
    };
    creatures.hears(does(17 * U));
    assert_eq!(at(&creatures), from);
    for _ in 0..120 {
        creatures.advance(FRAME, field.land());
    }
    assert!((at(&creatures) - Vec3::new(17.0, 0.0, 24.0)).length() < 0.01);
    creatures.hears(does(25 * U));
    assert_eq!(at(&creatures), Vec3::new(25.0, 0.0, 24.0));
}

/// A block it steps on at once is not seen as a jump up.
#[test]
fn a_step_up_is_seen_going_up() {
    let mut field = Field::new();
    let stone = field.blocks.id_of("mossholm_survival:stone").unwrap();
    for x in 0..32 {
        field.world.set_block(BlockPos::new(x, 0, 20), stone);
    }
    let mut body = BodyMotion::DEFAULT;
    body.walk.step_height = U;
    field.bodies = Bodies::with_players(body);
    let mut creatures = Creatures::default();
    creatures.hears(CreatureEvent::Here {
        id: ID,
        kind: CreatureName::new("nobody:knows").unwrap(),
        body: 1,
        state: standing(middle()),
        input: walks(),
        own: 0,
    });
    let mut last = at(&creatures);
    let mut highest: f32 = 0.0;
    for _ in 0..240 {
        creatures.advance(FRAME, field.land());
        let now = at(&creatures);
        assert!((now.y - last.y).abs() < 0.35, "{last} {now}");
        highest = highest.max(now.y);
        last = now;
    }
    assert!(highest > 0.5, "{highest}");
}

/// Its body keeps blocks out while it is there.
#[test]
fn its_box_is_known_until_it_goes() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    creatures.hears(field.here(middle(), MoveInput::default()));
    let boxes: Vec<_> = creatures.boxes(&field.bodies).collect();
    let body = field.bodies.motion(Some(&creatures.all[&ID].held()));
    assert_eq!(boxes, [body.aabb(middle())]);
    creatures.hears(CreatureEvent::Gone { id: ID });
    assert_eq!(creatures.boxes(&field.bodies).count(), 0);
}

/// Unknown creatures and bodies, places outside the world, speeds nothing has: nothing panics, and what
/// cannot be is not kept.
#[test]
fn a_server_may_say_anything() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    let nowhere = SubBlockPos::new(i32::MAX, i32::MIN, i32::MAX);
    let fast = CreatureState {
        vel: nowhere,
        ..standing(middle())
    };
    let kind = CreatureName::new("nobody:knows").unwrap();
    for state in [standing(nowhere), fast] {
        creatures.hears(CreatureEvent::Here {
            id: ID,
            kind: kind.clone(),
            body: 0,
            state,
            input: walks(),
            own: 0,
        });
        creatures.hears(CreatureEvent::Does {
            id: ID,
            state,
            input: walks(),
        });
    }
    creatures.hears(CreatureEvent::Gone { id: ID });
    assert_eq!(creatures.drawn().count(), 0);

    creatures.hears(CreatureEvent::Here {
        id: ID,
        kind,
        body: u16::MAX,
        state: standing(middle()),
        input: MoveInput {
            yaw: u16::MAX,
            buttons: u8::MAX,
            fly_speed: i8::MIN,
            modes: u8::MAX,
            ..MoveInput::default()
        },
        own: 0,
    });
    for _ in 0..60 {
        creatures.advance(FRAME, field.land());
    }
    assert_eq!(creatures.drawn().count(), 1);

    let mut many = Creatures::default();
    for id in 0..MOST_KEPT as u32 + 10 {
        many.hears(CreatureEvent::Here {
            id: CreatureId(id),
            kind: CreatureName::new("nobody:knows").unwrap(),
            body: 0,
            state: standing(middle()),
            input: MoveInput::default(),
            own: 0,
        });
    }
    assert_eq!(many.all.len(), MOST_KEPT);
}

/// It looks at the player nearest to where the server says one is, at none when none is near there, and its
/// deed is kept until the server says another.
#[test]
fn it_follows_the_player_the_server_means() {
    let field = Field::new();
    let mut world = World::new();
    let [near, far] = [0; 2].map(|_| world.spawn_empty().id());
    let there = move || {
        let away = |x| SubBlockPos::new(x, 0, 24 * U);
        [(far, away(22 * U)), (near, away(18 * U))].into_iter()
    };
    let acts = |act: Option<&str>, looks_at| CreatureEvent::Acts {
        id: ID,
        act: act.and_then(ActName::new),
        looks_at,
    };
    let mut creatures = Creatures::default();
    // Not told of it yet.
    creatures.told(acts(Some("graze"), None), &field.bodies, there);
    creatures.told(
        field.here(middle(), MoveInput::default()),
        &field.bodies,
        there,
    );
    assert_eq!(creatures.all[&ID].act, None);

    creatures.told(
        acts(Some("graze"), Some(Looked::Player(middle()))),
        &field.bodies,
        there,
    );
    let known = &creatures.all[&ID];
    assert_eq!(known.looks_at, Some(LooksAt::Player(near)));
    assert_eq!(known.act, ActName::new("graze"));
    // A new state is not a new deed.
    creatures.told(
        field.here(middle(), MoveInput::default()),
        &field.bodies,
        there,
    );
    assert_eq!(creatures.all[&ID].act, ActName::new("graze"));

    for place in [
        SubBlockPos::new(40 * U, 0, 24 * U),
        SubBlockPos::new(i32::MIN, i32::MAX, i32::MIN),
    ] {
        creatures.told(
            acts(None, Some(Looked::Player(place))),
            &field.bodies,
            there,
        );
        assert_eq!(creatures.all[&ID].looks_at, None);
    }
    let other = CreatureId(9);
    creatures.told(
        acts(None, Some(Looked::Creature(other))),
        &field.bodies,
        there,
    );
    let known = &creatures.all[&ID];
    assert_eq!(known.looks_at, Some(LooksAt::Creature(other)));
    assert_eq!(known.act, None);
}

/// The nearest that the crosshair is on, before the block behind it and within reach, where it is drawn.
#[test]
fn the_creature_aimed_at_is_the_nearest_before_a_block() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    creatures.hears(field.here(middle(), MoveInput::default()));
    let feet = sub_block_to_vec3(middle());
    let eye = feet + Vec3::new(3.0, 0.4, 0.0);
    let aimed = |way: Vec3, most: f32, reach: f32| {
        creatures.aimed((eye, way.normalize(), most), (eye, reach), &field.bodies)
    };
    assert_eq!(aimed(Vec3::NEG_X, f32::INFINITY, 5.0), Some(ID));
    assert_eq!(aimed(Vec3::X, f32::INFINITY, 5.0), None, "behind");
    assert_eq!(aimed(Vec3::Y, f32::INFINITY, 5.0), None, "beside");
    assert_eq!(aimed(Vec3::NEG_X, 1.0, 5.0), None, "a block is nearer");
    assert_eq!(aimed(Vec3::NEG_X, f32::INFINITY, 1.0), None, "out of reach");
}

/// Told once, shown for as long as its look says; one that dies of it in the same frame is gone, and what struck it is
/// told all the same.
#[test]
fn a_harm_is_told_once_from_the_middle_of_the_body() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    let by = ContentName::new("m:blow").unwrap();
    let hurt = || CreatureEvent::Hurt {
        id: ID,
        by: ContentName::new("m:blow").unwrap(),
    };
    creatures.hears(hurt());
    assert!(creatures.struck().is_empty(), "nobody is there");
    creatures.hears(field.here(middle(), MoveInput::default()));
    creatures.hears(hurt());
    assert_eq!(creatures.all[&ID].hurt, Some((by.clone(), 0.0)));
    creatures.advance(FRAME, field.land());
    assert_eq!(creatures.all[&ID].hurt, Some((by, FRAME)));
    creatures.hears(CreatureEvent::Dies { id: ID });
    let [struck] = creatures.struck() else {
        panic!("{:?}", creatures.struck());
    };
    let up = struck.at - sub_block_to_vec3(middle());
    assert!(up.with_y(0.0).length() < 1e-3 && up.y > 0.2, "{up}");
}

/// The box a blow looks at is where the body is drawn, not where the simulation has it.
#[test]
fn a_body_is_struck_where_it_is_drawn() {
    let field = Field::new();
    let mut creatures = Creatures::default();
    creatures.hears(field.here(middle(), MoveInput::default()));
    let mut corrected = middle();
    corrected.x += U;
    creatures.hears(field.here(corrected, MoveInput::default()));
    let at = |creatures: &Creatures| {
        let (_, body) = creatures.boxes_drawn(&field.bodies).next().unwrap();
        i32::midpoint(body.min.x, body.max.x)
    };
    assert!((at(&creatures) - middle().x).abs() <= 2, "not there yet");
    for _ in 0..120 {
        creatures.advance(FRAME, field.land());
    }
    assert!((at(&creatures) - corrected.x).abs() <= 2);
}
