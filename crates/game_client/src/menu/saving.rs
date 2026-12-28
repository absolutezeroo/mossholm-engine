//! The leaving screen: while `AppState::Leaving` lasts, an opaque screen says
//! "Saving world..." when the session left work behind (`LeavingWork`: the `game` binary's
//! integrated server saving and closing its world), else "Leaving...". The client waits there
//! without freezing (ADR 0028: the server thread is polled, never joined on the main thread);
//! the title follows once the work is done.

use bevy::prelude::*;

use crate::app_state::AppState;
use crate::looks::{self, Facts, Menus, Parts, Status};
use crate::session::LeavingWork;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

/// The leaving screen's line.
#[derive(Component)]
pub(super) struct LeavingText;

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(AppState::Leaving), open_leaving)
        .add_systems(
            Update,
            follow_leaving
                .run_if(in_state(AppState::Leaving))
                .in_set(crate::schedule::ClientSet::Ui)
                // It writes its own line, a mod screen its own texts.
                .ambiguous_with(crate::screens::ScreenView),
        );
}

/// The line for a leave with or without work left behind.
fn leaving_text(saving: bool, texts: &Texts) -> String {
    texts.get(if saving {
        "mossholm.saving.world"
    } else {
        "mossholm.saving.leaving"
    })
}

fn open_leaving(
    mut commands: Commands<'_, '_>,
    work: Query<'_, '_, (), With<LeavingWork>>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let mark = |line: &mut EntityCommands<'_>| {
        line.insert(LeavingText);
    };
    let facts = Facts {
        holds: &|_| false,
        act: &|_, _, _| false,
        value: &|_| None,
        items: &|_| Vec::new(),
        long: None,
        widget: &|_, _, _| None,
        notice: None,
        status: Some(Status {
            words: leaving_text(!work.is_empty(), &texts),
            mark: &mark,
        }),
        focus: false,
        backdrop: theme.loading_backdrop,
    };
    let despawn = DespawnOnExit(AppState::Leaving);
    looks::spawn(&mut commands, "saving", despawn, parts, facts);
}

/// "Saving world..." until the work is done (the client entities go first, the work last).
pub(super) fn follow_leaving(
    work: Query<'_, '_, (), With<LeavingWork>>,
    mut lines: Query<'_, '_, &mut Text, With<LeavingText>>,
    texts: Res<'_, Texts>,
) {
    let wanted = leaving_text(!work.is_empty(), &texts);
    for mut line in &mut lines {
        if line.0 != wanted {
            line.0.clone_from(&wanted);
        }
    }
}

#[cfg(test)]
mod tests;
