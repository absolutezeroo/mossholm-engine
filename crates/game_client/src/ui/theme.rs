//! [`UiTheme`]: the sizes and colours of the menu widgets, in one place. Code values for now
//! (colours are not in `client.ron` yet, like the debug colours); the toon art pass restyles
//! the menu here.

use bevy::prelude::*;

/// Sizes in logical pixels, colours in sRGB.
#[derive(Resource, Clone, Debug)]
pub struct UiTheme {
    /// The screen behind the menus.
    pub backdrop: Color,
    /// The loading and saving screens: opaque, they hide the world while it is not ready.
    pub loading_backdrop: Color,
    pub text: Color,
    /// A notice (why the last session ended).
    pub notice_text: Color,
    pub title_font_size: f32,
    pub notice_font_size: f32,
    pub button_font_size: f32,
    pub button_width: f32,
    /// A list row's buttons.
    pub compact_button_width: f32,
    /// Buttons with a long label (the pause menu's "Save and quit to title").
    pub wide_button_width: f32,
    pub button_height: f32,
    pub button_border: f32,
    pub button_radius: f32,
    /// Space between stacked widgets.
    pub gap: f32,
    pub button: Color,
    pub button_hovered: Color,
    pub button_pressed: Color,
    pub button_disabled: Color,
    pub button_border_color: Color,
    /// A text field's background.
    pub field: Color,
    /// The crosshair (`player::crosshair`): its square's side and bars' thickness, in pixels,
    /// and its colours (bars, and their outline so it shows on any terrain).
    pub crosshair_size: f32,
    pub crosshair_thickness: f32,
    pub crosshair: Color,
    pub crosshair_outline: Color,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            backdrop: Color::srgba(0.08, 0.12, 0.2, 0.55),
            loading_backdrop: Color::srgb(0.16, 0.24, 0.34),
            text: Color::srgb(0.97, 0.96, 0.92),
            notice_text: Color::srgb(1.0, 0.78, 0.55),
            title_font_size: 64.0,
            notice_font_size: 20.0,
            button_font_size: 28.0,
            button_width: 280.0,
            compact_button_width: 140.0,
            // 22 characters of Bevy's default font (FiraMono) at 28 px, with some margin.
            wide_button_width: 440.0,
            button_height: 60.0,
            button_border: 3.0,
            button_radius: 14.0,
            gap: 14.0,
            button: Color::srgb(0.26, 0.46, 0.68),
            button_hovered: Color::srgb(0.33, 0.56, 0.8),
            button_pressed: Color::srgb(0.2, 0.36, 0.55),
            button_disabled: Color::srgb(0.35, 0.37, 0.4),
            button_border_color: Color::srgb(0.1, 0.16, 0.26),
            field: Color::srgb(0.12, 0.2, 0.32),
            crosshair_size: 16.0,
            crosshair_thickness: 2.0,
            crosshair: Color::srgba(1.0, 1.0, 1.0, 0.9),
            crosshair_outline: Color::srgba(0.0, 0.0, 0.0, 0.55),
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<UiTheme>();
}
