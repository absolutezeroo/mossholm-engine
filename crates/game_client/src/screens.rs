//! Mod screens drawn on the client (ADR 0071, `docs/specs/screens.md`): a pack's look becomes
//! `bevy_ui` nodes. Nothing here talks to the server yet (roadmap I3).
//!
//! - `state`: [`state::ScreenState`], what an open screen shows, its values and which elements
//!   are shown. [`state::ScreenOp`] alone changes it, whoever asks: a click of the look, the
//!   preview standing for the server, later a mod's script.
//! - `asked`: the player's choices on their way to the server, and what its actions commit the player to.
//! - `inputs`: the widgets of those choices, which `crate::looks` draws, and the keyboard among them.
//! - `rows`: what the server told of the lists it fills row by row, and how the player sees them.
//! - `lists`: those lists on the screen, of which only the rows near what is in sight are built.
//! - `view`: the nodes of a look, and what keeps them in step with the state.
//! - `room`: the scale of a screen and what the room its window leaves makes of its elements.
//! - `slots`: the player's stacks written into the slots.
//! - `pick`: the clicks and drags on the slots, asked of the server as slot actions.
//! - `made`: what the screen's grid makes of what lies in it.
//! - `book`: the recipes that the screen's grid makes, to look for and lay in it.
//! - `catalogue`: every item there is, for the players of a mode that may take any (ADR 0099).
//! - `shelf`: what the two share: the rows shown, the search, the tabs.
//! - `figure`: where the player's character is drawn, and the drag that turns it.
//! - `hover`: the colour over the slot under the pointer.
//! - `keys`: the keyboard on the slots, which moves that pointer.
//! - `tip`: the name of the item under the pointer.
//! - `server`: the screen the server opened.
//! - `preview`: the development preview (F3+U), which reads the packs' screen files on a task
//!   and shows them with made-up values.
//!
//! A click that asks the server is a [`ScreenAction`]; a click that only changes the screen is
//! applied at once. The buttons of a screen are Tab stops while they are in sight.

mod asked;
mod book;
pub(crate) mod catalogue;
mod figure;
mod hover;
mod inputs;
mod keys;
mod lists;
mod made;
pub(crate) mod pick;
mod pictures;
mod preview;
mod room;
mod rows;
mod server;
mod shelf;
mod slots;
mod state;
#[cfg(test)]
mod tests;
mod tip;
mod view;

pub(crate) use figure::Figure;
pub(crate) use inputs::ScreenChoice;
pub(crate) use slots::{
    EmptySlots, ItemIcons, ItemWords, Shown, SlotContent, WantedIcons, WordsOf, draw_stack, left,
};
pub(crate) use view::{SlotNode, SlotStyle, slot_grid, slot_node};

use std::sync::Arc;

use bevy::input::InputSystems;
use bevy::input_focus::InputFocusSystems;
use bevy::picking::PickingSystems;
use bevy::picking::events::pointer_events;
use bevy::picking::hover::{update_interactions, update_is_directly_hovered, update_is_hovered};
use bevy::prelude::*;
use bevy::ui::UiSystems;
use game_content::screens::Screen;

use crate::player::input_gate::KeysTaken;
use crate::schedule::ClientSet;
use crate::ui::long::LongLists;

/// The root of an open screen: a node over the whole window holding the screen and its
/// [`state::ScreenState`]. At most one exists.
#[derive(Component, Clone, Debug)]
#[require(KeysTaken)]
pub struct ScreenRoot {
    /// `pack:name`.
    pub id: String,
    screen: Arc<Screen>,
    /// Logical pixels per look pixel, as its nodes were built.
    scale: f32,
    /// The window in look pixels: what the rules of its look measure.
    room: Vec2,
    /// Where its pictures are read from ([`PictureSource`]), as they were when it opened.
    source: String,
}

/// What comes before a screen picture's path: a server's session folder, its asset source.
/// Without it they are read from the program's content.
#[derive(Resource, Debug)]
pub(crate) struct PictureSource(pub(crate) String);

/// A click that asks the server for something, by the name the definition gives it.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct ScreenAction {
    /// The screen's root.
    pub screen: Entity,
    pub action: String,
    /// What it is pressed for, of an action that commits the player.
    pub offer: Option<u32>,
}

/// The system writing each open screen into its nodes: a set, so that what writes texts of its
/// own elsewhere can say the two never cross.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ScreenView;

/// The system that fits the open screen to the room there is: a set for the same reason.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ScreenRoom;

/// The systems of the tooltip over a slot and of the stack in hand: a set for the same reason.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Tooltips;

