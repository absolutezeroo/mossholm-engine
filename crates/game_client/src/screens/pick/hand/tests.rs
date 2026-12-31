use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::time::{Real, TimeUpdateStrategy};
use bevy::window::WindowResolution;
use game_content::screens::Screen;
use game_content::test_support::shipped;
use game_protocol::{BoundedList, Container, ItemId, SlotAction, SlotChange, UiToClient};

use super::super::super::keys::Keys;
use super::super::super::slots::{EmptySlots, SlotContent, fill_slots};
use super::super::{Dragged, click_slot, keep};
use super::*;
use crate::net::inventory::ScreenRequest;

const STACK: u16 = 9;

fn stack(count: u16) -> WireStack {
    WireStack {
        kind: shipped()
            .items
            .id_of("mossholm_survival:stick")
            .expect("the item"),
        item: ItemId::new(1).expect("not zero"),
        count: NonZeroU16::new(count).expect("not zero"),
        wear: 0,
        mark: 0,
    }
}

/// The open inventory with two slots of its storage, the first holding [`STACK`] things.
struct Bench {
    app: App,
    slots: [Entity; 2],
}

impl Bench {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                50,
            )))
            .insert_resource(Items(shipped().items))
            .init_resource::<InventoryMirror>()
            .init_resource::<Picked>()
            .init_resource::<Dragged>()
            .init_resource::<ItemIcons>()
            .init_resource::<EmptySlots>()
            .init_resource::<UiTheme>()
            .add_message::<ScreenRequest>()
            .add_observer(click_slot)
            .add_systems(Update, (keep, fill_slots, draw, follow).chain());
        let screens = shipped().screens;
        let id = "mossholm_survival:inventory";
        let number = screens.number_of(id).expect("the screen");
        let (_, definition) = screens.get(number).expect("the screen");
        app.world_mut().spawn(ScreenRoot {
            id: id.to_owned(),
            screen: Arc::new(Screen {
                definition: definition.clone(),
                look: None,
            }),
            scale: 1.0,
            room: crate::screens::room::CANVAS,
            source: String::new(),
        });
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(800, 600),
                ..default()
            },
            PrimaryWindow,
        ));
        let slots = [0, 1].map(|index| {
            let node = SlotNode {
                group: "storage".to_owned(),
                index,
            };
            let look = SlotStyle(game_content::screens::SlotLook {
                side: Some(20),
                ..default()
            });
            app.world_mut().spawn((node, look, Node::default())).id()
        });
        let mut bench = Self { app, slots };
        bench.tell(1, true, &[(0, Some(STACK))]);
        bench.app.update();
        bench
    }

    /// The slot of the player's that the storage's slot `index` shows.
    fn number(&mut self, index: usize) -> SlotRef {
        let slot = self.slots[index];
        let world = self.app.world_mut();
        let mut screens = world.query::<&ScreenRoot>();
        let screen = screens.single(world).expect("the screen");
        let node = world.get::<SlotNode>(slot).expect("a slot");
        inventory_slot(screen, node, world.resource()).expect("its number")
    }

    fn tell(&mut self, revision: u32, clear: bool, changes: &[(usize, Option<u16>)]) {
        let changes = (changes.iter())
            .map(|&(index, count)| SlotChange {
                slot: self.number(index).slot,
                stack: count.map(stack),
            })
            .collect();
        let mut mirror = self.app.world_mut().resource_mut::<InventoryMirror>();
        mirror.apply(UiToClient::Slots {
            container: Container::Player,
            revision,
            clear,
            changes: BoundedList::new(changes).expect("few"),
        });
    }

    /// What a click on the slot `index` does, as `click_slot` does it, then a frame.
    fn click(&mut self, index: usize, secondary: bool) -> Option<SlotAction> {
        let slot = self.number(index);
        let world = self.app.world_mut();
        let mut screens = world.query_filtered::<Entity, With<ScreenRoot>>();
        let screen = screens.single(world).expect("the screen");
        let mirror = world.resource::<InventoryMirror>().clone();
        let mut picked = world.resource_mut::<Picked>();
        let current = picked.on(screen);
        let (action, next) = super::super::clicked(&mirror, current, screen, slot, secondary, 1);
        picked.pick = next;
        if let Some(action) = &action {
            picked.ask(&mirror, screen, action);
        }
        self.app.update();
        action
    }

    fn point(&mut self, x: f32, y: f32) {
        let world = self.app.world_mut();
        let mut windows = world.query::<&mut Window>();
        let mut window = windows.single_mut(world).expect("the window");
        window.set_cursor_position(Some(Vec2::new(x, y)));
        self.app.update();
    }

    /// What is written in the first slot, in the second and under the pointer: the end of each is its count.
    fn shown(&mut self) -> [Option<u16>; 3] {
        let world = self.app.world_mut();
        let mut hands = world.query_filtered::<Entity, With<InHand>>();
        let hand = hands.iter(world).next();
        [Some(self.slots[0]), Some(self.slots[1]), hand].map(|node| {
            let world = self.app.world();
            let children = world.get::<Children>(node?)?;
            children.iter().find_map(|child| {
                world.get::<SlotContent>(child)?;
                let text = world.get::<Text>(child)?;
                let count = text.0.lines().nth(1).unwrap_or("1");
                Some(count.parse().expect("a count"))
            })
        })
    }

    fn corner(&mut self) -> (Val, Val) {
        let world = self.app.world_mut();
        let mut hands = world.query_filtered::<&Node, With<InHand>>();
        let node = hands.single(world).expect("a stack in hand");
        (node.left, node.top)
    }
}

