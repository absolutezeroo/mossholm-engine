use bevy::tasks::{AsyncComputeTaskPool, TaskPool};
use game_content::sounds::Sounds;

use super::*;
use crate::content::default_content_dir;
use crate::particles::tests::{BLOCK, FLUID, registry};
use crate::sounds::tests::sounds;

/// The voices alone, in the middle of a chunk of air.
struct Scene {
    voices: Voices,
    recordings: Recordings,
    world: VoxelWorld,
    walls: Walls,
    room: Room,
    settings: SoundSettings,
    now_s: f64,
    under: bool,
}

const EAR: Vec3 = Vec3::new(8.5, 8.5, 8.5);

impl Scene {
    fn new() -> Self {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let folder = default_content_dir().join("mossholm/assets/audio");
        let read = |file: &str| std::fs::read(folder.join(file)).unwrap().into();
        let files = ["t:one", "t:two", "t:three"].map(str::to_owned);
        let files = files.map(|name| (name, read("paddle_1.ogg")));
        let mut world = VoxelWorld::default();
        let chunk = BlockPos::new(8, 8, 8).chunk();
        world.insert_chunk(chunk, game_voxel::ChunkStorage::Uniform(BlockId::AIR));
        let mut this = Self {
            voices: Voices::default(),
            recordings: Recordings::new(files.into()),
            world,
            walls: Walls::new(&registry(), &Sounds::default()),
            room: Room::default(),
            settings: SoundSettings {
                master: 1.0,
                ..default()
            },
            now_s: 10.0,
            under: false,
        };
        // Read before anything is timed.
        for name in ["t:one", "t:two", "t:three"] {
            while matches!(this.recordings.ask(name), Asked::Wait) {
                std::thread::yield_now();
            }
        }
        this
    }

    fn step(&mut self, seconds: f32, tell: impl FnOnce(&mut Plays)) {
        self.now_s += f64::from(seconds);
        let mut plays = Plays::default();
        tell(&mut plays);
        let frame = Frame {
            now_s: self.now_s,
            seconds,
            ear: Ear {
                at: EAR,
                under: self.under,
            },
            place: Place {
                world: Some(&self.world),
                walls: &self.walls,
                room: &self.room,
            },
            settings: &self.settings,
        };
        (self.voices).follow(&frame, &mut plays, &mut self.recordings, None);
    }

    fn names(&self) -> Vec<String> {
        self.voices.now().map(|told| told.sound).collect()
    }
}

fn sound(text: &str) -> Arc<Sound> {
    sounds(&[("one", text)]).sounds["t:one"].clone()
}

const PLAIN: &str = r#"(files: ["one"], heard_from: 40, at_once: 2)"#;

#[test]
fn a_sound_is_heard_until_it_ends() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    heard.step(0.1, |plays| {
        plays.push(Play::at(&plain, EAR + Vec3::X * 4.0));
    });
    let told: Vec<Told> = heard.voices.now().collect();
    assert_eq!(told.len(), 1);
    assert!(
        told[0].heard.loud > 0.7 && told[0].heard.loud < 0.9,
        "{told:?}"
    );
    for _ in 0..40 {
        heard.step(0.1, |_| {});
    }
    assert!(heard.names().is_empty());
    // Too far, or a category the player shut off: none.
    heard.step(0.1, |plays| {
        plays.push(Play::at(&plain, EAR + Vec3::X * 41.0));
    });
    heard.settings.blocks = 0.0;
    heard.step(0.1, |plays| plays.push(Play::at(&plain, EAR)));
    assert!(heard.names().is_empty());
}

#[test]
fn the_same_at_once_is_one_and_the_oldest_gives_way() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let at = |x: f32| Play::at(&plain, EAR + Vec3::X * x);
    heard.step(0.1, |plays| {
        plays.push(at(1.0));
        plays.push(at(2.0));
        plays.push(at(9.0));
    });
    assert_eq!(heard.names().len(), 2, "two are beside each other");
    heard.step(0.1, |plays| plays.push(at(3.0)));
    let left: Vec<f32> = heard.voices.now().map(|told| told.at.unwrap().x).collect();
    assert_eq!(left, [EAR.x + 9.0, EAR.x + 3.0]);
}

