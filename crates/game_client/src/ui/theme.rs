//! [`UiTheme`]: the sizes and colours of the menus, in one place. A pack sets any of them in
//! `assets/ui/theme.ron` ([`ThemeFile`]), the engine pack's first then the others' over it; what
//! no file says keeps the value below.
//!
//! For a player who asks for contrast (`interface.contrast`) the theme is another one, made from it
//! ([`UiTheme::for_player`]): opaque behind words, brighter and wider at the edges, then what the packs say of it
//! ([`ContrastFile`]).

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use game_content::lang::{MAX_ROLE_BYTES, is_role};
use serde::Deserialize;

use crate::content;
use crate::texts::InterfaceSettings;

/// Sizes in logical pixels, colours in sRGB.
#[derive(Resource, Clone, PartialEq, Debug)]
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
    /// A tab's least width.
    pub compact_button_width: f32,
    pub button_height: f32,
    pub button_border: f32,
    pub button_radius: f32,
    /// A settings row: its widgets' height, its text and its smaller explanations.
    pub row_height: f32,
    pub row_font_size: f32,
    pub small_font_size: f32,
    /// The widget that edits a setting.
    pub row_widget_width: f32,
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
    /// How far from the middle of the screen the emotes are (`crate::emotes`).
    pub wheel_radius: f32,
    /// What is drawn over the game (`ui::places`): how far from the edges, how far from one another, and the side of
    /// the square kept clear in the middle, where the player aims.
    pub display_margin: f32,
    pub display_gap: f32,
    pub display_clear: f32,
    /// The room left and right of a button's label.
    pub button_padding: f32,
    /// Between a focused widget and its outline.
    pub focus_offset: f32,
    /// Between the rows of a scrolled page.
    pub list_gap: f32,
    /// Between a list and its scrollbar, and the bar's shortest thumb.
    pub scroll_padding: f32,
    pub scrollbar_min_thumb: f32,
    /// A slider's mark of the default value, and its thumb's border and corners.
    pub slider_mark_width: f32,
    pub slider_thumb_border: f32,
    pub slider_thumb_radius: f32,
    /// Between two tabs.
    pub tab_gap: f32,
    /// Inside a text field, around its text, and its corners.
    pub field_padding_x: f32,
    pub field_padding_y: f32,
    pub field_radius: f32,
    /// A console line sent, a failed one, the mark of a failure, and the log behind them.
    pub console_echo: Color,
    pub console_error: Color,
    pub console_mark: Color,
    pub console_background: Color,
    /// The colours of the words that a text of the language files says are a `warning`, a `bonus`... (`ui::rich`).
    pub roles: BTreeMap<String, Color>,
    pub sounds: UiSounds,
    /// What the packs say of it for a player who asks for contrast, the last over the others.
    contrast: Vec<ContrastFile>,
    /// While it is that player's: the theme it was made from.
    plain: Option<Box<UiTheme>>,
}

/// The contrast with the words from which a background lets them be read, and with what is behind from which an edge is
/// seen: WCAG 2.1's.
pub(crate) const READ: f32 = 4.5;
pub(crate) const SEEN: f32 = 3.0;

/// How wide a border and the outline of the focus are at least for a player who asks for contrast, where no pack says.
pub(crate) const LEAST_BORDER: f32 = 2.0;
const LEAST_FOCUS: f32 = 5.0;

/// WCAG 2.1's contrast between two opaque colours, 1 to 21.
pub(crate) fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (
        a.to_linear().luminance() + 0.05,
        b.to_linear().luminance() + 0.05,
    );
    a.max(b) / a.min(b)
}

impl UiTheme {
    /// Whether it is that of a player who asks for contrast.
    pub(crate) fn has_contrast(&self) -> bool {
        self.plain.is_some()
    }

    /// The theme for a player who asks for `contrast` or not, whichever this one is of.
    #[must_use]
    pub(crate) fn for_player(&self, contrast: bool) -> Self {
        let plain = self.plain.as_deref().unwrap_or(self);
        if contrast {
            plain.contrasted()
        } else {
            plain.clone()
        }
    }

