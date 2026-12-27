//! How a picture fills a node of another shape: [`Covering`] cuts what goes past, around the point the
//! look says to keep, so that nothing is stretched. The cut follows the node, whatever resizes it, and
//! moves nothing: it only says which part of the texture is drawn.

use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::ui_render::ImageNodeAssetChangedSystems;
use game_content::screens::{Focus, ImageFit};

/// A picture that covers its node.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Covering {
    /// What stays in sight, from the texture's top left corner (0) to its bottom right one (1).
    focus: Vec2,
}

impl Covering {
    /// What `fit` and `focus` ask of a picture, `None` for one that is stretched.
    pub(crate) fn of(fit: ImageFit, focus: Option<Focus>) -> Option<Self> {
        match fit {
            ImageFit::Stretch => None,
            ImageFit::Cover => {
                let Focus { x, y } = focus.unwrap_or_default();
                Some(Self {
                    focus: Vec2::new(f32::from(x), f32::from(y)) / 100.0,
                })
            }
        }
    }

    /// The part of a texture of `texture` pixels that covers a node of `node`: the node's shape, and as
    /// large as the texture allows. `None` where one of them has no size.
    fn part(self, node: Vec2, texture: Vec2) -> Option<Rect> {
        if node.min_element() <= 0.0 || texture.min_element() <= 0.0 {
            return None;
        }
        let seen = node / (node / texture).max_element();
        let from = (texture - seen).max(Vec2::ZERO) * self.focus;
        Some(Rect::from_corners(from, from + seen))
    }
}

/// Cuts each picture as its node now is. One still being read is cut once its size is known: until then
/// it draws nothing.
fn cut(
    images: Option<Res<'_, Assets<Image>>>,
    mut pictures: Query<'_, '_, (&Covering, &ComputedNode, &mut ImageNode)>,
) {
    let Some(images) = images else {
        return;
    };
    for (covering, node, mut picture) in &mut pictures {
        let Some(texture) = images.get(&picture.image) else {
            continue;
        };
        let part = covering.part(node.size(), texture.size_f32());
        if picture.rect != part {
            picture.rect = part;
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        // The sizes of this frame, and before what looks for pictures that changed.
        cut.after(UiSystems::Layout)
            .before(UiSystems::PostLayout)
            .before(ImageNodeAssetChangedSystems),
    );
}

#[cfg(test)]
mod tests;
