//! What hangs in the sky (ADR 0080): discs, each a picture, stars, how the clouds are coloured
//! (drawn by [`clouds`](super::clouds)) and what falls (drawn by [`falling`](super::falling)). [`SkyObjects`] says where
//! they are this frame; the sky's triangle draws them, between the sky's colour and the land, so
//! they cost no draw of their own and a fluid is drawn over them. The fog never has them.
//!
//! Stars are worked out in the shader, one at most in each cell of a grid around the sky, each
//! pixel taking the share of it a star covers: a star smaller than a pixel, or between two, does not
//! twinkle as the view turns.
//!
//! One buffer of a size that never changes, written in place, and one array of images, square, the
//! same handle whatever it holds.

use bevy::asset::{AssetEventSystems, RenderAssetUsages, embedded_asset};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::storage::ShaderBuffer;

use super::DrawnSky;
use super::limit::LimitedSky;
use crate::shading::finite_clamp;
use crate::shading::fog::fit_fog;
use crate::shading::frame_light::write_in_place;

/// `objects.wesl`: a library, imported as `game_client::shading::sky::objects`.
const SHADER: &str = "embedded://game_client/shading/sky/objects.wesl";

/// The discs the buffer holds; those past are not drawn. `discs` in `objects.wesl`.
pub const DISCS: usize = 8;
/// The kinds of things that fall the buffer holds: those past are not drawn. `falling` in
/// `objects.wesl`.
pub const FALLING: usize = 8;
/// What the sky has once, before the discs, in `vec4<f32>`.
const ONCE: usize = 11;
/// The buffer's length: that, the discs, then what falls.
const VECTORS: usize = ONCE + 4 * DISCS + 1 + 2 * FALLING;

/// Where something that goes round the sky is, and how it is turned: three unit vectors of the world,
/// at right angles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub center: Vec3,
    /// Towards the right of the picture: where it is going.
    pub right: Vec3,
    /// Towards its top.
    pub up: Vec3,
}

impl Place {
    /// At `hour`, on a path that rises in the east (+X), is highest at `noon` and leans by
    /// `tilt_degrees` to the south (+Z).
    #[must_use]
    pub fn at(hour: f32, noon: f32, tilt_degrees: f32) -> Self {
        let (across, height) = ((hour - noon) / 24.0 * std::f32::consts::TAU).sin_cos();
        let (south, upright) = tilt_degrees.to_radians().sin_cos();
        Self {
            center: Vec3::new(-across, height * upright, height * south),
            right: Vec3::new(-height, -across * upright, -across * south),
            up: Vec3::new(0.0, south, -upright),
        }
    }
}

/// A disc in the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HungDisc {
    pub place: Place,
    pub size_degrees: f32,
    /// Its image, in [`SkyImages`].
    pub layer: u32,
    /// The pixels a side of that image.
    pub pixels: u32,
}

/// The stars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HungStars {
    pub place: Place,
    pub color: Color,
    /// How much of them is seen, 0 to 1.
    pub shown: f32,
    pub size_degrees: f32,
    pub seed: u32,
    /// The cells a side of each of the six faces of the sky.
    pub cells: u16,
    /// The share of the cells that hold one.
    pub share: f32,
}

/// How clouds are coloured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudShade {
    /// From above, linear.
    pub color: Vec3,
    /// How much they stand out from the sky behind them, 0 to 1.
    pub opacity: f32,
    /// How bright they are from below, 0 to 1 of the colour.
    pub underside: f32,
    /// How far they begin to fade in the sky, and where none is left, in blocks.
    pub fade: (f32, f32),
}

/// One thing that falls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fallen {
    /// Its image, in the array of [`FallingMaterial`](super::falling::FallingMaterial).
    pub layer: u32,
    /// The pixels a side of that image.
    pub pixels: u32,
    /// How far down the image went, 0 to 1 of its height.
    pub down: f32,
    /// How much of it is seen, 0 to 1.
    pub amount: f32,
    /// How far it sways, in images.
    pub sway: f32,
}

/// Everything that falls around the camera.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AllFalling {
    /// How far around it is drawn, in blocks.
    pub reach: f32,
    /// A clock in seconds, from 0 to under 1,024.
    pub seconds: f32,
    /// Numbered in this order by the strips.
    pub kinds: Vec<Fallen>,
}

/// A strike, drawn behind the land and the clouds. Heights are from the eye, in blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HungBolt {
    /// Its shape, and which one it is.
    pub seed: u32,
    /// Where it is: a unit vector on X and Z.
    pub toward: Vec2,
    pub distance: f32,
    pub foot: f32,
    pub top: f32,
    pub color: Color,
    /// How much of it is seen, 0 to 1.
    pub seen: f32,
}

