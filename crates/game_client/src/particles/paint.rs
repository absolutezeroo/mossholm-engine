//! The colour of what a block gives off, and the piece of its texture a particle shows.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_voxel::appearance::{BlockAppearances, FaceFlags};
use game_voxel::{BlockId, Face};

use super::dice::Dice;
use crate::shading::particles::Piece;
use crate::terrain::textures::{BlockPixels, TEXTURE_SIZE};

/// How many places of a texture are tried before one with nothing in it is taken.
const TRIES: usize = 8;

const FACES: [Face; 6] = [
    Face::PosY,
    Face::NegY,
    Face::PosX,
    Face::NegX,
    Face::PosZ,
    Face::NegZ,
];

/// What the blocks are painted with; without them everything is white.
#[derive(Clone, Copy)]
pub(crate) struct Paint<'a> {
    pub looks: Option<&'a BlockAppearances>,
    pub pixels: Option<&'a BlockPixels>,
}

pub(crate) fn linear([red, green, blue]: [u8; 3]) -> Vec3 {
    let color = Color::srgb_u8(red, green, blue).to_linear();
    Vec3::new(color.red, color.green, color.blue)
}

fn texel(image: &[u8], x: u32, y: u32) -> Option<[u8; 4]> {
    let at = ((y * TEXTURE_SIZE + x) * 4) as usize;
    image.get(at..at + 4)?.try_into().ok()
}

impl Paint<'_> {
    /// The tint of `block`.
    pub fn tint(self, block: BlockId) -> Vec3 {
        self.looks
            .map_or(Vec3::ONE, |looks| linear(looks.get(block).tint))
    }

    /// A piece of `pixels` a side of what `block` shows on `face` (any of them when none is given),
    /// and what its colour is multiplied by.
    pub fn piece(
        self,
        block: BlockId,
        face: Option<Face>,
        pixels: u8,
        dice: &mut Dice,
    ) -> (Piece, Vec3) {
        let Some(looks) = self.looks else {
            return (Piece::default(), Vec3::ONE);
        };
        let look = looks.get(block);
        let tint = linear(look.tint);
        let side = u32::from(pixels).clamp(1, TEXTURE_SIZE);
        let mut found = (Piece::default(), Vec3::ONE);
        for _ in 0..TRIES {
            let face = face.unwrap_or_else(|| FACES[dice.below(FACES.len())]);
            let texture = look.face(face);
            let overlay = texture.flags.contains(FaceFlags::OVERLAY);
            let place = |dice: &mut Dice| dice.below((TEXTURE_SIZE - side + 1) as usize) as u32;
            let (x, y) = (place(dice), place(dice));
            let middle = self
                .pixels
                .and_then(|pixels| pixels.layer(texture.layer))
                .and_then(|image| texel(image, x + side / 2, y + side / 2));
            let seen = middle.is_none_or(|texel| texel[3] >= 128);
            let whole = overlay || looks.is_translucent(block) || looks.is_fluid(block);
            // Where an overlay is not, what is under it shows, which has no tint.
            let tinted = texture.flags.contains(FaceFlags::TINTED) && (seen || !overlay);
            found = (
                Piece {
                    layer: (self.pixels).map_or(0, |pixels| pixels.image(texture.layer)),
                    x: x as u8,
                    y: y as u8,
                    side: side as u8,
                    whole,
                },
                if tinted { tint } else { Vec3::ONE },
            );
            if seen || whole {
                break;
            }
        }
        found
    }

    /// The colour of `block` on the whole: the mean of its top's texture, tinted.
    fn mean(self, block: BlockId) -> Vec3 {
        let Some(looks) = self.looks else {
            return Vec3::ONE;
        };
        let look = looks.get(block);
        let texture = look.face(Face::PosY);
        let image = self.pixels.and_then(|pixels| pixels.layer(texture.layer));
        let opacity = looks.is_translucent(block) || looks.is_fluid(block);
        let (mut sum, mut count) = (Vec3::ZERO, 0.0);
        for &[red, green, blue, alpha] in image.unwrap_or_default().as_chunks::<4>().0 {
            if alpha >= 128 || opacity {
                sum += linear([red, green, blue]);
                count += 1.0;
            }
        }
        let tinted = texture.flags.contains(FaceFlags::TINTED);
        let tint = if tinted { linear(look.tint) } else { Vec3::ONE };
        if count > 0.0 {
            sum / count * tint
        } else {
            tint
        }
    }
}

/// The colours of the blocks met so far.
#[derive(Default, Debug)]
pub(crate) struct Means(HashMap<BlockId, Vec3>);

impl Means {
    pub fn of(&mut self, block: BlockId, paint: Paint<'_>) -> Vec3 {
        *self.0.entry(block).or_insert_with(|| paint.mean(block))
    }

    /// The looks changed.
    pub fn forget(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::appearance::{BlockAppearance, FaceTexture};

    use super::*;

    /// A look of one image on every face, `flags` on them.
    fn looks(flags: FaceFlags) -> BlockAppearances {
        let look = BlockAppearance {
            faces: [FaceTexture { layer: 0, flags }; 6],
            tint: [0, 255, 0],
            random_rotation: [false; 6],
        };
        BlockAppearances::new(vec![look])
    }

    /// An image whose right half has a pixel's alpha of `right`.
    fn image(right: u8) -> BlockPixels {
        let texels = (0..TEXTURE_SIZE * TEXTURE_SIZE).flat_map(|at| {
            let alpha = if at % TEXTURE_SIZE < 16 { 255 } else { right };
            [255, 255, 255, alpha]
        });
        BlockPixels::of(vec![texels.collect()])
    }

    #[test]
    fn a_piece_is_taken_where_the_texture_shows() {
        let (looks, pixels) = (looks(FaceFlags::TINTED), image(0));
        let paint = Paint {
            looks: Some(&looks),
            pixels: Some(&pixels),
        };
        let mut dice = Dice::new(3);
        for _ in 0..200 {
            let (piece, tint) = paint.piece(BlockId(0), None, 4, &mut dice);
            assert!(piece.x + 2 < 16 && piece.y <= 28, "{piece:?}");
            assert_eq!((piece.side, piece.whole), (4, false));
            assert_eq!(tint, Vec3::Y);
        }
    }

    /// An overlay's alpha says where the tint goes, not where there is a hole.
    #[test]
    fn an_overlay_is_tinted_where_it_is() {
        let looks = looks(FaceFlags::TINTED.union(FaceFlags::OVERLAY));
        let pixels = image(0);
        let paint = Paint {
            looks: Some(&looks),
            pixels: Some(&pixels),
        };
        let mut dice = Dice::new(3);
        let mut seen = [false; 2];
        for _ in 0..200 {
            let (piece, tint) = paint.piece(BlockId(0), Some(Face::PosX), 2, &mut dice);
            assert!(piece.whole);
            let over = piece.x + 1 < 16;
            seen[usize::from(over)] = true;
            assert_eq!(tint, if over { Vec3::Y } else { Vec3::ONE });
        }
        assert_eq!(seen, [true; 2]);
    }

    #[test]
    fn without_looks_everything_is_white() {
        let paint = Paint {
            looks: None,
            pixels: None,
        };
        let mut means = Means::default();
        assert_eq!(means.of(BlockId(9), paint), Vec3::ONE);
        assert_eq!(paint.tint(BlockId(9)), Vec3::ONE);
    }
}
