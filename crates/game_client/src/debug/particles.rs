//! What each effect of the packs comes to (F3+E): a panel, bottom right, of how many of its particles there
//! are, how many come, how long they take to move, and how many did not come and why. F3+O keeps only the effect
//! under the crosshair, and all of them again. For whoever writes the particles of a pack.
//!
//! The pool counts all of it anyway; only the time is taken for the panel.

mod lines;

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::Real;

use crate::debug_options::{DebugAction, DebugSettings};
use crate::particles::options::ParticleSettings;
use crate::particles::pool::{Only, Pool};

use lines::{ParticleReport, report_lines};

/// How often it is written again: slower than the frames, to be read.
const EVERY: Duration = Duration::from_millis(250);

/// Whether the panel is shown.
#[derive(Resource, Default, PartialEq, Debug)]
pub struct ParticlePanel(bool);

#[derive(Component)]
struct Panel;

pub fn plugin(app: &mut App) {
    app.init_resource::<ParticlePanel>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                toggle,
                tell.run_if(|panel: Res<'_, ParticlePanel>| panel.0),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                .after(crate::sounds::subtitles::follow)
                // The sounds' panel, then the others, show and write texts of their own.
                .before(super::sounds::toggle),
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

fn toggle(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut panel: ResMut<'_, ParticlePanel>,
    pool: Option<ResMut<'_, Pool>>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut panels: Query<'_, '_, &mut Visibility, With<Panel>>,
) {
    let (mut shown, mut alone) = (panel.0, false);
    for action in actions.read() {
        match action {
            DebugAction::Particles => shown = !shown,
            DebugAction::ParticleAlone => alone = !alone,
            _ => {}
        }
    }
    if let Some(mut pool) = pool {
        if alone {
            let looked_at = cameras.iter().next().and_then(|camera| {
                let camera = camera.compute_transform();
                pool.looked_at(camera.translation, *camera.forward())
            });
            let only = (pool.only().is_none())
                .then_some(looked_at)
                .flatten()
                .map(Only::effect);
            pool.keep_only(only);
            // It says that the others are set aside.
            shown = true;
        }
        if shown {
            // Again after a session is left, whose pool is gone.
            if !pool.tally.timed {
                pool.tally.timed = true;
            }
        } else if panel.0 {
            pool.tally.timed = false;
        }
    }
    if panel.0 == shown {
        return;
    }
    panel.0 = shown;
    for mut visibility in &mut panels {
        *visibility = if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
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
