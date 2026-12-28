//! How a button passes from what one state shows to what another does, when its look says that takes time
//! or that a state changes what is inside it.
//!
//! What is shown is a **share of each state**, five numbers whose sum is 1: the textures, the theme's
//! colour, the words and their place are all mixed by them. A passage takes the shares there are to the state
//! that comes. So one interrupted goes on from exactly what is seen, whatever states it was between, and in as
//! much of its time as there is way left.
//!
//! The textures are one over the other, the one at rest on the button itself and each other one on a node
//! made with the button, which nothing is picked on. The button's own node is never written: what a click falls on
//! stays where it is. The state itself (`face::read`) does not wait for any of this.
//!
//! A button that has arrived is left alone: nothing of it is written, so nothing is laid out nor sent to the
//! graphics card again.

use bevy::prelude::*;
use bevy::ui::UiTransform;
use game_content::screens::{ButtonMotion, ButtonStates, StateLook};

use super::face::{ButtonFace, ButtonPictures, FACES, fill};
use crate::texts::InterfaceSettings;
use crate::ui::look::text_colour;
use crate::ui::theme::UiTheme;

/// How much of each state is shown, in the order of [`FACES`].
type Shares = [f32; FACES.len()];

/// All of `face`.
fn only(face: ButtonFace) -> Shares {
    FACES.map(|other| if other == face { 1.0 } else { 0.0 })
}

/// What a state makes of what is inside the button.
#[derive(Clone, Copy, Default, Debug)]
struct Inside {
    /// The colour of the words; their own without.
    words: Option<Color>,
    shift: Vec2,
}

/// A texture of the button, from the lowest.
#[derive(Debug)]
struct Layer {
    node: Entity,
    /// Whether each state shows it.
    of: [bool; FACES.len()],
}

#[derive(Component, Debug)]
pub(crate) struct Passage {
    motion: ButtonMotion,
    insides: [Inside; FACES.len()],
    layers: Vec<Layer>,
    words: Vec<(Entity, Color)>,
    children: Vec<Entity>,
    shares: Shares,
    from: Shares,
    /// `None` until the button has a state: the first one takes no time.
    to: Option<ButtonFace>,
    /// Seconds since it left `from`, and how many it takes.
    gone: f32,
    lasts: f32,
}

impl Passage {
    fn has_arrived(&self, face: ButtonFace) -> bool {
        self.to == Some(face) && self.shares == only(face)
    }

    /// Goes `delta` seconds on toward `face`; at once with `less` motion.
    fn advance(&mut self, face: ButtonFace, delta: f32, less: bool) {
        let end = only(face);
        if self.to != Some(face) {
            let ms = match face {
                _ if self.to.is_none() => 0,
                ButtonFace::Resting => self.motion.normal,
                ButtonFace::Hovered => self.motion.hover,
                ButtonFace::Pressed | ButtonFace::Selected => self.motion.pressed,
                ButtonFace::Disabled => self.motion.disabled,
            };
            let there: f32 = std::iter::zip(self.shares, end)
                .map(|(share, end)| share * end)
                .sum();
            self.from = self.shares;
            self.to = Some(face);
            self.gone = 0.0;
            self.lasts = f32::from(ms) / 1000.0 * (1.0 - there);
        }
        self.gone += delta;
        if less || self.gone >= self.lasts {
            self.shares = end;
            return;
        }
        let at = self.motion.curve.at(self.gone / self.lasts);
        let mut from = self.from.into_iter();
        self.shares = end.map(|end| {
            let from = from.next().unwrap_or_default();
            from + (end - from) * at
        });
    }

    /// How opaque each layer is for all of them together to show their shares: what is over one hides as much
    /// of it.
    fn opacities(&self) -> impl Iterator<Item = (Entity, f32)> {
        let mut under = 0.0;
        self.layers.iter().map(move |layer| {
            let own: f32 = std::iter::zip(layer.of, self.shares)
                .filter_map(|(shows, share)| shows.then_some(share))
                .sum();
            under += own;
            (layer.node, if own > 0.0 { own / under } else { 0.0 })
        })
    }

    fn shift(&self) -> Vec2 {
        std::iter::zip(self.insides, self.shares)
            .map(|(inside, share)| inside.shift * share)
            .sum()
    }

    /// The colour of words that are `own` at rest.
    fn words(&self, own: Color) -> Color {
        mix(self.shares, |state| {
            self.insides
                .get(state)
                .and_then(|inside| inside.words)
                .unwrap_or(own)
        })
    }
}

/// The colours of the states, each in its share. Exactly the one of a state alone.
fn mix(shares: Shares, colour: impl Fn(usize) -> Color) -> Color {
    let mut mixed = Vec4::ZERO;
    for (state, share) in shares.into_iter().enumerate() {
        if share == 1.0 {
            return colour(state);
        }
        if share > 0.0 {
            mixed += colour(state).to_srgba().to_vec4() * share;
        }
    }
    Srgba::from_vec4(mixed).into()
}

