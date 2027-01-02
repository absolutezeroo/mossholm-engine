//! The generator settings as a whole: the shipped file loads, and each rule refuses what it must.

use super::*;
use game_voxel::WORLD_MIN_Y;

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../content/mossholm_survival/world/worldgen.ron");

fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

/// Changes a noise's period, octaves and gain.
type NoiseChange = fn(&mut f32, &mut u32, &mut f32);

/// A field that names a block.
type BlockField = fn(&mut WorldgenSettings) -> &mut String;

/// Writes a number of the settings.
type SetNumber = fn(&mut WorldgenSettings, f32);

/// The points of the field `name`, a spline.
fn spline<'a>(s: &'a mut WorldgenSettings, name: &str) -> &'a mut Vec<SplinePoint> {
    match s.fields.get_mut(name) {
        Some(FieldNode::Spline { points, .. }) => points,
        other => panic!("{name}: {other:?}"),
    }
}

fn core() -> WorldgenSettings {
    load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap()
}

/// The shipped land without the relief of its regions: no field names a biome, so that one may go, change its
/// name or go under the sea.
fn unweighed() -> WorldgenSettings {
    let mut s = core();
    for heart in ["desert_heart", "savanna_heart"] {
        let field = s.fields.get_mut(&format!("mossholm_survival:{heart}"));
        *field.unwrap() = FieldNode::Const(0.0);
    }
    s
}

#[test]
fn shipped_worldgen_loads() {
    let s = core();
    assert_eq!(s.biomes.len(), 30);
    let graph = s.field_graph().unwrap();
    // The land's declared range: what the fields could reach together is past it, what they do
    // reach is not (`game_worldgen`'s `tests/seas.rs`).
    assert_eq!(graph.bounds(graph.slots().height), Some((-160.0, 330.0)));
    assert_eq!(
        graph.octaves(),
        29,
        "a dearer land needs `perf gate` run by hand"
    );
}

#[test]
fn unknown_field_is_rejected_with_position() {
    let src = SHIPPED_WORLDGEN.replacen("sea_level: 0", "sea_levle: 0", 1);
    let err = parse_worldgen(&src).unwrap_err();
    assert!(err.message.contains("sea_levle"), "{err}");
    let line = SHIPPED_WORLDGEN
        .lines()
        .position(|l| l.contains("sea_level: 0"))
        .unwrap();
    assert_eq!(err.line, line + 1, "{err}");
    let shown = LoadError::Worldgen(err).to_string();
    assert!(shown.starts_with("worldgen.ron:"), "{shown}");
}

#[test]
fn unknown_block_is_reported() {
    let mut s = core();
    s.biomes[1].filler = "mossholm:sandd".into();
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [ContentError::UnknownBlock {
            at: "biomes[1].filler".into(),
            name: "mossholm:sandd".into()
        }]
    );
}

/// ADR 0056: generation writes each cell alone, so a part of a block of several cells is
/// refused wherever a block is named.
#[test]
fn a_block_of_several_cells_is_not_generated() {
    let part = "mossholm_survival:oak_door[facing=north,open=false,part=0,powered=false]";
    let refused = |at: &str| {
        [ContentError::OutOfRange {
            at: at.into(),
            expected: "a block of one cell: generation writes no `multi_cell` one whole",
        }]
    };
    let mut s = core();
    s.biomes[1].filler = part.into();
    assert_eq!(
        validate_worldgen(&s, &registry()),
        refused("biomes[1].filler")
    );
    let mut s = core();
    s.default_block = part.into();
    assert_eq!(validate_worldgen(&s, &registry()), refused("default_block"));
}

