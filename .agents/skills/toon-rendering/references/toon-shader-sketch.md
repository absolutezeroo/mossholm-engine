# Esquisse du fragment shader toon

Pseudo-code à intégrer dans le squelette de l'exemple officiel `shaders/extended_material` de Bevy **0.20** : imports WESL, structure d'entrée, accès aux lumières. Seule la partie « calcul de la couleur » est donnée ici. Les noms de fonctions Bevy sont à reprendre de l'exemple.

```wgsl
// Uniformes de l'extension (binding 100, groupe du matériau : voir l'exemple 0.20)
struct ToonExt {
    bands: u32,
    shadow_tint: vec4<f32>,
    rim_strength: f32,
};

fn toon_shade(base: vec3<f32>, n: vec3<f32>, l: vec3<f32>, v: vec3<f32>,
              light_color: vec3<f32>, ao: f32, ext: ToonExt) -> vec3<f32> {
    let ndl = max(dot(n, l), 0.0);

    // Bandes avec bord adouci (évite l'aliasing en escalier).
    let b = f32(ext.bands);
    let x = ndl * b;
    let band = (floor(x) + smoothstep(0.45, 0.55, fract(x))) / b;

    // Ombre teintée : on mélange vers une teinte froide plutôt que vers le noir.
    let lit = base * light_color;
    let shadow = base * ext.shadow_tint.rgb;
    var c = mix(shadow, lit, band);

    // Rim light côté éclairé seulement.
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * ext.rim_strength * step(0.01, ndl);
    c += rim * light_color;

    // AO voxel remappé vers une courbe douce (0..3 -> 0.55..1.0).
    let ao_factor = mix(0.55, 1.0, ao / 3.0);
    return c * ao_factor;
}
```

À ajuster en jeu : `bands` (2 = très graphique, 3 = plus doux), largeur du `smoothstep`, exposant du rim (2 à 5), plancher d'AO (0,5 à 0,7).

Pour les ombres portées : commence par reprendre le facteur d'ombre que calcule le pipeline PBR de l'exemple, et quantifie-le avec la même fonction de bande. Ainsi les ombres portées et l'ombrage propre restent cohérents.
