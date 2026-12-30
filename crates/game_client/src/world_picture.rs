//! The picture of a world of this process, for its row in Solo (`docs/specs/ui-previews.md`): the world
//! as the camera draws it, without the interface, small and as a PNG.
//!
//! [`TakePicture`] asks for one, whoever triggers it: the pause does as it opens
//! (`menu::pause`). In that same frame [`pass`] draws the world, once it is whole and before the
//! interface goes over it, into an image of [`WIDTH`] by [`HEIGHT`]: the graphics card makes it
//! small, so little is read back. It comes some frames later, is encoded behind the frame, and is left in
//! the [`WorldPicture`] of its session, where the server's thread finds it as it closes the world.
//!
//! A world has one [`WorldPicture`], and one picture on its way at most: the [`Ticket`] of the one taken goes
//! with it, and gives the place back wherever it ends. A picture that comes once its world was left for
//! another finds its own world's place, or nobody: never the other's.
//!
//! Nothing ever waits for a picture. Without a renderer none is taken.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::message::MessageUpdateSystems;
use bevy::prelude::*;
use bevy::render::gpu_readback::{ReadbackComplete, ReadbackOnce};
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use bevy::tasks::AsyncComputeTaskPool;

use crate::app_state::AppState;
use crate::session::SessionReset;
use crate::terrain::places::WorkPlaces;

mod pass;

/// The size of a picture, in pixels.
const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;
/// What the card draws it in: as it is in a PNG, a byte a colour.
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;
/// After this long, one that never came is given up: another may be taken.
const GIVEN_UP_AFTER: Duration = Duration::from_secs(10);

/// Where the last picture of the world played is left, for whoever keeps the world's files. Inserted with
/// `LocalWorld` and removed with it.
#[derive(Resource, Clone, Debug, Default)]
pub struct WorldPicture(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    /// One is on its way.
    coming: AtomicBool,
    /// A PNG file. Never locked on the main thread.
    picture: Mutex<Option<Vec<u8>>>,
}

impl WorldPicture {
    /// The last picture that came, as a PNG file, if one did since the last call. One still on its way is
    /// not waited for.
    #[must_use]
    pub fn take(&self) -> Option<Vec<u8>> {
        let mut picture = (self.0.picture.lock()).unwrap_or_else(PoisonError::into_inner);
        picture.take()
    }

    /// Leaves the PNG file `png` as the picture of this world, over one not taken yet.
    pub fn leave(&self, png: Vec<u8>) {
        let mut picture = (self.0.picture.lock()).unwrap_or_else(PoisonError::into_inner);
        *picture = Some(png);
    }

    /// The right to take a picture of this world; `None` while another is on its way.
    fn ticket(&self) -> Option<Ticket> {
        let free = !self.0.coming.swap(true, Ordering::AcqRel);
        free.then(|| Ticket(self.clone()))
    }
}

/// The one picture on its way for its world. Dropped, another may be taken.
#[derive(Debug)]
struct Ticket(WorldPicture);

impl Drop for Ticket {
    fn drop(&mut self) {
        self.0.0.coming.store(false, Ordering::Release);
    }
}

/// Takes the picture of the world this process plays, in this frame. Nothing on a server's world, nor while
/// one is on its way.
#[derive(Event, Clone, Copy, Debug, Default)]
pub(crate) struct TakePicture;

/// A picture being read back from the card.
#[derive(Component)]
struct Coming {
    ticket: Option<Ticket>,
    given_up_at: Duration,
}

/// The image this frame's world is drawn into, on the one frame a picture is taken.
#[derive(Resource, Clone, Default)]
struct DrawnInto(Option<Handle<Image>>);

fn take(
    _: On<'_, '_, TakePicture>,
    world: Option<Res<'_, WorldPicture>>,
    images: Option<ResMut<'_, Assets<Image>>>,
    time: Res<'_, Time<Real>>,
    mut drawn: ResMut<'_, DrawnInto>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(world), Some(mut images)) = (world, images) else {
        return;
    };
    let Some(ticket) = world.ticket() else {
        return;
    };
    // A new one each time, empty: what is read is of this frame, or nothing.
    let mut image = Image::new_target_texture(WIDTH, HEIGHT, FORMAT, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    let image = images.add(image);
    drawn.0 = Some(image.clone());
    let coming = Coming {
        ticket: Some(ticket),
        given_up_at: time.elapsed() + GIVEN_UP_AFTER,
    };
    commands
        .spawn((coming, ReadbackOnce::texture(image)))
        .observe(arrived);
}

