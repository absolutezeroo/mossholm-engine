//! What is heard, and what is not (F3+S): a panel, bottom left, of each sound with what makes it as loud as
//! it is, and of those that were to start and did not, with why. For whoever writes the sounds of a pack.
//!
//! All of it is what [`Voices`] already knows: hidden, the panel costs nothing.

pub mod lines;

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::Real;

use crate::debug_options::{DebugAction, DebugSettings};
use crate::sounds::options::SoundSettings;
use crate::sounds::places::Surroundings;
use crate::sounds::speaker::Speaker;
use crate::sounds::voices::{Missed, Told, Voices};

use lines::{SoundReport, report_lines};

/// How often it is written again: slower than the frames, to be read.
const EVERY: Duration = Duration::from_millis(250);

/// Whether the panel is shown.
#[derive(Resource, Default, PartialEq, Debug)]
pub struct SoundPanel(bool);

#[derive(Component)]
pub(super) struct Panel;

pub fn plugin(app: &mut App) {
    app.init_resource::<SoundPanel>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                toggle,
                tell.run_if(|panel: Res<'_, SoundPanel>| panel.0),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                // It shows this frame's sounds.
                .after(crate::sounds::subtitles::follow)
                // The triangles' panel, then the graphs, the overlay and the capture's line show and write
                // texts of their own.
                .before(super::triangles::toggle),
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
            left: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

pub(super) fn toggle(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut panel: ResMut<'_, SoundPanel>,
    mut panels: Query<'_, '_, &mut Visibility, With<Panel>>,
) {
    let presses = actions
        .read()
        .filter(|&&action| action == DebugAction::Sounds);
    if presses.count() % 2 == 0 {
        return;
    }
    panel.0 = !panel.0;
    for mut visibility in &mut panels {
        *visibility = if panel.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

fn tell(
    (time, panel, settings): (
        Res<'_, Time<Real>>,
        Res<'_, SoundPanel>,
        Res<'_, DebugSettings>,
    ),
    (voices, speaker, around, options): (
        Option<Res<'_, Voices>>,
        Option<Res<'_, Speaker>>,
        Option<Res<'_, Surroundings>>,
        Option<Res<'_, SoundSettings>>,
    ),
    mut panels: Query<'_, '_, &mut Text, With<Panel>>,
    mut next: Local<'_, Duration>,
) {
    let (Some(voices), Some(options)) = (voices, options) else {
        return;
    };
    // At once when it has just been shown.
    if !panel.is_changed() && time.elapsed() < *next {
        return;
    }
    *next = time.elapsed() + EVERY;
    let unheard = voices.unheard();
    let mut heard: Vec<Told> = voices.now().collect();
    heard.sort_by(|a, b| b.heard.loud.total_cmp(&a.heard.loud));
    let (twice, last_twice) = unheard.twice();
    let report = SoundReport {
        card: speaker.is_some_and(|speaker| speaker.is_open()),
        everything: options.whole(),
        most: options.most,
        most_others: options.most_others(),
        place: around.map(|around| (around.room.open, around.room.size, around.fluid.is_some())),
        now_s: voices.now_s(),
        heard,
        going: unheard.going().iter().map(Missed::clone).collect(),
        missed: unheard.last().take(settings.sound_lines).cloned().collect(),
        counts: unheard.counts().collect(),
        warnings: unheard.warnings(),
        twice,
        last_twice: last_twice.map(str::to_owned),
    };
    let text = report_lines(&report, settings.sound_lines).join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}
