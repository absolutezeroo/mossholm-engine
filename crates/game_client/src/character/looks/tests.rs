use super::*;

fn row(n: u32) -> LookRow {
    let mut row = [0; super::super::skin::LOOK_WORDS];
    row[0] = n;
    row
}

/// One row per distinct look worn: shared, counted, freed when nobody wears it, reused; the
/// default never takes a row of its own.
#[test]
fn looks_share_rows_and_free_them_when_unworn() {
    let mut table = LookTable::new(row(0));
    assert!(!table.take_dirty());
    assert_eq!(table.acquire(&row(0)), 0, "the default is row 0");
    assert!(!table.take_dirty());
    let a = table.acquire(&row(1));
    assert_eq!(a, 1);
    assert_eq!(
        table.acquire(&row(1)),
        1,
        "a look worn twice shares its row"
    );
    let b = table.acquire(&row(2));
    assert_eq!(b, 2);
    assert!(table.take_dirty());
    table.release(a);
    assert_eq!(table.acquire(&row(3)), 3, "row 1 is still worn once");
    table.release(a);
    assert_eq!(table.acquire(&row(4)), 1, "an unworn row is reused");
    assert_eq!(table.rows().len(), 4);
    assert_eq!(table.rows().get(1), Some(&row(4)));
    table.release(0);
    table.release(0);
    assert_eq!(table.acquire(&row(0)), 0, "the default is never freed");
}

/// A look worn again by the same character (acquired before the old one is given back) keeps
/// its row and its count.
#[test]
fn a_look_worn_again_keeps_its_row() {
    let mut table = LookTable::new(row(0));
    let first = table.acquire(&row(5));
    let again = table.acquire(&row(5));
    table.release(first);
    assert_eq!(again, first);
    table.release(again);
    assert_eq!(table.acquire(&row(6)), first, "freed once nobody wears it");
}

#[test]
fn the_buffer_holds_a_power_of_two_of_rows() {
    let rows = vec![row(0); 3];
    assert_eq!(
        buffer_bytes(&rows).len(),
        FIRST_CAPACITY * size_of::<LookRow>()
    );
    let rows = vec![row(0); FIRST_CAPACITY + 1];
    assert_eq!(
        buffer_bytes(&rows).len(),
        2 * FIRST_CAPACITY * size_of::<LookRow>()
    );
}

/// The settings over the game's defaults: what they name replaces, the rest stays, the body
/// aside.
#[test]
fn the_declared_look_is_the_defaults_with_the_settings_over_them() {
    let content = crate::content::default_content_dir();
    let def = crate::content::load_player_characters(&content)
        .expect("the shipped player character")
        .first
        .def;
    let settings = AppearanceSettings {
        shape: String::new(),
        layers: [("hair".to_owned(), "hair/long".to_owned())].into(),
        colors: [("hair".to_owned(), 2)].into(),
        ..AppearanceSettings::default()
    };
    let look = declared_look(&def, &settings);
    assert_eq!(look.shape, def.defaults.shape);
    assert_eq!(
        look.layers.get("hair").map(String::as_str),
        Some("hair/long")
    );
    assert_eq!(look.layers.get("torso"), def.defaults.layers.get("torso"));
    assert_eq!(look.colors.get("hair"), Some(&2));
    assert_eq!(look.colors.get("skin"), def.defaults.colors.get("skin"));
    // Without settings: the defaults, but the body, which no look declares (each server puts
    // its own); resolved here, the defaults exactly.
    let mut defaults_but_the_body = def.defaults.clone();
    let body = &def.shapes[&def.defaults.shape].body;
    defaults_but_the_body
        .layers
        .retain(|category, _| !body.contains_key(category));
    let declared = declared_look(&def, &AppearanceSettings::default());
    assert_eq!(declared, defaults_but_the_body);
    assert_eq!(
        game_content::skins::resolve_look(&def, &declared),
        def.defaults
    );
}

#[test]
fn the_settings_refuse_what_the_wire_cannot_carry() {
    assert!(ShapeName.check(&String::new()).is_ok());
    assert!(ShapeName.check(&"slim".to_owned()).is_ok());
    assert!(ShapeName.check(&"Slim".to_owned()).is_err());
    let layers = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    };
    assert!(
        LayerChoices
            .check(&layers(&[("hair", "hair/long")]))
            .is_ok()
    );
    assert!(LayerChoices.check(&layers(&[("hair", "")])).is_err());
    let many: BTreeMap<String, String> = (0..=MAX_LOOK_LAYERS)
        .map(|i| (format!("c{i}"), "x".to_owned()))
        .collect();
    assert!(LayerChoices.check(&many).is_err());
    let colors: BTreeMap<String, u8> = (0..=MAX_LOOK_COLORS)
        .map(|i| (format!("c{i}"), 0))
        .collect();
    assert!(ColorChoices.check(&colors).is_err());
    assert!(ColorChoices.check(&[("a b".to_owned(), 0)].into()).is_err());
}

