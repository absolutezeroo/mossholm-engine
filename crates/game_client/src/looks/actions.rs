//! What may be done with an item of a list, in a list that opens beside its button: the `Actions` of a look. Its popup is
//! built as it opens, by the menu it is of ([`open`]), for it alone knows what each action does now; so nothing hidden waits in every
//! row, and what is disabled is by the item as it is then.
//!
//! - **Three ways to open it**, one place where it is: its button, a right click anywhere on the row, and the Menu key (or Shift
//!   and F10) with the keyboard in the row.
//! - A right click there opens them and does nothing else, on a button of the row either.
//! - Up, Down, Home, End, Page Up and Page Down go through its buttons, a letter to the next that begins with it. Tab and Escape close
//!   it, a button used too, whose action comes after: a question it asks then covers the list as any.
//!
//! Where it goes and what else closes it are [`crate::ui::popup`]'s.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::FocusedInput;
use bevy::picking::events::{PointerClick, PointerPress};
use bevy::picking::pointer::PointerButton;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Activate;

use super::choices::{Beside, box_of, spawn_popup};
use super::*;
use crate::ui::choice;
use crate::ui::popup::{self, Over};

/// On the button that opens the actions of this entity.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct Opens(pub Entity);

/// The actions of an item, on their own node.
#[derive(Component, Clone)]
pub(crate) struct ItemActions {
    /// The item's id, and its place in what the menu lists.
    pub id: String,
    pub at: usize,
    /// The `Popup` of the look.
    popup: Arc<Element>,
}

/// On the actions that are to open: their menu builds them in this frame.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Opening;

/// On the shield of open actions.
#[derive(Component)]
struct Opened;

impl Builder<'_> {
    /// The `Actions` `element`, of the item it is in.
    pub(super) fn actions(
        &mut self,
        parent: &mut ChildSpawnerCommands<'_>,
        element: &Element,
        node: Node,
        within: Within<'_>,
    ) {
        let is_popup = |child: &&Element| child.kind == ElementKind::Popup;
        let (Some(item), Some(popup)) = (within.item, element.children.iter().find(is_popup))
        else {
            return;
        };
        let mut holder = parent.spawn(ItemActions {
            id: item.id.clone(),
            at: item.at,
            popup: Arc::new(popup.clone()),
        });
        box_of(&mut holder, self.parts, self.pack, element, node);
        if let Some(responsive) = Responsive::of(&element.layout) {
            holder.insert(responsive);
        }
        crate::ui::origin::note(&mut holder, element);
        self.tip(&mut holder, element, within.item);
        let inside = Within {
            opens: Some(holder.id()),
            row: false,
            in_row: within.row || within.in_row,
            ..within
        };
        holder.with_children(|holder| {
            for child in element.children.iter().filter(|child| !is_popup(child)) {
                self.element(holder, child, inside);
            }
        });
    }
}

/// Builds what `actions`, on `of`, opens in the menu `name` whose root is `root`, for `item`, theirs. Nothing where there is nothing
/// to do.
pub(crate) fn open(
    commands: &mut Commands<'_, '_>,
    (root, of, actions): (Entity, Entity, &ItemActions),
    item: &Item,
    name: &str,
    parts: Parts<'_>,
    facts: Facts<'_>,
) {
    let Some(menu) = parts.menus.0.get(name) else {
        error!("no menu `{name}`");
        return;
    };
    let mut builder = Builder {
        parts,
        facts,
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        over_game: false,
        gauges: None,
    };
    let within = Within {
        item: Some(item),
        ..Within::default()
    };
    let at = Beside {
        root,
        // Its own button once it is known, below.
        button: of,
        beside: of,
        count: actions.popup.children.len(),
    };
    let popup = (menu.pack.as_str(), &*actions.popup);
    let shield = spawn_popup(commands, parts, popup, at, |rows| {
        for child in &actions.popup.children {
            builder.element(rows, child, within);
        }
    });
    commands.entity(shield).insert(Opened);
    commands.queue(move |world: &mut World| {
        let button = buttons(world, of).first().copied();
        if let (Some(button), Some(mut over)) = (button, world.get_mut::<Over>(shield)) {
            over.button = button;
        }
        popup::put(world, shield);
        let inside = buttons(world, shield);
        let usable = |button: &&Entity| world.get::<InteractionDisabled>(**button).is_none();
        match inside.iter().find(usable).or(inside.first()).copied() {
            Some(first) => choice::focus(world, first, false),
            None => {
                world.despawn(shield);
            }
        }
    });
}

/// The buttons under `root`, in their order.
fn buttons(world: &World, root: Entity) -> Vec<Entity> {
    let mut found = Vec::new();
    let mut left = vec![root];
    while let Some(entity) = left.pop() {
        if world.get::<UiButton>(entity).is_some() {
            found.push(entity);
        }
        if let Some(children) = world.get::<Children>(entity) {
            left.extend(children.iter().rev());
        }
    }
    found
}

