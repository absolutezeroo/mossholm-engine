//! What is listed, what the wheel, the words and the tabs change, and what a click asks for.

use std::sync::Arc;

use game_content::pack::parse_manifest;
use game_content::screens::{Screen, ScreenPack, load_screens};
use game_content::test_support::shipped;

use super::*;

const LOOK: &str = r#"(root: (kind: Panel, children: [
    (kind: CatalogueTabs(columns: 1, rows: 2)),
    (kind: CatalogueSearch(), layout: (width: Px(60), height: Px(12))),
    (kind: Catalogue(columns: 3, rows: 2)),
    (kind: Discard()),
]))"#;

fn screen() -> ScreenRoot {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#);
    let mut screens = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest.unwrap(),
        definitions: &[("bag.ron", r#"(slots: [(name: "own", count: 9)])"#)],
        looks: &[("bag.ron", LOOK)],
        textures: &[],
    }])
    .unwrap();
    ScreenRoot {
        id: "ns:bag".to_owned(),
        screen: Arc::<Screen>::new(screens.remove("ns:bag").unwrap()),
        scale: 1.0,
        room: crate::screens::room::CANVAS,
        source: String::new(),
    }
}

struct Open {
    app: App,
    root: Entity,
    field: Entity,
    list: Entity,
    strip: Entity,
}

impl Open {
    /// The packs' own tabs, over the shipped items.
    fn new() -> Self {
        let mut app = App::new();
        let content = crate::content::default_content_dir();
        let tabs = crate::content::load_catalogue(&content, None).unwrap();
        app.insert_resource(Items(shipped().items))
            .insert_resource(files::CatalogueTabs(tabs))
            .init_resource::<Texts>()
            .init_resource::<Listing>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .add_systems(Update, follow);
        let world = app.world_mut();
        let root = world.spawn(screen()).id();
        let list = world.spawn((CatalogueNode, Hovered(true))).id();
        let strip = world.spawn((TabsNode, Hovered(false))).id();
        let field = world.spawn((FindField, EditableText::new(""))).id();
        app.update();
        Self {
            app,
            root,
            field,
            list,
            strip,
        }
    }

    fn listing(&self) -> &Listing {
        self.app.world().resource::<Listing>()
    }

    /// The paths of the items in the first places.
    fn seen(&self) -> Vec<String> {
        let items = shipped().items;
        (0..6)
            .map_while(|place| self.listing().at(&ItemNode(place)))
            .map(|item| {
                let name = &items.get(item).unwrap().name;
                name.split_once(':').unwrap().1.to_owned()
            })
            .collect()
    }

    fn type_in(&mut self, words: &str) {
        let world = self.app.world_mut();
        world
            .entity_mut(self.field)
            .insert(EditableText::new(words));
        self.app.update();
    }

    fn wheel(&mut self, lines: f32) {
        self.app.insert_resource(AccumulatedMouseScroll {
            delta: Vec2::new(0.0, lines),
            ..default()
        });
        self.app.update();
        self.app.insert_resource(AccumulatedMouseScroll::default());
    }
}

/// Words find the items of every tab, those that begin so first, once each.
#[test]
fn words_find_what_is_in_any_tab() {
    let mut open = Open::new();
    let tab = open.seen();
    assert!(!tab.is_empty());
    open.type_in("BIRCH log");
    assert_eq!(open.seen(), ["birch_log", "birch_log_slab"]);
    // In two tabs.
    open.type_in("chest");
    assert_eq!(open.seen(), ["chest"]);
    open.type_in("ice");
    assert_eq!(open.seen()[0], "ice");
    // Hidden by its pack.
    open.type_in("birch branch");
    assert!(open.seen().is_empty());
    open.type_in(" ");
    assert_eq!(open.seen(), tab);
}

/// The wheel goes through what is under the pointer, the items or the tabs.
#[test]
fn the_wheel_goes_through_the_items_or_the_tabs() {
    let mut open = Open::new();
    let top = open.seen();
    open.wheel(-1.0);
    assert_eq!(open.seen()[..3], top[3..]);
    assert_eq!(open.listing().tab_at(&CatalogueTab(0)).unwrap().0, 0);
    let world = open.app.world_mut();
    world.entity_mut(open.list).insert(Hovered(false));
    world.entity_mut(open.strip).insert(Hovered(true));
    open.wheel(-1.0);
    assert_eq!(open.listing().tab_at(&CatalogueTab(0)).unwrap().0, 1);
    assert_eq!(open.seen()[..3], top[3..]);
}

/// The tab stays from one opening to the next, not what was typed.
#[test]
fn the_tab_is_found_again() {
    let mut open = Open::new();
    let first = open.seen();
    let mut listing = open.app.world_mut().resource_mut::<Listing>();
    listing.typed = "ice".to_owned();
    listing.show(1);
    open.app.update();
    let second = open.seen();
    assert_ne!(first, second);
    open.type_in("chest");
    let world = open.app.world_mut();
    world.despawn(open.root);
    world.entity_mut(open.field).insert(EditableText::new(""));
    open.app.update();
    assert!(open.listing().screen.is_none() && open.listing().listed.is_empty());
    open.app.world_mut().spawn(screen());
    open.app.update();
    assert_eq!(open.seen(), second);
}

#[test]
fn one_is_asked_for_or_a_full_stack() {
    let items = shipped().items;
    let of = |name: &str| items.id_of(&format!("mossholm_survival:{name}")).unwrap();
    let counted = |name, full| match take(&items, of(name), full, None, 3) {
        Some(SlotAction::Take {
            item,
            count,
            to: None,
            revision: 3,
        }) if item == of(name) => count.get(),
        other => panic!("{other:?}"),
    };
    let most = items.get(of("stick")).unwrap().max_stack;
    assert!(most > 1);
    assert_eq!((counted("stick", false), counted("stick", true)), (1, most));
    assert_eq!(counted("wooden_pickaxe", true), 1);
    assert_eq!(take(&items, ItemTypeId(u16::MAX), false, None, 3), None);
}

/// The names of the shipped tabs are in the pack's words.
#[test]
fn a_tab_is_named_by_its_pack() {
    let tab = |name: Option<&str>| ShownTab {
        name: name.map(str::to_owned),
        icon: ItemTypeId(0),
        items: vec![ItemTypeId(0)],
    };
    let texts = Texts::default();
    // Without words, those of its file's name.
    assert_eq!(tab_name(&texts, &tab(Some("ns:old_lamps"))), "Old lamps");
    assert_eq!(tab_name(&texts, &tab(None)), "Everything else");
}