/// Failed before: any known block was taken, so a land of air (a hollow world,
/// found on the first visit) or of a block with holes, whose columns' sky is wrong, loaded
/// without a word.
#[test]
fn the_land_is_made_of_full_solid_cubes() {
    let mut files = crate::test_support::GAME_BLOCK_FILES.to_vec();
    files.push(("ghost.ron", "(color: (1, 1, 1), solid: false)"));
    files.push((
        "propped.ron",
        "(color: (1, 1, 1), components: [requires_support(side: below)])",
    ));
    let registry = crate::test_support::shipped_with(&files).unwrap().registry;
    let fields: [(&str, BlockField); 6] = [
        ("default_block", |s| &mut s.default_block),
        ("shore_block", |s| &mut s.shore_block),
        ("floor.block", |s| &mut s.floor.as_mut().unwrap().block),
        ("biomes[1].top", |s| &mut s.biomes[1].top),
        ("biomes[1].filler", |s| &mut s.biomes[1].filler),
        ("biomes[1].shore.block", |s| {
            &mut s.biomes[1].shore.as_mut().unwrap().block
        }),
    ];
    let with = |field: BlockField, name: &str| {
        let mut s = core();
        s.biomes[1].shore = Some(BiomeShore {
            block: "mossholm_survival:sand".into(),
            depth: 4,
        });
        *field(&mut s) = registry.resolve_name(name).unwrap();
        s
    };
    for (at, field) in fields {
        for name in [
            "mossholm:air",
            "mossholm_survival:water",
            "mossholm_survival:glass",
            "mossholm_survival:stone_slab",
            "mossholm_survival:ghost",
            "mossholm_survival:propped",
        ] {
            let s = with(field, name);
            assert_eq!(
                validate_worldgen(&s, &registry),
                [ContentError::NotGround {
                    at: at.into(),
                    name: registry.resolve_name(name).unwrap(),
                }]
            );
        }
        let cube = with(field, "mossholm_survival:cobblestone");
        assert_eq!(validate_worldgen(&cube, &registry), [], "{at}");
    }
    let error = ContentError::NotGround {
        at: "default_block".into(),
        name: "mossholm:air".into(),
    };
    assert_eq!(
        error.to_string(),
        "default_block: the land cannot be made of `mossholm:air`: expected a solid, full, \
             opaque cube that needs no support"
    );
}

/// ADR 0047: a sea names a fluid's source; anything else is refused at its field.
#[test]
fn a_sea_names_a_fluid() {
    let errors = |name: &str| {
        let mut s = core();
        s.sea = Some(SeaSettings { fluid: name.into() });
        validate_worldgen(&s, &registry())
    };
    assert_eq!(errors("mossholm_survival:water"), []);
    assert_eq!(
        errors("mossholm_survival:sea"),
        [ContentError::UnknownBlock {
            at: "sea.fluid".into(),
            name: "mossholm_survival:sea".into()
        }]
    );
    let refused = [ContentError::OutOfRange {
        at: "sea.fluid".into(),
        expected: "a block with the `fluid` trait, its source",
    }];
    assert_eq!(errors("mossholm_survival:stone"), refused);
    assert_eq!(
        errors("mossholm_survival:water[fluid_falling=false,fluid_level=3]"),
        refused
    );
    let source = "(fluid: \"mossholm_survival:water\", depth: 3)";
    let src = SHIPPED_WORLDGEN.replacen(
        "sea_level: 0,",
        &format!("sea_level: 0, sea: Some({source}),"),
        1,
    );
    assert!(parse_worldgen(&src).unwrap_err().message.contains("depth"));
}

/// A biome's box is read when given and its half widths bounded.
#[test]
fn a_biome_box_is_bounded() {
    let mut s = core();
    s.biomes[1].climate.spread = Some(BiomeSpread {
        temperature: 2.0,
        humidity: 0.0,
        erosion: 0.5,
    });
    assert!(validate_worldgen(&s, &registry()).is_empty());
    s.biomes[1].climate.spread = Some(BiomeSpread {
        temperature: 2.5,
        ..BiomeSpread::default()
    });
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [ContentError::OutOfRange {
            at: "biomes[1].climate.spread".into(),
            expected: "half widths from 0 to 2",
        }]
    );
    // The shipped packs reads its boxes (the plains: any erosion from -0.5 up).
    assert_eq!(
        core().biomes[0].climate.spread,
        Some(BiomeSpread {
            erosion: 0.75,
            ..BiomeSpread::default()
        })
    );
}

