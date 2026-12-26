//! The slider: `bevy_ui_widgets::Slider` with a track, a thumb and a mark at the default value.
//! It emits `ValueChange<f64>`, the value rounded to a step; `is_final` is false while the
//! thumb is held. The slider shows its own changes at once; [`show_slider`] sets it otherwise.
//!
//! Bevy's slider moves over a "travel" (`SliderValue`, an `f32`): the value itself, or its
//! logarithm on an exponential slider ([`Travel`]).
//!
//! Two gaps of Bevy 0.20.1 are filled here. A click on the track that does not become a drag
//! emits no final change: the release does. A slider despawned while dragged would keep the
//! pointer captured, and nothing else could be clicked: its removal lets go of it.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::events::{PointerCancel, PointerRelease};
use bevy::picking::hover::PointerCaptureMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui_widgets::{
    Slider, SliderOrientation, SliderRange, SliderStep, SliderThumb, SliderValue, TrackClick,
    ValueChange,
};

use super::theme::UiTheme;

/// Arrow presses from one end of a slider to the other when no step is given.
const DEFAULT_STEPS: f64 = 100.0;

/// How the thumb's travel maps to the value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Travel {
    Linear {
        step: f64,
    },
    /// Equal travel multiplies by an equal factor; values keep three significant digits. The
    /// range starts above zero.
    Exponential,
}

/// A slider's range and scale.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct UiSlider {
    min: f64,
    max: f64,
    travel: Travel,
    /// A change was emitted that no final one followed yet.
    held: bool,
}

impl UiSlider {
    /// `min < max`, both allowed; an exponential one needs `min > 0`.
    pub fn new(min: f64, max: f64, travel: Travel) -> Self {
        Self {
            min,
            max,
            travel,
            held: false,
        }
    }

    /// About a hundredth of `min..=max`, as a round number (1, 2 or 5 and zeros).
    pub fn round_step(min: f64, max: f64) -> f64 {
        let rough = (max - min) / DEFAULT_STEPS;
        let unit = 10_f64.powf(rough.log10().floor());
        // The margin keeps a step that is a power of ten from falling to the next below.
        let digit = [5.0, 2.0, 1.0]
            .into_iter()
            .find(|digit| digit * unit <= rough * 1.000_001)
            .unwrap_or(1.0);
        digit * unit
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Bevy's slider travels in f32; the value is rounded to its step on the way back"
    )]
    fn travel_of(&self, value: f64) -> f32 {
        let value = value.clamp(self.min, self.max);
        match self.travel {
            Travel::Linear { .. } => value as f32,
            Travel::Exponential => value.ln() as f32,
        }
    }

    fn value_at(&self, travel: f32) -> f64 {
        let travel = f64::from(travel);
        let value = match self.travel {
            Travel::Linear { step } => self.min + ((travel - self.min) / step).round() * step,
            Travel::Exponential => {
                let value = travel.exp();
                let unit = 10_f64.powf(value.log10().floor() - 2.0);
                (value / unit).round() * unit
            }
        };
        value.clamp(self.min, self.max)
    }

    fn range(&self) -> SliderRange {
        SliderRange::new(self.travel_of(self.min), self.travel_of(self.max))
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a step of the f32 travel; rounded with the value"
    )]
    fn key_step(&self) -> f32 {
        match self.travel {
            Travel::Linear { step } => step as f32,
            Travel::Exponential => ((self.max / self.min).ln() / DEFAULT_STEPS) as f32,
        }
    }
}

