//! What the recipe book and the catalogue share: rows of places that the wheel goes through ([`Shelf`]), the bar
//! beside them, the field where a part of a name is typed, and the tabs.

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui_widgets::TextInput;
use game_content::screens::SlotLook;
use game_voxel::ItemTypeId;

use super::slots::{ItemIcons, Shown, draw_stack};
use super::view::covering;
use crate::ui::look::colour;
use crate::ui::scale::text_size;
use crate::ui::text_field::show_text;
use crate::ui::theme::UiTheme;

/// The most characters typed in a search.
const MAX_SEARCH: usize = 64;
/// The most rows one turn of the wheel goes through.
const MAX_ROWS_A_TURN: f32 = 16.0;

/// Rows of places, of which some show.
#[derive(Default, Debug)]
pub(super) struct Shelf {
    /// How many columns and rows show.
    pub(super) shown: (usize, usize),
    /// The first row shown.
    pub(super) first: usize,
    /// The part of a row the wheel turned, not shown yet.
    turned: f32,
}

impl Shelf {
    /// A look says how many show in the 16 bits of its numbers.
    pub(super) fn new(columns: u16, rows: u16) -> Self {
        Self {
            shown: (usize::from(columns), usize::from(rows)),
            ..default()
        }
    }

    /// Back to the first row.
    pub(super) fn restart(&mut self) {
        self.first = 0;
        self.turned = 0.0;
    }

    /// The rows that `count` things take, and the last that may be the first shown.
    pub(super) fn rows(&self, count: usize) -> (usize, usize) {
        let rows = count.div_ceil(self.shown.0.max(1));
        (rows, rows.saturating_sub(self.shown.1))
    }

    /// Goes `lines` rows down through `count` things, up when negative.
    pub(super) fn scroll(&mut self, lines: f32, count: usize) {
        self.turned = (self.turned + lines).clamp(-MAX_ROWS_A_TURN, MAX_ROWS_A_TURN);
        let (_, last) = self.rows(count);
        while self.turned >= 1.0 {
            self.turned -= 1.0;
            self.first = self.first.saturating_add(1).min(last);
        }
        while self.turned <= -1.0 {
            self.turned += 1.0;
            self.first = self.first.saturating_sub(1);
        }
    }

    /// Goes one row `down` through `count` things, or up: whether there was one more.
    pub(super) fn turn(&mut self, down: bool, count: usize) -> bool {
        let (before, (_, last)) = (self.first, self.rows(count));
        self.first = if down {
            before.saturating_add(1).min(last)
        } else {
            before.saturating_sub(1)
        };
        self.turned = 0.0;
        self.first != before
    }

    /// Which of the things is in the place `node`, counted from the first shown.
    pub(super) fn place(&self, node: u16) -> Option<usize> {
        (self.first * self.shown.0).checked_add(usize::from(node))
    }

    /// Makes `bar` say which rows of `count` things show; none is there while all do.
    pub(super) fn size_bar(&self, bar: &mut Mut<'_, Node>, count: usize) {
        let (rows, last) = self.rows(count);
        let (top, height) = (part(self.first, rows), part(self.shown.1, rows));
        let display = if last > 0 {
            Display::Flex
        } else {
            Display::None
        };
        if (bar.top, bar.height, bar.display) != (top, height, display) {
            (bar.top, bar.height, bar.display) = (top, height, display);
        }
    }
}

/// `of` out of `whole`, of the height of what it is in.
fn part(of: usize, whole: usize) -> Val {
    let number = |of: usize| f32::from(u16::try_from(of).unwrap_or(u16::MAX));
    Val::Percent((100.0 * number(of) / number(whole).max(1.0)).min(100.0))
}

/// How many rows down the wheel turned in this frame: towards the player goes down.
pub(super) fn wheel(
    scroll: Option<Res<'_, AccumulatedMouseScroll>>,
    pixels_per_line: Option<Res<'_, MouseScrollPixelsPerLine>>,
) -> f32 {
    scroll
        .zip(pixels_per_line)
        .map_or(0.0, |(scroll, pixels)| -scroll.to_lines(&pixels).delta.y)
}

/// Whether `name`, in lower case, has every word of `typed`, in lower case too.
pub(super) fn named(name: &str, typed: &str) -> bool {
    typed.split_whitespace().all(|word| name.contains(word))
}

/// Reads the field `entity`, whose text is `text`, into `typed`: whether that changed. A field `built` again, for
/// another size of the window, is given what was typed.
pub(super) fn follow_field(
    commands: &mut Commands<'_, '_>,
    (entity, built, text): (Entity, bool, &EditableText),
    typed: &mut String,
) -> bool {
    if built && !typed.is_empty() {
        show_text(commands, entity, typed.clone());
        return false;
    }
    let now = text.value().to_string();
    let changed = now != *typed;
    *typed = now;
    changed
}

