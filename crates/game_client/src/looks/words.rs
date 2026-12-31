//! The elements of a look that are words (`Text`, `GameName`, `Notice`, `Version`, `Status`): what each says, in which
//! size and colour, and what keeps it up to date. An element of words to come has its arm in [`Builder::words`], and
//! nothing else.

use bevy::prelude::*;
use game_content::screens::{ElementKind, SCREEN_TEXT_SIZE, said_of};

use super::{Builder, HudText, MenuValue, NotBuilt, Within, version};
use crate::ui::look::{text_colour, word_shadow};

/// What an element of words puts on its node.
pub(super) struct Words<'a> {
    said: String,
    /// In the pixels of what is drawn.
    size: f32,
    color: Color,
    shadow: Option<TextShadow>,
    /// The menu's value it shows.
    shows: Option<String>,
    /// What it says of what a display reads.
    follows: Option<HudText>,
    /// What marks it for the menu to follow.
    mark: Option<&'a dyn Fn(&mut EntityCommands<'_>)>,
}

impl<'a> Builder<'a> {
    /// The words of an element of this `kind`, `None` for one that is none.
    pub(super) fn words(
        &self,
        kind: &ElementKind,
        within: Within<'_>,
    ) -> Result<Option<Words<'a>>, NotBuilt> {
        let theme = self.parts.theme;
        // What they are in where the look says nothing: a size and a colour of the theme.
        let of =
            |said: String, size: Option<u16>, own: f32, color: Option<&str>, its: Color| Words {
                said,
                size: size.map_or(own, f32::from),
                color: text_colour(color, theme, its),
                shadow: None,
                shows: None,
                follows: None,
                mark: None,
            };
        Ok(Some(match kind {
            ElementKind::Text {
                text,
                value,
                size,
                color,
                shadow,
            } => {
                let (mut shows, mut follows) = (None, None);
                let said = match (value, &self.reads) {
                    (Some(value), Some(reads)) => {
                        let (name, max) = said_of(value);
                        let says = if max {
                            reads.number(name)
                        } else {
                            reads.words(name)
                        };
                        let says = says.ok_or(NotBuilt)?;
                        follows = Some(HudText { says, max });
                        String::new()
                    }
                    // An item's text, else the menu's; nothing to show is not built.
                    (Some(name), None) => {
                        let of_item = within.item.and_then(|item| {
                            let found = item.values.iter().find(|(own, _)| own == name);
                            found.map(|(_, value)| value.clone())
                        });
                        shows = Some(name.clone());
                        of_item
                            .or_else(|| (self.facts.value)(name))
                            .ok_or(NotBuilt)?
                    }
                    (None, _) => text
                        .as_ref()
                        .map(|key| self.parts.texts.get(key))
                        .unwrap_or_default(),
                };
                let own = if self.pixels.of_a_screen {
                    f32::from(SCREEN_TEXT_SIZE)
                } else if within.button {
                    theme.button_font_size
                } else {
                    theme.notice_font_size
                };
                let shadow = shadow.as_ref();
                Words {
                    shadow: shadow.map(|said| word_shadow(said, theme, self.pixels.scale)),
                    shows,
                    follows,
                    ..of(said, *size, own, color.as_deref(), theme.text)
                }
            }
            ElementKind::GameName { size, color } => {
                let name = crate::GAME_TITLE.to_owned();
                of(
                    name,
                    *size,
                    theme.title_font_size,
                    color.as_deref(),
                    theme.text,
                )
            }
            ElementKind::Notice { size, color } => {
                let notice = self.facts.notice.ok_or(NotBuilt)?.to_owned();
                of(
                    notice,
                    *size,
                    theme.notice_font_size,
                    color.as_deref(),
                    theme.notice_text,
                )
            }
            ElementKind::Version { size, color } => {
                let version = version(self.parts.texts);
                of(
                    version,
                    *size,
                    theme.small_font_size,
                    color.as_deref(),
                    theme.faint_text,
                )
            }
            ElementKind::Status { size, color } => {
                let status = self.facts.status.as_ref().ok_or(NotBuilt)?;
                let said = status.words.clone();
                Words {
                    mark: Some(status.mark),
                    ..of(
                        said,
                        *size,
                        theme.notice_font_size,
                        color.as_deref(),
                        theme.text,
                    )
                }
            }
            _ => return Ok(None),
        }))
    }
}

impl Words<'_> {
    /// Puts them on `entity`, a pixel of what is drawn being `scale` of the interface's.
    pub(super) fn write(self, entity: &mut EntityCommands<'_>, justify: Justify, scale: f32) {
        entity.insert((
            Text::new(self.said),
            TextFont {
                font_size: FontSize::Px(self.size * scale),
                ..default()
            },
            TextColor(self.color),
            TextLayout::justify(justify),
        ));
        if let Some(shadow) = self.shadow {
            entity.insert(shadow);
        }
        if let Some(name) = self.shows {
            entity.insert(MenuValue(name));
        }
        if let Some(follows) = self.follows {
            entity.insert(follows);
        }
        if let Some(mark) = self.mark {
            mark(entity);
        }
    }
}
