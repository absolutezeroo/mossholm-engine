//! A look checked and resolved: what refuses it, what an unknown or missing choice falls back to,
//! the body always worn, and the names the wire carries.

use std::collections::BTreeSet;

use super::{errors_after, fixture, grey_ramp};
use crate::ContentError;
use crate::skins::*;

#[test]
fn a_look_is_refused_for_each_broken_rule() {
    let def = fixture();
    let ok = def.defaults.clone();
    assert_eq!(validate_look(&def, &ok), Ok(()));
    let check = |edit: &dyn Fn(&mut Look), expected: LookError| {
        let mut look = ok.clone();
        edit(&mut look);
        assert_eq!(validate_look(&def, &look), Err(expected));
    };
    check(
        &|l| l.shape = "broad".into(),
        LookError::UnknownShape("broad".into()),
    );
    check(
        &|l| {
            l.layers.insert("cape".into(), "hair/short".into());
        },
        LookError::UnknownCategory("cape".into()),
    );
    check(
        &|l| {
            l.layers.insert("face".into(), "face/sad".into());
        },
        LookError::UnknownLayer("face/sad".into()),
    );
    check(
        &|l| {
            l.layers.insert("face".into(), "hair/short".into());
        },
        LookError::WrongCategory {
            layer: "hair/short".into(),
            category: "face".into(),
        },
    );
    check(
        &|l| {
            l.colors.insert("cloth".into(), 0);
        },
        LookError::UnknownChannel("cloth".into()),
    );
    check(
        &|l| {
            l.colors.remove("hair");
        },
        LookError::MissingColor("hair".into()),
    );
    check(
        &|l| {
            l.colors.insert("hair".into(), 1);
        },
        LookError::ColorOutOfRange {
            channel: "hair".into(),
            index: 1,
        },
    );

    let mut wide = def.clone();
    wide.shapes
        .insert("broad".into(), wide.shapes["slim"].clone());
    wide.layers.get_mut("hair/short").unwrap().shape = "broad".into();
    assert_eq!(
        validate_look(&wide, &ok),
        Err(LookError::WrongShape {
            layer: "hair/short".into(),
            shape: "slim".into()
        })
    );
}

#[test]
fn a_look_holds_at_most_eight_layers() {
    let mut def = fixture();
    let mut look = def.defaults.clone();
    for i in 0..9 {
        let category = format!("extra{i}");
        let id = format!("extra{i}/x");
        def.categories.push(category.clone());
        def.layers.insert(
            id.clone(),
            SkinLayer {
                category: category.clone(),
                shape: "slim".into(),
                image: "assets/skins/x.png".into(),
                codes: Vec::new(),
            },
        );
        look.layers.insert(category, id);
    }
    look.layers
        .retain(|category, _| category == "base" || category.starts_with("extra"));
    assert_eq!(
        validate_look(&def, &look),
        Err(LookError::TooManyLayers(10))
    );
    look.layers.remove("extra8");
    look.layers.remove("extra7");
    assert_eq!(
        validate_look(&def, &look),
        Ok(()),
        "eight layers, the body's among them, are allowed"
    );
}

fn look(shape: &str, layers: &[(&str, &str)], colors: &[(&str, u8)]) -> Look {
    Look {
        shape: shape.into(),
        layers: layers
            .iter()
            .map(|(c, l)| ((*c).into(), (*l).into()))
            .collect(),
        colors: colors.iter().map(|(c, i)| ((*c).into(), *i)).collect(),
        parts: BTreeSet::new(),
    }
}

/// The fixture and its hat, with a horn on the head too and as many tails as `tails`, each of a slot of
/// its own.
fn with_parts(tails: usize) -> SkinsDef {
    let mut def = fixture();
    let hat = def.parts["hat/straw"].clone();
    let free = GeometryPart {
        hides: Vec::new(),
        ..hat
    };
    def.parts.insert("horn".into(), free.clone());
    for tail in 0..tails {
        let slot = format!("tail{tail}");
        let part = GeometryPart {
            slot: slot.clone(),
            ..free.clone()
        };
        def.parts.insert(slot, part);
    }
    def
}