    fn contrasted(&self) -> Self {
        let mut theme = Self {
            backdrop: self.backdrop.with_alpha(1.0),
            console_background: self.console_background.with_alpha(1.0),
            field: self.field.with_alpha(1.0),
            faint_text: self.text,
            // Seen on whatever the words are read on.
            button_border_color: self.text,
            button_border: self.button_border.max(LEAST_BORDER),
            focus_width: self.focus_width.max(LEAST_FOCUS),
            plain: Some(Box::new(self.clone())),
            ..self.clone()
        };
        for said in &self.contrast {
            // What does not hold was told as the file was read.
            said.apply(&mut theme, &mut Vec::new());
        }
        theme
    }
}

/// The most roles of a theme, all packs' together.
pub const MAX_ROLES: usize = 256;

/// The sounds of the menus and the screens, `pack:name` of a pack's `assets/sounds/`; `None` is silent.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UiSounds {
    /// A button is pressed.
    pub press: Option<String>,
    /// A switch is turned.
    pub toggle: Option<String>,
    /// A slider moves.
    pub slide: Option<String>,
    /// Another choice, another tab, or a stack picked up or put down.
    pub choose: Option<String>,
    /// A menu, a screen or the console opens, or closes.
    pub open: Option<String>,
    pub close: Option<String>,
    /// What was asked for is refused.
    pub refused: Option<String>,
}

impl Default for UiSounds {
    fn default() -> Self {
        let own = |name: &str| Some(format!("{}:ui_{name}", game_content::pack::ENGINE_PACK_ID));
        Self {
            press: own("press"),
            toggle: own("toggle"),
            slide: own("slide"),
            choose: own("choose"),
            open: own("open"),
            close: own("close"),
            refused: own("refused"),
        }
    }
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
            button_height: 60.0,
            button_border: 3.0,
            button_radius: 14.0,
            row_height: 38.0,
            row_font_size: 20.0,
            small_font_size: 15.0,
            row_widget_width: 300.0,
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
            wheel_radius: 170.0,
            display_margin: 12.0,
            display_gap: 8.0,
            display_clear: 120.0,
            button_padding: 7.0,
            focus_offset: 1.0,
            list_gap: 9.8,
            scroll_padding: 7.0,
            scrollbar_min_thumb: 24.0,
            slider_mark_width: 2.0,
            slider_thumb_border: 2.0,
            slider_thumb_radius: 4.0,
            tab_gap: 7.0,
            field_padding_x: 8.4,
            field_padding_y: 3.5,
            field_radius: 7.0,
            console_echo: Color::srgb(0.72, 0.74, 0.78),
            console_error: Color::srgb(1.0, 0.62, 0.55),
            console_mark: Color::srgb(1.0, 0.36, 0.3),
            console_background: Color::srgba(0.05, 0.08, 0.14, 0.6),
            roles: [
                ("warning", Color::srgb(1.0, 0.78, 0.55)),
                ("bonus", Color::srgb(0.62, 0.88, 0.54)),
                ("malus", Color::srgb(1.0, 0.75, 0.69)),
                ("quiet", Color::srgb(0.78, 0.8, 0.82)),
                ("strong", Color::srgb(1.0, 0.86, 0.45)),
            ]
            .map(|(role, color)| (role.to_owned(), color))
            .into(),
            sounds: UiSounds::default(),
            contrast: Vec::new(),
            plain: None,
        }
    }
}

/// The largest size a theme may give, in logical pixels.
pub const MAX_THEME_SIZE: f32 = 4096.0;