/// The first words in `button`.
fn words(world: &World, button: Entity) -> String {
    let mut left = vec![button];
    while let Some(entity) = left.pop() {
        if let Some(text) = world.get::<Text>(entity) {
            return text.0.clone();
        }
        if let Some(children) = world.get::<Children>(entity) {
            left.extend(children.iter().rev());
        }
    }
    String::new()
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    openers: Query<'_, '_, &Opens, Without<InteractionDisabled>>,
    parents: Query<'_, '_, &ChildOf>,
    opened: Query<'_, '_, (), With<Opened>>,
    disabled: Query<'_, '_, (), With<InteractionDisabled>>,
    mut commands: Commands<'_, '_>,
) {
    let button = activate.entity;
    if let Ok(&Opens(of)) = openers.get(button) {
        // One at a time, whatever a tool presses.
        commands.queue(popup::close_all);
        commands.entity(of).insert(Opening);
    } else if !disabled.contains(button)
        && (parents.iter_ancestors(button)).any(|parent| opened.contains(parent))
    {
        commands.queue(popup::close_all);
    }
}

/// The actions of the row `target` is in.
#[derive(bevy::ecs::system::SystemParam)]
struct Rows<'w, 's> {
    actions: Query<'w, 's, Entity, With<ItemActions>>,
    rows: Query<'w, 's, (), With<UiRow>>,
    parents: Query<'w, 's, &'static ChildOf>,
    open: Query<'w, 's, (), With<Over>>,
}

impl Rows<'_, '_> {
    fn actions_of(&self, target: Entity) -> Option<Entity> {
        if !self.open.is_empty() {
            return None;
        }
        self.actions.iter().find(|of| {
            let mut above = self.parents.iter_ancestors(*of);
            let Some(row) = above.find(|parent| self.rows.contains(*parent)) else {
                return false;
            };
            target == row
                || self
                    .parents
                    .iter_ancestors(target)
                    .any(|parent| parent == row)
        })
    }
}

/// What the right button was just pressed on, until Bevy's button is pressed by it.
#[derive(Resource, Default)]
struct RightPress(Option<Entity>);

/// Bevy's buttons are pressed by any button of the mouse: one pressed no more does nothing at the click. Nothing says which
/// of this and Bevy's own observer runs first: one pressed already is let go here, the other as it is pressed.
fn on_press(
    press: On<'_, '_, PointerPress>,
    usable: Query<'_, '_, Has<Pressed>, Without<InteractionDisabled>>,
    rows: Rows<'_, '_>,
    mut right: ResMut<'_, RightPress>,
    mut commands: Commands<'_, '_>,
) {
    right.0 = None;
    if press.button != PointerButton::Secondary || rows.actions_of(press.entity).is_none() {
        return;
    }
    match usable.get(press.entity) {
        Ok(true) => {
            commands.entity(press.entity).remove::<Pressed>();
        }
        Ok(false) => right.0 = Some(press.entity),
        Err(_) => {}
    }
}

fn right_presses_nothing(
    pressed: On<'_, '_, Add<Pressed>>,
    mut right: ResMut<'_, RightPress>,
    mut commands: Commands<'_, '_>,
) {
    if right.0.take() == Some(pressed.entity) {
        commands.entity(pressed.entity).remove::<Pressed>();
    }
}

fn on_right_click(
    click: On<'_, '_, PointerClick>,
    rows: Rows<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    let target = click.original_event_target();
    // Once: the event then bubbles up the parents.
    if click.button == PointerButton::Secondary
        && click.event_target() == target
        && let Some(of) = rows.actions_of(target)
    {
        commands.entity(of).insert(Opening);
    }
}

fn on_key(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    rows: Rows<'_, '_>,
    opened: Query<'_, '_, (), With<Opened>>,
    keys: Option<Res<'_, ButtonInput<KeyCode>>>,
    mut commands: Commands<'_, '_>,
) {
    let focused = input.focused_entity;
    if input.input.state != ButtonState::Pressed || input.event_target() != focused {
        return;
    }
    let shield = (rows.parents.iter_ancestors(focused)).find(|parent| opened.contains(*parent));
    if let Some(shield) = shield {
        let key = input.input.clone();
        if key.key_code == KeyCode::Tab {
            input.propagate(false);
            commands.queue(popup::close_all);
        } else if !matches!(
            key.key_code,
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space | KeyCode::Escape
        ) {
            input.propagate(false);
            commands.queue(move |world: &mut World| {
                let buttons = buttons(world, shield);
                let words: Vec<String> = (buttons.iter())
                    .map(|button| words(world, *button))
                    .collect();
                let now = buttons.iter().position(|button| *button == focused);
                let to = now.and_then(|now| choice::goes_to(&key, now, &words));
                if let Some(button) = to.and_then(|to| buttons.get(to)) {
                    choice::focus(world, *button, true);
                }
            });
        }
        return;
    }
    let shift =
        keys.is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    let asks = match input.input.key_code {
        KeyCode::ContextMenu => true,
        KeyCode::F10 => shift,
        _ => false,
    };
    if asks
        && !input.input.repeat
        && let Some(of) = rows.actions_of(focused)
    {
        commands.entity(of).insert(Opening);
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<RightPress>()
        .add_observer(on_activate)
        .add_observer(on_press)
        .add_observer(right_presses_nothing)
        .add_observer(on_right_click)
        .add_observer(on_key);
}
