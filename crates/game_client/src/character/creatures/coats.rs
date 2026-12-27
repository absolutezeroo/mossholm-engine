//! The colours a kind of creature comes in ([`game_content::creature_looks::Coat`]): the materials of its model,
//! tinted or with another picture, each made once for all that wear it.

use bevy::image::{ImageLoaderSettings, ImageSampler};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::creature_looks::Coat;
use game_protocol::CreatureName;

/// Starts to read the picture at `path`, laid on a model as the ones inside models are.
pub(super) fn read_skin(server: &AssetServer, path: String) -> Handle<Image> {
    server
        .load_builder()
        .with_settings(|settings: &mut ImageLoaderSettings| {
            settings.sampler = ImageSampler::nearest();
        })
        .load(path)
}

/// What a coat changes of a model.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Paint {
    tint: Color,
    skin: Option<Handle<Image>>,
}

impl Paint {
    /// Of `coat`, whose picture is `skin`, once it is read.
    pub fn new(coat: &Coat, skin: Option<Handle<Image>>) -> Self {
        let (red, green, blue) = coat.tint;
        Self {
            tint: Color::srgb_u8(red, green, blue),
            skin,
        }
    }

    /// Whether anything looks otherwise in it.
    pub fn changes(&self) -> bool {
        self.skin.is_some() || self.tint != Color::srgb_u8(255, 255, 255)
    }

    fn on(&self, mut material: StandardMaterial) -> StandardMaterial {
        let (own, tint) = (material.base_color.to_linear(), self.tint.to_linear());
        material.base_color = LinearRgba {
            red: own.red * tint.red,
            green: own.green * tint.green,
            blue: own.blue * tint.blue,
            alpha: own.alpha,
        }
        .into();
        if let Some(skin) = &self.skin {
            material.base_color_texture = Some(skin.clone());
        }
        material
    }
}

/// A coat of a kind, by its place in its look.
#[derive(Clone, Debug)]
pub(super) struct Wears {
    pub kind: CreatureName,
    pub at: usize,
    pub paint: Paint,
}

/// The materials of the coats drawn, by the kind, the coat and the material of the model it is made of. For as
/// long as the models are kept: the number of one that is gone may be another's.
#[derive(Default, Debug)]
pub(super) struct Coated(
    HashMap<(CreatureName, usize, AssetId<StandardMaterial>), Handle<StandardMaterial>>,
);

impl Coated {
    /// `source` as `wears` has it.
    pub fn paint(
        &mut self,
        wears: &Wears,
        source: &Handle<StandardMaterial>,
        all: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        let key = (wears.kind.clone(), wears.at, source.id());
        let made = self.0.entry(key).or_insert_with(|| {
            let own = all.get(source).cloned().unwrap_or_default();
            all.add(wears.paint.on(own))
        });
        made.clone()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coat(tint: (u8, u8, u8)) -> Coat {
        Coat {
            weight: 1.0,
            tint,
            skin: None,
        }
    }

    #[test]
    fn a_coat_is_made_once_and_leaves_the_model_as_it_is() {
        let mut all = Assets::<StandardMaterial>::default();
        let picture = Handle::<Image>::default();
        let source = all.add(StandardMaterial {
            base_color_texture: Some(picture.clone()),
            ..default()
        });
        let wears = |at, tint| Wears {
            kind: CreatureName::new("a:walker").unwrap(),
            at,
            paint: Paint::new(&coat(tint), None),
        };
        let mut coated = Coated::default();
        let dark = coated.paint(&wears(1, (128, 128, 128)), &source, &mut all);
        assert_eq!(
            coated.paint(&wears(1, (128, 128, 128)), &source, &mut all),
            dark
        );
        let red = coated.paint(&wears(2, (255, 0, 0)), &source, &mut all);
        assert_ne!(dark, red);
        assert_eq!(all.len(), 3);
        let of = |handle: &Handle<StandardMaterial>| all.get(handle).unwrap();
        assert_eq!(of(&source).base_color, Color::WHITE);
        let shown = of(&dark).base_color.to_srgba();
        assert!((shown.red - 128.0 / 255.0).abs() < 1e-3 && shown.alpha == 1.0);
        assert_eq!(of(&dark).base_color_texture, Some(picture));
    }

    #[test]
    fn a_white_coat_changes_nothing_and_a_picture_does() {
        assert!(!Paint::new(&coat((255, 255, 255)), None).changes());
        assert!(Paint::new(&coat((255, 255, 254)), None).changes());
        assert!(Paint::new(&coat((255, 255, 255)), Some(Handle::default())).changes());
    }
}
