//! The settings and actions the packs of the content folder add to the options (stage O-13 of
//! `docs/specs/options-menu.md`): declared in each pack's `client_settings.ron` and
//! `client_actions.ron` (`game_content`), shown by the same rows as the game's own, and their
//! values kept in the `mods` map of `client.ron`.
//!
//! A value is checked when its pack is known; the others are kept as they are, so removing a
//! pack, or joining without it, loses nothing. The declarations are read once, before the app
//! is built, and live as long as the game: their names are leaked into the `&'static str` the
//! game's own metadata holds, so there is one kind of metadata and one code path. Their words are
//! in the pack's language files, like the game's (ADR 0073).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context as _;
use game_content::{
    ContentError,
    client_options::{ClientAction, ClientSetting, OptionLevel, OptionPage, SettingKind},
    pack::PackManifest,
};
use ron::Value;

use crate::content::{pack_folders, read_file};
use crate::fields::read::{Any, Reader, unwrap_option};
use crate::fields::{FieldKind, FieldMeta, FieldValue, Level, MODS, Page, Scale, SettingKey};
use crate::input::action::{ACTIONS, ActionMeta};
use crate::input::trigger::{PAUSES, RESERVED, Trigger};

/// The `mods` map: pack id, setting name, value.
pub(crate) type ModValues = BTreeMap<String, BTreeMap<String, FieldValue>>;

/// What every pack adds, in the packs' order.
#[derive(Clone, Debug, Default)]
pub struct PackOptions {
    pub(crate) settings: Vec<PackSetting>,
    pub(crate) actions: Vec<ActionMeta>,
}

/// The settings and actions the packs of `content_dir` add to the options (stage O-13):
/// `<pack>/client_settings.ron` and `<pack>/client_actions.ron`, both optional.
pub fn load_pack_options(content_dir: &Path) -> anyhow::Result<PackOptions> {
    let mut options = PackOptions::default();
    for id in pack_folders(content_dir)? {
        let dir = content_dir.join(&id);
        let settings = dir.join("client_settings.ron");
        let actions = dir.join("client_actions.ron");
        let settings = if settings.is_file() {
            game_content::client_options::load_client_settings(
                &settings.display().to_string(),
                &read_file(&settings)?,
            )?
        } else {
            Vec::new()
        };
        let actions = if actions.is_file() {
            game_content::client_options::load_client_actions(
                &actions.display().to_string(),
                &read_file(&actions)?,
            )?
        } else {
            Vec::new()
        };
        let path = dir.join("pack.ron");
        let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
            .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
        let mut errors = Vec::new();
        manifest.check(&mut errors);
        // Folder names are unique, so no pack can take another's settings and actions.
        if manifest.id != id {
            errors.push(game_content::ContentError::PackFolder {
                dir: dir.display().to_string(),
                id: manifest.id.clone(),
            });
        }
        if errors.is_empty() {
            errors = options
                .add(&manifest, settings, actions)
                .err()
                .unwrap_or_default();
        }
        if !errors.is_empty() {
            return Err(game_content::LoadError::Invalid(errors))
                .with_context(|| format!("loading the options of {}", dir.display()));
        }
    }
    Ok(options)
}

/// A pack's setting: what the menu shows, and the rule its values follow.
#[derive(Clone, Debug)]
pub(crate) struct PackSetting {
    pub meta: FieldMeta,
    pub kind: SettingKind,
}

fn leaked(text: String) -> &'static str {
    text.leak()
}

