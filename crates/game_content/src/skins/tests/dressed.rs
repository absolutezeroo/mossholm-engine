//! What is worn, over a look.

use super::*;

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

fn worn(layers: &[&str], parts: &[&str], hides: &[&str]) -> WornLook {
    WornLook {
        layers: names(layers),
        parts: names(parts),
        hides: names(hides),
    }
}

/// The fixture with a category over the others, two layers in it, one more for the hair, one for the body, a second
/// shape with a layer of its own, and three parts.
fn wardrobe() -> SkinsDef {
    let mut def = fixture();
    let mut wide = def.shapes["slim"].clone();
    wide.body = [("base".to_owned(), "base/wide".to_owned())].into();
    def.shapes.insert("wide".to_owned(), wide);
    def.categories.push("mod:armor".to_owned());
    for (id, category, shape) in [
        ("mod:iron", "mod:armor", "slim"),
        ("mod:gold", "mod:armor", "slim"),
        ("mod:hood", "hair", "slim"),
        ("mod:skin", "base", "slim"),
        ("mod:iron_wide", "mod:armor", "wide"),
        ("base/wide", "base", "wide"),
    ] {
        let layer = SkinLayer {
            category: category.to_owned(),
            shape: shape.to_owned(),
            image: "assets/skins/a.png".to_owned(),
            codes: Vec::new(),
        };
        def.layers.insert(id.to_owned(), layer);
    }
    let hat = def.parts["hat/straw"].clone();
    let added: [(&str, &str, &[&str]); 3] = [
        ("mod:crest", "head", &[]),
        ("mod:cape", "back", &[]),
        ("mod:mask", "face", &["face"]),
    ];
    for (id, slot, hides) in added {
        let part = GeometryPart {
            slot: slot.to_owned(),
            hides: names(hides),
            ..hat.clone()
        };
        def.parts.insert(id.to_owned(), part);
    }
    def
}

fn layers(dressed: &Dressed) -> Vec<(&str, &str)> {
    (dressed.look.layers.iter())
        .map(|(category, id)| (category.as_str(), id.as_str()))
        .collect()
}

fn parts(dressed: &Dressed) -> Vec<&str> {
    dressed.look.parts.iter().map(String::as_str).collect()
}

#[test]
fn what_is_worn_goes_over_the_look_and_the_first_of_two_is_seen() {
    let def = wardrobe();
    let look = &def.defaults;
    let own = [("base", "base/default"), ("hair", "hair/short")];
    let bare = def.dressed(look, []);
    assert_eq!((layers(&bare), &bare.look), (own.to_vec(), look));
    assert!(bare.hidden.is_empty());

    let (iron, gold) = (worn(&["mod:iron"], &[], &[]), worn(&["mod:gold"], &[], &[]));
    let seen = |dressed: &Dressed| layers(dressed).last().map(|(_, id)| (*id).to_owned());
    assert_eq!(
        layers(&def.dressed(look, [&iron])),
        [own[0], own[1], ("mod:armor", "mod:iron")]
    );
    assert_eq!(
        seen(&def.dressed(look, [&iron, &gold])).as_deref(),
        Some("mod:iron")
    );
    assert_eq!(
        seen(&def.dressed(look, [&gold, &iron])).as_deref(),
        Some("mod:gold")
    );
    // In the place of what the look has there, whose own is untouched.
    let hood = worn(&["mod:hood"], &[], &[]);
    assert_eq!(
        layers(&def.dressed(look, [&hood])),
        [own[0], ("hair", "mod:hood")]
    );
    assert_eq!(def.dressed(look, []).look, *look);
}

#[test]
fn a_part_worn_takes_the_slot_of_the_looks_own() {
    let def = wardrobe();
    let mut look = def.defaults.clone();
    look.parts = ["hat/straw".to_owned(), "mod:cape".to_owned()].into();
    let crest = worn(&[], &["mod:crest"], &[]);
    let dressed = def.dressed(&look, [&crest]);
    assert_eq!(parts(&dressed), ["mod:cape", "mod:crest"]);
    // The hat is not drawn: it hides nothing.
    assert!(dressed.look.layers.contains_key("hair"));
    assert!(dressed.hidden.is_empty());
    // Two items that wear one part have it once.
    assert_eq!(
        parts(&def.dressed(&look, [&crest, &crest])),
        parts(&dressed)
    );
}

