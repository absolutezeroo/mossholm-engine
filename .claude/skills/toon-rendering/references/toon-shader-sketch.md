# Toon fragment shader sketch

> Superseded since step P7 by the real module, `crates/game_client/src/toon/lighting.wesl` (`toon_shade`, section 3 of `SKILL.md`). Kept as the original design note.

Pseudo-code to integrate into the skeleton of Bevy's **0.20** official `shaders/extended_material` example: WESL imports, input structure, light access. Only the "color computation" part is given here. Take the Bevy function names from the example.

```wgsl
// Extension uniforms (binding 100, material group: see the 0.20 example)
struct ToonExt {
    bands: u32,
    shadow_tint: vec4<f32>,
    rim_strength: f32,
};

fn toon_shade(base: vec3<f32>, n: vec3<f32>, l: vec3<f32>, v: vec3<f32>,
              light_color: vec3<f32>, ao: f32, ext: ToonExt) -> vec3<f32> {
    let ndl = max(dot(n, l), 0.0);

    // Bands with a softened edge (avoids stair-step aliasing).
    let b = f32(ext.bands);
    let x = ndl * b;
    let band = (floor(x) + smoothstep(0.45, 0.55, fract(x))) / b;

    // Tinted shadow: blend toward a cool tint rather than toward black.
    let lit = base * light_color;
    let shadow = base * ext.shadow_tint.rgb;
    var c = mix(shadow, lit, band);

    // Rim light on the lit side only.
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * ext.rim_strength * step(0.01, ndl);
    c += rim * light_color;

    // Voxel AO remapped to a soft curve (0..3 -> 0.55..1.0).
    let ao_factor = mix(0.55, 1.0, ao / 3.0);
    return c * ao_factor;
}
```

To tune in game: `bands` (2 = very graphic, 3 = softer), `smoothstep` width, rim exponent (2 to 5), AO floor (0.5 to 0.7).

For cast shadows: start by reusing the shadow factor computed by the example's PBR pipeline, and quantize it with the same band function. That way cast shadows and self-shading stay consistent.
