//! One choice among several, drawn otherwise than by the kit's cycler: a `Dropdown` or a `Radio` of a menu's look.
//! What they choose has the name a `Cycler` would give, and what is in them are elements as any other, with
//! what a choice has: its word (`choice`), whether it is made (`chosen`, `other`), whether it can be (`allowed`, `refused`,
//! and `why` not), and what a click does (`open`, `choose`). One that says nothing is drawn as the look `choices` says
//! ([`CHOICES`]). A menu refuses none of its choices: only a mod's screen does.

use super::load::error_at;
use super::menu::{ListSpec, MenuSpec, PLAIN, offers, widget_name};
use super::{Click, Element, ElementKind, Errors};

/// What the button of a `Dropdown` and of `Actions` does.
pub(super) const OPEN: &str = "open";
/// What the button of a choice, or of a row of a list, does.
pub(super) const CHOOSE: &str = "choose";
/// The lists whose items may have `Actions`: their menu builds what they open.
pub(super) const WITH_ACTIONS: [&str; 1] = ["worlds"];

/// The look that draws those that say nothing of themselves.
pub const CHOICES: &str = "choices";
/// What it draws, in the order it is asked for.
pub(super) const DRAWN: [&str; 2] = ["cycler:dropdown", "cycler:radio"];

/// What the elements inside a choice may name, instead of what their menu has.
pub(super) static INSIDE: MenuSpec = MenuSpec {
    name: "",
    actions: &[],
    required: &[],
    answers: &[],
    values: &[],
    widgets: &[],
    anywhere: &[],
    lists: &[],
    scrolls: false,
    conditions: &[],
    cases: &[],
    slots: &[],
    built_in: "",
};

/// One of the choices.
pub(super) static CHOICE: ListSpec = ListSpec {
    name: "",
    values: &["choice", "why"],
    actions: &["open", "choose"],
    conditions: &["chosen", "other", "allowed", "refused"],
    ..PLAIN
};

/// The values and the conditions the engine changes where they are, wherever the choice is.
pub(super) const FOLLOWED: [&str; 6] = ["choice", "why", "chosen", "other", "allowed", "refused"];

/// Whether one of the elements `of` makes what they are of the one chosen, whichever is chosen now.
pub(super) fn chooses(of: &[Element]) -> bool {
    [["chosen", "allowed"], ["other", "allowed"]]
        .iter()
        .all(|case| of.iter().any(|child| offers(child, case, CHOOSE)))
}

/// Every choice under `element` can be made, whichever is made now. `drawn`: this look draws those that say nothing.
pub(super) fn check(element: &Element, drawn: bool, file: &str, errors: &mut Errors) {
    let mut wrong = |message: &str| errors.push(error_at(file, message.to_owned()));
    match &element.kind {
        ElementKind::Dropdown { .. } | ElementKind::Radio { .. } if element.children.is_empty() => {
            if drawn {
                wrong("a Dropdown or a Radio of this look says how it is drawn");
            }
        }
        ElementKind::Dropdown { .. } => {
            let is_popup = |child: &&Element| child.kind == ElementKind::Popup;
            let mut popups = element.children.iter().filter(is_popup);
            match (popups.next(), popups.next()) {
                (Some(popup), None) => {
                    if popup.visible_if.is_some() {
                        wrong("a Popup takes no `visible_if`: it is there while it is open");
                    }
                    if !chooses(&popup.children) {
                        wrong("a Popup has a Button that does `choose`, `chosen` or `other`");
                    }
                    if does(popup, "open") {
                        wrong("`open` goes beside the Popup, not in it");
                    }
                }
                _ => wrong("a Dropdown has one Popup"),
            }
            let around = || element.children.iter().filter(|child| !is_popup(child));
            if !around().any(|child| offers(child, &[], "open")) {
                wrong("a Dropdown has a Button that does `open`, without a condition");
            }
            if around().any(|child| does(child, "choose") || conditions(child)) {
                wrong("`choose`, `chosen` and `other` go in the Popup");
            }
        }
        ElementKind::Actions => {
            for problem in actions(element) {
                wrong(problem);
            }
        }
        ElementKind::Radio { .. } => {
            if !chooses(&element.children) {
                wrong("a Radio has a Button that does `choose`, `chosen` or `other`");
            }
            if element.children.iter().any(|child| does(child, "open")) {
                wrong("a Radio opens nothing: `open` is of a Dropdown");
            }
        }
        _ => {}
    }
    let choice = matches!(
        element.kind,
        ElementKind::Dropdown { .. } | ElementKind::Radio { .. } | ElementKind::Actions
    );
    let holds = |child: &Element| {
        matches!(
            child.kind,
            ElementKind::Scroll
                | ElementKind::Status { .. }
                | ElementKind::Actions
                | ElementKind::Slot { .. }
                | ElementKind::SlotGrid { .. }
        ) || widget_name(child).is_some()
    };
    if choice && element.children.iter().any(|child| any(child, &holds)) {
        wrong("no Scroll, Status, slot nor other widget goes in a Dropdown, a Radio or Actions");
    }
    let astray = |child: &Element| child.kind == ElementKind::Popup;
    if !matches!(
        element.kind,
        ElementKind::Dropdown { .. } | ElementKind::Actions
    ) && element.children.iter().any(astray)
    {
        wrong("a Popup goes in a Dropdown or in Actions, not in what is in them");
    }
    for child in &element.children {
        check(child, drawn, file, errors);
    }
}

/// What is wrong with the `Actions` `element`.
fn actions(element: &Element) -> Vec<&'static str> {
    let mut problems = Vec::new();
    let is_popup = |child: &&Element| child.kind == ElementKind::Popup;
    let mut popups = element.children.iter().filter(is_popup);
    match (popups.next(), popups.next()) {
        (Some(popup), None) => {
            if popup.visible_if.is_some() {
                problems.push("a Popup takes no `visible_if`: it is there while it is open");
            }
            if does(popup, OPEN) {
                problems.push("`open` goes beside the Popup, not in it");
            }
            let is_button = |element: &Element| matches!(element.kind, ElementKind::Button { .. });
            if !any(popup, &is_button) {
                problems.push("the Popup of Actions has a Button");
            }
        }
        _ => problems.push("Actions has one Popup"),
    }
    let mut around = element.children.iter().filter(|child| !is_popup(child));
    if !around.any(|child| offers(child, &[], OPEN)) {
        problems.push("Actions has a Button that does `open`, without a condition");
    }
    problems
}

fn any(element: &Element, such: &dyn Fn(&Element) -> bool) -> bool {
    such(element) || element.children.iter().any(|child| any(child, such))
}

fn does(element: &Element, action: &str) -> bool {
    let clicks = |element: &Element| {
        matches!(&element.kind, ElementKind::Button { on_click, .. }
            if on_click.iter().any(|click| matches!(click, Click::Do(done) if done == action)))
    };
    any(element, &clicks)
}

fn conditions(element: &Element) -> bool {
    any(element, &|element| element.visible_if.is_some())
}

#[cfg(test)]
mod tests;
