// The sky (ADR 0080): one triangle over the whole view, at the far end of the depth range, so it
// shows where nothing opaque is drawn (`game_client::shading::sky::triangle`). Its colour is
// `sky_colour`, the function the fog calls too; then the stars and the discs, which the fog never has.

import bevy_render::view::View;
import game_client::shading::frame_light::{FrameLight, dithered, pixel_direction, sky_colour};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> frame_light: FrameLight;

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

struct SkyObjects {
    // x: how many discs. y: how much is seen of all that follows.
    counts: vec4<f32>,
    // rgb: linear. a: how much is seen of the stars.
    star_color: vec4<f32>,
    // x: the cells a side of a face. y: half a star, in cells. z and w: the seed's two halves.
    star_grid: vec4<f32>,
    // The three directions the stars turn with. The first's w: the share of the cells with a star.
    star_right: vec4<f32>,
    star_up: vec4<f32>,
    star_center: vec4<f32>,
    discs: array<Disc, 8>,
}

@group(0) @binding(2) var<storage, read> objects: SkyObjects;
@group(0) @binding(3) var sky_images: texture_2d_array<f32>;

const QUARTER_TURN: f32 = 1.5707964;

// A number from another, all its bits changed (PCG, by M. E. O'Neill).
fn scrambled(value: u32) -> u32 {
    let state = value * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// `value` from 0 to under 1.
fn share_of(value: u32) -> f32 {
    return f32(value >> 8u) / 16777216.0;
}

// How much of the pixel in `direction` a star covers, `spread` radians being the pixel's size. The
// sky is a cube of six faces cut into cells of the same angle, each with a star or none, away from
// its sides, so that no pixel has to look at the cell beside.
fn starlight(direction: vec3<f32>, spread: f32) -> f32 {
    let turned = vec3<f32>(
        dot(direction, objects.star_right.xyz),
        dot(direction, objects.star_up.xyz),
        dot(direction, objects.star_center.xyz),
    );
    let size = abs(turned);
    var face = 0u;
    var facing = turned.x;
    var beside = turned.yz;
    if size.y > size.x && size.y >= size.z {
        face = 1u;
        facing = turned.y;
        beside = turned.xz;
    } else if size.z > size.x {
        face = 2u;
        facing = turned.z;
        beside = turned.xy;
    }
    if facing < 0.0 {
        face += 3u;
    }
    let cells = objects.star_grid.x;
    let place = (atan(beside / abs(facing)) / QUARTER_TURN + vec2<f32>(0.5)) * cells;
    let cell = clamp(floor(place), vec2<f32>(0.0), vec2<f32>(cells - 1.0));
    let seed = u32(objects.star_grid.z) + (u32(objects.star_grid.w) << 16u);
    let first = scrambled(scrambled(seed) + face + 6u * (u32(cell.x) + 64u * u32(cell.y)));
    if share_of(first) >= objects.star_right.w {
        return 0.0;
    }
    let across = scrambled(first);
    let along = scrambled(across);
    let half_star = objects.star_grid.y;
    let margin = min(half_star + 0.1, 0.5);
    let star = mix(
        vec2<f32>(margin),
        vec2<f32>(1.0 - margin),
        vec2<f32>(share_of(across), share_of(along)),
    );
    // The part of the pixel that is inside, on each side.
    let pixel = max(spread / QUARTER_TURN * cells, 0.000001);
    let away = abs(place - cell - star);
    let covered = min(away + pixel * 0.5, vec2<f32>(half_star))
        - max(away - pixel * 0.5, vec2<f32>(-half_star));
    let shown = clamp(covered / pixel, vec2<f32>(0.0), vec2<f32>(1.0));
    return shown.x * shown.y * mix(0.4, 1.0, share_of(scrambled(along)));
}

// `color` with the stars, then the discs, over it. What hangs in the sky fades out near the
// horizon.
fn with_objects(color: vec3<f32>, direction: vec3<f32>, spread: f32) -> vec3<f32> {
    let seen = objects.counts.y * smoothstep(0.0, 0.1, direction.y);
    if seen <= 0.0 {
        return color;
    }
    var drawn = color;
    if objects.star_color.a > 0.0 {
        let star = starlight(direction, spread) * objects.star_color.a * seen;
        drawn = mix(drawn, objects.star_color.rgb, star);
    }
    for (var index = 0u; index < u32(objects.counts.x); index++) {
        let disc = objects.discs[index];
        let facing = dot(direction, disc.center.xyz);
        if facing <= 0.0 {
            continue;
        }
        // From its middle, 1 at its sides.
        let place = vec2<f32>(dot(direction, disc.right.xyz), dot(direction, disc.up.xyz))
            / facing * disc.center.w;
        if any(abs(place) >= vec2<f32>(1.0)) {
            continue;
        }
        let pixels = disc.image.x;
        let texel = floor((vec2<f32>(place.x, -place.y) * 0.5 + 0.5) * pixels);
        let last = vec2<f32>(pixels - 1.0);
        let image = textureLoad(
            sky_images,
            vec2<i32>(clamp(texel, vec2<f32>(0.0), last)),
            i32(disc.image.y),
            0,
        );
        drawn = mix(drawn, image.rgb, image.a * seen);
    }
    return drawn;
}

// Three corners, (-1, -1), (3, -1) and (-1, 3), hold the whole view; depth is reversed, 0 is the
// farthest.
@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u)) * 4.0 - vec2<f32>(1.0);
    return vec4<f32>(corner, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let direction = pixel_direction(
        position.xy,
        view.main_pass_viewport,
        view.view_from_clip,
        view.world_from_view,
    );
    // Outside of any branch, where it would not be defined.
    let spread = max(length(dpdx(direction)), length(dpdy(direction)));
    let color = with_objects(sky_colour(direction, frame_light), direction, spread);
    return vec4<f32>(dithered(color, position.xy, 1.0), 1.0);
}
