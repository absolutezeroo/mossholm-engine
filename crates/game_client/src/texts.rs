//! The words the player reads (ADR 0073): every text of the game is a key, found in the language
//! files of the packs ([`Texts`]) in the language the player chose ([`InterfaceSettings`]).
//!
//! What is said before it can be worded (a reason carried to the title) is a [`Said`]. The logs,
//! the F3 tools and the comments of `client.ron` stay in English, written where they are used.
//!
//! The files are read once, when the app is built, and again on F3+L
//! ([`DebugAction::Languages`]), on a task: a file that no longer holds keeps every word as it
//! was. Whoever draws texts that stay on the screen follows a change of [`Texts`].

use std::fmt::Display;
use std::sync::{Arc, LazyLock};

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::lang::{FALLBACK_LANGUAGE, Languages, Span, is_language_code};
use serde::{Deserialize, Serialize};

use crate::content;
use crate::content::ContentDir;
use crate::debug_options::DebugAction;
use crate::fields::{FieldKind, FieldType, FieldValue, choices};
use crate::schedule::ClientSet;

/// The engine's own English, for an app that read no file (the tests').
static BUILT_IN: LazyLock<Arc<Languages>> =
    LazyLock::new(|| Arc::new(game_content::lang::built_in().clone()));

/// The texts of every pack, in the language chosen. Its default is the engine's English.
#[derive(Resource, Clone, Debug)]
pub struct Texts {
    languages: Arc<Languages>,
    language: LanguageCode,
}

impl Default for Texts {
    fn default() -> Self {
        Self {
            languages: BUILT_IN.clone(),
            language: LanguageCode::default(),
        }
    }
}

impl Texts {
    /// The app's, or the engine's English where nothing inserted them.
    pub(crate) fn of(world: &World) -> Self {
        world.get_resource::<Self>().cloned().unwrap_or_default()
    }

    /// The text `key`; without one, the key.
    pub fn get(&self, key: &str) -> String {
        self.say(key, &[])
    }

    /// The text `key` with its arguments; without one, the key and the arguments.
    pub fn say(&self, key: &str, args: &[&dyn Display]) -> String {
        self.languages.say(&self.language.0, key, args)
    }

    /// The text `key`, where it may be left out.
    pub fn find(&self, key: &str) -> Option<String> {
        self.has(key).then(|| self.get(key))
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.languages.has(&self.language.0, key)
    }

    /// What the player reads of the `kind` of thing whose id is `id` (`pack:path`): the text `pack.kind.path`, else
    /// the words of its path.
    pub(crate) fn name(&self, kind: &str, id: &str) -> String {
        self.languages.name(&self.language.0, kind, id)
    }

    /// The text `key` with its arguments, its roles and its pictures (`ui::rich`).
    pub(crate) fn rich(&self, key: &str, args: &[String]) -> Vec<Span> {
        self.languages.rich(&self.language.0, key, args)
    }

    /// The state of a switch.
    pub(crate) fn on_or_off(&self, on: bool) -> String {
        self.get(if on {
            "mossholm.options.on"
        } else {
            "mossholm.options.off"
        })
    }

    /// The languages to choose from, by code, each with its own name.
    pub(crate) fn languages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.languages.names()
    }
}

pub(crate) use game_content::lang::in_words;

/// Something to tell the player: a text and its arguments, or words that have no key (what the
/// system or a server said).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Said {
    Text {
        key: &'static str,
        args: Vec<String>,
    },
    Plain(String),
}

impl Said {
    pub fn text(key: &'static str) -> Self {
        Self::Text {
            key,
            args: Vec::new(),
        }
    }

    /// The text `key` with its arguments.
    pub fn with(key: &'static str, args: &[&dyn Display]) -> Self {
        Self::Text {
            key,
            args: args.iter().map(ToString::to_string).collect(),
        }
    }

    pub fn word(&self, texts: &Texts) -> String {
        match self {
            Self::Text { key, args } => {
                let args: Vec<&dyn Display> = args.iter().map(|arg| arg as &dyn Display).collect();
                texts.say(key, &args)
            }
            Self::Plain(words) => words.clone(),
        }
    }
}

impl From<String> for Said {
    fn from(words: String) -> Self {
        Self::Plain(words)
    }
}

/// The code of a language (`en`, `pt_br`), installed or not: its files may come back.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LanguageCode(String);

impl Default for LanguageCode {
    fn default() -> Self {
        Self(FALLBACK_LANGUAGE.to_owned())
    }
}

impl From<LanguageCode> for String {
    fn from(code: LanguageCode) -> Self {
        code.0
    }
}

impl TryFrom<String> for LanguageCode {
    type Error = String;

    fn try_from(code: String) -> Result<Self, String> {
        if is_language_code(&code) {
            Ok(Self(code))
        } else {
            Err(format!(
                "`{code}` is not a language: expected 2 to 16 of `[a-z0-9_]` (\"en\", \"pt_br\")"
            ))
        }
    }
}

impl FieldType for LanguageCode {
    fn to_value(&self) -> FieldValue {
        FieldValue::Text(self.0.clone())
    }