/// Whatever lists biomes takes a tag, and refuses one that none has.
#[test]
fn a_list_of_biomes_takes_a_tag() {
    let mut s = core();
    s.biomes[0].tags = vec!["ns:open".into()];
    s.surface[1].biomes = vec!["#ns:open".into()];
    s.veins[0].biomes = vec!["#ns:open".into()];
    s.features.scatters[5].biomes = vec!["#ns:open".into()];
    s.features.placements[0].biome = "#ns:open".into();
    assert_eq!(validate_worldgen(&s, &registry()), []);
    s.biomes[0].tags.clear();
    let errors = validate_worldgen(&s, &registry());
    for at in [
        "surface[1].biomes[0]",
        "veins[0].biomes[0]",
        "features.scatters[5].biomes[0]",
        "features.placements[0].biome",
    ] {
        let unknown = ContentError::UnknownName {
            at: at.into(),
            kind: "biome",
            name: "#ns:open".into(),
        };
        assert!(errors.contains(&unknown), "{at}: {errors:?}");
    }
    assert_eq!(errors.len(), 4, "{errors:?}");
}

/// The shipped land with the biome `ns:place`, where a field of its own says.
fn with_a_place(change: impl FnOnce(&mut BiomeSettings)) -> WorldgenSettings {
    let mut s = core();
    s.fields.insert("ns:mask".into(), FieldNode::X);
    s.biomes[0].tags = vec!["ns:open".into()];
    let mut place = BiomeSettings {
        name: "ns:place".into(),
        tags: vec!["ns:open".into()],
        climate: BiomeClimate::NOWHERE,
        place: Some(BiomePlace {
            within: vec!["#ns:open".into()],
            mask: "ns:mask".into(),
            priority: 0,
        }),
        ..s.biomes[0].clone()
    };
    change(&mut place);
    s.biomes.push(place);
    s
}

#[test]
fn a_place_is_written_without_a_climate() {
    let place: BiomeSettings = crate::parse_ron(
        r##"(
            name: "ns:place",
            place: Some((within: ["#ns:open"], where: "ns:mask", priority: 2)),
            top: "mossholm_survival:stone", filler: "mossholm_survival:stone",
        )"##,
    )
    .unwrap();
    assert_eq!(place.climate, BiomeClimate::NOWHERE);
    assert!(!place.is_of_the_land());
    // Itself in the group it is within: that one has a biome of the land too.
    assert_eq!(validate_worldgen(&with_a_place(|_| {}), &registry()), []);
}

#[test]
fn a_place_is_refused_at_its_path() {
    type Change = fn(&mut BiomeSettings);
    fn place(biome: &mut BiomeSettings) -> &mut BiomePlace {
        biome.place.as_mut().unwrap()
    }
    let cases: [(&str, Change); 9] = [
        ("climate", |b| b.climate.temperature = 0.5),
        ("climate", |b| b.place = None),
        ("depth", |b| b.depth = Some(Span { min: 1, max: 9 })),
        ("place.within", |b| place(b).within.clear()),
        ("place.within[0]", |b| {
            place(b).within = vec!["#ns:gone".into()];
        }),
        ("place.within[1]", |b| {
            place(b).within.push("mossholm_survival:warm_sea".into());
        }),
        // A place within another: which comes first would be a second order.
        ("place.within[1]", |b| {
            place(b).within.push("ns:place".into());
        }),
        ("place.where", |b| place(b).mask = "ns:gone".into()),
        ("place.priority", |b| place(b).priority = 1001),
    ];
    for (path, change) in cases {
        let s = with_a_place(change);
        let path = format!("biomes[{}].{path}", s.biomes.len() - 1);
        let errors = validate_worldgen(&s, &registry());
        let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert!(
            errors.len() == 1 && errors[0].contains(&path),
            "`{path}` expected alone in {errors:#?}"
        );
    }
}

