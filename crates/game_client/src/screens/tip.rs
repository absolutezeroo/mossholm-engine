//! The tooltip of the item under the pointer: its name, what its pack writes of it, what the game says of it by
//! itself (`facts`), the lines and the bar mods write on it, as the slot's look says; under what a grid makes, or a recipe, what became of it when it was
//! asked for. An empty slot where something is worn says its own name.

mod facts;

use std::time::Duration;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{UiGlobalTransform, UiScale};
use bevy::window::PrimaryWindow;
use game_content::lang::Span;
use game_content::screens::{SlotLook, TipFact};
use game_protocol::{LABEL_BAR_FULL, Label, LabelLine, printable};
use game_sim::{Items, Recipes};

use self::facts::Known;
use super::ScreenRoot;
use super::book::{BookNames, RecipeNode, TabNode};
use super::catalogue::{CatalogueNames, CatalogueTab, DiscardNode, ItemNode};
use super::keys::KeyPointer;
use super::made::{Answer, MadeNode, MadeNow};
use super::pick::Picked;
use super::slots::{ItemWords, inventory_slot, worn_in};
use super::view::{SlotNode, SlotStyle};
use crate::net::inventory::InventoryMirror;
use crate::texts::Texts;
use crate::ui::look::{behind_words, colour};
use crate::ui::rich;
use crate::ui::scale::text_size;
use crate::ui::theme::UiTheme;

/// The height of a name in look pixels, where the look says none (`SlotLook::tip_size`).
const TIP_SIZE: u16 = 4;
/// The length and thickness of a bar, where the look says none.
const BAR: (u16, u16) = (32, 2);
/// The widest it is, where the look says none.
const TIP_WIDTH: u16 = 160;
/// How far from the pointer a tooltip that follows it is, in look pixels, where the look says
/// none.
const FROM_POINTER: f32 = 3.0;

/// What a tooltip shows.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Shown {
    name: String,
    /// The colour of the name, where the item has one of its own.
    color: Option<String>,
    lines: Vec<Vec<Span>>,
    bar: Option<u16>,
}

/// The tooltip of a slot.
#[derive(Component)]
pub(super) struct SlotTip {
    slot: Entity,
    shown: Shown,
}

/// What a player reads of the item `id` (`pack:path`): the text `pack.item.path` of the language
/// files, else the words of its path.
pub(super) fn item_name(texts: &Texts, id: &str) -> String {
    texts.name("item", id)
}

/// What the pointer may be over: a slot, what a grid makes, or a part of the recipe book or of the catalogue.
type Named<'a> = (Entity, Option<&'a SlotNode>, &'a SlotStyle, &'a Hovered);
type HasName = Or<(
    With<SlotNode>,
    With<MadeNode>,
    With<RecipeNode>,
    With<TabNode>,
    With<ItemNode>,
    With<CatalogueTab>,
    With<DiscardNode>,
)>;

/// A line as this player reads it: the text of the language files it names, else itself, with
/// its values in place. Only a text of a language file has roles and pictures: a script's words are words.
fn read(texts: &Texts, line: &LabelLine) -> Vec<Span> {
    let written = line.text.as_str();
    let args: Vec<String> = (line.args.as_slice().iter())
        .map(|arg| printable(arg.as_str()))
        .collect();
    if texts.has(written) {
        texts.rich(written, &args)
    } else {
        let words = game_content::lang::fill(written, &args);
        vec![Span::plain(printable(&words))]
    }
}

/// The lines of `spans`, which a break may cut anywhere.
fn lines_of(spans: Vec<Span>) -> Vec<Vec<Span>> {
    let mut lines = vec![Vec::new()];
    for span in spans {
        let (words, role) = match span {
            Span::Words { words, role } => (words, role),
            picture @ Span::Item { .. } => {
                if let Some(line) = lines.last_mut() {
                    line.push(picture);
                }
                continue;
            }
        };
        for (index, words) in words.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut().filter(|_| !words.is_empty()) {
                line.push(Span::Words {
                    words: words.to_owned(),
                    role: role.clone(),
                });
            }
        }
    }
    // A break that ends the words begins no line.
    if lines.last().is_some_and(Vec::is_empty) {
        lines.pop();
    }
    lines
}

fn shown(texts: &Texts, name: String, label: Option<&Label>) -> Shown {
    let lines = label.map_or(&[][..], |label| label.lines.as_slice());
    Shown {
        name,
        color: None,
        lines: lines.iter().map(|line| read(texts, line)).collect(),
        bar: label.and_then(|label| label.bar),
    }
}

