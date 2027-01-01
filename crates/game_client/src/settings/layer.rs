//! [`ClientSettingsLayer`]: what one `client.ron` sets, read leniently ([`read_file`]) and
//! written back ([`write_file`]) with only the values set.

use std::net::SocketAddr;
use std::path::PathBuf;

use bevy::prelude::{App, World};
use game_content::config::{ConfigErrors, ConfigOrigin, Template, parse_layer};
use ron::Value;
use serde::Deserialize;

use super::DEFAULT_CONNECT_ADDR;
use super::packs::{ModValues, read_mods};
use super::sections::{
    AnimationLayer, AppearanceLayer, ConnectionLayer, CreaturesLayer, DebugLayer, DebugScreenLayer,
    DisplaysLayer, FallLayer, FarViewLayer, FlyLayer, FogLayer, FreeCameraLayer, InterfaceLayer,
    KeysLayer, LyingLayer, MeshingLayer, OrbitCameraLayer, OtherPlayersLayer, PadLayer,
    ParticlesLayer, RemoteLayer, SkyLayer, SoundsLayer, StatusesLayer, SubtitlesLayer, VideoLayer,
    WindowLayer,
};
use super::top_level;
use crate::character::AnimationSettings;
use crate::character::looks::AppearanceSettings;
use crate::creatures::CreatureSettings;
use crate::debug_options::DebugSettings;
use crate::debug_options::free_camera::FreeCameraSettings;
use crate::debug_options::remote_settings::RemoteSettings;
use crate::debug_options::shown::Shown;
use crate::fields::read::{Any, Reader, Section, doc, read_section, unwrap_option, write_section};
use crate::fields::{FieldMeta, FieldValue, MODS, SettingKey};
use crate::input::KeyBindings;
use crate::input::pad::PadSettings;
use crate::lying::LyingSettings;
use crate::net::connection::ConnectionSettings;
use crate::net::players::smoothing::OtherPlayersSettings;
use crate::particle_options::ParticleSettings;
use crate::player::camera::OrbitCameraSettings;
use crate::player::control::FlyControls;
use crate::shading::fog::FogSettings;
use crate::shading::sky::options::SkySettings;
use crate::sounds::options::SoundSettings;
use crate::sounds::subtitles::SubtitleSettings;
use crate::statuses::StatusSettings;
use crate::terrain::fall::FallSettings;
use crate::terrain::far::FarViewSettings;
use crate::terrain::meshing::MeshingSettings;
use crate::texts::InterfaceSettings;
use crate::ui::places::own::Arrangement;
use crate::video_options::view_distance::ViewDistance;
use crate::video_options::{VideoSettings, WindowSettings};

/// Version of the `client.ron` format. An older one would be migrated by an infallible
/// function per version, then the file rewritten (ADR 0020); none exists yet. A newer one
/// (written by a newer game) is read for the settings this version knows and left unchanged.
pub const SETTINGS_VERSION: u32 = 1;

