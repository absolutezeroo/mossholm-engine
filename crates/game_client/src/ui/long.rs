//! A long list in a scrolled column: only the rows near what is in sight are built ([`super::window`]), an empty node
//! (a [`Gap`]) as high as they are stands for each run of the others. The wheel, the bar and the layout see an
//! ordinary column. Spec `docs/specs/ui-long-lists.md`.
//!
//! Each frame, in `Update`, in three steps ([`LongLists`]):
//!
//! 1. `Plan`: which rows are to be there; those that are not any more go.
//! 2. `Build`: the menu builds the rows asked for ([`LongList::asked`]), for it alone knows what they show.
//! 3. `Place`: rows and gaps are put in order, before the layout: a jump of the bar shows its rows in its frame.
//!
//! After the layout the rows are measured. **What the player looks at does not move** when a height is not what was
//! thought: the first row in sight is held where it is, the scroll changing with what is above it. A row that enters
//! above what is in sight without ever having been measured waits apart, hidden, until its height is settled; the gap
//! keeps its place until then.
//!
//! **A row is of one item for all its life.** None is given to another, so that a late click finds its own item or
//! nothing. Were rows to be used again one day, it would be between `Plan` (what goes) and `Build` (what comes).
//!
//! A list of [`WHOLE`] rows or fewer is built whole, by its menu, as any other; it is only known here, for the keys
//! ([`on_key`]) and [`reach`].
//!
//! A list whose items come and go while it is shown, as those of a mod's screen, is given other keys where it is
//! ([`keep`]), and is never built whole by who makes it, however few they are. One that is no plain column
//! ([`LongList::all`]) has all its rows asked for in the same way, some in each frame, and no gap.

mod kept;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::UiSystems;
use bevy::ui_widgets::ScrollArea;

use super::button::UiButton;
use super::recall;
use super::scroll::{Anchor, RowOf, under};
use super::window::{Pitches, rows};

pub(crate) use kept::keep;

/// The most rows of a list built whole.
pub(crate) const WHOLE: usize = 32;
/// The height a column counts for before it is laid out.
const FIRST_SIGHT: f64 = 720.0;
/// The most rows asked for in a frame, of a list that has them all.
const MOST_AT_ONCE: usize = 64;
/// The most heights remembered of one list.
const MOST_KNOWN: usize = 20_000;

/// The steps of a frame, in order, all in `ClientSet::Ui`: a menu fills its lists before `Plan`.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum LongLists {
    Plan,
    Build,
    Place,
}

/// An item, by its id, and what tells whether it is still as high as it was: another stamp, another height.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct RowKey {
    pub id: Arc<str>,
    pub stamp: u64,
}

/// A node in the place of rows that are not built.
#[derive(Component)]
pub(crate) struct Gap;

/// Holds the rows that wait for their height, out of the list's flow.
#[derive(Component)]
pub(crate) struct Apart;

/// On a scrolled column filled again, whose long list has no row yet: the focus is placed once it has.
#[derive(Component)]
pub(crate) struct Filling;

/// A row built.
#[derive(Debug, Default)]
struct Row {
    /// What its look makes of it: one node, several, or none.
    nodes: Vec<Entity>,
    /// It waits for its height, last measured so.
    waits: Option<Option<f64>>,
}

/// Where the player goes in a list.
#[derive(Clone, PartialEq, Debug)]
struct Going {
    to: usize,
    /// The focus goes there too, to the button that does this where the row has one.
    focus: Option<String>,
    /// The way to look for a row that takes the focus, where that one does not.
    down: bool,
}

/// On the node of a list whose rows are known by their items' ids.
#[derive(Component, Default, Debug)]
pub(crate) struct LongList {
    /// Its name, under which its heights are remembered.
    name: Arc<str>,
    keys: Arc<[RowKey]>,
    /// Its rows are built as they are asked for.
    windowed: bool,
    /// They are all asked for, wherever they are.
    all: bool,
    pitches: Pitches,
    rows: BTreeMap<usize, Row>,
    gaps: Vec<Entity>,
    apart: Option<Entity>,
    /// The rows to build now, and whether they wait apart.
    asked: Vec<(usize, bool)>,
    going: Option<Going>,
    /// The row whose turn it is to be brought in sight, once laid out.
    reveal: Option<usize>,
    /// The first row in sight, or the one gone to: it stays where it is.
    held: usize,
    /// How far it went from there in the last layout, for the scroll to take back.
    slip: f64,
    /// Heights settled apart, for the next plan.
    settled: Vec<(usize, f64)>,
    /// The width changed: the heights of what is not built are not known any more.
    forget: bool,
    /// How high the column is, where the list begins in it, and how wide it is.
    sight: f64,
    top: f64,
    width: f64,
    /// The widest it was in a window of this width: it does not change while other rows are built.
    widest: f32,
    room: f32,
    planned: bool,
    /// Something was measured since the last plan.
    measured: bool,
    /// The rows changed in this frame's plan.
    moved: bool,
    seen: (f32, Option<usize>),
}