/// The contents of a pack's `assets/ui/theme.ron`: each field of [`UiTheme`], left out to keep
/// it. Colours are `"RRGGBB"` or `"RRGGBBAA"`, sizes are logical pixels from 0 to
/// [`MAX_THEME_SIZE`].
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeFile {
    pub backdrop: Option<String>,
    pub loading_backdrop: Option<String>,
    pub text: Option<String>,
    pub notice_text: Option<String>,
    pub button: Option<String>,
    pub button_hovered: Option<String>,
    pub button_pressed: Option<String>,
    pub button_disabled: Option<String>,
    pub button_border_color: Option<String>,
    pub field: Option<String>,
    pub faint_text: Option<String>,
    pub focus: Option<String>,
    pub title_font_size: Option<f32>,
    pub notice_font_size: Option<f32>,
    pub button_font_size: Option<f32>,
    pub button_width: Option<f32>,
    pub compact_button_width: Option<f32>,
    pub button_height: Option<f32>,
    pub button_border: Option<f32>,
    pub button_radius: Option<f32>,
    pub row_height: Option<f32>,
    pub row_font_size: Option<f32>,
    pub small_font_size: Option<f32>,
    pub row_widget_width: Option<f32>,
    pub slider_thumb_width: Option<f32>,
    pub scrollbar_width: Option<f32>,
    pub gap: Option<f32>,
    pub focus_width: Option<f32>,
    pub wheel_radius: Option<f32>,
    pub display_margin: Option<f32>,
    pub display_gap: Option<f32>,
    pub display_clear: Option<f32>,
    pub button_padding: Option<f32>,
    pub focus_offset: Option<f32>,
    pub list_gap: Option<f32>,
    pub scroll_padding: Option<f32>,
    pub scrollbar_min_thumb: Option<f32>,
    pub slider_mark_width: Option<f32>,
    pub slider_thumb_border: Option<f32>,
    pub slider_thumb_radius: Option<f32>,
    pub tab_gap: Option<f32>,
    pub field_padding_x: Option<f32>,
    pub field_padding_y: Option<f32>,
    pub field_radius: Option<f32>,
    pub console_echo: Option<String>,
    pub console_error: Option<String>,
    pub console_mark: Option<String>,
    pub console_background: Option<String>,
    /// The colours of the roles that texts give their words, by name, added to those of the packs before: `<warning>words</>`
    /// in a language file is of the role `warning`.
    pub roles: Option<BTreeMap<String, String>>,
    pub sounds: Option<SoundsFile>,
    /// What changes for a player who asks for contrast in their options. Without it the theme is made opaque behind words,
    /// with borders of the colour of the words and a wider outline of the focus.
    pub contrast: Option<ContrastFile>,
}

/// The theme of a player who asks for contrast, where it is not what the engine makes of the usual one: the fields of the
/// same names of `theme.ron`.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContrastFile {
    pub backdrop: Option<String>,
    pub text: Option<String>,
    pub notice_text: Option<String>,
    pub faint_text: Option<String>,
    pub button: Option<String>,
    pub button_hovered: Option<String>,
    pub button_pressed: Option<String>,
    pub button_disabled: Option<String>,
    pub button_border_color: Option<String>,
    pub field: Option<String>,
    pub focus: Option<String>,
    pub button_border: Option<f32>,
    pub focus_width: Option<f32>,
    /// Those that change, by name.
    pub roles: Option<BTreeMap<String, String>>,
}

/// The sounds of the menus and the screens: each is `pack:name`, a sound of a pack's `assets/sounds/`, or
/// `""` for none; left out to keep it.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundsFile {
    /// A button is pressed.
    pub press: Option<String>,
    /// A switch is turned.
    pub toggle: Option<String>,
    /// A slider moves.
    pub slide: Option<String>,
    /// Another choice, another tab, or a stack picked up or put down.
    pub choose: Option<String>,
    /// A menu, a screen or the console opens.
    pub open: Option<String>,
    pub close: Option<String>,
    /// What was asked for is refused.
    pub refused: Option<String>,
}

impl SoundsFile {
    fn apply(&self, sounds: &mut UiSounds, errors: &mut Vec<String>) {
        macro_rules! names {
            ($($name:ident),+) => {$(
                match self.$name.as_deref() {
                    None => {}
                    Some("") => sounds.$name = None,
                    Some(name) if game_voxel::registry::is_valid_name(name) => {
                        sounds.$name = Some(name.to_owned());
                    }
                    Some(name) => errors.push(format!(
                        "sounds.{} `{name}`: expected `pack:name`",
                        stringify!($name)
                    )),
                }
            )+};
        }
        names!(press, toggle, slide, choose, open, close, refused);
    }
}

