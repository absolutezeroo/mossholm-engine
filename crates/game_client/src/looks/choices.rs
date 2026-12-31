//! The choices drawn by looks: a `Dropdown` and what it opens, and a `Radio`. What is in them are elements as any
//! other, built with what each choice has; how they behave is [`crate::ui::choice`]'s and [`crate::ui::popup`]'s. The
//! engine draws nothing itself: what a look leaves out is as the look `choices` says, which any pack may replace.

use bevy::input_focus::InputFocus;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ScrollIntoView};
use game_content::screens::{CHOICES, Layout, Length};

use super::*;
use crate::screens::ScreenChoice;
use crate::ui::choice::{self, Chooses, Opens, Shown, UiChoice};
use crate::ui::popup::{self, Over};

/// The most choices of a setting drawn one at a time, between two arrows; past that, in a list.
const FEW: usize = 5;
/// How high a popup is at most where its look says nothing.
const MOST: f32 = 340.0;

/// On a choice: the element it is drawn from, and the pack whose textures that names.
#[derive(Component, Clone)]
pub(crate) struct Drawing {
    pack: String,
    element: Arc<Element>,
    /// Of a mod's screen that draws it itself: one of its pixels, and where its textures are read from.
    screen: Option<(f32, String)>,
}

impl Drawing {
    fn pixels(&self) -> Pixels<'_> {
        (self.screen.as_ref()).map_or(OF_MENUS, |(scale, source)| Pixels {
            scale: *scale,
            source,
            of_a_screen: true,
        })
    }
}

/// What of a choice is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// What is always in sight.
    Itself,
    /// What it opens.
    Popup,
}

/// On the shield of a popup whose choice made is not brought in sight yet.
#[derive(Component)]
struct Unseen;

/// How the look of the choices draws a `Radio`, or a `Dropdown`.
fn by_default(menus: &Menus, radio: bool) -> Option<Drawing> {
    fn find(element: &Element, radio: bool) -> Option<&Element> {
        let is_it = match &element.kind {
            ElementKind::Radio { .. } => radio,
            ElementKind::Dropdown { .. } => !radio,
            _ => false,
        };
        if is_it {
            return Some(element);
        }
        (element.children.iter()).find_map(|child| find(child, radio))
    }
    let menu = menus.0.get(CHOICES)?;
    Some(Drawing {
        pack: menu.pack.clone(),
        element: Arc::new(find(&menu.look.root, radio)?.clone()),
        screen: None,
    })
}

fn popup_of(drawing: &Drawing) -> Option<&Element> {
    let mut children = drawing.element.children.iter();
    children.find(|child| child.kind == ElementKind::Popup)
}

impl Builder<'_> {
    /// The `Dropdown` or the `Radio` `element`, which chooses `of`.
    pub(super) fn choice(
        &self,
        parent: &mut ChildSpawnerCommands<'_>,
        element: &Element,
        of: &str,
        within: Within<'_>,
    ) {
        let radio = matches!(element.kind, ElementKind::Radio { .. });
        let drawing = if element.children.is_empty() {
            by_default(self.parts.menus, radio)
        } else {
            Some(Drawing {
                pack: self.pack.to_owned(),
                element: Arc::new(element.clone()),
                screen: None,
            })
        };
        let Some(drawing) = drawing else {
            return;
        };
        let layout = if element.layout == Layout::default() {
            drawing.element.layout.clone()
        } else {
            element.layout.clone()
        };
        let mut holder = parent.spawn_empty();
        let widget = (self.facts.widget)(&mut holder, of, within.item);
        let Some(Widget::Cycler { choices, selected }) = widget else {
            holder.despawn();
            return;
        };
        crate::ui::origin::note(&mut holder, element);
        self.tip(&mut holder, element, within.item);
        if within.row {
            holder.insert(UiRow);
        }
        if let Some(responsive) = Responsive::of(&layout) {
            holder.insert(responsive);
        }
        let choice = UiChoice {
            name: named(of, within.item),
            choices,
            selected,
            refused: BTreeMap::new(),
            radio,
        };
        put_in(&mut holder, self.parts, drawing, node(&layout, 1.0), choice);
    }

    /// The choice of a setting, in `entity`, where there are many: `false` where the kit's cycler does.
    pub(super) fn many(
        &self,
        entity: &mut EntityCommands<'_>,
        name: &str,
        (choices, selected): (&[String], usize),
    ) -> bool {
        if choices.len() <= FEW {
            return false;
        }
        let Some(drawing) = by_default(self.parts.menus, false) else {
            return false;
        };
        let place = Node {
            // As wide as the other widgets of the settings.
            width: px(self.parts.theme.row_widget_width),
            ..node(&drawing.element.layout, 1.0)
        };
        let choice = UiChoice {
            name: name.to_owned(),
            choices: choices.to_vec(),
            selected,
            refused: BTreeMap::new(),
            radio: false,
        };
        put_in(entity, self.parts, drawing, place, choice);
        true
    }
}