/// What weighs a region reads the climate, which a place has not.
#[test]
fn no_field_weighs_a_place() {
    let mut s = with_a_place(|_| {});
    let weight = FieldNode::Biome {
        name: "ns:place".into(),
        fade: 1.0,
    };
    s.fields.insert("ns:weight".into(), weight);
    let errors = validate_worldgen(&s, &registry());
    assert!(
        errors.iter().any(|e| e.to_string().contains("nor `place`")),
        "{errors:?}"
    );
}

#[test]
fn places_are_asked_by_priority_then_by_name() {
    let of = |name: &str, priority| {
        let s = with_a_place(|b| {
            b.name = name.into();
            b.place.as_mut().unwrap().priority = priority;
        });
        s.biomes.last().unwrap().clone()
    };
    let biomes = [
        of("ns:b", 0),
        core().biomes[0].clone(),
        of("ns:c", 5),
        of("ns:a", 0),
    ];
    let order: Vec<usize> = biome_places(&biomes).into_iter().map(|(i, _)| i).collect();
    assert_eq!(order, [2, 3, 0]);
}

#[test]
fn the_tags_of_a_biome_are_bounded() {
    let errors = |tags: Vec<String>| {
        let mut s = core();
        s.biomes[0].tags = tags;
        validate_worldgen(&s, &registry())
    };
    let sixteen: Vec<String> = (0..16).map(|i| format!("ns:t{i}")).collect();
    assert_eq!(errors(sixteen.clone()), []);
    assert_eq!(
        errors([sixteen, vec!["ns:more".to_owned()]].concat()),
        [ContentError::OutOfRange {
            at: "biomes[0].tags".into(),
            expected: "at most 16 tags",
        }]
    );
    // Its `#` is for the lists.
    assert_eq!(
        errors(vec!["#ns:open".to_owned()]),
        [ContentError::InvalidId {
            at: "biomes[0].tags[0]".into(),
            name: "#ns:open".into(),
        }]
    );
    assert_eq!(
        errors(vec!["ns:open".to_owned(), "ns:open".to_owned()]),
        [ContentError::DuplicateId {
            at: "biomes[0].tags[1]".into(),
            name: "ns:open".into(),
        }]
    );
}

/// A land made before its biomes had groups has those of today, and nothing else of today's.
#[test]
fn tags_of_today_change_nothing_else() {
    let untagged = || {
        let mut land = core();
        for biome in &mut land.biomes {
            biome.tags.clear();
        }
        land
    };
    let mut old = untagged();
    old.biomes[0].tags = vec!["ns:open".into(), "ns:old".into()];
    // One that today's land no longer has.
    old.biomes[2].name = "ns:gone".into();
    old.biomes[2].tags = vec!["ns:odd".into()];
    let mut today = untagged();
    today.sea_level += 1;
    today.biomes[0].tags = vec!["ns:open".into(), "ns:new".into()];
    today.biomes[1].tags = vec!["ns:new".into()];
    today.biomes[1].filler = "mossholm_survival:sand".into();
    today.biomes.swap(0, 1);
    let mut expected = old.clone();
    expected.biomes[0].tags.push("ns:new".into());
    expected.biomes[1].tags = vec!["ns:new".into()];
    assert_eq!(old.with_tags_of(&today), expected);
}