/// Gives `button`, built with all that is inside it, the passages of its look.
pub(crate) fn give(
    world: &mut World,
    button: Entity,
    states: Option<&ButtonStates>,
    motion: Option<ButtonMotion>,
) {
    let theme = world.resource::<UiTheme>().clone();
    let states = states.cloned().unwrap_or_default();
    let inside = |state: Option<&StateLook>| {
        state.map_or_else(Inside::default, |state| Inside {
            words: (state.text.as_deref())
                .map(|colour| text_colour(Some(colour), &theme, theme.text)),
            shift: state
                .shift
                .map_or(Vec2::ZERO, |at| Vec2::new(f32::from(at.x), f32::from(at.y))),
        })
    };
    let insides = FACES.map(|face| match face {
        ButtonFace::Resting => Inside::default(),
        ButtonFace::Hovered => inside(states.hover.as_ref()),
        ButtonFace::Pressed | ButtonFace::Selected => inside(states.pressed.as_ref()),
        ButtonFace::Disabled => inside(states.disabled.as_ref()),
    });
    let children = world.get::<Children>(button);
    let children: Vec<Entity> = children.map_or_else(Vec::new, |children| children.to_vec());
    let mut words = Vec::new();
    let mut left = children.clone();
    while let Some(entity) = left.pop() {
        if let (Some(_), Some(colour)) = (world.get::<Text>(entity), world.get::<TextColor>(entity))
        {
            words.push((entity, colour.0));
        }
        if let Some(children) = world.get::<Children>(entity) {
            left.extend(children.to_vec());
        }
        // What is moved a little out of the button is not clicked there.
        world.entity_mut(entity).insert(Pickable::IGNORE);
    }
    let layers = layers(world, button);
    if let Ok(mut button) = world.get_entity_mut(button) {
        button.insert(Passage {
            motion: motion.unwrap_or_default(),
            insides,
            layers,
            words,
            children,
            shares: only(ButtonFace::Resting),
            from: only(ButtonFace::Resting),
            to: None,
            gone: 0.0,
            lasts: 0.0,
        });
    }
}

/// The textures of `button`, each once: a node over its own for each one it does not show at rest.
fn layers(world: &mut World, button: Entity) -> Vec<Layer> {
    let Some(pictures) = world.get::<ButtonPictures>(button) else {
        return Vec::new();
    };
    let textures = FACES.map(|face| pictures.of(face).clone());
    let (Some(own), Some(node)) = (
        world.get::<ImageNode>(button).cloned(),
        world.get::<Node>(button).cloned(),
    ) else {
        return Vec::new();
    };
    // Placed from inside the border, which the texture covers.
    let out = |side: Val| match side {
        Val::Px(width) => Val::Px(-width),
        _ => Val::ZERO,
    };
    let mut layers: Vec<Layer> = Vec::new();
    for (index, texture) in textures.iter().enumerate() {
        if textures.iter().take(index).any(|before| before == texture) {
            continue;
        }
        let node = if index == 0 {
            button
        } else {
            let layer = (
                Node {
                    position_type: PositionType::Absolute,
                    left: out(node.border.left),
                    right: out(node.border.right),
                    top: out(node.border.top),
                    bottom: out(node.border.bottom),
                    ..default()
                },
                ImageNode {
                    image: texture.clone(),
                    ..own.clone()
                },
                // Under the words, which stay the first inside the button.
                ZIndex(-1),
                Visibility::Hidden,
                Pickable::IGNORE,
                ChildOf(button),
            );
            world.spawn(layer).id()
        };
        layers.push(Layer {
            node,
            of: textures.each_ref().map(|other| other == texture),
        });
    }
    layers
}

/// Takes each button that is not there yet toward its state.
pub(super) fn follow(
    time: Res<'_, Time<Real>>,
    settings: Option<Res<'_, InterfaceSettings>>,
    theme: Res<'_, UiTheme>,
    mut buttons: Query<'_, '_, (Entity, &ButtonFace, &mut Passage, &mut BackgroundColor)>,
    mut layers: Query<'_, '_, (&mut ImageNode, &mut Visibility)>,
    mut words: Query<'_, '_, &mut TextColor>,
    mut places: Query<'_, '_, &mut UiTransform>,
) {
    let less = settings.is_some_and(|settings| settings.less_motion);
    for (button, face, mut passage, mut colour) in &mut buttons {
        if passage.has_arrived(*face) {
            continue;
        }
        passage.advance(*face, time.delta_secs(), less);
        let passage = passage.into_inner();
        let wanted = mix(passage.shares, |state| {
            FACES
                .get(state)
                .map_or(theme.button, |face| fill(*face, &theme))
        });
        colour.set_if_neq(BackgroundColor(wanted));
        for (layer, opacity) in passage.opacities() {
            if let Ok((mut picture, mut visibility)) = layers.get_mut(layer) {
                let tint = Color::WHITE.with_alpha(opacity);
                if picture.color != tint {
                    picture.color = tint;
                }
                // The button itself is always there, its texture seen through or not.
                if layer != button {
                    visibility.set_if_neq(if opacity > 0.0 {
                        Visibility::Inherited
                    } else {
                        Visibility::Hidden
                    });
                }
            }
        }
        for (word, own) in &passage.words {
            if let Ok(mut colour) = words.get_mut(*word) {
                colour.set_if_neq(TextColor(passage.words(*own)));
            }
        }
        let shift = passage.shift();
        for child in &passage.children {
            if let Ok(mut place) = places.get_mut(*child) {
                place.set_if_neq(UiTransform::from_translation(Val2::px(shift.x, shift.y)));
            }
        }
    }
}

#[cfg(test)]
mod tests;
