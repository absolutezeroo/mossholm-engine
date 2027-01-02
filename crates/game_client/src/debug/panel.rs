//! The box that a debug tool writes its text in ([`panel`]), the same for all.

use bevy::prelude::*;

use crate::debug_options::DebugSettings;

/// A box without text yet, hidden, at the edges of the window that `place` says.
pub(super) fn panel(settings: &DebugSettings, place: Node) -> impl Bundle + use<> {
    (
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
            padding: UiRect::all(px(6)),
            ..place
        },
        Visibility::Hidden,
    )
}