/// The settings' parts, known here or not, and the game's own in the slots they leave.
#[test]
fn the_declared_parts_are_the_settings_over_the_defaults() {
    let content = crate::content::default_content_dir();
    let mut def = crate::content::load_player_characters(&content)
        .expect("the shipped player character")
        .first
        .def;
    let mut add = |id: &str, slot: &str, own: bool| {
        let part = game_content::skins::GeometryPart {
            slot: slot.to_owned(),
            model: "assets/models/part.glb".to_owned(),
            attach: "back_slot".to_owned(),
            hides: Vec::new(),
            plays: BTreeMap::new(),
            particles: Vec::new(),
            sounds: Vec::new(),
        };
        def.parts.insert(id.to_owned(), part);
        if own {
            def.defaults.parts.insert(id.to_owned());
        }
    };
    add("cape", "back", true);
    add("tail", "tail", true);
    add("mod:wings", "back", false);
    let declared = |parts: &[&str]| {
        let settings = AppearanceSettings {
            parts: parts.iter().map(|&part| part.to_owned()).collect(),
            ..AppearanceSettings::default()
        };
        let look = declared_look(&def, &settings);
        assert!(game_sim::appearance_of(&look).is_some(), "it fits the wire");
        look.parts.into_iter().collect::<Vec<_>>()
    };
    assert_eq!(declared(&[]), ["cape", "tail"]);
    assert_eq!(declared(&["mod:wings"]), ["mod:wings", "tail"]);
    assert_eq!(
        declared(&["elsewhere:horn"]),
        ["cape", "elsewhere:horn", "tail"]
    );
    let many: Vec<_> = (0..MAX_LOOK_PARTS).map(|i| format!("p{i}")).collect();
    let many: Vec<_> = many.iter().map(String::as_str).collect();
    assert_eq!(declared(&many), many);
    let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    assert!(PartNames.check(&names(&many)).is_ok());
    assert!(
        PartNames
            .check(&names(&[&many[..], &["more"]].concat()))
            .is_err()
    );
    assert!(PartNames.check(&names(&["My Wings"])).is_err());
}

/// A look made for another game may name more categories than the wire carries once this
/// game's defaults are added: this game's categories come first (the settings' choice, then the
/// defaults but the body, which no look declares), the foreign ones fill what is left.
#[test]
fn the_declared_look_stays_within_the_wires_caps() {
    let content = crate::content::default_content_dir();
    let def = crate::content::load_player_characters(&content)
        .expect("the shipped player character")
        .first
        .def;
    let settings = AppearanceSettings {
        shape: String::new(),
        layers: (0..MAX_LOOK_LAYERS - 1)
            .map(|i| (format!("other_{i}"), format!("other/{i}")))
            .chain([("hair".to_owned(), "hair/long".to_owned())])
            .collect(),
        colors: (0..MAX_LOOK_COLORS)
            .map(|i| (format!("other_{i}"), 1))
            .collect(),
        ..AppearanceSettings::default()
    };
    let look = declared_look(&def, &settings);
    assert_eq!(look.layers.len(), MAX_LOOK_LAYERS);
    assert_eq!(look.colors.len(), MAX_LOOK_COLORS);
    let body = &def.shapes[&def.defaults.shape].body;
    for (category, layer) in &def.defaults.layers {
        if body.contains_key(category) {
            assert!(
                !look.layers.contains_key(category),
                "the body is not declared"
            );
        } else if let Some(chosen) = settings.layers.get(category) {
            assert_eq!(look.layers.get(category), Some(chosen), "the choice kept");
        } else {
            assert_eq!(look.layers.get(category), Some(layer), "the default kept");
        }
    }
    assert!(
        look.layers
            .iter()
            .all(|(k, v)| def.categories.contains(k) || settings.layers.get(k) == Some(v)),
        "the room left holds the settings' own foreign choices"
    );
    assert!(game_sim::appearance_of(&look).is_some(), "it fits the wire");
}

/// An old profile fills the wire budget with categories from another pack.
/// The shipped body should still have its base after both resolutions.
#[test]
fn a_profile_from_another_pack_keeps_the_body_visible() {
    let content = crate::content::default_content_dir();
    let def = crate::content::load_player_characters(&content)
        .expect("the shipped player character")
        .first
        .def;
    let settings = AppearanceSettings {
        layers: (0..MAX_LOOK_LAYERS)
            .map(|i| (format!("former_{i}"), format!("former/{i}")))
            .collect(),
        ..Default::default()
    };
    let look = declared_look(&def, &settings);
    let declared = game_sim::appearance_of(&look).expect("a bounded declaration");
    let remote = game_sim::resolve_appearance(&def, &declared).expect("server resolution");
    let local = game_content::skins::resolve_look(&def, &game_sim::look_of(&remote));
    assert!(local.layers.contains_key("base"), "body has no base layer");
}

