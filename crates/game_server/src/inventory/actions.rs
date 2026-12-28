//! What a slot action does (ADR 0025): checked against the inventory, and the open container
//! (ADR 0088), as the server holds them, then worked out in full as item operations before
//! anything is journaled or changed, so a refused action changes nothing. [`apply_across`] does
//! to the two what the database does with the same operation. What is made in a grid is worked out in
//! `crafting`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;

use game_content::items::{AtEnd, Durability, HeldItems, ItemRegistry};
use game_content::recipes::RecipeTable;
use game_content::screens::SlotHolder;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack};
use game_protocol::{
    Container, FIRST_GRID_SLOT, FIRST_WORN_SLOT, ItemId, RecipeStop, Seen, SlotAction, SlotRef,
};

use super::chances::Drawn;
use super::{HeldStack, Inventory, StackData, Takes};

mod catalogue;
mod crafting;

pub(super) use crafting::{Anywhere, Bench};

/// Why a slot action does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rejected {
    /// What the client saw is not what the server holds: it is sent the inventory again.
    Stale,
    /// A slot or a count out of range, a container no open screen has, or a slot that cannot
    /// take the stack.
    Invalid,
    /// Not answered yet: quick stack.
    NotYet,
    /// Nothing can lie where the player is, or nothing more; or what is made has nowhere to go.
    NoRoom,
    /// The player does not hold what the recipe takes.
    Lacking,
    /// No id left for a new stack.
    NoIds,
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The entity holds no inventory: not a player, or gone (INV-27).
    NoInventory,
    /// A mod's script keeps the container as it is, or a slot does not take the stack.
    Refused,
}

/// What an action comes to.
#[derive(PartialEq, Eq, Debug)]
pub(super) enum Planned {
    /// The operations to journal and apply, in order.
    Ops(Vec<ItemOp>),
    /// As [`Self::Ops`], of a recipe made.
    Made(Vec<ItemOp>, Made),
    /// The hotbar slot the player now holds.
    Select(u16),
}

/// How often a recipe was made, and why not more when it is fewer than asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Made {
    pub(super) times: u16,
    pub(super) stop: Option<RecipeStop>,
}

impl Rejected {
    /// What a client is told of a recipe refused for this.
    pub(super) fn of_recipe(self) -> RecipeStop {
        match self {
            Self::Lacking => RecipeStop::Lacking,
            Self::NoRoom => RecipeStop::NoRoom,
            Self::Invalid => RecipeStop::NotHere,
            Self::Stale => RecipeStop::Changed,
            Self::Refused => RecipeStop::Refused,
            Self::NotYet | Self::NoIds | Self::NotSaving | Self::NoInventory => RecipeStop::NotNow,
        }
    }
}

/// The screen a player has open, as its actions go by it; the default with none open.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct OpenScreen {
    /// [`Rules::groups`].
    pub(super) groups: Vec<(SlotHolder, u16)>,
    /// [`Rules::shown`].
    pub(super) worn: Vec<u16>,
    pub(super) grid: Option<OpenGrid>,
    /// What the slots of the block that it shows take.
    pub(super) takes: Takes,
    /// [`Rules::catalogue`], whatever is open.
    pub(super) catalogue: bool,
}

/// The grid of an open screen: the player's slots from [`FIRST_GRID_SLOT`], row by row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct OpenGrid {
    pub(super) columns: u16,
    pub(super) count: u16,
    /// The numbers of the kinds of place it is.
    pub(super) kinds: Vec<u16>,
}

/// What an action is judged by.
pub(super) struct Rules<'a> {
    pub(super) items: &'a ItemRegistry,
    /// [`super::InventoryLimits::slots`].
    pub(super) slots: u16,
    /// The groups of the player's open screen, as who holds each and its slot count: each
    /// holder's follow one another from its slot 0. Empty with no screen open. The player's
    /// first is the one the held slot is in.
    pub(super) groups: &'a [(SlotHolder, u16)],
    /// The slots where things are worn that it shows, by number.
    pub(super) shown: &'a [u16],
    /// Where the items are worn: nowhere without it.
    pub(super) worn: Option<&'a HeldItems>,
    /// The grid of that screen, if it has one.
    pub(super) grid: Option<&'a OpenGrid>,
    pub(super) recipes: Option<&'a RecipeTable>,
    /// Whether the player takes any item and makes stacks go, by its mode.
    pub(super) catalogue: bool,
    /// What is given by chance of what is made.
    pub(super) drawn: Drawn,
    pub(super) owner: ItemOwner,
    /// The container the open screen shows, if it shows one.
    pub(super) other: Option<Other<'a>>,
    /// Where what is thrown lies, if it may.
    pub(super) ground: Option<ItemSlot>,
}