#[test]
fn the_faintest_gives_way_when_there_are_too_many() {
    let mut heard = Scene::new();
    heard.settings.most = 3;
    let all: Vec<Arc<Sound>> = ["a", "b", "c", "d", "e"]
        .map(|name| {
            sounds(&[(name, r#"(files: ["one"], heard_from: 40)"#)]).sounds[&format!("t:{name}")]
                .clone()
        })
        .into();
    heard.step(0.1, |plays| {
        for (one, far) in all.iter().zip([20.0, 4.0, 2.0, 30.0]) {
            plays.push(Play::at(one, EAR + Vec3::X * far));
        }
    });
    assert_eq!(
        heard.names(),
        ["t:a", "t:b", "t:c"],
        "the fourth is fainter"
    );
    heard.step(0.1, |plays| plays.push(Play::at(&all[4], EAR + Vec3::X)));
    assert_eq!(heard.names(), ["t:b", "t:c", "t:e"]);
}

/// Another recording each time, never the same twice.
#[test]
fn the_recordings_take_turns() {
    let mut dice = Dice::new(5);
    let mut last = None;
    for _ in 0..200 {
        let next = another(3, last, &mut dice);
        assert!(next < 3 && Some(next) != last);
        last = Some(next);
    }
    assert_eq!(another(1, Some(0), &mut dice), 0);
}

#[test]
fn walls_and_fluids_muffle() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let at = EAR + Vec3::X * 6.0;
    heard.step(0.1, |plays| plays.push(Play::at(&plain, at)));
    for y in 0..16 {
        for z in 0..16 {
            heard.world.set_block(BlockPos::new(11, y, z), BLOCK);
        }
    }
    let open = heard.voices.now().next().unwrap().heard;
    // Built while it plays: heard a moment later.
    heard.step(0.25, |_| {});
    let shut = heard.voices.now().next().unwrap().heard;
    assert!(shut.tones < 5_000.0 && shut.loud < open.loud, "{shut:?}");
    heard.settings.walls = false;
    heard.step(0.25, |_| {});
    assert_eq!(heard.voices.now().next().unwrap().heard.tones, ALL_TONES);
    heard.under = true;
    heard.step(0.1, |_| {});
    assert!(heard.voices.now().next().unwrap().heard.tones < 1_000.0);
}

/// Water that runs or is waded through is heard clearly from the air, what is deep in it is not.
#[test]
fn only_what_is_away_from_the_air_is_drowned() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    for x in 10..=14 {
        for y in 2..=6 {
            for z in 6..=10 {
                heard.world.set_fluid(BlockPos::new(x, y, z), FLUID);
            }
        }
    }
    heard.settings.walls = false;
    let mut tones = |at: Vec3| {
        heard.step(0.1, |plays| plays.push(Play::at(&plain, at)));
        heard.voices.recent.back().unwrap().heard.tones
    };
    assert_eq!(tones(Vec3::new(12.5, 6.5, 8.5)), ALL_TONES, "its surface");
    assert_eq!(
        tones(Vec3::new(10.5, 4.5, 8.5)),
        ALL_TONES,
        "its side, as it falls"
    );
    assert_eq!(tones(Vec3::new(12.5, 4.5, 8.5)), OTHER_SIDE.0, "deep in it");
}

#[test]
fn one_that_goes_on_is_there_as_long_as_it_is_told() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let told = |at: Vec3| GoesOn {
        sound: plain.clone(),
        at: Some(at),
        loud: 1.0,
        under: false,
    };
    for _ in 0..80 {
        heard.step(0.1, |plays| plays.goes_on("x".into(), told(EAR + Vec3::X)));
    }
    assert_eq!(heard.names(), ["t:one"], "one, longer than its recording");
    // Its place goes where it is told, and does not jump.
    heard.step(0.05, |plays| {
        plays.goes_on("x".into(), told(EAR + Vec3::X * 9.0));
    });
    let x = heard.voices.now().next().unwrap().at.unwrap().x - EAR.x;
    assert!(x > 1.5 && x < 8.0, "{x}");
    heard.step(0.1, |_| {});
    assert!(heard.names().is_empty());
}

#[test]
fn leaving_a_world_leaves_the_menus_theirs() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let menu = sounds(&[("menu", r#"(files: ["two"], category: interface)"#)]);
    let menu = menu.sounds["t:menu"].clone();
    heard.step(0.1, |plays| {
        plays.push(Play::at(&plain, EAR));
        plays.push(Play::around(&menu));
    });
    heard.voices.leave_world();
    assert_eq!(heard.names(), ["t:menu"]);
}
