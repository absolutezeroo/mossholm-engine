//! The folder of a world shown in the system's file explorer, as the Solo screen asks ([`SoloRequest::ShowFolder`]). The explorer
//! is a program of its own: started on a thread that waits for it, so that a frame never does, and never through a shell.
//! What is shown is the folder of a world by the store's own rule (`world_store::world_folder`): never a path
//! outside the worlds folder, never a link.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};

use bevy::prelude::*;
use game_client::{PlayerMessage, SoloRequest, Tell};
use game_server::world_store;

use crate::solo::SoloWorld;

/// The system's file explorer, given a folder.
#[cfg(target_os = "windows")]
const EXPLORER: &str = "explorer";
#[cfg(target_os = "macos")]
const EXPLORER: &str = "open";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const EXPLORER: &str = "xdg-open";

/// What the threads that started an explorer could not do.
#[derive(Resource)]
struct Refused {
    sender: Sender<PlayerMessage>,
    /// Behind a lock for `Sync` alone: one system reads it.
    receiver: Mutex<Receiver<PlayerMessage>>,
}

pub fn plugin(app: &mut App) {
    let (sender, receiver) = channel();
    app.insert_resource(Refused {
        sender,
        receiver: Mutex::new(receiver),
    })
    .add_observer(on_request)
    .add_systems(Update, tell_refused);
}

fn on_request(
    request: On<'_, '_, SoloRequest>,
    solo: Option<Res<'_, SoloWorld>>,
    refused: Res<'_, Refused>,
    mut commands: Commands<'_, '_>,
) {
    let (SoloRequest::ShowFolder(id), Some(solo)) = (request.event(), solo) else {
        return;
    };
    let folder = match world_store::world_folder(&solo.worlds_dir, id) {
        // Whole: the explorer has a folder of its own to start from.
        Ok(folder) => std::path::absolute(&folder).unwrap_or(folder),
        Err(error) => {
            warn!(%error, "a world's folder is not shown");
            let path = solo.worlds_dir.display().to_string();
            commands.trigger(Tell(PlayerMessage::FolderNotShown { path }));
            return;
        }
    };
    let sender = refused.sender.clone();
    let not_shown = PlayerMessage::FolderNotShown {
        path: folder.display().to_string(),
    };
    let started = std::thread::Builder::new()
        .name("file-explorer".to_owned())
        .spawn(move || {
            if let Err(error) = show(EXPLORER, &folder) {
                warn!(%error, "the file explorer did not open");
                // Nobody listens any more once the game closes.
                let _ = sender.send(PlayerMessage::FolderNotShown {
                    path: folder.display().to_string(),
                });
            }
        });
    if let Err(error) = started {
        warn!(%error, "no thread to start the file explorer");
        commands.trigger(Tell(not_shown));
    }
}

/// Starts `explorer` on `folder` and waits for it: some end at once, others with their window.
fn show(explorer: &str, folder: &Path) -> std::io::Result<()> {
    let status = Command::new(explorer)
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // Windows' explorer says 1 when all went well.
    if status.success() || cfg!(target_os = "windows") {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("{explorer}: {status}")))
    }
}

fn tell_refused(refused: Res<'_, Refused>, mut commands: Commands<'_, '_>) {
    let receiver = refused.receiver.lock();
    let receiver = receiver.unwrap_or_else(PoisonError::into_inner);
    for message in receiver.try_iter() {
        commands.trigger(Tell(message));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A program that is not there, one that fails, one that does not.
    #[test]
    fn an_explorer_that_does_not_open_is_told() {
        let folder = Path::new("/");
        assert!(show("no-such-explorer-of-files", folder).is_err());
        assert!(show("false", folder).is_err());
        assert!(show("true", folder).is_ok());
    }
}