/// Writes the colours a file says over those of a theme; one that does not hold is left out and told, `at` before its name.
macro_rules! colours {
    ($file:expr, $theme:expr, $errors:expr, $at:literal: $($name:ident),+ $(,)?) => {$(
        if let Some(hex) = &$file.$name {
            match Srgba::hex(hex) {
                Ok(colour) if matches!(hex.len(), 6 | 8) => $theme.$name = colour.into(),
                _ => $errors.push(format!(
                    "{} `{hex}`: expected `RRGGBB` or `RRGGBBAA`",
                    concat!($at, stringify!($name))
                )),
            }
        }
    )+};
}

/// The same of its sizes.
macro_rules! sizes {
    ($file:expr, $theme:expr, $errors:expr, $at:literal: $($name:ident),+ $(,)?) => {$(
        if let Some(size) = $file.$name {
            if (0.0..=MAX_THEME_SIZE).contains(&size) {
                $theme.$name = size;
            } else {
                $errors.push(format!(
                    "{} {size}: expected 0 to {MAX_THEME_SIZE}",
                    concat!($at, stringify!($name))
                ));
            }
        }
    )+};
}

/// The same of the colours of its roles.
fn apply_roles(
    said: Option<&BTreeMap<String, String>>,
    roles: &mut BTreeMap<String, Color>,
    errors: &mut Vec<String>,
    at: &str,
) {
    for (role, hex) in said.into_iter().flatten() {
        let colour = Srgba::hex(hex).ok().filter(|_| matches!(hex.len(), 6 | 8));
        let there = roles.contains_key(role) || roles.len() < MAX_ROLES;
        match colour {
            Some(colour) if is_role(role) && there => {
                roles.insert(role.clone(), colour.into());
            }
            _ => errors.push(format!(
                "{at}roles.{role} `{hex}`: expected `[a-z0-9_]`, {MAX_ROLE_BYTES} bytes at most, with `RRGGBB` or \
                 `RRGGBBAA`, {MAX_ROLES} roles in all"
            )),
        }
    }
}

impl ContrastFile {
    fn apply(&self, theme: &mut UiTheme, errors: &mut Vec<String>) {
        colours!(self, theme, errors, "contrast.":
            backdrop,
            text,
            notice_text,
            faint_text,
            button,
            button_hovered,
            button_pressed,
            button_disabled,
            button_border_color,
            field,
            focus,
        );
        sizes!(self, theme, errors, "contrast.": button_border, focus_width);
        apply_roles(self.roles.as_ref(), &mut theme.roles, errors, "contrast.");
    }
}

impl ThemeFile {
    /// Reads a theme file's text.
    pub fn parse(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(src)
    }

    /// Writes what the file says over `theme`; a value that does not hold is left out and told.
    pub fn apply(&self, theme: &mut UiTheme) -> Vec<String> {
        let mut errors = Vec::new();
        colours!(self, theme, errors, "":
            backdrop,
            loading_backdrop,
            text,
            notice_text,
            button,
            button_hovered,
            button_pressed,
            button_disabled,
            button_border_color,
            field,
            faint_text,
            focus,
            console_echo,
            console_error,
            console_mark,
            console_background
        );
        sizes!(self, theme, errors, "":
            title_font_size,
            notice_font_size,
            button_font_size,
            button_width,
            compact_button_width,
            button_height,
            button_border,
            button_radius,
            row_height,
            row_font_size,
            small_font_size,
            row_widget_width,
            slider_thumb_width,
            scrollbar_width,
            gap,
            focus_width,
            wheel_radius,
            display_margin,
            display_gap,
            display_clear,
            button_padding,
            focus_offset,
            list_gap,
            scroll_padding,
            scrollbar_min_thumb,
            slider_mark_width,
            slider_thumb_border,
            slider_thumb_radius,
            tab_gap,
            field_padding_x,
            field_padding_y,
            field_radius
        );
        apply_roles(self.roles.as_ref(), &mut theme.roles, &mut errors, "");
        if let Some(contrast) = &self.contrast {
            // Tried on a theme nobody keeps: what does not hold is told now, and it is applied over what the others say.
            contrast.apply(&mut theme.clone(), &mut errors);
            theme.contrast.push(contrast.clone());
        }
        if let Some(sounds) = &self.sounds {
            sounds.apply(&mut theme.sounds, &mut errors);
        }
        errors
    }
}