impl LongList {
    /// The list `name` of the items `keys`. One not `windowed` has all its rows built by whoever makes it.
    pub(crate) fn new(name: impl Into<Arc<str>>, keys: Arc<[RowKey]>, windowed: bool) -> Self {
        Self {
            name: name.into(),
            pitches: Pitches::new(keys.len(), None),
            keys,
            windowed,
            sight: FIRST_SIGHT,
            ..Self::default()
        }
    }

    /// The list `name` of the items `keys`, whose rows are asked for all of them: one that is no plain column.
    pub(crate) fn all(name: impl Into<Arc<str>>, keys: Arc<[RowKey]>) -> Self {
        Self {
            all: true,
            ..Self::new(name, keys, true)
        }
    }

    /// The id of the item of that place.
    pub(crate) fn id(&self, row: usize) -> Option<&str> {
        self.keys.get(row).map(|key| &*key.id)
    }

    /// The rows its menu builds now, by their place in the list: [`take`] is given them.
    pub(crate) fn asked(&self) -> impl Iterator<Item = usize> + '_ {
        self.asked.iter().map(|(row, _)| *row)
    }

    pub(crate) fn asks(&self) -> bool {
        !self.asked.is_empty()
    }

    /// Whether it has the item `id`, its row built or not.
    #[cfg(feature = "debug_remote")]
    pub(crate) fn has(&self, id: &str) -> bool {
        self.row_of(id).is_some()
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.keys.iter().position(|key| &*key.id == id)
    }
}

/// The heights of the lists' rows, kept while a list is filled again and from one opening to the next.
#[derive(Resource, Default)]
pub(crate) struct KnownHeights(HashMap<Arc<str>, Known>);

#[derive(Default)]
struct Known {
    rows: HashMap<Arc<str>, (u64, f64)>,
    guess: Option<f64>,
    top: f64,
    width: f64,
}

impl KnownHeights {
    /// Every row of the list `name` may be of another height: another language.
    pub(crate) fn forget(&mut self, name: &str) {
        if let Some(known) = self.0.get_mut(name) {
            known.rows.clear();
        }
    }
}

/// The scrolled column `entity` is in.
pub(crate) fn column_of(world: &World, entity: Entity) -> Option<Entity> {
    let mut at = entity;
    while let Some(parent) = world.get::<ChildOf>(at) {
        at = parent.parent();
        if world.get::<ScrollArea>(at).is_some() {
            return Some(at);
        }
    }
    None
}

/// The list `entity` is in, and the node of its row there.
fn list_of(world: &World, entity: Entity) -> Option<(Entity, Entity)> {
    let mut at = entity;
    while let Some(parent) = world.get::<ChildOf>(at) {
        let parent = parent.parent();
        if world.get::<LongList>(parent).is_some() {
            return Some((parent, at));
        }
        // Those that wait apart are one step further.
        if world.get::<Apart>(parent).is_some() {
            return world.get::<ChildOf>(parent).map(|list| (list.parent(), at));
        }
        at = parent;
    }
    None
}

/// The place in `long` of the row whose node is `node`.
fn place_in(world: &World, long: &LongList, node: Entity) -> Option<usize> {
    if long.windowed {
        let mut rows = long.rows.iter();
        return rows
            .find(|(_, row)| row.nodes.contains(&node))
            .map(|(place, _)| *place);
    }
    long.row_of(&world.get::<RowOf>(node)?.0)
}

/// The place of the row of `list` that has the focus.
fn focused_in(world: &World, list: Entity, long: &LongList) -> Option<usize> {
    let focused = world.get_resource::<InputFocus>()?.get()?;
    let (of, node) = list_of(world, focused)?;
    (of == list).then(|| place_in(world, long, node)).flatten()
}