/// Declares, from one list of sections, everything that names each of them: the section
/// fields of [`ClientSettingsLayer`], the resources of [`Sections`], and the reading, writing,
/// applying, logging and inserting of every section, in the list's order (the order of the
/// file). Each line is `field: Layer => Resource`, the layer declared in `sections.rs`
/// (`section!`), with `, inserted if <cfg>` when the resource is inserted only in some
/// builds.
macro_rules! sections {
    ($( $field:ident: $layer:ident => $resource:ty $(, inserted if $cfg:meta)?; )*) => {
        /// One `client.ron`: every value optional (unset = code default), every section a
        /// struct of optional values. The strict form (`deny_unknown_fields`, as
        /// [`parse_layer`] reads it) describes the format; the game reads the file leniently
        /// with [`read_file`], so a faulty value only resets itself.
        #[derive(Clone, Debug, Default, PartialEq, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct ClientSettingsLayer {
            pub version: Option<u32>,
            pub connect_addr: Option<SocketAddr>,
            pub view_distance: Option<u32>,
            pub content_dir: Option<PathBuf>,
            $(
                #[serde(default)]
                pub $field: $layer,
            )*
            /// The values of the packs' settings, their pack known or not.
            #[serde(default)]
            pub(crate) mods: ModValues,
        }

        /// The settings resource of every section: its code default with the file's values
        /// applied ([`ClientSettingsLayer::sections`]).
        #[derive(Clone, Debug, Default)]
        pub struct Sections {
            $(pub(crate) $field: $resource,)*
        }

        impl ClientSettingsLayer {
            /// Reads the section `name`; `false` if no section has that name.
            fn read_section_named(
                &mut self,
                name: &str,
                value: Value,
                reader: &mut Reader<'_>,
            ) -> bool {
                $(
                    if name == $layer::NAME {
                        self.$field = read_section(value, reader);
                        return true;
                    }
                )*
                false
            }

            /// Every section in the template, in order.
            fn write_sections(&self, template: Template) -> Template {
                $(
                    let template = write_section(&self.$field, &<$resource>::default(), template);
                )*
                template
            }

            /// `section.field = value` for each section value this layer sets (the start-up
            /// log).
            pub(crate) fn section_values(&self) -> Vec<String> {
                let mut values = [$(self.$field.set_values()),*].concat();
                for (pack, own) in &self.mods {
                    let named = own.iter().map(|(name, value)| {
                        format!("{MODS}.{pack}.{name} = {value:?}")
                    });
                    values.extend(named);
                }
                values
            }

            /// The resources, each its code default overridden by this layer's section.
            pub(crate) fn sections(&self) -> Sections {
                let mut sections = Sections::default();
                $(self.$field.clone().apply(&mut sections.$field);)*
                sections
            }

            /// Every setting of the file, in file order.
            pub(crate) fn fields() -> Vec<FieldMeta> {
                let mut fields = top_level::fields();
                $(fields.extend(<$layer>::fields());)*
                fields
            }

            /// The value of `key`: this layer's, else the code default; `None` if there is no
            /// such setting.
            pub(crate) fn value_of(&self, key: SettingKey) -> Option<FieldValue> {
                $(
                    if key.section == <$layer>::NAME {
                        let mut resource = <$resource>::default();
                        self.$field.clone().apply(&mut resource);
                        return <$layer>::value_of(&resource, key.field);
                    }
                )*
                key.section
                    .is_empty()
                    .then(|| top_level::value_of(self, key.field))
                    .flatten()
            }

            /// Sets `key` (`None`: back to the default) under the rule the file is read with;
            /// `None` if there is no such setting. A refused value changes nothing.
            pub(crate) fn set_field(
                &mut self,
                key: SettingKey,
                value: Option<FieldValue>,
            ) -> Option<Result<(), String>> {
                $(
                    if key.section == <$layer>::NAME {
                        return self.$field.set_field(key.field, value);
                    }
                )*
                if key.section.is_empty() {
                    top_level::set_field(self, key.field, value)
                } else {
                    None
                }
            }

            /// Gives the running resource of `key` this layer's value (or the default). The
            /// resource is written, so marked changed, only when the value differs; one this
            /// build does not insert is skipped.
            pub(crate) fn apply_field(&self, key: SettingKey, world: &mut World) {
                $(
                    if key.section == <$layer>::NAME {
                        let mut wanted = <$resource>::default();
                        self.$field.clone().apply(&mut wanted);
                        if let Some(mut running) = world.get_resource_mut::<$resource>()
                            && <$layer>::value_of(&running, key.field)
                                != <$layer>::value_of(&wanted, key.field)
                        {
                            <$layer>::copy_field(&wanted, &mut running, key.field);
                        }
                        return;
                    }
                )*
                if key.section.is_empty() {
                    top_level::apply_field(self, key.field, world);
                }
            }
        }

        impl Sections {
            /// Inserts every resource into `app` (some only in the builds that read them).
            pub(crate) fn insert_into(self, app: &mut App) {
                $(
                    $(#[cfg($cfg)])?
                    app.insert_resource(self.$field);
                )*
            }
        }
    };
}

