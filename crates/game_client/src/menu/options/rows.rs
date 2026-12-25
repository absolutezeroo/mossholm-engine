//! The setting rows of the options screen: a [`FieldMeta`] becomes a label with its
//! explanation, the widget of its kind and a Reset button. A row's widgets show what the
//! settings store holds, whoever changed it (another widget, a debug chord, "Undo changes"),
//! and a refused value says why under the row.
//!
//! A number of the Video and Controls pages is a slider; the others are typed, since a slider
//! over a developer setting's range could not reach every value.

use std::fmt::Display;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ValueChange};

use super::super::title::text;
use super::{OptionsScreen, change, line_node};
use crate::net::far_view::GrantedFarView;
use crate::net::view_distance::{GrantedViewDistance, ViewLimit};
use crate::schedule::ClientSet;
use crate::settings::{
    Apply, FieldKind, FieldMeta, FieldValue, Page, Save, Scale, SettingKey, SettingsStore,
    ViewDistance,
};
use crate::texts::{Said, Texts};
use crate::ui::button::row_button;
use crate::ui::cycler::{cycler, show_choice};
use crate::ui::focus::UiRow;
use crate::ui::slider::{Travel, UiSlider, show_slider, slider};
use crate::ui::switch::{show_switch, switch};
use crate::ui::text_field::{show_text, text_field};
use crate::ui::theme::UiTheme;
use crate::video::screens::{ScreenSize, Screens};

/// What edits a row's setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Widget {
    Switch,
    /// With the text showing its value.
    Slider {
        value: Entity,
    },
    /// One of the row's `choices`.
    Cycler,
    Field,
}

/// A setting's row.
#[derive(Component, Debug)]
pub(crate) struct SettingRow {
    key: SettingKey,
    kind: FieldKind,
    format: Format,
    default: Option<FieldValue>,
    on_release: bool,
    /// An environment variable forces it: shown, never changed.
    forced: bool,
    widget: Entity,
    edits: Widget,
    /// The names a cycler goes through.
    choices: Vec<String>,
    reset: Entity,
    error_line: Entity,
    /// Why the last value was refused.
    error: Option<String>,
    /// What the widgets show; `None` to show it all again.
    shown: Option<Shown>,
}

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    value: FieldValue,
    error: Option<String>,
    /// What the server says of it.
    note: Option<String>,
}

/// The server's answers to the settings that ask it for something.
#[derive(SystemParam)]
struct Grants<'w> {
    view: Option<Res<'w, GrantedViewDistance>>,
    far: Option<Res<'w, GrantedFarView>>,
    limit: Option<Res<'w, ViewLimit>>,
}

impl Grants<'_> {
    fn changed(&self) -> bool {
        self.view.as_ref().is_some_and(DetectChanges::is_changed)
            || self.far.as_ref().is_some_and(DetectChanges::is_changed)
            || self.limit.as_ref().is_some_and(DetectChanges::is_changed)
    }

    /// The view distance asked for instead of `value`, the video memory being full.
    fn lowered(&self, key: SettingKey, value: &FieldValue) -> Option<u8> {
        match value {
            FieldValue::Int(asked) if (key.section, key.field) == ("", "view_distance") => {
                let setting = ViewDistance::new(u32::try_from(*asked).ok()?)?;
                self.limit.as_ref()?.lowered(setting)
            }
            _ => None,
        }
    }

    /// Said under the row when there is less than `value`: the client asked for less, or the
    /// server grants less.
    fn note(&self, key: SettingKey, value: &FieldValue, texts: &Texts) -> Option<String> {
        if let Some(chunks) = self.lowered(key, value) {
            return Some(texts.say("mossholm.options.lowered", &[&chunks]));
        }
        let granted = match (key.section, key.field) {
            ("", "view_distance") => self.view.as_ref()?.0,
            ("far_view", "chunks") => self.far.as_ref()?.0,
            _ => None,
        }?;
        match value {
            FieldValue::Int(asked) if i64::from(granted) < *asked => {
                Some(texts.say("mossholm.options.granted", &[&granted]))
            }
            _ => None,
        }
    }
}

/// On a row's widget and its Reset button: the row.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct OfRow(Entity);

