//! Layouts that answer to the room they have: a list of rules on an element of a menu, each with the
//! room it is for and what it changes.
//!
//! In a menu the room is what the element's parent leaves inside its padding, in the interface's own pixels.
//! In a mod's screen, whose pixels are whole ones, it is the window's in those of the look: [`SCREEN_CANVAS`](super::SCREEN_CANVAS)
//! at least, unless the window is smaller than that. Every rule that holds applies, in the order of the file: where two say the same thing, the last one is kept.
//! So one room gives one layout, however it was come to.
//!
//! What is refused when the file is read ([`check`]): a rule measuring a parent whose size follows what
//! it holds, which the rule would change in turn, for ever; and a rule that hides anything but a
//! decoration.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::look::{Element, ElementKind, Flow, Layout, Length};

/// The most rules of one element.
pub const MAX_RESPONSIVE_RULES: usize = 16;

/// The least room the interface is ever left with, however small the window or large the player wants it.
pub const LEAST_ROOM: RoomSize = RoomSize {
    width: 800,
    height: 450,
};
/// The room of a menu that does not say in how little it stands.
pub const USUAL_ROOM: RoomSize = RoomSize {
    width: 1280,
    height: 720,
};

/// A room, in the interface's pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomSize {
    pub width: u16,
    pub height: u16,
}

/// What changes of an element's layout in some rooms. What it leaves out stays as the layout, or an
/// earlier rule that holds, says.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResponsiveRule {
    /// The rooms it is for.
    pub when: Room,
    /// As the layout's, as the six below.
    pub direction: Option<Flow>,
    pub width: Option<Length>,
    pub height: Option<Length>,
    pub max_width: Option<Length>,
    pub gap: Option<u16>,
    pub padding: Option<u16>,
    pub grow: Option<bool>,
    /// It is not shown and takes no room. Only for a decoration: a panel, an image or a fixed text, with
    /// nothing else in it.
    pub hidden: Option<bool>,
    /// It is not shown while the element of this name is: there is room for one of the two. In a mod's screen only.
    pub gives_way_to: Option<String>,
}

/// Bounds of a room: in a menu, what an element's parent leaves inside its padding, in the interface's pixels; in a mod's
/// screen, the window, in the look's. All those written hold together; at least one is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Room {
    /// This wide or wider.
    pub min_width: Option<u16>,
    /// Narrower than this: `max_width: 900` and `min_width: 900` share every room between them.
    pub max_width: Option<u16>,
    /// This high or higher.
    pub min_height: Option<u16>,
    /// Lower than this.
    pub max_height: Option<u16>,
}

impl Room {
    fn holds(self, width: f32, height: f32) -> bool {
        let within = |side: f32, min: Option<u16>, max: Option<u16>| {
            min.is_none_or(|min| side >= f32::from(min))
                && max.is_none_or(|max| side < f32::from(max))
        };
        within(width, self.min_width, self.max_width)
            && within(height, self.min_height, self.max_height)
    }

    fn of_width(self) -> bool {
        self.min_width.is_some() || self.max_width.is_some()
    }

    fn of_height(self) -> bool {
        self.min_height.is_some() || self.max_height.is_some()
    }
}

impl Layout {
    /// This layout in a parent leaving `width` by `height`, and whether the element is then hidden.
    #[must_use]
    pub fn in_room(&self, width: f32, height: f32) -> (Self, bool) {
        let mut layout = Self {
            responsive: Vec::new(),
            ..self.clone()
        };
        let mut hidden = false;
        for rule in &self.responsive {
            if !rule.when.holds(width, height) {
                continue;
            }
            layout.direction = rule.direction.or(layout.direction);
            layout.width = rule.width.or(layout.width);
            layout.height = rule.height.or(layout.height);
            layout.max_width = rule.max_width.or(layout.max_width);
            layout.gap = rule.gap.unwrap_or(layout.gap);
            layout.padding = rule.padding.unwrap_or(layout.padding);
            layout.grow = rule.grow.unwrap_or(layout.grow);
            hidden = rule.hidden.unwrap_or(hidden);
        }
        (layout, hidden)
    }