/// Whether a long list in `column` has no row yet: [`Filling`] then says so.
pub(crate) fn is_unfilled(world: &mut World, column: Entity) -> bool {
    let mut lists = world.query::<(Entity, &LongList)>();
    let unfilled: Vec<Entity> = (lists.iter(world))
        .filter(|(_, long)| long.windowed && !long.planned)
        .map(|(list, _)| list)
        .collect();
    (unfilled.into_iter()).any(|list| column_of(world, list) == Some(column))
}

fn plan_lists(lists: Query<'_, '_, (Entity, &LongList)>, mut commands: Commands<'_, '_>) {
    for (list, long) in &lists {
        if long.windowed {
            commands.queue(move |world: &mut World| plan(world, list));
        }
    }
}

/// Decides which rows of `list` are to be there, and where the column is scrolled for what is in sight to stay.
fn plan(world: &mut World, list: Entity) {
    if world.get::<LongList>(list).is_some_and(|long| long.all) {
        plan_all(world, list);
        return;
    }
    let Some(column) = column_of(world, list) else {
        return;
    };
    let Some(scrolled) = world.get::<ScrollPosition>(column).map(|at| at.0.y) else {
        return;
    };
    let Some(long) = world.get::<LongList>(list) else {
        return;
    };
    let focused = focused_in(world, list, long);
    let still = long.planned
        && !long.measured
        && long.going.is_none()
        && long.reveal.is_none()
        && long.seen == (scrolled, focused);
    if still {
        return;
    }
    // Given back below: the world is read meanwhile.
    let Some(mut long) = world
        .get_mut::<LongList>(list)
        .map(|mut long| std::mem::take(&mut *long))
    else {
        return;
    };
    let first = !long.planned;
    let mut pins: Vec<usize> = focused.into_iter().collect();
    // Where the list is seen from, counted from its top.
    let mut from = if first {
        start(world, column, &mut long, scrolled, &mut pins)
    } else {
        settle(&mut long, f64::from(scrolled))
    };
    long.held = long.pitches.at(long.pitches.seen(from, long.sight));
    let going = long.going.clone();
    // Scrolled since the focus moved, the column is where the player wants it.
    let scrolled_since = !first && long.seen.0 != scrolled;
    let reveal = long.reveal.take().filter(|_| !scrolled_since);
    let shown = going.as_ref().map(|going| going.to).or(reveal);
    if let Some(row) = shown.filter(|row| *row < long.keys.len()) {
        let (top, next) = (long.pitches.top(row), long.pitches.top(row + 1));
        if row == 0 {
            from = -long.top;
        } else if top < from {
            from = top;
        } else if next > from + long.sight {
            // What the column keeps free under its last row is as much as over its first.
            let under = if row + 1 == long.keys.len() {
                long.top
            } else {
                0.0
            };
            from = next - long.sight + under;
        }
        long.held = row;
        pins.push(row);
    }
    let wanted = rows(&long.pitches, from, long.sight, &pins);
    let gone: Vec<usize> = (long.rows.keys().copied())
        .filter(|row| !wanted.contains(row))
        .collect();
    for row in gone {
        for node in long.rows.remove(&row).unwrap_or_default().nodes {
            world.despawn(node);
        }
    }
    let seen = long.pitches.seen(from, long.sight);
    let above = |long: &LongList, row: usize| {
        row < long.held && long.pitches.top(row + 1) <= seen && long.pitches.known(row).is_none()
    };
    long.asked = (wanted.iter())
        .filter(|row| !long.rows.contains_key(row))
        .map(|row| (*row, !first && above(&long, *row)))
        .collect();
    // Gone to, it cannot wait.
    if let Some(row) = shown.and_then(|row| long.rows.get_mut(&row)) {
        row.waits = None;
    }
    let widest = if long.widest > 0.0 {
        px(long.widest)
    } else {
        Val::Auto
    };
    if let Some(mut node) = world.get_mut::<Node>(list)
        && node.min_width != widest
    {
        node.min_width = widest;
    }
    long.moved = true;
    long.planned = true;
    long.measured = false;
    #[expect(clippy::cast_possible_truncation, reason = "pixels of a column")]
    let to = (from + long.top).max(0.0) as f32;
    if (to - scrolled).abs() > 0.01
        && let Some(mut scroll) = world.get_mut::<ScrollPosition>(column)
    {
        scroll.0.y = to;
        long.seen = (to, focused);
    } else {
        long.seen = (scrolled, focused);
    }
    if let Some(mut own) = world.get_mut::<LongList>(list) {
        *own = long;
    }
}