fn wearing(parts: &[&str]) -> Look {
    let mut look = fixture().defaults;
    look.parts = parts.iter().map(|&part| part.to_owned()).collect();
    look
}

#[test]
fn a_look_wears_known_parts_one_to_a_slot() {
    let def = with_parts(MAX_LOOK_PARTS);
    let tails: Vec<_> = (0..MAX_LOOK_PARTS).map(|i| format!("tail{i}")).collect();
    let mut all: Vec<_> = tails.iter().map(String::as_str).collect();
    let check = |parts: &[&str]| validate_look(&def, &wearing(parts));
    assert_eq!(check(&["hat/straw", "tail0"]), Ok(()));
    assert_eq!(check(&all), Ok(()));
    assert_eq!(check(&["cape"]), Err(LookError::UnknownPart("cape".into())));
    assert_eq!(
        check(&["horn", "hat/straw"]),
        Err(LookError::SameSlot {
            slot: "head".into(),
            first: "hat/straw".into(),
            second: "horn".into(),
        })
    );
    all.push("horn");
    assert_eq!(
        check(&all),
        Err(LookError::TooManyParts(MAX_LOOK_PARTS + 1))
    );
    // The nearest looks that can be drawn.
    let resolved = |parts: &[&str]| resolve_look(&def, &wearing(parts));
    assert_eq!(resolved(&["cape", "tail0"]), wearing(&["tail0"]));
    assert_eq!(resolved(&["horn", "hat/straw"]), wearing(&["hat/straw"]));
    assert_eq!(
        resolved(&all),
        wearing(&["horn", "tail0", "tail1", "tail2", "tail3", "tail4"])
    );
}

/// What a part hides is not drawn, and is still in the look for when the part is off.
#[test]
fn what_a_part_hides_is_not_drawn() {
    let def = with_parts(0);
    let hat = wearing(&["hat/straw"]);
    assert_eq!(resolve_look(&def, &hat), hat);
    let hidden: Vec<_> = def.dressed(&hat, []).hidden.into_iter().collect();
    assert_eq!(hidden, ["hair", "hair_overlay"]);
    let drawn = def.drawn(&hat);
    assert!(!drawn.layers.contains_key("hair"), "{drawn:?}");
    assert_eq!(validate_look(&def, &drawn), Ok(()));
    let horn = wearing(&["horn"]);
    assert_eq!(def.drawn(&horn), horn);
}

/// The fixture plus a second shape with a body and a hair layer of its own.
fn two_shapes() -> SkinsDef {
    let mut def = fixture();
    let mut broad = def.shapes["slim"].clone();
    broad.body = [("base".to_owned(), "base/broad".to_owned())].into();
    def.shapes.insert("broad".into(), broad);
    def.layers.insert(
        "base/broad".into(),
        SkinLayer {
            category: "base".into(),
            shape: "broad".into(),
            image: "assets/skins/broad/base/broad.png".into(),
            codes: Vec::new(),
        },
    );
    def.layers.insert(
        "hair/broad".into(),
        SkinLayer {
            category: "hair".into(),
            shape: "broad".into(),
            image: "assets/skins/broad/hair/broad.png".into(),
            codes: Vec::new(),
        },
    );
    assert_eq!(validate_skins(&def), []);
    def
}

#[test]
fn a_valid_look_resolves_to_itself() {
    let def = fixture();
    assert_eq!(resolve_look(&def, &def.defaults), def.defaults);
    let with_face = look(
        "slim",
        &[
            ("base", "base/default"),
            ("face", "face/default"),
            ("hair", "hair/short"),
        ],
        &[("skin", 0), ("hair", 0)],
    );
    assert_eq!(resolve_look(&def, &with_face), with_face);
}

