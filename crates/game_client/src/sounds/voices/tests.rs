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
        let folder = default_content_dir().join("mossholm_survival/assets/audio");
        let read = |file: &str| std::fs::read(folder.join(file)).unwrap().into();
        let files = ["t:one", "t:two", "t:three"].map(str::to_owned);
        let files = files.map(|name| (name, read("mhx_chimes_1.ogg")));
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
            in_words: true,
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

/// As many sounds, each its own: `t:o0`, `t:o1`..., or `t:w0`, `t:w1`... for those that warn.
fn many(count: usize, warns: bool) -> Vec<Arc<Sound>> {
    let one = |number: usize| {
        let name = format!("{}{number}", if warns { "w" } else { "o" });
        let file = format!(r#"(files: ["one"], heard_from: 40, warns: {warns})"#);
        sounds(&[(name.as_str(), file.as_str())]).sounds[&format!("t:{name}")].clone()
    };
    (0..count).map(one).collect()
}

/// What does not warn never takes the room kept, however loud; what warns takes it, then that of the others,
/// however faint, and of its own kind that of a fainter one alone.
#[test]
fn room_is_kept_for_what_warns() {
    let mut heard = Scene::new();
    heard.settings.most = 8;
    heard.settings.kept_for_warnings = 0.25;
    assert_eq!(heard.settings.most_others(), 6);
    let plays = |sounds: &[Arc<Sound>], far: f32| -> Vec<Play> {
        let at = EAR + Vec3::X * far;
        sounds.iter().map(|one| Play::at(one, at)).collect()
    };
    let count = |heard: &Scene, warns: bool| {
        let here = heard.voices.now();
        here.filter(|told| told.warns == warns).count()
    };
    let (others, warnings) = (many(9, false), many(10, true));
    let start = |heard: &mut Scene, all: Vec<Play>| {
        heard.step(0.01, |plays| {
            all.into_iter().for_each(|play| plays.push(play));
        });
    };
    start(&mut heard, plays(&others[..8], 2.0));
    assert_eq!(count(&heard, false), 6, "two places stay free");
    start(&mut heard, plays(&warnings[..3], 30.0));
    assert_eq!((count(&heard, false), count(&heard, true)), (5, 3));
    assert_eq!(heard.voices.unheard().warnings(), 0);
    // A louder one takes the place of another that does not warn, never of a faint warning.
    start(&mut heard, plays(&others[8..], 1.0));
    assert_eq!((count(&heard, false), count(&heard, true)), (5, 3));
    assert!(heard.names().contains(&"t:o8".to_owned()));
    // Once all of them warn, the faintest is the one that is lost, and it is counted.
    start(&mut heard, plays(&warnings[3..8], 20.0));
    assert_eq!((count(&heard, false), count(&heard, true)), (0, 8));
    start(&mut heard, plays(&warnings[8..9], 35.0));
    assert!(!heard.names().contains(&"t:w8".to_owned()));
    start(&mut heard, plays(&warnings[9..], 1.0));
    assert!(heard.names().contains(&"t:w9".to_owned()));
    assert_eq!(count(&heard, true), 8);
    assert_eq!(heard.voices.unheard().warnings(), 2);
}

/// One that warns and goes on where it is not heard waits for free room: it silences nothing that is heard.
#[test]
fn a_warning_that_is_not_heard_silences_nothing() {
    let mut heard = Scene::new();
    heard.settings.most = 8;
    heard.settings.kept_for_warnings = 0.0;
    let (others, warning) = (many(8, false), many(1, true).remove(0));
    heard.step(0.01, |plays| {
        for one in &others {
            plays.push(Play::at(one, EAR + Vec3::X * 2.0));
        }
    });
    assert_eq!(heard.names().len(), 8);
    for (loud, there) in [(0.0, false), (1.0, true)] {
        heard.step(0.01, |plays| {
            let goes_on = GoesOn {
                sound: warning.clone(),
                at: Some(EAR + Vec3::X * 2.0),
                loud,
                under: false,
            };
            plays.goes_on("x".into(), goes_on);
        });
        assert_eq!(heard.names().contains(&"t:w0".to_owned()), there, "{loud}");
    }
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

/// Why each of the last ones is not heard, the latest first.
fn whys(heard: &Scene) -> Vec<Why> {
    heard.voices.unheard().last().map(|one| one.why).collect()
}

#[test]
fn one_that_is_not_heard_says_why() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let at = |x: f32| Play::at(&plain, EAR + Vec3::X * x);
    heard.step(0.1, |plays| {
        plays.push(at(41.0));
        plays.push(at(1.0));
        plays.push(at(2.0));
    });
    assert_eq!(whys(&heard), [Why::Same, Why::TooFar]);
    // Two of it at once, no more: the oldest goes.
    heard.step(0.1, |plays| {
        plays.push(at(9.0));
        plays.push(at(20.0));
    });
    assert_eq!(whys(&heard)[0], Why::AtOnce);
    heard.settings.blocks = 0.0;
    heard.step(0.1, |plays| plays.push(at(1.0)));
    assert_eq!(whys(&heard)[0], Why::Shut);

    // One that goes on is asked for at each frame, and counted at none.
    let going = GoesOn {
        sound: plain.clone(),
        at: None,
        loud: 1.0,
        under: false,
    };
    for _ in 0..5 {
        heard.step(0.1, |plays| plays.goes_on("x".into(), going.clone()));
    }
    let unheard = heard.voices.unheard();
    assert_eq!(unheard.going().len(), 1);
    assert_eq!(unheard.going()[0].why, Why::Shut);
    let counts: Vec<(Why, u64)> = unheard.counts().collect();
    let once = [Why::Shut, Why::TooFar, Why::Same, Why::AtOnce].map(|why| (why, 1));
    assert_eq!(counts, once);
    heard.step(0.1, |_| {});
    assert!(heard.voices.unheard().going().is_empty());

    heard.voices.leave_world();
    assert!(whys(&heard).is_empty());
}

#[test]
fn a_louder_one_that_takes_a_place_is_told() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let other = sounds(&[("other", PLAIN)]).sounds["t:other"].clone();
    heard.settings.most = 1;
    heard.step(0.1, |plays| {
        plays.push(Play::at(&plain, EAR + Vec3::X * 20.0));
    });
    heard.step(0.1, |plays| {
        plays.push(Play::at(&other, EAR + Vec3::X * 30.0));
    });
    assert_eq!(whys(&heard), [Why::Faintest]);
    heard.step(0.1, |plays| plays.push(Play::at(&other, EAR + Vec3::X)));
    assert_eq!(whys(&heard), [Why::GaveWay, Why::Faintest]);
}

