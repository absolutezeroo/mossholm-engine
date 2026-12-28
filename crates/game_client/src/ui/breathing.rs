//! What breathes in a menu (`breathes` in its look): the opacity of an element's own picture and box, which goes down and
//! back. Only colours are written: nothing is laid out again.
//!
//! It is whole while the window is not the one in use, and with less motion, as if its look said nothing. Those of one menu,
//! built in one frame, go together.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use game_content::screens::Breathing;

use crate::texts::InterfaceSettings;

/// On an element that breathes.
#[derive(Component, Debug)]
pub(crate) struct Breathes {
    /// How long a breath lasts, in seconds, and what is left at the least, 0 to 1.
    lasts: f32,
    least: f32,
    /// How far it is in the one it is at, in seconds.
    gone: f32,
    /// What it is painted with, whole: read once, when all of it is there.
    whole: Option<Painted>,
}

/// What an element may be painted with.
#[derive(Clone, Debug)]
struct Painted {
    background: Option<BackgroundColor>,
    border: Option<BorderColor>,
    gradient: Option<BackgroundGradient>,
    shadow: Option<BoxShadow>,
    picture: Option<Color>,
}

impl Breathes {
    pub(crate) fn new(said: Breathing) -> Self {
        Self {
            lasts: f32::from(said.ms.max(1)) / 1000.0,
            least: f32::from(said.least) / 100.0,
            gone: 0.0,
            whole: None,
        }
    }

    /// What is left of it now, 0 to 1: slow at both ends.
    fn left(&self) -> f32 {
        let down = 0.5 - 0.5 * (std::f32::consts::TAU * self.gone / self.lasts).cos();
        1.0 - (1.0 - self.least) * down
    }
}

fn faded(color: Color, left: f32) -> Color {
    color.with_alpha(color.alpha() * left)
}

fn follow(
    time: Res<'_, Time<Real>>,
    settings: Option<Res<'_, InterfaceSettings>>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    mut breathing: Query<
        '_,
        '_,
        (
            &mut Breathes,
            Option<&mut BackgroundColor>,
            Option<&mut BorderColor>,
            Option<&mut BackgroundGradient>,
            Option<&mut BoxShadow>,
            Option<&mut ImageNode>,
        ),
    >,
) {
    let still = settings.is_some_and(|settings| settings.less_motion)
        || windows.iter().any(|window| !window.focused);
    for (mut breathes, background, border, gradient, shadow, picture) in &mut breathing {
        let breathes = &mut *breathes;
        // The first frame shows it whole.
        breathes.gone = if still || breathes.whole.is_none() {
            0.0
        } else {
            (breathes.gone + time.delta_secs()) % breathes.lasts
        };
        let left = breathes.left();
        let whole = breathes.whole.get_or_insert_with(|| Painted {
            background: background.as_deref().copied(),
            border: border.as_deref().copied(),
            gradient: gradient.as_deref().cloned(),
            shadow: shadow.as_deref().cloned(),
            picture: picture.as_deref().map(|picture| picture.color),
        });
        if let (Some(mut shown), Some(whole)) = (background, whole.background) {
            shown.set_if_neq(BackgroundColor(faded(whole.0, left)));
        }
        if let (Some(mut shown), Some(whole)) = (border, whole.border) {
            shown.set_if_neq(BorderColor {
                top: faded(whole.top, left),
                right: faded(whole.right, left),
                bottom: faded(whole.bottom, left),
                left: faded(whole.left, left),
            });
        }
        if let (Some(mut shown), Some(whole)) = (gradient, &whole.gradient) {
            let mut now = whole.clone();
            for gradient in &mut now.0 {
                let stops = match gradient {
                    Gradient::Linear(linear) => &mut linear.stops,
                    Gradient::Radial(radial) => &mut radial.stops,
                    // No look says one.
                    Gradient::Conic(_) => continue,
                };
                for stop in stops {
                    stop.color = faded(stop.color, left);
                }
            }
            shown.set_if_neq(now);
        }
        if let (Some(mut shown), Some(whole)) = (shadow, &whole.shadow) {
            let mut now = whole.clone();
            for shadow in &mut now.0 {
                shadow.color = faded(shadow.color, left);
            }
            shown.set_if_neq(now);
        }
        if let (Some(mut shown), Some(whole)) = (picture, whole.picture) {
            let now = faded(whole, left);
            if shown.color != now {
                shown.color = now;
            }
        }
    }
}

/// When what breathes is painted.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Breathed;

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        follow
            .run_if(any_with_component::<Breathes>)
            // Both write colours, never of the same nodes.
            .after(super::appear::follow)
            .in_set(Breathed)
            .in_set(crate::schedule::ClientSet::Motion),
    );
}

#[cfg(test)]
mod tests;