#[derive(Component)]
struct Reset;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        follow_settings.run_if(rows_are_stale).in_set(ClientSet::Ui),
    )
    .add_observer(on_switch)
    .add_observer(on_slider)
    .add_observer(on_choice)
    .add_observer(on_text)
    .add_observer(on_reset);
}

/// The key of a section's title; the values outside any section have one too.
pub(super) fn section_key(section: &str) -> String {
    let section = if section.is_empty() {
        "general"
    } else {
        section
    };
    format!("mossholm.section.{section}")
}

fn on_or_off(on: bool, texts: &Texts) -> String {
    texts.get(if on {
        "mossholm.options.on"
    } else {
        "mossholm.options.off"
    })
}

/// The value as the row writes it, without its unit.
fn value_text(value: &FieldValue) -> String {
    match value {
        FieldValue::Bool(on) => on.to_string(),
        FieldValue::Int(number) => number.to_string(),
        FieldValue::Float(number) => number.to_string(),
        FieldValue::Text(text) => text.clone(),
    }
}

/// How a row writes its number.
#[derive(Clone, Debug, Default, PartialEq)]
struct Format {
    /// Written after the number; empty for none.
    unit: String,
    /// The value that is 100 %, for a setting shown as a percentage.
    whole: Option<f64>,
}

impl Format {
    fn of(meta: &FieldMeta, default: Option<&FieldValue>, texts: &Texts) -> Self {
        let unit = texts.find(&format!("{}.unit", meta.key.text_key()));
        Self {
            unit: unit.unwrap_or_default(),
            whole: default
                .filter(|_| meta.percent)
                .and_then(position)
                .filter(|whole| *whole != 0.0),
        }
    }
}

fn formatted(value: &FieldValue, format: &Format) -> String {
    if let Some((whole, value)) = format.whole.zip(position(value)) {
        return format!("{:.0} %", value / whole * 100.0);
    }
    let unit = &format.unit;
    let value = value_text(value);
    if unit.is_empty() {
        value
    } else {
        format!("{value} {unit}")
    }
}

/// What was typed, as a value of `kind`. A comma is a decimal point too: the numeric pad of
/// many keyboards has no other.
fn read_text(typed: &str, kind: FieldKind) -> Result<FieldValue, Said> {
    let number = typed.trim();
    match kind {
        FieldKind::Integer { min, max } => number
            .parse::<i64>()
            .map_err(|_| Said::with("mossholm.options.not_whole", &[&number]))
            .and_then(|number| in_range(number, min, max))
            .map(FieldValue::Int),
        FieldKind::Decimal { min, max } => number
            .replace(',', ".")
            .parse::<f32>()
            .ok()
            .filter(|number| number.is_finite())
            .ok_or_else(|| Said::with("mossholm.options.not_number", &[&number]))
            .and_then(|number| in_range(number, min, max))
            .map(FieldValue::Float),
        FieldKind::Switch
        | FieldKind::Text
        | FieldKind::Choice { .. }
        | FieldKind::ScreenSize
        | FieldKind::Language
        | FieldKind::Ron => Ok(FieldValue::Text(typed.to_owned())),
    }
}

/// The setting's own rule refuses it too, in the words of the log.
fn in_range<T: PartialOrd + Display + Copy>(number: T, min: T, max: T) -> Result<T, Said> {
    if (min..=max).contains(&number) {
        Ok(number)
    } else {
        Err(Said::with(
            "mossholm.options.out_of_range",
            &[&number, &min, &max],
        ))
    }
}

/// A slider's position for `value`; `None` for what is no number.
fn position(value: &FieldValue) -> Option<f64> {
    match value {
        // Every slider's whole numbers are far below 2^53.
        FieldValue::Int(number) => number.to_string().parse().ok(),
        // Through its text: 0.35 as an `f32` is 0.349999994 as an `f64`.
        FieldValue::Float(number) => number.to_string().parse().ok(),
        FieldValue::Bool(_) | FieldValue::Text(_) => None,
    }
}

/// The setting's value at a slider's `position`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the slider stays within the setting's own range"
)]
fn at_position(position: f64, kind: FieldKind) -> FieldValue {
    match kind {
        FieldKind::Integer { .. } => FieldValue::Int(position.round() as i64),
        _ => FieldValue::Float(position as f32),
    }
}

