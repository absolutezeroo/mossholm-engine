//! The development preview (F3+U, [`DebugAction::ScreenPreview`]): the screens of the packs,
//! one after the other, with made-up values. It stands for the server until it opens screens
//! itself (roadmap I3). The files are read at each opening, on a task, so an edit shows without
//! a restart; a broken file keeps the last screens that loaded.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::ops::Bound;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::screens::{ListDef, Screen, ValueKind};
use game_protocol::{
    BoundedList, BoundedText, ListRow, RowNumber, RowSays, ScreenValue as WireValue,
};
use game_voxel::ItemTypeId;

use super::state::{ScreenOp, ScreenState, ScreenValue};
use super::view::open;
use super::{ScreenAction, ScreenRoot};
use crate::ClientPhase;
use crate::content;
use crate::content::ContentDir;
use crate::debug_options::DebugAction;
use crate::player::input_gate::PlayerControls;
use crate::schedule::ClientSet;
use crate::session::reset_on_leave;

#[derive(Resource, Default)]
pub(super) struct Preview {
    /// Those of the last read that held.
    screens: BTreeMap<String, Arc<Screen>>,
    loading: Option<Loading>,
}

struct Loading {
    /// The screen that was open, the next one of which is wanted.
    after: Option<String>,
    task: Task<Result<BTreeMap<String, Screen>, String>>,
}

impl Preview {
    /// Takes what a read gave, or keeps the last screens when it failed.
    pub(super) fn keep(&mut self, read: Result<BTreeMap<String, Screen>, String>) {
        match read {
            Ok(screens) => {
                self.screens = screens
                    .into_iter()
                    .map(|(id, screen)| (id, Arc::new(screen)))
                    .collect();
            }
            Err(error) => error!("screens not read again, the last ones stay: {error}"),
        }
    }

    /// Whether `root`'s screen is one of these: the preview opened it.
    fn opened(&self, root: &ScreenRoot) -> bool {
        self.screens
            .values()
            .any(|screen| Arc::ptr_eq(screen, &root.screen))
    }