/// Layers are made of what the land is, and no deeper than the generator looks up for the air that decides
/// a block.
#[test]
fn the_layers_of_the_ground_are_bounded() {
    let layer = |block: &str, thick| GroundLayer {
        block: format!("mossholm_survival:{block}"),
        thick,
    };
    let of_biome = |layers: Vec<GroundLayer>| {
        let mut s = core();
        s.biomes[0].layers = layers;
        validate_worldgen(&s, &registry())
    };
    let of_rule = |layers: Vec<GroundLayer>, filler: bool| {
        let mut s = core();
        s.surface[0].filler = filler.then(|| "mossholm_survival:dirt".to_owned());
        s.surface[0].layers = layers;
        validate_worldgen(&s, &registry())
    };
    let range = |at: &str, expected| ContentError::OutOfRange {
        at: at.into(),
        expected,
    };
    let deepest = vec![layer("dirt", 2), layer("stone", 29)];
    assert_eq!(of_biome(deepest.clone()), []);
    assert_eq!(of_rule(deepest.clone(), false), []);
    assert_eq!(
        of_rule(deepest, true),
        [range("surface[0].layers", "one of `filler` and `layers`")]
    );
    for (layers, at, expected) in [
        (
            vec![layer("dirt", 2), layer("stone", 30)],
            "layers",
            "at most 31 blocks in all",
        ),
        (vec![layer("dirt", 0)], "layers[0].thick", "1 to 31"),
        (
            vec![layer("dirt", 1), layer("dirt", i32::MAX)],
            "layers[1].thick",
            "1 to 31",
        ),
        (vec![layer("dirt", 1); 9], "layers", "at most 8 layers"),
    ] {
        let biome = range(&format!("biomes[0].{at}"), expected);
        assert_eq!(of_biome(layers.clone()), [biome]);
        let rule = range(&format!("surface[0].{at}"), expected);
        assert_eq!(of_rule(layers, false), [rule]);
    }
    assert_eq!(
        of_biome(vec![layer("dirtt", 1), layer("glass", 1)]),
        [
            ContentError::UnknownBlock {
                at: "biomes[0].layers[0].block".into(),
                name: "mossholm_survival:dirtt".into(),
            },
            ContentError::NotGround {
                at: "biomes[0].layers[1].block".into(),
                name: "mossholm_survival:glass".into(),
            },
        ]
    );
}

/// How far up the generator looks is set by the deepest layers of all.
#[test]
fn the_deepest_layers_are_found() {
    let mut s = core();
    for biome in &mut s.biomes {
        biome.layers.clear();
    }
    for rule in &mut s.surface {
        rule.layers.clear();
    }
    assert_eq!(s.deepest_layers(), s.surface_depth);
    let layer = |thick| GroundLayer {
        block: "mossholm_survival:dirt".to_owned(),
        thick,
    };
    s.biomes[1].layers = vec![layer(1)];
    assert_eq!(s.deepest_layers(), s.surface_depth);
    s.biomes[1].layers = vec![layer(5), layer(6)];
    assert_eq!(s.deepest_layers(), 12);
    s.surface[0].layers = vec![layer(20)];
    assert_eq!(s.deepest_layers(), 21);
}

/// What grows on land is anchored otherwise than what grows under the sea: one placement is
/// one or the other.
#[test]
fn a_placement_by_tag_is_on_the_land_or_under_the_sea() {
    let mut s = core();
    let sea = s.biomes.iter().position(|b| b.depth.is_some()).unwrap();
    for i in [0, sea] {
        s.biomes[i].tags = vec!["ns:both".into()];
    }
    s.features.placements[0].biome = "#ns:both".into();
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [ContentError::OutOfRange {
            at: "features.placements[0].biome".into(),
            expected: "biomes all of the land, or all of the sea",
        }]
    );
}

