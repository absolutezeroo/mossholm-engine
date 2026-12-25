//! A renderer that failed (a lost graphics card, its memory full): the game closes, and says why
//! in its log, to who ran it, and on the title of the next start.
//!
//! Bevy stops drawing and asks its [`RenderErrorHandler`] what to do (bevy_render 0.20.1,
//! `error_handler.rs`). Its own answer closes the window with one line in the log: a player sees
//! the game vanish. Ours closes it too: to go on drawing meets the same error every frame (a
//! flashing screen), and a new device would have nothing of what the game sent to the lost one.
//!
//! It closes as by its window's button: the app is dropped, and with it the integrated server,
//! which saves its world first (the `game` binary).

use std::fs::{self, File};
use std::io::{ErrorKind, Read as _};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use bevy::prelude::*;
use bevy::render::error_handler::{ErrorType, RenderError, RenderErrorHandler, RenderErrorPolicy};

/// What the next start tells, in the player's data folder.
const NOTE_FILE: &str = "last-failure.txt";
/// A note is one of our own sentences: no more of the file is read.
const NOTE_MAX_BYTES: u64 = 2_048;

/// Why the renderer failed, if it did. A copy outlives the app, which is gone once `App::run`
/// returned: the binary ends with the reason.
#[derive(Resource, Clone, Debug, Default)]
pub struct RenderFailure {
    reason: Arc<OnceLock<String>>,
    /// Where the next start reads it; `None` without a data folder, and in the tests' apps.
    note: Option<PathBuf>,
}

impl RenderFailure {
    /// Kept for the next start in `folder`, the player's data folder.
    pub(crate) fn kept_in(folder: Option<PathBuf>) -> Self {
        Self {
            note: folder.map(|folder| folder.join(NOTE_FILE)),
            ..default()
        }
    }

    /// Why this run's renderer failed.
    pub fn reason(&self) -> Option<&str> {
        self.reason.get().map(String::as_str)
    }

    /// What the last run left to tell, told once: the note is removed.
    pub(crate) fn take_note(&self) -> Option<String> {
        let path = self.note.as_deref()?;
        let mut text = String::new();
        let read =
            File::open(path).and_then(|file| file.take(NOTE_MAX_BYTES).read_to_string(&mut text));
        if read
            .as_ref()
            .is_err_and(|error| error.kind() == ErrorKind::NotFound)
        {
            return None;
        }
        if let Err(error) = fs::remove_file(path) {
            warn!(%error, path = %path.display(), "this note will be shown again");
        }
        let text = text.trim();
        (read.is_ok() && !text.is_empty()).then(|| text.to_owned())
    }

    fn leave_note(&self, text: &str) {
        let Some(path) = &self.note else {
            return;
        };
        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(path, text));
        if let Err(error) = written {
            error!(%error, "the next start cannot tell why the game closed");
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<RenderFailure>()
        .insert_resource(RenderErrorHandler(close_the_game));
}

/// What the player reads: what happened, and what may keep it from happening again.
fn player_text(error: ErrorType) -> &'static str {
    match error {
        ErrorType::OutOfMemory => {
            "The game had to close: the graphics card has no memory left. Lower the view \
             distance, the far view or the video memory limit in the options, or close the other \
             programs that use the card."
        }
        ErrorType::DeviceLost => {
            "The game had to close: the graphics card stopped answering. Its driver may have been \
             updated or have restarted; if it happens again, update the driver."
        }
        ErrorType::Validation | ErrorType::Internal => {
            "The game had to close: it could no longer draw. The log says why."
        }
    }
}

/// Closes the game on the first error. Bevy asks again every frame until the app is gone: once is
/// enough. The files are written on the main thread: nothing is drawn any more.
fn close_the_game(
    error: &RenderError,
    main_world: &mut World,
    _render_world: &mut World,
) -> RenderErrorPolicy {
    let failure = main_world.get_resource_or_init::<RenderFailure>().clone();
    let text = player_text(error.ty);
    let reason = format!("{text} ({:?}: {})", error.ty, error.description);
    if failure.reason.set(reason).is_ok() {
        // The renderer's own words were logged when the error was caught.
        error!("the renderer failed, the game closes: {:?}", error.ty);
        failure.leave_note(text);
        main_world.write_message(AppExit::error());
    }
    RenderErrorPolicy::StopRendering
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test, removed at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("game_client_{test}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn app(failure: RenderFailure) -> App {
        let mut app = App::new();
        app.insert_resource(failure).add_plugins(plugin);
        app
    }

    /// Bevy's call, as its render sub-app makes it.
    fn fail(app: &mut App, ty: ErrorType) -> RenderErrorPolicy {
        let error = RenderError {
            ty,
            description: "what wgpu says".to_owned(),
            source: None,
        };
        app.world_mut()
            .resource_scope(|world, handler: Mut<'_, RenderErrorHandler>| {
                (handler.0)(&error, world, &mut World::new())
            })
    }

    /// Failed before: Bevy's own handler closed the game, and nobody was told why. The error is
    /// met again every frame until the app is gone: the game closes once, on the first one.
    #[test]
    fn a_full_card_closes_the_game_once_and_the_next_start_tells_why() {
        let folder = Folder::new("render_failure");
        // The data folder does not exist yet.
        let failure = RenderFailure::kept_in(Some(folder.0.join("data")));
        assert_eq!(failure.take_note(), None);
        let mut app = app(failure.clone());
        for error in [
            ErrorType::OutOfMemory,
            ErrorType::DeviceLost,
            ErrorType::DeviceLost,
        ] {
            assert!(matches!(
                fail(&mut app, error),
                RenderErrorPolicy::StopRendering
            ));
        }
        assert_eq!(app.should_exit(), Some(AppExit::error()));
        assert_eq!(app.world().resource::<Messages<AppExit>>().len(), 1);
        drop(app);
        // The binary ends with the cause, wgpu's words included.
        let reason = failure.reason().unwrap();
        assert!(reason.contains("no memory left"), "{reason}");
        assert!(reason.contains("what wgpu says"), "{reason}");

        // The next start: told once.
        let next = RenderFailure::kept_in(Some(folder.0.join("data")));
        assert_eq!(next.reason(), None);
        assert_eq!(
            next.take_note().as_deref(),
            Some(player_text(ErrorType::OutOfMemory))
        );
        assert_eq!(next.take_note(), None);
    }

    /// Without a data folder the game still closes and its binary still says why.
    #[test]
    fn a_failure_without_a_data_folder_still_closes_the_game() {
        let failure = RenderFailure::kept_in(None);
        let mut app = app(failure.clone());
        fail(&mut app, ErrorType::DeviceLost);
        assert_eq!(app.should_exit(), Some(AppExit::error()));
        assert!(failure.reason().is_some());
        assert_eq!(failure.take_note(), None);
    }

    /// A damaged note is dropped, never shown nor met again.
    #[test]
    fn a_note_that_is_not_text_is_removed() {
        let folder = Folder::new("render_failure_note");
        fs::create_dir_all(&folder.0).unwrap();
        let note = folder.0.join(NOTE_FILE);
        fs::write(&note, [0xff, 0xfe, 0x00]).unwrap();
        let failure = RenderFailure::kept_in(Some(folder.0.clone()));
        assert_eq!(failure.take_note(), None);
        assert!(!note.exists());
    }
}