pub fn plugin(app: &mut App) {
    crate::input::ensure(app);
    crate::session::reset_on_leave::<server::ServerScreen>(app);
    crate::session::reset_on_leave::<ItemIcons>(app);
    crate::session::reset_on_leave::<WantedIcons>(app);
    crate::session::reset_on_leave::<catalogue::Listing>(app);
    app.init_resource::<crate::texts::Texts>()
        .init_resource::<server::ServerScreen>()
        // Also registered by `skies`, which a headless screen test has not.
        .add_message::<crate::skies::looks::ReadAgain>()
        .init_resource::<pick::Picked>()
        .init_resource::<pick::Dragged>()
        .init_resource::<keys::Keys>()
        .init_resource::<made::MadeNow>()
        .init_resource::<made::Answer>()
        .init_resource::<made::Taken>()
        .init_resource::<book::Book>()
        .init_resource::<catalogue::Listing>()
        .init_resource::<catalogue::Carried>()
        .init_resource::<catalogue::files::CatalogueTabs>()
        .init_resource::<catalogue::files::Reading>()
        .init_resource::<ItemIcons>()
        .init_resource::<ItemWords>()
        .init_resource::<EmptySlots>()
        .init_resource::<WantedIcons>()
        // Also registered by `net::inventory`, which a headless screen test has not.
        .add_message::<crate::net::inventory::ScreenTold>()
        .add_message::<crate::net::inventory::ScreenRequest>()
        .add_message::<ScreenAction>()
        .add_observer(view::click)
        .add_observer(view::close)
        .add_observer(inputs::choose)
        .add_observer(inputs::look_for)
        .add_observer(pick::click_slot)
        .add_observer(pick::hand::put_back)
        .add_observer(keys::roam)
        .add_observer(keys::press)
        .add_observer(keys::stop_here)
        .add_observer(made::click)
        .add_observer(figure::drag)
        .add_observer(hover::highlight)
        .add_observer(book::click)
        .add_observer(catalogue::click)
        .add_systems(
            Update,
            (catalogue::files::ask_again, catalogue::files::take_again)
                .chain()
                .in_set(ClientSet::Controls),
        )
        .add_systems(
            PreUpdate,
            (
                keys::lend
                    .after(InputSystems)
                    .after(InputFocusSystems::Dispatch)
                    .after(update_interactions)
                    .before(update_is_hovered)
                    .before(update_is_directly_hovered),
                keys::give_back
                    .after(update_is_hovered)
                    .after(update_is_directly_hovered)
                    .before(pointer_events),
            )
                .chain()
                .in_set(PickingSystems::Hover),
        )
        .add_systems(
            PostUpdate,
            // The bar's too, and those drawn this frame.
            slots::size_veils.before(UiSystems::Layout),
        )
        .add_systems(
            PostUpdate,
            // In the texts written this frame, before they are measured.
            pictures::draw
                .after(crate::ui::rich::Wording)
                .before(crate::ui::fade::Fading)
                .before(UiSystems::Content),
        )
        .add_systems(
            Update,
            (
                // Before a screen built again takes its rows; once what is typed is known.
                lists::arrange.after(crate::ui::search::tell),
                (view::rescale, room::follow.in_set(ScreenRoom)).chain(),
                lists::follow.before(LongLists::Plan),
                lists::build.in_set(LongLists::Build),
                // What is built in this frame says what it has to in it.
                (
                    view::sync.after(LongLists::Place),
                    lists::draw_icons,
                    inputs::draw,
                    inputs::reach,
                    inputs::tell_refusals,
                    keys::keep_stops,
                )
                    .chain()
                    .in_set(ScreenView),
                // Nested: a tuple has at most twenty.
                (
                    catalogue::follow,
                    catalogue::draw.in_set(ScreenView),
                    catalogue::draw_tabs.in_set(ScreenView),
                    catalogue::drag,
                )
                    .chain(),
                // Before what shows the stacks: they lack what is in hand.
                (pick::drag, pick::keep).chain(),
                slots::fill_slots.in_set(ScreenView),
                made::follow,
                made::draw.in_set(ScreenView),
                made::drag,
                book::follow,
                book::draw.in_set(ScreenView),
                book::draw_tabs.in_set(ScreenView),
                book::ghosts.in_set(ScreenView),
                pick::mark_picked,
                (pick::hand::draw, pick::hand::follow)
                    .chain()
                    .in_set(Tooltips),
                tip::name_hovered.in_set(Tooltips),
                tip::place_tip.in_set(Tooltips),
            )
                .chain()
                .before(crate::ui::button::ButtonFaces)
                .in_set(ClientSet::Ui),
        )
        .add_systems(
            Update,
            (
                (
                    server::ask_with_key.run_if(crate::player::input_gate::player_controls_active),
                    server::close_with_key.run_if(crate::player::input_gate::nothing_typed),
                    catalogue::take_with_key.run_if(crate::player::input_gate::nothing_typed),
                )
                    .chain()
                    .in_set(ClientSet::Controls),
                (
                    // A choice before the press that follows it.
                    server::tell_inputs,
                    server::tell_actions,
                    server::tell_closed,
                    // Before what is told in this frame, which begins now.
                    server::run_numbers,
                    server::follow_server,
                    server::draw,
                )
                    .chain()
                    // Both write the open screen's state.
                    .before(preview::answer)
                    .before(lists::arrange)
                    .in_set(ClientSet::Ui),
            ),
        )
        .add_plugins(preview::plugin);
}
