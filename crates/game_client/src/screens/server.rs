//! The screen the server opened (ADR 0071): asked for with the inventory key, drawn from the
//! server's definition and this client's look, closed by either side. A click that asks for
//! something and a close by the player (Escape, or the key again) are told to the server; what
//! the server says of a session that is not the open one is dropped.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures::check_ready};
use game_content::screens::{Screen, ScreenDef};
use game_protocol::ScreenValue as WireValue;

use super::made::Answer;
use super::state::{ScreenOp, ScreenState, ScreenValue};
use super::view::open;
use super::{ScreenAction, ScreenRoot};
use crate::content;
use crate::content::ContentDir;
use crate::input::{Actions, action};
use crate::net::inventory::{ScreenRequest, ScreenTold, ServerScreens};
use crate::ui::popup::Over;

/// The session the server opened, until either side closes it.
#[derive(Resource, Default)]
pub(super) struct ServerScreen(Option<Opened>);

struct Opened {
    session: u16,
    /// `pack:name`.
    id: String,
    definition: ScreenDef,
    stage: Stage,
}

enum Stage {
    /// The look is being read; the values told meanwhile are applied when it is drawn.
    Reading {
        task: Task<Result<BTreeMap<String, Screen>, String>>,
        pending: Vec<ScreenOp>,
    },
    /// Drawn with this screen, which its root holds.
    Drawn(Arc<Screen>),
}

impl Opened {
    /// Whether `root` is the one drawn for this session.
    fn drew(&self, root: &ScreenRoot) -> bool {
        matches!(&self.stage, Stage::Drawn(screen) if Arc::ptr_eq(screen, &root.screen))
    }
}

/// Asks the server for the inventory screen. Under the player's controls: an open screen turns
/// them off.
pub(super) fn ask_with_key(
    actions: Actions<'_, '_>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    if actions.just_pressed(action::INVENTORY) {
        requests.write(ScreenRequest::OpenInventory);
    }
}

/// The inventory key closes the server's screen, as Escape does. Not under what the player types
/// (`input_gate::nothing_typed`): in a field of the screen it is a letter, as it is in a list that is open.
pub(super) fn close_with_key(
    actions: Actions<'_, '_>,
    opened: Res<'_, ServerScreen>,
    popups: Query<'_, '_, (), With<Over>>,
    roots: Query<'_, '_, (Entity, &ScreenRoot)>,
    mut commands: Commands<'_, '_>,
) {
    let Some(open) = opened.0.as_ref() else {
        return;
    };
    if actions.just_pressed(action::INVENTORY) && popups.is_empty() {
        for (entity, root) in &roots {
            if open.drew(root) {
                commands.entity(entity).despawn();
            }
        }
    }
}

/// The choices the player made on the server's screen are told to it.
pub(super) fn tell_inputs(
    opened: Res<'_, ServerScreen>,
    mut roots: Query<'_, '_, (&ScreenRoot, &mut ScreenState)>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let Some(open) = opened.0.as_ref() else {
        return;
    };
    for (root, mut state) in &mut roots {
        if !state.asked.has_unsent() || !open.drew(root) {
            continue;
        }
        for (input, value) in state.asked.take_unsent() {
            requests.write(ScreenRequest::Input {
                session: open.session,
                input,
                value,
            });
        }
    }
}

/// A click on the server's screen is told to it, by the action's place in the definition.
pub(super) fn tell_actions(
    mut clicks: MessageReader<'_, '_, ScreenAction>,
    opened: Res<'_, ServerScreen>,
    roots: Query<'_, '_, &ScreenRoot>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    for click in clicks.read() {
        let Some(open) = opened.0.as_ref() else {
            continue;
        };
        if !roots.get(click.screen).is_ok_and(|root| open.drew(root)) {
            continue;
        }
        let session = open.session;
        if let Some(action) = open.definition.action(&click.action) {
            requests.write(match click.offer {
                Some(offer) => ScreenRequest::Confirm {
                    session,
                    action,
                    offer,
                },
                None => ScreenRequest::Action { session, action },
            });
        }
    }
}