/// Asks for the rows of `list` that are not built, where all are to be: where they go is the layout's alone to say.
fn plan_all(world: &mut World, list: Entity) {
    let asks = |long: &LongList| {
        !long.planned || long.measured || long.going.is_some() || long.rows.len() < long.keys.len()
    };
    let Some(mut long) = (world.get_mut::<LongList>(list)).filter(|long| asks(long)) else {
        return;
    };
    let unbuilt = (0..long.keys.len()).filter(|row| !long.rows.contains_key(row));
    long.asked = unbuilt.take(MOST_AT_ONCE).map(|row| (row, false)).collect();
    (long.planned, long.measured, long.moved) = (true, false, true);
}

/// The first plan of a list: its heights are those remembered, and it is seen from where it is told to be.
fn start(
    world: &mut World,
    column: Entity,
    long: &mut LongList,
    scrolled: f32,
    pins: &mut Vec<usize>,
) -> f64 {
    let sight = world.get::<ComputedNode>(column).map_or(0.0, |node| {
        f64::from(node.size().y * node.inverse_scale_factor())
    });
    long.sight = if sight > 0.0 { sight } else { FIRST_SIGHT };
    let known = world.get_resource::<KnownHeights>();
    if let Some(known) = known.and_then(|known| known.0.get(&long.name)) {
        long.pitches = Pitches::new(long.keys.len(), known.guess);
        (long.top, long.width) = (known.top, known.width);
        for (row, key) in long.keys.iter().enumerate() {
            let pitch = known.rows.get(&key.id);
            if let Some((_, pitch)) = pitch.filter(|(stamp, _)| *stamp == key.stamp) {
                long.pitches.set(row, Some(*pitch));
            }
        }
    }
    let mut from = f64::from(scrolled) - long.top;
    // The row that is to take the focus, once it is there.
    if let Some(awaited) = recall::awaited(world, column) {
        let row = (awaited.names.iter())
            .filter_map(|name| name.split_once(':'))
            .find_map(|(_, id)| long.row_of(id));
        pins.extend(row);
        if let Some(scrolled) = awaited.scrolled {
            from = f64::from(scrolled) - long.top;
        }
    }
    let anchor = world.get_entity_mut(column).ok();
    if let Some(anchor) = anchor.and_then(|mut column| column.take::<Anchor>())
        && let Some(row) = long.row_of(&anchor.of)
    {
        from = long.pitches.top(row) - f64::from(anchor.at);
        pins.push(row);
    }
    from
}

/// Takes what was measured since the last plan. The row held is where it was in sight: where the list is seen from
/// now, for a column scrolled to `scrolled`.
fn settle(long: &mut LongList, scrolled: f64) -> f64 {
    let from = scrolled - long.top + std::mem::take(&mut long.slip);
    // With the heights the gaps were made from.
    let held = long.pitches.at(from);
    let under = from - long.pitches.top(held);
    if std::mem::take(&mut long.forget) {
        for row in 0..long.keys.len() {
            if long.rows.get(&row).is_none_or(|row| row.waits.is_some()) {
                long.pitches.set(row, None);
            }
        }
    }
    for (row, pitch) in std::mem::take(&mut long.settled) {
        if let Some(own) = long.rows.get_mut(&row) {
            own.waits = None;
            long.pitches.set(row, Some(pitch));
        }
    }
    long.pitches.learn();
    long.pitches.top(held) + under
}

/// Gives `list` the rows its menu just built for it: each its place, and a node that holds nothing but what its
/// look makes of it.
pub(crate) fn take(world: &mut World, list: Entity, built: Vec<(usize, Entity)>) {
    let mut long = (world.get_mut::<LongList>(list)).map(|mut long| std::mem::take(&mut *long));
    for (row, holder) in built {
        let nodes: Vec<Entity> =
            (world.get::<Children>(holder)).map_or_else(Vec::new, |children| children.to_vec());
        if let Some(long) = &mut long
            && let Some(asked) = long.asked.iter().position(|(asked, _)| *asked == row)
        {
            let (_, waits) = long.asked.swap_remove(asked);
            for node in &nodes {
                world.entity_mut(*node).insert(ChildOf(list));
            }
            let waits = waits.then_some(None);
            long.rows.insert(row, Row { nodes, waits });
        }
        world.despawn(holder);
    }
    if let Some(long) = long
        && let Some(mut own) = world.get_mut::<LongList>(list)
    {
        *own = long;
    }
}