/// Shows the words of an empty field while nothing is `typed`.
pub(super) fn show_hint(hint: &mut Mut<'_, Node>, typed: &str) {
    let display = if typed.is_empty() {
        Display::Flex
    } else {
        Display::None
    };
    if hint.display != display {
        hint.display = display;
    }
}

/// How a look's search is drawn.
pub(super) struct FieldLook<'a> {
    /// What is typed in it already.
    pub(super) typed: &'a str,
    /// How high its letters are.
    pub(super) size: f32,
    /// One pixel of the look.
    pub(super) pixel: f32,
    pub(super) color: Color,
    pub(super) background: Color,
    pub(super) border: Color,
    /// Between its border and its letters, on each side and over them.
    pub(super) inside: (f32, f32),
}

/// The field of a look's search, over the whole of its element, which it gives: what it is, and what the words shown
/// while it is empty are, the last two say.
pub(super) fn search_field<W: Component>(
    parent: &mut ChildSpawnerCommands<'_>,
    look: &FieldLook<'_>,
    hint: Option<String>,
    theme: &UiTheme,
    (is, words): (impl Component, impl FnOnce(Entity) -> W),
) -> Entity {
    let pixel = look.pixel;
    let (beside, over) = look.inside;
    let font = TextFont {
        font_size: text_size(look.size),
        ..default()
    };
    let field = parent.spawn((
        is,
        TextInput,
        // Without it a click would not give it the focus (`looks`, the menus' fields).
        TabIndex(0),
        EditableText {
            max_characters: Some(MAX_SEARCH),
            ..EditableText::new(look.typed)
        },
        TextCursorStyle::default(),
        Node {
            border: UiRect::all(Val::Px(pixel)),
            padding: UiRect::axes(Val::Px(beside), Val::Px(over)),
            ..covering()
        },
        font.clone(),
        TextColor(look.color),
        BackgroundColor(look.background),
        BorderColor::all(look.border),
    ));
    let field = field.id();
    if let Some(hint) = hint {
        parent.spawn((
            words(field),
            Pickable::IGNORE,
            Text::new(hint),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(pixel + beside),
                top: Val::Px(pixel + over),
                ..default()
            },
            font,
            TextColor(theme.faint_text),
        ));
    }
    field
}

/// Where a tab is drawn: its node, how it looks, one pixel of the look.
pub(super) struct TabPlace<'a> {
    pub(super) node: Entity,
    pub(super) style: &'a SlotLook,
    pub(super) scale: f32,
}

/// Draws the tab `name`, whose picture is `item`'s, its border lit when it is the one `shown`.
pub(super) fn draw_tab(
    commands: &mut Commands<'_, '_>,
    place: &TabPlace<'_>,
    (name, item): (&str, Option<ItemTypeId>),
    shown: bool,
    icons: &ItemIcons,
    theme: &UiTheme,
) {
    let style = place.style;
    let border = if shown {
        colour(style.picked.as_deref(), theme.text)
    } else {
        colour(style.border.as_deref(), theme.button_border_color)
    };
    let icon = item.and_then(|item| icons.0.get(&item));
    let content = Shown {
        name,
        count: 1,
        icon: icon.and_then(Option::as_ref),
        left: None,
        cooldown: None,
    };
    commands
        .entity(place.node)
        .insert(BorderColor::all(border))
        .with_children(|node| draw_stack(node, &content, style, place.scale, theme));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_typed_is_in_the_name() {
        assert!(named("oak log", ""));
        assert!(named("oak log", "log oa"));
        assert!(!named("oak log", "log birch"));
    }

    #[test]
    fn the_rows_stop_at_both_ends() {
        let mut shelf = Shelf::new(3, 2);
        assert_eq!(shelf.rows(10), (4, 2));
        shelf.scroll(9.0, 10);
        assert_eq!((shelf.first, shelf.place(1)), (2, Some(7)));
        shelf.scroll(-1.5, 10);
        assert_eq!(shelf.first, 1);
        shelf.scroll(-16.0, 10);
        assert_eq!(shelf.first, 0);
        assert!(shelf.turn(true, 10) && shelf.turn(true, 10) && !shelf.turn(true, 10));
        assert!(shelf.turn(false, 10) && shelf.turn(false, 10) && !shelf.turn(false, 10));
        // Fewer than show: nothing to go through.
        shelf.scroll(5.0, 6);
        assert_eq!(shelf.first, 0);
    }
}