#[test]
fn a_picked_stack_leaves_its_slot_and_follows_the_pointer() {
    let mut bench = Bench::new();
    bench.point(100.0, 100.0);
    assert_eq!(bench.shown(), [Some(9), None, None]);
    assert_eq!(bench.click(0, false), None);
    assert_eq!(bench.shown(), [None, None, Some(9)]);
    // By its middle: half of a slot of 20.
    assert_eq!(bench.corner(), (Val::Px(90.0), Val::Px(90.0)));
    bench.point(300.0, 200.0);
    assert_eq!(bench.corner(), (Val::Px(290.0), Val::Px(190.0)));
    // Put back.
    bench.click(0, false);
    assert_eq!(bench.shown(), [Some(9), None, None]);
}

/// Escape does so by the keys, only while they have the pointer.
#[test]
fn escape_puts_back_what_the_keyboard_took() {
    let mut bench = Bench::new();
    bench.app.add_observer(put_back);
    bench.point(100.0, 100.0);
    bench.click(0, false);
    let hand = |bench: &mut Bench| {
        let world = bench.app.world_mut();
        let mut hands = world.query_filtered::<(Entity, Option<&EscapePresses>), With<InHand>>();
        let (hand, presses) = hands.single(world).expect("a stack in hand");
        (hand, presses.copied())
    };
    assert_eq!(hand(&mut bench).1, None);

    let slot = bench.slots[0];
    let mut focus = InputFocus::default();
    focus.set(slot, FocusCause::Navigated);
    bench.app.insert_resource(focus);
    bench.app.insert_resource(Keys::pointing());
    bench.app.update();
    let (entity, presses) = hand(&mut bench);
    assert_eq!(presses, Some(EscapePresses::Hand));
    bench.app.world_mut().trigger(Activate { entity });
    bench.app.update();
    assert_eq!(bench.shown(), [Some(9), None, None]);
}

#[test]
fn half_a_stack_leaves_the_other_half() {
    let mut bench = Bench::new();
    bench.click(0, true);
    assert_eq!(bench.shown(), [Some(4), None, Some(5)]);
}

/// Never shown back in its slot between the click and the answer, nor in two places after it.
#[test]
fn what_is_laid_down_waits_where_it_was_let_go() {
    let mut bench = Bench::new();
    bench.point(100.0, 100.0);
    bench.click(0, false);
    assert!(bench.click(1, false).is_some());
    bench.point(300.0, 200.0);
    assert_eq!(bench.shown(), [None, None, Some(9)]);
    assert_eq!(bench.corner(), (Val::Px(90.0), Val::Px(90.0)));
    bench.tell(2, false, &[(0, None), (1, Some(9))]);
    bench.app.update();
    assert_eq!(bench.shown(), [None, Some(9), None]);
}

#[test]
fn one_laid_down_stays_in_hand_until_the_answer() {
    let mut bench = Bench::new();
    bench.click(0, false);
    bench.click(1, true);
    assert_eq!(bench.shown(), [None, None, Some(9)]);
    bench.tell(2, false, &[(0, Some(8)), (1, Some(1))]);
    bench.app.update();
    assert_eq!(bench.shown(), [None, Some(1), Some(8)]);
}

/// The server sends all again, at the same revision.
#[test]
fn a_refused_stack_goes_back_to_its_slot() {
    let mut bench = Bench::new();
    bench.click(0, false);
    bench.click(1, false);
    bench.tell(1, true, &[(0, Some(9))]);
    bench.app.update();
    assert_eq!(bench.shown(), [Some(9), None, None]);
}

#[test]
fn without_an_answer_it_goes_back_after_a_while() {
    let mut bench = Bench::new();
    bench.click(0, false);
    bench.click(1, false);
    for _ in 0..5 {
        bench.app.update();
    }
    assert_eq!(bench.shown(), [None, None, Some(9)]);
    for _ in 0..10 {
        bench.app.update();
    }
    assert_eq!(bench.shown(), [Some(9), None, None]);
    assert!(bench.app.world().contains_resource::<Time<Real>>());
}

#[test]
fn it_goes_with_its_screen() {
    let mut bench = Bench::new();
    bench.click(0, false);
    let world = bench.app.world_mut();
    let mut screens = world.query_filtered::<Entity, With<ScreenRoot>>();
    let screen = screens.single(world).expect("the screen");
    world.despawn(screen);
    bench.app.update();
    assert_eq!(bench.shown()[2], None);
    assert!(!bench.app.world().resource::<Picked>().is_some());
}
