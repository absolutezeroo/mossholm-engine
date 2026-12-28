use game_content::screens::SlotLook;

use super::super::slots::{Shown, SlotContent, draw_stack};
use super::*;
use crate::ui::theme::UiTheme;

fn look(hover: Option<&str>) -> SlotLook {
    SlotLook {
        hover: hover.map(str::to_owned),
        ..SlotLook::default()
    }
}

/// An app with one slot that looks as `look` says.
fn slot(look: SlotLook) -> (App, Entity) {
    let mut app = App::new();
    app.add_observer(highlight);
    let border = BorderColor::all(Color::WHITE);
    let slot = (Node::default(), SlotStyle(look), Hovered::default(), border);
    let slot = app.world_mut().spawn(slot).id();
    (app, slot)
}

fn point(app: &mut App, slot: Entity, over: bool) {
    app.world_mut().entity_mut(slot).insert(Hovered(over));
    app.world_mut().flush();
}

fn highlights(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut found = world.query_filtered::<Entity, With<Highlight>>();
    found.iter(world).collect()
}

/// Draws a stack of five in `slot`, without a picture of its own: an empty handle.
fn fill(app: &mut App, slot: Entity) {
    let icon = Handle::default();
    let shown = Shown {
        name: "thing",
        count: 5,
        icon: Some(&icon),
        left: Some(0.5),
        cooldown: None,
    };
    let (style, theme) = (look(None), UiTheme::default());
    let world = app.world_mut();
    let mut commands = world.commands();
    commands
        .entity(slot)
        .with_children(|slot| draw_stack(slot, &shown, &style, 1.0, &theme));
    world.flush();
}

/// There while the pointer is on the slot, empty or not, once; the pointer goes through it and the border stays.
#[test]
fn the_colour_is_over_the_slot_under_the_pointer_alone() {
    let (mut app, slot) = slot(look(Some("ff000080")));
    assert!(highlights(&mut app).is_empty());
    point(&mut app, slot, true);
    let there = highlights(&mut app);
    let [highlight] = there.as_slice() else {
        panic!("{there:?}");
    };
    let world = app.world();
    assert_eq!(world.get::<Pickable>(*highlight), Some(&Pickable::IGNORE));
    assert_eq!(
        world.get::<ChildOf>(*highlight).map(ChildOf::parent),
        Some(slot)
    );
    let colour = world.get::<BackgroundColor>(*highlight).unwrap().0;
    assert_eq!(colour.to_srgba().to_hex(), "#FF000080");
    assert_eq!(
        world.get::<BorderColor>(slot),
        Some(&BorderColor::all(Color::WHITE))
    );
    // Said again, it is the same one.
    point(&mut app, slot, true);
    assert_eq!(highlights(&mut app), there);
    point(&mut app, slot, false);
    assert!(highlights(&mut app).is_empty());
}

/// Whichever of the two is drawn last: over the picture, under the count and the bar.
#[test]
fn the_count_is_over_the_colour_and_the_picture_under_it() {
    for filled_first in [true, false] {
        let (mut app, slot) = slot(look(Some("ff000080")));
        if filled_first {
            fill(&mut app, slot);
            point(&mut app, slot, true);
        } else {
            point(&mut app, slot, true);
            fill(&mut app, slot);
        }
        let world = app.world_mut();
        let mut drawn =
            world.query_filtered::<(&ZIndex, Has<Text>, &Children), With<SlotContent>>();
        let pictures = drawn.iter(world).filter(|(_, is_text, _)| !is_text);
        let pictures: Vec<i32> = pictures.map(|(index, ..)| index.0).collect();
        assert_eq!(pictures.len(), 1);
        assert!(pictures.iter().all(|index| *index < HOVER.0));
        let mut above = world.query_filtered::<&ZIndex, (With<SlotContent>, Without<Children>)>();
        let above: Vec<i32> = above.iter(world).map(|index| index.0).collect();
        assert_eq!(above.len(), 2, "the count and the bar");
        assert!(above.iter().all(|index| *index > HOVER.0));
    }
}

/// One that lacks something is veiled, whose veil is drawn over all but this.
#[test]
fn a_recipe_shows_the_colour_over_its_veil() {
    let (mut app, slot) = slot(look(Some("ff000080")));
    app.world_mut().entity_mut(slot).insert(RecipeNode(0));
    point(&mut app, slot, true);
    let there = highlights(&mut app);
    let veil = ZIndex::default();
    let index = app.world().get::<ZIndex>(there[0]).unwrap();
    assert!(index.0 > veil.0);
}

#[test]
fn a_look_that_says_no_colour_has_none() {
    let (mut app, slot) = slot(look(None));
    point(&mut app, slot, true);
    assert!(highlights(&mut app).is_empty());
}