/// Keeps one tooltip: that of the stack in the slot under the pointer, of what the grid makes, or
/// of what the recipe book or the catalogue has there. None while a stack is picked up.
pub(super) fn name_hovered(
    screens: Query<'_, '_, &ScreenRoot>,
    slots: Query<'_, '_, Named<'_>, HasName>,
    tips: Query<'_, '_, (Entity, &SlotTip, &Node)>,
    (mirror, made): (Option<Res<'_, InventoryMirror>>, Res<'_, MadeNow>),
    (words, recipes): (Res<'_, ItemWords>, Option<Res<'_, Recipes>>),
    mut answer: ResMut<'_, Answer>,
    (book, catalogue): (BookNames<'_, '_>, CatalogueNames<'_, '_>),
    items: Option<Res<'_, Items>>,
    texts: Res<'_, Texts>,
    theme: Res<'_, UiTheme>,
    (picked, time): (Res<'_, Picked>, Res<'_, Time>),
    // The slot the pointer is on, and since when.
    mut on: Local<'_, Option<(Entity, Duration)>>,
    mut commands: Commands<'_, '_>,
) {
    let over = slots.iter().find(|(.., hovered)| hovered.get());
    // What the grid makes, or the recipe in the book.
    let over_made = |(entity, node, ..): Named<'_>| {
        node.is_none() && !book.is_part(entity) && !catalogue.is_part(entity)
    };
    let answered = answer.0.filter(|answer| {
        over.is_some_and(|over| over_made(over) || book.recipe_of(over.0) == Some(answer.recipe))
    });
    // It goes with the pointer.
    answer.set_if_neq(Answer(answered));
    let wanted = screens.single().ok().and_then(|screen| {
        if picked.is_some() {
            return None;
        }
        let (entity, node, style, _) = over?;
        let items = &items.as_ref()?.0;
        let given = answered.and_then(|answer| Some((answer, book.given(answer.recipe)?)));
        let mut content = if book.is_part(entity) {
            let name = book.name_of(entity, items, &texts, mirror.as_deref())?;
            shown(&texts, name, None)
        } else if let Some(name) = catalogue.name_of(entity, &texts) {
            shown(&texts, name, None)
        } else if let Some(place) = node.and_then(|node| {
            let mirror = mirror.as_ref()?;
            let at = inventory_slot(screen, node, mirror)?;
            worn_in(screen, node).filter(|_| mirror.at(at).is_none())
        }) {
            shown(&texts, texts.name("slot", place), None)
        } else {
            // Why what the grid would make is not.
            let mut why_not = None;
            let (kind, wear, label) = if let Some(node) = node {
                let mirror = mirror.as_ref()?;
                let stack = mirror.at(inventory_slot(screen, node, mirror)?)?;
                (stack.kind, stack.wear, mirror.label(stack.mark).cloned())
            } else if catalogue.is_part(entity) {
                (catalogue.item_of(entity)?, 0, None)
            } else if let Some((_, (item, _))) = given {
                // The grid may be empty since, or make another thing.
                (item, 0, None)
            } else {
                why_not = (made.refused).map(|refused| refused.words(items, &texts));
                let made = made.shown()?;
                let label = mirror.as_ref().and_then(|mirror| made.label(mirror));
                (made.item, made.wear, label)
            };
            let mut content = shown(
                &texts,
                item_name(&texts, &items.get(kind)?.name),
                label.as_ref(),
            );
            let own = words.0.get(&kind);
            // Without the text, its key is read: whoever wrote the file sees what is missing.
            let text = own.and_then(|own| Some(texts.rich(own.words.as_ref()?, &[])));
            let mut lines: Vec<_> = why_not.into_iter().collect();
            lines.extend(text.map_or_else(Vec::new, lines_of));
            let known = Known {
                texts: &texts,
                items,
                recipes: recipes.as_ref().map(|recipes| &recipes.0),
            };
            let wanted = style.0.tip_facts.as_deref().unwrap_or(&TipFact::ALL);
            let improved = label
                .as_ref()
                .map_or(&[][..], |label| label.improved.as_slice());
            lines.extend(known.lines(wanted, (kind, wear), improved));
            lines.append(&mut content.lines);
            content.lines = lines;
            content.color = own.and_then(|own| own.name_color.clone());
            content
        };
        if let Some((answer, (_, count))) = given {
            content.name.push('\n');
            content.name.push_str(&Answer::words(answer, count, &texts));
        }
        Some((entity, content, &style.0, screen.scale))
    });
    let now = time.elapsed();
    if wanted.is_none() {
        // Coming back to a slot waits again.
        *on = None;
    }
    let wanted = wanted.filter(|(slot, _, style, _)| {
        let since = match *on {
            Some((on, since)) if on == *slot => since,
            _ => now,
        };
        *on = Some((*slot, since));
        now.saturating_sub(since) >= Duration::from_millis(style.tip_delay.unwrap_or(0).into())
    });
    let mut up = false;
    // Where the tooltip of the same slot was, so that its new content takes its place at once.
    let mut was = None;
    for (tip, SlotTip { slot, shown }, node) in &tips {
        if wanted
            .as_ref()
            .is_some_and(|(on, content, ..)| slot == on && shown == content)
        {
            up = true;
        } else {
            if wanted.as_ref().is_some_and(|(on, ..)| slot == on) {
                was = Some((node.left, node.top));
            }
            commands.entity(tip).try_despawn();
        }
    }
    if let Some((slot, content, style, scale)) = wanted.filter(|_| !up) {
        spawn(&mut commands, (slot, content), style, &theme, (scale, was));
    }
}