/// The slider of a setting players see, if its range suits one.
fn slider_of(meta: &FieldMeta) -> Option<UiSlider> {
    if meta.page == Page::Advanced {
        return None;
    }
    let (min, max, whole) = match meta.kind {
        FieldKind::Integer { min, max } => (
            position(&FieldValue::Int(min))?,
            position(&FieldValue::Int(max))?,
            true,
        ),
        FieldKind::Decimal { min, max } => (
            position(&FieldValue::Float(min))?,
            position(&FieldValue::Float(max))?,
            false,
        ),
        FieldKind::Switch
        | FieldKind::Text
        | FieldKind::Choice { .. }
        | FieldKind::ScreenSize
        | FieldKind::Language
        | FieldKind::Ron => {
            return None;
        }
    };
    let travel = if meta.scale == Scale::Exponential && min > 0.0 && !whole {
        Travel::Exponential
    } else {
        let given = position(&FieldValue::Float(meta.step)).filter(|step| *step > 0.0);
        let step = given.unwrap_or_else(|| UiSlider::round_step(min, max));
        Travel::Linear {
            step: if whole { step.max(1.0) } else { step },
        }
    };
    (min < max).then(|| UiSlider::new(min, max, travel))
}

/// The line under the label: the setting's explanation, its range and default.
fn explanation(meta: &FieldMeta, default: Option<&FieldValue>, texts: &Texts) -> String {
    let doc = texts
        .find(&format!("{}.doc", meta.key.text_key()))
        .unwrap_or_default();
    let format = Format::of(meta, default, texts);
    let from_to = |min: &dyn Display, max: &dyn Display| {
        Some(texts.say("mossholm.options.range", &[min, max]))
    };
    let range = match meta.kind {
        FieldKind::Decimal { min, max } if format.whole.is_some() => from_to(
            &formatted(&FieldValue::Float(min), &format),
            &formatted(&FieldValue::Float(max), &format),
        ),
        FieldKind::Integer { min, max } => from_to(&min, &max),
        FieldKind::Decimal { min, max } => from_to(&min, &max),
        FieldKind::Switch
        | FieldKind::Text
        | FieldKind::Choice { .. }
        | FieldKind::ScreenSize
        | FieldKind::Language
        | FieldKind::Ron => None,
    };
    let default = default.map(|value| {
        let shown = match value {
            FieldValue::Bool(on) => on_or_off(*on, texts),
            FieldValue::Text(name) => choice_label(meta, name, texts),
            value => formatted(value, &format),
        };
        texts.say("mossholm.options.default", &[&shown])
    });
    let facts = [range, default].into_iter().flatten().collect::<Vec<_>>();
    if facts.is_empty() {
        return doc;
    }
    format!("{doc} ({})", facts.join(", ")).trim().to_owned()
}

/// What the choice `name` of a setting is called.
fn choice_label(meta: &FieldMeta, name: &str, texts: &Texts) -> String {
    match meta.kind {
        FieldKind::Choice { .. } => texts.get(&format!("{}.choice.{name}", meta.key.text_key())),
        // `1920x1080` is `1920 x 1080`.
        FieldKind::ScreenSize => match name.split_once('x') {
            Some((width, height)) => format!("{width} x {height}"),
            None => texts.get("mossholm.options.screen_size"),
        },
        // As its speakers call it; the code of one no pack has.
        FieldKind::Language => texts
            .languages()
            .find_map(|(code, own_name)| (code == name).then_some(own_name))
            .unwrap_or(name)
            .to_owned(),
        _ => name.to_owned(),
    }
}

/// The names a cycler goes through, for a kind that has one. A size of another screen, or a
/// language no pack has any more, stays offered while it is the setting's.
fn choices_of(
    kind: FieldKind,
    value: &FieldValue,
    screens: Option<&Screens>,
    texts: &Texts,
) -> Option<Vec<String>> {
    let mut names: Vec<String> = match kind {
        FieldKind::Choice { options } => options.iter().map(|name| (*name).to_owned()).collect(),
        FieldKind::ScreenSize => {
            let sizes = screens.map(Screens::sizes).unwrap_or_default();
            let sizes = sizes.into_iter().map(Some);
            [None]
                .into_iter()
                .chain(sizes)
                .map(|size| ScreenSize(size).into())
                .collect()
        }
        FieldKind::Language => texts.languages().map(|(code, _)| code.to_owned()).collect(),
        _ => return None,
    };
    if let FieldValue::Text(name) = value
        && !names.contains(name)
    {
        names.push(name.clone());
    }
    Some(names)
}