/// A biome of the sea says how deep it lies; it has no shore, a field may not read it
/// (the depth depends on the height, which reads the fields), and the land keeps one.
#[test]
fn a_biome_of_the_sea_is_bounded() {
    let refused = |change: &dyn Fn(&mut WorldgenSettings)| {
        let mut s = unweighed();
        s.surface.clear();
        // Not the places either: one is within the region that goes under the sea here.
        s.biomes.retain(BiomeSettings::is_of_the_land);
        s.biomes[1].depth = Some(Span { min: 1, max: 1024 });
        s.features = FeatureSettings::default();
        s.caves = None;
        assert_eq!(validate_worldgen(&s, &registry()), []);
        change(&mut s);
        let errors = validate_worldgen(&s, &registry());
        match &errors[..] {
            [ContentError::OutOfRange { at, .. }] => at.clone(),
            _ => panic!("{errors:?}"),
        }
    };
    for (min, max) in [(0, 4), (5, 4), (1, 1025), (-3, -1)] {
        let at = refused(&|s| s.biomes[1].depth = Some(Span { min, max }));
        assert_eq!(at, "biomes[1].depth", "{min} {max}");
    }
    let at = refused(&|s| {
        s.biomes[1].shore = Some(BiomeShore {
            block: "mossholm_survival:sand".into(),
            depth: 2,
        });
    });
    assert_eq!(at, "biomes[1].shore");
    let at = refused(&|s| {
        for biome in &mut s.biomes {
            biome.shore = None;
            biome.depth = Some(Span { min: 1, max: 9 });
        }
    });
    assert_eq!(at, "biomes");
    let at = refused(&|s| {
        let field = FieldNode::Biome {
            name: s.biomes[1].name.clone(),
            fade: 0.2,
        };
        s.fields.insert("t:near".into(), field);
    });
    assert_eq!(at, "fields.\"t:near\"");
}

#[test]
fn a_field_written_twice_does_not_parse() {
    let twice = SHIPPED_WORLDGEN.replacen(
        "    fields: {",
        "    fields: {\n\"mossholm_survival:detail\": const(0),",
        1,
    );
    let error = parse_worldgen(&twice).unwrap_err().to_string();
    assert!(error.contains("mossholm_survival:detail"), "{error}");
}

#[test]
fn non_increasing_spline_is_rejected() {
    let mut s = core();
    let points = spline(&mut s, "mossholm_survival:calm");
    points[2].x = points[1].x;
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [ContentError::SplineNotIncreasing {
            at: "fields.\"mossholm_survival:calm\".points".into(),
            index: 2
        }]
    );
}