fn place_lists(lists: Query<'_, '_, (Entity, &LongList)>, mut commands: Commands<'_, '_>) {
    for (list, long) in &lists {
        if long.windowed {
            commands.queue(move |world: &mut World| place(world, list));
        }
    }
}

/// Puts the rows of `list` in order, with a gap for each run of those left out, then the focus where it is awaited.
fn place(world: &mut World, list: Entity) {
    let Some(mut long) = (world.get_mut::<LongList>(list))
        .filter(|long| long.moved)
        .map(|mut long| std::mem::take(&mut *long))
    else {
        return;
    };
    long.moved = false;
    long.asked.clear();
    order(world, list, &mut long);
    let going = long.going.take();
    let to = going.and_then(|going| {
        let does = going.focus.as_deref()?;
        let ways = [going.down, !going.down];
        (ways.into_iter()).find_map(|down| usable(world, list, &long, (going.to, down), does))
    });
    if let Some(mut own) = world.get_mut::<LongList>(list) {
        *own = long;
    }
    if let Some(column) = column_of(world, list)
        && world.get::<Filling>(column).is_some()
    {
        world.entity_mut(column).remove::<Filling>();
        recall::after_filling(world, column);
    }
    if let Some(to) = to {
        focus(world, to);
    }
}

/// Makes the children of `list` its rows and gaps, in order.
fn order(world: &mut World, list: Entity, long: &mut LongList) {
    let Some(node) = world.get::<Node>(list).cloned() else {
        return;
    };
    let space = match node.row_gap {
        Val::Px(space) => f64::from(space),
        _ => 0.0,
    };
    let mut children = Vec::new();
    let mut waiting = Vec::new();
    let (mut next, mut gaps) = (0, 0);
    let ends = long.keys.len();
    let placed = (long.rows.iter()).map(|(row, built)| (*row, Some(built)));
    for (row, built) in placed.chain([(ends, None)]) {
        if let Some(built) = built.filter(|built| built.waits.is_some()) {
            waiting.extend(&built.nodes);
            continue;
        }
        let height = long.pitches.between(next..row) - space;
        if next < row && height > 0.0 && !long.all {
            #[expect(clippy::cast_possible_truncation, reason = "pixels of a column")]
            let height = px(height as f32);
            let gap = long.gaps.get(gaps).copied().unwrap_or_else(|| {
                let gap = world.spawn((Gap, Node::default(), Pickable::IGNORE)).id();
                long.gaps.push(gap);
                gap
            });
            gaps += 1;
            if let Some(mut own) = world.get_mut::<Node>(gap)
                && own.height != height
            {
                own.height = height;
                own.flex_shrink = 0.0;
            }
            children.push(gap);
        }
        next = row + 1;
        children.extend(built.iter().flat_map(|built| &built.nodes));
    }
    let left: Vec<Entity> = long.gaps.drain(gaps..).collect();
    if waiting.is_empty() {
        put(world, list, &children);
        if let Some(apart) = long.apart.take() {
            world.despawn(apart);
        }
    } else {
        let apart = *long.apart.get_or_insert_with(|| {
            // As wide as the list inside its padding, and as it lays its rows out.
            let node = Node {
                position_type: PositionType::Absolute,
                left: node.padding.left,
                right: node.padding.right,
                top: px(0),
                width: Val::Auto,
                min_width: Val::Auto,
                max_width: Val::Auto,
                margin: UiRect::ZERO,
                padding: UiRect::ZERO,
                border: UiRect::ZERO,
                ..node.clone()
            };
            let hidden = (Visibility::Hidden, Pickable::IGNORE);
            world.spawn((Apart, node, hidden, ChildOf(list))).id()
        });
        children.push(apart);
        put(world, apart, &waiting);
        put(world, list, &children);
    }
    for gap in left {
        world.despawn(gap);
    }
}

/// Makes `children` those of `parent`, in this order; written only where it changes.
fn put(world: &mut World, parent: Entity, children: &[Entity]) {
    let now: &[Entity] = world.get::<Children>(parent).map_or(&[], |now| &**now);
    if now == children {
        return;
    }
    for child in children {
        if world.get::<ChildOf>(*child).map(ChildOf::parent) != Some(parent) {
            world.entity_mut(*child).insert(ChildOf(parent));
        }
    }
    world.entity_mut(parent).replace_children(children);
}

