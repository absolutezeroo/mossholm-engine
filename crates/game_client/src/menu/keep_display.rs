//! "Keep this display mode?": exclusive fullscreen may show nothing on some screens, so when
//! the player switches to it in game, or changes its size, what was there before comes back
//! after [`WAIT`] unless they confirm (stage O-6 of `docs/specs/options-menu.md`). Until then
//! `client.ron` keeps the display of before ([`SettingsStore::confirm`]): a player who kills the
//! game in front of a black screen finds it back at the next start. So a mode read from the file
//! at start-up was confirmed when it was chosen: it asks nothing.

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::escape::EscapePresses;
use crate::fields::FieldType as _;
use crate::fields::SettingKey;
use crate::looks::{self, Facts, Item, Menus, Parts, Status};
use crate::schedule::ClientSet;
use crate::settings::{Save, SettingsStore, change_setting};
use crate::texts::Texts;
use crate::ui::recall::{self, SafeAnswer};
use crate::ui::theme::UiTheme;
use crate::video_options::ScreenSize;
use crate::video_options::{DisplayMode, VideoSettings};

const DISPLAY_MODE: SettingKey = SettingKey::new("video", "display_mode");
const EXCLUSIVE_SIZE: SettingKey = SettingKey::new("video", "exclusive_size");

/// What the question is about.
type Display = (DisplayMode, ScreenSize);

/// Not a setting: a wait too short, set by mistake, would make the mode impossible to choose.
const WAIT: Duration = Duration::from_secs(15);

/// The question, over every screen.
#[derive(Component)]
struct Question {
    left: Duration,
}

/// The last display known to show something: not exclusive, kept, or the start-up's.
#[derive(Resource, Default)]
struct Confirmed(Option<Display>);

#[derive(Component)]
struct Countdown;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Keep,
    Revert,
}

fn countdown(left: Duration, texts: &Texts) -> String {
    texts.say("mossholm.display.countdown", &[&left.as_secs_f32().ceil()])
}

fn display(video: &VideoSettings) -> Display {
    (video.display_mode, video.exclusive_size)
}

/// The display is to stay: it goes to the file.
fn save_display(world: &mut World) {
    if let Some(mut store) = world.get_resource_mut::<SettingsStore>() {
        store.confirm();
    }
}

/// Asks when the exclusive display is not the confirmed one; the question goes when it no
/// longer is so. Any other display is safe, and saved at once.
fn follow_display(
    video: Res<'_, VideoSettings>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    mut confirmed: ResMut<'_, Confirmed>,
    questions: Query<'_, '_, Entity, With<Question>>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    if !video.is_changed() {
        return;
    }
    let now = display(&video);
    if now.0 != DisplayMode::Exclusive || confirmed.0.is_none_or(|confirmed| confirmed == now) {
        confirmed.0 = Some(now);
        commands.queue(save_display);
        for question in &questions {
            commands.entity(question).despawn();
        }
        return;
    }
    if !questions.is_empty() {
        return;
    }
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        match action {
            "keep-display" => button.insert(Answer::Keep),
            "revert-display" => button.insert((Answer::Revert, EscapePresses::Overlay, SafeAnswer)),
            _ => return false,
        };
        true
    };
    let mark = |line: &mut EntityCommands<'_>| {
        line.insert(Countdown);
    };
    let facts = Facts {
        holds: &|_| false,
        act: &act,
        value: &|_| None,
        items: &|_| Vec::new(),
        long: None,
        widget: &|_, _, _| None,
        notice: None,
        status: Some(Status {
            words: countdown(WAIT, &texts),
            mark: &mark,
        }),
        focus: false,
        backdrop: theme.backdrop,
    };
    // Over every screen: no state's exit takes it.
    if let Some(question) = looks::spawn(&mut commands, "keep_display", (), parts, facts) {
        commands
            .entity(question)
            .insert((GlobalZIndex(1), Question { left: WAIT }));
        commands.queue(move |world: &mut World| recall::ask_over(world, question));
    }
}

fn go_back(world: &mut World) {
    let Some((mode, size)) = world.resource::<Confirmed>().0 else {
        return;
    };
    // The size first: no moment with the mode of before at the size refused.
    for (key, value) in [
        (EXCLUSIVE_SIZE, size.to_value()),
        (DISPLAY_MODE, mode.to_value()),
    ] {
        if let Err(error) = change_setting(world, key, Some(value), Save::Now) {
            warn!("the display is not set back: {error}");
        }
    }
}

fn count_down(
    time: Res<'_, Time<Real>>,
    mut questions: Query<'_, '_, (Entity, &mut Question)>,
    lines: Query<'_, '_, Entity, With<Countdown>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, mut question) in &mut questions {
        let shown = countdown(question.left, &texts);
        question.left = question.left.saturating_sub(time.delta());
        if question.left.is_zero() {
            commands.entity(entity).despawn();
            commands.queue(go_back);
            continue;
        }
        let now = countdown(question.left, &texts);
        if now != shown {
            for line in &lines {
                commands.entity(line).insert(Text::new(now.clone()));
            }
        }
    }
}

fn on_answer(
    activate: On<'_, '_, Activate>,
    answers: Query<'_, '_, &Answer>,
    questions: Query<'_, '_, Entity, With<Question>>,
    // Observers run for every button, in apps without the setting too.
    video: Option<Res<'_, VideoSettings>>,
    mut confirmed: ResMut<'_, Confirmed>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(answer) = answers.get(activate.entity) else {
        return;
    };
    // `try_`: both buttons may be pressed in one frame.
    for question in &questions {
        commands.entity(question).try_despawn();
    }
    match answer {
        Answer::Keep => {
            confirmed.0 = video.map(|video| display(&video));
            commands.queue(save_display);
        }
        Answer::Revert => commands.queue(go_back),
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Confirmed>()
        .init_resource::<Texts>()
        .init_resource::<Menus>()
        .add_systems(
            Update,
            (follow_display, count_down)
                .chain()
                .run_if(resource_exists::<VideoSettings>)
                .in_set(ClientSet::Ui),
        )
        .add_observer(on_answer);
}

#[cfg(test)]
mod tests;