/// What hangs in the sky of this frame.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct SkyObjects {
    pub discs: Vec<HungDisc>,
    pub stars: Option<HungStars>,
    pub clouds: Option<CloudShade>,
    pub falling: AllFalling,
    /// Written by [`limit`](super::limit) alone.
    pub bolt: Option<HungBolt>,
}

impl SkyObjects {
    /// The buffer's contents, `clear` of the discs and the stars being seen: `SkyObjects` in
    /// `objects.wesl`.
    fn data(&self, clear: f32) -> [[f32; 4]; VECTORS] {
        let mut data = [[0.0; 4]; VECTORS];
        let (first, rest) = data.split_at_mut(ONCE);
        let (hung, fallen) = rest.split_at_mut(4 * DISCS);
        let [
            counts,
            stars @ ..,
            cloud_color,
            cloud_fade,
            bolt_place,
            bolt_shape,
            bolt_color,
        ] = first
        else {
            return data;
        };
        let discs = self.discs.iter().take(DISCS);
        *counts = [discs.len() as f32, finite_clamp(clear, 0.0, 1.0), 0.0, 0.0];
        if let Some(hung) = &self.stars {
            for (slot, vector) in stars.iter_mut().zip(hung.data()) {
                *slot = vector;
            }
        }
        if let Some(clouds) = &self.clouds {
            let share = |value: f32| finite_clamp(value, 0.0, 1.0);
            let [red, green, blue] = clouds.color.to_array().map(share);
            *cloud_color = [red, green, blue, share(clouds.opacity)];
            let end = finite_clamp(clouds.fade.1, 1.0, 1e5);
            let start = finite_clamp(clouds.fade.0, 0.0, end - 0.5);
            *cloud_fade = [start, end, share(clouds.underside), 0.0];
        }
        if let Some(bolt) = &self.bolt {
            let blocks = |value: f32| finite_clamp(value, -1e4, 1e4);
            let color = bolt.color.to_linear();
            let [x, z] = bolt.toward.to_array();
            *bolt_place = [x, z, blocks(bolt.distance).max(1.0), 0.0];
            let (low, high) = ((bolt.seed & 0xffff) as f32, (bolt.seed >> 16) as f32);
            *bolt_shape = [blocks(bolt.foot), blocks(bolt.top), low, high];
            let seen = finite_clamp(bolt.seen, 0.0, 1.0);
            *bolt_color = [color.red, color.green, color.blue, seen];
        }
        let discs = discs.flat_map(|disc| {
            let half = (finite_clamp(disc.size_degrees, 0.1, 90.0) / 2.0).to_radians();
            [
                disc.place.center.extend(half.tan().recip()).to_array(),
                disc.place.right.extend(0.0).to_array(),
                disc.place.up.extend(0.0).to_array(),
                [disc.pixels as f32, disc.layer as f32, 0.0, 0.0],
            ]
        });
        for (slot, vector) in hung.iter_mut().zip(discs) {
            *slot = vector;
        }
        for (slot, vector) in fallen.iter_mut().zip(self.falling.data()) {
            *slot = vector;
        }
        data
    }
}

impl AllFalling {
    fn data(&self) -> impl Iterator<Item = [f32; 4]> {
        let shape = [
            finite_clamp(self.reach, 0.0, 64.0),
            finite_clamp(self.seconds, 0.0, 1024.0),
            0.0,
            0.0,
        ];
        let kinds = self.kinds.iter().take(FALLING).flat_map(|kind| {
            let share = |value: f32| finite_clamp(value, 0.0, 1.0);
            [
                [
                    kind.layer as f32,
                    kind.pixels.max(1) as f32,
                    share(kind.down),
                    share(kind.amount),
                ],
                [share(kind.sway), 0.0, 0.0, 0.0],
            ]
        });
        std::iter::once(shape).chain(kinds)
    }
}

impl HungStars {
    fn data(&self) -> [[f32; 4]; 5] {
        let color = self.color.to_linear();
        let shown = finite_clamp(self.shown, 0.0, 1.0);
        let cells = f32::from(self.cells.max(1));
        // Half a star, in cells.
        let half = finite_clamp(self.size_degrees, 0.0, 2.0) * cells / 180.0;
        // The seed's halves are whole in a float each, where all its bits would not be.
        let (low, high) = ((self.seed & 0xffff) as f32, (self.seed >> 16) as f32);
        let share = finite_clamp(self.share, 0.0, 1.0);
        [
            [color.red, color.green, color.blue, shown],
            [cells, half, low, high],
            self.place.right.extend(share).to_array(),
            self.place.up.extend(0.0).to_array(),
            self.place.center.extend(0.0).to_array(),
        ]
    }
}

