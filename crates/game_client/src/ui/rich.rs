//! Texts with parts in a role's colour and pictures of items (`docs/specs/rich-text.md`): the [`Span`]s of a text of the
//! language files, as what `bevy_ui` lays out and wraps in one. A text without any is one `Text`, as it was.
//!
//! One whose arguments change carries [`Worded`], and is written again with them. Who has the pictures of the items gives
//! them to [`ItemPicture`] (`screens::pictures`).

use bevy::prelude::*;
use bevy::ui::UiSystems;
use game_content::lang::Span;

use super::fade::Faded;
use super::scale;
use super::theme::UiTheme;
use crate::texts::Texts;

/// On a text that says `key` of the language files with these arguments.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub(crate) struct Worded {
    pub key: String,
    pub args: Vec<String>,
}

/// On each part of a text after its first words.
#[derive(Component, Debug)]
struct Part;

/// On the place of an item's picture in a text, as high as the words once there is one: `height` for a player who chose no
/// larger text.
#[derive(Component, Debug)]
pub(crate) struct ItemPicture {
    pub item: String,
    pub height: f32,
    /// What says the item while it has no picture, and its words.
    pub name: Option<(Entity, String)>,
}

/// Writes `spans` in `text`, in this font and this colour where no role has its own.
pub(crate) fn write(
    text: &mut EntityCommands<'_>,
    spans: Vec<Span>,
    (font, color): (&TextFont, Color),
    theme: &UiTheme,
) {
    let mut spans = spans.into_iter().peekable();
    let first = spans.next_if(|span| matches!(span, Span::Words { role: None, .. }));
    let words = match first {
        Some(Span::Words { words, .. }) => words,
        _ => String::new(),
    };
    text.insert(Text::new(words));
    if spans.peek().is_none() {
        return;
    }
    let height = match font.font_size {
        FontSize::Px(size) => size,
        size => scale::pixels(size).unwrap_or(theme.row_font_size),
    };
    text.with_children(|parts| {
        let say = |parts: &mut ChildSpawnerCommands<'_>, words: String, color: Color| {
            parts
                .spawn((Part, TextSpan::new(words), font.clone(), TextColor(color)))
                .id()
        };
        for span in spans {
            match span {
                Span::Words { words, role } => {
                    let own = role.and_then(|role| theme.roles.get(&role).copied());
                    say(parts, words, own.unwrap_or(color));
                }
                Span::Item { item, name } => {
                    // One of the two is seen: which comes first is nothing.
                    let name = name.map(|name| (say(parts, name.clone(), color), name));
                    parts.spawn((
                        Part,
                        // No room taken before there is a picture.
                        InlineImage {
                            height: Some(0.0),
                            ..default()
                        },
                        ItemPicture { item, height, name },
                    ));
                }
            }
        }
    });
}

/// Writes again the texts whose arguments changed, or all when the language or the theme did.
fn word(
    said: Query<
        '_,
        '_,
        (
            Entity,
            Ref<'_, Worded>,
            &TextFont,
            &TextColor,
            Option<&Faded>,
            Option<&Children>,
        ),
    >,
    parts: Query<'_, '_, (), With<Part>>,
    (texts, theme): (Res<'_, Texts>, Res<'_, UiTheme>),
    mut commands: Commands<'_, '_>,
) {
    let all = texts.is_changed() || theme.is_changed();
    for (entity, said, font, color, faded, children) in &said {
        if !(all || said.is_changed()) {
            continue;
        }
        for &child in children.into_iter().flatten() {
            if parts.contains(child) {
                commands.entity(child).despawn();
            }
        }
        let spans = texts.rich(&said.key, &said.args);
        // The new parts are whole, as what is written in a display is.
        let color = faded.map_or(color.0, |faded| faded.whole_words(color.0));
        write(&mut commands.entity(entity), spans, (font, color), &theme);
    }
}

/// Where the texts that changed are written again: their pictures come after.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Wording;

pub fn plugin(app: &mut App) {
    app.init_resource::<Texts>().add_systems(
        PostUpdate,
        // Before what measures them, in the frame that changed them.
        word.in_set(Wording)
            .before(UiSystems::Content)
            // It changes nothing of a font: it marks them all, for their texts to be measured again.
            .ambiguous_with(bevy::text::load_font_assets_into_font_collection),
    );
}

#[cfg(test)]
mod tests;