#[test]
fn what_is_worn_hides_the_look_and_the_other_things_but_never_the_body() {
    let def = wardrobe();
    let robe = worn(
        &[],
        &["mod:mask"],
        &["hair", "hair_overlay", "mod:armor", "base"],
    );
    let iron = worn(&["mod:iron"], &[], &[]);
    let mut look = def.defaults.clone();
    let face = ("face".to_owned(), "face/default".to_owned());
    look.layers.extend([face]);
    let dressed = def.dressed(&look, [&iron, &robe]);
    assert_eq!(layers(&dressed), [("base", "base/default")]);
    let hidden: Vec<_> = dressed.hidden.iter().map(String::as_str).collect();
    assert_eq!(
        hidden,
        ["base", "face", "hair", "hair_overlay", "mod:armor"]
    );
}

/// The body's own layer stays, what is laid out for another body is not drawn, nor what no pack has.
#[test]
fn what_does_not_fit_the_body_is_passed_over() {
    let def = wardrobe();
    let item = worn(
        &["mod:skin", "mod:iron_wide", "mod:iron", "gone:x"],
        &["gone:y"],
        &["gone:z"],
    );
    let on = |shape: &str| {
        let shape = shape.to_owned();
        let look = Look {
            shape,
            ..def.defaults.clone()
        };
        let look = resolve_look(&def, &look);
        def.dressed(&look, [&item])
    };
    assert_eq!(
        layers(&on("slim")),
        [
            ("base", "base/default"),
            ("hair", "hair/short"),
            ("mod:armor", "mod:iron")
        ]
    );
    assert_eq!(
        layers(&on("wide")),
        [("base", "base/wide"), ("mod:armor", "mod:iron_wide")]
    );
    assert!(parts(&on("slim")).is_empty());
    assert_eq!(
        def.unknown_to(&item),
        [
            "its layer `mod:skin` is of `base`, where the body's own stays",
            "no layer `gone:x`",
            "no part `gone:y`",
            "hides `gone:z`, no category nor overlay"
        ]
    );
    let own = worn(&["mod:hood"], &["mod:mask"], &["hair", "hair_overlay"]);
    assert_eq!(
        def.unknown_to(&own),
        ["its layer `mod:hood` is of `hair`, which it hides"]
    );
    assert_eq!(packs_of(&item).filter(|pack| *pack == "gone").count(), 3);
}

/// Whatever is worn, what is drawn fits a row, and the body and what is worn come before the look's own.
#[test]
fn no_more_is_drawn_than_a_row_holds() {
    let mut def = wardrobe();
    let hat = def.parts["mod:cape"].clone();
    let mut item = worn(&[], &[], &[]);
    for i in 0..20 {
        let (category, id) = (format!("mod:c{i:02}"), format!("mod:l{i:02}"));
        let layer = SkinLayer {
            category: category.clone(),
            ..def.layers["mod:iron"].clone()
        };
        def.categories.push(category);
        def.layers.insert(id.clone(), layer);
        item.layers.push(id.clone());
        let part = GeometryPart {
            slot: format!("s{i}"),
            ..hat.clone()
        };
        def.parts.insert(id.clone(), part);
        item.parts.push(id);
    }
    let mut look = def.defaults.clone();
    look.parts = ["mod:cape".to_owned()].into();
    let dressed = def.dressed(&look, [&item]);
    assert_eq!(dressed.look.layers.len(), MAX_DRAWN_LAYERS);
    assert_eq!(dressed.look.parts.len(), MAX_DRAWN_PARTS);
    assert!(dressed.look.layers.contains_key("base"));
    assert!(!dressed.look.layers.contains_key("hair"));
    assert!(!dressed.look.parts.contains("mod:cape"));
}
