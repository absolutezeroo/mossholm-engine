//! How long the server has not answered (audit CLIENT-08). The client asks for an answer ten
//! times a second (lightyear's pings), so a silence shows long before the link is given up, and
//! the game says so (`menu::notices`): until then the player went on in a world that had stopped.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::PingManager;
use lightyear::prelude::client::{Client, Connected};

use super::connection::ConnectionSettings;

/// The server's silence, over the session's connection.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct ServerSilence {
    /// The answers received so far.
    answers: u32,
    /// Since the last of them.
    lasted: Duration,
    /// Past `ConnectionSettings::silence_notice_ms`.
    long: bool,
}

impl ServerSilence {
    /// Whether it has lasted long enough to be told.
    pub fn is_long(&self) -> bool {
        self.long
    }

    /// A silence told, for the tests of who tells it.
    #[cfg(test)]
    pub(crate) fn told() -> Self {
        Self {
            long: true,
            ..Self::default()
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<ServerSilence>()
        .init_resource::<ConnectionSettings>()
        .add_systems(
            Update,
            measure_silence.in_set(crate::schedule::ClientSet::Receive),
        );
    crate::session::reset_on_leave::<ServerSilence>(app);
}

/// The time of the last frame, for the waits on the server's answers. A frame that hung counts for a
/// quarter of a second at most: the answers were waiting for it. Never `Time<Virtual>`: lightyear
/// slows that clock, down to a stop, to keep the client in step with the server, and a wait must not
/// last longer because of it.
pub(super) fn waited(time: &Time<Real>) -> Duration {
    time.delta().min(Duration::from_millis(250))
}

fn measure_silence(
    time: Res<'_, Time<Real>>,
    settings: Res<'_, ConnectionSettings>,
    links: Query<'_, '_, &PingManager, (With<Client>, With<Connected>)>,
    mut silence: ResMut<'_, ServerSilence>,
) {
    let answers = links.single().ok().map(|pings| pings.pongs_recv);
    let lasted = match answers {
        Some(answers) if answers == silence.answers => silence.lasted + waited(&time),
        _ => Duration::ZERO,
    };
    *silence = ServerSilence {
        answers: answers.unwrap_or_default(),
        lasted,
        long: lasted >= Duration::from_millis(settings.silence_notice_ms),
    };
}