/// An open container, as actions are judged.
#[derive(Clone, Copy)]
pub(super) struct Other<'a> {
    /// What its slots take.
    pub(super) takes: &'a Takes,
    /// The screen session whose slots it is.
    pub(super) session: u16,
    pub(super) inventory: &'a Inventory,
    pub(super) owner: ItemOwner,
    /// The slots its screen counts.
    pub(super) slots: u16,
    /// The most one of them holds, where it is what is inside a stack.
    pub(super) per_slot: Option<u16>,
}

/// What `action` does to `inventory`. `new_id` gives the id of each stack it makes.
pub(super) fn plan(
    inventory: &Inventory,
    rules: &Rules<'_>,
    action: &SlotAction,
    mut new_id: impl FnMut() -> Option<ItemId>,
) -> Result<Planned, Rejected> {
    let judge = Judge { inventory, rules };
    let mut made = None;
    let ops = match action {
        SlotAction::Move { from, to, count } => {
            let (of, held, from) = judge.source(from)?;
            let (side, to) = judge.target(*to)?;
            if side.at(to) == from.at || *count > from.quantity {
                return Err(Rejected::Invalid);
            }
            // One of a stack is put on, the rest stays.
            let one = side.is_worn(to).then_some(NonZeroU16::MIN);
            let moved = one.unwrap_or(*count);
            // As much of it as such a slot holds.
            let moved = match side.inventory.get(to) {
                None => judge.room_for(from.at.owner, &side, held, moved),
                Some(_) => Some(moved),
            };
            let moved = moved.ok_or(Rejected::Invalid)?;
            let op = match side.inventory.get(to) {
                None if moved == from.quantity => ItemOp::Move {
                    from,
                    to: side.at(to),
                },
                None => ItemOp::Split {
                    from,
                    count: moved,
                    into: new_id().ok_or(Rejected::NoIds)?,
                    to: side.at(to),
                },
                Some(other) if held.stacks_with(other) => {
                    let count = judge
                        .fitting(&side, other, *count)
                        .ok_or(Rejected::Invalid)?;
                    ItemOp::Merge {
                        from,
                        into: side.stack(to, other),
                        count,
                    }
                }
                // One type but two things: the client sees one kind, and a whole stack put onto
                // the other means they change places.
                Some(other)
                    if other.name == held.name
                        && *count == from.quantity
                        && of.has(from.at.slot) =>
                {
                    ItemOp::Swap {
                        a: from,
                        b: side.stack(to, other),
                    }
                }
                Some(_) => return Err(Rejected::Invalid),
            };
            vec![op]
        }
        SlotAction::Split { from, over } => {
            let (_, held, from) = judge.source(from)?;
            judge.split(held, from, over.as_slice(), &mut new_id)?
        }
        SlotAction::Merge { into } => {
            let (side, held, into) = judge.source(into)?;
            judge.gather(side, held, into)?
        }
        SlotAction::Swap { from, to } => {
            let (side, _, from) = judge.source(from)?;
            let (there, to) = judge.target(*to)?;
            // A stack past the inventory's slots stays out of them: nothing goes there.
            if there.at(to) == from.at || !side.has(from.at.slot) {
                return Err(Rejected::Invalid);
            }
            let op = match there.inventory.get(to) {
                Some(other) => ItemOp::Swap {
                    a: from,
                    b: there.stack(to, other),
                },
                None => ItemOp::Move {
                    from,
                    to: there.at(to),
                },
            };
            vec![op]
        }
        SlotAction::SelectHotbar { slot } => {
            let slot = u16::from(*slot);
            return (slot < rules.slots)
                .then_some(Planned::Select(slot))
                .ok_or(Rejected::Invalid);
        }
        SlotAction::QuickMove { from } => {
            let (_, held, from) = judge.source(from)?;
            judge.quick_move(held, from, &mut new_id)?
        }
        SlotAction::Sort { container } => judge.sort(judge.side(*container)?)?,
        SlotAction::Drop { from, count } => {
            let (_, held, from) = judge.source(from)?;
            let count = *count;
            if count > from.quantity {
                return Err(Rejected::Invalid);
            }
            // Out of a holder, whose slots may hold more, one stack at most.
            let count = (judge.room_for(from.at.owner, &judge.own(), held, count))
                .ok_or(Rejected::Invalid)?;
            let to = rules.ground.ok_or(Rejected::NoRoom)?;
            let op = if count == from.quantity {
                ItemOp::Move { from, to }
            } else {
                ItemOp::Split {
                    from,
                    count,
                    into: new_id().ok_or(Rejected::NoIds)?,
                    to,
                }
            };
            vec![op]
        }
        SlotAction::Craft { recipe, times, to } => {
            let (ops, how) = judge.craft((*recipe, *times, *to), &mut new_id)?;
            made = Some(how);
            ops
        }
        SlotAction::FillGrid { recipe, times } => {
            judge.fill_grid((*recipe, *times), &mut new_id)?
        }
        SlotAction::QuickStack => return Err(Rejected::NotYet),
        SlotAction::Take {
            item,
            count,
            to,
            revision,
        } => {
            let to = to.map(|to| (to, *revision));
            judge.take_new((*item, *count), to, &mut new_id)?
        }
        SlotAction::Discard { from, count } => judge.discard(from, *count)?,
        SlotAction::DiscardAll { revision } => judge.discard_all(*revision)?,
    };
    if !judge.goes_in(&ops) || !judge.suits_holder(&ops) {
        return Err(Rejected::Refused);
    }
    Ok(match made {
        Some(made) => Planned::Made(ops, made),
        None => Planned::Ops(ops),
    })
}

