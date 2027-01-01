//! What the grid of the open screen makes of what lies in it (ADR 0092), shown in the look's `Made` element
//! and asked of the server by a click or a drag. Worked out here with the server's recipes for the player to
//! see: the server works it out again from what it holds, and answers with what it gives.

use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use game_content::improvements::NotImproved;
use game_content::items::{ItemRegistry, ItemType};
use game_content::lang::Span;
use game_content::recipes::{Fit, Grid, Laid, Recipe, RecipeTable};
use game_content::screens::SlotGroup;
use game_protocol::{
    BoundedList, Container, FIRST_GRID_SLOT, Improved, Label, RecipeStop, SlotAction, SlotRef,
    WireStack,
};
use game_sim::{Items, Recipes};
use game_voxel::ItemTypeId;

use super::book::veil;
use super::slots::{
    ItemIcons, Shown, SlotContent, WantedIcons, draw_stack, inventory_slot, left, wipe,
};
use super::view::{SlotNode, SlotStyle};
use super::{ScreenRoot, pick::Picked};
use crate::net::inventory::{InventoryMirror, RecipeMade, ScreenRequest};
use crate::texts::Texts;
use crate::ui::look::colour;
use crate::ui::theme::UiTheme;

/// The node of a look's `Made` element.
#[derive(Component, Debug)]
pub(super) struct MadeNode;

/// What the open screen's grid makes now, or would if what lies in it let it: never both.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct MadeNow {
    pub(super) made: Option<Made>,
    pub(super) refused: Option<Refused>,
}

/// What a grid would make, were it not for what the thing it is made of carries: shown with the reason, never asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Refused {
    /// It, without the improvement.
    pub(super) would: Made,
    /// The improvement the recipe would put on it, by number.
    improvement: u16,
    why: NotImproved,
}

impl Refused {
    /// The line that says why.
    pub(super) fn words(&self, items: &ItemRegistry, texts: &Texts) -> Vec<Span> {
        let improvement = items.improvements().get(self.improvement);
        let name = improvement.map_or_else(String::new, |one| texts.name("improvement", &one.name));
        let key = match self.why {
            NotImproved::AlreadyThere => "mossholm.recipes.not_improved.already",
            NotImproved::Excluded => "mossholm.recipes.not_improved.excluded",
            NotImproved::TooMany => "mossholm.recipes.not_improved.too_many",
            // No recipe that a pack may write comes to these.
            NotImproved::Unknown | NotImproved::NotForIt | NotImproved::NoSuchLevel => {
                "mossholm.recipes.not_improved.never"
            }
        };
        texts.rich(key, &[name])
    }
}

impl MadeNow {
    /// What its place shows: what is made, or what would be.
    pub(super) fn shown(&self) -> Option<Made> {
        self.made.or(self.refused.map(|refused| refused.would))
    }
}

/// What the server last said of a recipe asked for: told while the pointer stays on what was clicked.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Answer(pub(super) Option<RecipeMade>);

impl Answer {
    /// What the player reads of it, each time giving `count` things: how many there are now, and why not more.
    pub(super) fn words(made: RecipeMade, count: u16, texts: &Texts) -> String {
        let mut told = Vec::new();
        if made.times > 0 {
            let all = u32::from(made.times) * u32::from(count);
            told.push(texts.say("mossholm.recipes.made", &[&all]));
        }
        let why = made.stop.and_then(|stop| match stop {
            // As many as could be is what is asked for with Shift: the number says it.
            RecipeStop::Lacking if made.times > 0 => None,
            RecipeStop::Lacking => Some("mossholm.recipes.stop.lacking"),
            RecipeStop::NoRoom => Some("mossholm.recipes.stop.no_room"),
            RecipeStop::NotHere => Some("mossholm.recipes.stop.not_here"),
            RecipeStop::Changed => Some("mossholm.recipes.stop.changed"),
            RecipeStop::Refused => Some("mossholm.recipes.stop.refused"),
            RecipeStop::NotNow => Some("mossholm.recipes.stop.not_now"),
        });
        told.extend(why.map(|why| texts.get(why)));
        told.join("\n")
    }
}

/// One time of a recipe.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Made {
    pub(super) recipe: u16,
    /// How many times what is laid makes it.
    pub(super) times: u16,
    pub(super) item: ItemTypeId,
    count: u16,
    /// What is left of that of the thing it is made of, for a recipe that hands it on.
    pub(super) wear: u16,
    /// The mark of what it is made of, whose data it then has: 0 for none.
    mark: u32,
    /// The improvement the recipe puts on it, and the level it comes to (ADR 0107).
    improves: Option<(u16, u8)>,
}

