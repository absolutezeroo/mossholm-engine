//! What the blocks and the items of a set of packs show on screens (ADR 0071, ADR 0088, ADR 0092): the screens they
//! name are found among those of every pack, and what does not fit is told, a mistake never hiding the next.

use std::collections::BTreeMap;

use super::super::BlockEntry;
use super::super::components::{WorkingBlock, group_problems, type_container, type_opens, working};
use crate::ContentError;
use crate::items::{HolderItems, ItemChanges, ItemError, ItemType, item_at};
use crate::screens::{MAX_SCREENS, ScreenDef, SlotHolder};

/// The items, those that hold stacks and those that packs changed.
type HoldingItems<'a> = (
    &'a [ItemType],
    &'a HolderItems,
    &'a BTreeMap<String, ItemChanges>,
);

/// What blocks do with screens, by the name of each type ([`super::ServerRules`]).
pub(super) struct Shown {
    pub containers: BTreeMap<String, String>,
    pub works: BTreeMap<String, WorkingBlock>,
    pub opens: BTreeMap<String, String>,
}

/// What `blocks` and the `items` that hold stacks show on `screens`, every mistake added to `errors` in this order:
/// containers, blocks that work, groups that are named, items, blocks that open a screen, how many screens there are.
pub(super) fn shown<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry> + Clone,
    items: HoldingItems<'_>,
    screens: &BTreeMap<String, ScreenDef>,
    errors: &mut Vec<ContentError>,
) -> Shown {
    let containers = containers(blocks.clone(), screens, errors);
    let mut works = BTreeMap::new();
    for block in blocks.clone() {
        let screen = type_container(block).and_then(|name| screens.get(name));
        match working(block, screen) {
            None => {}
            Some(Ok(working)) => {
                works.insert(block.name.clone(), working);
            }
            Some(Err(wrong)) => {
                errors.extend(wrong.into_iter().map(|message| told(block, message)));
            }
        }
    }
    for block in blocks.clone() {
        let screen = type_container(block).map(|name| screens.get(name));
        let wrong = group_problems(block, screen).into_iter();
        errors.extend(wrong.map(|message| told(block, message)));
    }
    check_holders(items, screens, errors);
    let opens = opens(blocks, screens, errors);
    if screens.len() > MAX_SCREENS {
        errors.push(ContentError::Screen {
            at: "the screens".to_owned(),
            message: format!("{} screens, at most {MAX_SCREENS}", screens.len()),
        });
    }
    Shown {
        containers,
        works,
        opens,
    }
}

/// `message`, about the screen that `block` names.
fn told(block: &BlockEntry, message: String) -> ContentError {
    ContentError::Screen {
        at: block.file.clone(),
        message,
    }
}

fn containers<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    screens: &BTreeMap<String, ScreenDef>,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, String> {
    let mut containers = BTreeMap::new();
    for block in blocks {
        let Some(screen) = type_container(block) else {
            continue;
        };
        let shown = screens
            .get(screen)
            .map_or(0, |screen| screen.slots_of(SlotHolder::Block));
        if shown == 0 {
            let problem =
                format!("`container`: `{screen}` is no screen with a `from: Block` slot group");
            errors.push(told(block, problem));
        }
        containers.insert(block.name.clone(), screen.to_owned());
    }
    containers
}

fn check_holders(
    (items, holders, changes): HoldingItems<'_>,
    screens: &BTreeMap<String, ScreenDef>,
    errors: &mut Vec<ContentError>,
) {
    for (name, screen) in holders.screens() {
        let held = screens.get(screen);
        let shown = held.map_or(0, |screen| screen.slots_of(SlotHolder::Held));
        // One whose own file is wrong is no item, and told already.
        let slots = (items.iter().find(|item| item.name == name))
            .and_then(|item| item.holds)
            .map_or(shown, |holds| holds.slots);
        let problem = if shown == 0 {
            format!("`screen`: `{screen}` is no screen with a `from: Held` slot group")
        } else if shown > slots {
            format!("`screen`: `{screen}` shows {shown} slots `from: Held`, and it holds {slots}")
        } else {
            continue;
        };
        errors.push(ContentError::Item {
            at: item_at(name, changes),
            error: ItemError::BadHolder {
                name: name.to_owned(),
                problem,
            },
        });
    }
}

fn opens<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    screens: &BTreeMap<String, ScreenDef>,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, String> {
    let mut opens = BTreeMap::new();
    for block in blocks {
        let Some(screen) = type_opens(block) else {
            continue;
        };
        let problem = match screens.get(screen) {
            None => Some(format!("`opens`: no loaded pack has the screen `{screen}`")),
            Some(shown) if shown.slots_of(SlotHolder::Block) > 0 => Some(format!(
                "`opens`: `{screen}` has a `from: Block` slot group, for a block with `container`"
            )),
            Some(shown) if shown.slots_of(SlotHolder::Held) > 0 => Some(format!(
                "`opens`: `{screen}` has a `from: Held` slot group, for an item that `holds` stacks"
            )),
            Some(_) => None,
        };
        errors.extend(problem.map(|message| told(block, message)));
        opens.insert(block.name.clone(), screen.to_owned());
    }
    opens
}