/// What the row says beside its label: who forces the setting, or when a change takes effect.
fn badge(meta: &FieldMeta, forced_by: Option<&str>, texts: &Texts) -> Option<String> {
    if let Some(variable) = forced_by {
        return Some(texts.say("mossholm.options.forced", &[&variable]));
    }
    match meta.apply {
        // On its pack's page the name would be everywhere.
        Apply::Live if !meta.pack.is_empty() && meta.page != Page::Pack => {
            Some(texts.say("mossholm.options.from_pack", &[&meta.pack]))
        }
        Apply::Live => None,
        Apply::NextSession => Some(texts.get("mossholm.options.next_session")),
        Apply::Restart => Some(texts.get("mossholm.options.restart")),
    }
}

/// Spawns the row of `meta`; [`follow_settings`] then shows its value.
pub(super) fn spawn_row(
    list: &mut ChildSpawnerCommands<'_>,
    meta: FieldMeta,
    store: &SettingsStore,
    screens: Option<&Screens>,
    texts: &Texts,
    theme: &UiTheme,
) {
    let default_value = store.default_value(meta.key);
    let Some(value) = store.value(meta.key) else {
        return;
    };
    let forced_by = store.forced_by(meta.key);
    let forced = forced_by.is_some();
    let name = meta.key.to_string();
    let format = Format::of(&meta, default_value.as_ref(), texts);
    let mut row = list.spawn((
        Node {
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            column_gap: px(theme.gap),
            ..default()
        },
        UiRow,
    ));
    let id = row.id();
    let mut error_line = Entity::PLACEHOLDER;
    let mut widget = Entity::PLACEHOLDER;
    let mut edits = Widget::Field;
    let mut choices = Vec::new();
    let mut reset = Entity::PLACEHOLDER;
    row.with_children(|row| {
        row.spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: px(0),
            // The texts wrap instead of pushing the widget out.
            min_width: px(0),
            ..default()
        })
        .with_children(|words| {
            words
                .spawn(Node {
                    column_gap: px(theme.gap),
                    align_items: AlignItems::Baseline,
                    ..default()
                })
                .with_children(|title| {
                    title.spawn(text(
                        texts.get(&meta.key.text_key()),
                        theme.row_font_size,
                        theme.text,
                    ));
                    if let Some(badge) = badge(&meta, forced_by, texts) {
                        title.spawn(text(badge, theme.small_font_size, theme.notice_text));
                    }
                });
            words.spawn(text(
                explanation(&meta, default_value.as_ref(), texts),
                theme.small_font_size,
                theme.faint_text,
            ));
            error_line = words
                .spawn((
                    text("", theme.small_font_size, theme.notice_text),
                    line_node(""),
                ))
                .id();
        });
        let slider_here = slider_of(&meta).zip(position(&value));
        if let Some((range, at)) = slider_here {
            let shown = row
                .spawn((
                    text(formatted(&value, &format), theme.row_font_size, theme.text),
                    TextLayout::justify(Justify::Right),
                    // One width for every value: the words beside it do not move in a drag.
                    Node {
                        width: px(theme.row_button_width * 1.4),
                        flex_shrink: 0.0,
                        ..default()
                    },
                ))
                .id();
            edits = Widget::Slider { value: shown };
            let mark = default_value.as_ref().and_then(position);
            widget = row.spawn(slider(range, at, mark, theme)).id();
        } else if meta.kind == FieldKind::Switch {
            edits = Widget::Switch;
            widget = row
                .spawn(switch(name.clone(), on_or_off(false, texts), theme))
                .id();
        } else if let Some(names) = choices_of(meta.kind, &value, screens, texts) {
            edits = Widget::Cycler;
            let labels = names
                .iter()
                .map(|name| choice_label(&meta, name, texts))
                .collect();
            choices = names;
            widget = row.spawn(cycler(&name, labels, 0, theme)).id();
        } else {
            widget = row
                .spawn(text_field(value_text(&value), forced, theme))
                .id();
        }
        reset = row
            .spawn((
                row_button(
                    format!("reset:{name}"),
                    texts.get("mossholm.options.reset"),
                    theme,
                ),
                Reset,
                OfRow(id),
            ))
            .id();
        let mut commands = row.commands();
        commands.entity(widget).insert(OfRow(id));
        if forced && edits != Widget::Field {
            commands.entity(widget).insert(InteractionDisabled);
        }
    });
    row.insert(SettingRow {
        key: meta.key,
        kind: meta.kind,
        format,
        default: default_value,
        on_release: meta.on_release,
        forced,
        widget,
        edits,
        choices,
        reset,
        error_line,
        error: None,
        shown: None,
    });
}

