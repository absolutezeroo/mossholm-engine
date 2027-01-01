//! The elements of a look that show a picture or how full something is (`Image`, `Icon`, `Preview`, `Progress`), and
//! what fills one over the game.

use bevy::prelude::*;
use game_content::screens::{Direction, Element, ElementKind, Fill, Focus, ImageFit};

use super::{Blinks, Builder, HudFill, Item, Measure, MenuProgress, MenuProgressFill, NotBuilt};
use crate::previews::{Previewed, stands_for};
use crate::ui::fit::Covering;
use crate::ui::look::{length, picture, revealed, text_colour};

impl Builder<'_> {
    /// What fills an element of this `kind`, in a display.
    pub(super) fn filled_by(&self, kind: &ElementKind) -> Result<Option<Measure>, NotBuilt> {
        let (ElementKind::Image {
            fill: Some(Fill { value, .. }),
            ..
        }
        | ElementKind::Progress {
            value: Some(value), ..
        }) = kind
        else {
            return Ok(None);
        };
        let Some(reads) = &self.reads else {
            return Ok(None);
        };
        let found = reads.number(value);
        found.map(Some).ok_or_else(|| reads.missing(value))
    }

    /// Puts on `entity` what `element` shows, if it is one of these, filled `by` this ([`Self::filled_by`]).
    pub(super) fn pictured(
        &self,
        entity: &mut EntityCommands<'_>,
        element: &Element,
        by: Option<Measure>,
        item: Option<&Item>,
    ) {
        match &element.kind {
            ElementKind::Progress { color, back, .. } => {
                self.progress(entity, (color.as_deref(), back.as_deref()), by);
            }
            ElementKind::Icon { blinks_s, .. } => {
                if let Some(icon) = item.and_then(|item| item.icon.as_deref()) {
                    entity.insert(picture(self.image(icon), element.slice, self.pixels.scale));
                }
                if let Some(seconds) = blinks_s {
                    entity.insert(Blinks(f32::from(*seconds)));
                }
            }
            ElementKind::Preview {
                fallback,
                fit,
                focus,
            } => self.preview(entity, fallback, (*fit, *focus), item),
            ElementKind::Image {
                texture,
                fill,
                fit,
                focus,
                tint,
            } => {
                let mut picture = picture(self.image(texture), element.slice, self.pixels.scale);
                picture.color = text_colour(tint.as_deref(), self.parts.theme, picture.color);
                if let (Some(fill), Some(by)) = (fill, by) {
                    let toward = fill.toward;
                    let layout = &element.layout;
                    let size = |side| length(side, self.pixels.scale);
                    let (window, full) = revealed(toward, size(layout.width), size(layout.height));
                    entity.with_child((
                        window,
                        HudFill { by, toward },
                        Pickable::IGNORE,
                        children![(full, picture, Pickable::IGNORE)],
                    ));
                } else {
                    entity.insert(picture);
                    if let Some(covering) = Covering::of(*fit, *focus) {
                        // A scene behind the menu: a click on it is a click on nothing.
                        entity.insert((covering, Pickable::IGNORE));
                    }
                }
            }
            _ => {}
        }
    }

    /// A bar of these colours, filled `by` this or, in a menu, by the menu.
    fn progress(
        &self,
        entity: &mut EntityCommands<'_>,
        (color, back): (Option<&str>, Option<&str>),
        by: Option<Measure>,
    ) {
        let theme = self.parts.theme;
        let back = text_colour(back, theme, theme.faint_text);
        let filled = text_colour(color, theme, theme.text);
        if let Some(by) = by {
            let toward = Direction::Right;
            let (window, _) = revealed(toward, Val::ZERO, Val::ZERO);
            entity.insert(BackgroundColor(back)).with_child((
                window,
                HudFill { by, toward },
                BackgroundColor(filled),
                Pickable::IGNORE,
            ));
            return;
        }
        entity.insert((MenuProgress, BackgroundColor(back), Visibility::Hidden));
        entity.with_child((
            MenuProgressFill,
            Node {
                width: Val::ZERO,
                height: Val::Percent(100.0),
                ..default()
            },
            BackgroundColor(filled),
        ));
    }

    /// The picture of `item` kept on the disk, one of `fallback` standing for it until it is there.
    fn preview(
        &self,
        entity: &mut EntityCommands<'_>,
        fallback: &[String],
        (fit, focus): (ImageFit, Option<Focus>),
        item: Option<&Item>,
    ) {
        let id = item.map_or("", |item| item.id.as_str());
        let fallback = stands_for(fallback, id)
            .map(|name| self.image(name))
            .unwrap_or_default();
        entity.insert(picture(fallback.clone(), None, self.pixels.scale));
        if let Some(covering) = Covering::of(fit, focus) {
            entity.insert(covering);
        }
        if let Some(key) = item.and_then(|item| item.preview.clone()) {
            entity.insert(Previewed { key, fallback });
        }
    }
}