    /// The first screen with a look after `after` (the first of all without it), by id.
    pub(super) fn next(&self, after: Option<&str>) -> Option<(&String, &Arc<Screen>)> {
        let from = after.map_or(Bound::Unbounded, Bound::Excluded);
        self.screens
            .range::<str, _>((from, Bound::Unbounded))
            .find(|(_, screen)| screen.look.is_some())
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Preview>().add_systems(
        Update,
        (
            ask.in_set(ClientSet::Controls),
            // Before the view writes the state into the nodes, in the same frame.
            (answer, show)
                .chain()
                .before(super::lists::arrange)
                .in_set(ClientSet::Ui),
        )
            .run_if(in_state(ClientPhase::InGame)),
    );
    reset_on_leave::<Preview>(app);
}

/// F3+U: reads the screens to open the next one, or closes after the last.
fn ask(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut preview: ResMut<'_, Preview>,
    controls: PlayerControls<'_, '_>,
    content: Option<Res<'_, ContentDir>>,
    shown: Query<'_, '_, (Entity, &ScreenRoot)>,
    mut commands: Commands<'_, '_>,
) {
    let pressed = actions
        .read()
        .filter(|&&action| action == DebugAction::ScreenPreview)
        .count()
        > 0;
    if !pressed || preview.loading.is_some() || controls.paused() || controls.console_open() {
        return;
    }
    let shown = shown.single().ok();
    if let Some((root, screen)) = shown
        && preview.next(Some(&screen.id)).is_none()
    {
        commands.entity(root).despawn();
        return;
    }
    let Some(content) = content else {
        warn!("no content folder to read screens from");
        return;
    };
    let folder = content.0.clone();
    preview.loading = Some(Loading {
        after: shown.map(|(_, screen)| screen.id.clone()),
        task: IoTaskPool::get().spawn(async move {
            content::load_screens(&folder).map_err(|error| format!("{error:#}"))
        }),
    });
}

/// Opens the screen once the files are read.
fn show(mut preview: ResMut<'_, Preview>, mut commands: Commands<'_, '_>) {
    let Some(loading) = &mut preview.loading else {
        return;
    };
    let Some(read) = check_ready(&mut loading.task) else {
        return;
    };
    let after = preview.loading.take().and_then(|loading| loading.after);
    preview.keep(read);
    match preview.next(after.as_deref()) {
        Some((id, screen)) => open(&mut commands, id.clone(), screen.clone(), made_up(screen)),
        None => info!("no screen to show: the packs have no `screens/` with a look"),
    }
}

/// How many rows a list is seen with: more than are in sight.
const ROWS: u16 = 40;

/// Values to see a screen with: numbers halfway, flags true, each text its value's name; rows in its lists.
pub(super) fn made_up(screen: &Screen) -> Vec<ScreenOp> {
    let lists = (0..).zip(&screen.definition.lists);
    let rows = lists.map(|(place, list)| ScreenOp::ListRows {
        list: place,
        loaded: true,
        // No two of the screen have the same number.
        rows: (0..ROWS)
            .filter_map(|row| made_up_row(list, u16::from(place) * ROWS + row, row))
            .collect(),
    });
    let values = (screen.definition.values.iter()).filter_map(|value| {
        let held = match value.kind {
            ValueKind::Number { min, max } => ScreenValue::Number(min.midpoint(max)),
            ValueKind::Flag => ScreenValue::Flag(true),
            ValueKind::Text { .. } => ScreenValue::Text(value.name.clone()),
            ValueKind::Item => return None,
        };
        Some(ScreenOp::Set(value.name.clone(), held))
    });
    values.chain(rows).collect()
}

/// The row of that place in `list`, each unlike the one before; one in five is refused where a reason may be given.
fn made_up_row(list: &ListDef, number: u16, place: u16) -> Option<ListRow> {
    let value = |kind: ValueKind, name: &str| match kind {
        ValueKind::Number { min, max } => {
            WireValue::Number(min.saturating_add(i32::from(place)).min(max))
        }
        ValueKind::Flag => WireValue::Flag(place.is_multiple_of(2)),
        ValueKind::Text { max_length } => {
            let words = format!("{name} {place}");
            let words: String = words.chars().take(usize::from(max_length)).collect();
            WireValue::Text(BoundedText::new(&words).unwrap_or_default())
        }
        ValueKind::Item => WireValue::Item(Some((ItemTypeId(place), NonZeroU16::MIN))),
    };
    let columns = list.columns.iter();
    let columns = columns.map(|column| value(column.kind, &column.name));
    let is_refused = place % 5 == 4 && !list.reasons.is_empty();
    Some(ListRow {
        number: RowNumber(number.into()),
        says: RowSays {
            refused: is_refused.then_some(0),
            columns: BoundedList::new(columns.collect())?,
        },
    })
}

/// What a server would answer: any action moves every number a tenth of its range on, back to
/// its minimum past the maximum. Only on a screen the preview opened: the server answers its
/// own.
pub(super) fn answer(
    mut actions: MessageReader<'_, '_, ScreenAction>,
    preview: Res<'_, Preview>,
    mut screens: Query<'_, '_, (&ScreenRoot, &mut ScreenState)>,
) {
    for action in actions.read() {
        let Ok((root, mut state)) = screens.get_mut(action.screen) else {
            continue;
        };
        if !preview.opened(root) {
            continue;
        }
        info!("screen {}: action {}", root.id, action.action);
        for value in &root.screen.definition.values {
            let ValueKind::Number { min, max } = value.kind else {
                continue;
            };
            let Some(&ScreenValue::Number(held)) = state.value(&value.name) else {
                continue;
            };
            let step = (max.saturating_sub(min) / 10).max(1);
            let next = if held >= max {
                min
            } else {
                held.saturating_add(step)
            };
            let op = ScreenOp::Set(value.name.clone(), ScreenValue::Number(next));
            if let Err(error) = state.apply(op) {
                warn!("screen {}: {error}", root.id);
            }
        }
    }
    for (root, mut state) in &mut screens {
        if preview.opened(root) {
            state.asked.play_alone();
        }
    }
}
