use super::*;
use crate::particle_options::Amount;
use crate::particles::tests::effects;

/// Solid under a height, a fluid under another, lit alike everywhere.
struct Flat {
    ground: f32,
    fluid: f32,
}

impl Ground for Flat {
    fn solid(&self, at: Vec3) -> bool {
        at.y <= self.ground
    }

    fn fluid(&self, at: Vec3) -> bool {
        at.y <= self.fluid
    }

    fn light(&self, cell: BlockPos) -> u32 {
        cell.y.rem_euclid(16) as u32
    }
}

const EMPTY: Flat = Flat {
    ground: -1e9,
    fluid: -1e9,
};
const GROUND: Flat = Flat {
    ground: 0.0,
    fluid: -1e9,
};

struct Scene {
    pool: Pool,
    looks: Looks,
    settings: ParticleSettings,
    ground: Flat,
}

impl Scene {
    fn new(ground: Flat, files: &[(&str, &str)]) -> Self {
        Self {
            pool: Pool::default(),
            looks: Looks {
                particles: effects(files),
                ..default()
            },
            settings: ParticleSettings::default(),
            ground,
        }
    }

    fn with(&mut self, act: impl FnOnce(&mut Pool, &Around<'_, Flat>)) {
        let around = Around {
            ground: &self.ground,
            looks: &self.looks,
            paint: Paint {
                looks: None,
                pixels: None,
            },
            settings: &self.settings,
            eye: Vec3::ZERO,
        };
        act(&mut self.pool, &around);
    }

    /// Starts the effect `t:one` at `at`.
    fn start(&mut self, at: Vec3) {
        let effect = self.looks.particles.effects["t:one"].clone();
        let start = Start::new(&effect, Place::point(at), None);
        self.with(|pool, around| pool.start(&start, around));
    }

    fn go(&mut self, seconds: f32) {
        // Steps of 1/64: whole numbers of them add up to what they should.
        for _ in 0..(seconds * 64.0).round() as usize {
            self.with(|pool, around| pool.advance(1.0 / 64.0, around));
        }
    }

    fn only(&self) -> &Particle {
        let [one] = self.pool.all.as_slice() else {
            panic!("{} particles", self.pool.len());
        };
        one
    }
}

#[test]
fn they_come_and_go() {
    let mut scene = Scene::new(EMPTY, &[("one", "(emitters: [(count: 5, life_s: 1)])")]);
    scene.start(Vec3::ZERO);
    assert_eq!(scene.pool.len(), 5);
    scene.go(0.9);
    assert_eq!(scene.pool.len(), 5);
    scene.go(0.2);
    assert_eq!(scene.pool.len(), 0);
}

#[test]
fn some_come_later_or_little_by_little() {
    let file = "(emitters: [(delay_s: 0.5), (count: 0, per_s: 10, lasts_s: 1, life_s: 9)])";
    let mut scene = Scene::new(EMPTY, &[("one", file)]);
    scene.start(Vec3::ZERO);
    assert_eq!(scene.pool.len(), 0);
    scene.go(3.0);
    // The first one ended, and those given off are 10 on average.
    assert!((4..=18).contains(&scene.pool.len()), "{}", scene.pool.len());
    assert!(scene.pool.sources.is_empty());
    let there = scene.pool.len();
    scene.go(1.0);
    assert_eq!(scene.pool.len(), there, "no more of them");
}

/// Nothing grows without end, whatever a file asks for.
#[test]
fn there_are_never_too_many() {
    let mut scene = Scene::new(
        EMPTY,
        &[(
            "one",
            "(matters: warning, emitters: [(count: 64, life_s: 30), (delay_s: 9)])",
        )],
    );
    for _ in 0..3000 {
        scene.start(Vec3::ZERO);
    }
    assert_eq!(scene.pool.len(), MOST);
    assert_eq!(scene.pool.sources.len(), MOST_SOURCES);
    scene.settings.most = 10;
    scene.pool.clear();
    scene.start(Vec3::ZERO);
    assert_eq!(scene.pool.len(), 10);
    scene.pool.clear();
    scene.settings.amount = Amount::Off;
    scene.start(Vec3::ZERO);
    assert!(scene.pool.all.is_empty() && scene.pool.sources.is_empty());
}

#[test]
fn what_is_too_far_does_not_start() {
    let mut scene = Scene::new(EMPTY, &[("one", "(seen_from: 8, emitters: [()])")]);
    scene.start(Vec3::X * 9.0);
    scene.start(Vec3::splat(f32::NAN));
    assert_eq!(scene.pool.len(), 0);
    scene.start(Vec3::X * 7.0);
    assert_eq!(scene.pool.len(), 1);
}

#[test]
fn it_falls_and_stays_on_the_ground() {
    let file = "(emitters: [(gravity: 10, life_s: 9, speed: 1, toward: (1, 0, 0))])";
    let mut scene = Scene::new(GROUND, &[("one", file)]);
    scene.start(Vec3::Y * 2.0);
    scene.go(0.5);
    let falls = scene.only();
    // 2 - 10 × 0.5² / 2, a little less for the steps.
    assert!((0.6..0.85).contains(&falls.at.y), "{}", falls.at);
    assert!(!falls.rests);
    scene.go(1.0);
    let lies = scene.only().at;
    assert!((0.0..0.05).contains(&lies.y), "{lies}");
    scene.go(1.0);
    assert_eq!(scene.only().at, lies);
}

/// Fast as it is, it does not go through.
#[test]
fn it_does_not_go_through_the_ground() {
    let file = "(emitters: [(speed: 20, toward: (0, -1, 0), life_s: 9)])";
    let mut scene = Scene::new(GROUND, &[("one", file)]);
    scene.start(Vec3::Y * 5.0);
    scene.go(2.0);
    assert!(
        (0.0..0.05).contains(&scene.only().at.y),
        "{}",
        scene.only().at
    );
    // One that starts inside goes out of it.
    let file = "(emitters: [(speed: 2, toward: (0, 1, 0), life_s: 9)])";
    let mut scene = Scene::new(GROUND, &[("one", file)]);
    scene.start(Vec3::NEG_Y);
    scene.go(1.0);
    assert!(scene.only().at.y > 0.9, "{}", scene.only().at);
}

#[test]
fn it_bounces_lower_each_time_then_lies() {
    let file = "(emitters: [(gravity: 20, at_blocks: bounces(0.5), life_s: 30)])";
    let mut scene = Scene::new(GROUND, &[("one", file)]);
    scene.start(Vec3::Y * 2.0);
    scene.go(0.6);
    assert!(scene.only().speed.y > 0.0 || scene.only().at.y > 0.05);
    let mut highest = 0.0_f32;
    for _ in 0..64 {
        scene.go(1.0 / 64.0);
        highest = highest.max(scene.only().at.y);
    }
    assert!((0.1..1.0).contains(&highest), "{highest}");
    scene.go(6.0);
    assert!(scene.only().rests);
}

/// A drop: it ends on the ground, where its splash starts once; the splash starts nothing.
#[test]
fn an_end_starts_another_effect() {
    let files = [
        (
            "one",
            r#"(emitters: [(gravity: 10, at_blocks: ends, at_contact: ["splash"], life_s: 9)])"#,
        ),
        ("splash", "(emitters: [(count: 3, size: 0.5, life_s: 9)])"),
    ];
    let mut scene = Scene::new(GROUND, &files);
    scene.start(Vec3::Y);
    scene.go(2.0);
    assert_eq!(scene.pool.len(), 3);
    assert!(
        scene
            .pool
            .all
            .iter()
            .all(|one| one.size == 0.5 && one.at.y < 0.1)
    );
}

#[test]
fn what_floats_stops_on_a_fluid() {
    let water = || Flat {
        ground: -5.0,
        fluid: 0.0,
    };
    let falls = |at_fluids: &str| {
        let file =
            format!("(emitters: [(gravity: 5, speed: 0, life_s: 60, at_fluids: {at_fluids})])");
        let mut scene = Scene::new(water(), &[("one", &file)]);
        scene.start(Vec3::Y);
        scene.go(4.0);
        scene.pool.all.first().map(|one| one.at.y)
    };
    let floats = falls("stops").unwrap();
    assert!((-0.2..0.05).contains(&floats), "{floats}");
    assert_eq!(falls("ends"), None);
    assert!(falls("through").unwrap() < -4.9);
    // From under: a bubble ends as it gets out.
    let file = "(emitters: [(speed: 2, toward: (0, 1, 0), life_s: 60, at_fluids: ends)])";
    let mut scene = Scene::new(water(), &[("one", file)]);
    scene.start(Vec3::NEG_Y * 3.0);
    scene.go(1.0);
    assert_eq!(scene.pool.len(), 1);
    scene.go(1.0);
    assert_eq!(scene.pool.len(), 0);
}

/// Two effects that only start each other a finite number of times, thousands of them at once.
#[test]
fn a_crowd_of_ends_is_bounded() {
    let files = [
        (
            "one",
            r#"(matters: warning, emitters: [(count: 64, life_s: 0.05, at_end: ["two"])])"#,
        ),
        ("two", "(emitters: [(count: 64, life_s: 9)])"),
    ];
    let mut scene = Scene::new(EMPTY, &files);
    // Past the places of any warning, 6 of each in those kept for first signs.
    for _ in 0..90 {
        scene.start(Vec3::ZERO);
    }
    assert_eq!(scene.pool.len(), MOST);
    scene.go(1.0);
    assert!(scene.pool.len() <= MOST);
}

#[test]
fn the_farthest_seen_through_is_drawn_first() {
    let mut scene = Scene::new(EMPTY, &[("one", "(emitters: [(drawn: soft)])")]);
    for x in [2.0, 9.0, 4.0] {
        scene.start(Vec3::X * x);
    }
    let shown = scene.pool.shown(Vec3::ZERO, Shine::Full);
    let places: Vec<f32> = shown.blended.iter().map(|one| one.at.x).collect();
    assert_eq!(places, [9.0, 4.0, 2.0]);
    assert!(shown.cut.is_empty());
}

#[test]
fn a_face_is_just_out_of_its_block() {
    let place = Place::on(Vec3::ZERO, Vec3::ONE, Face::NegY);
    assert!(place.low.y < 0.0 && place.low.y == place.high.y);
    assert_eq!((place.low.x, place.high.x), (0.0, 1.0));
    assert_eq!(place.core, Vec3::splat(0.5));
    let place = Place::on(Vec3::ZERO, Vec3::ONE, Face::PosX);
    assert!(place.low.x > 1.0 && place.low.x == place.high.x);
}

#[test]
fn it_goes_where_it_is_told_within_the_spread() {
    let mut dice = Dice::new(5);
    for _ in 0..500 {
        let way = about(Vec3::Y, 0.5, &mut dice);
        assert!((way.length() - 1.0).abs() < 1e-3);
        assert!(way.angle_between(Vec3::Y) <= 0.501, "{way}");
        assert!((any_way(&mut dice).length() - 1.0).abs() < 1e-3);
    }
}

/// It comes back where it was: a sway does not carry it away.
#[test]
fn a_sway_goes_and_comes_back() {
    let sway = Sway {
        blocks: 1.0,
        every_s: 2.0,
    };
    let (mut at, mut farthest) = (Vec3::ZERO, 0.0_f32);
    for step in 0..2000 {
        at += sways(sway, step as f32 / 1000.0, 0.0) / 1000.0;
        farthest = farthest.max(at.length());
    }
    assert!(at.length() < 0.01, "{at}");
    assert!((0.45..0.55).contains(&farthest), "{farthest}");
}

/// What flies out of a block just broken is lit as its neighbours, before its own light is known; in the
/// dark it stays dark.
#[test]
fn a_cell_without_light_takes_that_of_its_neighbours() {
    let cell = BlockPos::new(1, 2, 3);
    let lit = |of: BlockPos, light: Light| {
        light_in(cell, move |at| {
            Some(if at == of { light } else { Light::default() })
        })
    };
    assert_eq!(lit(cell, [0, 1, 0, 0]), Some([0, 1, 0, 0]));
    let above = Face::PosY.neighbor(cell);
    let beside = Face::NegX.neighbor(cell);
    assert_eq!(lit(above, [9, 0, 0, 15]), Some([8, 0, 0, 15]));
    assert_eq!(lit(above, [0, 0, 0, 12]), Some([0, 0, 0, 11]));
    assert_eq!(lit(beside, [0, 0, 3, 15]), Some([0, 0, 2, 14]));
    let far = BlockPos::new(9, 9, 9);
    assert_eq!(lit(far, [15; 4]), Some(Light::default()));
    assert_eq!(light_in(cell, |_| None), None);
}

/// What only decorates gives way first, from afar before near; the last places are for what warns.
#[test]
fn a_warning_always_finds_room() {
    let files = [
        (
            "dust",
            "(matters: decor, emitters: [(count: 10, life_s: 30)])",
        ),
        ("chips", "(emitters: [(count: 10, life_s: 30)])"),
        (
            "flame",
            "(matters: warning, emitters: [(count: 10, life_s: 30)])",
        ),
    ];
    let mut scene = Scene::new(EMPTY, &files);
    scene.settings.most = 100;
    // Until no more of it comes.
    let fill = |scene: &mut Scene, name: &str, away: f32| {
        let effect = scene.looks.particles.effects[name].clone();
        let start = Start::new(&effect, Place::point(Vec3::X * away), None);
        for _ in 0..20 {
            scene.with(|pool, around| pool.start(&start, around));
        }
        scene.pool.len()
    };
    assert_eq!(fill(&mut scene, "t:dust", 32.0), 30);
    assert_eq!(fill(&mut scene, "t:dust", 0.0), 60);
    assert_eq!(fill(&mut scene, "t:chips", 32.0), 90);
    assert_eq!(fill(&mut scene, "t:dust", 0.0), 90);
    assert_eq!(fill(&mut scene, "t:flame", 32.0), 100);
    // Fewer are shown, but for the warnings; none when they are off.
    scene.pool.clear();
    scene.settings.amount = Amount::Reduced;
    let once = |scene: &mut Scene, name: &str| {
        scene.pool.clear();
        let effect = scene.looks.particles.effects[name].clone();
        let start = Start::new(&effect, Place::point(Vec3::ZERO), None);
        scene.with(|pool, around| pool.start(&start, around));
        scene.pool.len()
    };
    assert!((3..=4).contains(&once(&mut scene, "t:chips")));
    assert_eq!(once(&mut scene, "t:flame"), 10);
    scene.settings.amount = Amount::Off;
    assert_eq!(once(&mut scene, "t:flame"), 0);
}

/// Twenty dangers at once where there is hardly any room, each asking for far more than its share: every one shows
/// something, whichever started first, at once as little by little.
#[test]
fn each_of_many_warnings_shows_something() {
    const MANY: usize = 20;
    for says in [
        "count: 100, life_s: 30",
        "per_s: 200, lasts_s: 9, life_s: 30",
    ] {
        for backward in [false, true] {
            let warning = format!("(matters: warning, emitters: [({says})])");
            let files = [
                ("chips", "(emitters: [(count: 200, life_s: 30)])"),
                ("trap", warning.as_str()),
            ];
            let mut scene = Scene::new(EMPTY, &files);
            let start = |scene: &mut Scene, name: &str, at: Vec3| {
                let effect = scene.looks.particles.effects[name].clone();
                let start = Start::new(&effect, Place::point(at), None);
                scene.with(|pool, around| pool.start(&start, around));
            };
            for _ in 0..40 {
                start(&mut scene, "t:chips", Vec3::ZERO);
            }
            let others = scene.pool.len();
            assert!(others > MOST * 8 / 10, "{others}");
            let place = |one: usize| Vec3::X * (1 + one) as f32;
            let mut order: Vec<usize> = (0..MANY).collect();
            if backward {
                order.reverse();
            }
            for one in order {
                start(&mut scene, "t:trap", place(one));
            }
            scene.go(0.25);
            let mut shown = [0; MANY];
            for one in &scene.pool.all {
                let at = (one.at.x.round() as usize).saturating_sub(1);
                if one.effect.name == "t:trap" {
                    shown[at] += 1;
                }
            }
            assert!(shown.iter().all(|&count| count >= 3), "{says}: {shown:?}");
            assert!(scene.pool.len() <= MOST);
        }
    }
}

/// `name`: how many there are, how many started, and what did not come.
fn told(scene: &Scene, name: &str) -> (usize, u64, Vec<(Why, u64)>) {
    let there = scene.pool.there();
    let one = there.iter().find(|one| one.row.name == name).unwrap();
    (one.now, one.row.starts, one.row.refused().collect())
}

#[test]
fn each_effect_tells_what_it_came_to() {
    let files = [
        (
            "one",
            r#"(seen_from: 8, emitters: [(count: 4, life_s: 0.1, at_end: ["two"]), (delay_s: 9)])"#,
        ),
        ("two", "(emitters: [(life_s: 9)])"),
    ];
    let mut scene = Scene::new(EMPTY, &files);
    scene.settings.most = 3;
    scene.settings.kept_for_warnings = 0.0;
    scene.start(Vec3::X * 9.0);
    scene.start(Vec3::ZERO);
    let refused = vec![(Why::TooFar, 1), (Why::Room, 1)];
    assert_eq!(told(&scene, "t:one"), (3, 1, refused));
    scene.pool.tally.timed = true;
    scene.go(1.0);
    // Each of the three that ended started another.
    assert_eq!(told(&scene, "t:two"), (3, 3, vec![]));
    let there = scene.pool.there();
    assert_eq!(there[0].row.name, "t:two", "the most first");
    assert!(there[0].row.a_frame > std::time::Duration::ZERO);
    let one = there.iter().find(|one| one.row.name == "t:one").unwrap();
    assert_eq!((one.now, one.emitters, one.row.born), (0, 1, 3));
}

/// A row of blocks that change together gives what a few do, and as much again once the time is over.
#[test]
fn one_effect_starts_apart_from_itself() {
    let file = "(apart: (blocks: 5, seconds: 0.25), emitters: [(life_s: 9)])";
    let mut scene = Scene::new(EMPTY, &[("one", file)]);
    let row = |scene: &mut Scene| {
        for x in 0..20_u8 {
            scene.start(Vec3::X * f32::from(x));
        }
    };
    row(&mut scene);
    // At 0, 5, 10 and 15.
    assert_eq!(told(&scene, "t:one"), (4, 4, vec![(Why::Beside, 16)]));
    scene.go(0.25);
    row(&mut scene);
    assert_eq!(told(&scene, "t:one"), (8, 8, vec![(Why::Beside, 32)]));
}

/// Set aside, the others do not come; what the one kept starts does.
#[test]
fn one_effect_is_looked_at_alone() {
    let files = [
        ("one", r#"(emitters: [(life_s: 0.1, at_end: ["two"])])"#),
        ("two", "(emitters: [(life_s: 9)])"),
    ];
    let mut scene = Scene::new(EMPTY, &files);
    let two = scene.looks.particles.effects["t:two"].clone();
    let start = Start::new(&two, Place::point(Vec3::X * 5.0), None);
    scene.with(|pool, around| pool.start(&start, around));
    scene.start(Vec3::NEG_Z * 5.0);
    let ahead = |scene: &Scene, way| scene.pool.looked_at(Vec3::ZERO, way);
    assert_eq!(ahead(&scene, Vec3::NEG_Z).as_deref(), Some("t:one"));
    assert_eq!(ahead(&scene, Vec3::X).as_deref(), Some("t:two"));
    assert_eq!(ahead(&scene, Vec3::Y), None);
    scene.go(0.5);
    let kept = ahead(&scene, Vec3::NEG_Z).unwrap();
    assert_eq!(kept, "t:one", "the one that began it");

    scene.pool.keep_only(Some(Only::effect(kept)));
    assert_eq!(scene.pool.len(), 0);
    scene.with(|pool, around| pool.start(&start, around));
    scene.start(Vec3::NEG_Z * 5.0);
    scene.go(0.5);
    assert_eq!(told(&scene, "t:two"), (1, 3, vec![(Why::SetAside, 1)]));
    // Only what starts there.
    scene.pool.keep_only(Some(Only {
        effect: None,
        near: Some((Vec3::X * 5.0, 1.0)),
    }));
    scene.start(Vec3::NEG_Z * 5.0);
    assert_eq!(scene.pool.len(), 0);
    scene.start(Vec3::X * 5.5);
    assert_eq!(scene.pool.len(), 1);
    scene.pool.keep_only(None);
    scene.start(Vec3::NEG_Z * 5.0);
    assert_eq!(scene.pool.len(), 1);
}

#[test]
fn what_shines_may_be_softer_or_steady() {
    let file = "(emitters: [(drawn: add, glow: 1, life_s: 9)])";
    let mut scene = Scene::new(EMPTY, &[("one", file)]);
    scene.start(Vec3::ZERO);
    let drawn = |shine| {
        let shown = scene.pool.shown(Vec3::ZERO, shine);
        let one = &shown.blended[0];
        (one.adds, one.opacity, one.glow)
    };
    assert_eq!(drawn(Shine::Full), (true, 1.0, 1.0));
    assert_eq!(drawn(Shine::Soft), (true, 0.5, 0.6));
    assert_eq!(drawn(Shine::Steady), (false, 1.0, 0.4));
    assert_eq!(Shine::Soft.images(20.0), 3.0);
    assert_eq!(Shine::Steady.images(20.0), 0.0);
}
