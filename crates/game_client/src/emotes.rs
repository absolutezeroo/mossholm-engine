//! The emotes this client's player asks for (ADR 0074): a wheel shown while its key is held, that the
//! mouse picks from and that lets go plays, `ClientIntent::Emote` (`net::emotes`). The server plays or
//! refuses; what is played comes back as any player's (`game_net::PlayerEmote`).
//!
//! - It offers the emotes the packs of this client give a look to, [`PER_PAGE`] at a time (the mouse's
//!   wheel turns the pages), and "stop" while one is played. An emote the server does not have is
//!   refused there.
//! - While it is up the player still walks (`PlayerControls::walks`), but the mouse neither turns the
//!   camera, nor mines, nor places. The cursor stays as it is: only the mouse's movement is read.
//! - The pause menu or a screen opened over it closes it, as leaving the window does, and nothing is
//!   played. The console's key does nothing meanwhile.

use std::f32::consts::TAU;

use bevy::input::keyboard::KeyboardFocusLost;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use game_net::PlayerEmote;
use game_protocol::EmoteName;

use crate::ClientPhase;
use crate::character::CharacterKit;
use crate::input::{Actions, action};
use crate::net::emotes::AskEmote;
use crate::player::control::LocalPlayer;
use crate::player::input_gate::{MouseTaken, PlayerControls};
use crate::schedule::ClientSet;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

/// The emotes a page holds: a quarter of a turn has two.
const PER_PAGE: usize = 8;
/// How far from the centre the pointer picks something, as a share of the wheel's radius.
const PICKS_FROM: f32 = 0.35;

/// The wheel, while it is up: its root node.
#[derive(Component, Clone, PartialEq, Default, Debug)]
#[require(Picked, MouseTaken)]
pub struct EmoteWheel {
    /// `None` stops the one played.
    entries: Vec<Option<EmoteName>>,
    /// From the centre, to the right and down, in shares of the wheel's radius: at most 1 long.
    pointer: Vec2,
}

/// What the wheel shows, which is drawn again when it changes.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Picked {
    page: usize,
    /// Its place on the page.
    place: Option<usize>,
}

impl EmoteWheel {
    fn pages(&self) -> usize {
        self.entries.len().div_ceil(PER_PAGE).max(1)
    }

    fn page(&self, page: usize) -> &[Option<EmoteName>] {
        self.entries.chunks(PER_PAGE).nth(page).unwrap_or_default()
    }

    /// Moves the pointer by `moved`.
    fn point(&mut self, moved: Vec2) {
        self.pointer = (self.pointer + moved).clamp_length_max(1.0);
    }

    /// The place the pointer is on, on a page; `None` near the centre.
    fn place(&self, page: usize) -> Option<usize> {
        let count = self.page(page).len();
        if count == 0 || self.pointer.length() < PICKS_FROM {
            return None;
        }
        // Clockwise from the top, in shares of a turn.
        let turn = f32::atan2(self.pointer.x, -self.pointer.y).rem_euclid(TAU) / TAU;
        // From 0 to `count`, which is the first place again.
        Some((turn * count as f32).round() as usize % count)
    }

    fn picked(&self, picked: Picked) -> Option<&Option<EmoteName>> {
        self.page(picked.page).get(picked.place?)
    }
}

/// Where the place `place` of `count` is around the centre: to the right and down, 1 long.
fn way_to(place: usize, count: usize) -> Vec2 {
    let turn = place as f32 / count.max(1) as f32 * TAU;
    Vec2::new(turn.sin(), -turn.cos())
}

/// What the player reads of an emote: `my_mod.emote.bow` in the language files, else its name.
fn label(emote: Option<&EmoteName>, texts: &Texts) -> String {
    let Some(name) = emote.map(EmoteName::as_str) else {
        return texts.get("mossholm.emotes.stop");
    };
    let (pack, stem) = name.split_once(':').unwrap_or(("", name));
    texts
        .find(&format!("{pack}.emote.{stem}"))
        .unwrap_or_else(|| stem.replace('_', " "))
}

pub(crate) fn plugin(app: &mut App) {
    crate::input::ensure(app);
    app.add_message::<AskEmote>()
        .add_message::<KeyboardFocusLost>()
        .init_resource::<Texts>()
        .init_resource::<UiTheme>()
        .add_systems(
            Update,
            (
                (open, turn)
                    .chain()
                    .in_set(ClientSet::Controls)
                    .run_if(in_state(ClientPhase::InGame)),
                draw.in_set(ClientSet::Ui),
            ),
        );
}

