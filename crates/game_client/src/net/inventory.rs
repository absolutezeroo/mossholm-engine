//! The local player's inventory, and the container its screen shows (ADR 0088), as the server
//! last told them (ADR 0025): copies, changed only by the server's messages. What the server tells of screens (ADR 0071) is passed on to
//! `screens`, and what the player asks of them is sent from here.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_content::screens::ScreenDefs;
use game_net::IntentChannel;
use game_protocol::{
    BoundedList, ClientIntent, Container, FIRST_WORN_SLOT, InputAnswer, InputValue, Label,
    ListExtent, MAX_GONE_ROWS, MAX_SLOT_CHANGES, RecipeStop, RowNumber, RowsBytes, ScreenValue,
    Seen, SlotAction, SlotChange, SlotRef, UiToClient, WireStack,
};
use game_sim::Items;
use game_voxel::ItemTypeId;
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageReceiver, MessageSender};

use crate::cooldowns::Cooldowns;
use crate::session::ToldDisplays;

/// The definitions of the server's screens, from its registry snapshot: a screen's number is
/// its place among them.
#[derive(Resource, Clone, Default, Debug)]
pub(crate) struct ServerScreens(pub ScreenDefs);

/// What the server told of its screens.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub(crate) enum ScreenTold {
    Open {
        session: u16,
        screen: u16,
    },
    Value {
        session: u16,
        value: u8,
        now: ScreenValue,
    },
    Close {
        session: u16,
    },
    /// The number goes evenly from one to the other in so many server ticks.
    Course {
        session: u16,
        value: u8,
        from: i32,
        to: i32,
        ticks: u32,
    },
    /// An input holds this, the answer to what the player gave it or set by the server.
    Input {
        session: u16,
        input: u8,
        now: InputValue,
        answer: Option<InputAnswer>,
    },
    /// An option of an input is refused, for the reason of that place, or allowed again.
    Option {
        session: u16,
        input: u8,
        option: u8,
        refused: Option<u8>,
    },
    /// What an action commits the player to.
    Offer {
        session: u16,
        action: u8,
        offer: Option<u32>,
    },
    /// A list is empty, and its rows come.
    ListShown {
        session: u16,
        list: u8,
    },
    /// Rows of a list, new or changed; with `loaded`, all there were have come.
    ListRows {
        session: u16,
        list: u8,
        loaded: bool,
        rows: RowsBytes,
    },
    /// Rows of a list are there no more.
    ListGone {
        session: u16,
        list: u8,
        rows: BoundedList<RowNumber, MAX_GONE_ROWS>,
    },
    /// What became of the recipe asked for there.
    Made {
        session: u16,
        made: RecipeMade,
    },
}

/// How often a recipe was made, and why not more when it was fewer than asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct RecipeMade {
    pub(crate) recipe: u16,
    pub(crate) times: u16,
    pub(crate) stop: Option<RecipeStop>,
}

/// What the player asks of screens.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub(crate) enum ScreenRequest {
    OpenInventory,
    Slot(SlotAction),
    Action {
        session: u16,
        action: u8,
    },
    Input {
        session: u16,
        input: u8,
        value: InputValue,
    },
    Confirm {
        session: u16,
        action: u8,
        offer: u32,
    },
    Close {
        session: u16,
    },
}

/// What the server last told of this player's inventory.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub struct InventoryMirror {
    /// `None` until the server has sent it.
    revision: Option<u32>,
    stacks: BTreeMap<u16, WireStack>,
    /// The container of the screen the server opened, once told.
    container: Option<ContainerCopy>,
    /// What is told of the stacks of a mark ([`WireStack::mark`]).
    labels: BTreeMap<u32, Label>,
    /// How often the server sent all the stacks of a holder again.
    times_whole: u32,
}

/// Labels kept past which those of no stack held are dropped.
const MOST_LABELS: usize = 512;

#[derive(Default, Clone, PartialEq, Eq, Debug)]
struct ContainerCopy {
    /// The screen session that shows it.
    session: u16,
    revision: u32,
    stacks: BTreeMap<u16, WireStack>,
}

fn change(stacks: &mut BTreeMap<u16, WireStack>, clear: bool, changes: &[SlotChange]) {
    if clear {
        stacks.clear();
    }
    for change in changes {
        match change.stack {
            Some(stack) => stacks.insert(change.slot, stack),
            None => stacks.remove(&change.slot),
        };
    }
}