fn rows_are_stale(
    store: Option<Res<'_, SettingsStore>>,
    changed: Query<'_, '_, (), Changed<SettingRow>>,
    grants: Grants<'_>,
) -> bool {
    store.is_some_and(|store| store.is_changed()) || !changed.is_empty() || grants.changed()
}

/// Shows in each row what the store holds, where it differs from what is shown. The widgets
/// are changed through `Commands` only: this system touches no data another one of the UI does.
fn follow_settings(
    store: Option<Res<'_, SettingsStore>>,
    screen: Res<'_, OptionsScreen>,
    grants: Grants<'_>,
    texts: Res<'_, Texts>,
    mut rows: Query<'_, '_, &mut SettingRow>,
    mut commands: Commands<'_, '_>,
) {
    let Some(store) = store else {
        return;
    };
    for mut row in &mut rows {
        // The slider under the pointer is ahead of the store.
        let Some(value) = store
            .value(row.key)
            .filter(|_| screen.held != Some(row.key))
        else {
            continue;
        };
        let wanted = Shown {
            note: grants.note(row.key, &value, &texts),
            value,
            error: row.error.clone(),
        };
        if row.shown.as_ref() == Some(&wanted) {
            continue;
        }
        match (row.edits, &wanted.value) {
            (Widget::Switch, FieldValue::Bool(on)) => {
                show_switch(&mut commands, row.widget, *on, on_or_off(*on, &texts));
            }
            (Widget::Slider { value: line }, value) => {
                if let Some(at) = position(value) {
                    show_slider(&mut commands, row.widget, at);
                }
                commands
                    .entity(line)
                    .insert(Text::new(formatted(value, &row.format)));
            }
            (Widget::Cycler, FieldValue::Text(name)) => {
                let selected = row.choices.iter().position(|choice| choice == name);
                show_choice(&mut commands, row.widget, selected.unwrap_or(0));
            }
            (_, value) => show_text(&mut commands, row.widget, value_text(value)),
        }
        let said = wanted.error.clone().or_else(|| wanted.note.clone());
        let said = said.unwrap_or_default();
        let line = line_node(&said);
        commands
            .entity(row.error_line)
            .insert((Text::new(said), line));
        if row.forced || row.default.as_ref() == Some(&wanted.value) {
            commands.entity(row.reset).insert(InteractionDisabled);
        } else {
            commands.entity(row.reset).remove::<InteractionDisabled>();
        }
        row.shown = Some(wanted);
    }
}

/// Changes the setting of `row`.
fn apply(world: &mut World, row: Entity, value: Result<Option<FieldValue>, Said>, save: Save) {
    let Some(key) = world.get::<SettingRow>(row).map(|row| row.key) else {
        return;
    };
    let outcome = value.and_then(|value| change(world, key, value, save).map_err(Said::from));
    let refused = outcome.err().map(|error| error.word(&Texts::of(world)));
    if let Some(mut row) = world.get_mut::<SettingRow>(row) {
        row.error = refused;
        // Even refused or unchanged: what was typed gives way to the setting's value.
        row.shown = None;
    }
}

/// Takes `typed`, the text of a row's field.
pub(super) fn apply_text(world: &mut World, field: Entity, typed: &str) {
    let Some(OfRow(row)) = world.get::<OfRow>(field).copied() else {
        return;
    };
    if let Some(kind) = world.get::<SettingRow>(row).map(|row| row.kind) {
        apply(world, row, read_text(typed, kind).map(Some), Save::Now);
    }
}