/// The slots of one group of the open screen.
type Group = std::ops::Range<u16>;

/// One holder of stacks an action reaches: the player, or the open container.
#[derive(Clone, Copy)]
struct Side<'a> {
    inventory: &'a Inventory,
    owner: ItemOwner,
    slots: u16,
    /// How many slots of a grid it has too, from [`FIRST_GRID_SLOT`].
    grid: u16,
    /// Whether things are worn there, from [`FIRST_WORN_SLOT`]: [`Judge::goes_in`] says which goes where.
    wears: bool,
    /// [`Other::per_slot`].
    per_slot: Option<u16>,
}

impl Side<'_> {
    /// Whether a stack may be put in `slot`.
    fn has(&self, slot: u16) -> bool {
        slot < self.slots || self.grid_slots().contains(&slot) || self.is_worn(slot)
    }

    fn is_worn(&self, slot: u16) -> bool {
        self.wears && slot >= FIRST_WORN_SLOT
    }

    fn grid_slots(&self) -> Group {
        FIRST_GRID_SLOT..FIRST_GRID_SLOT.saturating_add(self.grid)
    }

    fn at(&self, slot: u16) -> ItemSlot {
        ItemSlot {
            owner: self.owner,
            slot,
        }
    }

    fn stack(&self, slot: u16, held: &HeldStack) -> Stack {
        Stack {
            item: held.item,
            at: self.at(slot),
            quantity: held.quantity,
        }
    }
}

struct Judge<'a> {
    inventory: &'a Inventory,
    rules: &'a Rules<'a>,
}

impl<'a> Judge<'a> {
    /// Whether what `ops` put in the slots of the open container is what these take, what only goes from
    /// one to another of a kind being there already; and whether what they put on is one item, in a slot it
    /// is worn in.
    fn goes_in(&self, ops: &[ItemOp]) -> bool {
        let theirs = self.rules.other.map(|other| other.inventory);
        let held = (self.inventory.all()).chain(theirs.into_iter().flat_map(Inventory::iter));
        let mut names: BTreeMap<ItemId, &str> = held
            .map(|(_, held)| (held.item, held.name.as_str()))
            .collect();
        let own = self.own();
        let one = |count: NonZeroU16| count == NonZeroU16::MIN;
        // `alone`: it is one item, and nothing is there.
        let goes = |name: Option<&&str>, from: Option<ItemSlot>, to: ItemSlot, alone: bool| {
            if to.owner == own.owner && own.is_worn(to.slot) {
                return alone && name.is_some_and(|name| self.is_worn_in(name, to.slot));
            }
            let Some(other) =
                (self.rules.other).filter(|other| other.owner == to.owner && !other.takes.all())
            else {
                return true;
            };
            let within = from.filter(|from| from.owner == other.owner);
            within.is_some_and(|from| other.takes.alike(from.slot, to.slot))
                || name.is_some_and(|name| other.takes.takes(to.slot, name, self.rules.items))
        };
        ops.iter().all(|op| match op {
            ItemOp::Move { from, to } => goes(
                names.get(&from.item),
                Some(from.at),
                *to,
                one(from.quantity),
            ),
            ItemOp::Split {
                from,
                count,
                into,
                to,
            } => {
                let name = names.get(&from.item).copied();
                names.extend(name.map(|name| (*into, name)));
                goes(name.as_ref(), Some(from.at), *to, one(*count))
            }
            ItemOp::Merge { from, into, .. } => {
                goes(names.get(&from.item), Some(from.at), into.at, false)
            }
            ItemOp::Swap { a, b } => {
                goes(names.get(&a.item), Some(a.at), b.at, one(a.quantity))
                    && goes(names.get(&b.item), Some(b.at), a.at, one(b.quantity))
            }
            ItemOp::Create { stack, name } => {
                goes(Some(&name.as_str()), None, stack.at, one(stack.quantity))
            }
            ItemOp::Add { into, .. } => goes(names.get(&into.item), None, into.at, false),
            ItemOp::Destroy { .. }
            | ItemOp::Wear { .. }
            | ItemOp::SetData { .. }
            | ItemOp::Turn { .. }
            | ItemOp::Mend { .. } => true,
        })
    }

