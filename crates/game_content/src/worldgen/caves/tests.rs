use super::*;
use crate::test_support::shipped_registry;
use crate::worldgen::{WorldgenSettings, load_worldgen, parse_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

/// A cave section of every kind, as the shipped file will write it.
const CAVES: &str = r#"
    caves: Some((
        band: (bottom: -200, clearance: 8),
        region: Some((
            noise: (salt: "test:cave_region", period: 512.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
            threshold: -0.3,
        )),
        terms: [
            tunnels(
                a: (salt: "test:tunnel_a", period: 96.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                b: (salt: "test:tunnel_b", period: 96.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                y_scale: 0.5,
                width: 0.07,
            ),
            noodles(
                a: (salt: "test:noodle_a", period: 48.0, octaves: 1, gain: 0.5, lacunarity: 2.0),
                b: (salt: "test:noodle_b", period: 48.0, octaves: 1, gain: 0.5, lacunarity: 2.0),
                gate: (salt: "test:noodle_gate", period: 256.0, octaves: 1, gain: 0.5, lacunarity: 2.0),
                gate_threshold: 0.2,
                y_scale: 1.0,
                width: 0.04,
            ),
            chambers(
                noise: (salt: "test:chambers", period: 160.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                y_scale: 0.5,
                threshold: 0.45,
                taper: 64,
            ),
            pillars(
                noise: (salt: "test:pillars", period: 32.0, octaves: 1, gain: 0.5, lacunarity: 2.0),
                y_scale: 0.25,
                threshold: 0.6,
            ),
        ],
    )),
"#;

/// The shipped file with `section` added before its closing parenthesis.
fn with_section(section: &str) -> String {
    // Its own trees and caves (the last sections) out, then this section in.
    crate::test_support::worldgen_with_features(SHIPPED_WORLDGEN, section)
}

fn caves() -> WorldgenSettings {
    load_worldgen(&with_section(CAVES), &shipped_registry()).unwrap()
}

fn paths(settings: &WorldgenSettings) -> Vec<String> {
    validate_worldgen(settings, &shipped_registry())
        .iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. }
            | ContentError::InvalidId { at, .. }
            | ContentError::DuplicateId { at, .. }
            | ContentError::UnknownName { at, .. }
            | ContentError::EmptyTable(at) => at.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

fn terms(settings: &mut WorldgenSettings) -> &mut Vec<CaveTerm> {
    &mut settings.caves.as_mut().unwrap().terms
}

#[test]
fn a_file_without_caves_has_none_and_a_cave_section_loads() {
    let bare = crate::test_support::worldgen_without_features(SHIPPED_WORLDGEN);
    let plain = load_worldgen(&bare, &shipped_registry()).unwrap();
    assert_eq!(plain.caves, None);
    let settings = caves();
    let caves = settings.caves.as_ref().unwrap();
    assert_eq!(
        caves.band,
        CaveBand {
            bottom: -200,
            clearance: 8
        }
    );
    assert_eq!(caves.terms.len(), 4);
    assert_eq!(
        caves.terms.iter().map(CaveTerm::kind).collect::<Vec<_>>(),
        ["tunnels", "noodles", "chambers", "pillars"]
    );
    assert!(matches!(
        caves.terms[2],
        CaveTerm::Chambers { taper: 64, .. }
    ));
}

#[test]
fn an_unknown_field_of_a_term_is_rejected_with_its_position() {
    let src = with_section(&CAVES.replace("taper: 64", "tapr: 64"));
    let err = parse_worldgen(&src).unwrap_err();
    assert!(err.message.contains("tapr"), "{err}");
    assert!(err.line > 0, "{err}");
}

#[test]
fn every_cave_rule_is_reported_at_once() {
    let mut s = caves();
    {
        let caves = s.caves.as_mut().unwrap();
        caves.band = CaveBand {
            bottom: -600,
            clearance: 65,
        };
        caves.region.as_mut().unwrap().threshold = 1.5;
    }
    let all = terms(&mut s);
    if let CaveTerm::Tunnels { width, y_scale, .. } = &mut all[0] {
        *width = 0.0;
        *y_scale = 5.0;
    }
    if let CaveTerm::Noodles {
        gate_threshold, a, ..
    } = &mut all[1]
    {
        *gate_threshold = f32::NAN;
        a.octaves = 0;
    }
    if let CaveTerm::Chambers {
        threshold, taper, ..
    } = &mut all[2]
    {
        *threshold = -2.0;
        *taper = 300;
    }
    if let CaveTerm::Pillars { threshold, .. } = &mut all[3] {
        *threshold = f32::INFINITY;
    }
    assert_eq!(
        paths(&s),
        [
            "caves.band.bottom",
            "caves.band.clearance",
            "caves.region.threshold",
            "caves.terms[0].tunnels.y_scale",
            "caves.terms[0].tunnels.width",
            "caves.terms[1].noodles.a.octaves",
            "caves.terms[1].noodles.gate_threshold",
            "caves.terms[2].chambers.threshold",
            "caves.terms[2].chambers.taper",
            "caves.terms[3].pillars.threshold",
        ]
    );
}

/// The finest octave must span at least 16 blocks, its height scaled: a finer one is lost
/// between the lattice's nodes.
#[test]
fn a_noise_finer_than_the_lattice_is_refused() {
    let at = |period: f32, octaves: u32, y_scale: f32| {
        let mut s = caves();
        if let CaveTerm::Chambers {
            noise,
            y_scale: scale,
            ..
        } = &mut terms(&mut s)[2]
        {
            noise.period = period;
            noise.octaves = octaves;
            *scale = y_scale;
        }
        paths(&s)
    };
    let refused = ["caves.terms[2].chambers.noise.period"];
    // 64 halved twice is 16: the edge.
    assert!(at(64.0, 3, 1.0).is_empty());
    assert_eq!(at(63.0, 3, 1.0), refused);
    // Vertically squeezed by 2: 32 across is 16 up.
    assert!(at(32.0, 1, 2.0).is_empty());
    assert_eq!(at(31.0, 1, 2.0), refused);
    // Stretched vertically, the across wavelength decides.
    assert!(at(16.0, 1, 0.25).is_empty());
}

#[test]
fn the_band_clears_the_bedrock_and_stays_in_the_world() {
    let at = |bottom: i32, clearance: i32| {
        let mut s = caves();
        s.caves.as_mut().unwrap().band = CaveBand { bottom, clearance };
        paths(&s)
    };
    // The shipped floor holds 3 bedrock layers from the world's bottom.
    let floor = game_voxel::WORLD_MIN_Y + 3;
    assert!(at(floor, 1).is_empty());
    assert_eq!(at(floor - 1, 1), ["caves.band.bottom"]);
    assert_eq!(at(game_voxel::WORLD_MAX_Y, 1), ["caves.band.bottom"]);
    assert!(at(0, 64).is_empty());
    assert!(at(0, 1).is_empty());
    // A clearance of 0 could carve a column's top block (its terrain band's bottom may be air).
    assert_eq!(at(0, 0), ["caves.band.clearance"]);
    assert_eq!(at(0, 65), ["caves.band.clearance"]);
    // Without bedrock, never the world's lowest layer.
    assert_eq!(cave_floor(None), game_voxel::WORLD_MIN_Y + 1);
}

#[test]
fn terms_must_carve_and_are_capped() {
    let mut s = caves();
    terms(&mut s).retain(|term| matches!(term, CaveTerm::Pillars { .. }));
    assert_eq!(paths(&s), ["caves.terms"]);
    terms(&mut s).clear();
    assert_eq!(paths(&s), ["caves.terms"]);
    assert!(matches!(
        validate_worldgen(&s, &shipped_registry())[0],
        ContentError::EmptyTable(_)
    ));
    // Eight terms, each its own salts: accepted; nine refused.
    let mut s = caves();
    let tunnel = terms(&mut s)[0].clone();
    let numbered = |i: usize| {
        let mut term = tunnel.clone();
        if let CaveTerm::Tunnels { a, b, .. } = &mut term {
            a.salt = format!("test:a_{i}");
            b.salt = format!("test:b_{i}");
            // One octave each: the count's cap, not the octaves', is under test.
            a.octaves = 1;
            b.octaves = 1;
        }
        term
    };
    *terms(&mut s) = (0..8).map(numbered).collect();
    assert!(paths(&s).is_empty(), "{:?}", paths(&s));
    terms(&mut s).push(numbered(8));
    assert_eq!(paths(&s), ["caves.terms"]);
}

#[test]
fn cave_salts_are_unique_with_every_other_salt() {
    let mut s = caves();
    if let CaveTerm::Tunnels { b, .. } = &mut terms(&mut s)[0] {
        b.salt = "test:tunnel_a".into();
    }
    s.caves
        .as_mut()
        .unwrap()
        .region
        .as_mut()
        .unwrap()
        .noise
        .salt = "core:erosion".into();
    assert_eq!(
        paths(&s),
        ["caves.region.noise.salt", "caves.terms[0].tunnels.b.salt"]
    );
}

/// Octaves grow finer (a lacunarity of at least 1: below it the "finest" octave would be the
/// first, and the 16-block rule would read the wrong one), and all terms together sample at
/// most 32 octaves (the work bound of a chunk).
#[test]
fn octaves_grow_finer_and_are_bounded() {
    let mut s = caves();
    if let CaveTerm::Tunnels { a, .. } = &mut terms(&mut s)[0] {
        a.lacunarity = 0.5;
    }
    assert_eq!(paths(&s), ["caves.terms[0].tunnels.a.lacunarity"]);
    let mut s = caves();
    if let CaveTerm::Tunnels { a, .. } = &mut terms(&mut s)[0] {
        // Every octave as long as the first: 32 blocks, 64 at y_scale 0.5.
        a.lacunarity = 1.0;
        a.period = 32.0;
        a.octaves = 4;
    }
    assert!(paths(&s).is_empty(), "{:?}", paths(&s));
    // Long periods, many octaves: each noise valid, the sum past 32.
    let mut s = caves();
    for term in terms(&mut s) {
        match term {
            CaveTerm::Chambers { noise, .. } => {
                noise.octaves = 12;
                noise.period = 65_536.0;
            }
            CaveTerm::Tunnels { a, b, .. } => {
                // 8192 halved 8 times is 32 blocks: each noise valid on its own.
                a.octaves = 9;
                b.octaves = 9;
                a.period = 8192.0;
                b.period = 8192.0;
            }
            _ => {}
        }
    }
    assert_eq!(paths(&s), ["caves.terms"]);
}

/// Where a part of the caves is: a field that exists and waits for no course, biomes and provinces that exist.
#[test]
fn what_is_told_of_the_land_exists() {
    let biome = r##"
        biomes: [(
            name: "test:caves",
            climate: (temperature: 0.0, humidity: 0.0),
            depth: (min: 1, max: 64),
            within: ["mossholm_survival:glacier", "#mossholm_survival:heights"],
            provinces: ["mossholm_survival:white_karst"],
        )],
    )),
"##;
    let end = CAVES.rfind("    )),").unwrap();
    let text = with_section(&format!("{}{biome}", &CAVES[..end]));
    let told = || {
        let mut settings = load_worldgen(&text, &shipped_registry()).unwrap();
        for term in terms(&mut settings) {
            *mask_of(term) = Some("mossholm_survival:is_icy".into());
        }
        settings
    };
    assert_eq!(paths(&told()), [""; 0]);
    let refused = |change: &dyn Fn(&mut CaveSettings)| {
        let mut settings = told();
        change(settings.caves.as_mut().unwrap());
        paths(&settings)
    };
    // The last one is known, but by the courses.
    for wrong in ["test:none", "mossholm_survival:is_delta"] {
        let wrong = || Some(wrong.to_owned());
        let also = refused(&|caves| caves.region.as_mut().unwrap().also = wrong());
        assert_eq!(also, ["caves.region.also"]);
        let all = refused(&|caves| {
            for term in &mut caves.terms {
                *mask_of(term) = wrong();
            }
        });
        let kinds = ["tunnels", "noodles", "chambers", "pillars"];
        let each = kinds.iter().enumerate();
        let each: Vec<String> = each
            .map(|(i, kind)| format!("caves.terms[{i}].{kind}.where"))
            .collect();
        assert_eq!(all, each);
    }
    let within = refused(&|caves| caves.biomes[0].within.push("test:none".into()));
    assert_eq!(within, ["caves.biomes[0].within[2]"]);
    let provinces = refused(&|caves| caves.biomes[0].provinces.push("test:none".into()));
    assert_eq!(provinces, ["caves.biomes[0].provinces[1]"]);
    // A pack may take the geology away: what was told of a province is then nowhere.
    let mut bare = told();
    bare.geology = None;
    assert_eq!(paths(&bare), [""; 0]);
}

/// Each condition of the caves asks its own noise: what they ask together is bounded.
#[test]
fn the_noise_behind_the_conditions_is_bounded() {
    let mut s = caves();
    let noise =
        |i: i32| format!("noise(salt: Some(\"test:deep_{i}\"), period: 4000.0, octaves: 8)");
    let noises: Vec<String> = (0..8).map(noise).collect();
    let deep = crate::parse_ron(&format!("sum([{}])", noises.join(", "))).unwrap();
    s.fields.insert("test:deep".into(), deep);
    // 64 octaves each: three hold, the region's makes four.
    for term in terms(&mut s).iter_mut().take(3) {
        *mask_of(term) = Some("test:deep".into());
    }
    assert!(paths(&s).is_empty(), "{:?}", paths(&s));
    let region = s.caves.as_mut().unwrap().region.as_mut().unwrap();
    region.also = Some("test:deep".into());
    assert_eq!(paths(&s), ["caves"]);
}

fn mask_of(term: &mut CaveTerm) -> &mut Option<String> {
    match term {
        CaveTerm::Tunnels { mask, .. }
        | CaveTerm::Noodles { mask, .. }
        | CaveTerm::Chambers { mask, .. }
        | CaveTerm::Pillars { mask, .. } => mask,
    }
}