/// The handle of the buffer, the same for ever.
#[derive(Resource, Clone, Debug)]
pub struct SkyObjectsBuffer(pub Handle<ShaderBuffer>);

/// The handle of the discs' images, the same for ever.
#[derive(Resource, Clone, Debug)]
pub struct SkyImages(pub Handle<Image>);

/// A square image: its pixels a side, RGBA8 in sRGB from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Square {
    pub side: u32,
    pub rgba: Vec<u8>,
}

/// `squares` as one array, each in the first corner of its layer.
#[must_use]
pub fn array_of(squares: &[Square]) -> Image {
    let side = squares.iter().map(|square| square.side).max();
    let side = side.unwrap_or(0).max(1);
    let row = side as usize * 4;
    let layer = row * side as usize;
    let mut data = vec![0; layer * squares.len().max(1)];
    for (square, into) in squares.iter().zip(data.chunks_exact_mut(layer)) {
        let from = square.rgba.chunks_exact((square.side as usize * 4).max(1));
        for (from, into) in from.zip(into.chunks_exact_mut(row)) {
            into[..from.len()].copy_from_slice(from);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: squares.len().max(1) as u32,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    // Explicit: with a single layer the default view would be a plain 2D texture.
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image
}

/// Keeps `objects.wesl` loaded: it is only ever imported.
#[derive(Resource, Debug)]
struct ObjectsShader(
    #[expect(dead_code, reason = "held only to keep the shader library loaded")] Handle<Shader>,
);

/// Makes the buffer and the images' array when the app renders. After `frame_light::plugin`.
pub fn plugin(app: &mut App) {
    embedded_asset!(app, "objects.wesl");
    let shader = app.world().resource::<AssetServer>().load(SHADER);
    app.insert_resource(ObjectsShader(shader))
        .init_resource::<SkyObjects>();
    let world = app.world_mut();
    let first = SkyObjects::default().data(0.0).to_vec();
    let buffer = world
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| buffers.add(ShaderBuffer::from(first)));
    let images = world
        .get_resource_mut::<Assets<Image>>()
        .map(|mut images| images.add(array_of(&[])));
    if let (Some(buffer), Some(images)) = (buffer, images) {
        app.insert_resource(SkyObjectsBuffer(buffer))
            .insert_resource(SkyImages(images));
    }
    app.add_systems(
        PostUpdate,
        write_objects.after(fit_fog).before(AssetEventSystems),
    );
}

fn write_objects(
    buffer: Option<Res<'_, SkyObjectsBuffer>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    objects: Res<'_, SkyObjects>,
    sky: Res<'_, DrawnSky>,
    limited: Option<Res<'_, LimitedSky>>,
) {
    let objects = (limited.as_deref()).map_or(&*objects, |limited| &limited.objects);
    if let (Some(buffer), Some(mut buffers)) = (buffer, buffers) {
        write_in_place(&mut buffers, &buffer.0, &objects.data(sky.0.clear));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("objects.wesl");

    /// East is +X and south +Z, as everywhere in the game.
    #[test]
    fn a_disc_rises_in_the_east_and_leans_to_the_south() {
        let near = |a: Vec3, b: Vec3| a.abs_diff_eq(b, 1e-5);
        assert!(near(Place::at(6.0, 12.0, 0.0).center, Vec3::X));
        assert!(near(Place::at(12.0, 12.0, 0.0).center, Vec3::Y));
        assert!(near(Place::at(18.0, 12.0, 0.0).center, Vec3::NEG_X));
        assert!(near(Place::at(0.0, 0.0, 0.0).center, Vec3::Y));
        let leaning = Place::at(12.0, 12.0, 30.0).center;
        assert!((leaning.y.asin().to_degrees() - 60.0).abs() < 1e-3 && leaning.z > 0.0);
        for hour in 0..24_u8 {
            let Place { center, right, up } = Place::at(hour.into(), 13.0, -40.0);
            for vector in [center, right, up] {
                assert!((vector.length() - 1.0).abs() < 1e-5);
            }
            // The picture is seen the right way round from inside the sky.
            assert!(near(center.cross(up), right), "{hour}");
        }
    }

    #[test]
    fn the_shader_structs_are_the_buffers_layout() {
        assert_eq!(
            crate::shading::shader_struct_fields(SOURCE, "SkyObjects"),
            [
                "counts: vec4<f32>,",
                "star_color: vec4<f32>,",
                "star_grid: vec4<f32>,",
                "star_right: vec4<f32>,",
                "star_up: vec4<f32>,",
                "star_center: vec4<f32>,",
                "cloud_color: vec4<f32>,",
                "cloud_fade: vec4<f32>,",
                "bolt_place: vec4<f32>,",
                "bolt_shape: vec4<f32>,",
                "bolt_color: vec4<f32>,",
                "discs: array<Disc, 8>,",
                "falling_shape: vec4<f32>,",
                "falling: array<Falling, 8>,",
            ]
        );
        assert_eq!(
            crate::shading::shader_struct_fields(SOURCE, "Falling"),
            ["image: vec4<f32>,", "motion: vec4<f32>,"]
        );
        assert_eq!(
            crate::shading::shader_struct_fields(SOURCE, "Disc"),
            [
                "center: vec4<f32>,",
                "right: vec4<f32>,",
                "up: vec4<f32>,",
                "image: vec4<f32>,",
            ]
        );
        let place = Place::at(6.0, 12.0, 0.0);
        let disc = HungDisc {
            place,
            size_degrees: 90.0,
            layer: 3,
            pixels: 32,
        };
        // One more than there is room for.
        let objects = SkyObjects {
            discs: vec![disc; DISCS + 1],
            stars: Some(HungStars {
                place,
                color: Color::WHITE,
                shown: 0.5,
                size_degrees: 0.45,
                seed: 0x0002_0001,
                cells: 20,
                share: 0.25,
            }),
            clouds: Some(CloudShade {
                color: Vec3::new(0.5, 0.25, 0.125),
                opacity: 0.75,
                underside: 0.7,
                fade: (500.0, 1000.0),
            }),
            falling: AllFalling {
                reach: 5.0,
                seconds: 1000.5,
                kinds: vec![
                    Fallen {
                        layer: 2,
                        pixels: 64,
                        down: 0.25,
                        amount: 0.7,
                        sway: 0.1,
                    };
                    FALLING + 1
                ],
            },
            bolt: Some(HungBolt {
                seed: 0x0004_0003,
                toward: Vec2::X,
                distance: 200.0,
                foot: -64.0,
                top: 100.0,
                color: Color::WHITE,
                seen: 0.5,
            }),
        };
        let data = objects.data(0.75);
        assert_eq!(data[0], [8.0, 0.75, 0.0, 0.0]);
        assert_eq!(data[1], [1.0, 1.0, 1.0, 0.5]);
        assert_eq!((data[2][0], data[2][2], data[2][3]), (20.0, 1.0, 2.0));
        assert!((data[2][1] - 0.05).abs() < 1e-6, "half a star, in cells");
        assert_eq!(data[3][3], 0.25);
        assert_eq!(data[6], [0.5, 0.25, 0.125, 0.75]);
        assert_eq!(data[7], [500.0, 1000.0, 0.7, 0.0]);
        assert_eq!(data[8], [1.0, 0.0, 200.0, 0.0]);
        assert_eq!(data[9], [-64.0, 100.0, 3.0, 4.0]);
        assert_eq!(data[10], [1.0, 1.0, 1.0, 0.5]);
        let last = &data[ONCE + 4 * DISCS - 4..];
        assert!(
            (last[0][3] - 1.0).abs() < 1e-5,
            "one over the tangent of 45"
        );
        assert_eq!(last[3], [32.0, 3.0, 0.0, 0.0]);
        assert_eq!(last[4], [5.0, 1000.5, 0.0, 0.0]);
        assert_eq!(data[VECTORS - 2], [2.0, 64.0, 0.25, 0.7]);
        assert_eq!(data[VECTORS - 1], [0.1, 0.0, 0.0, 0.0]);
        assert_eq!(SkyObjects::default().data(f32::NAN), [[0.0; 4]; VECTORS]);
    }

    #[test]
    fn images_of_any_size_share_an_array() {
        let square = |side: u32, value: u8| Square {
            side,
            rgba: vec![value; (side * side * 4) as usize],
        };
        let image = array_of(&[square(1, 7), square(2, 9)]);
        let size = image.texture_descriptor.size;
        assert_eq!(
            (size.width, size.height, size.depth_or_array_layers),
            (2, 2, 2)
        );
        let data = image.data.unwrap();
        assert_eq!(data[..16], [7, 7, 7, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(data[16..], [9; 16]);
        // Never empty: a texture of no pixel cannot be made.
        assert_eq!(array_of(&[]).data.unwrap().len(), 4);
    }
}
