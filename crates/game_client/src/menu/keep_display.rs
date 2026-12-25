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
use super::title::text;
use crate::schedule::ClientSet;
use crate::settings::fields::FieldType as _;
use crate::settings::{Save, SettingKey, SettingsStore, change_setting};
use crate::texts::Texts;
use crate::ui::button::button;
use crate::ui::theme::UiTheme;
use crate::video::screens::ScreenSize;
use crate::video::{DisplayMode, VideoSettings};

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
    theme: Res<'_, UiTheme>,
    mut confirmed: ResMut<'_, Confirmed>,
    questions: Query<'_, '_, Entity, With<Question>>,
    texts: Res<'_, Texts>,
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
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(theme.gap),
                ..default()
            },
            BackgroundColor(theme.backdrop),
            GlobalZIndex(1),
            Question { left: WAIT },
        ))
        .with_children(|question| {
            question.spawn(text(
                texts.get("mossholm.display.question"),
                theme.title_font_size * 0.6,
                theme.text,
            ));
            question.spawn((
                text(
                    countdown(WAIT, &texts),
                    theme.row_font_size,
                    theme.notice_text,
                ),
                Countdown,
            ));
            question.spawn((
                button("keep-display", texts.get("mossholm.display.keep"), &theme),
                Answer::Keep,
            ));
            question.spawn((
                button(
                    "revert-display",
                    texts.get("mossholm.display.go_back"),
                    &theme,
                ),
                Answer::Revert,
                EscapePresses::Overlay,
            ));
        });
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
    mut questions: Query<'_, '_, (Entity, &mut Question, &Children)>,
    lines: Query<'_, '_, (), With<Countdown>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, mut question, children) in &mut questions {
        let shown = countdown(question.left, &texts);
        question.left = question.left.saturating_sub(time.delta());
        if question.left.is_zero() {
            commands.entity(entity).despawn();
            commands.queue(go_back);
            continue;
        }
        let now = countdown(question.left, &texts);
        if now != shown {
            for line in children.iter().filter(|child| lines.contains(*child)) {
                commands.entity(line).insert(Text::new(now.clone()));
            }
        }
    }
}

fn on_answer(
    activate: On<'_, '_, Activate>,
    answers: Query<'_, '_, (&Answer, &ChildOf)>,
    // Observers run for every button, in apps without the setting too.
    video: Option<Res<'_, VideoSettings>>,
    mut confirmed: ResMut<'_, Confirmed>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((answer, parent)) = answers.get(activate.entity) else {
        return;
    };
    // `try_`: both buttons may be pressed in one frame.
    commands.entity(parent.parent()).try_despawn();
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