    /// The name of the element that this one gives way to in a room of `width` by `height`.
    #[must_use]
    pub fn gives_way_to(&self, width: f32, height: f32) -> Option<&str> {
        let held = self.responsive.iter().rev();
        held.filter(|rule| rule.when.holds(width, height))
            .find_map(|rule| rule.gives_way_to.as_deref())
    }

    /// The rules that hold in a parent leaving `width` by `height`, counted from 1 in the order of the file.
    pub fn rules_in_room(&self, width: f32, height: f32) -> impl Iterator<Item = usize> {
        (self.responsive.iter().zip(1..))
            .filter(move |(rule, _)| rule.when.holds(width, height))
            .map(|(_, number)| number)
    }
}

/// Which sides of an element are known without looking at what it holds, whatever rules hold: those that a
/// rule of its children may measure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Settled {
    width: bool,
    height: bool,
}

/// Tells `problem` what is wrong with the `least_room` of a look. `menu`: only a menu has one.
pub(super) fn check_least(room: RoomSize, menu: bool, problem: &mut dyn FnMut(String)) {
    if !menu {
        problem("only a menu has a `least_room`".to_owned());
    }
    let (least, usual) = (LEAST_ROOM, USUAL_ROOM);
    if !(least.width..=usual.width).contains(&room.width)
        || !(least.height..=usual.height).contains(&room.height)
    {
        problem(format!(
            "`least_room` goes from {} x {} to {} x {}",
            least.width, least.height, usual.width, usual.height
        ));
    }
}

/// Which elements of a look give way, by the names of both.
type Ways<'a> = BTreeMap<&'a str, Vec<&'a str>>;

/// Tells `problem` what is wrong with the rules of a mod's screen, and of which element, as [`check`]. The window is what
/// they measure: no rule can change it.
pub(super) fn check_screen(root: &Element, problem: &mut dyn FnMut(usize, String)) {
    let (mut names, mut ways) = (BTreeSet::new(), Ways::new());
    gather(root, &mut names, &mut ways);
    in_window(root, (&names, &ways), &mut 0, problem);
}

fn given_way(element: &Element) -> impl Iterator<Item = &str> {
    let rules = element.layout.responsive.iter();
    rules.filter_map(|rule| rule.gives_way_to.as_deref())
}

fn gather<'a>(element: &'a Element, names: &mut BTreeSet<&'a str>, ways: &mut Ways<'a>) {
    if let Some(name) = element.name.as_deref() {
        names.insert(name);
        ways.insert(name, given_way(element).collect());
    }
    for child in &element.children {
        gather(child, names, ways);
    }
}

/// Whether what gives way to `from` would in the end give way to `name`: with all of them shown, none would be.
fn comes_back(from: &str, name: &str, ways: &Ways<'_>) -> bool {
    let mut met = BTreeSet::new();
    let mut left = vec![from];
    while let Some(at) = left.pop() {
        if at == name {
            return true;
        }
        if met.insert(at) {
            left.extend(ways.get(at).into_iter().flatten().copied());
        }
    }
    false
}

fn holds_name(element: &Element, name: &str) -> bool {
    let mut children = element.children.iter();
    children.any(|child| child.name.as_deref() == Some(name) || holds_name(child, name))
}

