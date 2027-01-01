//! The pictures of items in the texts of the language files (`docs/specs/rich-text.md`): each place
//! ([`ItemPicture`]) shows its item once it is drawn, and until then, or without one, what names it.

use bevy::prelude::*;
use bevy::text::RemSize;
use game_sim::Items;

use super::slots::{ItemIcons, WantedIcons};
use crate::ui::rich::ItemPicture;
use crate::ui::scale;

/// Gives each place its picture, and asks for those nobody holds.
pub(super) fn draw(
    mut places: Query<'_, '_, (&ItemPicture, &mut InlineImage)>,
    mut spans: Query<'_, '_, &mut TextSpan>,
    items: Option<Res<'_, Items>>,
    icons: Res<'_, ItemIcons>,
    size: Option<Res<'_, RemSize>>,
    mut wanted: ResMut<'_, WantedIcons>,
) {
    let Some(items) = items else {
        return;
    };
    let larger = scale::of_words(size.as_deref());
    for (place, mut image) in &mut places {
        let Some(kind) = items.0.id_of(&place.item) else {
            continue;
        };
        if !wanted.iter().any(|held| held == kind) {
            wanted.add(kind);
        }
        let icon = icons.0.get(&kind).and_then(Option::as_ref);
        let (picture, height) = match icon {
            Some(icon) => (icon.clone(), place.height * larger),
            None => (InlineImage::default().image, 0.0),
        };
        if image.image == picture && image.height == Some(height) {
            continue;
        }
        image.image = picture;
        image.height = Some(height);
        if let Some((name, words)) = &place.name
            && let Ok(mut span) = spans.get_mut(*name)
        {
            span.0 = if icon.is_some() {
                String::new()
            } else {
                words.clone()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use game_content::lang::Span;
    use game_content::test_support::shipped;

    use super::*;
    use crate::ui::rich;
    use crate::ui::theme::UiTheme;

    /// The name goes as the picture comes, and is back when there is none any more; an item no pack has keeps its name.
    #[test]
    fn a_picture_takes_the_place_of_the_name() {
        let shipped = shipped();
        let (kind, item) = shipped.items.iter().next().expect("an item");
        let (item, items) = (item.name.clone(), Items(shipped.items.clone()));
        let mut world = World::new();
        world.insert_resource(items);
        world.init_resource::<ItemIcons>();
        world.init_resource::<WantedIcons>();
        let spans = [item.as_str(), "ns:gone"].map(|item| Span::Item {
            item: item.to_owned(),
            name: Some(format!("the {item}")),
        });
        let write = move |mut commands: Commands<'_, '_>| {
            let font = TextFont::from_font_size(12.0);
            let theme = UiTheme::default();
            let mut text = commands.spawn_empty();
            rich::write(&mut text, spans.to_vec(), (&font, Color::WHITE), &theme);
        };
        world.run_system_once(write).expect("written");
        let shown = |world: &mut World| {
            world.run_system_once(draw).expect("drawn");
            let mut names = world.query::<&TextSpan>();
            let mut names: Vec<String> = names.iter(world).map(|span| span.0.clone()).collect();
            names.sort();
            let mut images = world.query::<&InlineImage>();
            let seen = |image: &&InlineImage| image.height == Some(12.0);
            (names, images.iter(world).filter(seen).count())
        };
        let mut named = vec![format!("the {item}"), "the ns:gone".to_owned()];
        named.sort();
        assert_eq!(shown(&mut world), (named.clone(), 0));
        let asked: Vec<_> = world.resource::<WantedIcons>().iter().collect();
        assert_eq!(asked, [kind]);

        let icon = Handle::<Image>::default();
        world.resource_mut::<ItemIcons>().0.insert(kind, Some(icon));
        let left = vec![String::new(), "the ns:gone".to_owned()];
        assert_eq!(shown(&mut world), (left, 1));

        world.resource_mut::<ItemIcons>().0.clear();
        assert_eq!(shown(&mut world), (named, 0));
    }
}
