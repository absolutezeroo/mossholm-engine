//! What is drawn over the game, as opaque as the player asks (`interface.hud_opacity`), and how a paint is made less
//! opaque.
//!
//! `bevy_ui` has no opacity for a node and all that is in it: each colour is written. Who writes the colours of a display
//! knows nothing of it: what it wrote last is kept beside what was made of it ([`Faded`]), and a colour that is no longer
//! the one written here is a new whole one. The notices, the messages and what says that a display has no room stay as
//! they are: they have to be read.

use bevy::prelude::*;
use bevy::ui::UiSystems;
use game_content::screens::NEVER_HIDDEN;

use super::places::OverGame;
use super::rich::Wording;
use crate::texts::InterfaceSettings;

/// `color`, `left` of it being left, 0 to 1.
pub(super) fn faded(color: Color, left: f32) -> Color {
    color.with_alpha(color.alpha() * left)
}

pub(super) fn faded_border(whole: &BorderColor, left: f32) -> BorderColor {
    BorderColor {
        top: faded(whole.top, left),
        right: faded(whole.right, left),
        bottom: faded(whole.bottom, left),
        left: faded(whole.left, left),
    }
}

pub(super) fn faded_gradient(whole: &BackgroundGradient, left: f32) -> BackgroundGradient {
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
    now
}

pub(super) fn faded_shadow(whole: &BoxShadow, left: f32) -> BoxShadow {
    let mut now = whole.clone();
    for shadow in &mut now.0 {
        shadow.color = faded(shadow.color, left);
    }
    now
}

/// One paint of an element: whole, and as it was last written here.
#[derive(Clone, PartialEq, Debug)]
struct Paint<T> {
    whole: T,
    shown: T,
}

/// What to write in the place of `now` for `left` of it to be left, if anything; `kept` is what is known of it. A new
/// whole colour that is just what was written here is taken for it: it is shown whole, until another is written.
fn fade<T: Clone + PartialEq>(
    kept: &mut Option<Paint<T>>,
    now: &T,
    left: f32,
    faded: impl Fn(&T, f32) -> T,
) -> Option<T> {
    let whole = match kept {
        Some(kept) if kept.shown == *now => kept.whole.clone(),
        _ => now.clone(),
    };
    let shown = faded(&whole, left);
    let written = (shown != *now).then(|| shown.clone());
    *kept = Some(Paint { whole, shown });
    written
}

/// On an element of a display that is not whole: each thing it is painted with.
#[derive(Component, Clone, Default, Debug)]
pub(crate) struct Faded {
    background: Option<Paint<BackgroundColor>>,
    border: Option<Paint<BorderColor>>,
    gradient: Option<Paint<BackgroundGradient>>,
    shadow: Option<Paint<BoxShadow>>,
    picture: Option<Paint<Color>>,
    words: Option<Paint<Color>>,
    words_shadow: Option<Paint<Color>>,
    inline: Option<Paint<Color>>,
}

/// What an element may be painted with.
type Paints = (
    Option<&'static mut BackgroundColor>,
    Option<&'static mut BorderColor>,
    Option<&'static mut BackgroundGradient>,
    Option<&'static mut BoxShadow>,
    Option<&'static mut ImageNode>,
    Option<&'static mut TextColor>,
    Option<&'static mut TextShadow>,
    Option<&'static mut InlineImage>,
);

/// The same, of one element.
type PaintsOf<'w> = (
    Option<Mut<'w, BackgroundColor>>,
    Option<Mut<'w, BorderColor>>,
    Option<Mut<'w, BackgroundGradient>>,
    Option<Mut<'w, BoxShadow>>,
    Option<Mut<'w, ImageNode>>,
    Option<Mut<'w, TextColor>>,
    Option<Mut<'w, TextShadow>>,
    Option<Mut<'w, InlineImage>>,
);

impl Faded {
    /// The whole colour of words that are `now` on the element, for who writes parts of them again.
    pub(crate) fn whole_words(&self, now: Color) -> Color {
        match &self.words {
            Some(kept) if kept.shown == now => kept.whole,
            _ => now,
        }
    }

    /// Leaves `left` of all the element is painted with. Only what is not so yet is written: a paint that is written is
    /// sent to the graphics card again.
    fn write(&mut self, paints: PaintsOf<'_>, left: f32) {
        let (background, border, gradient, shadow, picture, words, words_shadow, inline) = paints;
        let colour = |color: &Color, left: f32| faded(*color, left);
        if let Some(mut paint) = background {
            let less = |whole: &BackgroundColor, left: f32| BackgroundColor(faded(whole.0, left));
            if let Some(now) = fade(&mut self.background, &paint, left, less) {
                *paint = now;
            }
        }
        if let Some(mut paint) = border
            && let Some(now) = fade(&mut self.border, &paint, left, faded_border)
        {
            *paint = now;
        }
        if let Some(mut paint) = gradient
            && let Some(now) = fade(&mut self.gradient, &paint, left, faded_gradient)
        {
            *paint = now;
        }
        if let Some(mut paint) = shadow
            && let Some(now) = fade(&mut self.shadow, &paint, left, faded_shadow)
        {
            *paint = now;
        }
        if let Some(mut paint) = picture
            && let Some(now) = fade(&mut self.picture, &paint.color, left, colour)
        {
            paint.color = now;
        }
        if let Some(mut paint) = words
            && let Some(now) = fade(&mut self.words, &paint.0, left, colour)
        {
            paint.0 = now;
        }
        if let Some(mut paint) = words_shadow
            && let Some(now) = fade(&mut self.words_shadow, &paint.color, left, colour)
        {
            paint.color = now;
        }
        if let Some(mut paint) = inline
            && let Some(now) = fade(&mut self.inline, &paint.color, left, colour)
        {
            paint.color = now;
        }
    }
}

/// Makes what the displays are painted with as opaque as the player asks; nothing is looked at while that is whole.
fn follow(
    settings: Option<Res<'_, InterfaceSettings>>,
    displays: Query<'_, '_, (Entity, &OverGame)>,
    children: Query<'_, '_, &Children>,
    any: Query<'_, '_, (), With<Faded>>,
    mut paints: Query<'_, '_, (Paints, Option<&mut Faded>)>,
    mut commands: Commands<'_, '_>,
) {
    let left = settings.map_or(1.0, |settings| settings.hud_opacity);
    let whole = !left.is_finite() || left >= 1.0;
    if whole && any.is_empty() {
        return;
    }
    let left = if whole { 1.0 } else { left.max(0.0) };
    for (root, display) in &displays {
        if NEVER_HIDDEN.contains(&display.id.as_str()) {
            continue;
        }
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((paints, faded)) = paints.get_mut(entity) else {
                continue;
            };
            match faded {
                Some(mut faded) => {
                    faded.write(paints, left);
                    if whole {
                        commands.entity(entity).try_remove::<Faded>();
                    }
                }
                None if whole => {}
                None => {
                    let mut faded = Faded::default();
                    faded.write(paints, left);
                    commands.entity(entity).try_insert(faded);
                }
            }
        }
    }
}

/// When the colours of the displays are given their opacity: what draws them in `PostUpdate` runs before.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Fading;

pub fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        // In the frame that drew them, once their sentences are written.
        follow
            .in_set(Fading)
            .after(Wording)
            .before(UiSystems::Content),
    );
}

#[cfg(test)]
mod tests;
