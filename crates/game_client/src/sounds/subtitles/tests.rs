//! Which sounds are written, how the same ones join, where the arrow points, and the list itself.

use std::sync::Arc;

use game_content::sounds::Sound;

use super::*;
use crate::app_state::AppState;
use crate::content::default_content_dir;
use crate::sounds::tests::sounds;

/// A sound of `category` that says `t.sound.<words>`.
fn sound(words: &str, category: &str) -> Arc<Sound> {
    let file = format!(r#"(files: ["one"], says: "t.sound.{words}", category: {category})"#);
    sounds(&[("one", &file)]).sounds["t:one"].clone()
}

fn spoken(sound: &Arc<Sound>, when_s: f64) -> Spoken {
    Spoken {
        sound: Arc::clone(sound),
        at: None,
        own: false,
        when_s,
    }
}

fn shown() -> SubtitleSettings {
    SubtitleSettings {
        shown: true,
        ..SubtitleSettings::default()
    }
}

/// What the lines say, without what begins them all, and how many times.
fn lines(subtitles: &Subtitles) -> Vec<(&str, u32)> {
    (subtitles.rows.iter())
        .map(|row| (row.says.strip_prefix("t.sound.").unwrap(), row.times))
        .collect()
}

#[test]
fn the_same_words_are_one_line_that_stays_a_moment_after_the_last() {
    let (step, door) = (sound("step", "players"), sound("door", "blocks"));
    let (mut subtitles, settings) = (Subtitles::default(), shown());
    // One event that starts two sounds is told once.
    subtitles.step(&[spoken(&step, 1.0), spoken(&step, 1.0)], &settings, 1.0);
    subtitles.step(&[spoken(&door, 1.5)], &settings, 1.5);
    assert_eq!(lines(&subtitles), [("step", 1), ("door", 1)]);
    subtitles.step(&[spoken(&step, 2.0)], &settings, 2.0);
    assert_eq!(lines(&subtitles), [("step", 2), ("door", 1)]);
    subtitles.step(&[], &settings, 4.6);
    assert_eq!(lines(&subtitles), [("step", 2)]);
    subtitles.step(&[], &settings, 5.0);
    assert!(lines(&subtitles).is_empty());
}

#[test]
fn one_from_afar_is_written_when_it_is_heard() {
    let (mut subtitles, settings) = (Subtitles::default(), shown());
    subtitles.step(&[spoken(&sound("boom", "weather"), 3.0)], &settings, 1.0);
    assert!(lines(&subtitles).is_empty());
    subtitles.step(&[], &settings, 3.0);
    assert_eq!(lines(&subtitles), [("boom", 1)]);
}

#[test]
fn the_player_chooses_which_are_written() {
    let (step, menu) = (sound("step", "players"), sound("menu", "interface"));
    let own = Spoken {
        own: true,
        ..spoken(&step, 1.0)
    };
    let written = |settings: &SubtitleSettings, one: &Spoken| {
        let mut subtitles = Subtitles::default();
        subtitles.step(std::slice::from_ref(one), settings, 1.0);
        !subtitles.rows.is_empty()
    };
    assert!(written(&shown(), &spoken(&step, 1.0)));
    assert!(!written(&shown(), &own), "its own steps say nothing new");
    let own_too = SubtitleSettings {
        own: true,
        ..shown()
    };
    assert!(written(&own_too, &own));
    let no_players = SubtitleSettings {
        players: false,
        ..own_too.clone()
    };
    assert!(!written(&no_players, &own));
    assert!(!written(&own_too, &spoken(&menu, 1.0)));
}

#[test]
fn the_oldest_gives_its_line_when_there_are_too_many() {
    let all = ["a", "b", "c"].map(|words| sound(words, "blocks"));
    let settings = SubtitleSettings { most: 2, ..shown() };
    let mut subtitles = Subtitles::default();
    subtitles.step(
        &[spoken(&all[0], 1.0), spoken(&all[1], 1.1)],
        &settings,
        1.1,
    );
    subtitles.step(&[spoken(&all[0], 1.3)], &settings, 1.3);
    subtitles.step(&[spoken(&all[2], 1.4)], &settings, 1.4);
    assert_eq!(lines(&subtitles), [("a", 2), ("c", 1)]);
}

/// Yaw 0 looks toward -Z, its right is +X, and it turns to the left as it grows.
#[test]
fn the_arrow_points_from_where_one_looks() {
    let ear = Vec3::new(10.0, 5.0, 10.0);
    let to = |yaw: f32, pitch: f32, x: f32, z: f32| {
        let looks = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
        way(ear, looks, Some(ear + Vec3::new(x, 3.0, z)))
    };
    assert_eq!(to(0.0, 0.0, 0.0, -9.0), "\u{2191}");
    assert_eq!(to(0.0, 0.0, 9.0, 0.0), "\u{2192}");
    assert_eq!(to(0.0, 0.0, 0.0, 9.0), "\u{2193}");
    assert_eq!(to(0.0, 0.0, -9.0, 0.0), "\u{2190}");
    assert_eq!(to(0.0, 0.0, 9.0, -9.0), "\u{2197}");
    // Turned to the left, what was ahead is on the right.
    assert_eq!(to(90.0, 0.0, 0.0, -9.0), "\u{2192}");
    // Straight down, it still knows its right.
    assert_eq!(to(0.0, -90.0, 9.0, 0.0), "\u{2192}");
    assert_eq!(to(0.0, 0.0, 1.0, 0.0), "", "here");
    assert_eq!(way(ear, Quat::IDENTITY, None), "", "all around");
}

#[test]
fn the_list_follows_the_lines() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
    ))
    .add_sub_state::<ClientPhase>()
    .init_resource::<Texts>()
    .init_resource::<Voices>()
    .init_resource::<Subtitles>()
    .insert_resource(shown())
    .add_systems(Update, follow.run_if(in_state(ClientPhase::InGame)));
    let (menus, _, problems) = looks::load(&default_content_dir());
    assert!(problems.is_empty(), "{problems:?}");
    app.insert_resource(menus);
    app.update();
    (app.world_mut().resource_mut::<NextState<AppState>>()).set(AppState::Session);
    app.update();
    (app.world_mut().resource_mut::<NextState<ClientPhase>>()).set(ClientPhase::InGame);
    app.update();
    app.world_mut()
        .spawn((Camera3d::default(), GlobalTransform::default()));

    // The voices' clock stands still here: what is told at 0 stays.
    let told = |app: &mut App, one: Spoken| {
        let mut subtitles = app.world_mut().resource_mut::<Subtitles>();
        subtitles.waiting.push(one);
        app.update();
    };
    let values = |app: &mut App| {
        let mut texts = app.world_mut().query::<(&MenuValue, &Text)>();
        let mut found: Vec<(String, String)> = (texts.iter(app.world()))
            .map(|(value, text)| (value.0.clone(), text.0.clone()))
            .collect();
        found.sort();
        found
    };
    let owned = |all: [(&str, &str); 3]| all.map(|(a, b)| (a.to_owned(), b.to_owned()));
    let door = sound("door", "blocks");
    let right = Spoken {
        at: Some(Vec3::X * 9.0),
        ..spoken(&door, 0.0)
    };
    told(&mut app, right);
    assert_eq!(
        values(&mut app),
        owned([
            ("times", ""),
            ("way", "\u{2192}"),
            ("words", "t.sound.door")
        ])
    );
    let list = |app: &mut App| {
        let mut lists = app.world_mut().query_filtered::<Entity, With<Listed>>();
        lists.iter(app.world()).collect::<Vec<_>>()
    };
    let first = list(&mut app);
    assert_eq!(first.len(), 1);
    // It moves and comes again: the same list, its words written in place.
    app.world_mut().resource_mut::<Subtitles>().rows[0].last_s = -1.0;
    let behind = Spoken {
        at: Some(Vec3::Z * 9.0),
        ..spoken(&door, 0.0)
    };
    told(&mut app, behind);
    assert_eq!(list(&mut app), first);
    assert_eq!(
        values(&mut app),
        owned([
            ("times", "x2"),
            ("way", "\u{2193}"),
            ("words", "t.sound.door")
        ])
    );
    // Turned off, nothing is left of it.
    app.world_mut().resource_mut::<SubtitleSettings>().shown = false;
    app.update();
    assert!(list(&mut app).is_empty() && values(&mut app).is_empty());
}

/// Whoever reads the sounds misses none of the shipped ones, but those of the menus, which it sees.
#[test]
fn every_shipped_sound_says_what_it_is() {
    let folder = default_content_dir();
    let looks = crate::content::load_sound_looks(&folder, None).unwrap();
    let (languages, errors) = crate::content::load_languages(&folder);
    assert!(errors.is_empty(), "{errors:?}");
    for sound in looks.sounds.sounds.values() {
        let says = sound.says.as_deref();
        if sound.category == Category::Interface {
            assert_eq!(says, None, "{}", sound.name);
            continue;
        }
        let worded = says.is_some_and(|key| languages.has("en", key));
        assert!(worded, "{}: {says:?} has no words", sound.name);
    }
}