#[test]
fn reports_every_error_at_once() {
    let mut s = unweighed();
    for (field, change) in [
        ("erosion", (|p, _, _| *p = 0.0) as NoiseChange),
        ("detail", |_, o, _| *o = 0),
        ("humidity", |_, _, g| *g = f32::NAN),
    ] {
        let field = format!("mossholm_survival:{field}");
        let Some(FieldNode::Noise {
            period,
            octaves,
            gain,
            ..
        }) = s.fields.get_mut(&field)
        else {
            panic!("{field} is no noise");
        };
        change(period, octaves, gain);
    }
    s.shape.overhang.noise.salt = "core:erosion".into();
    spline(&mut s, "mossholm_survival:base_height").clear();
    s.shape.amplitude.range.0 = -1.0;
    s.shape.overhang.y_scale = -0.5;
    // The mountains: no placement names them, so the rename is the only error.
    assert_eq!(s.biomes[3].name, "core:mountains");
    s.biomes[3].name = s.biomes[0].name.clone();
    s.biomes[0].top = "nope".into();
    let errors = validate_worldgen(&s, &registry());
    let at = |e: &ContentError| match e {
        ContentError::OutOfRange { at, .. }
        | ContentError::InvalidId { at, .. }
        | ContentError::DuplicateId { at, .. }
        | ContentError::UnknownBlock { at, .. }
        | ContentError::SplineNotIncreasing { at, .. }
        | ContentError::EmptyTable(at) => at.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(
        errors.iter().map(at).collect::<Vec<_>>(),
        [
            // What the climate reads first: the height of the land, for its cold.
            "fields.\"mossholm_survival:base_height\".points",
            "fields.\"mossholm_survival:erosion\".period",
            "fields.\"mossholm_survival:humidity\".gain",
            "fields.\"mossholm_survival:detail\".octaves",
            "shape.amplitude.range",
            "shape.overhang.y_scale",
            "shape.overhang.noise.salt",
            "biomes[0].top",
            "biomes[3].name",
        ]
    );
    assert!(matches!(errors[6], ContentError::DuplicateId { .. }));
    assert!(matches!(errors[0], ContentError::EmptyTable(_)));
}

/// The land and what stands on it fit in the world's height, or the file is
/// refused. Failed before: only the generator looked, so `content-report` passed a pack whose
/// world then failed to start.
#[test]
fn a_land_taller_than_the_world_is_refused() {
    let with = |bare: bool, height: f32| {
        let mut s = core();
        if bare {
            s.features = FeatureSettings::default();
        }
        s.courses = None;
        s.course_relief.clear();
        s.shape.height.value = FieldNode::Const(height);
        s.shape.height.range = (-512.0, 512.0);
        s.shape.amplitude.value = FieldNode::Const(2.5);
        validate_worldgen(&s, &registry())
    };
    let refused = |lowest: i32, highest: i32| [ContentError::LandOutOfWorld { lowest, highest }];
    // Overhangs of 2.5 blocks count for 3 on both sides.
    assert_eq!(with(true, 508.0), []);
    assert_eq!(with(true, 509.0), refused(506, 512));
    assert_eq!(with(true, -509.0), []);
    assert_eq!(with(true, -509.5), refused(-513, -507));
    // The shipped features stand on the land.
    assert_eq!(with(false, 400.0), []);
    let errors = with(false, 508.0);
    let [ContentError::LandOutOfWorld { lowest, highest }] = errors.as_slice() else {
        panic!("features past the ceiling were taken: {errors:?}");
    };
    assert_eq!(*lowest, 505);
    assert!(*highest > 512, "{highest}");
}

/// Every number the terrain's heights are computed from is taken up to its bound
/// and refused past it (`game_worldgen`'s `the_widest_relief_*` tests generate at the
/// bounds). Failed before for `y_scale`: any finite positive number passed, and a height
/// multiplied by a huge one left the integers of the noise's grid.
#[test]
fn the_relief_is_bounded_at_both_ends() {
    let (height, amplitude) = ("from -512 to 512", "from 0 to 128");
    let y_scale = "a number from 0.25 to 4";
    let table: [(&str, &str, SetNumber, f32, f32); 6] = [
        (
            "shape.height.range",
            height,
            |s, v| s.shape.height.range.0 = v,
            -512.0,
            -512.5,
        ),
        (
            "shape.height.range",
            height,
            |s, v| s.shape.height.range.1 = v,
            512.0,
            512.5,
        ),
        (
            "shape.amplitude.range",
            amplitude,
            |s, v| s.shape.amplitude.range.0 = v,
            0.0,
            -0.5,
        ),
        (
            "shape.amplitude.range",
            amplitude,
            |s, v| s.shape.amplitude.range.1 = v,
            128.0,
            128.5,
        ),
        (
            "shape.overhang.y_scale",
            y_scale,
            |s, v| s.shape.overhang.y_scale = v,
            0.25,
            0.2,
        ),
        (
            "shape.overhang.y_scale",
            y_scale,
            |s, v| s.shape.overhang.y_scale = v,
            4.0,
            4.1,
        ),
    ];
    let registry = registry();
    for (at, expected, set, bound, past) in table {
        let errors = |value: f32| {
            let mut s = core();
            // A pool without a course may lie as high as the range says, and lift what is over the water with it.
            s.courses.as_mut().unwrap().pools.clear();
            set(&mut s, value);
            validate_worldgen(&s, &registry)
        };
        assert_eq!(errors(bound), [], "{at} {bound}");
        let refused = [ContentError::OutOfRange {
            at: at.into(),
            expected,
        }];
        let beyond = f32::MAX.copysign(past - bound);
        for value in [past, beyond, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(errors(value), refused, "{at} {value}");
        }
    }
}

#[test]
fn terrain_fields_are_validated() {
    let range = |at: &str| ContentError::OutOfRange {
        at: at.into(),
        expected: "1 to 32",
    };
    let unknown = |at: &str, name: &str| ContentError::UnknownBlock {
        at: at.into(),
        name: name.into(),
    };
    let mut s = core();
    s.default_block = "mossholm:stonee".into();
    s.shore_block = "mossholm:sandd".into();
    s.surface_depth = 0;
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [
            range("surface_depth"),
            unknown("default_block", "mossholm:stonee"),
            unknown("shore_block", "mossholm:sandd"),
        ]
    );
    s = core();
    s.surface_depth = MAX_SURFACE_DEPTH + 1;
    assert_eq!(validate_worldgen(&s, &registry()), [range("surface_depth")]);
    s.surface_depth = MAX_SURFACE_DEPTH;
    assert_eq!(validate_worldgen(&s, &registry()), []);
    // A watercourse's bed follows the sea: under the lowest sea it leaves the world.
    s.sea_level = WORLD_MIN_Y;
    let errors = validate_worldgen(&s, &registry());
    assert!(
        matches!(errors[..], [ContentError::LandOutOfWorld { lowest, .. }] if lowest < WORLD_MIN_Y),
        "{errors:?}"
    );
    s.courses = None;
    // What stands on the highest sea would leave the world too.
    s.features = FeatureSettings::default();
    for (level, inside) in [
        (-512, true),
        (512, true),
        (i32::MIN, false),
        (i32::MAX, false),
    ] {
        s.sea_level = level;
        let outside = ContentError::OutOfRange {
            at: "sea_level".into(),
            expected: "-512 to 512",
        };
        let expected = if inside { vec![] } else { vec![outside] };
        assert_eq!(validate_worldgen(&s, &registry()), expected, "{level}");
    }
}

