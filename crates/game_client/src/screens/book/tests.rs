use std::num::NonZeroU16;
use std::sync::Arc;

use game_content::pack::parse_manifest;
use game_content::recipes::Ingredient;
use game_content::screens::{Screen, ScreenPack, load_screens};
use game_content::test_support::{shipped, shipped_recipes};
use game_protocol::{FIRST_GRID_SLOT, ItemId, WireStack};

use super::super::made;
use super::*;

const DEFINITION: &str = r#"(
    slots: [(name: "laid", count: 4, from: Grid, columns: 2, makes: ["mossholm_survival:crafting"])],
)"#;
const LOOK: &str = r#"(root: (kind: Panel, children: [
    (kind: SlotGrid(group: "laid", columns: 2)),
    (kind: RecipeTabs(columns: 5)),
    (kind: RecipeSearch(), layout: (width: Px(60), height: Px(12))),
    (kind: Recipes(columns: 3, rows: 2)),
]))"#;

fn screen() -> ScreenRoot {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#);
    let mut screens = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest.unwrap(),
        definitions: &[("hand.ron", DEFINITION)],
        looks: &[("hand.ron", LOOK)],
        textures: &[],
    }])
    .unwrap();
    ScreenRoot {
        id: "ns:hand".to_owned(),
        screen: Arc::<Screen>::new(screens.remove("ns:hand").unwrap()),
        scale: 1.0,
        room: crate::screens::room::CANVAS,
        source: String::new(),
    }
}

fn kind(name: &str) -> ItemTypeId {
    let id = shipped().items.id_of(&format!("mossholm_survival:{name}"));
    id.unwrap()
}

/// So many of each in the slots from `first`.
fn holding(first: u16, stacks: &[(&str, u16)]) -> InventoryMirror {
    let stacks = (first..).zip(stacks).map(|(slot, &(name, count))| {
        let stack = WireStack {
            kind: kind(name),
            item: ItemId::new(u64::from(slot) + 1).unwrap(),
            count: NonZeroU16::new(count).unwrap(),
            wear: 0,
            mark: 0,
        };
        (slot, stack)
    });
    InventoryMirror::with(1, stacks)
}

struct Open {
    app: App,
    field: Entity,
    list: Entity,
}

impl Open {
    fn new(mirror: InventoryMirror) -> Self {
        let mut app = App::new();
        app.insert_resource(Items(shipped().items))
            .insert_resource(Recipes(shipped_recipes()))
            .insert_resource(mirror)
            .init_resource::<Texts>()
            .init_resource::<Book>()
            .init_resource::<MadeNow>()
            .init_resource::<super::super::pick::Picked>()
            .init_resource::<WantedIcons>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .add_message::<ScreenRequest>()
            .add_systems(Update, (made::follow, follow).chain());
        app.world_mut().spawn(screen());
        let veil = Color::BLACK;
        let world = app.world_mut();
        let list = world.spawn((RecipesNode { veil }, Hovered(true))).id();
        let field = world.spawn((SearchField, EditableText::new(""))).id();
        app.update();
        Self { app, field, list }
    }

    fn book(&self) -> &Book {
        self.app.world().resource::<Book>()
    }