/// The name of the widget `of`, as those of the kit's widgets are.
pub(super) fn named(of: &str, item: Option<&Item>) -> String {
    match item.map(|item| item.id.as_str()) {
        Some(id) if !id.is_empty() && of == "value" => id.to_owned(),
        Some(id) if !id.is_empty() => format!("{of}:{id}"),
        _ => of.to_owned(),
    }
}

/// Makes `entity` the choice, drawn at `place`.
fn put_in(
    entity: &mut EntityCommands<'_>,
    parts: Parts<'_>,
    drawing: Drawing,
    place: Node,
    choice: UiChoice,
) {
    let of = entity.id();
    let skin = (drawing.pack.as_str(), drawing.pixels());
    box_of(entity, parts, skin, &drawing.element, place);
    entity.with_children(|inside| draw(inside, parts, &drawing, (of, &choice), Part::Itself));
    entity.insert((choice, drawing));
    entity
        .commands()
        .queue(move |world: &mut World| ready(world, of));
}

/// Draws the choice that a mod's screen asks for, on its node: as its look says, in the screen's pixels, or as the
/// menus' are where it says nothing.
fn of_a_screen(
    asked: On<'_, '_, Insert<ScreenChoice>>,
    choices: Query<'_, '_, &ScreenChoice>,
    sources: Sources<'_>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(asks) = choices.get(asked.entity) else {
        return;
    };
    let own = !asks.element.children.is_empty();
    let drawing = if own {
        Some(Drawing {
            pack: asks.pack.clone(),
            element: Arc::clone(&asks.element),
            screen: Some((asks.scale, asks.source.clone())),
        })
    } else {
        by_default(&sources.menus, asks.choice.radio)
    };
    let Some(drawing) = drawing else {
        return;
    };
    let place = if own || asks.element.layout != Layout::default() {
        node(&asks.element.layout, asks.scale)
    } else {
        node(&drawing.element.layout, 1.0)
    };
    let mut holder = commands.entity(asked.entity);
    put_in(
        &mut holder,
        sources.parts(),
        drawing,
        place,
        asks.choice.clone(),
    );
}