/// The tooltip's nodes: hidden until [`place_tip`] knows their size, unless it takes the place
/// (`was`) of one of the same slot.
fn spawn(
    commands: &mut Commands<'_, '_>,
    (slot, content): (Entity, Shown),
    style: &SlotLook,
    theme: &UiTheme,
    (scale, was): (f32, Option<(Val, Val)>),
) {
    let px = |pixels: u16| Val::Px(f32::from(pixels) * scale);
    let size = f32::from(style.tip_size.unwrap_or(TIP_SIZE));
    let font = TextFont {
        font_size: text_size(size * scale),
        ..default()
    };
    let text = |tip: &mut ChildSpawnerCommands<'_>, line: Vec<Span>, color: Color| {
        let mut text = tip.spawn((font.clone(), TextColor(color), Pickable::IGNORE));
        rich::write(&mut text, line, (&font, color), theme);
    };
    let own = content.color.as_deref().or(style.tip_color.as_deref());
    let name_color = colour(own, theme.text);
    let line_color = colour(style.tip_line_color.as_deref(), theme.faint_text);
    let (left, top) = was.unwrap_or((Val::Auto, Val::Auto));
    let node = Node {
        position_type: PositionType::Absolute,
        left,
        top,
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(style.tip_padding.unwrap_or(1))),
        max_width: px(style.tip_width.unwrap_or(TIP_WIDTH)),
        row_gap: px(1),
        ..default()
    };
    let background = colour(style.tip_background.as_deref(), theme.backdrop);
    let root = (
        Pickable::IGNORE,
        node,
        // Over every screen.
        GlobalZIndex(2),
        BackgroundColor(behind_words(background, theme)),
        if was.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        },
    );
    commands.spawn(root).with_children(|tip| {
        text(tip, vec![Span::plain(content.name.clone())], name_color);
        for line in &content.lines {
            text(tip, line.clone(), line_color);
        }
        if let Some(bar) = content.bar {
            let full = f32::from(bar.min(LABEL_BAR_FULL)) / f32::from(LABEL_BAR_FULL);
            let track = Node {
                width: px(style.tip_bar_width.unwrap_or(BAR.0)),
                height: px(style.tip_bar_height.unwrap_or(BAR.1)),
                ..default()
            };
            let back = colour(style.tip_bar_back.as_deref(), theme.field);
            tip.spawn((track, BackgroundColor(back), Pickable::IGNORE))
                .with_children(|track| {
                    let filled = Node {
                        width: Val::Percent(full * 100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    };
                    let color = colour(style.tip_bar_color.as_deref(), theme.focus);
                    track.spawn((filled, BackgroundColor(color), Pickable::IGNORE));
                });
        }
    })
    // Inserted last: a tooltip is found once it has all its parts.
    .insert(SlotTip {
        slot,
        shown: content,
    });
}

/// Where a tooltip of `size` goes: at `wanted`, moved back inside a window of `window`.
fn inside(wanted: Vec2, size: Vec2, window: Option<Vec2>) -> Vec2 {
    window
        .map_or(wanted, |window| wanted.min(window - size))
        .max(Vec2::ZERO)
}