/// A slider at `value`, `mark` where the default is.
pub fn slider(slider: UiSlider, value: f64, mark: Option<f64>, theme: &UiTheme) -> impl Bundle {
    let range = slider.range();
    let place = move |value: f64| percent(range.thumb_position(slider.travel_of(value)) * 100.0);
    let thumb = px(theme.slider_thumb_width);
    let track = theme.row_height / 5.0;
    (
        Node {
            width: px(theme.row_widget_width),
            height: px(theme.row_height),
            flex_shrink: 0.0,
            ..default()
        },
        slider,
        Slider {
            track_click: TrackClick::Snap,
            orientation: SliderOrientation::Horizontal,
        },
        SliderValue(slider.travel_of(value)),
        range,
        SliderStep(slider.key_step()),
        TabIndex(0),
        children![
            (
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: px(track),
                    top: px((theme.row_height - track) / 2.0),
                    border_radius: BorderRadius::all(px(track / 2.0)),
                    ..default()
                },
                BackgroundColor(theme.field),
            ),
            (
                // The thumb's travel: Bevy counts it as the width less the thumb's.
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    right: thumb,
                    height: percent(100),
                    ..default()
                },
                children![
                    (
                        Node {
                            position_type: PositionType::Absolute,
                            // A slider without a default has its mark behind the thumb.
                            left: place(mark.unwrap_or(value)),
                            margin: UiRect::left(px((theme.slider_thumb_width
                                - theme.slider_mark_width)
                                / 2.0)),
                            width: px(theme.slider_mark_width),
                            height: percent(100),
                            ..default()
                        },
                        BackgroundColor(theme.faint_text),
                    ),
                    (
                        Node {
                            position_type: PositionType::Absolute,
                            left: place(value),
                            width: thumb,
                            height: percent(100),
                            border: UiRect::all(px(theme.slider_thumb_border)),
                            border_radius: BorderRadius::all(px(theme.slider_thumb_radius)),
                            ..default()
                        },
                        SliderThumb,
                        BackgroundColor(theme.button_hovered),
                        BorderColor::all(theme.button_border_color),
                    ),
                ],
            ),
        ],
    )
}

/// Moves the slider `entity` to `value`; it emits nothing.
pub fn show_slider(commands: &mut Commands<'_, '_>, entity: Entity, value: f64) {
    commands.queue(move |world: &mut World| {
        if let Ok(mut entity) = world.get_entity_mut(entity)
            && let Some(slider) = entity.get::<UiSlider>()
        {
            let travel = slider.travel_of(value);
            entity.insert(SliderValue(travel));
        }
    });
}

/// Bevy's slider moved: rounds, shows and tells the value.
fn tell_value(
    change: On<'_, '_, ValueChange<f32>>,
    mut sliders: Query<'_, '_, &mut UiSlider>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(mut slider) = sliders.get_mut(change.source) else {
        return;
    };
    slider.held = !change.is_final;
    let value = slider.value_at(change.value);
    commands
        .entity(change.source)
        .insert(SliderValue(slider.travel_of(value)));
    commands.trigger(ValueChange {
        source: change.source,
        value,
        is_final: change.is_final,
    });
}

/// Ends a change still held: the pointer went up or away without a drag.
fn let_go(
    entity: Entity,
    sliders: &mut Query<'_, '_, (&mut UiSlider, &SliderValue)>,
    commands: &mut Commands<'_, '_>,
) {
    if let Ok((mut slider, travel)) = sliders.get_mut(entity)
        && slider.held
    {
        slider.held = false;
        commands.trigger(ValueChange {
            source: entity,
            value: slider.value_at(travel.0),
            is_final: true,
        });
    }
}

fn let_go_on_release(
    release: On<'_, '_, PointerRelease>,
    mut sliders: Query<'_, '_, (&mut UiSlider, &SliderValue)>,
    mut commands: Commands<'_, '_>,
) {
    let_go(release.entity, &mut sliders, &mut commands);
}

fn let_go_on_cancel(
    cancel: On<'_, '_, PointerCancel>,
    mut sliders: Query<'_, '_, (&mut UiSlider, &SliderValue)>,
    mut commands: Commands<'_, '_>,
) {
    let_go(cancel.entity, &mut sliders, &mut commands);
}

fn free_the_pointer(
    removed: On<'_, '_, Remove<UiSlider>>,
    captures: Option<ResMut<'_, PointerCaptureMap>>,
) {
    if let Some(mut captures) = captures
        && captures
            .get(&PointerId::Mouse)
            .is_some_and(|(entity, _)| entity == removed.entity)
    {
        captures.release(PointerId::Mouse);
    }
}

fn place_thumb(
    set: On<'_, '_, Insert<SliderValue>>,
    sliders: Query<'_, '_, (&SliderValue, &SliderRange), With<UiSlider>>,
    children: Query<'_, '_, &Children>,
    mut thumbs: Query<'_, '_, &mut Node, With<SliderThumb>>,
) {
    let Ok((value, range)) = sliders.get(set.entity) else {
        return;
    };
    for part in children.iter_descendants(set.entity) {
        if let Ok(mut thumb) = thumbs.get_mut(part) {
            thumb.left = percent(range.thumb_position(value.0) * 100.0);
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(tell_value)
        .add_observer(let_go_on_release)
        .add_observer(let_go_on_cancel)
        .add_observer(free_the_pointer)
        .add_observer(place_thumb);
}

#[cfg(test)]
mod tests;