fn in_window(
    element: &Element,
    (names, ways): (&BTreeSet<&str>, &Ways<'_>),
    met: &mut usize,
    problem: &mut dyn FnMut(usize, String),
) {
    let index = *met;
    if !element.layout.responsive.is_empty() {
        let window = Settled {
            width: true,
            height: true,
        };
        rules(element, window, &mut |message| problem(index, message));
    }
    for to in given_way(element) {
        let own = element.name.as_deref();
        if !names.contains(to) {
            problem(index, format!("gives_way_to: unknown element `{to}`"));
        } else if holds_name(element, to) || own.is_some_and(|own| comes_back(to, own, ways)) {
            problem(
                index,
                format!(
                    "gives_way_to: `{to}` is in it, or gives way to it: neither would be shown"
                ),
            );
        }
    }
    for child in &element.children {
        *met += 1;
        in_window(child, (names, ways), met, problem);
    }
}

/// Tells `problem` what is wrong with the rules of a menu's look, and of which element: how many come before it,
/// each before those inside it. `menu`: a look over the game has none.
pub(super) fn check(root: &Element, menu: bool, problem: &mut dyn FnMut(usize, String)) {
    if !root.layout.responsive.is_empty() {
        problem(
            0,
            "`responsive` goes on an element inside the root, which has no parent".to_owned(),
        );
    }
    // The engine gives the root the whole window.
    let window = Settled {
        width: true,
        height: true,
    };
    children(root, window, (true, menu), &mut 0, problem);
}

fn children(
    parent: &Element,
    room: Settled,
    (root, menu): (bool, bool),
    met: &mut usize,
    problem: &mut dyn FnMut(usize, String),
) {
    let flows = flows(parent, root);
    for child in &parent.children {
        *met += 1;
        let index = *met;
        if !child.layout.responsive.is_empty() {
            if menu {
                rules(child, room, &mut |message| problem(index, message));
            } else {
                problem(
                    index,
                    "what is over the game has no `responsive` rules".to_owned(),
                );
            }
            if given_way(child).next().is_some() {
                problem(
                    index,
                    "only in a mod's screen an element `gives_way_to`".to_owned(),
                );
            }
        }
        let own = settled(parent, room, &flows, child);
        children(child, own, (false, menu), met, problem);
    }
}

fn rules(element: &Element, room: Settled, problem: &mut dyn FnMut(String)) {
    let rules = &element.layout.responsive;
    if !matches!(
        element.kind,
        ElementKind::Panel
            | ElementKind::List { .. }
            | ElementKind::Dropdown { .. }
            | ElementKind::Radio { .. }
            | ElementKind::Actions
            | ElementKind::Image { fill: None, .. }
            | ElementKind::Text { .. }
    ) {
        problem(
            "`responsive` goes on a Panel, a List, a Dropdown, a Radio, Actions, an Image or a Text"
                .to_owned(),
        );
    }
    if rules.len() > MAX_RESPONSIVE_RULES {
        problem(format!(
            "{} responsive rules, at most {MAX_RESPONSIVE_RULES}",
            rules.len()
        ));
    }
    for (index, rule) in rules.iter().enumerate() {
        let mut wrong =
            |message: &str| problem(format!("responsive rule {}: {message}", index + 1));
        let when = rule.when;
        if !when.of_width() && !when.of_height() {
            wrong("`when` needs one bound at least");
        }
        let empty = |min: Option<u16>, max: Option<u16>| {
            max.is_some_and(|max| max <= min.unwrap_or_default())
        };
        if empty(when.min_width, when.max_width) || empty(when.min_height, when.max_height) {
            wrong("no room is within these bounds: a `max` is above its `min`");
        }
        let nothing = ResponsiveRule {
            when,
            ..ResponsiveRule::default()
        };
        if *rule == nothing {
            wrong("it changes nothing");
        }
        for length in [rule.width, rule.height, rule.max_width] {
            if matches!(
                length,
                Some(Length::Px(0) | Length::Percent(0) | Length::Percent(101..))
            ) {
                wrong("expected a length above 0, and 100 percent at most");
            }
        }
        if when.of_width() && !room.width || when.of_height() && !room.height {
            wrong(
                "it measures a parent whose size follows what is in it, which the rule changes: give \
                 that parent a width, or a height, of its own",
            );
        }
        if rule.hidden == Some(true) && !is_decoration(element) {
            wrong(
                "only a decoration is hidden: a Panel, an Image or a fixed Text, without a condition, \
                 holding nothing else",
            );
        }
    }
}

/// Whether a player loses nothing they could do or had to know without `element`.
fn is_decoration(element: &Element) -> bool {
    if matches!(&element.kind, ElementKind::Text { with, .. } if !with.is_empty()) {
        return false;
    }
    let plain = matches!(
        element.kind,
        ElementKind::Panel
            | ElementKind::Image { fill: None, .. }
            | ElementKind::Text {
                value: None,
                text: Some(_),
                ..
            }
    );
    plain && element.visible_if.is_none() && element.children.iter().all(is_decoration)
}

/// The directions the children of `parent` may flow in, whatever rules hold.
fn flows(parent: &Element, root: bool) -> Vec<Flow> {
    if parent.kind == ElementKind::Scroll {
        return vec![Flow::Column];
    }
    let layout = &parent.layout;
    if root && layout.direction != Some(Flow::Column) {
        // A menu's root is a column and that of a look over the game a row: neither is said here.
        return vec![Flow::Row, Flow::Column];
    }
    std::iter::once(layout.direction.unwrap_or(Flow::Row))
        .chain(layout.responsive.iter().filter_map(|rule| rule.direction))
        .collect()
}

fn settled(parent: &Element, room: Settled, flows: &[Flow], element: &Element) -> Settled {
    let layout = &element.layout;
    match element.kind {
        // As wide as its parent; as high as its rows, as far as they are concerned.
        ElementKind::Scroll => Settled {
            width: layout.grow
                && layout.at.is_none()
                && room.width
                && flows.iter().all(|flow| *flow == Flow::Column),
            height: false,
        },
        ElementKind::Panel
        | ElementKind::List { .. }
        | ElementKind::Dropdown { .. }
        | ElementKind::Radio { .. }
        | ElementKind::Actions => {
            // A scrolled column stretches its rows.
            let stretched =
                parent.kind == ElementKind::Scroll && parent.layout.grow && layout.at.is_none();
            let of =
                |own: Option<Length>, ruled: fn(&ResponsiveRule) -> Option<Length>, room, fills| {
                    let known = |length: Length| matches!(length, Length::Px(_)) || room;
                    own.map_or(room && fills, known)
                        && layout.responsive.iter().filter_map(ruled).all(known)
                };
            // A bound in percent is one of a room as unsettled as the width would be.
            let bounded = of(
                layout.max_width.or(Some(Length::Px(1))),
                |rule| rule.max_width,
                room.width,
                false,
            );
            Settled {
                width: bounded
                    && of(
                        layout.width,
                        |rule| rule.width,
                        room.width,
                        stretched || fills(parent, flows, Flow::Row, element),
                    ),
                height: of(
                    layout.height,
                    |rule| rule.height,
                    room.height,
                    fills(parent, flows, Flow::Column, element),
                ),
            }
        }
        // Over the menu, wherever it is opened from.
        ElementKind::Popup => Settled {
            width: matches!(layout.width, Some(Length::Px(_))),
            height: false,
        },
        // Its children are put in the scrolled column itself.
        ElementKind::Template { .. } => Settled {
            width: parent.kind == ElementKind::Scroll && room.width,
            height: false,
        },
        _ => Settled {
            width: false,
            height: false,
        },
    }
}

/// Whether `element` takes along `flow` what its siblings leave, whatever it holds: alone to grow, and none
/// of them to shrink, or the room would be shared by what each holds.
fn fills(parent: &Element, flows: &[Flow], flow: Flow, element: &Element) -> bool {
    let grows = |of: &Element| {
        of.layout.grow
            || of
                .layout
                .responsive
                .iter()
                .any(|rule| rule.grow == Some(true))
    };
    let always = element.layout.grow
        && element.layout.at.is_none()
        && !element
            .layout
            .responsive
            .iter()
            .any(|rule| rule.grow == Some(false));
    always
        && flows.iter().all(|own| *own == flow)
        && parent.children.iter().all(|other| {
            std::ptr::eq(other, element)
                || other.layout.at.is_some()
                || !(grows(other) || other.layout.clip || other.kind == ElementKind::Scroll)
        })
}

#[cfg(test)]
mod tests;