#[test]
fn an_unknown_or_misplaced_name_falls_back_to_the_default_of_its_place() {
    let def = two_shapes();
    // Unknown layer, a layer of another category: the default's layer of that category.
    let declared = look(
        "slim",
        &[("base", "base/glowing"), ("hair", "face/default")],
        &[("skin", 0), ("hair", 0)],
    );
    assert_eq!(resolve_look(&def, &declared).layers, def.defaults.layers);
    // A layer of another shape: the default's, which fits slim.
    let declared = look("slim", &[("hair", "hair/broad")], &[]);
    assert_eq!(resolve_look(&def, &declared).layers["hair"], "hair/short");
    // On broad, the slim default does not fit: the category stays bare.
    let declared = look("broad", &[("hair", "hair/long")], &[]);
    assert_eq!(resolve_look(&def, &declared).layers.get("hair"), None);
    let declared = look("broad", &[("hair", "hair/broad")], &[]);
    assert_eq!(resolve_look(&def, &declared).layers["hair"], "hair/broad");
    // An unknown shape: the default shape.
    let declared = look("giant", &[("hair", "hair/short")], &[]);
    let resolved = resolve_look(&def, &declared);
    assert_eq!(resolved.shape, "slim");
    assert_eq!(resolved.layers["hair"], "hair/short");
}

#[test]
fn a_category_left_out_stays_bare_and_an_unknown_one_is_dropped() {
    let def = fixture();
    let declared = look(
        "slim",
        &[("base", "base/default"), ("cape", "base/default")],
        &[],
    );
    let resolved = resolve_look(&def, &declared);
    assert_eq!(
        resolved.layers,
        [("base".to_owned(), "base/default".to_owned())].into(),
        "no hair: the player left it out; the unknown category is dropped"
    );
}

#[test]
fn colours_out_of_range_missing_or_unknown_take_the_defaults() {
    let def = fixture();
    let declared = look("slim", &[], &[("skin", 1), ("hair", 9), ("cloth", 3)]);
    let resolved = resolve_look(&def, &declared);
    assert_eq!(
        resolved.colors,
        [("hair".to_owned(), 0), ("skin".to_owned(), 1)].into(),
        "skin kept, hair past its palette reset, cloth unknown dropped"
    );
    let resolved = resolve_look(&def, &look("slim", &[], &[]));
    assert_eq!(
        resolved.colors, def.defaults.colors,
        "missing colours take the defaults"
    );
}

#[test]
fn layers_past_the_cap_are_dropped_in_draw_order() {
    let mut def = fixture();
    let mut declared = look("slim", &[], &[]);
    for i in 0..10 {
        let category = format!("extra{i}");
        let id = format!("{category}/x");
        def.categories.push(category.clone());
        def.layers.insert(
            id.clone(),
            SkinLayer {
                category: category.clone(),
                shape: "slim".into(),
                image: "assets/skins/x.png".into(),
                codes: Vec::new(),
            },
        );
        declared.layers.insert(category, id);
    }
    let resolved = resolve_look(&def, &declared);
    assert_eq!(resolved.layers.len(), MAX_SKIN_LAYERS);
    assert_eq!(
        resolved.layers["base"], "base/default",
        "the body is never dropped"
    );
    assert!(resolved.layers.contains_key("extra6"));
    assert!(!resolved.layers.contains_key("extra7") && !resolved.layers.contains_key("extra9"));
    assert_eq!(validate_look(&def, &resolved), Ok(()));
}

/// The owner, 2026-12-21: the base is the player's body, as a Minecraft skin's model. Whatever
/// is declared (nothing, another base, a layer of another category, eight foreign categories),
/// the shape's body is worn (a look of no layer was drawn as nothing, and a
/// hostile client could make itself invisible).
#[test]
fn the_body_is_worn_whatever_is_declared() {
    let mut def = two_shapes();
    def.layers.insert(
        "base/other".into(),
        SkinLayer {
            category: "base".into(),
            shape: "slim".into(),
            image: "assets/skins/slim/base/other.png".into(),
            codes: Vec::new(),
        },
    );
    assert_eq!(validate_skins(&def), []);
    let base = |look: &Look| resolve_look(&def, look).layers.get("base").cloned();
    assert_eq!(
        base(&look("slim", &[], &[])).as_deref(),
        Some("base/default")
    );
    assert_eq!(
        base(&look("slim", &[("base", "base/other")], &[])).as_deref(),
        Some("base/default"),
        "another base is not the player's to choose"
    );
    assert_eq!(
        base(&look("slim", &[("base", "hair/short")], &[])).as_deref(),
        Some("base/default")
    );
    assert_eq!(
        base(&look("broad", &[], &[])).as_deref(),
        Some("base/broad"),
        "each shape its own body"
    );
    let foreign: Vec<(String, String)> = (0..MAX_SKIN_LAYERS)
        .map(|i| (format!("former_{i}"), format!("former/{i}")))
        .collect();
    let foreign: Vec<(&str, &str)> = foreign
        .iter()
        .map(|(c, l)| (c.as_str(), l.as_str()))
        .collect();
    let resolved = resolve_look(&def, &look("slim", &foreign, &[]));
    assert_eq!(
        resolved.layers,
        [("base".to_owned(), "base/default".to_owned())].into(),
        "eight foreign categories: the body alone"
    );
}