impl PackOptions {
    /// Adds what the pack `manifest` declares. An error names the action it is about: a key
    /// that is none or is the debug tools', a name the game already uses.
    pub(crate) fn add(
        &mut self,
        manifest: &PackManifest,
        settings: Vec<ClientSetting>,
        actions: Vec<ClientAction>,
    ) -> Result<(), Vec<ContentError>> {
        if settings.is_empty() && actions.is_empty() {
            return Ok(());
        }
        let pack = leaked(manifest.display_name());
        let section = leaked(format!("{MODS}.{}", manifest.id));
        self.settings.extend(
            settings
                .into_iter()
                .map(|setting| PackSetting::new(setting, section, pack)),
        );
        let mut errors = Vec::new();
        for action in actions {
            let name = leaked(format!("{}.{}", manifest.id, action.name));
            let mut refuse = |message: String| {
                errors.push(ContentError::ClientOption {
                    at: format!("action `{name}`"),
                    message,
                });
            };
            if ACTIONS.iter().any(|own| own.name == name) {
                refuse("is already used by the game".to_owned());
            }
            let (mut defaults, mut pads) = (Vec::new(), Vec::new());
            for key in &action.keys {
                match Trigger::named(key) {
                    None => refuse(format!("`{key}` is not a key")),
                    Some(Trigger::Key(reserved)) if RESERVED.contains(&reserved) => {
                        refuse(format!("`{key}` is a key of the game that cannot change"));
                    }
                    Some(trigger) if trigger.is_of_pad() => {
                        refuse(format!("`{key}` is a controller's: it goes in `pads`"));
                    }
                    Some(trigger) => defaults.push(trigger),
                }
            }
            for button in &action.pads {
                match Trigger::named(button) {
                    Some(Trigger::Pad(PAUSES)) => {
                        refuse(format!("`{button}` pauses the game: it cannot change"));
                    }
                    Some(trigger) if trigger.is_of_pad() => pads.push(trigger),
                    _ => refuse(format!("`{button}` is not a button of a controller")),
                }
            }
            self.actions.push(ActionMeta {
                name,
                defaults: defaults.leak(),
                pads: pads.leak(),
                pack,
            });
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

impl PackSetting {
    fn new(setting: ClientSetting, section: &'static str, pack: &'static str) -> Self {
        let key = SettingKey::new(section, leaked(setting.name));
        let mut step = 0.0;
        let mut percent = false;
        let mut scale = Scale::Linear;
        let kind = match &setting.kind {
            SettingKind::Switch { .. } => FieldKind::Switch,
            SettingKind::Integer {
                min, max, step: by, ..
            } => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a step of the slider, far below the range's own 1e9"
                )]
                {
                    step = *by as f32;
                }
                FieldKind::Integer {
                    min: *min,
                    max: *max,
                }
            }
            SettingKind::Decimal {
                min,
                max,
                step: by,
                percent: as_percent,
                exponential,
                ..
            } => {
                step = *by;
                percent = *as_percent;
                if *exponential {
                    scale = Scale::Exponential;
                }
                FieldKind::Decimal {
                    min: *min,
                    max: *max,
                }
            }
            SettingKind::Text { .. } => FieldKind::Text,
            SettingKind::Choice { options, .. } => FieldKind::Choice {
                options: options
                    .iter()
                    .map(|name| leaked(name.clone()))
                    .collect::<Vec<_>>()
                    .leak(),
            },
        };
        Self {
            meta: FieldMeta {
                step,
                scale,
                percent,
                page: match setting.page {
                    OptionPage::Pack => Page::Pack,
                    OptionPage::Video => Page::Video,
                    OptionPage::Controls => Page::Controls,
                },
                level: match setting.level {
                    OptionLevel::Player => Level::Player,
                    OptionLevel::Advanced => Level::Advanced,
                    OptionLevel::Developer => Level::Developer,
                },
                pack,
                ..FieldMeta::new(key, &[], kind)
            },
            kind: setting.kind,
        }
    }

    /// The value the file gives it.
    pub(super) fn own_value<'a>(&self, mods: &'a ModValues) -> Option<&'a FieldValue> {
        mods.get(self.pack_id())?.get(self.meta.key.field)
    }

    /// Writes `value`, or takes its place away. The map holds no pack without a value.
    pub(super) fn put(&self, mods: &mut ModValues, value: Option<FieldValue>) {
        let pack = self.pack_id();
        match value {
            Some(value) => {
                mods.entry(pack.to_owned())
                    .or_default()
                    .insert(self.meta.key.field.to_owned(), value);
            }
            None => {
                if let Some(values) = mods.get_mut(pack) {
                    values.remove(self.meta.key.field);
                    if values.is_empty() {
                        mods.remove(pack);
                    }
                }
            }
        }
    }

    fn pack_id(&self) -> &'static str {
        let section = self.meta.key.section;
        section.split_once('.').map_or(section, |(_, pack)| pack)
    }
}

/// Reads the `mods` map: each value on its own, whatever its pack; only what no setting could
/// hold (a list, a map) is dropped, with a warning.
pub(super) fn read_mods(value: Value, reader: &mut Reader<'_>) -> ModValues {
    let mut mods = ModValues::new();
    let Some(packs) = entries(value, &[MODS], reader) else {
        return mods;
    };
    for (pack, values) in packs {
        let Some(values) = entries(values, &[MODS, &pack], reader) else {
            continue;
        };
        let values: BTreeMap<String, FieldValue> = values
            .into_iter()
            .filter_map(|(name, value)| {
                let value = reader.value(&[MODS, &pack, &name], value, &Any)?;
                Some((name, value))
            })
            .collect();
        if !values.is_empty() {
            mods.insert(pack, values);
        }
    }
    mods
}

/// The named entries of a map; `None` for none, or for what is no map (a warning).
fn entries(value: Value, at: &[&str], reader: &mut Reader<'_>) -> Option<Vec<(String, Value)>> {
    let map = match unwrap_option(value)? {
        Value::Map(map) => map,
        Value::Unit => return None,
        Value::Seq(items) if items.is_empty() => return None,
        _ => {
            reader.reset(at, "expected a map: {\"name\": value, ...}");
            return None;
        }
    };
    let mut named = Vec::new();
    for (key, value) in map {
        match key {
            Value::String(name) => named.push((name, value)),
            _ => reader.reset(at, "a name must be a text"),
        }
    }
    Some(named)
}

#[cfg(test)]
pub(crate) mod tests;
