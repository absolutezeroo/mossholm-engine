//! The sounds of the menus and the screens, as the theme names them ([`UiSounds`]). A press may do several
//! things in one frame, a cycler's arrow is pressed and its choice changes: the one that says the most is
//! heard, alone.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};

use super::looks::Looks;
use super::voices::{Play, Plays};
use crate::console::Console;
use crate::menu::Pause;
use crate::screens::ScreenRoot;
use crate::screens::pick::Picked;
use crate::ui::Refused;
use crate::ui::button::UiButton;
use crate::ui::theme::{UiSounds, UiTheme};

/// How long between two sounds of a slider that moves, in seconds.
const SLIDES_S: f32 = 0.06;

/// What a menu does, those that say the most last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Does {
    Slides,
    Pressed,
    Chosen,
    Toggled,
    Closed,
    Opened,
    Refused,
}

impl Does {
    fn of(self, sounds: &UiSounds) -> Option<&String> {
        let name = match self {
            Self::Slides => &sounds.slide,
            Self::Pressed => &sounds.press,
            Self::Chosen => &sounds.choose,
            Self::Toggled => &sounds.toggle,
            Self::Closed => &sounds.close,
            Self::Opened => &sounds.open,
            Self::Refused => &sounds.refused,
        };
        name.as_ref()
    }
}

/// What the menus did this frame.
#[derive(Resource, Default, Debug)]
pub(super) struct Done(Option<Does>);

impl Done {
    fn say(&mut self, does: Does) {
        self.0 = self.0.max(Some(does));
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Done>()
        .add_observer(
            |press: On<'_, '_, Activate>,
             buttons: Query<'_, '_, (), With<UiButton>>,
             mut done: ResMut<'_, Done>| {
                if buttons.contains(press.entity) {
                    done.say(Does::Pressed);
                }
            },
        )
        .add_observer(
            |_: On<'_, '_, ValueChange<bool>>, mut done: ResMut<'_, Done>| {
                done.say(Does::Toggled);
            },
        )
        .add_observer(
            |_: On<'_, '_, ValueChange<f64>>, mut done: ResMut<'_, Done>| {
                done.say(Does::Slides);
            },
        )
        .add_observer(
            |_: On<'_, '_, ValueChange<usize>>, mut done: ResMut<'_, Done>| {
                done.say(Does::Chosen);
            },
        )
        .add_observer(
            |_: On<'_, '_, ValueChange<Option<Entity>>>, mut done: ResMut<'_, Done>| {
                done.say(Does::Chosen);
            },
        )
        .add_observer(|_: On<'_, '_, Refused>, mut done: ResMut<'_, Done>| {
            done.say(Does::Refused);
        });
}

/// What was open last frame.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct WasOpen {
    paused: bool,
    console: bool,
    screen: bool,
}

impl WasOpen {
    /// What opened or closed since.
    fn to(self, now: Self) -> Option<Does> {
        let pairs = [
            (self.paused, now.paused),
            (self.console, now.console),
            (self.screen, now.screen),
        ];
        pairs
            .into_iter()
            .filter(|(was, now)| was != now)
            .map(|(_, now)| if now { Does::Opened } else { Does::Closed })
            .max()
    }
}

pub(super) fn sound(
    time: Res<'_, Time<bevy::time::Real>>,
    (theme, looks): (Option<Res<'_, UiTheme>>, Res<'_, Looks>),
    (pause, console): (
        Option<Res<'_, State<Pause>>>,
        Option<Res<'_, State<Console>>>,
    ),
    screens: Query<'_, '_, (), With<ScreenRoot>>,
    picked: Option<Res<'_, Picked>>,
    (mut done, mut plays): (ResMut<'_, Done>, ResMut<'_, Plays>),
    (mut was, mut slid_s, mut stack): (Local<'_, WasOpen>, Local<'_, f32>, Local<'_, bool>),
) {
    let now = WasOpen {
        paused: pause.is_some_and(|pause| *pause.get() != Pause::Running),
        console: console.is_some_and(|console| *console.get() == Console::Open),
        screen: !screens.is_empty(),
    };
    if let Some(does) = was.to(now) {
        done.say(does);
    }
    *was = now;
    // A stack is picked up or put down.
    let holds = picked.is_some_and(|picked| picked.is_some());
    if holds != *stack {
        done.say(Does::Chosen);
    }
    *stack = holds;
    *slid_s += time.delta_secs();
    if done.0.is_none() {
        return;
    }
    let Some(does) = done.0.take() else {
        return;
    };
    if does == Does::Slides {
        if *slid_s < SLIDES_S {
            return;
        }
        *slid_s = 0.0;
    }
    let name = theme.as_ref().and_then(|theme| does.of(&theme.sounds));
    if let Some(sound) = name.and_then(|name| looks.0.sounds.get(name)) {
        plays.push(Play::around(sound));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_says_the_most_is_heard() {
        let mut done = Done::default();
        for does in [Does::Pressed, Does::Chosen, Does::Pressed] {
            done.say(does);
        }
        assert_eq!(done.0, Some(Does::Chosen));
        done.say(Does::Refused);
        assert_eq!(done.0, Some(Does::Refused));
    }

    #[test]
    fn what_opens_and_closes_is_told_once() {
        let (none, paused) = (
            WasOpen::default(),
            WasOpen {
                paused: true,
                ..default()
            },
        );
        assert_eq!(none.to(paused), Some(Does::Opened));
        assert_eq!(paused.to(paused), None);
        assert_eq!(paused.to(none), Some(Does::Closed));
        // One closes as another opens.
        let screen = WasOpen {
            screen: true,
            ..default()
        };
        assert_eq!(paused.to(screen), Some(Does::Opened));
    }
}