#[test]
fn more_than_a_frame_takes_is_counted() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    heard.step(0.1, |plays| {
        for _ in 0..MOST_PLAYS + 3 {
            plays.push(Play::at(&plain, EAR));
        }
    });
    let counts: Vec<(Why, u64)> = heard.voices.unheard().counts().collect();
    let same = u64::try_from(MOST_PLAYS - 1).unwrap();
    assert_eq!(counts, [(Why::Same, same), (Why::Crowded, 3)]);

    // One that warns is among them all the same.
    let warns = many(1, true).remove(0);
    let mut heard = Scene::new();
    heard.step(0.1, |plays| {
        for _ in 0..MOST_PLAYS {
            plays.push(Play::at(&plain, EAR));
        }
        plays.push(Play::at(&warns, EAR));
    });
    assert_eq!(heard.names(), ["t:one", "t:w0"]);
}

/// A rule that starts what the client already does by itself.
#[test]
fn one_told_by_the_server_and_started_here_too_is_noticed() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    let here = |x: f32| Play::at(&plain, EAR + Vec3::X * x);
    let told = |x: f32| Play {
        from_server: true,
        ..here(x)
    };
    let twice = |heard: &Scene| heard.voices.unheard().twice().0;
    // Two of the client's own are not it, nor one of the server's elsewhere.
    heard.step(0.1, |plays| {
        plays.push(here(1.0));
        plays.push(here(8.0));
        plays.push(told(20.0));
    });
    assert_eq!(twice(&heard), 0);
    // A journey later.
    heard.step(0.3, |plays| plays.push(told(1.0)));
    assert_eq!(heard.voices.unheard().twice(), (1, Some("t:one")));
    // Each is the other of one alone, and only for a moment.
    heard.step(0.1, |plays| plays.push(told(1.0)));
    heard.step(2.0, |plays| plays.push(told(8.0)));
    assert_eq!(twice(&heard), 1);
}

#[test]
fn the_shares_of_a_sound_make_how_loud_it_is() {
    let (mut heard, plain) = (Scene::new(), sound(PLAIN));
    heard.settings.blocks = 0.5;
    heard.step(0.1, |plays| {
        plays.push(Play::at(&plain, EAR + Vec3::X * 10.0).loud(0.8));
    });
    let told = heard.voices.now().next().unwrap();
    let shares = told.shares;
    assert_eq!((shares.asked, shares.between), (0.8, 1.0));
    assert_eq!((shares.distance, shares.setting), (0.5625, 0.25));
    let product = shares.asked * shares.distance * shares.between * shares.setting;
    assert!((told.heard.loud - product).abs() < 1e-6);
}

/// Who shuts the sound off reads it all the same, from where it would be heard.
#[test]
fn a_sound_is_told_in_words_even_when_it_is_shut_off() {
    let says = r#"(files: ["one"], heard_from: 40, says: "t.sound.one")"#;
    let (mut heard, says, plain) = (Scene::new(), sound(says), sound(PLAIN));
    let said = |heard: &Scene| -> Vec<(Option<Vec3>, f64)> {
        let said = heard.voices.said().iter();
        said.map(|one| (one.at, one.when_s - heard.now_s)).collect()
    };
    let (near, far) = (EAR + Vec3::X * 4.0, EAR + Vec3::X * 34.0);
    for shut in [false, true] {
        heard.settings.master = if shut { 0.0 } else { 1.0 };
        heard.step(1.0, |plays| {
            plays.push(Play::at(&says, near));
            plays.push(Play::at(&plain, near));
            plays.push(Play::at(&says, far));
            plays.push(Play::at(&says, EAR + Vec3::X * 41.0));
        });
        let told = said(&heard);
        assert_eq!(told.len(), 2, "shut: {shut}, {told:?}");
        assert_eq!(told[0], (Some(near), 0.0));
        assert_eq!(told[1].0, Some(far));
        assert!(
            (told[1].1 - 0.1).abs() < 1e-4,
            "it takes its time: {told:?}"
        );
        heard.step(0.1, |_| {});
        assert!(said(&heard).is_empty(), "once");
    }
    // One that goes on, as it begins, and again once it has stopped.
    let going = |heard: &mut Scene, there: bool| {
        heard.step(0.1, |plays| {
            if there {
                let one = GoesOn {
                    sound: says.clone(),
                    at: None,
                    loud: 1.0,
                    under: false,
                };
                plays.goes_on("x".into(), one);
            }
        });
        said(heard).len()
    };
    let told = [true, true, false, true, true].map(|there| going(&mut heard, there));
    assert_eq!(told, [1, 0, 0, 1, 0]);
}
