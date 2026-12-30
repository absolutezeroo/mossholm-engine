//! A decoded texture file cut into the images it holds: one alone, the tiles of a texture that
//! has some, or the frames of an animation; a file of the wrong size is an error naming it.

use game_content::texture_meta::{MAX_ANIMATION_FRAMES, TextureAnimation, Tiling, Timeline};
use game_voxel::tiles::{FULL_TILES, JoinedSides};

use super::{DecodedTexture, TEXTURE_SIZE, TextureError};

/// The name and pixels of `texture`, or the error naming its file if it is not
/// `TEXTURE_SIZE`².
pub(super) fn check_size(texture: DecodedTexture) -> Result<(String, Vec<u8>), TextureError> {
    if (texture.width, texture.height) == (TEXTURE_SIZE, TEXTURE_SIZE) {
        Ok((texture.name, texture.rgba))
    } else {
        Err(TextureError::WrongSize {
            file: texture.file,
            width: texture.width,
            height: texture.height,
        })
    }
}

/// A texture's name, its first tile and the others, from its strip; a [`Tiling::Compact`] one's
/// 47 made here.
pub(super) fn tiles_of(
    texture: DecodedTexture,
    tiling: &Tiling,
) -> Result<(String, Vec<u8>, Vec<Vec<u8>>), TextureError> {
    let (name, images) = cut(texture, tiling.images())?;
    let parts: Vec<&[u8]> = images.iter().map(Vec::as_slice).collect();
    let mut images: Vec<Vec<u8>> = match (tiling, parts.as_slice()) {
        (Tiling::Compact, &[alone, whole, column, row, corners]) => FULL_TILES
            .iter()
            .map(|&sides| compose_tile(sides, [alone, whole, column, row, corners]))
            .collect(),
        _ => images,
    };
    let first = images.remove(0);
    Ok((name, first, images))
}

/// A texture's name and the `count` images of its strip.
pub(super) fn cut(
    texture: DecodedTexture,
    count: u32,
) -> Result<(String, Vec<Vec<u8>>), TextureError> {
    if texture.width != TEXTURE_SIZE
        || Some(texture.height) != TEXTURE_SIZE.checked_mul(count)
        || texture.rgba.len() != TILE_BYTES * count as usize
    {
        return Err(TextureError::NotTiles {
            file: texture.file,
            tiles: count,
            width: texture.width,
            height: texture.height,
        });
    }
    let images = texture.rgba.as_chunks::<TILE_BYTES>().0;
    Ok((
        texture.name,
        images.iter().map(|image| image.to_vec()).collect(),
    ))
}

/// Bytes of one image's mip 0.
const TILE_BYTES: usize = (TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize;

/// The full tile joined on `sides`, each quarter from the [`Tiling::Compact`] tile whose quarter
/// joins the same way.
fn compose_tile(sides: JoinedSides, [alone, whole, column, row, corners]: [&[u8]; 5]) -> Vec<u8> {
    let joined = |bit: u8| sides.0 & bit != 0;
    let half = TEXTURE_SIZE as usize / 2;
    let mut tile = vec![0; TILE_BYTES];
    for (at, texel) in tile.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % (2 * half), at / (2 * half));
        let (vertical, horizontal, corner) = match (x < half, y < half) {
            (false, true) => (JoinedSides::UP, JoinedSides::RIGHT, JoinedSides::UP_RIGHT),
            (false, false) => (
                JoinedSides::DOWN,
                JoinedSides::RIGHT,
                JoinedSides::DOWN_RIGHT,
            ),
            (true, false) => (JoinedSides::DOWN, JoinedSides::LEFT, JoinedSides::DOWN_LEFT),
            (true, true) => (JoinedSides::UP, JoinedSides::LEFT, JoinedSides::UP_LEFT),
        };
        let source = match (joined(vertical), joined(horizontal)) {
            (false, false) => alone,
            (true, false) => column,
            (false, true) => row,
            (true, true) if joined(corner) => whole,
            (true, true) => corners,
        };
        if let Some(from) = source.get(at * 4..at * 4 + 4) {
            texel.copy_from_slice(from);
        }
    }
    tile
}

/// The name, first frame, timeline and other frames of `texture`, a vertical strip of
/// `TEXTURE_SIZE`² frames played as `animation` says.
#[expect(clippy::type_complexity, reason = "the parts of one strip, used once")]
pub(super) fn strip(
    texture: DecodedTexture,
    animation: &TextureAnimation,
) -> Result<(String, Vec<u8>, Timeline, Vec<Vec<u8>>), TextureError> {
    let count = texture.height / TEXTURE_SIZE;
    let frames = u16::try_from(count)
        .ok()
        .filter(|frames| (1..=MAX_ANIMATION_FRAMES).contains(frames))
        .filter(|_| texture.width == TEXTURE_SIZE && texture.height.is_multiple_of(TEXTURE_SIZE));
    let Some(frames) = frames else {
        return Err(TextureError::NotAStrip {
            file: texture.file,
            width: texture.width,
            height: texture.height,
        });
    };
    let timeline = animation
        .compile(frames)
        .map_err(|error| TextureError::Animation {
            file: texture.file,
            error,
        })?;
    let frame_bytes = (TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize;
    let mut images = texture.rgba.chunks_exact(frame_bytes).map(<[u8]>::to_vec);
    let first = images.next().unwrap_or_default();
    Ok((texture.name, first, timeline, images.collect()))
}