/// A body of several layers, one of them in a late category, with every category declared:
/// the cap drops the declared layers, never the body (review of the body amendment).
#[test]
fn a_body_late_in_the_draw_order_survives_the_cap() {
    let mut def = fixture();
    let mut declared = look("slim", &[], &[]);
    for i in 0..10 {
        let category = format!("extra{i}");
        let id = format!("{category}/x");
        def.categories.push(category.clone());
        def.layers.insert(
            id.clone(),
            SkinLayer {
                category: category.clone(),
                shape: "slim".into(),
                image: "assets/skins/x.png".into(),
                codes: Vec::new(),
            },
        );
        declared.layers.insert(category, id);
    }
    def.shapes
        .get_mut("slim")
        .unwrap()
        .body
        .insert("extra9".into(), "extra9/x".into());
    def.defaults
        .layers
        .insert("extra9".into(), "extra9/x".into());
    assert_eq!(validate_skins(&def), []);
    let resolved = resolve_look(&def, &declared);
    assert_eq!(resolved.layers.len(), MAX_SKIN_LAYERS);
    for (category, layer) in &def.shapes["slim"].body {
        assert_eq!(resolved.layers.get(category), Some(layer), "{category}");
    }
    assert_eq!(validate_look(&def, &resolved), Ok(()));
}

#[test]
fn a_look_without_its_body_or_with_another_is_refused() {
    let mut def = fixture();
    def.layers.insert(
        "base/other".into(),
        SkinLayer {
            category: "base".into(),
            shape: "slim".into(),
            image: "assets/skins/slim/base/other.png".into(),
            codes: Vec::new(),
        },
    );
    let not_its_body = Err(LookError::NotItsBody {
        shape: "slim".into(),
        category: "base".into(),
        layer: "base/default".into(),
    });
    let mut look = def.defaults.clone();
    look.layers.remove("base");
    assert_eq!(validate_look(&def, &look), not_its_body);
    look.layers.clear();
    assert_eq!(validate_look(&def, &look), not_its_body, "no layer at all");
    look.layers.insert("base".into(), "base/other".into());
    assert_eq!(validate_look(&def, &look), not_its_body);
    look.layers.insert("base".into(), "base/default".into());
    assert_eq!(
        validate_look(&def, &look),
        Ok(()),
        "the body alone is a look"
    );
}

