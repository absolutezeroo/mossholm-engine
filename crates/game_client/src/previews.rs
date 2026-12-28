//! The pictures of what a menu lists, such as the worlds of Solo: a `Preview` element of a look shows
//! that of its item once it is read, and a texture of its pack until then, or for good without one.
//!
//! The client never touches a world's files (ADR 0018): each frame [`follow`] says which pictures are
//! wanted, those in sight first ([`WorldPreviews`]); the `game` binary reads them one at a time off the
//! main thread, has them judged by [`decode`], and answers. A picture is known by its item **and** the
//! stamp of its file ([`PreviewKey`]): an answer nothing shows any more is dropped, and a list built
//! again shows at once what it had.
//!
//! At most [`MAX_KEPT`] are held, those near what is in sight; the list may be as long as it likes.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::time::SystemTime;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui_widgets::ScrollArea;

/// The most pixels a side of a picture may have.
pub const MAX_PREVIEW_SIDE: u32 = 512;
/// The most pictures held at once.
const MAX_KEPT: usize = 32;

/// What tells a picture from the one its item had before.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PreviewStamp {
    pub modified: Option<SystemTime>,
    pub bytes: u64,
}

/// One picture: whose it is, and which.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct PreviewKey {
    /// The item, as its list names it.
    pub id: String,
    pub stamp: PreviewStamp,
}

/// A picture that was judged, as rows of red, green, blue and alpha bytes. Only [`decode`] makes one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PreviewPicture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl PreviewPicture {
    fn into_image(self) -> Image {
        let size = Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: 1,
        };
        let mut image = Image::new(
            size,
            TextureDimension::D2,
            self.rgba,
            TextureFormat::Rgba8UnormSrgb,
            // Its pixels are on the card alone.
            RenderAssetUsages::RENDER_WORLD,
        );
        // A scene, not a drawing made of large pixels.
        image.sampler = ImageSampler::linear();
        image
    }
}

/// The picture whose PNG file is `bytes`, its size judged before its pixels are decoded.
///
/// # Errors
///
/// Why it is not shown: another format, a side of 0 or above [`MAX_PREVIEW_SIDE`], or a damaged file.
pub fn decode(bytes: &[u8]) -> Result<PreviewPicture, String> {
    let png = || ::image::ImageReader::with_format(Cursor::new(bytes), ::image::ImageFormat::Png);
    let (width, height) = png().into_dimensions().map_err(|error| error.to_string())?;
    let side = 1..=MAX_PREVIEW_SIDE;
    if !side.contains(&width) || !side.contains(&height) {
        return Err(format!(
            "{width} x {height}, at most {MAX_PREVIEW_SIDE} a side"
        ));
    }
    let rgba = png().decode().map_err(|error| error.to_string())?;
    Ok(PreviewPicture {
        width,
        height,
        rgba: rgba.into_rgba8().into_raw(),
    })
}

/// A picture held.
struct Kept {
    image: Handle<Image>,
    /// The last turn of [`follow`] it was near what is in sight.
    seen: u64,
}

/// The pictures wanted, being read and held. The binary that keeps the files takes from it
/// ([`WorldPreviews::take_wanted`]) and gives back ([`WorldPreviews::answer`]).
#[derive(Resource, Default)]
pub struct WorldPreviews {
    /// Those in sight from the top, then the nearest to it.
    wanted: Vec<PreviewKey>,
    reading: Option<PreviewKey>,
    answered: Option<(PreviewKey, Result<PreviewPicture, String>)>,
    kept: HashMap<PreviewKey, Kept>,
    turn: u64,
}

impl WorldPreviews {
    /// Whether [`WorldPreviews::take_wanted`] has one to give.
    #[must_use]
    pub fn wants(&self) -> bool {
        self.reading.is_none() && self.answered.is_none() && !self.wanted.is_empty()
    }

    /// The picture to read now, the only one until it is answered.
    pub fn take_wanted(&mut self) -> Option<PreviewKey> {
        if !self.wants() {
            return None;
        }
        let key = self.wanted.remove(0);
        self.reading = Some(key.clone());
        Some(key)
    }

    /// As if `key` had been taken to be read.
    #[cfg(test)]
    pub(crate) fn expect(&mut self, key: PreviewKey) {
        self.reading = Some(key);
    }

    /// What reading `key` came to. Dropped where it is no longer what is waited for: the menu was left
    /// since.
    pub fn answer(&mut self, key: PreviewKey, picture: Result<PreviewPicture, String>) {
        if self.reading.as_ref() == Some(&key) {
            self.reading = None;
            self.answered = Some((key, picture));
        }
    }
}

/// The pictures that could not be shown, not asked for again. Apart from the rest, which changes often:
/// a menu is built again when one is refused.
#[derive(Resource, Default)]
pub(crate) struct RefusedPreviews(HashSet<PreviewKey>);