/// A drawn screen that is gone was closed by the player: the server is told.
pub(super) fn tell_closed(
    mut opened: ResMut<'_, ServerScreen>,
    roots: Query<'_, '_, &ScreenRoot>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let closed = opened
        .0
        .as_ref()
        .filter(|open| {
            matches!(open.stage, Stage::Drawn(_)) && !roots.iter().any(|root| open.drew(root))
        })
        .map(|open| open.session);
    if let Some(session) = closed {
        requests.write(ScreenRequest::Close { session });
        opened.0 = None;
    }
}

/// Applies what the server told of its screens.
pub(super) fn follow_server(
    mut told: MessageReader<'_, '_, ScreenTold>,
    (mut opened, mut answer): (ResMut<'_, ServerScreen>, ResMut<'_, Answer>),
    screens: Option<Res<'_, ServerScreens>>,
    content: Option<Res<'_, ContentDir>>,
    mut roots: Query<'_, '_, (Entity, &ScreenRoot, &mut ScreenState)>,
    mut requests: MessageWriter<'_, ScreenRequest>,
    mut commands: Commands<'_, '_>,
) {
    for message in told.read() {
        match message {
            ScreenTold::Open { session, screen } => {
                let found = screens.as_ref().and_then(|screens| screens.0.get(*screen));
                let (Some((id, definition)), Some(content)) = (found, content.as_ref()) else {
                    warn!(screen, "the server opened a screen this client cannot show");
                    requests.write(ScreenRequest::Close { session: *session });
                    continue;
                };
                // Read again at each opening: an edit shows without a restart.
                let folder = content.0.clone();
                let task = IoTaskPool::get().spawn(async move {
                    content::load_screens(&folder).map_err(|error| format!("{error:#}"))
                });
                opened.0 = Some(Opened {
                    session: *session,
                    id: id.to_owned(),
                    definition: definition.clone(),
                    stage: Stage::Reading {
                        task,
                        pending: Vec::new(),
                    },
                });
            }
            ScreenTold::Value {
                session,
                value,
                now,
            } => {
                let op = |definition: &ScreenDef| set_value(definition, *value, now);
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::Course {
                session,
                value,
                from,
                to,
                ticks,
            } => {
                let op = |definition: &ScreenDef| {
                    let name = definition.values.get(usize::from(*value))?.name.clone();
                    Some(ScreenOp::Run {
                        value: name,
                        from: *from,
                        to: *to,
                        ticks: *ticks,
                    })
                };
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::Input {
                session,
                input,
                now,
                answer,
            } => {
                let (input, now, answer) = (*input, now.clone(), *answer);
                let op = |_: &ScreenDef| Some(ScreenOp::Input { input, now, answer });
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::Option {
                session,
                input,
                option,
                refused,
            } => {
                let op = |_: &ScreenDef| {
                    Some(ScreenOp::Option {
                        input: *input,
                        option: *option,
                        refused: *refused,
                    })
                };
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::Offer {
                session,
                action,
                offer,
            } => {
                let op = |_: &ScreenDef| {
                    Some(ScreenOp::Offer {
                        action: *action,
                        offer: *offer,
                    })
                };
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::ListShown { session, list } => {
                let op = |_: &ScreenDef| Some(ScreenOp::ListShown { list: *list });
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::ListRows {
                session,
                list,
                loaded,
                rows,
            } => {
                let op = |_: &ScreenDef| {
                    let rows = rows.read().inspect_err(|error| warn!(list, "{error}"));
                    Some(ScreenOp::ListRows {
                        list: *list,
                        loaded: *loaded,
                        rows: rows.ok()?,
                    })
                };
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::ListGone {
                session,
                list,
                rows,
            } => {
                let op = |_: &ScreenDef| {
                    Some(ScreenOp::ListGone {
                        list: *list,
                        rows: rows.as_slice().to_vec(),
                    })
                };
                change(&mut opened, *session, op, &mut roots);
            }
            ScreenTold::Made { session, made } => {
                if (opened.0.as_ref()).is_some_and(|open| open.session == *session) {
                    answer.0 = Some(*made);
                }
            }
            ScreenTold::Close { session } => {
                if opened.0.take_if(|open| open.session == *session).is_none() {
                    continue;
                }
                // Every screen drawn: one closed before it was drawn still has the screen it
                // replaces under the player's eyes, and only this takes it away.
                for (entity, ..) in &roots {
                    commands.entity(entity).despawn();
                }
            }
        }
    }
}

/// Does to the open screen, if it is that of `session`, what `op` makes of its definition: once it is drawn.
fn change(
    opened: &mut ServerScreen,
    session: u16,
    op: impl FnOnce(&ScreenDef) -> Option<ScreenOp>,
    roots: &mut Query<'_, '_, (Entity, &ScreenRoot, &mut ScreenState)>,
) {
    let Some(open) = opened.0.as_mut().filter(|open| open.session == session) else {
        return;
    };
    let Some(op) = op(&open.definition) else {
        return;
    };
    if let Stage::Reading { pending, .. } = &mut open.stage {
        pending.push(op);
        return;
    }
    for (_, root, mut state) in roots {
        if open.drew(root)
            && let Err(error) = state.apply(op.clone())
        {
            warn!("screen {}: {error}", open.id);
        }
    }
}

/// Moves the numbers on their way on every screen.
pub(super) fn run_numbers(time: Res<'_, Time>, mut screens: Query<'_, '_, &mut ScreenState>) {
    for mut state in &mut screens {
        if state.runs() {
            state.run(time.delta_secs_f64());
        }
    }
}

/// Draws the server's screen once its look is read.
pub(super) fn draw(mut opened: ResMut<'_, ServerScreen>, mut commands: Commands<'_, '_>) {
    let Some(state) = opened.0.as_mut() else {
        return;
    };
    let Stage::Reading { task, pending } = &mut state.stage else {
        return;
    };
    let Some(read) = check_ready(task) else {
        return;
    };
    let pending = std::mem::take(pending);
    let look = match read {
        Ok(mut screens) => screens.remove(&state.id).and_then(|screen| screen.look),
        Err(error) => {
            error!("screens not read: {error}");
            None
        }
    };
    // Without a look nothing is drawn, and `tell_closed` then closes the session.
    let screen = Arc::new(Screen {
        definition: state.definition.clone(),
        look,
    });
    state.stage = Stage::Drawn(screen.clone());
    open(&mut commands, state.id.clone(), screen, pending);
}

/// The change of the screen's state that a told value is, by the definition's name for it.
fn set_value(definition: &ScreenDef, value: u8, now: &WireValue) -> Option<ScreenOp> {
    let name = definition.values.get(usize::from(value))?.name.clone();
    let now = match now {
        WireValue::Number(number) => ScreenValue::Number(*number),
        WireValue::Flag(flag) => ScreenValue::Flag(*flag),
        WireValue::Text(text) => ScreenValue::Text(text.as_str().to_owned()),
        // Items are shown with the slots, later.
        WireValue::Item(_) => return None,
    };
    Some(ScreenOp::Set(name, now))
}

#[cfg(test)]
mod tests {
    use game_content::screens::{ValueDef, ValueKind};

    use super::*;

    #[test]
    fn a_told_value_is_set_by_its_definitions_name() {
        let definition = ScreenDef {
            values: vec![ValueDef {
                name: "progress".to_owned(),
                kind: ValueKind::Number { min: 0, max: 10 },
            }],
            ..ScreenDef::default()
        };
        assert_eq!(
            set_value(&definition, 0, &WireValue::Number(4)),
            Some(ScreenOp::Set("progress".to_owned(), ScreenValue::Number(4)))
        );
        assert_eq!(set_value(&definition, 1, &WireValue::Number(4)), None);
    }
}