/// The nodes of the row `row` of `list`, if it is built.
fn nodes_of(world: &World, list: Entity, long: &LongList, row: usize) -> Vec<Entity> {
    if long.windowed {
        let row = long.rows.get(&row);
        return row.map_or_else(Vec::new, |row| row.nodes.clone());
    }
    let Some(key) = long.keys.get(row) else {
        return Vec::new();
    };
    let children: &[Entity] = world
        .get::<Children>(list)
        .map_or(&[], |children| &**children);
    let of_row = |node: &&Entity| {
        world
            .get::<RowOf>(**node)
            .is_some_and(|of| *of.0 == *key.id)
    };
    children.iter().filter(of_row).copied().collect()
}

/// What takes the focus in the row `from`, or in the nearest that has something, `down` or up, as far as rows are
/// built: the button that `does` this, else the first widget.
fn usable(
    world: &World,
    list: Entity,
    long: &LongList,
    (from, down): (usize, bool),
    does: &str,
) -> Option<Entity> {
    let mut row = from;
    while row < long.keys.len() {
        if long.windowed && !long.rows.contains_key(&row) {
            return None;
        }
        let mut left = nodes_of(world, list, long, row);
        left.reverse();
        let mut first = None;
        while let Some(entity) = left.pop() {
            if world
                .get::<TabIndex>(entity)
                .is_some_and(|index| index.0 >= 0)
            {
                let name = world
                    .get::<UiButton>(entity)
                    .map(|button| button.name.as_str());
                if name
                    .and_then(|name| name.split_once(':'))
                    .is_some_and(|(own, _)| own == does)
                {
                    return Some(entity);
                }
                first.get_or_insert(entity);
            }
            if let Some(children) = world.get::<Children>(entity) {
                let children: &[Entity] = children;
                left.extend(children.iter().rev().copied());
            }
        }
        if first.is_some() {
            return first;
        }
        row = if down { row + 1 } else { row.checked_sub(1)? };
    }
    None
}

/// The keyboard goes to `entity`, seen as such.
fn focus(world: &mut World, entity: Entity) {
    // Before the focus: whoever is told of it reads this.
    if let Some(mut visible) = world.get_resource_mut::<InputFocusVisible>() {
        visible.0 = true;
    }
    if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
        focus.set(entity, FocusCause::Navigated);
    }
}

/// Up and Down go to the same button of the next row, Page Up and Page Down as far as is seen, Home and End to the
/// ends. A key pressed again before the row it goes to is built starts from there.
fn on_key(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    lists: Query<'_, '_, (), With<LongList>>,
    parents: Query<'_, '_, &ChildOf>,
    fields: Query<'_, '_, (), With<EditableText>>,
    mut commands: Commands<'_, '_>,
) {
    let entity = input.event_target();
    let goes = matches!(
        input.input.key_code,
        KeyCode::ArrowUp
            | KeyCode::ArrowDown
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End
    );
    // Once, at the focused widget; a field keeps its own keys.
    if !goes
        || input.input.state != ButtonState::Pressed
        || entity != input.focused_entity
        || fields.contains(entity)
        || !parents
            .iter_ancestors(entity)
            .any(|parent| lists.contains(parent))
    {
        return;
    }
    input.propagate(false);
    let key = input.input.key_code;
    commands.queue(move |world: &mut World| step(world, key));
}

fn step(world: &mut World, key: KeyCode) {
    // The focus now, not as the key was read: another key of this frame may have moved it.
    let focused = world.get_resource::<InputFocus>().and_then(InputFocus::get);
    let Some((list, node)) = focused.and_then(|focused| list_of(world, focused)) else {
        return;
    };
    let Some(long) = world.get::<LongList>(list) else {
        return;
    };
    let (now, does) = match &long.going {
        Some(Going {
            to,
            focus: Some(does),
            ..
        }) => (*to, does.clone()),
        _ => {
            let Some(row) = place_in(world, long, node) else {
                return;
            };
            let name = focused.and_then(|focused| world.get::<UiButton>(focused));
            let does = name.and_then(|button| button.name.split_once(':'));
            (
                row,
                does.map_or_else(String::new, |(does, _)| does.to_owned()),
            )
        }
    };
    let last = long.keys.len().saturating_sub(1);
    let (to, down) = match key {
        KeyCode::ArrowUp => (now.saturating_sub(1), false),
        KeyCode::ArrowDown => ((now + 1).min(last), true),
        KeyCode::PageUp => (long.pitches.page(now, long.sight, false), false),
        KeyCode::PageDown => (long.pitches.page(now, long.sight, true), true),
        KeyCode::Home => (0, true),
        _ => (last, false),
    };
    if to == now {
        return;
    }
    if !long.windowed {
        // Never back to the other side of where it is.
        let found = usable(world, list, long, (to, down), &does);
        let found = found.or_else(|| {
            let way_back = matches!(key, KeyCode::PageUp | KeyCode::PageDown);
            (way_back.then(|| usable(world, list, long, (to, !down), &does))).flatten()
        });
        if let Some(found) = found {
            focus(world, found);
        }
        return;
    }
    if let Some(mut long) = world.get_mut::<LongList>(list) {
        long.going = Some(Going {
            to,
            focus: Some(does),
            down,
        });
    }
}