    /// Whether `ops` leave a stack that holds stacks as one may be, when it is what the open screen shows: it is
    /// not moved with what is inside it, takes nothing that holds stacks, and no slot of it or of its player gets
    /// more than it holds.
    fn suits_holder(&self, ops: &[ItemOp]) -> bool {
        let Some((holder, other)) = self.other().and_then(|other| match other.owner {
            ItemOwner::Item(holder) => Some((holder, other)),
            _ => None,
        }) else {
            return true;
        };
        if !(ops.iter()).any(|op| op.owners().contains(&other.owner)) {
            return true;
        }
        let own = self.own();
        let held: BTreeMap<ItemId, &HeldStack> = (self.inventory.all())
            .chain(other.inventory.iter())
            .map(|(_, held)| (held.item, held))
            .collect();
        let goes = |item: ItemId, from: ItemOwner, to: ItemOwner, count: NonZeroU16| {
            if item == holder {
                return false;
            }
            if from == to {
                return true;
            }
            let Some(held) = held.get(&item) else {
                return false;
            };
            if to == other.owner {
                !held.holds_stacks()
                    && (self.most(&other, &held.name)).is_some_and(|most| count.get() <= most)
            } else {
                // One of a type the content lost may come out whole.
                from != other.owner
                    || (self.most(&own, &held.name)).is_none_or(|most| count.get() <= most)
            }
        };
        ops.iter().all(|op| match op {
            ItemOp::Move { from, to } => goes(from.item, from.at.owner, to.owner, from.quantity),
            ItemOp::Split {
                from, count, to, ..
            } => goes(from.item, from.at.owner, to.owner, *count),
            ItemOp::Merge { from, into, count } => {
                let after = into.quantity.saturating_add(count.get());
                goes(from.item, from.at.owner, into.at.owner, after)
            }
            ItemOp::Swap { a, b } => {
                goes(a.item, a.at.owner, b.at.owner, a.quantity)
                    && goes(b.item, b.at.owner, a.at.owner, b.quantity)
            }
            ItemOp::Create { stack, name } if stack.at.owner == other.owner => {
                (self.most(&other, name)).is_some_and(|most| stack.quantity.get() <= most)
            }
            ItemOp::Add { into, count } if into.at.owner == other.owner => {
                let after = into.quantity.saturating_add(count.get());
                (held
                    .get(&into.item)
                    .and_then(|held| self.most(&other, &held.name)))
                .is_some_and(|most| after.get() <= most)
            }
            _ => true,
        })
    }

    /// Whether the items `name` are worn in the player's slot `slot`.
    fn is_worn_in(&self, name: &str, slot: u16) -> bool {
        let places = self.rules.worn.and_then(|worn| worn.places_of(name));
        let number = slot.checked_sub(FIRST_WORN_SLOT);
        (places.zip(number)).is_some_and(|(places, number)| places.contains(&number))
    }