/// The theme of the packs of `content_dir`: the engine pack's file first, any other's over it.
/// With it, what was left out.
pub(crate) fn load(content_dir: &Path) -> (UiTheme, Vec<String>) {
    let mut theme = UiTheme::default();
    let mut errors = Vec::new();
    let mut packs = content::pack_folders(content_dir).unwrap_or_else(|error| {
        errors.push(format!("{error:#}"));
        Vec::new()
    });
    packs.sort_by_key(|id| id != game_content::pack::ENGINE_PACK_ID);
    for id in packs {
        let path = content_dir.join(&id).join("assets/ui/theme.ron");
        if !path.is_file() {
            continue;
        }
        // Bounded as a language file is.
        let said = content::read_language_file(&path)
            .and_then(|src| ThemeFile::parse(&src).map_err(anyhow::Error::from));
        match said {
            Ok(said) => errors.extend(
                said.apply(&mut theme)
                    .into_iter()
                    .map(|error| format!("{}: {error}", path.display())),
            ),
            Err(error) => errors.push(format!("{}: {error:#}", path.display())),
        }
    }
    (theme, errors)
}

/// Gives the app the theme of the packs, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    let (theme, errors) = load(content);
    for error in &errors {
        warn!("a theme value is left out: {error}");
    }
    let settings = app.world().get_resource::<InterfaceSettings>();
    let contrast = settings.is_some_and(|settings| settings.contrast);
    app.insert_resource(theme.for_player(contrast));
}