/// Brings the row of the item `id` in sight, built or not, in whichever list has it; whether one does. The focus stays
/// where it is. For what goes to an item by its id: a menu that shows one, and the tools (`game/menu`).
pub(crate) fn reach(world: &mut World, id: &str) -> bool {
    let mut lists = world.query::<(Entity, &LongList)>();
    let found = (lists.iter(world)).find_map(|(list, long)| Some((list, long.row_of(id)?)));
    let Some((list, row)) = found else {
        return false;
    };
    let Some(long) = world.get::<LongList>(list) else {
        return false;
    };
    if !long.windowed || long.all {
        if let Some(entity) = nodes_of(world, list, long, row).first().copied() {
            world.trigger(bevy::ui_widgets::ScrollIntoView { entity });
        }
        return true;
    }
    if let Some(mut long) = world.get_mut::<LongList>(list) {
        long.going = Some(Going {
            to: row,
            focus: None,
            down: true,
        });
    }
    true
}

/// `widget` took the focus: whether it is in a long list, whose next plan brings its row in sight. The row may not
/// be laid out yet, and the column may have been scrolled since it was: where it stands says nothing now.
pub(super) fn reveals(world: &mut World, widget: Entity) -> bool {
    let Some((list, node)) = list_of(world, widget) else {
        return false;
    };
    let Some(long) = world
        .get::<LongList>(list)
        .filter(|long| long.windowed && !long.all)
    else {
        return false;
    };
    let row = place_in(world, long, node);
    if let Some(mut long) = world.get_mut::<LongList>(list) {
        long.reveal = row;
    }
    true
}

/// `widget` is not to be used any more. If it is in a row and has the focus, another of the row takes it, or of the nearest
/// that has one, down first. Nothing moves, and the focus is seen no more than before.
pub(crate) fn elsewhere(world: &mut World, widget: Entity) {
    if recall::focused(world) != Some(widget) {
        return;
    }
    let Some((list, node)) = list_of(world, widget) else {
        return;
    };
    let Some(long) = world.get::<LongList>(list) else {
        return;
    };
    let Some(row) = place_in(world, long, node) else {
        return;
    };
    let name = world.get::<UiButton>(widget).map(|own| own.name.as_str());
    let does = name.and_then(|name| name.split_once(':'));
    let does = does.map_or("", |(does, _)| does);
    let mut ways = [true, false].into_iter();
    let found = ways.find_map(|down| usable(world, list, long, (row, down), does));
    if let Some(found) = found {
        recall::focus(world, found);
    }
}

type Laid = (&'static ComputedNode, &'static UiGlobalTransform);

