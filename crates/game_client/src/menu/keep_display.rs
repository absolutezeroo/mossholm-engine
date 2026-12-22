//! "Keep this display mode?": exclusive fullscreen may show nothing on some screens, so when
//! the player switches to it in game, the mode before comes back after [`WAIT`] unless they
//! confirm (stage O-6 of `docs/specs/options-menu.md`). A mode read from the file at start-up
//! was confirmed when it was chosen: it asks nothing.

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::title::text;
use crate::schedule::ClientSet;
use crate::settings::{FieldValue, Save, SettingKey, change_setting};
use crate::ui::button::button;
use crate::ui::theme::UiTheme;
use crate::video::{DisplayMode, VideoSettings};

const DISPLAY_MODE: SettingKey = SettingKey::new("video", "display_mode");

/// Not a setting: a wait too short, set by mistake, would make the mode impossible to choose.
const WAIT: Duration = Duration::from_secs(15);

/// The question, over every screen.
#[derive(Component)]
struct Question {
    before: DisplayMode,
    left: Duration,
}

#[derive(Component)]
struct Countdown;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Keep,
    Revert,
}

fn countdown(left: Duration) -> String {
    format!(
        "The previous mode comes back in {} s",
        left.as_secs_f32().ceil()
    )
}

/// Asks when the mode becomes exclusive; the question goes when it no longer is.
fn follow_mode(
    video: Res<'_, VideoSettings>,
    theme: Res<'_, UiTheme>,
    mut last: Local<'_, Option<DisplayMode>>,
    questions: Query<'_, '_, Entity, With<Question>>,
    mut commands: Commands<'_, '_>,
) {
    let mode = video.display_mode;
    let Some(before) = last.replace(mode).filter(|before| *before != mode) else {
        return;
    };
    for question in &questions {
        commands.entity(question).despawn();
    }
    if mode != DisplayMode::Exclusive {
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
            Question { before, left: WAIT },
        ))
        .with_children(|question| {
            question.spawn(text(
                "Keep this display mode?",
                theme.title_font_size * 0.6,
                theme.text,
            ));
            question.spawn((
                text(countdown(WAIT), theme.row_font_size, theme.notice_text),
                Countdown,
            ));
            question.spawn((button("keep-display", "Keep", &theme), Answer::Keep));
            question.spawn((button("revert-display", "Go back", &theme), Answer::Revert));
        });
}

fn go_back(commands: &mut Commands<'_, '_>, before: DisplayMode) {
    let value = FieldValue::Text(before.name().to_owned());
    commands.queue(move |world: &mut World| {
        if let Err(error) = change_setting(world, DISPLAY_MODE, Some(value), Save::Now) {
            warn!("the display mode is not set back: {error}");
        }
    });
}

fn count_down(
    time: Res<'_, Time<Real>>,
    mut questions: Query<'_, '_, (Entity, &mut Question, &Children)>,
    lines: Query<'_, '_, (), With<Countdown>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, mut question, children) in &mut questions {
        let shown = countdown(question.left);
        question.left = question.left.saturating_sub(time.delta());
        if question.left.is_zero() {
            commands.entity(entity).despawn();
            go_back(&mut commands, question.before);
            continue;
        }
        let now = countdown(question.left);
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
    questions: Query<'_, '_, &Question>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((answer, parent)) = answers.get(activate.entity) else {
        return;
    };
    let Ok(question) = questions.get(parent.parent()) else {
        return;
    };
    // `try_`: both buttons may be pressed in one frame.
    commands.entity(parent.parent()).try_despawn();
    if *answer == Answer::Revert {
        go_back(&mut commands, question.before);
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (follow_mode, count_down)
            .chain()
            .run_if(resource_exists::<VideoSettings>)
            .in_set(ClientSet::Ui),
    )
    .add_observer(on_answer);
}

#[cfg(test)]
mod tests;
