//! What just happened, told to the player once for a few seconds, over every menu and the game. What lasts is told by
//! the notices of the game (`menu/notices.rs`), for as long as it is true.
//!
//! - **Typed**: what may be told is a [`PlayerMessage`], and nothing else; its words are a key of the language files, and
//!   whether it is an error and how long it stays follow from what it is. Anything of the client tells one with [`Tell`];
//!   the server and the mods do not.
//! - **Bounded**: [`AT_ONCE`] are shown, [`WAITING`] wait for their turn, the rest is left out. One told again while it is
//!   there stays longer instead of being there twice.
//! - It takes no click and no focus. Where it is and how it looks is `assets/ui/menus/messages.ron` (ADR 0079).

use std::collections::VecDeque;
use std::time::Duration;

use bevy::prelude::*;

use crate::looks::{self, Facts, Item, Menus, Parts};
use crate::texts::{Said, Texts};
use crate::ui::theme::UiTheme;

/// How many are shown at once.
const AT_ONCE: usize = 3;
/// How many wait at most.
const WAITING: usize = 16;

/// Everything the player may be told so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerMessage {
    /// The world of this name was deleted, as asked.
    WorldDeleted { name: String },
    /// A world was copied; this is the name of the copy.
    WorldCopied { name: String },
    /// The system's file explorer could not be started on this folder.
    FolderNotShown { path: String },
    /// The order chosen for the worlds is lost when the game closes.
    OrderNotKept,
    /// `client.ron` could not be written.
    SettingsNotSaved { reason: String },
    /// The menus of the packs were read again, as asked (F3+R).
    MenusRead,
    /// They were not: so many things of their files do not hold, told in the log.
    MenusNotRead { problems: usize },
}

/// Tells the player `0`.
#[derive(Event, Clone, Debug, PartialEq, Eq)]
pub struct Tell(pub PlayerMessage);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// What was asked for is done.
    Done,
    Error,
}

impl Kind {
    /// The condition of the look that holds of it.
    const fn condition(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Error => "error",
        }
    }

    const fn lasts(self) -> Duration {
        Duration::from_secs(match self {
            Self::Done => 4,
            Self::Error => 8,
        })
    }
}

impl PlayerMessage {
    const fn kind(&self) -> Kind {
        match self {
            Self::WorldDeleted { .. } | Self::WorldCopied { .. } | Self::MenusRead => Kind::Done,
            Self::FolderNotShown { .. }
            | Self::OrderNotKept
            | Self::SettingsNotSaved { .. }
            | Self::MenusNotRead { .. } => Kind::Error,
        }
    }

    fn said(&self) -> Said {
        match self {
            Self::WorldDeleted { name } => Said::with("mossholm.message.world_deleted", &[name]),
            Self::WorldCopied { name } => Said::with("mossholm.message.world_copied", &[name]),
            Self::FolderNotShown { path } => {
                Said::with("mossholm.message.folder_not_shown", &[path])
            }
            Self::OrderNotKept => Said::text("mossholm.message.order_not_kept"),
            Self::SettingsNotSaved { reason } => {
                Said::with("mossholm.message.settings_not_saved", &[reason])
            }
            Self::MenusRead => Said::text("mossholm.message.menus_read"),
            Self::MenusNotRead { problems } => {
                Said::with("mossholm.message.menus_not_read", &[problems])
            }
        }
    }
}

/// Those shown, the oldest first, each with when it goes; then those that wait.
#[derive(Resource, Default, Debug)]
struct Messages {
    shown: Vec<(PlayerMessage, Duration)>,
    waiting: VecDeque<PlayerMessage>,
}

impl Messages {
    fn tell(&mut self, message: PlayerMessage, now: Duration) {
        let until = now + message.kind().lasts();
        if let Some((_, end)) = self.shown.iter_mut().find(|(told, _)| *told == message) {
            *end = until;
        } else if self.waiting.contains(&message) {
            // It has all its time to come.
        } else if self.shown.len() < AT_ONCE {
            self.shown.push((message, until));
        } else if self.waiting.len() < WAITING {
            self.waiting.push_back(message);
        } else {
            debug!("too many messages at once, one is left out: {message:?}");
        }
    }

    /// Those whose time is over go, and the next come.
    fn step(&mut self, now: Duration) {
        self.shown.retain(|(_, until)| *until > now);
        while self.shown.len() < AT_ONCE
            && let Some(message) = self.waiting.pop_front()
        {
            let until = now + message.kind().lasts();
            self.shown.push((message, until));
        }
    }
}

/// The root of the messages, with those it was built for.
#[derive(Component, Debug)]
struct Shown(Vec<PlayerMessage>);

fn on_tell(tell: On<'_, '_, Tell>, time: Res<'_, Time>, mut messages: ResMut<'_, Messages>) {
    messages.tell(tell.event().0.clone(), time.elapsed());
}

/// Builds the messages again when others are to be shown, or in other words.
fn show(
    // Not the real time: a long frame, as a world opens, takes nothing from what nobody could read.
    time: Res<'_, Time>,
    mut messages: ResMut<'_, Messages>,
    roots: Query<'_, '_, (Entity, &Shown)>,
    (menus, theme, texts): (Res<'_, Menus>, Res<'_, UiTheme>, Res<'_, Texts>),
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    messages.step(time.elapsed());
    let told: Vec<PlayerMessage> = (messages.shown.iter())
        .map(|(message, _)| message.clone())
        .collect();
    let same =
        roots.iter().all(|(_, shown)| shown.0 == told) && roots.is_empty() == told.is_empty();
    if same && !(texts.is_changed() || menus.is_changed() || theme.is_changed()) {
        return;
    }
    for (root, _) in &roots {
        commands.entity(root).despawn();
    }
    if told.is_empty() {
        return;
    }
    let items = |name: &str| -> Vec<Item> {
        if name != "messages" {
            return Vec::new();
        }
        let item = |message: &PlayerMessage| Item {
            values: vec![("message", message.said().word(&texts))],
            holds: vec![message.kind().condition()],
            ..Item::default()
        };
        told.iter().map(item).collect()
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let facts = Facts {
        items: &items,
        ..Facts::quiet(Color::NONE)
    };
    let root = looks::spawn_over_game(&mut commands, "messages", (), parts, facts);
    if let Some(root) = root {
        // Over every screen and what is asked over them: nothing of it is picked.
        commands.entity(root).insert((Shown(told), GlobalZIndex(3)));
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Messages>()
        .init_resource::<Menus>()
        .init_resource::<Texts>()
        .add_observer(on_tell)
        .add_systems(Update, show.in_set(crate::schedule::ClientSet::Ui));
}

#[cfg(test)]
mod tests;
