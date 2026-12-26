//! The sound card ([`Speaker`]): opened on a task once there is a window, and tried again from time to time
//! when there is none. Kira itself goes to another card when the one in use is taken away.

use bevy::platform::cell::SyncCell;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use bevy::time::Real;
use bevy::window::{PrimaryWindow, RawHandleWrapper};
use kira::DefaultBackend;

use super::engine::Engine;

/// How long until it is tried again, in seconds.
const AGAIN_S: f64 = 10.0;

type Opened = Result<Engine<DefaultBackend>, String>;

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Opening(Task<Opened>),
    // Never read by two threads: only changed.
    Open(Box<SyncCell<Engine<DefaultBackend>>>),
}

#[derive(Resource, Default)]
pub struct Speaker {
    state: State,
    again_s: f64,
    /// That there is none was said.
    told: bool,
}

impl Speaker {
    /// What plays; `None` without a card.
    pub fn engine(&mut self) -> Option<&mut Engine<DefaultBackend>> {
        match &mut self.state {
            State::Open(engine) => Some(engine.get()),
            State::Closed | State::Opening(_) => None,
        }
    }

    #[cfg(feature = "debug_remote")]
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }
}

/// Opens it. Not without a real window: a tool that looks at the game makes no noise.
pub(super) fn open(
    mut speaker: ResMut<'_, Speaker>,
    time: Res<'_, Time<Real>>,
    windows: Query<'_, '_, (), (With<PrimaryWindow>, With<RawHandleWrapper>)>,
) {
    let now = time.elapsed_secs_f64();
    let speaker = &mut *speaker;
    match &mut speaker.state {
        State::Closed if now >= speaker.again_s && !windows.is_empty() => {
            let opening = async { Engine::<DefaultBackend>::open(default()) };
            speaker.state = State::Opening(IoTaskPool::get().spawn(opening));
        }
        State::Opening(task) => match check_ready(task) {
            Some(Ok(engine)) => {
                info!("the sound card is open");
                speaker.state = State::Open(Box::new(SyncCell::new(engine)));
            }
            Some(Err(error)) => {
                if !speaker.told {
                    warn!("no sound, the card does not open, tried again later: {error}");
                }
                speaker.told = true;
                speaker.again_s = now + AGAIN_S;
                speaker.state = State::Closed;
            }
            None => {}
        },
        State::Closed | State::Open(_) => {}
    }
}
