//! What the packs say of their particles ([`Looks`], ADR 0083): read before the first frame, then on a
//! task when asked (F3+A, [`ReadAgain`]) and when a world is entered, from its packs alone
//! ([`WorldPacks`]). When a file does not hold, everything stays as it was and the log says why.

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::particles::Particles;

use crate::content::{ParticleLooks, load_particle_looks};
use crate::screens::ContentDir;
use crate::shading::particles::ParticlePictures;
use crate::shading::sky::objects::Square;
use crate::skies::looks::{ReadAgain, WorldPacks};
use crate::terrain::textures::DecodedTexture;

/// The effects, what the blocks give, and where each picture is.
#[derive(Resource, Default)]
pub(crate) struct Looks {
    pub particles: Particles,
    /// The first layer of each picture's images, and how many pixels a side they have.
    pub pictures: BTreeMap<String, (u16, u8)>,
}

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<ParticleLooks>>>);

/// Puts what was read in its place.
fn take(read: ParticleLooks) -> (Looks, ParticlePictures) {
    let mut squares = Vec::new();
    let mut pictures = BTreeMap::new();
    for (name, picture) in read.pictures {
        // At most 256 images in all and 64 pixels a side (`game_content::particles`).
        let first = u16::try_from(squares.len()).unwrap_or(u16::MAX);
        let side = u8::try_from(picture.height).unwrap_or(u8::MAX);
        squares.extend(images_of(&picture));
        pictures.insert(name, (first, side));
    }
    let looks = Looks {
        particles: read.particles,
        pictures,
    };
    (looks, ParticlePictures(squares))
}

/// The squares side by side in `picture`.
fn images_of(picture: &DecodedTexture) -> impl Iterator<Item = Square> {
    let side = picture.height.max(1);
    let row = picture.width as usize * 4;
    (0..picture.width / side).map(move |number| {
        let from = (number * side) as usize * 4;
        let part = from..from + side as usize * 4;
        let rows = picture.rgba.chunks_exact(row.max(1));
        let rgba = rows.filter_map(|row| row.get(part.clone())).flatten();
        Square {
            side,
            rgba: rgba.copied().collect(),
        }
    })
}

/// Gives the app the particles of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_particle_looks(content, None) {
        Ok(read) => {
            let (looks, pictures) = take(read);
            app.insert_resource(looks).insert_resource(pictures);
        }
        Err(error) => error!("no particle is shown: {error:#}"),
    }
}

pub(crate) fn ask_again(
    mut asks: MessageReader<'_, '_, ReadAgain>,
    content: Option<Res<'_, ContentDir>>,
    packs: Res<'_, WorldPacks>,
    mut reading: ResMut<'_, Reading>,
) {
    let entered = packs.is_changed() && packs.0.is_some();
    let asked = asks.read().count() > 0;
    let Some(content) = content.filter(|_| asked || entered) else {
        return;
    };
    let (folder, packs) = (content.0.clone(), packs.0.clone());
    // What was being read, for the world before perhaps, is dropped.
    reading.0 =
        Some(IoTaskPool::get().spawn(async move { load_particle_looks(&folder, packs.as_ref()) }));
}

pub(super) fn take_again(
    mut reading: ResMut<'_, Reading>,
    mut looks: ResMut<'_, Looks>,
    mut pictures: ResMut<'_, ParticlePictures>,
) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("the particles are read again");
            let (new, squares) = take(read);
            looks.particles = new.particles;
            looks.pictures = new.pictures;
            *pictures = squares;
        }
        Err(error) => {
            error!("the particles are not read again, they stay as they were: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::default_content_dir;

    #[test]
    fn a_picture_is_cut_in_its_images() {
        let picture = DecodedTexture {
            name: "a:b".to_owned(),
            file: "b.png".to_owned(),
            width: 4,
            height: 2,
            rgba: (0..32).collect(),
        };
        let images: Vec<Square> = images_of(&picture).collect();
        assert_eq!(images.len(), 2);
        assert_eq!(
            images[0].rgba,
            [0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23]
        );
        assert_eq!(images[1].rgba[..4], [8, 9, 10, 11]);
        assert_eq!(images[1].side, 2);
    }

    /// The packs of the repository hold, and each picture has its layers.
    #[test]
    fn the_shipped_particles_are_read() {
        let (looks, pictures) = take(load_particle_looks(&default_content_dir(), None).unwrap());
        assert!(!looks.particles.effects.is_empty());
        for (name, images) in looks.particles.pictures() {
            let (first, side) = looks.pictures[name];
            for layer in first..first + images {
                assert_eq!(
                    pictures.0[usize::from(layer)].side,
                    u32::from(side),
                    "{name}"
                );
            }
        }
    }
}