/// The node `place`, with the frame and the texture of `element`.
pub(super) fn box_of(
    entity: &mut EntityCommands<'_>,
    parts: Parts<'_>,
    (pack, pixels): (&str, Pixels<'_>),
    element: &Element,
    mut place: Node,
) {
    if let Some(frame) = framed((element, false), parts.theme, &mut place, pixels.scale) {
        frame.paint(entity);
    }
    if let Some(texture) = &element.image {
        let texture = image(parts.server, pixels.source, pack, texture);
        entity.insert(picture(texture, element.slice, pixels.scale));
    }
    entity.insert(place);
}

/// Builds the elements of `part`, with what each choice has.
fn draw(
    parent: &mut ChildSpawnerCommands<'_>,
    parts: Parts<'_>,
    drawing: &Drawing,
    (of, choice): (Entity, &UiChoice),
    part: Part,
) {
    // Its slots are of no use here: a choice has none.
    let Some(menu) = parts.menus.0.get(CHOICES) else {
        return;
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, item: Option<&Item>| {
        match (action, item) {
            ("open", _) => {
                button.insert(Opens(of));
            }
            ("choose", Some(item)) => {
                button.insert(Chooses { of, index: item.at });
                if choice.refused.contains_key(&item.at) {
                    button.insert(InteractionDisabled);
                }
            }
            _ => return false,
        }
        true
    };
    let mut builder = Builder {
        parts,
        facts: Facts {
            act: &act,
            ..Facts::quiet(Color::NONE)
        },
        look: &menu.look,
        pack: &drawing.pack,
        focused: false,
        over_game: false,
        reads: None,
        pixels: drawing.pixels(),
    };
    let item = |index: usize, word: &str| Item {
        values: std::iter::once(("choice", word.to_owned()))
            .chain((choice.refused.get(&index)).map(|why| ("why", why.clone())))
            .collect(),
        names: vec![
            ("open", choice.name.clone()),
            ("choose", format!("{}:{index}", choice.name)),
        ],
        holds: vec![
            if index == choice.selected {
                "chosen"
            } else {
                "other"
            },
            if choice.refused.contains_key(&index) {
                "refused"
            } else {
                "allowed"
            },
        ],
        at: index,
        ..Item::default()
    };
    if part == Part::Itself && !choice.radio {
        let word = choice.choices.get(choice.selected);
        let item = item(choice.selected, word.map_or("", String::as_str));
        let around = drawing.element.children.iter();
        for child in around.filter(|child| child.kind != ElementKind::Popup) {
            let within = Within {
                item: Some(&item),
                ..Within::default()
            };
            builder.element(parent, child, within);
        }
        return;
    }
    let each = match part {
        Part::Itself => Some(&*drawing.element),
        Part::Popup => popup_of(drawing),
    };
    let Some(each) = each else {
        return;
    };
    for (index, word) in choice.choices.iter().enumerate() {
        let item = item(index, word);
        for child in &each.children {
            let within = Within {
                item: Some(&item),
                ..Within::default()
            };
            builder.element(parent, child, within);
        }
    }
}

/// What a choice needs once its buttons are there: they wait as it does, those of what is refused too, and Tab stops
/// once on radio buttons.
fn ready(world: &mut World, of: Entity) {
    let Some(choice) = world.get::<UiChoice>(of) else {
        return;
    };
    let (radio, refused) = (choice.radio, choice.refused.clone());
    if radio {
        choice::rove(world, of);
    }
    let waits = world.get::<InteractionDisabled>(of).is_some();
    let buttons: Vec<(Entity, bool)> = if radio {
        choice::buttons(world, of)
            .into_iter()
            .map(|(index, button)| (button, waits || refused.contains_key(&index)))
            .collect()
    } else {
        vec![(choice::takes_keyboard(world, of), waits)]
    };
    for (button, waits) in buttons {
        let is_waiting = world.get::<InteractionDisabled>(button).is_some();
        if waits && !is_waiting {
            world.entity_mut(button).insert(InteractionDisabled);
        } else if !waits && is_waiting {
            world.entity_mut(button).remove::<InteractionDisabled>();
        }
    }
}

/// A choice drawn already waits from now on, or no more: its buttons do as it does.
fn waits(
    now: On<'_, '_, Insert<InteractionDisabled>>,
    choices: Query<'_, '_, (), With<Drawing>>,
    mut commands: Commands<'_, '_>,
) {
    let of = now.entity;
    if choices.contains(of) {
        commands.queue(move |world: &mut World| ready(world, of));
    }
}

fn waits_no_more(
    now: On<'_, '_, Remove<InteractionDisabled>>,
    choices: Query<'_, '_, (), With<Drawing>>,
    mut commands: Commands<'_, '_>,
) {
    let of = now.entity;
    if choices.contains(of) {
        // Once it is gone.
        commands.queue(move |world: &mut World| ready(world, of));
    }
}

/// What is built after its menu is built from.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Sources<'w> {
    menus: Res<'w, Menus>,
    theme: Res<'w, UiTheme>,
    texts: Res<'w, Texts>,
    server: Option<Res<'w, AssetServer>>,
}

impl Sources<'_> {
    pub(super) fn parts(&self) -> Parts<'_> {
        Parts {
            menus: &self.menus,
            theme: &self.theme,
            texts: &self.texts,
            server: self.server.as_deref(),
        }
    }
}

/// About how high the choices of `popup` are together: enough to say on which side there is room.
fn needs(popup: &Element, count: usize, theme: &UiTheme, scale: f32) -> f32 {
    let height = match popup.children.first().map(|child| child.layout.height) {
        Some(Some(Length::Px(height))) => f32::from(height) * scale,
        _ => theme.button_height,
    };
    let count = f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    let around = 2.0 * f32::from(popup.layout.padding);
    count * (height + f32::from(popup.layout.gap) * scale) + around * scale
}

fn open(
    activate: On<'_, '_, Activate>,
    openers: Query<'_, '_, &Opens, Without<InteractionDisabled>>,
    choices: Query<'_, '_, (&UiChoice, &Drawing)>,
    shown: Query<'_, '_, (), With<Over>>,
    parents: Query<'_, '_, &ChildOf>,
    sources: Sources<'_>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(&Opens(of)) = openers.get(activate.entity) else {
        return;
    };
    let Ok((choice, drawing)) = choices.get(of) else {
        return;
    };
    let (Some(popup), Some(root)) = (popup_of(drawing), parents.iter_ancestors(of).last()) else {
        return;
    };
    if !shown.is_empty() || choice.choices.is_empty() {
        return;
    }
    let parts = sources.parts();
    let at = Beside {
        root,
        button: activate.entity,
        beside: of,
        count: choice.choices.len(),
    };
    let popup = (drawing.pack.as_str(), drawing.pixels(), popup);
    let shield = spawn_popup(&mut commands, parts, popup, at, |rows| {
        draw(rows, parts, drawing, (of, choice), Part::Popup);
    });
    commands.entity(shield).insert(Unseen);
    let made = choice.selected;
    commands.queue(move |world: &mut World| {
        popup::put(world, shield);
        let buttons = choice::buttons(world, shield);
        let button = buttons.iter().find(|(index, _)| *index == made);
        if let Some((_, button)) = button.or(buttons.first()) {
            choice::focus(world, *button, false);
        }
    });
}