pub fn plugin(app: &mut App) {
    app.init_resource::<UiTheme>();
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let roles = (theme.roles.iter()).map(|(role, colour)| (role.as_str(), *colour));
        let texts = [
            ("text", theme.text),
            ("notice", theme.notice_text),
            ("explanation", theme.faint_text),
        ];
        for (name, colour) in texts.into_iter().chain(roles) {
            let found = contrast(colour, behind.into());
            assert!(found >= 4.5, "{name}: {found:.2} to 1");
        }
    }

    /// The engine pack's file names every field, each at the code's value: a mod author reads
    /// there what can be set. But what contrast is: said there, it would be over what is made of the theme of a pack.
    #[test]
    fn the_shipped_theme_says_every_value_and_changes_none() {
        let path = crate::content::default_content_dir().join("mossholm/assets/ui/theme.ron");
        let file = ThemeFile::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let said = format!("{file:?}");
        let left_out = said.replace("contrast: None", "");
        assert!(!left_out.contains("None"), "a field is left out: {said}");
        let mut theme = UiTheme::default();
        assert_eq!(file.apply(&mut theme), Vec::<String>::new());
        let own = UiTheme::default();
        for (name, found, expected) in [
            ("backdrop", theme.backdrop, own.backdrop),
            ("text", theme.text, own.text),
            ("button", theme.button, own.button),
            ("focus", theme.focus, own.focus),
        ] {
            let (found, expected) = (found.to_srgba(), expected.to_srgba());
            for (found, expected) in [
                (found.red, expected.red),
                (found.green, expected.green),
                (found.blue, expected.blue),
                (found.alpha, expected.alpha),
            ] {
                assert!(
                    (found - expected).abs() < 0.003,
                    "{name}: {found} {expected}"
                );
            }
        }
        assert_eq!(theme.button_width.to_bits(), own.button_width.to_bits());
        assert_eq!(theme.wheel_radius.to_bits(), own.wheel_radius.to_bits());
        assert_eq!(theme.sounds, own.sounds);
        assert!(theme.roles.keys().eq(own.roles.keys()));
        for (role, colour) in &theme.roles {
            let (found, expected) = (colour.to_srgba(), own.roles[role].to_srgba());
            let far = (found.red - expected.red).abs()
                + (found.green - expected.green).abs()
                + (found.blue - expected.blue).abs();
            assert!(far < 0.01, "{role}: {found:?} {expected:?}");
        }
    }

    /// Whatever the theme of the packs is: the words are read on what is behind them, and the edges are seen.
    #[test]
    fn a_player_who_asks_for_contrast_has_it() {
        let shipped = load(&crate::content::default_content_dir());
        assert_eq!(shipped.1, Vec::<String>::new());
        for theme in [UiTheme::default(), shipped.0] {
            let shown = theme.for_player(true);
            assert!(shown.has_contrast() && !theme.has_contrast());
            for behind in [shown.backdrop, shown.field, shown.console_background] {
                assert_eq!(behind.alpha(), 1.0);
                for (words, least) in [
                    (shown.text, 7.0),
                    (shown.faint_text, 7.0),
                    (shown.notice_text, READ),
                    (shown.button_border_color, SEEN),
                    (shown.focus, SEEN),
                ] {
                    let found = contrast(words, behind);
                    assert!(found >= least, "{words:?} on {behind:?}: {found:.2} to 1");
                }
            }
            assert!(shown.focus_width > theme.focus_width);
            // Asked twice, and given up.
            assert_eq!(shown.for_player(true), shown);
            assert_eq!(shown.for_player(false), theme);
        }
    }

    /// What a pack says of contrast is over what is made of the theme, a later pack's over it, and changes nothing for
    /// the others.
    #[test]
    fn a_theme_says_what_contrast_is() {
        let mut theme = UiTheme::default();
        let first =
            r#"(contrast: (focus: "ffff00", focus_width: 8, roles: {"warning": "ff0000"}))"#;
        let second =
            r#"(text: "eeeeee", contrast: (focus: "00ffff", button: "red", button_border: -1))"#;
        let mut errors = Vec::new();
        for text in [first, second] {
            errors.extend(ThemeFile::parse(text).unwrap().apply(&mut theme));
        }
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(
            errors
                .iter()
                .all(|error| error.starts_with("contrast.button"))
        );
        let own = UiTheme::default();
        assert_eq!((theme.focus, &theme.roles), (own.focus, &own.roles));
        let shown = theme.for_player(true);
        assert_eq!(shown.focus, Srgba::hex("00ffff").unwrap().into());
        assert_eq!(shown.focus_width, 8.0);
        assert_eq!(shown.roles["warning"], Srgba::hex("ff0000").unwrap().into());
        assert_eq!(shown.faint_text, Srgba::hex("eeeeee").unwrap().into());
        assert_eq!(shown.button, own.button);
        let nested = ThemeFile::parse("(contrast: (contrast: ()))");
        assert!(nested.is_err(), "no contrast of a contrast");
    }

    /// A pack changes a role and adds its own; the others stay.
    #[test]
    fn a_theme_adds_roles() {
        let text =
            r#"(roles: {"warning": "ff0000", "a_rare": "00ff00", "No": "00ff00", "quiet": "red"})"#;
        let mut theme = UiTheme::default();
        let errors = ThemeFile::parse(text).unwrap().apply(&mut theme);
        assert_eq!(errors.len(), 2, "{errors:?}");
        let own = UiTheme::default().roles;
        assert_eq!(theme.roles.len(), own.len() + 1);
        assert_eq!(theme.roles["warning"], Srgba::hex("ff0000").unwrap().into());
        assert_eq!(theme.roles["quiet"], own["quiet"]);
    }

    #[test]
    fn a_theme_says_its_sounds() {
        let text = r#"(sounds: (press: "a:click", slide: "", open: "no name"))"#;
        let mut theme = UiTheme::default();
        let errors = ThemeFile::parse(text).unwrap().apply(&mut theme);
        assert_eq!(theme.sounds.press.as_deref(), Some("a:click"));
        assert_eq!(theme.sounds.slide, None);
        assert_eq!(theme.sounds.open, UiSounds::default().open);
        assert_eq!(errors.len(), 1, "{errors:?}");
    }

    #[test]
    fn a_theme_file_changes_what_it_says_and_refuses_what_does_not_hold() {
        let file = ThemeFile::parse(r#"(text: "ff0000", gap: 3, button: "red", row_height: -1.0)"#)
            .unwrap();
        let mut theme = UiTheme::default();
        let errors = file.apply(&mut theme);
        assert_eq!(theme.text, Color::from(Srgba::hex("ff0000").unwrap()));
        assert_eq!(theme.gap.to_bits(), 3.0_f32.to_bits());
        assert_eq!(theme.button, UiTheme::default().button);
        assert_eq!(
            theme.row_height.to_bits(),
            UiTheme::default().row_height.to_bits()
        );
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(
            ThemeFile::parse("(colour: \"ff0000\")").is_err(),
            "an unknown field"
        );
    }
}