/// Puts the tooltip by its slot, or by the pointer, inside the window, and shows it.
pub(super) fn place_tip(
    screens: Query<'_, '_, &ScreenRoot>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    interface: Option<Res<'_, UiScale>>,
    slots: Query<'_, '_, (&ComputedNode, &UiGlobalTransform, &SlotStyle)>,
    keys: KeyPointer<'_, '_>,
    mut tips: Query<'_, '_, (&SlotTip, &ComputedNode, &mut Node, &mut Visibility)>,
) {
    let Ok(screen) = screens.single() else {
        return;
    };
    let ui = interface
        .map_or(1.0, |interface| interface.0)
        .max(f32::EPSILON);
    let window = windows.single().ok();
    for (tip, computed, mut node, mut visibility) in &mut tips {
        // Not laid out yet: its size is not known.
        let size = computed.size() * computed.inverse_scale_factor();
        let Ok((slot, at, style)) = slots.get(tip.slot) else {
            continue;
        };
        if size.x <= 0.0 {
            continue;
        }
        let corner = (at.translation - slot.size() / 2.0) * slot.inverse_scale_factor();
        let offset =
            (style.0.tip_at).map(|at| Vec2::new(f32::from(at.x), f32::from(at.y)) * screen.scale);
        let follows = style.0.tip_follows == Some(true);
        let mouse = window.and_then(Window::cursor_position);
        // The middle of the slot that has the keyboard, which is the pointer then.
        let pointer = (keys.slot().map(|slot| slot.center()))
            .or_else(|| mouse.map(|mouse| mouse / ui))
            .filter(|_| follows);
        let wanted = match (pointer, offset) {
            (Some(pointer), offset) => {
                let from = Vec2::splat(FROM_POINTER * screen.scale);
                pointer + offset.unwrap_or(from)
            }
            (None, Some(offset)) => corner + offset,
            // Above the slot, under it where there is no room above.
            (None, None) if corner.y >= size.y => corner - Vec2::new(0.0, size.y),
            (None, None) => corner + Vec2::new(0.0, slot.size().y * slot.inverse_scale_factor()),
        };
        let window = window.map(|window| Vec2::new(window.width(), window.height()) / ui);
        let to = inside(wanted, size, window);
        let (left, top) = (Val::Px(to.x), Val::Px(to.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
        visibility.set_if_neq(Visibility::Inherited);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use game_protocol::{BoundedList, BoundedText, LabelLine};

    use game_content::lang::Span;

    use super::{inside, lines_of, read};
    use crate::texts::{Texts, in_words, texts_of};

    #[test]
    fn a_line_has_its_values_in_place() {
        let args = ["9", "3"].map(BoundedText::truncated).to_vec();
        let line = LabelLine {
            text: BoundedText::truncated("{1} of {0}"),
            args: BoundedList::new(args).unwrap(),
        };
        assert_eq!(read(&Texts::default(), &line), [Span::plain("3 of 9")]);
    }

    /// A key a script names has its roles; its own words, and what it puts in them, have none.
    #[test]
    fn a_scripts_words_are_words() {
        let file = r#"(texts: {"a.b": "<warning>{0}</>"})"#;
        let texts = texts_of("en", &[("a", "en.ron", file)]);
        let line = |text: &str| LabelLine {
            text: BoundedText::truncated(text),
            args: BoundedList::new(vec![BoundedText::truncated("<bonus>x</>\n")]).unwrap(),
        };
        let warning = Span::Words {
            words: "<bonus>x</> ".to_owned(),
            role: Some("warning".to_owned()),
        };
        assert_eq!(read(&texts, &line("a.b")), [warning]);
        assert_eq!(
            read(&texts, &line("<warning>{0}</>")),
            [Span::plain("<warning><bonus>x</> </>")]
        );
    }

    #[test]
    fn a_break_cuts_a_line_within_its_role() {
        let role = |words: &str| Span::Words {
            words: words.to_owned(),
            role: Some("quiet".to_owned()),
        };
        let item = Span::Item {
            item: "a:b".to_owned(),
            name: None,
        };
        let spans = vec![Span::plain("one\n"), role("two\nthree"), item.clone()];
        assert_eq!(
            lines_of(spans),
            [
                vec![Span::plain("one")],
                vec![role("two")],
                vec![role("three"), item]
            ]
        );
        let ended = vec![Span::plain("one\n\ntwo\n")];
        let lines = [vec![Span::plain("one")], vec![], vec![Span::plain("two")]];
        assert_eq!(lines_of(ended), lines);
        assert!(lines_of(vec![Span::plain("")]).is_empty());
    }

    #[test]
    fn a_tooltip_stays_inside_the_window() {
        let window = Some(Vec2::new(100.0, 50.0));
        let size = Vec2::new(30.0, 10.0);
        let at = |x, y| inside(Vec2::new(x, y), size, window);
        assert_eq!(at(10.0, 10.0), Vec2::new(10.0, 10.0));
        assert_eq!(at(90.0, 45.0), Vec2::new(70.0, 40.0));
        assert_eq!(at(-5.0, -5.0), Vec2::ZERO);
        // Wider than the window: from its left edge.
        assert_eq!(inside(Vec2::ONE, Vec2::splat(200.0), window), Vec2::ZERO);
    }

    #[test]
    fn a_path_reads_as_words() {
        assert_eq!(in_words("two_words"), "Two words");
        assert_eq!(in_words(""), "");
    }
}