fn open(
    actions: Actions<'_, '_>,
    controls: PlayerControls<'_, '_>,
    kit: Option<Res<'_, CharacterKit>>,
    own: Query<'_, '_, &PlayerEmote, With<LocalPlayer>>,
    mut commands: Commands<'_, '_>,
) {
    if !actions.just_pressed(action::EMOTES) || !controls.active() {
        return;
    }
    let Some(clips) = kit.as_ref().and_then(|kit| kit.clips.as_ref()) else {
        return;
    };
    let plays = own.iter().any(|emote| emote.played.is_some());
    let entries: Vec<_> = (plays.then_some(None).into_iter())
        .chain(clips.emotes().filter_map(EmoteName::new).map(Some))
        .collect();
    if entries.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("Emote wheel"),
        EmoteWheel {
            entries,
            pointer: Vec2::ZERO,
        },
        DespawnOnExit(ClientPhase::InGame),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        Pickable::IGNORE,
    ));
}

fn turn(
    actions: Actions<'_, '_>,
    controls: PlayerControls<'_, '_>,
    theme: Res<'_, UiTheme>,
    motion: Res<'_, AccumulatedMouseMotion>,
    scroll: Res<'_, AccumulatedMouseScroll>,
    mut focus_lost: MessageReader<'_, '_, KeyboardFocusLost>,
    mut wheels: Query<'_, '_, (Entity, &mut EmoteWheel, &mut Picked)>,
    mut asks: MessageWriter<'_, AskEmote>,
    mut commands: Commands<'_, '_>,
) {
    // The key is released with the window's focus: its player did not let go.
    let left = focus_lost.read().count() > 0;
    for (root, mut wheel, mut picked) in &mut wheels {
        if left || !controls.walks() {
            commands.entity(root).despawn();
            continue;
        }
        wheel.point(motion.delta / theme.wheel_radius.max(1.0));
        // Down the list, whatever the unit the mouse counts in.
        let pages = wheel.pages();
        let page = if scroll.delta.y < 0.0 {
            (picked.page + 1) % pages
        } else if scroll.delta.y > 0.0 {
            (picked.page + pages - 1) % pages
        } else {
            picked.page
        };
        let place = wheel.place(page);
        picked.set_if_neq(Picked { page, place });
        if !actions.pressed(action::EMOTES) {
            if let Some(entry) = wheel.picked(*picked) {
                asks.write(AskEmote(entry.clone()));
            }
            commands.entity(root).despawn();
        }
    }
}

/// Draws the page again when what is picked changes.
fn draw(
    wheels: Query<'_, '_, (Entity, &EmoteWheel, &Picked), Changed<Picked>>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    for (root, wheel, picked) in &wheels {
        let page = wheel.page(picked.page);
        let words = |value: String, size: f32, colour: Color| {
            (
                Text::new(value),
                TextFont {
                    font_size: FontSize::Px(size),
                    ..default()
                },
                TextColor(colour),
                TextLayout::justify(Justify::Center),
                Pickable::IGNORE,
            )
        };
        let radius = theme.wheel_radius;
        let (width, height) = (theme.wheel_label_width, theme.row_height);
        let Ok(mut root) = commands.get_entity(root) else {
            continue;
        };
        root.despawn_children().with_children(|root| {
            root.spawn((
                Node {
                    width: px(2.0 * radius + width),
                    height: px(2.0 * radius + height),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|ring| {
                let hint = if wheel.pages() > 1 {
                    let (page, pages) = (picked.page + 1, wheel.pages());
                    texts.say("mossholm.emotes.page", &[&page, &pages])
                } else {
                    texts.get("mossholm.emotes.hint")
                };
                ring.spawn((
                    Node {
                        max_width: px(radius),
                        padding: UiRect::all(px(theme.gap * 0.5)),
                        border_radius: BorderRadius::all(px(theme.button_radius)),
                        ..default()
                    },
                    BackgroundColor(theme.backdrop),
                    Pickable::IGNORE,
                    children![words(hint, theme.small_font_size, theme.text)],
                ));
                for (place, entry) in page.iter().enumerate() {
                    let at = way_to(place, page.len()) * radius;
                    let on = picked.place == Some(place);
                    let (ground, border) = if on {
                        (theme.button_hovered, theme.focus)
                    } else {
                        (theme.backdrop, theme.button_border_color)
                    };
                    ring.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(radius + at.x),
                            top: px(radius + at.y),
                            width: px(width),
                            height: px(height),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(px(theme.button_border)),
                            border_radius: BorderRadius::all(px(theme.button_radius)),
                            ..default()
                        },
                        BackgroundColor(ground),
                        BorderColor::all(border),
                        Pickable::IGNORE,
                        children![words(
                            label(entry.as_ref(), &texts),
                            theme.row_font_size,
                            theme.text
                        )],
                    ));
                }
            });
        });
    }
}

#[cfg(test)]
mod tests;
