// Bar graph of one diagnostic's history (`graph.rs`): oldest sample on the left, newest on
// the right edge, fixed vertical scale, up to two horizontal budget lines.
//
// Adapted from Bevy 0.20.1 `bevy_dev_tools/src/frame_time_graph/frame_time_graph.wesl`
// (Copyright (c) Bevy contributors, MIT OR Apache-2.0): a linear scale, a fixed number of
// slots and budget lines replace the log scale of frame times.

import bevy_ui_render::ui_vertex_output::UiVertexOutput;

@group(1) @binding(0) var<storage> values: array<f32>;

struct Config {
    // Value at the top of the graph.
    top: f32,
    // Budget lines; a value <= 0 draws no line.
    budget_low: f32,
    budget_high: f32,
    // Number of slots (the diagnostic's history length): bars keep their width while the
    // history fills up.
    capacity: u32,
    // Bar colour at 0 and at the colour reference (highest budget, else `top`).
    bar_low: vec4<f32>,
    bar_high: vec4<f32>,
    line: vec4<f32>,
    background: vec4<f32>,
}
@group(1) @binding(1) var<uniform> config: Config;

// Whether the pixel row at `height` (0 bottom, 1 top) is on the line at `value`.
fn on_line(height: f32, value: f32, pixel: f32) -> bool {
    return value > 0.0 && abs(height - value / config.top) <= pixel;
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let height = 1.0 - in.uv.y;
    // Half a line thickness (1 px) in UV units.
    let pixel = 0.5 / max(in.size.y, 1.0);
    if on_line(height, config.budget_low, pixel) || on_line(height, config.budget_high, pixel) {
        return config.line;
    }

    let len = arrayLength(&values);
    let capacity = max(config.capacity, 1u);
    // Slots counted from the right edge: slot 0 holds the newest sample.
    let from_right = u32(clamp((1.0 - in.uv.x) * f32(capacity), 0.0, f32(capacity - 1u)));
    if from_right < len {
        let value = values[len - 1u - from_right];
        if height <= value / config.top {
            var reference = config.top;
            if config.budget_high > 0.0 {
                reference = config.budget_high;
            } else if config.budget_low > 0.0 {
                reference = config.budget_low;
            }
            return mix(config.bar_low, config.bar_high, clamp(value / reference, 0.0, 1.0));
        }
    }
    return config.background;
}