    fn own(&self) -> Side<'a> {
        Side {
            inventory: self.inventory,
            owner: self.rules.owner,
            slots: self.rules.slots,
            grid: self.rules.grid.map_or(0, |grid| grid.count),
            wears: true,
            per_slot: None,
        }
    }

    fn other(&self) -> Option<Side<'a>> {
        self.rules.other.map(|other| Side {
            inventory: other.inventory,
            owner: other.owner,
            slots: other.slots,
            grid: 0,
            wears: false,
            per_slot: other.per_slot,
        })
    }

    /// The holder `container` names: the open container only by its own session.
    fn side(&self, container: Container) -> Result<Side<'a>, Rejected> {
        match container {
            Container::Player => Ok(self.own()),
            Container::Screen { session } => self
                .rules
                .other
                .filter(|other| other.session == session)
                .and_then(|_| self.other())
                .ok_or(Rejected::Invalid),
        }
    }

    /// The stack the client says it sees, if that is what the server holds there.
    fn source(&self, seen: &Seen) -> Result<(Side<'a>, &'a HeldStack, Stack), Rejected> {
        let side = self.side(seen.at.container)?;
        // A container shows no slot past those it counts; the player's own stacks past its
        // slots may still be taken out of them.
        if seen.at.container != Container::Player && seen.at.slot >= side.slots {
            return Err(Rejected::Invalid);
        }
        let held = side
            .inventory
            .get(seen.at.slot)
            .filter(|held| {
                seen.revision == side.inventory.revision()
                    && held.item == seen.item
                    && held.quantity == seen.count
            })
            .ok_or(Rejected::Stale)?;
        Ok((side, held, side.stack(seen.at.slot, held)))
    }

    /// Whether the slot `slot` of `side` takes the items `name`.
    fn may_hold(&self, side: &Side<'_>, slot: u16, name: &str) -> bool {
        let other = self.rules.other.filter(|other| other.owner == side.owner);
        other.is_none_or(|other| other.takes.takes(slot, name, self.rules.items))
    }

    /// A slot a stack may be put in.
    fn target(&self, to: SlotRef) -> Result<(Side<'a>, u16), Rejected> {
        let side = self.side(to.container)?;
        (side.has(to.slot))
            .then_some((side, to.slot))
            .ok_or(Rejected::Invalid)
    }

    /// The most items `name` that one slot of `side` holds; `None` for a type the content lost. One that stacks to
    /// 1 stays alone inside a holder too.
    fn most(&self, side: &Side<'_>, name: &str) -> Option<u16> {
        let kind = self.rules.items.get(self.rules.items.id_of(name)?)?;
        let inside = side.per_slot.filter(|_| kind.max_stack != 1);
        Some(inside.unwrap_or(kind.max_stack))
    }

    /// As much of `count` of `held`, which is `from`'s, as an empty slot of `side` gets. All of it, but into or out
    /// of a stack that holds stacks, whose slots do not hold as many as the others.
    fn room_for(
        &self,
        from: ItemOwner,
        side: &Side<'_>,
        held: &HeldStack,
        count: NonZeroU16,
    ) -> Option<NonZeroU16> {
        let inside = |owner| matches!(owner, ItemOwner::Item(_));
        if from == side.owner || !(inside(from) || inside(side.owner)) {
            return Some(count);
        }
        let most = self.most(side, &held.name);
        most.map_or(Some(count), |most| NonZeroU16::new(most.min(count.get())))
    }

    /// As much of `count` as `into`, in `side`, still takes, `None` for nothing.
    fn fitting(&self, side: &Side<'_>, into: &HeldStack, count: NonZeroU16) -> Option<NonZeroU16> {
        let room = (self.most(side, &into.name)?).saturating_sub(into.quantity.get());
        NonZeroU16::new(room.min(count.get()))
    }

    /// `from` spread over `over`: each gets the same share, as much of it as it takes.
    fn split(
        &self,
        held: &HeldStack,
        mut from: Stack,
        over: &[SlotRef],
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let mut targets = Vec::with_capacity(over.len());
        let mut named = BTreeSet::from([from.at]);
        for &to in over {
            let (side, slot) = self.target(to)?;
            if !named.insert(side.at(slot)) {
                return Err(Rejected::Invalid);
            }
            let other = side.inventory.get(slot);
            if other.is_some_and(|other| other.name != held.name) {
                return Err(Rejected::Invalid);
            }
            // One type but another thing: the drag passes over it.
            if other.is_some_and(|other| !held.stacks_with(other)) {
                continue;
            }
            targets.push((side, slot, other));
        }
        let share = u16::try_from(targets.len())
            .ok()
            .and_then(|over| from.quantity.get().checked_div(over))
            .and_then(NonZeroU16::new)
            .ok_or(Rejected::Invalid)?;
        let mut ops = Vec::with_capacity(targets.len());
        for (side, slot, other) in targets {
            let count = match other {
                Some(other) => {
                    let Some(count) = self.fitting(&side, other, share) else {
                        continue;
                    };
                    ops.push(ItemOp::Merge {
                        from,
                        into: side.stack(slot, other),
                        count,
                    });
                    count
                }
                None => {
                    let count = (self.room_for(from.at.owner, &side, held, share))
                        .ok_or(Rejected::Invalid)?;
                    // All that is left goes there: the stack itself, with its id.
                    if count == from.quantity {
                        ops.push(ItemOp::Move {
                            from,
                            to: side.at(slot),
                        });
                        break;
                    }
                    ops.push(ItemOp::Split {
                        from,
                        count,
                        into: new_id().ok_or(Rejected::NoIds)?,
                        to: side.at(slot),
                    });
                    count
                }
            };
            // Nothing left: `from` is gone, and the shares never add to more than it held.
            let Some(left) = NonZeroU16::new(from.quantity.get().saturating_sub(count.get()))
            else {
                break;
            };
            from.quantity = left;
        }
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }

    /// The open screen's groups, each as its holder and slot range, cut to the holder's slots.
    fn groups(&self) -> impl Iterator<Item = (Side<'a>, Group)> + '_ {
        let (own, other) = (self.own(), self.other());
        self.rules
            .groups
            .iter()
            .scan((0_u16, 0_u16), move |(mine, theirs), &(holder, count)| {
                let (first, side) = match holder {
                    SlotHolder::Player => (mine, Some(own)),
                    SlotHolder::Block | SlotHolder::Held => (theirs, other),
                    SlotHolder::Grid => return Some(Some((own, own.grid_slots()))),
                    // Of no use to a move that names no slot: each takes only some items.
                    SlotHolder::Worn => return Some(None),
                };
                let start = *first;
                *first = start.saturating_add(count);
                let end = *first;
                Some(side.map(|side| (side, start.min(side.slots)..end.min(side.slots))))
            })
            .flatten()
    }

    /// `from` sent away, in the order of the screen's groups: with a container open, from the
    /// player into it and from it to the player; else to the groups it is not in. Never into a grid,
    /// and out of one always to the player's other groups, as what is worn. Onto the stacks of its type with
    /// room, then what is left into the first empty slot. With no container open, one of what is worn in an
    /// empty slot of the screen is put on instead.
    fn quick_move(
        &self,
        held: &HeldStack,
        mut from: Stack,
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let own = from.at;
        let within =
            |side: &Side<'_>, group: &Group| side.owner == own.owner && group.contains(&own.slot);
        let mine = own.owner == self.rules.owner;
        let worn = mine && self.own().is_worn(own.slot);
        if !worn && !self.groups().any(|(side, group)| within(&side, &group)) {
            return Err(Rejected::Invalid);
        }
        let of_grid = |side: &Side<'_>, group: &Group| *group == side.grid_slots();
        let laid = worn || (mine && self.own().grid_slots().contains(&own.slot));
        let across = self.rules.other.is_some() && !laid;
        if !across
            && !laid
            && let Some(to) = self.free_to_wear(&held.name)
        {
            return Ok(vec![if from.quantity == NonZeroU16::MIN {
                ItemOp::Move { from, to }
            } else {
                ItemOp::Split {
                    from,
                    count: NonZeroU16::MIN,
                    into: new_id().ok_or(Rejected::NoIds)?,
                    to,
                }
            }]);
        }
        let others: Vec<(Side<'a>, u16)> = self
            .groups()
            .filter(|(side, group)| {
                if of_grid(side, group) || (laid && side.owner != own.owner) {
                    false
                } else if across {
                    side.owner != own.owner
                } else {
                    !within(side, group)
                }
            })
            .flat_map(|(side, group)| group.map(move |slot| (side, slot)))
            .filter(|(side, slot)| self.may_hold(side, *slot, &held.name))
            .collect();
        let empty: Vec<(Side<'a>, u16)> = (others.iter().copied())
            .filter(|(side, slot)| side.inventory.get(*slot).is_none())
            .collect();
        let mut ops = Vec::new();
        for (side, slot) in others {
            let Some(other) = side
                .inventory
                .get(slot)
                .filter(|other| held.stacks_with(other))
            else {
                continue;
            };
            let Some(count) = self.fitting(&side, other, from.quantity) else {
                continue;
            };
            ops.push(ItemOp::Merge {
                from,
                into: side.stack(slot, other),
                count,
            });
            let Some(left) = NonZeroU16::new(from.quantity.get().saturating_sub(count.get()))
            else {
                return Ok(ops);
            };
            from.quantity = left;
        }
        // In the first one but for a holder, where it may take several.
        for (side, slot) in empty {
            let Some(count) = self.room_for(own.owner, &side, held, from.quantity) else {
                break;
            };
            let to = side.at(slot);
            // What is left goes there: the stack itself, with its id.
            let Some(left) = NonZeroU16::new(from.quantity.get().saturating_sub(count.get()))
            else {
                ops.push(ItemOp::Move { from, to });
                return Ok(ops);
            };
            ops.push(ItemOp::Split {
                from,
                count,
                into: new_id().ok_or(Rejected::NoIds)?,
                to,
            });
            from.quantity = left;
        }
        // Nowhere for the rest: it stays.
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }

    /// The first empty slot of the open screen where the items `name` are worn.
    fn free_to_wear(&self, name: &str) -> Option<ItemSlot> {
        let places = self.rules.worn?.places_of(name)?;
        let own = self.own();
        (self.rules.shown.iter().copied())
            .filter(|number| places.contains(number))
            .map(|number| FIRST_WORN_SLOT.saturating_add(number))
            .find(|&slot| own.inventory.get(slot).is_none())
            .map(|slot| own.at(slot))
    }

    /// Each of the holder's groups of the open screen put in order, except a grid and the player's first
    /// when it has others (the held slots, which the player arranged): stacks of one type
    /// poured into one another, then laid from the group's first slot by type name, the
    /// fullest first.
    fn sort(&self, of: Side<'a>) -> Result<Vec<ItemOp>, Rejected> {
        let groups: Vec<Group> = self
            .groups()
            .filter(|(side, group)| side.owner == of.owner && *group != of.grid_slots())
            .map(|(_, group)| group)
            .collect();
        let skipped = usize::from(of.owner == self.rules.owner && groups.len() > 1);
        let mut inventory = of.inventory.clone();
        let mut ops = Vec::new();
        for group in groups.into_iter().skip(skipped) {
            self.pour(&of, &mut inventory, group.clone(), &mut ops);
            self.order(&of, &mut inventory, group, &mut ops);
        }
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }

    /// The stacks of each type in `group` poured into the first ones, `inventory` kept as the
    /// operations leave it.
    fn pour(
        &self,
        side: &Side<'_>,
        inventory: &mut Inventory,
        group: Group,
        ops: &mut Vec<ItemOp>,
    ) {
        for into in group.clone() {
            for from in into.saturating_add(1)..group.end {
                let (Some(target), Some(source)) = (inventory.get(into), inventory.get(from))
                else {
                    continue;
                };
                if !target.stacks_with(source) {
                    continue;
                }
                let Some(count) = self.fitting(side, target, source.quantity) else {
                    break;
                };
                let op = ItemOp::Merge {
                    from: side.stack(from, source),
                    into: side.stack(into, target),
                    count,
                };
                apply(inventory, &op);
                ops.push(op);
            }
        }
    }

    /// The stacks of `group` moved and swapped into their order.
    fn order(
        &self,
        side: &Side<'_>,
        inventory: &mut Inventory,
        group: Group,
        ops: &mut Vec<ItemOp>,
    ) {
        let mut wanted: Vec<(String, Reverse<NonZeroU16>, u16, ItemId)> = group
            .clone()
            .filter_map(|slot| inventory.get(slot))
            .map(|held| {
                (
                    held.name.clone(),
                    Reverse(held.quantity),
                    held.wear,
                    held.item,
                )
            })
            .collect();
        wanted.sort();
        for (to, (.., item)) in group.clone().zip(wanted) {
            let Some(from) = group
                .clone()
                .find(|&slot| inventory.get(slot).is_some_and(|held| held.item == item))
            else {
                continue;
            };
            let Some(moved) = inventory.get(from).filter(|_| from != to) else {
                continue;
            };
            let moved = side.stack(from, moved);
            let op = match inventory.get(to) {
                Some(there) => ItemOp::Swap {
                    a: moved,
                    b: side.stack(to, there),
                },
                None => ItemOp::Move {
                    from: moved,
                    to: side.at(to),
                },
            };
            apply(inventory, &op);
            ops.push(op);
        }
    }

    /// The other stacks of the type of `into`, those beside it first and then the other
    /// holder's, poured into it in slot order until it is full.
    fn gather(
        &self,
        side: Side<'a>,
        held: &HeldStack,
        mut into: Stack,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let max = self.most(&side, &held.name).ok_or(Rejected::Invalid)?;
        let mut ops = Vec::new();
        let across = [Some(self.own()), self.other()]
            .into_iter()
            .flatten()
            .filter(|other| other.owner != side.owner);
        for from in std::iter::once(side).chain(across) {
            for (slot, other) in from.inventory.iter() {
                // A container's hidden slots are left alone.
                let hidden = from.owner != self.rules.owner && slot >= from.slots;
                if from.at(slot) == into.at || !held.stacks_with(other) || hidden {
                    continue;
                }
                let room = max.saturating_sub(into.quantity.get());
                let Some(count) = NonZeroU16::new(room.min(other.quantity.get())) else {
                    break;
                };
                ops.push(ItemOp::Merge {
                    from: from.stack(slot, other),
                    into,
                    count,
                });
                into.quantity = into.quantity.saturating_add(count.get());
            }
        }
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }
}

/// The inventories an action changes: the player's, the open container's, and what lies in the chunk
/// they throw into.
pub(super) struct Sides<'a> {
    pub(super) own: (ItemOwner, &'a mut Inventory),
    pub(super) other: Option<(ItemOwner, &'a mut Inventory)>,
    pub(super) ground: Option<(ItemOwner, &'a mut Inventory)>,
}

impl Sides<'_> {
    fn of(&mut self, owner: ItemOwner) -> Option<&mut Inventory> {
        if owner == self.own.0 {
            return Some(self.own.1);
        }
        [self.other.as_mut(), self.ground.as_mut()]
            .into_iter()
            .flatten()
            .find(|(held_by, _)| *held_by == owner)
            .map(|(_, inventory)| &mut **inventory)
    }
}

/// [`apply`] over several inventories: an operation between them takes from one and puts into the
/// other. One naming a holder that is not there changes nothing.
pub(super) fn apply_across(sides: &mut Sides<'_>, op: &ItemOp) {
    let [first, second] = op.owners();
    if first == second {
        if let Some(inventory) = sides.of(first) {
            apply(inventory, op);
        }
        return;
    }
    if sides.of(first).is_none() || sides.of(second).is_none() {
        return;
    }
    match *op {
        ItemOp::Move { from, to } => {
            let held = sides
                .of(from.at.owner)
                .and_then(|inventory| inventory.stacks.remove(&from.at.slot));
            if let Some((held, inventory)) = held.zip(sides.of(to.owner)) {
                inventory.stacks.insert(to.slot, held);
            }
        }
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => {
            let Some(inventory) = sides.of(from.at.owner) else {
                return;
            };
            let Some(source) = inventory.stacks.get(&from.at.slot) else {
                return;
            };
            let held = HeldStack {
                item: into,
                quantity: count,
                // What is inside stays with the stack it was put in.
                inside: None,
                ..source.clone()
            };
            take(inventory, from.at.slot, count);
            if let Some(inventory) = sides.of(to.owner) {
                inventory.stacks.insert(to.slot, held);
            }
        }
        ItemOp::Merge { from, into, count } => {
            if let Some(inventory) = sides.of(into.at.owner) {
                grow(inventory, into.at.slot, count);
            }
            if let Some(inventory) = sides.of(from.at.owner) {
                take(inventory, from.at.slot, count);
            }
        }
        ItemOp::Swap { a, b } => {
            let one = sides
                .of(a.at.owner)
                .and_then(|inventory| inventory.stacks.remove(&a.at.slot));
            let two = sides
                .of(b.at.owner)
                .and_then(|inventory| inventory.stacks.remove(&b.at.slot));
            if let Some((one, inventory)) = one.zip(sides.of(b.at.owner)) {
                inventory.stacks.insert(b.at.slot, one);
            }
            if let Some((two, inventory)) = two.zip(sides.of(a.at.owner)) {
                inventory.stacks.insert(a.at.slot, two);
            }
        }
        // One holder by what they are.
        ItemOp::Create { .. }
        | ItemOp::Destroy { .. }
        | ItemOp::Add { .. }
        | ItemOp::Wear { .. }
        | ItemOp::SetData { .. }
        | ItemOp::Turn { .. }
        | ItemOp::Mend { .. } => {}
    }
}

/// Does `op` to `inventory`, as the world database does it. The operation was worked out from
/// this inventory: one naming a stack it does not hold changes nothing.
pub(super) fn apply(inventory: &mut Inventory, op: &ItemOp) {
    match *op {
        ItemOp::Create {
            ref stack,
            ref name,
        } => {
            let held = HeldStack {
                item: stack.item,
                name: name.clone(),
                quantity: stack.quantity,
                wear: 0,
                data: None,
                inside: None,
            };
            inventory.stacks.insert(stack.at.slot, held);
        }
        ItemOp::Destroy { from, count } => take(inventory, from.at.slot, count),
        ItemOp::Move { from, to } => {
            if let Some(held) = inventory.stacks.remove(&from.at.slot) {
                inventory.stacks.insert(to.slot, held);
            }
        }
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => {
            let Some(source) = inventory.stacks.get(&from.at.slot) else {
                return;
            };
            let held = HeldStack {
                item: into,
                quantity: count,
                // What is inside stays with the stack it was put in.
                inside: None,
                ..source.clone()
            };
            take(inventory, from.at.slot, count);
            inventory.stacks.insert(to.slot, held);
        }
        ItemOp::Merge { from, into, count } => {
            grow(inventory, into.at.slot, count);
            take(inventory, from.at.slot, count);
        }
        // Each taken out before either is put back: one missing loses nothing.
        ItemOp::Swap { a, b } => {
            let first = inventory.stacks.remove(&a.at.slot);
            let second = inventory.stacks.remove(&b.at.slot);
            inventory.stacks.extend(first.map(|held| (b.at.slot, held)));
            inventory
                .stacks
                .extend(second.map(|held| (a.at.slot, held)));
        }
        ItemOp::Add { into, count } => grow(inventory, into.at.slot, count),
        ItemOp::Wear { from, wear, by } => {
            if let Some(held) = inventory.stacks.get_mut(&from.at.slot) {
                held.wear = wear.saturating_add(by.get());
            }
        }
        ItemOp::SetData { from, ref data } => {
            if let Some(held) = inventory.stacks.get_mut(&from.at.slot) {
                held.data = data.as_deref().map(StackData::new);
            }
        }
        ItemOp::Turn { from, ref name, .. } => {
            if let Some(held) = inventory.stacks.get_mut(&from.at.slot) {
                held.name.clone_from(name);
                held.wear = 0;
            }
        }
        ItemOp::Mend { from, to, .. } => {
            if let Some(held) = inventory.stacks.get_mut(&from.at.slot) {
                held.wear = to;
            }
        }
    }
}

/// What `by` uses more do to `from`, one item that wears as `durability` says and had taken `wear`:
/// with fewer left than that, they are its last, and it comes to its end. `None` for one worn out.
pub(super) fn used(
    from: Stack,
    (wear, durability): (u16, &Durability),
    by: NonZeroU16,
) -> Option<ItemOp> {
    let left = NonZeroU16::new(durability.max.saturating_sub(wear))?;
    Some(if by < left {
        ItemOp::Wear { from, wear, by }
    } else {
        match durability.at_end() {
            AtEnd::Gone => ItemOp::Destroy {
                from,
                count: from.quantity,
            },
            // Worn out is a wear that reached the most: nothing else is kept of it.
            AtEnd::Broken => ItemOp::Wear {
                from,
                wear,
                by: left,
            },
            AtEnd::Becomes(name) => ItemOp::Turn {
                from,
                wear,
                name: name.clone(),
            },
        }
    })
}

/// Takes `count` from the stack in `slot`, gone when that is all of it.
fn take(inventory: &mut Inventory, slot: u16, count: NonZeroU16) {
    let Some(held) = inventory.stacks.get_mut(&slot) else {
        return;
    };
    match NonZeroU16::new(held.quantity.get().saturating_sub(count.get())) {
        Some(left) => held.quantity = left,
        None => {
            inventory.stacks.remove(&slot);
        }
    }
}

fn grow(inventory: &mut Inventory, slot: u16, count: NonZeroU16) {
    if let Some(held) = inventory.stacks.get_mut(&slot) {
        held.quantity = held.quantity.saturating_add(count.get());
    }
}

#[cfg(test)]
mod tests;
