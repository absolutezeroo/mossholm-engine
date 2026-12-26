// What hangs in the sky (ADR 0080), one storage buffer of a constant size, written in place by
// `game_client::shading::sky::objects`: read by the sky's triangle, by the clouds and by what falls. A library:
// imported as `game_client::shading::sky::objects`, no entry point.

// `game_client::shading::sky::objects::SkyObjects::data` (same order: checked by a test).
struct Disc {
    // xyz: where its middle is, a unit vector. w: one over the tangent of half its size.
    center: vec4<f32>,
    // xyz: the right of its picture, and its top.
    right: vec4<f32>,
    up: vec4<f32>,
    // x: the pixels a side of its image. y: the image's layer.
    image: vec4<f32>,
}

struct Falling {
    // x: the image's layer. y: the pixels a side of it. z: how far down it went, in images. w: how
    // much of it is seen.
    image: vec4<f32>,
    // x: how far it sways to each side, in images.
    motion: vec4<f32>,
}

struct SkyObjects {
    // x: how many discs. y: how much is seen of the discs and the stars.
    counts: vec4<f32>,
    // rgb: linear. a: how much is seen of the stars.
    star_color: vec4<f32>,
    // x: the cells a side of a face. y: half a star, in cells. z and w: the seed's two halves.
    star_grid: vec4<f32>,
    // The three directions the stars turn with. The first's w: the share of the cells with a star.
    star_right: vec4<f32>,
    star_up: vec4<f32>,
    star_center: vec4<f32>,
    // rgb: linear, from above. a: how much the clouds stand out from the sky behind them.
    cloud_color: vec4<f32>,
    // x and y: where they begin to fade and where none is left, in blocks. z: how bright they are
    // from below, of the colour.
    cloud_fade: vec4<f32>,
    // x and y: the way to a strike, a unit vector on X and Z. z: how far it is, in blocks.
    bolt_place: vec4<f32>,
    // x and y: its foot and its top, from the eye, in blocks. z and w: its seed's two halves.
    bolt_shape: vec4<f32>,
    // rgb: linear. a: how much of it is seen.
    bolt_color: vec4<f32>,
    discs: array<Disc, 8>,
    // x: how far around what falls is drawn, in blocks. y: a clock in seconds, 0 to under 1024.
    falling_shape: vec4<f32>,
    falling: array<Falling, 8>,
}
