//! [`UiTheme`]: the sizes and colours of the menu widgets, in one place. Code values for now
//! (colours are not in `client.ron` yet, like the debug colours); the art pass restyles the
//! menu here.

use bevy::prelude::*;

/// Sizes in logical pixels, colours in sRGB.
#[derive(Resource, Clone, Debug)]
pub struct UiTheme {
    /// The screen behind the menus, over the sky or the world: opaque enough for the smallest
    /// text to be read over the sky (tests below).
    pub backdrop: Color,
    /// The loading and saving screens: opaque, they hide the world while it is not ready.
    pub loading_backdrop: Color,
    pub text: Color,
    /// A notice (why the last session ended).
    pub notice_text: Color,
    pub title_font_size: f32,
    pub notice_font_size: f32,
    pub button_font_size: f32,
    /// The least a button takes, as the other widths and heights: its label may ask for more.
    pub button_width: f32,
    /// A list row's buttons.
    pub compact_button_width: f32,
    /// Buttons with a long label (the pause menu's "Save and quit to title").
    pub wide_button_width: f32,
    pub button_height: f32,
    pub button_border: f32,
    pub button_radius: f32,
    /// A settings row: its widgets' height, its text and its smaller explanations.
    pub row_height: f32,
    pub row_font_size: f32,
    pub small_font_size: f32,
    /// The widget that edits a setting, and the small button beside it.
    pub row_widget_width: f32,
    pub row_button_width: f32,
    /// The widest a page of settings gets.
    pub page_width: f32,
    pub slider_thumb_width: f32,
    pub scrollbar_width: f32,
    /// Space between stacked widgets.
    pub gap: f32,
    pub button: Color,
    pub button_hovered: Color,
    pub button_pressed: Color,
    pub button_disabled: Color,
    pub button_border_color: Color,
    /// A text field's background, and a slider's or scroll bar's track.
    pub field: Color,
    /// Explanations, less important than `text`.
    pub faint_text: Color,
    /// The outline of what the keyboard acts on.
    pub focus: Color,
    pub focus_width: f32,
    /// The crosshair's side on screen, in pixels (`player::crosshair`: its look is the pack's
    /// texture; 30 draws the 15-pixel image twice its size, each pixel a 2 × 2 square).
    pub crosshair_size: f32,
    /// The emotes around the crosshair (`crate::emotes`): how far, and how wide each is.
    pub wheel_radius: f32,
    pub wheel_label_width: f32,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            backdrop: Color::srgba(0.08, 0.12, 0.2, 0.85),
            loading_backdrop: Color::srgb(0.16, 0.24, 0.34),
            text: Color::srgb(0.97, 0.96, 0.92),
            notice_text: Color::srgb(1.0, 0.78, 0.55),
            title_font_size: 64.0,
            notice_font_size: 20.0,
            button_font_size: 28.0,
            button_width: 280.0,
            compact_button_width: 140.0,
            // 22 characters of the default font (`ui::font`) at 28 px, with some margin.
            wide_button_width: 440.0,
            button_height: 60.0,
            button_border: 3.0,
            button_radius: 14.0,
            row_height: 38.0,
            row_font_size: 20.0,
            small_font_size: 15.0,
            row_widget_width: 300.0,
            row_button_width: 90.0,
            page_width: 1000.0,
            slider_thumb_width: 14.0,
            scrollbar_width: 10.0,
            gap: 14.0,
            button: Color::srgb(0.26, 0.46, 0.68),
            button_hovered: Color::srgb(0.33, 0.56, 0.8),
            button_pressed: Color::srgb(0.2, 0.36, 0.55),
            button_disabled: Color::srgb(0.35, 0.37, 0.4),
            button_border_color: Color::srgb(0.1, 0.16, 0.26),
            field: Color::srgb(0.12, 0.2, 0.32),
            faint_text: Color::srgb(0.78, 0.8, 0.82),
            focus: Color::srgb(1.0, 0.86, 0.45),
            focus_width: 3.0,
            crosshair_size: 30.0,
            wheel_radius: 170.0,
            wheel_label_width: 150.0,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<UiTheme>();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG 2.1's contrast between two opaque colours, 1 to 21.
    fn contrast(a: LinearRgba, b: LinearRgba) -> f32 {
        let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
        a.max(b) / a.min(b)
    }

    /// Every text of the menus is readable over the title's sky: 4.5 to 1, WCAG 2.1's least for
    /// small text. Failed before: notices, errors among them, were at 2.3 and explanations at 2.2.
    #[test]
    fn the_menus_texts_stand_out_from_their_background() {
        let theme = UiTheme::default();
        // Blended in linear space, as the renderer does.
        let over = theme.backdrop.to_linear();
        let sky = crate::SKY.to_linear();
        let mix = |over: f32, under: f32, alpha: f32| over * alpha + under * (1.0 - alpha);
        let behind = LinearRgba::rgb(
            mix(over.red, sky.red, over.alpha),
            mix(over.green, sky.green, over.alpha),
            mix(over.blue, sky.blue, over.alpha),
        );
        for (name, colour) in [
            ("text", theme.text),
            ("notice", theme.notice_text),
            ("explanation", theme.faint_text),
        ] {
            let found = contrast(colour.to_linear(), behind);
            assert!(found >= 4.5, "{name}: {found:.2} to 1");
        }
    }
}