    fn from_value(value: FieldValue) -> Result<Self, String> {
        match value {
            FieldValue::Text(code) => code.try_into(),
            _ => Err("expected a text".to_owned()),
        }
    }

    fn kind(_: Option<(Self, Self)>) -> FieldKind {
        FieldKind::Language
    }
}

choices! {
    /// What the world list is ordered by.
    pub enum WorldOrder {
        /// The one played last first.
        #[default]
        Played = "played";
        Name = "name";
        /// Those that cannot be played, then those that ask something, then the others.
        Trouble = "trouble";
    }
}

impl WorldOrder {
    /// As they are offered.
    pub(crate) const ALL: [Self; 3] = [Self::Played, Self::Name, Self::Trouble];
}

/// The `interface` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct InterfaceSettings {
    pub language: LanguageCode,
    /// How large the menus, the texts and what is over the game are, 1 as they were made
    /// (`ui::scale`).
    pub scale: f32,
    /// How much larger the words are than the rest, 1 as they were made (`ui::scale`).
    pub text_scale: f32,
    /// Opaque behind words, brighter and wider at the edges (`ui::theme`).
    pub contrast: bool,
    /// How much of what is over the game is left, 1 all of it (`ui::fade`).
    pub hud_opacity: f32,
    /// Nothing moves nor fades in the menus: everything is at once as it ends (`ui::appear`, `ui::button`).
    pub less_motion: bool,
    /// Chosen in the world list itself.
    pub world_order: WorldOrder,
    pub world_order_reversed: bool,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            language: LanguageCode::default(),
            scale: 1.0,
            text_scale: 1.0,
            contrast: false,
            hud_opacity: 1.0,
            less_motion: false,
            world_order: WorldOrder::default(),
            world_order_reversed: false,
        }
    }
}

/// The language files being read again.
#[derive(Resource, Default)]
struct Reading(Option<Task<(Languages, Vec<String>)>>);

/// Added once the settings are inserted: the first screen is worded in the player's language.
pub(crate) fn plugin(app: &mut App) {
    let language = app
        .init_resource::<InterfaceSettings>()
        .world()
        .resource::<InterfaceSettings>()
        .language
        .clone();
    app.init_resource::<Texts>()
        .init_resource::<Reading>()
        .add_systems(
            Update,
            (follow_language, ask_again, take_again)
                .chain()
                .in_set(ClientSet::Controls),
        );
    app.world_mut().resource_mut::<Texts>().language = language;
}

/// Gives the app the texts of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &std::path::Path) {
    read(app.world_mut(), content);
}

/// Takes the texts of the packs of `content` now.
pub(crate) fn read(world: &mut World, content: &std::path::Path) {
    let (languages, errors) = content::load_languages(content);
    for error in &errors {
        warn!("a language file is left out: {error}");
    }
    world.get_resource_or_init::<Texts>().languages = Arc::new(languages);
}

fn follow_language(settings: Res<'_, InterfaceSettings>, mut texts: ResMut<'_, Texts>) {
    if settings.is_changed() && texts.language != settings.language {
        texts.language = settings.language.clone();
    }
}

fn ask_again(
    mut actions: MessageReader<'_, '_, DebugAction>,
    content: Option<Res<'_, ContentDir>>,
    mut reading: ResMut<'_, Reading>,
) {
    let asked = actions
        .read()
        .filter(|&&action| action == DebugAction::Languages)
        .count()
        > 0;
    let Some(content) = content.filter(|_| asked && reading.0.is_none()) else {
        return;
    };
    let folder = content.0.clone();
    let read = IoTaskPool::get().spawn(async move { content::load_languages(&folder) });
    reading.0 = Some(read);
}

fn take_again(mut reading: ResMut<'_, Reading>, mut texts: ResMut<'_, Texts>) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    keep(&mut texts, read);
}

/// Takes what a read gave, or keeps every word when a file does not hold.
fn keep(texts: &mut Texts, (languages, errors): (Languages, Vec<String>)) {
    if errors.is_empty() {
        info!("the language files are read again");
        texts.languages = Arc::new(languages);
        return;
    }
    for error in &errors {
        error!("the language files are not read again, their last words stay: {error}");
    }
}

/// The texts of `files` (pack, file name, contents) in the language `code`.
#[cfg(test)]
pub(crate) fn texts_of(code: &str, files: &[(&str, &str, &str)]) -> Texts {
    let files: Vec<_> = files
        .iter()
        .map(|&(pack, name, src)| (pack, [(name, src)]))
        .collect();
    let sources: Vec<_> = files
        .iter()
        .map(|(pack, files)| game_content::lang::LanguageSource {
            dir: pack,
            pack,
            files,
        })
        .collect();
    let (languages, errors) = game_content::lang::parse_languages(&sources);
    assert!(errors.is_empty(), "{errors:?}");
    Texts {
        languages: Arc::new(Languages::merge(&languages)),
        language: LanguageCode(code.to_owned()),
    }
}

#[cfg(test)]
mod tests;