/// The image was drawn and is being read: nothing of the next frames goes in it.
fn draw_once(mut drawn: ResMut<'_, DrawnInto>) {
    if drawn.0.is_some() {
        drawn.0 = None;
    }
}

fn arrived(
    read: On<'_, '_, ReadbackComplete>,
    mut coming: Query<'_, '_, &mut Coming>,
    places: Option<Res<'_, WorkPlaces>>,
    mut commands: Commands<'_, '_>,
) {
    let ticket = (coming.get_mut(read.entity).ok()).and_then(|mut coming| coming.ticket.take());
    commands.entity(read.entity).despawn();
    let Some(ticket) = ticket else {
        return;
    };
    let pixels = read.data.clone();
    let places = places.as_deref().cloned().unwrap_or_default();
    AsyncComputeTaskPool::get()
        .spawn(async move {
            // A few milliseconds, once a pause: counted, never waiting for a turn.
            let _place = places.0.take();
            match encode(&pixels) {
                Ok(png) => ticket.0.leave(png),
                // The world keeps the picture it had.
                Err(why) => warn!("no picture is taken of this world: {why}"),
            }
        })
        .detach();
}

/// Gives up the pictures that never came (the card was lost, nothing was drawn).
fn give_up(
    coming: Query<'_, '_, (Entity, &Coming)>,
    time: Res<'_, Time<Real>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, picture) in &coming {
        if time.elapsed() >= picture.given_up_at {
            commands.entity(entity).despawn();
        }
    }
}

/// The PNG of what the card gave: rows of red, green, blue and alpha, each followed by what makes its
/// length round for the card.
fn encode(read: &[u8]) -> Result<Vec<u8>, String> {
    let (width, height) = (WIDTH as usize, HEIGHT as usize);
    let row = width * 4;
    let stride = read.len() / height;
    if stride < row || !read.len().is_multiple_of(height) {
        return Err(format!("{} bytes were read", read.len()));
    }
    let mut pixels = Vec::with_capacity(width * height * 3);
    for line in read.chunks_exact(stride) {
        for pixel in line[..row].as_chunks::<4>().0 {
            // The pass writes every pixel whole.
            if pixel[3] == 0 {
                return Err("nothing was drawn".to_owned());
            }
            pixels.extend_from_slice(&pixel[..3]);
        }
    }
    let picture = ::image::RgbImage::from_raw(WIDTH, HEIGHT, pixels).ok_or("its size is wrong")?;
    let mut file = Cursor::new(Vec::new());
    picture
        .write_to(&mut file, ::image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(file.into_inner())
}

/// The part of a view of `view` pixels a picture shows: its shape, as large as the view allows, at its
/// middle. Its corner then its size, as shares of the view.
fn cut(view: Vec2) -> Vec4 {
    let view = view.max(Vec2::ONE);
    let picture = Vec2::new(WIDTH as f32, HEIGHT as f32);
    let shown = picture / (picture / view).max_element() / view;
    let corner = (Vec2::ONE - shown) / 2.0;
    Vec4::new(corner.x, corner.y, shown.x, shown.y)
}

/// The picture goes with the session of its world, in a client that draws nothing too: whoever plays
/// the world gives it one all the same.
pub(crate) fn leave_with_the_session(app: &mut App) {
    app.add_systems(OnExit(AppState::Session), forget.in_set(SessionReset));
}

fn forget(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<WorldPicture>();
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<DrawnInto>()
        .add_observer(take)
        // That one has the whole world: ordered, as Bevy's own end of a readback.
        .add_systems(First, draw_once.after(MessageUpdateSystems))
        .add_systems(
            Update,
            give_up
                .run_if(any_with_component::<Coming>)
                .in_set(crate::schedule::ClientSet::Session),
        )
        .add_plugins(pass::plugin);
}

#[cfg(test)]
mod tests;
