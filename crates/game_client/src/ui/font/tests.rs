//! The default font as the texts get it: laid out by Bevy, without a window.

use bevy::text::TextLayoutInfo;

use super::super::test_support::add_layout;
use super::*;

/// Where each letter of `text` is drawn from: a glyph's place in the atlas.
fn drawn_from(app: &mut App, text: &str) -> Vec<(AssetId<Image>, Rect)> {
    let entity = app.world_mut().spawn(Text::new(text)).id();
    app.update();
    app.world()
        .get::<TextLayoutInfo>(entity)
        .unwrap()
        .glyphs
        .iter()
        .map(|glyph| (glyph.atlas_info.texture, glyph.atlas_info.rect))
        .collect()
}

/// Names are typed in the player's language. The letters a font lacks are all drawn from the
/// same "missing" box: here each has its own glyph, none that of a letter no font has.
#[test]
fn accented_letters_are_drawn() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    add_layout(&mut app, UVec2::new(1280, 720));
    app.add_plugins(plugin);
    let letters = "éèêëàâäçîïôöùûüÿœæßñãõåøłżśčřžığαωЖя«»€…\u{E000}";
    let drawn = drawn_from(&mut app, letters);
    assert_eq!(drawn.len(), letters.chars().count());
    for (first, letter) in letters.chars().enumerate() {
        for (second, other) in letters.chars().enumerate().skip(first + 1) {
            assert_ne!(drawn[first], drawn[second], "{letter} and {other}");
        }
    }
}
