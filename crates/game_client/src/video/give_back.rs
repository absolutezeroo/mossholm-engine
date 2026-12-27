//! What a finished frame held on the graphics card, given back behind the next one ([`GiveBack`]).
//!
//! Each frame hands the card some hundred short-lived things: the buffers its data was written
//! through, the groups that bound them, the commands themselves. wgpu lets go of them, one by one,
//! the first time it is called after the card has finished with them. Left alone, that is when the
//! next frame is sent (`Queue::submit`), on the thread that draws: 60 % of the time it took there
//! (stacks sampled on 2026-12-27, a flight at 32 chunks), which was taken for waiting on the card.
//!
//! So once a frame is sent, a thread of its own asks the card every [`BETWEEN_LOOKS`] whether it has
//! finished, and wgpu lets go of it all there. The next frame finds nothing left to do; if the card
//! is late, it does what it did before. The thread sleeps while the card has nothing to do. It is
//! no task of a pool: it mostly waits, which would hold one of the pool's threads.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::renderer::RenderDevice;
use bevy::render::{Render, RenderApp, RenderSystems};
use game_profiler::Measure;
use wgpu::PollType;

/// Between two looks at the card, while it has work: short beside a frame, long beside a look.
const BETWEEN_LOOKS: Duration = Duration::from_millis(1);

static LOOK: Measure = Measure::new("card.give_back");

pub fn plugin(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    match GiveBack::start() {
        Ok(give_back) => {
            render_app.insert_resource(give_back).add_systems(
                Render,
                // Once the frame is sent and shown.
                frame_sent.in_set(RenderSystems::Cleanup),
            );
        }
        // The frame that follows does it, as wgpu means it to.
        Err(error) => {
            warn!(%error, "no thread to give back what the graphics card has finished with");
        }
    }
}

/// The thread that gives back what the card has finished with, ended and waited for when dropped:
/// none may still use the device while the process ends.
#[derive(Resource, Debug)]
struct GiveBack {
    /// The device of each frame sent: another one after a lost card.
    sent: Option<SyncSender<RenderDevice>>,
    thread: Option<JoinHandle<()>>,
}

impl GiveBack {
    fn start() -> io::Result<Self> {
        // One is enough: a frame sent while another is told of changes nothing.
        let (sent, frames) = sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("card give back".to_owned())
            .spawn(move || run(&frames))?;
        Ok(Self {
            sent: Some(sent),
            thread: Some(thread),
        })
    }

    /// A frame was sent to the card of `device`. Never waits.
    fn frame_sent(&self, device: &RenderDevice) {
        if let Some(sent) = &self.sent {
            // Full: the thread is told already. Closed: it ended, and said why.
            let _ = sent.try_send(device.clone());
        }
    }
}

impl Drop for GiveBack {
    fn drop(&mut self) {
        // Closes the channel, which ends the thread at its next look.
        self.sent = None;
        if let Some(thread) = self.thread.take() {
            // It panics nowhere ([`look`]).
            let _ = thread.join();
        }
    }
}

fn frame_sent(device: Res<'_, RenderDevice>, give_back: Res<'_, GiveBack>) {
    give_back.frame_sent(&device);
}

/// Follows the frames until the channel closes.
fn run(frames: &Receiver<RenderDevice>) {
    while let Ok(mut device) = frames.recv() {
        loop {
            match look(&device) {
                Some(true) => {}
                // Nothing left: the next frame wakes it.
                Some(false) => break,
                None => return,
            }
            std::thread::sleep(BETWEEN_LOOKS);
            match frames.try_recv() {
                Ok(newer) => device = newer,
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }
}

/// Lets go of what the card has finished with, and says whether it still has work; `None` when it
/// can no longer be asked.
fn look(device: &RenderDevice) -> Option<bool> {
    // wgpu panics here on a lost card. The game says so by itself (`failure`), from the frame.
    let asked = catch_unwind(AssertUnwindSafe(|| {
        let _scope = LOOK.scope();
        device.poll(PollType::Poll)
    }));
    match asked {
        Ok(Ok(status)) => Some(!status.is_queue_empty()),
        // Only a wait that ran out: there is none.
        Ok(Err(_)) => Some(false),
        Err(_) => {
            warn!("the graphics card can no longer be asked what it has finished with");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use bevy::render::settings::{RenderCreation, WgpuFeatures, WgpuLimits};

    use super::*;
    use crate::test_app::noop_renderer;

    /// What waits for the end of a frame is told of it though no other frame is sent: twice, since
    /// the thread sleeps in between. Then it ends with its owner.
    #[test]
    fn a_frame_is_given_back_without_another_one() {
        let renderer = noop_renderer(WgpuFeatures::empty(), WgpuLimits::default());
        let RenderCreation::Manual(resources) = renderer else {
            panic!("the noop renderer is made by hand");
        };
        let (device, queue) = (resources.0.clone(), resources.1.clone());
        let give_back = GiveBack::start().unwrap();
        for frame in 0..2 {
            let done = Arc::new(AtomicBool::new(false));
            let told = Arc::clone(&done);
            queue.submit([]);
            queue.on_submitted_work_done(move || told.store(true, Ordering::Release));
            give_back.frame_sent(&device);
            let deadline = Instant::now() + Duration::from_secs(30);
            while !done.load(Ordering::Acquire) {
                assert!(
                    Instant::now() < deadline,
                    "frame {frame} was never given back"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        drop(give_back);
    }
}