/// What the packs say of the apple when it is worn, in place of what they said before.
fn worn_as(look: &str) -> ItemLooks {
    let pack = r#"(id: "mossholm_survival", version: "0.1.0", api_version: 1)"#;
    let manifest = game_content::pack::parse_manifest(pack).unwrap();
    let looks =
        game_content::item_looks::load_item_looks(&[game_content::item_looks::ItemLookPack {
            dir: "content/mossholm_survival",
            manifest: &manifest,
            files: &[("apple.ron", look)],
        }]);
    ItemLooks(crate::content::ItemsInHand {
        looks: looks.unwrap(),
        ..Default::default()
    })
}

/// Put on, an item is seen over the look; taken off, the look is as before, its row given back. The packs' files
/// read again change who wears it.
#[test]
fn what_a_player_wears_is_seen_over_its_look() {
    use super::super::skin::{LAYERS_AT, SkinData};

    let content = crate::content::default_content_dir();
    let mut skins = crate::content::load_player_characters(&content)
        .expect("the shipped player character")
        .first;
    let hat = game_content::skins::GeometryPart {
        slot: "head".to_owned(),
        model: "assets/models/hat.glb".to_owned(),
        attach: "head_slot".to_owned(),
        hides: Vec::new(),
        plays: BTreeMap::new(),
        particles: Vec::new(),
        sounds: Vec::new(),
    };
    skins.def.parts.insert("hat".to_owned(), hat);
    let shape = skins.def.defaults.shape.clone();
    let data = SkinData::build(&skins.def, &shape, &skins.images).unwrap();
    let layer = |id: &str| data.layer_ids.iter().position(|known| known == id).unwrap() as u32;
    let (short, long) = (layer("hair/short"), layer("hair/long"));
    let default = data.look_row(&skins.def, &skins.def.defaults).unwrap();

    let items = game_content::test_support::shipped().items;
    let apple = items.id_of("mossholm_survival:apple").unwrap();
    let mut app = App::new();
    app.insert_resource(Items(items))
        .insert_resource(worn_as(
            r#"(worn: (layers: ["hair/long"], parts: ["hat"], hides: ["torso", "head_overlay"]))"#,
        ))
        .insert_resource(PlayerSkins(skins))
        .insert_resource(SkinLooks {
            materials: Vec::new(),
            buffer: Handle::default(),
            bodies: [(shape, data)].into(),
            table: LookTable::new(default),
        })
        .add_systems(Update, wear_looks)
        .add_observer(release_look);
    let player = app.world_mut().spawn(Character).id();
    let wear = |app: &mut App, items: &[(ItemTypeId, bool)]| {
        let worn = PlayerWorn::of(items.iter().copied());
        app.world_mut().entity_mut(player).insert(worn);
        app.update();
    };
    // Its row, the layers in it, and what its model wears.
    let seen = |app: &App| {
        let world = app.world();
        let slot = world.get::<LookSlot>(player).unwrap().0;
        let row = world.resource::<SkinLooks>().table.rows()[usize::from(slot)];
        let layers = row[LAYERS_AT..LAYERS_AT + row[0] as usize].to_vec();
        (slot, layers, world.get::<Worn>(player).unwrap().clone())
    };
    app.update();
    let (slot, own, bare) = seen(&app);
    assert_eq!(slot, 0);
    assert!(own.contains(&short) && bare.parts.is_empty());

    wear(&mut app, &[(apple, false)]);
    let (slot, layers, worn) = seen(&app);
    assert_eq!(slot, 1);
    assert!(layers.contains(&long) && !layers.contains(&short));
    assert_eq!(layers.len(), own.len() - 1, "the shirt is hidden");
    assert!(worn.parts.contains("hat"));
    assert!(worn.overlays_hidden.contains("head_overlay"));

    app.insert_resource(worn_as(r#"(worn: (parts: ["hat"]))"#));
    app.update();
    let (slot, layers, worn) = seen(&app);
    assert_eq!((slot, layers), (0, own.clone()));
    assert!(worn.parts.contains("hat"));

    // Improved, it is seen as its file says of that, in place of the rest; as any other without.
    wear(&mut app, &[(apple, true)]);
    assert!(seen(&app).2.parts.contains("hat"));
    app.insert_resource(worn_as(r#"(worn: (parts: ["hat"]), worn_improved: ())"#));
    app.update();
    assert_eq!(seen(&app), (0, own.clone(), bare.clone()));

    // Another of the world's items, which no pack here draws, and a number of none.
    wear(
        &mut app,
        &[(ItemTypeId(0), false), (ItemTypeId(u16::MAX), true)],
    );
    assert_eq!(seen(&app), (0, own, bare));
}