// The sections of `client.ron`, in file order. A new section is one line here, plus its
// `section!` in `sections.rs`.
sections! {
    debug: DebugLayer => DebugSettings;
    debug_screen: DebugScreenLayer => Shown;
    free_camera: FreeCameraLayer => FreeCameraSettings;
    meshing: MeshingLayer => MeshingSettings;
    fly: FlyLayer => FlyControls;
    orbit_camera: OrbitCameraLayer => OrbitCameraSettings;
    other_players: OtherPlayersLayer => OtherPlayersSettings;
    animation: AnimationLayer => AnimationSettings;
    appearance: AppearanceLayer => AppearanceSettings;
    interface: InterfaceLayer => InterfaceSettings;
    keys: KeysLayer => KeyBindings;
    pad: PadLayer => PadSettings;
    video: VideoLayer => VideoSettings;
    window: WindowLayer => WindowSettings;
    fog: FogLayer => FogSettings;
    sky: SkyLayer => SkySettings;
    particles: ParticlesLayer => ParticleSettings;
    lying: LyingLayer => LyingSettings;
    creatures: CreaturesLayer => CreatureSettings;
    statuses: StatusesLayer => StatusSettings;
    displays: DisplaysLayer => Arrangement;
    sounds: SoundsLayer => SoundSettings;
    subtitles: SubtitlesLayer => SubtitleSettings;
    far_view: FarViewLayer => FarViewSettings;
    fall: FallLayer => FallSettings;
    connection: ConnectionLayer => ConnectionSettings;
    // Read by `debug_remote` builds only; kept in every build so the file's section is.
    remote: RemoteLayer => RemoteSettings, inserted if feature = "debug_remote";
}

/// What the mistakes of a `client.ron` cost the player, for the title's notice. A setting this
/// version does not know costs nothing: an update may have removed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Reset {
    #[default]
    Nothing,
    /// These settings are back to their default.
    Values(Vec<String>),
    /// The file cannot be read at all, and why: every setting is.
    Everything(String),
}

/// A `client.ron` read leniently.
#[derive(Debug)]
pub struct ReadFile {
    /// The valid values (a faulty one is unset: its default).
    pub layer: ClientSettingsLayer,
    pub reset: Reset,
    /// One line per value reset or removed, with its position, and the notes.
    pub warnings: Vec<String>,
    /// Whether the file must be rewritten: something was reset or removed, or the version
    /// is missing. Never for a file of a newer version.
    pub rewrite: bool,
    /// The file was written by a newer game: never written by this one.
    pub newer: bool,
}

/// Reads `text` (the contents of the file `path`): a syntax error resets every setting (the
/// caller keeps the old file); otherwise each faulty value is reset on its own.
pub fn read_file(text: &str, path: &str) -> ReadFile {
    // A Windows editor may save with a byte order mark, which `ron` refuses: it must never
    // reset every setting.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = match parse_layer(text, path) {
        Ok(value) => value,
        Err(error) => {
            let why = match &error.origin {
                ConfigOrigin::File {
                    position: Some(at), ..
                } => format!("line {}, column {}: {}", at.line, at.column, error.message),
                _ => error.message.clone(),
            };
            return ReadFile {
                layer: ClientSettingsLayer::default(),
                reset: Reset::Everything(why),
                warnings: vec![format!(
                    "{error}; the file cannot be read: every client setting is reset to its \
                     default"
                )],
                rewrite: true,
                newer: false,
            };
        }
    };
    let mut map = match value {
        Value::Map(map) => map,
        // `()` or `( // comments only )` (an empty tuple to `ron`): nothing set, no version.
        Value::Unit => ron::Map::new(),
        Value::Seq(items) if items.is_empty() => ron::Map::new(),
        _ => {
            return ReadFile {
                layer: ClientSettingsLayer::default(),
                reset: Reset::Everything("it holds no settings".to_owned()),
                warnings: vec![format!(
                    "{path}: expected the settings struct `(version: {SETTINGS_VERSION}, ...)`; \
                     every client setting is reset to its default"
                )],
                rewrite: true,
                newer: false,
            };
        }
    };

    // The version first: it decides whether this game may rewrite the file.
    let mut layer = ClientSettingsLayer::default();
    // `Some(2)` like `2`, `None` as missing.
    let version = map
        .remove(&Value::String("version".to_owned()))
        .and_then(unwrap_option);
    let newer = version
        .clone()
        .and_then(|value| value.into_rust::<u32>().ok())
        .filter(|&version| version > SETTINGS_VERSION);
    let mut reader = Reader::new(text, path, newer.is_none());
    match (version, newer) {
        (_, Some(newer)) => reader.note(format!(
            "{path}: written by a newer game (version {newer}, this one reads version \
             {SETTINGS_VERSION}): only the settings this version knows are used, and the file \
             is left unchanged"
        )),
        (None, None) => reader.restored(&["version"], "missing (read as the current version)"),
        (Some(value), None) => {
            // A future format change migrates here, version by version, before reading.
            layer.version =
                reader.value(&["version"], value, &(SETTINGS_VERSION..=SETTINGS_VERSION));
        }
    }

    for (key, value) in map {
        let Value::String(key) = key else {
            reader.reset(&[], "a setting name must be an identifier");
            continue;
        };
        let name = key.as_str();
        match name {
            "connect_addr" => layer.connect_addr = reader.value(&[name], value, &Any),
            "view_distance" => {
                layer.view_distance = reader.value(&[name], value, &ViewDistance::RANGE);
            }
            "content_dir" => layer.content_dir = reader.value(&[name], value, &Any),
            MODS => layer.mods = read_mods(value, &mut reader),
            _ => {
                if !layer.read_section_named(name, value, &mut reader) {
                    reader.unknown(&[name]);
                }
            }
        }
    }
    let (warnings, repaired, reset) = reader.finish();
    ReadFile {
        layer,
        reset: if reset.is_empty() {
            Reset::Nothing
        } else {
            Reset::Values(reset)
        },
        warnings,
        rewrite: repaired && newer.is_none(),
        newer: newer.is_some(),
    }
}