/// Reads how high the rows are, once laid out. Nothing moves here: the next plan does it.
fn measure(
    mut lists: Query<'_, '_, (Entity, &mut LongList, &Node)>,
    laid: Query<'_, '_, Laid>,
    nodes: Query<'_, '_, (&ComputedNode, &Node), Without<LongList>>,
    areas: Query<'_, '_, (), With<ScrollArea>>,
    parents: Query<'_, '_, &ChildOf>,
    children: Query<'_, '_, &Children>,
    of: Query<'_, '_, &RowOf>,
    mut known: ResMut<'_, KnownHeights>,
) {
    for (list, mut long, own) in &mut lists {
        if long.all {
            continue;
        }
        let column = parents
            .iter_ancestors(list)
            .find(|parent| areas.contains(*parent));
        let Some(Ok(column)) = column.map(|column| laid.get(column)) else {
            continue;
        };
        let Ok(place) = laid.get(list) else {
            continue;
        };
        // Not laid out, or not shown.
        if place.0.size().x <= 0.0 || column.0.size().y <= 0.0 {
            continue;
        }
        let long = &mut *long;
        let known = known.0.entry(long.name.clone()).or_default();
        let scale = place.0.inverse_scale_factor();
        let space = match own.row_gap {
            Val::Px(space) => space,
            _ => 0.0,
        };
        let sight = f64::from(column.0.size().y * column.0.inverse_scale_factor());
        let shown = column.0.scroll_position.y * column.0.inverse_scale_factor();
        let padding = place.0.padding().min_inset.y * scale;
        let top = f64::from(under(place, column) + shown + padding);
        // To the pixel a layout rounds to.
        if (sight - long.sight).abs() > 1.0 || (top - long.top).abs() > 1.0 {
            // Where the list begins changes nothing of what is in sight: the scroll does not follow it.
            (long.sight, long.top, long.measured) = (sight, top, true);
            known.top = top;
        }
        let width = f64::from(place.0.unrounded_size().x * scale);
        if (width - long.width).abs() > 0.5 {
            // Not at the first layout of a list never seen.
            let another = long.width > 0.0;
            (long.forget, long.measured) = (another, long.measured || another);
            long.width = width;
        }
        if (width - known.width).abs() > 0.5 {
            known.rows.clear();
            known.width = width;
        }
        // Another window: the rows may be narrower again.
        let room = parents.iter_ancestors(list).last();
        let room = room.and_then(|root| laid.get(root).ok());
        let room = room.map_or(0.0, |root| root.0.size().x * scale);
        if (room - long.room).abs() > 0.5 {
            (long.room, long.widest, long.measured) = (room, 0.0, true);
        } else if place.0.unrounded_size().x * scale > long.widest {
            long.widest = place.0.unrounded_size().x * scale;
            long.measured = true;
        }
        let height = |row: &[Entity]| {
            let mut height = 0.0;
            for (node, own) in row.iter().filter_map(|node| nodes.get(*node).ok()) {
                if own.position_type == PositionType::Absolute {
                    continue;
                }
                let side = |side: Val| if let Val::Px(side) = side { side } else { 0.0 };
                let around = side(own.margin.top) + side(own.margin.bottom);
                if own.display != Display::None {
                    height += node.unrounded_size().y * scale + around + space;
                }
            }
            f64::from(height)
        };
        if !long.windowed {
            let Ok(children) = children.get(list) else {
                continue;
            };
            let (mut row, mut last) = (0, None);
            for child in children {
                let Ok(of) = of.get(*child) else {
                    continue;
                };
                while long.keys.get(row).is_some_and(|key| *key.id != *of.0) {
                    row += 1;
                }
                // A row may be of several nodes.
                let before = last
                    .filter(|(of, _)| *of == row)
                    .map_or(0.0, |(_, pitch)| pitch);
                let pitch = before + height(&[*child]);
                long.pitches.set(row, Some(pitch));
                last = Some((row, pitch));
            }
            continue;
        }
        for (&row, built) in &mut long.rows {
            let pitch = height(&built.nodes);
            if let Some(last) = &mut built.waits {
                // The same twice: what answers to its room has answered.
                if last.is_some_and(|last| (last - pitch).abs() < 0.01) {
                    if !long.settled.iter().any(|(settled, _)| *settled == row) {
                        long.settled.push((row, pitch));
                    }
                    long.measured = true;
                }
                *last = Some(pitch);
            } else {
                let thought = long.pitches.known(row);
                if thought.is_some_and(|thought| (thought - pitch).abs() < 0.01) {
                    continue;
                }
                if row < long.held {
                    long.slip += pitch - long.pitches.of(row);
                }
                long.pitches.set(row, Some(pitch));
                long.measured = true;
            }
            if let Some(key) = long.keys.get(row) {
                if known.rows.len() >= MOST_KNOWN {
                    known.rows.clear();
                }
                known.rows.insert(key.id.clone(), (key.stamp, pitch));
            }
        }
        known.guess = Some(long.pitches.guess());
    }
}

pub(crate) fn plugin(app: &mut App) {
    use crate::schedule::ClientSet;
    app.init_resource::<KnownHeights>()
        .add_observer(on_key)
        .configure_sets(
            Update,
            (LongLists::Plan, LongLists::Build, LongLists::Place)
                .chain()
                .in_set(ClientSet::Ui),
        )
        .add_systems(
            Update,
            (
                plan_lists.in_set(LongLists::Plan),
                place_lists.in_set(LongLists::Place),
            ),
        )
        .add_systems(PostUpdate, measure.after(UiSystems::Layout));
}

#[cfg(test)]
mod tests;
