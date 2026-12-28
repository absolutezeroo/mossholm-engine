//! What a button shows of its state, in a menu as in a screen of a pack: [`ButtonFace`] is that state,
//! read from the widget and then painted, as the theme's colour and as the texture a look gives it.
//!
//! The two are apart so that how a state is painted can change without what decides it. A change of state
//! writes a colour and a handle the button already holds: nothing is loaded nor built again, and the
//! node, which is what a click falls on, keeps its size. The focus is no state: it is an outline
//! (`ui::focus`) over any of them.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed, Selected};
use game_content::screens::ButtonTextures;

use super::UiButton;
use super::passage::Passage;
use crate::ui::theme::UiTheme;

/// The state a button shows. Every [`UiButton`] has one.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum ButtonFace {
    #[default]
    Resting,
    Hovered,
    /// Held down.
    Pressed,
    /// The one chosen among several, as a tab: it stays so. It looks as held down, so far.
    Selected,
    Disabled,
}

/// Every state.
pub(super) const FACES: [ButtonFace; 5] = [
    ButtonFace::Resting,
    ButtonFace::Hovered,
    ButtonFace::Pressed,
    ButtonFace::Selected,
    ButtonFace::Disabled,
];

/// The theme's colour of a button in the state `face`.
pub(super) fn fill(face: ButtonFace, theme: &UiTheme) -> Color {
    match face {
        ButtonFace::Resting => theme.button,
        ButtonFace::Hovered => theme.button_hovered,
        ButtonFace::Pressed | ButtonFace::Selected => theme.button_pressed,
        ButtonFace::Disabled => theme.button_disabled,
    }
}

impl ButtonFace {
    /// The first that holds: disabled, pressed, selected, hovered, at rest.
    fn of(disabled: bool, pressed: bool, selected: bool, hovered: bool) -> Self {
        if disabled {
            Self::Disabled
        } else if pressed {
            Self::Pressed
        } else if selected {
            Self::Selected
        } else if hovered {
            Self::Hovered
        } else {
            Self::Resting
        }
    }
}

/// The textures of a button's states, over the theme's colours. All are held from the moment the button
/// is built, so that none is read from the disk when its state comes.
#[derive(Component, Debug)]
pub(crate) struct ButtonPictures {
    resting: Handle<Image>,
    hovered: Handle<Image>,
    pressed: Handle<Image>,
    disabled: Handle<Image>,
}

impl ButtonPictures {
    /// Those `textures` names, found by `image`; a state it leaves out shows the normal one.
    pub(crate) fn new(textures: &ButtonTextures, image: impl Fn(&str) -> Handle<Image>) -> Self {
        let of = |own: &Option<String>| image(own.as_deref().unwrap_or(&textures.normal));
        Self {
            resting: image(&textures.normal),
            hovered: of(&textures.hover),
            pressed: of(&textures.pressed),
            disabled: of(&textures.disabled),
        }
    }

    pub(super) fn of(&self, face: ButtonFace) -> &Handle<Image> {
        match face {
            ButtonFace::Resting => &self.resting,
            ButtonFace::Hovered => &self.hovered,
            ButtonFace::Pressed | ButtonFace::Selected => &self.pressed,
            ButtonFace::Disabled => &self.disabled,
        }
    }
}

/// Reads each button's state. A menu holds a few buttons, the options'
/// longest page a hundred or so: all are checked every frame (removals of `Pressed` need no separate
/// detection).
pub(super) fn read(
    mut buttons: Query<
        '_,
        '_,
        (
            Has<InteractionDisabled>,
            Has<Pressed>,
            Has<Selected>,
            &Hovered,
            &mut ButtonFace,
        ),
        With<UiButton>,
    >,
) {
    for (disabled, pressed, selected, hovered, mut face) in &mut buttons {
        face.set_if_neq(ButtonFace::of(disabled, pressed, selected, hovered.get()));
    }
}

/// Paints each button as its state: written only where it changes. Those with a [`Passage`] are painted by it.
pub(super) fn paint(
    theme: Res<'_, UiTheme>,
    mut buttons: Query<
        '_,
        '_,
        (
            &ButtonFace,
            &mut BackgroundColor,
            Option<(&ButtonPictures, &mut ImageNode)>,
        ),
        (With<UiButton>, Without<Passage>),
    >,
) {
    for (face, mut colour, pictures) in &mut buttons {
        colour.set_if_neq(BackgroundColor(fill(*face, &theme)));
        if let Some((pictures, mut shown)) = pictures {
            let wanted = pictures.of(*face);
            if shown.image != *wanted {
                shown.image = wanted.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests;