impl RefusedPreviews {
    pub(crate) fn contains(&self, key: &PreviewKey) -> bool {
        self.0.contains(key)
    }
}

/// On a `Preview` element whose item has a picture.
#[derive(Component)]
pub(crate) struct Previewed {
    pub key: PreviewKey,
    /// Shown until it is there.
    pub fallback: Handle<Image>,
}

/// Which of `choices` stands for the item `id`: always the same, whatever the others listed (FNV-1a).
pub(crate) fn stands_for<'a>(choices: &'a [String], id: &str) -> Option<&'a String> {
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let count = u64::try_from(choices.len()).ok()?;
    let index = usize::try_from(hash.checked_rem(count)?).ok()?;
    choices.get(index)
}

/// How far `place` is from what `column` shows, up or down; 0 in sight. `None` where it is further than the
/// column is high.
fn distance(place: Rect, column: Rect) -> Option<f32> {
    let away = (column.min.y - place.max.y)
        .max(place.min.y - column.max.y)
        .max(0.0);
    (away <= column.height()).then_some(away)
}

fn place((node, at): (&ComputedNode, &UiGlobalTransform)) -> Rect {
    Rect::from_center_size(at.translation, node.size())
}

type Shown = (
    Entity,
    &'static Previewed,
    &'static ComputedNode,
    &'static UiGlobalTransform,
    &'static mut ImageNode,
);

/// Takes what was read, shows what is held, and says what to read next.
fn follow(
    mut previews: ResMut<'_, WorldPreviews>,
    mut refused: ResMut<'_, RefusedPreviews>,
    images: Option<ResMut<'_, Assets<Image>>>,
    columns: Query<'_, '_, (&ComputedNode, &UiGlobalTransform), With<ScrollArea>>,
    mut shown: Query<'_, '_, Shown>,
) {
    let previews = &mut *previews;
    previews.wanted.clear();
    let answered = previews.answered.take();
    if shown.is_empty() {
        return;
    }
    let Some(mut images) = images else {
        return;
    };
    previews.turn += 1;
    let turn = previews.turn;
    if let Some((key, picture)) = answered
        && shown.iter().any(|(_, previewed, ..)| previewed.key == key)
    {
        match picture {
            Ok(picture) => {
                let image = images.add(picture.into_image());
                previews.kept.insert(key, Kept { image, seen: turn });
            }
            Err(error) => {
                warn!("the picture of `{}` is not shown: {error}", key.id);
                refused.0.insert(key);
            }
        }
    }
    if let Ok(column) = columns.single() {
        let column = place(column);
        let mut near: Vec<(f32, f32, Entity)> = shown
            .iter()
            // One just built, or hidden, is nowhere.
            .filter(|(_, _, node, ..)| node.size().min_element() > 0.0)
            .filter_map(|(entity, _, node, at, _)| {
                let place = place((node, at));
                Some((distance(place, column)?, place.min.y, entity))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        near.truncate(MAX_KEPT);
        for (_, _, entity) in near {
            let Ok((_, previewed, ..)) = shown.get(entity) else {
                continue;
            };
            let key = &previewed.key;
            if let Some(kept) = previews.kept.get_mut(key) {
                kept.seen = turn;
            } else if !refused.contains(key)
                && previews.reading.as_ref() != Some(key)
                && !previews.wanted.contains(key)
            {
                previews.wanted.push(key.clone());
            }
        }
    }
    while previews.kept.len() > MAX_KEPT {
        let oldest = previews.kept.iter().min_by_key(|(_, kept)| kept.seen);
        let Some(key) = oldest.map(|(key, _)| key.clone()) else {
            break;
        };
        previews.kept.remove(&key);
    }
    for (_, previewed, _, _, mut picture) in &mut shown {
        let kept = previews.kept.get(&previewed.key);
        let image = kept.map_or(&previewed.fallback, |kept| &kept.image);
        // Written only when it changes: what is as it was costs a comparison.
        if picture.image != *image {
            picture.image = image.clone();
        }
    }
}

/// Gives every picture back: what listed them is closed. One still being read is dropped as it comes.
pub(crate) fn forget(
    mut previews: ResMut<'_, WorldPreviews>,
    mut refused: ResMut<'_, RefusedPreviews>,
) {
    *previews = WorldPreviews::default();
    refused.0.clear();
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<WorldPreviews>()
        .init_resource::<RefusedPreviews>()
        .add_systems(
            Update,
            // After the menus are filled, so that a row built again has its picture from its first frame;
            // this, the buttons and what breathes write pictures.
            follow
                .after(crate::ui::button::ButtonsPainted)
                .after(crate::ui::breathing::Breathed)
                .in_set(crate::schedule::ClientSet::Motion),
        );
}

#[cfg(test)]
mod tests;