impl Made {
    /// What will be told of it: what is told of the thing it is made of, with what the recipe puts on it.
    pub(super) fn label(&self, mirror: &InventoryMirror) -> Option<Label> {
        let label = mirror.label(self.mark);
        let Some((number, level)) = self.improves else {
            return label.cloned();
        };
        let mut label = label.cloned().unwrap_or_default();
        let mut improved = label.improved.as_slice().to_vec();
        let number = Some(number);
        match improved.iter_mut().find(|one| one.number == number) {
            Some(one) => one.level = level,
            None => improved.push(Improved { number, level }),
        }
        // Never past the bound: one that would be is not put on.
        label.improved = BoundedList::new(improved).unwrap_or_default();
        Some(label)
    }
}

/// What a stack of that label is improved by, by number, and how many more that no pack has.
fn improved_by(label: Option<&Label>) -> (Vec<(u16, u8)>, usize) {
    let all = label.map_or(&[][..], |label| label.improved.as_slice());
    let known: Vec<_> = (all.iter())
        .filter_map(|one| Some((one.number?, one.level)))
        .collect();
    let others = all.len() - known.len();
    (known, others)
}

/// Whether the primary button was pressed on what is made, and is still held.
#[derive(Resource, Default, Debug)]
pub(super) struct Taken(bool);

/// The slot of the place `place` of a grid.
fn slot_of(place: usize) -> Option<SlotRef> {
    let slot = FIRST_GRID_SLOT.checked_add(u16::try_from(place).ok()?)?;
    let container = Container::Player;
    Some(SlotRef { container, slot })
}

/// The stack that lies in the place `place` of a grid.
pub(super) fn laid(mirror: &InventoryMirror, place: usize) -> Option<&WireStack> {
    mirror.at(slot_of(place)?)
}

/// What `grid` makes of what `mirror` holds in it, without what is `picked` up from it. A recipe that improves what does
/// not let it is made by no server: another that fits goes before it, and where none does it is told with the reason.
fn made(
    grid: &SlotGroup,
    (mirror, picked): (&InventoryMirror, &Picked),
    recipes: &RecipeTable,
    items: &ItemRegistry,
) -> MadeNow {
    let laid = |place| picked.leaves(mirror, slot_of(place)?);
    let places: Vec<Option<Laid>> = (0..usize::from(grid.count))
        .map(|place| {
            let stack = laid(place)?;
            let uses = items.get(stack.kind).and_then(ItemType::uses);
            Some(Laid {
                item: stack.kind,
                count: stack.count.get(),
                uses: uses.map(|uses| uses.saturating_sub(stack.wear)),
                worn: stack.wear > 0,
            })
        })
        .collect();
    let laid_there = Grid {
        columns: usize::from(grid.columns),
        places: &places,
    };
    let improves = |recipe: &Recipe, fit: &Fit| {
        let Some((place, wanted)) = recipe.handed_on(fit) else {
            return Ok(None);
        };
        let label = laid(place).and_then(|stack| mirror.label(stack.mark));
        let (known, others) = improved_by(label);
        recipe.improves(wanted, (&known, others), items.improvements())
    };
    let may = |recipe: &Recipe, fit: &Fit| improves(recipe, fit).is_ok();
    let Some((number, fit)) = recipes.made_in(&recipes.kinds_of(grid), laid_there, may) else {
        return MadeNow::default();
    };
    let Some((recipe, &(item, count))) =
        (recipes.get(number)).and_then(|recipe| Some((recipe, recipe.gives.first()?)))
    else {
        return MadeNow::default();
    };
    let handed = recipe.handed_on(&fit);
    let kept = handed.and_then(|(place, wanted)| {
        let stack = laid(place)?;
        let uses = items.get(stack.kind).and_then(ItemType::uses);
        Some((stack.mark, wanted.hands_on(stack.wear, uses)))
    });
    let would = Made {
        recipe: number,
        times: fit.times,
        item,
        count,
        wear: kept.map_or(0, |(_, wear)| {
            items.get(item).map_or(0, |kind| kind.made_with(wear))
        }),
        mark: kept.map_or(0, |(mark, _)| mark),
        improves: None,
    };
    match improves(recipe, &fit) {
        Ok(improves) => MadeNow {
            made: Some(Made { improves, ..would }),
            refused: None,
        },
        Err(why) => MadeNow {
            made: None,
            refused: (handed.and_then(|(_, wanted)| wanted.improves)).map(|(improvement, _)| {
                Refused {
                    would,
                    improvement,
                    why,
                }
            }),
        },
    }
}