impl InventoryMirror {
    #[cfg(test)]
    pub(crate) fn with(revision: u32, stacks: impl IntoIterator<Item = (u16, WireStack)>) -> Self {
        Self {
            revision: Some(revision),
            stacks: stacks.into_iter().collect(),
            container: None,
            labels: BTreeMap::new(),
            times_whole: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn showing(
        mut self,
        session: u16,
        revision: u32,
        stacks: impl IntoIterator<Item = (u16, WireStack)>,
    ) -> Self {
        self.container = Some(ContainerCopy {
            session,
            revision,
            stacks: stacks.into_iter().collect(),
        });
        self
    }

    /// The type of every stack held, the container's included.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = ItemTypeId> {
        let theirs = self.container.iter().flat_map(|copy| copy.stacks.values());
        self.stacks.values().chain(theirs).map(|stack| stack.kind)
    }

    /// The screen session whose container is held, if one is.
    pub(crate) fn session(&self) -> Option<u16> {
        self.container.as_ref().map(|copy| copy.session)
    }

    /// The stack of the inventory or of the container, as `slot` says.
    pub(crate) fn at(&self, slot: SlotRef) -> Option<&WireStack> {
        match slot.container {
            Container::Player => self.get(slot.slot),
            Container::Screen { session } => self.copy(session)?.stacks.get(&slot.slot),
        }
    }

    /// What the client sees in `slot`, if anything: what the server is told it acts on.
    pub(crate) fn seen(&self, slot: SlotRef) -> Option<Seen> {
        let stack = self.at(slot)?;
        Some(Seen {
            at: slot,
            item: stack.item,
            count: stack.count,
            revision: self.revision_of(slot.container)?,
        })
    }

    /// The revision of what was last told of `container`, `None` before anything was.
    pub(crate) fn revision_of(&self, container: Container) -> Option<u32> {
        match container {
            Container::Player => self.revision,
            Container::Screen { session } => Some(self.copy(session)?.revision),
        }
    }

    /// How often the server sent all the stacks of a holder: so it answers an action it refused, the
    /// revision staying the same.
    pub(crate) fn times_whole(&self) -> u32 {
        self.times_whole
    }

    fn copy(&self, session: u16) -> Option<&ContainerCopy> {
        self.container
            .as_ref()
            .filter(|copy| copy.session == session)
    }

    /// The revision of what the server last told, `None` before it told anything.
    pub fn revision(&self) -> Option<u32> {
        self.revision
    }

    /// The stack in `slot`, if any.
    pub fn get(&self, slot: u16) -> Option<&WireStack> {
        self.stacks.get(&slot)
    }

    /// Every stack the player carries, in slot order: not what it wears, which nothing is made or paid with.
    pub fn iter(&self) -> impl Iterator<Item = (u16, &WireStack)> {
        (self.stacks.range(..FIRST_WORN_SLOT)).map(|(&slot, stack)| (slot, stack))
    }

    /// What is told of a stack of that mark: what mods show on it, and what it is improved by.
    pub(crate) fn label(&self, mark: u32) -> Option<&Label> {
        self.labels.get(&mark)
    }

    /// Whether a stack of that mark is improved by something this world's packs have.
    pub(crate) fn is_improved(&self, mark: u32) -> bool {
        self.label(mark).is_some_and(|label| {
            let mut improved = label.improved.as_slice().iter();
            improved.any(|one| one.number.is_some())
        })
    }

    /// Only once many, and after the last message of what the server tells at once (`told`
    /// changes, fewer than a full one): a label comes before the slots that hold its mark, and
    /// the server does not send it again while it thinks it held.
    fn drop_unused_labels(&mut self, told: usize) {
        if told >= MAX_SLOT_CHANGES || self.labels.len() <= MOST_LABELS {
            return;
        }
        let container = self.container.iter().flat_map(|copy| copy.stacks.values());
        let held: BTreeSet<u32> = (self.stacks.values().chain(container))
            .map(|stack| stack.mark)
            .collect();
        self.labels.retain(|mark, _| held.contains(mark));
    }

    /// Applies what is of the inventory; what is of a screen is given back.
    pub(crate) fn apply(&mut self, message: UiToClient) -> Option<ScreenTold> {
        if matches!(message, UiToClient::Slots { clear: true, .. }) {
            self.times_whole = self.times_whole.wrapping_add(1);
        }
        match message {
            UiToClient::Slots {
                container: Container::Player,
                revision,
                clear,
                changes,
            } => {
                change(&mut self.stacks, clear, changes.as_slice());
                self.revision = Some(revision);
                self.drop_unused_labels(changes.as_slice().len());
                None
            }
            UiToClient::Slots {
                container: Container::Screen { session },
                revision,
                clear,
                changes,
            } => {
                let copy = self.container.take().filter(|copy| copy.session == session);
                let mut copy = copy.unwrap_or_else(|| ContainerCopy {
                    session,
                    ..ContainerCopy::default()
                });
                change(&mut copy.stacks, clear, changes.as_slice());
                copy.revision = revision;
                self.container = Some(copy);
                self.drop_unused_labels(changes.as_slice().len());
                None
            }
            UiToClient::Label { mark, label } => {
                self.labels.insert(mark, label);
                None
            }
            // Of the player, not of what it holds: `apply_inventory_messages` keeps them.
            UiToClient::Cooldown { .. }
            | UiToClient::DisplayShown { .. }
            | UiToClient::DisplayValue { .. } => None,
            UiToClient::OpenScreen { session, screen } => {
                // Its container, if it has one, is told after.
                self.container = None;
                Some(ScreenTold::Open { session, screen })
            }
            UiToClient::ScreenValue {
                session,
                value,
                now,
            } => Some(ScreenTold::Value {
                session,
                value,
                now,
            }),
            UiToClient::CloseScreen { session } => {
                self.container = self.container.take().filter(|copy| copy.session != session);
                Some(ScreenTold::Close { session })
            }
            UiToClient::ScreenCourse {
                session,
                value,
                from,
                to,
                ticks,
            } => Some(ScreenTold::Course {
                session,
                value,
                from,
                to,
                ticks,
            }),
            UiToClient::ScreenInput {
                session,
                input,
                now,
                answer,
            } => Some(ScreenTold::Input {
                session,
                input,
                now,
                answer,
            }),
            UiToClient::ScreenOption {
                session,
                input,
                option,
                refused,
            } => Some(ScreenTold::Option {
                session,
                input,
                option,
                refused,
            }),
            UiToClient::ScreenOffer {
                session,
                action,
                offer,
            } => Some(ScreenTold::Offer {
                session,
                action,
                offer,
            }),
            UiToClient::ListShown {
                session,
                list,
                extent: ListExtent::Whole,
            } => Some(ScreenTold::ListShown { session, list }),
            UiToClient::ListRows {
                session,
                list,
                loaded,
                rows,
            } => Some(ScreenTold::ListRows {
                session,
                list,
                loaded,
                rows,
            }),
            UiToClient::ListGone {
                session,
                list,
                rows,
            } => Some(ScreenTold::ListGone {
                session,
                list,
                rows,
            }),
            UiToClient::RecipeMade {
                session,
                recipe,
                times,
                stop,
            } => Some(ScreenTold::Made {
                session,
                made: RecipeMade {
                    recipe,
                    times,
                    stop,
                },
            }),
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<InventoryMirror>(app);
    crate::session::reset_on_leave::<ServerScreens>(app);
    crate::session::reset_on_leave::<ToldDisplays>(app);
    crate::cooldowns::plugin(app);
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<InventoryMirror>()
        .init_resource::<ServerScreens>()
        .init_resource::<ToldDisplays>()
        .add_message::<ScreenTold>()
        .add_message::<ScreenRequest>()
        .add_systems(
            Update,
            (
                apply_inventory_messages.in_set(crate::schedule::ClientSet::Receive),
                send_screen_requests
                    .in_set(crate::schedule::ClientSet::Send)
                    // One message sender: the requests go in a fixed order.
                    .after(super::appearance::send_appearance),
            ),
        );
}

fn apply_inventory_messages(
    mut links: Query<'_, '_, &mut MessageReceiver<UiToClient>>,
    mut mirror: ResMut<'_, InventoryMirror>,
    mut told: MessageWriter<'_, ScreenTold>,
    mut cooldowns: ResMut<'_, Cooldowns>,
    mut displays: ResMut<'_, ToldDisplays>,
    screens: Res<'_, ServerScreens>,
    items: Option<Res<'_, Items>>,
) {
    for mut receiver in &mut links {
        for message in receiver.receive() {
            match message {
                UiToClient::Cooldown { item, since, until } => {
                    if let Some(items) = &items {
                        cooldowns.tell(items, item, (since, until));
                    }
                }
                UiToClient::DisplayShown { screen, shown } => {
                    displays.show(&screens.0, screen, shown);
                }
                UiToClient::DisplayValue { screen, value, now } => {
                    displays.set(&screens.0, (screen, value), now);
                }
                message => {
                    if let Some(screen) = mirror.apply(message) {
                        told.write(screen);
                    }
                }
            }
        }
    }
}

/// Sends each request on the connection's intent channel (reliable, ordered).
pub(super) fn send_screen_requests(
    mut requests: MessageReader<'_, '_, ScreenRequest>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
) {
    for request in requests.read() {
        let Ok(mut sender) = senders.single_mut() else {
            debug!(?request, "no connection: screen request not sent");
            continue;
        };
        sender.send::<IntentChannel>(match request.clone() {
            ScreenRequest::OpenInventory => ClientIntent::OpenInventory,
            ScreenRequest::Slot(action) => ClientIntent::Slot(action),
            ScreenRequest::Action { session, action } => {
                ClientIntent::ScreenAction { session, action }
            }
            ScreenRequest::Input {
                session,
                input,
                value,
            } => ClientIntent::ScreenInput {
                session,
                input,
                value,
            },
            ScreenRequest::Confirm {
                session,
                action,
                offer,
            } => ClientIntent::ScreenConfirm {
                session,
                action,
                offer,
            },
            ScreenRequest::Close { session } => ClientIntent::CloseScreen { session },
        });
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use game_protocol::{BoundedList, ItemId};

    use super::*;

    #[test]
    fn a_label_is_kept_under_its_mark_past_a_whole_resend() {
        let mut mirror = InventoryMirror::default();
        let label = Label {
            bar: Some(1),
            ..Label::default()
        };
        mirror.apply(UiToClient::Label {
            mark: 3,
            label: label.clone(),
        });
        mirror.apply(UiToClient::Slots {
            container: Container::Player,
            revision: 1,
            clear: true,
            changes: BoundedList::default(),
        });
        assert_eq!(mirror.label(3), Some(&label));
        assert_eq!(mirror.label(4), None);
    }

    fn stack(count: u16) -> WireStack {
        WireStack {
            kind: ItemTypeId(0),
            item: ItemId::new(1).unwrap(),
            count: NonZeroU16::new(count).unwrap(),
            wear: 0,
            mark: 0,
        }
    }

    fn slots(revision: u32, clear: bool, changes: &[(u16, Option<u16>)]) -> UiToClient {
        let changes = changes
            .iter()
            .map(|&(slot, count)| SlotChange {
                slot,
                stack: count.map(stack),
            })
            .collect();
        UiToClient::Slots {
            container: Container::Player,
            revision,
            clear,
            changes: BoundedList::new(changes).unwrap(),
        }
    }

    fn held(mirror: &InventoryMirror) -> Vec<(u16, u16)> {
        mirror
            .iter()
            .map(|(slot, stack)| (slot, stack.count.get()))
            .collect()
    }

    #[test]
    fn what_is_worn_is_shown_and_not_carried() {
        let stack = |item| WireStack {
            kind: ItemTypeId(0),
            item: ItemId::new(item).unwrap(),
            count: NonZeroU16::MIN,
            wear: 0,
            mark: 0,
        };
        let mirror = InventoryMirror::with(1, [(3, stack(1)), (FIRST_WORN_SLOT, stack(2))]);
        let carried: Vec<u16> = mirror.iter().map(|(slot, _)| slot).collect();
        assert_eq!(carried, [3]);
        assert!(mirror.get(FIRST_WORN_SLOT).is_some());
        // Its pictures are wanted all the same.
        assert_eq!(mirror.kinds().count(), 2);
    }

    #[test]
    fn the_copy_follows_what_the_server_tells_in_order() {
        let mut mirror = InventoryMirror::default();
        assert_eq!(mirror.revision(), None);
        mirror.apply(slots(0, true, &[(0, Some(1)), (3, Some(9))]));
        mirror.apply(slots(0, false, &[(5, Some(2))]));
        assert_eq!(held(&mirror), [(0, 1), (3, 9), (5, 2)]);
        mirror.apply(slots(1, false, &[(0, None), (3, Some(8))]));
        assert_eq!(
            (mirror.revision(), held(&mirror)),
            (Some(1), vec![(3, 8), (5, 2)])
        );
        // Sent whole again (a resync): nothing of the old copy stays.
        mirror.apply(slots(2, true, &[(1, Some(4))]));
        assert_eq!((mirror.revision(), held(&mirror)), (Some(2), vec![(1, 4)]));
        // A screen's container is not the player's inventory.
        let theirs = |session, revision, count| UiToClient::Slots {
            container: Container::Screen { session },
            revision,
            clear: false,
            changes: BoundedList::new(vec![SlotChange {
                slot: 0,
                stack: Some(stack(count)),
            }])
            .unwrap(),
        };
        let first = |session| SlotRef {
            container: Container::Screen { session },
            slot: 0,
        };
        mirror.apply(theirs(1, 9, 7));
        assert_eq!((mirror.revision(), held(&mirror)), (Some(2), vec![(1, 4)]));
        assert_eq!(mirror.at(first(1)).map(|stack| stack.count.get()), Some(7));
        assert_eq!(mirror.revision_of(first(1).container), Some(9));
        // Only that session's: another's replaces it.
        assert_eq!(mirror.at(first(2)), None);
        mirror.apply(theirs(2, 0, 3));
        assert_eq!(mirror.at(first(1)), None);
        // It goes with its screen.
        mirror.apply(UiToClient::CloseScreen { session: 2 });
        assert_eq!(mirror.session(), None);
        // What is of a screen is passed on.
        assert_eq!(
            mirror.apply(UiToClient::OpenScreen {
                session: 1,
                screen: 0
            }),
            Some(ScreenTold::Open {
                session: 1,
                screen: 0
            })
        );
    }
}