/// Header of the file; also the doc of the `cargo xtask config-template` example.
const HEADER: &str = "Client settings (ADR 0020), written by the game. Values set are kept; the others are\n\
shown commented with their code default: uncomment a line to change it.\n\
A faulty value is reset to its default, the title says so, and this file is rewritten (your\n\
own kept beside it as client.ron.faulty); comments of your own are not kept.\n\
Precedence: code default < this file < environment variable. Read at start-up.\n\
Overrides: VOXEL_CONNECT_ADDR, VOXEL_VIEW_DISTANCE, VOXEL_CONTENT_DIR, VOXEL_CLIENT_ID;\n\
this file's path: VOXEL_CLIENT_CONFIG (default: client.ron in the user config folder).\n\
Optional: content_dir: \"path/to/content\" (default: the content/ folder beside the executable,\n\
else the one of the folder the client is started from; a development build: of the repository\n\
it was built from; a relative path is from the working directory). Single player (the game\n\
executable) ignores it: it uses the content of its integrated server.\n\
Optional: mods: {\"pack_id\": {\"setting\": value}} (the settings the packs add, written once\n\
one is changed in the options).";

/// The file for `layer`: its set values, the others as commented defaults, so it reads back
/// to `layer` (with the current version).
pub fn write_file(layer: &ClientSettingsLayer) -> Result<String, ConfigErrors> {
    let mut template = Template::new(HEADER)
        .field(
            "version",
            "Format version of this file (written by the game).",
            &SETTINGS_VERSION,
        )
        .optional_field(
            "connect_addr",
            "Server the standalone network client joins (ip:port). Single player ignores it.",
            layer.connect_addr.as_ref(),
            &DEFAULT_CONNECT_ADDR,
        )
        .optional_field(
            "view_distance",
            &doc::<u32, _>(
                &[
                    "How far around the player the world is wanted, in chunks of 32 blocks.",
                    "The server caps it with its own streaming radius.",
                    "A far one fills the graphics card's memory (the video memory limit lowers it).",
                ],
                &ViewDistance::RANGE,
            ),
            layer.view_distance.as_ref(),
            &ViewDistance::DEFAULT.chunks(),
        );
    if let Some(content_dir) = &layer.content_dir {
        template = template.field(
            "content_dir",
            "Folder holding the content packs (relative: from the working directory). Single\n\
             player ignores it (its integrated server's content is used).",
            content_dir,
        );
    }
    template = layer.write_sections(template);
    if !layer.mods.is_empty() {
        template = template.field(
            MODS,
            "The settings the packs add, by pack then by name. Those of a pack that is not\n\
             installed are kept.",
            &layer.mods,
        );
    }
    template.finish()
}