#[test]
fn the_floor_is_validated() {
    let mut s = core();
    let floor = s.floor.as_mut().unwrap();
    floor.block = "mossholm_survival:bedrok".into();
    floor.max_layers = 0;
    floor.salt = "core:height".into();
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [
            ContentError::OutOfRange {
                at: "floor.max_layers".into(),
                expected: "1 to 32",
            },
            ContentError::UnknownBlock {
                at: "floor.block".into(),
                name: "mossholm_survival:bedrok".into(),
            },
            ContentError::DuplicateId {
                at: "floor.salt".into(),
                name: "core:height".into(),
            },
        ]
    );
    let floor = s.floor.as_mut().unwrap();
    floor.block = "mossholm_survival:bedrock".into();
    floor.max_layers = MAX_FLOOR_LAYERS + 1;
    floor.salt = "Bedrock".into();
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [
            ContentError::OutOfRange {
                at: "floor.max_layers".into(),
                expected: "1 to 32",
            },
            ContentError::InvalidId {
                at: "floor.salt".into(),
                name: "Bedrock".into(),
            },
        ]
    );
    // No floor at all is valid.
    s.floor = None;
    assert_eq!(validate_worldgen(&s, &registry()), []);
}

#[test]
fn a_world_written_with_the_former_floor_key_reads_the_same_settings() {
    let old = SHIPPED_WORLDGEN.replacen("    floor: Some((", "    bedrock: Some((", 1);
    assert_ne!(old, SHIPPED_WORLDGEN);
    assert_eq!(load_worldgen(&old, &registry()).unwrap(), core());
}

#[test]
fn an_unknown_floor_field_is_rejected_with_position() {
    let src = SHIPPED_WORLDGEN.replacen("max_layers: 3", "max_layer: 3", 1);
    let err = parse_worldgen(&src).unwrap_err();
    assert!(err.message.contains("max_layer"), "{err}");
    let line = SHIPPED_WORLDGEN
        .lines()
        .position(|l| l.contains("max_layers: 3"))
        .unwrap();
    assert_eq!(err.line, line + 1, "{err}");
}

#[test]
fn empty_biome_table_is_rejected() {
    let mut s = unweighed();
    s.biomes.clear();
    // What names a biome is reported too without them: the placements, the surface rules, the veins,
    // the caves.
    s.features = FeatureSettings::default();
    s.surface.clear();
    s.caves = None;
    s.veins.clear();
    assert_eq!(
        validate_worldgen(&s, &registry()),
        [ContentError::EmptyTable("biomes".into())]
    );
}