/// For `game/menu`: a row by its setting's name, and its value typed.
#[cfg(feature = "debug_remote")]
impl SettingRow {
    pub(crate) fn name(&self) -> String {
        self.key.to_string()
    }

    pub(crate) fn is_forced(&self) -> bool {
        self.forced
    }

    /// The value shown, once it is.
    pub(crate) fn value(&self) -> Option<String> {
        self.shown.as_ref().map(|shown| value_text(&shown.value))
    }

    pub(crate) fn error(&self) -> Option<String> {
        self.error.clone()
    }

    pub(crate) fn set(world: &mut World, row: Entity, typed: &str) {
        let Some(kind) = world.get::<Self>(row).map(|row| row.kind) else {
            return;
        };
        let value = match kind {
            FieldKind::Switch => typed
                .parse()
                .map(FieldValue::Bool)
                .map_err(|_| Said::Plain(format!("\"{typed}\" is neither true nor false"))),
            kind => read_text(typed, kind),
        };
        apply(world, row, value.map(Some), Save::Now);
    }
}

/// The setting whose row holds the widget `entity`.
pub(super) fn setting_of(world: &World, entity: Entity) -> Option<SettingKey> {
    let OfRow(row) = world.get::<OfRow>(entity)?;
    world.get::<SettingRow>(*row).map(|row| row.key)
}

/// The widget that edits the setting `key`, on the page shown.
pub(super) fn widget_of(world: &mut World, key: SettingKey) -> Option<Entity> {
    let mut rows = world.query::<&SettingRow>();
    let row = rows.iter(world).find(|row| row.key == key)?;
    Some(row.widget)
}

/// Shows every row again, without its refusal.
pub(super) fn forget_errors(world: &mut World) {
    for mut row in world.query::<&mut SettingRow>().iter_mut(world) {
        row.error = None;
        row.shown = None;
    }
}

fn on_switch(
    change: On<'_, '_, ValueChange<bool>>,
    widgets: Query<'_, '_, &OfRow>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok(OfRow(row)) = widgets.get(change.source).copied() {
        let value = FieldValue::Bool(change.value);
        commands.queue(move |world: &mut World| apply(world, row, Ok(Some(value)), Save::Now));
    }
}

fn on_slider(
    change: On<'_, '_, ValueChange<f64>>,
    widgets: Query<'_, '_, &OfRow>,
    rows: Query<'_, '_, &SettingRow>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(OfRow(id)) = widgets.get(change.source).copied() else {
        return;
    };
    let Ok(row) = rows.get(id) else {
        return;
    };
    let value = at_position(change.value, row.kind);
    if let Widget::Slider { value: line } = row.edits {
        commands
            .entity(line)
            .insert(Text::new(formatted(&value, &row.format)));
    }
    let save = if change.is_final {
        Save::Now
    } else if row.on_release {
        return;
    } else {
        Save::Later
    };
    commands.queue(move |world: &mut World| apply(world, id, Ok(Some(value)), save));
}

fn on_choice(
    change: On<'_, '_, ValueChange<usize>>,
    widgets: Query<'_, '_, &OfRow>,
    rows: Query<'_, '_, &SettingRow>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(OfRow(id)) = widgets.get(change.source).copied() else {
        return;
    };
    if let Ok(row) = rows.get(id)
        && let Some(name) = row.choices.get(change.value)
    {
        let value = FieldValue::Text(name.clone());
        commands.queue(move |world: &mut World| apply(world, id, Ok(Some(value)), Save::Now));
    }
}

fn on_text(change: On<'_, '_, ValueChange<String>>, mut commands: Commands<'_, '_>) {
    let field = change.source;
    let typed = change.value.clone();
    commands.queue(move |world: &mut World| apply_text(world, field, &typed));
}

fn on_reset(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, (&OfRow, Has<InteractionDisabled>), With<Reset>>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok((OfRow(row), false)) = buttons.get(activate.entity) {
        let row = *row;
        commands.queue(move |world: &mut World| apply(world, row, Ok(None), Save::Now));
    }
}

#[cfg(test)]
mod tests;