#[test]
fn every_shape_has_a_body_of_its_own_layers() {
    let errors = errors_after(|d| d.shapes.get_mut("slim").unwrap().body.clear());
    assert!(
        errors.contains(&ContentError::EmptyTable("shapes.slim.body".into())),
        "{errors:?}"
    );
    let errors = errors_after(|d| {
        let body = &mut d.shapes.get_mut("slim").unwrap().body;
        body.insert("cape".into(), "base/default".into());
        body.insert("face".into(), "face/sad".into());
    });
    assert_eq!(
        errors,
        [
            ContentError::UnknownName {
                at: "shapes.slim.body.cape".into(),
                kind: "category",
                name: "cape".into()
            },
            ContentError::InvalidLook {
                at: "shapes.slim.body.cape".into(),
                error: LookError::WrongCategory {
                    layer: "base/default".into(),
                    category: "cape".into()
                }
            },
            ContentError::InvalidLook {
                at: "shapes.slim.body.face".into(),
                error: LookError::UnknownLayer("face/sad".into())
            },
            // The defaults no longer wear that body.
            ContentError::InvalidLook {
                at: "defaults".into(),
                error: LookError::NotItsBody {
                    shape: "slim".into(),
                    category: "cape".into(),
                    layer: "base/default".into()
                }
            },
        ]
    );
    let mut def = two_shapes();
    def.shapes.get_mut("broad").unwrap().body =
        [("base".to_owned(), "base/default".to_owned())].into();
    assert_eq!(
        validate_skins(&def),
        [ContentError::InvalidLook {
            at: "shapes.broad.body.base".into(),
            error: LookError::WrongShape {
                layer: "base/default".into(),
                shape: "broad".into()
            }
        }]
    );
    let errors = errors_after(|d| {
        let body = &mut d.shapes.get_mut("slim").unwrap().body;
        for i in 0..=MAX_SKIN_LAYERS {
            body.insert(format!("c{i}"), "x".into());
        }
    });
    assert!(errors.contains(&ContentError::OutOfRange {
        at: "shapes.slim.body".into(),
        expected: "at most 8 layers, the most a look holds"
    }));
}

#[test]
fn no_part_hides_the_body() {
    let errors = errors_after(|d| {
        d.parts
            .get_mut("hat/straw")
            .unwrap()
            .hides
            .push("base".into());
    });
    assert_eq!(
        errors,
        [ContentError::OutOfRange {
            at: "parts.hat/straw.hides".into(),
            expected: "overlays or categories outside every shape's body: nothing hides the body"
        }]
    );
}

proptest::proptest! {
    /// Whatever a client or another server declares, the resolved look is valid here.
    #[test]
    fn any_declared_look_resolves_to_a_valid_one(
        shape in "slim|broad|giant|",
        layers in proptest::collection::btree_map(
            "base|face|hair|cape|",
            "base/default|face/default|hair/short|hair/broad|hair/long|x",
            0..6,
        ),
        colors in proptest::collection::btree_map("skin|hair|cloth|", proptest::num::u8::ANY, 0..4),
        parts in proptest::collection::btree_set("hat/straw|horn|cape|tail[0-9]", 0..12),
    ) {
        let mut def = two_shapes();
        def.parts = with_parts(10).parts;
        let declared = Look { shape, layers, colors, parts };
        let resolved = resolve_look(&def, &declared);
        proptest::prop_assert_eq!(validate_look(&def, &resolved), Ok(()));
        for (category, layer) in &def.shapes[&resolved.shape].body {
            proptest::prop_assert_eq!(resolved.layers.get(category), Some(layer), "the body is worn");
        }
        proptest::prop_assert_eq!(resolve_look(&def, &resolved), resolved, "resolving twice changes nothing");
    }
}

/// Looks travel by names: a name the wire cannot carry is refused where it is declared.
#[test]
fn names_a_look_carries_fit_the_wire() {
    let long = "a".repeat(MAX_LOOK_NAME_BYTES + 1);
    let errors = errors_after(|d| {
        d.categories.push("Cape".into());
        d.channels.push(long.clone());
        d.palettes.insert(long.clone(), vec![grey_ramp()]);
        d.defaults.colors.insert(long.clone(), 0);
    });
    assert_eq!(
        errors,
        [
            ContentError::InvalidLookName {
                at: "categories".into(),
                name: "Cape".into()
            },
            ContentError::InvalidLookName {
                at: "channels".into(),
                name: long.clone()
            },
        ]
    );
    let at_cap = "a".repeat(MAX_LOOK_NAME_BYTES);
    let errors = errors_after(|d| {
        d.categories.push(at_cap.clone());
        d.layers
            .insert("hair/x-y".into(), d.layers["hair/short"].clone());
    });
    assert_eq!(
        errors,
        [ContentError::InvalidLookName {
            at: "layers".into(),
            name: "hair/x-y".into()
        }]
    );
}
