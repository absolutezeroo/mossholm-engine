//! What each effect of the packs comes to: a panel, bottom right, of how many of its particles there are, how many
//! come, how long they take to move, and how many did not come and why. One may be kept alone: the first under
//! the crosshair once the player asks for it. For whoever writes the particles of a pack.
//!
//! The pool counts all of it anyway; only the time is taken for the panel.

mod lines;

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::Real;

use super::seen::{Seen, visibility};
use crate::debug_options::DebugSettings;
use crate::debug_options::shown::Entry;
use crate::particle_options::ParticleSettings;
use crate::particles::pool::{Only, Pool};

use lines::{ParticleReport, report_lines};

/// How often it is written again: slower than the frames, to be read.
const EVERY: Duration = Duration::from_millis(250);

/// Whether the panel is shown.
#[derive(Resource, Default, PartialEq, Debug)]
pub struct ParticlePanel(bool);

#[derive(Component)]
pub(super) struct Panel;

pub fn plugin(app: &mut App) {
    app.init_resource::<ParticlePanel>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                follow,
                tell.run_if(|panel: Res<'_, ParticlePanel>| panel.0),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                .after(crate::sounds::subtitles::follow)
                // The sounds' panel, then the others, show and write texts of their own.
                .before(super::sounds::follow),
        );
}

fn spawn_panel(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    commands.spawn((
        Panel,
        // The default font (`ui::font`) is monospace.
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(settings.graph_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(settings.overlay_background),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(4),
            right: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

/// The panel is there while the player wants it, and while an effect is alone: it says that the others are set aside.
pub(super) fn follow(
    seen: Seen<'_>,
    mut panel: ResMut<'_, ParticlePanel>,
    pool: Option<ResMut<'_, Pool>>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut panels: Query<'_, '_, &mut Visibility, With<Panel>>,
    mut was_alone: Local<'_, bool>,
) {
    let alone = seen.has(Entry::ParticleAlone);
    let is_seen = alone || seen.has(Entry::Particles);
    if let Some(mut pool) = pool {
        if alone && pool.only().is_none() {
            let looked_at = cameras.iter().next().and_then(|camera| {
                let camera = camera.compute_transform();
                pool.looked_at(camera.translation, *camera.forward())
            });
            // None there: the next frame looks again.
            if let Some(effect) = looked_at {
                pool.keep_only(Some(Only::effect(effect)));
            }
        } else if *was_alone && !alone {
            pool.keep_only(None);
        }
        if is_seen {
            // Again after a session is left, whose pool is gone.
            if !pool.tally.timed {
                pool.tally.timed = true;
            }
        } else if panel.0 {
            pool.tally.timed = false;
        }
    }
    *was_alone = alone;
    if panel.set_if_neq(ParticlePanel(is_seen)) {
        for mut shown in &mut panels {
            *shown = visibility(is_seen);
        }
    }
}

fn tell(
    (time, panel, settings): (
        Res<'_, Time<Real>>,
        Res<'_, ParticlePanel>,
        Res<'_, DebugSettings>,
    ),
    (pool, options): (Option<Res<'_, Pool>>, Option<Res<'_, ParticleSettings>>),
    mut panels: Query<'_, '_, &mut Text, With<Panel>>,
    mut next: Local<'_, Duration>,
) {
    let (Some(pool), Some(options)) = (pool, options) else {
        return;
    };
    // At once when it has just been shown.
    if !panel.is_changed() && time.elapsed() < *next {
        return;
    }
    *next = time.elapsed() + EVERY;
    let report = ParticleReport {
        there: pool.there(),
        most: options.most,
        decor_share: options.decor_share,
        kept_for_warnings: options.kept_for_warnings,
        only: pool.only().cloned(),
    };
    let text = report_lines(&report, settings.particle_lines).join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}