    /// The paths of the things in the first places.
    fn seen(&self) -> Vec<String> {
        let items = shipped().items;
        let places = (0..6).map_while(|place| self.book().at(&RecipeNode(place)));
        places
            .map(|entry| {
                let name = &items.get(entry.item).unwrap().name;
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

/// What the player can make comes first, and stays where it is while it is being made.
#[test]
fn what_the_player_can_pay_for_comes_first() {
    let mut open = Open::new(holding(0, &[("birch_planks", 4)]));
    let first = open.seen();
    for made in ["stick", "workbench"] {
        assert!(first.iter().any(|seen| seen == made), "{made}: {first:?}");
    }
    assert!(!first.contains(&"wooden_pickaxe".to_owned()), "{first:?}");
    open.app.insert_resource(InventoryMirror::default());
    open.app.update();
    assert_eq!(open.seen(), first);
}

/// A recipe too large for the grid is not in its book.
#[test]
fn only_what_the_grid_makes_is_listed() {
    let open = Open::new(InventoryMirror::default());
    let recipes = shipped_recipes();
    let entries = open.book().entries.iter();
    let listed: Vec<_> = (entries.enumerate())
        .filter(|(_, entry)| entry.elsewhere.is_none())
        .collect();
    assert!(!listed.is_empty());
    assert_eq!(open.book().listed.len(), listed.len());
    assert!(listed.iter().all(|(_, entry)| {
        let recipe = recipes.get(entry.recipe).unwrap();
        recipe.places_in(2, 4).is_some()
    }));
}

/// What is typed finds what other places make too, after the rest, with the name of the place.
#[test]
fn what_other_places_make_is_found_by_its_name() {
    let mut open = Open::new(InventoryMirror::default());
    assert!(!open.seen().contains(&"chest".to_owned()));
    open.type_in("chest");
    assert_eq!(open.seen(), ["chest"]);
    let place = |open: &Open| open.book().at(&RecipeNode(0)).unwrap().elsewhere.clone();
    assert_eq!(place(&open), Some("Workbench".to_owned()));
    // What mends it is made here, and comes before the tool itself.
    open.type_in("wooden pickaxe");
    assert_eq!(open.seen(), ["wooden_pickaxe", "wooden_pickaxe"]);
    assert_eq!(place(&open), None);
    open.type_in("charcoal");
    assert_eq!(open.seen(), ["charcoal"]);
    assert_eq!(place(&open), Some("Furnace".to_owned()));
    open.type_in(" ");
    let mut listed = open.book().listed.iter();
    assert!(listed.all(|&place| open.book().entries[place].elsewhere.is_none()));
}

/// Two recipes that one grid fits: the one that is not made says which is.
#[test]
fn a_recipe_says_what_is_made_in_its_place() {
    let (recipes, items) = (shipped_recipes(), shipped().items);
    let screen = screen();
    let grid = screen.screen.definition.grid().unwrap();
    let mut all = recipes.recipes().to_vec();
    let bench = "mossholm_survival:workbench";
    let mut again = all
        .iter()
        .find(|recipe| recipe.name == bench)
        .unwrap()
        .clone();
    again.name.push_str("_again");
    all.push(again.clone());
    all.sort_by(|a, b| a.name.cmp(&b.name));
    let recipes = RecipeTable::new(recipes.kinds().to_vec(), all, &items).unwrap();
    let number = |name: &str| {
        let place = recipes
            .recipes()
            .iter()
            .position(|recipe| recipe.name == name);
        u16::try_from(place.unwrap()).unwrap()
    };
    let picks = Held::default().picks(&again, size(grid));
    let instead = |of| made_instead(of, &picks, grid, &recipes, &items);
    assert_eq!(instead(number(&again.name)), Some(number(bench)));
    assert_eq!(instead(number(bench)), None);
}

/// A tool with no use left is told as such, and serves nothing that wears it.
#[test]
fn a_worn_out_tool_is_no_tool() {
    let items = shipped().items;
    let tool = kind("wooden_pickaxe");
    let uses = items.get(tool).unwrap().uses().unwrap();
    let mut recipe = shipped_recipes().recipes()[0].clone();
    recipe.shape = None;
    recipe.ingredients = vec![Ingredient {
        items: vec![tool],
        count: 1,
        wears: 1,
        leaves: None,
        keeps_data: false,
        mends: 0,
        improves: None,
    }];
    let lacks = |stack: Option<u16>| {
        let mirror = stack.map(|wear| {
            let held = holding(0, &[("wooden_pickaxe", 1)]);
            let mut stack = *held.get(0).unwrap();
            stack.wear = wear;
            InventoryMirror::with(1, [(0, stack)])
        });
        Held::of(mirror.as_ref(), &items).picks(&recipe, (2, 4))[0].lacks
    };
    assert_eq!(lacks(Some(uses - 1)), None);
    assert_eq!(lacks(Some(uses)), Some(Lack::Worn));
    assert_eq!(lacks(None), Some(Lack::Some));
    // Taken itself, it serves however worn it is.
    recipe.ingredients[0].wears = 0;
    let mut stack = *holding(0, &[("wooden_pickaxe", 1)]).get(0).unwrap();
    stack.wear = uses;
    let mirror = InventoryMirror::with(1, [(0, stack)]);
    assert!(Held::of(Some(&mirror), &items).pays(&recipe, (2, 4)));
}

/// To be mended, it must have lost some of its uses, and may have lost them all.
#[test]
fn only_a_worn_tool_is_laid_to_be_mended() {
    let (recipes, items) = (shipped_recipes(), shipped().items);
    let mended = "mossholm_survival:wooden_pickaxe_mended";
    let mut all = recipes.recipes().iter();
    let recipe = all.find(|recipe| recipe.name == mended).unwrap();
    let uses = items.get(kind("wooden_pickaxe")).unwrap().uses().unwrap();
    let lacks = |wear: Option<u16>| {
        let mirror = wear.map(|wear| {
            let mut stack = *holding(0, &[("wooden_pickaxe", 1)]).get(0).unwrap();
            stack.wear = wear;
            InventoryMirror::with(1, [(0, stack)])
        });
        let picks = Held::of(mirror.as_ref(), &items).picks(recipe, (2, 4));
        let tool = picks
            .iter()
            .find(|pick| pick.item == kind("wooden_pickaxe"));
        tool.unwrap().lacks
    };
    assert_eq!(lacks(None), Some(Lack::Some));
    assert_eq!(lacks(Some(0)), Some(Lack::Whole));
    assert_eq!(lacks(Some(1)), None);
    assert_eq!(lacks(Some(uses)), None);
}

#[test]
fn words_and_tabs_choose_what_is_listed() {
    let mut open = Open::new(InventoryMirror::default());
    let all = open.book().listed.len();
    open.type_in("BENCH work");
    assert_eq!(open.seen(), ["workbench"]);
    open.type_in("no such thing");
    assert!(open.seen().is_empty());
    open.type_in("");
    assert_eq!(open.book().listed.len(), all);

    let groups: Vec<_> = open.book().tabs.iter().map(|tab| &tab.group).collect();
    assert_eq!(groups.first(), Some(&&None));
    assert!(groups.len() > 1, "{groups:?}");
    let mut book = open.app.world_mut().resource_mut::<Book>();
    book.tab = 1;
    book.stale = true;
    open.app.update();
    let listed = open.book().listed.len();
    assert!(listed > 0 && listed < all, "{listed} of {all}");
}

/// The wheel goes one row at a time, and stops at both ends.
#[test]
fn the_wheel_goes_through_the_rows() {
    let mut open = Open::new(InventoryMirror::default());
    let (_, last) = open.book().shelf.rows(open.book().listed.len());
    assert!(last > 1);
    let top = open.seen();
    open.wheel(1.0);
    assert_eq!(open.book().shelf.first, 0);
    open.wheel(-0.5);
    assert_eq!(open.book().shelf.first, 0);
    open.wheel(-0.5);
    assert_eq!(open.book().shelf.first, 1);
    assert_eq!(open.seen()[..3], top[3..]);
    for _ in 0..=last {
        open.wheel(-16.0);
    }
    assert_eq!(open.book().shelf.first, last);
    // Nothing moves with the pointer elsewhere.
    let world = open.app.world_mut();
    world.entity_mut(open.list).insert(Hovered(false));
    open.wheel(1.0);
    assert_eq!(open.book().shelf.first, last);
}

/// The book of a screen that is gone is forgotten, what was typed too.
#[test]
fn a_closed_screen_leaves_nothing() {
    let mut open = Open::new(InventoryMirror::default());
    open.type_in("stick");
    let world = open.app.world_mut();
    let mut screens = world.query_filtered::<Entity, With<ScreenRoot>>();
    let root = screens.single(world).unwrap();
    world.despawn(root);
    open.app.update();
    let book = open.book();
    assert!(book.screen.is_none() && book.entries.is_empty() && book.typed.is_empty());
}

/// Two places never count on the same item, and one that the player has not is shown as the first it accepts.
#[test]
fn each_place_has_items_of_its_own() {
    let recipes = shipped_recipes();
    let named = |name: &str| {
        let mut all = recipes.recipes().iter();
        all.find(|recipe| recipe.name == format!("mossholm_survival:{name}"))
            .unwrap()
    };
    let grid = (2, 4);
    let items = shipped().items;
    let held = |stacks: &[(&str, u16)]| Held::of(Some(&holding(0, stacks)), &items);
    let bench = named("workbench");
    assert!(held(&[("birch_planks", 4)]).pays(bench, grid));
    assert!(held(&[("birch_planks", 2), ("oak_planks", 2)]).pays(bench, grid));
    let three = held(&[("birch_planks", 3)]);
    assert!(!three.pays(bench, grid));
    let picks = three.picks(bench, grid);
    assert_eq!(picks.iter().filter(|pick| pick.lacks.is_none()).count(), 3);
    assert_eq!(picks.len(), 4);
    // What lies in the grid is the player's too.
    let laid = holding(FIRST_GRID_SLOT, &[("birch_planks", 4)]);
    assert!(Held::of(Some(&laid), &items).pays(bench, grid));
}