/// Where a popup opens.
pub(super) struct Beside {
    /// The menu's root.
    pub root: Entity,
    pub button: Entity,
    pub beside: Entity,
    /// About how many rows it has.
    pub count: usize,
}

/// Opens the element `popup` of the pack `pack` over a menu, what `fill` builds in its column: the shield it is on. It is to be placed
/// once it is built ([`popup::put`]).
pub(super) fn spawn_popup(
    commands: &mut Commands<'_, '_>,
    parts: Parts<'_>,
    (pack, pixels, popup): (&str, Pixels<'_>, &Element),
    at: Beside,
    fill: impl FnOnce(&mut ChildSpawnerCommands<'_>),
) -> Entity {
    let place = Node {
        flex_direction: FlexDirection::Column,
        // Its rows are as wide as it.
        align_items: AlignItems::Stretch,
        height: Val::Auto,
        ..node(&popup.layout, pixels.scale)
    };
    let most = match popup.layout.height {
        Some(Length::Px(most)) => f32::from(most) * pixels.scale,
        _ => MOST,
    };
    let rows = Node {
        row_gap: place.row_gap,
        ..default()
    };
    let shield = commands.spawn((popup::shield(), ChildOf(at.root))).id();
    let mut shown = commands.spawn(ChildOf(shield));
    box_of(&mut shown, parts, (pack, pixels), popup, place);
    shown.with_children(|inside| {
        let column = spawn_list(inside, (), rows, parts.theme);
        inside.commands().entity(column).with_children(fill);
    });
    let over = Over {
        button: at.button,
        beside: at.beside,
        shown: shown.id(),
        most,
        needs: needs(popup, at.count, parts.theme, pixels.scale),
    };
    commands.entity(shield).insert(over);
    shield
}

/// Brings the choice made in sight, once the popup is laid out.
fn reveal(
    shields: Query<'_, '_, Entity, (With<Unseen>, With<Over>)>,
    focus: Option<Res<'_, InputFocus>>,
    laid: Query<'_, '_, &ComputedNode, With<Chooses>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(entity) = focus.and_then(|focus| focus.get()) else {
        return;
    };
    for shield in &shields {
        if laid.get(entity).is_ok_and(|node| !node.is_empty()) {
            commands.entity(shield).remove::<Unseen>();
            commands.trigger(ScrollIntoView { entity });
        }
    }
}

/// Another choice is made: the word of a dropdown, or the buttons of a radio, for what `chosen` shows may be
/// anything.
fn show(
    shown: On<'_, '_, Shown>,
    choices: Query<'_, '_, (&UiChoice, &Drawing)>,
    children: Query<'_, '_, &Children>,
    parents: Query<'_, '_, &ChildOf>,
    focus: Option<Res<'_, InputFocus>>,
    mut words: Query<'_, '_, (&MenuValue, &mut Text)>,
    sources: Sources<'_>,
    mut commands: Commands<'_, '_>,
) {
    let of = shown.entity;
    let Ok((choice, drawing)) = choices.get(of) else {
        return;
    };
    if !choice.radio {
        let word = choice.choices.get(choice.selected);
        for inside in children.iter_descendants(of) {
            if let Ok((value, mut text)) = words.get_mut(inside)
                && value.0 == "choice"
            {
                text.0 = word.cloned().unwrap_or_default();
            }
        }
        commands.queue(move |world: &mut World| ready(world, of));
        return;
    }
    let focused = (focus.and_then(|focus| focus.get()))
        .is_some_and(|focused| parents.iter_ancestors(focused).any(|parent| parent == of));
    commands.entity(of).despawn_children();
    (commands.entity(of)).with_children(|inside| {
        draw(inside, sources.parts(), drawing, (of, choice), Part::Itself);
    });
    commands.queue(move |world: &mut World| {
        ready(world, of);
        if focused {
            let button = choice::takes_keyboard(world, of);
            choice::focus(world, button, false);
        }
    });
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(open)
        .add_observer(show)
        .add_observer(of_a_screen)
        .add_observer(waits)
        .add_observer(waits_no_more)
        .add_systems(
            Update,
            reveal
                .run_if(any_with_component::<Unseen>)
                .in_set(crate::schedule::ClientSet::Motion),
        );
}

#[cfg(test)]
mod tests;
