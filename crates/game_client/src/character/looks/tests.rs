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

/// The settings over the game's defaults: what they name replaces, the rest stays.
#[test]
fn the_declared_look_is_the_defaults_with_the_settings_over_them() {
    let content = crate::content::default_content_dir();
    let def = crate::content::load_player_character(&content)
        .expect("the shipped player character")
        .def;
    let settings = AppearanceSettings {
        shape: String::new(),
        layers: [("hair".to_owned(), "hair/long".to_owned())].into(),
        colors: [("hair".to_owned(), 2)].into(),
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
    assert_eq!(
        declared_look(&def, &AppearanceSettings::default()),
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

/// A look made for another game may name more categories than the wire carries once this
/// game's defaults are added: the settings' choices are kept, the defaults fill what is left.
#[test]
fn the_declared_look_stays_within_the_wires_caps() {
    let content = crate::content::default_content_dir();
    let def = crate::content::load_player_character(&content)
        .expect("the shipped player character")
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
    };
    let look = declared_look(&def, &settings);
    assert_eq!(look.layers.len(), MAX_LOOK_LAYERS);
    assert_eq!(look.colors.len(), MAX_LOOK_COLORS);
    assert!(
        settings
            .layers
            .iter()
            .all(|(k, v)| look.layers.get(k) == Some(v))
    );
    assert!(game_sim::appearance_of(&look).is_some(), "it fits the wire");
}