/// Works out what the grid makes, when what the player holds or the screen changes.
pub(super) fn follow(
    screens: Query<'_, '_, Ref<'_, ScreenRoot>>,
    (mirror, picked): (Option<Res<'_, InventoryMirror>>, Res<'_, Picked>),
    recipes: Option<Res<'_, Recipes>>,
    items: Option<Res<'_, Items>>,
    mut now: ResMut<'_, MadeNow>,
    mut wanted: ResMut<'_, WantedIcons>,
) {
    let screen = screens.single().ok();
    let grid = screen
        .as_ref()
        .and_then(|screen| screen.screen.definition.grid());
    let (Some(grid), Some(mirror), Some(recipes), Some(items)) = (grid, mirror, recipes, items)
    else {
        now.set_if_neq(MadeNow::default());
        return;
    };
    let opened = screen.as_ref().is_some_and(DetectChanges::is_changed);
    if !(opened || mirror.is_changed() || picked.is_changed() || recipes.is_changed()) {
        return;
    }
    let makes = made(grid, (&mirror, &picked), &recipes.0, &items.0);
    if let Some(shown) = makes.shown() {
        wanted.add(shown.item);
    }
    now.set_if_neq(makes);
}

/// Draws what is made in each `Made` element, as a slot draws its stack; under a veil, what would be and is refused.
pub(super) fn draw(
    screens: Query<'_, '_, &ScreenRoot>,
    nodes: Query<'_, '_, (Entity, Ref<'_, MadeNode>, &SlotStyle, Option<&Children>)>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    (now, mirror): (Res<'_, MadeNow>, Option<Res<'_, InventoryMirror>>),
    items: Option<Res<'_, Items>>,
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(screen) = screens.single() else {
        return;
    };
    let changed = now.is_changed() || icons.is_changed();
    for (entity, node, SlotStyle(style), children) in &nodes {
        if !changed && !node.is_added() {
            continue;
        }
        wipe(children, &drawn, &mut commands);
        let Some(made) = now.shown() else {
            continue;
        };
        let item = items.as_ref().and_then(|items| items.get(made.item));
        let improved = made.improves.is_some()
            || (mirror.as_ref()).is_some_and(|mirror| mirror.is_improved(made.mark));
        let shown = Shown {
            name: item.map_or("?", |item| item.name.as_str()),
            count: made.count,
            icon: icons.of(made.item, improved),
            left: left(item.and_then(ItemType::uses), made.wear),
            cooldown: None,
        };
        commands.entity(entity).with_children(|node| {
            draw_stack(node, &shown, style, screen.scale, &theme);
            if now.refused.is_some() {
                let color = colour(style.refused_color.as_deref(), theme.backdrop);
                node.spawn((SlotContent, veil(color)));
            }
        });
    }
}

/// A click on what is made: made once, or as many times as can be with Shift held.
pub(super) fn click(
    mut click: On<'_, '_, PointerClick>,
    nodes: Query<'_, '_, (), With<MadeNode>>,
    now: Res<'_, MadeNow>,
    keys: Option<Res<'_, ButtonInput<KeyCode>>>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    if !nodes.contains(click.entity) {
        return;
    }
    click.propagate(false);
    let (Some(made), PointerButton::Primary) = (now.made, click.button) else {
        return;
    };
    // The screen's own modifier, as for its slots.
    let all = keys.is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    requests.write(ScreenRequest::Slot(SlotAction::Craft {
        recipe: made.recipe,
        times: if all { u16::MAX } else { 1 },
        to: None,
    }));
}

/// Follows what is made dragged with the primary button: let go over a slot, it is made once and put there.
/// Over what is made itself, it is a click.
pub(super) fn drag(
    buttons: Option<Res<'_, ButtonInput<MouseButton>>>,
    screens: Query<'_, '_, &ScreenRoot>,
    nodes: Query<'_, '_, &Hovered, With<MadeNode>>,
    slots: Query<'_, '_, (&SlotNode, &Hovered)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    (now, picked): (Res<'_, MadeNow>, Res<'_, Picked>),
    mut taken: ResMut<'_, Taken>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let (Some(buttons), Some(mirror), Ok(screen)) = (buttons, mirror, screens.single()) else {
        taken.0 = false;
        return;
    };
    if buttons.just_pressed(MouseButton::Left) {
        // With a stack in hand, a press here only clicks.
        taken.0 = !picked.is_some() && nodes.iter().any(Hovered::get);
    }
    if buttons.pressed(MouseButton::Left) || !std::mem::take(&mut taken.0) {
        return;
    }
    let over = slots.iter().find(|(_, hovered)| hovered.get());
    let to = over.and_then(|(node, _)| inventory_slot(screen, node, &mirror));
    if let (Some(made), Some(to)) = (now.made, to) {
        requests.write(ScreenRequest::Slot(SlotAction::Craft {
            recipe: made.recipe,
            times: 1,
            to: Some(to),
        }));
    }
}

#[cfg(test)]
mod tests;
