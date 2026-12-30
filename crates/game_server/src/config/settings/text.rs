//! The configuration as text: the commented default `server.ron` and the start-up log.

use std::fmt::{self, Display};
use std::path::PathBuf;

use game_content::config::{ConfigErrors, Template};

use super::{
    CONFIG_VERSION, DEFAULT_BIND_ADDR, DEFAULT_MAX_PLAYERS, DEFAULT_SEED, MAX_PLAYERS, ServerConfig,
};
use crate::world::{
    DEFAULT_SPAWN_PREGEN_RADIUS, DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR, MAX_SPAWN_PREGEN_RADIUS,
    MAX_WORLD_NAME_LEN,
};

impl ServerConfig {
    /// The commented default `server.ron`, which parses back to the defaults.
    /// `seed`, `allow_cheats`, `on_death` and `mode` are described in the header but not written: a written one is
    /// a request every existing world must match, so a world created with `VOXEL_SEED` would no longer open
    /// once the variable is gone.
    pub fn template() -> Result<String, ConfigErrors> {
        let template = Template::new(&format!(
            "Server configuration (ADR 0020). Every value below is the code default.\n\
             Precedence: code default < this file < environment variable. Restart to apply.\n\
             Overrides: VOXEL_BIND_ADDR, VOXEL_ALLOW_LAN (1 or 0), VOXEL_WORLD, VOXEL_WORLDS_DIR,\n\
             VOXEL_SEED, VOXEL_SPAWN_PREGEN_RADIUS, VOXEL_CONTENT_DIR; this file's path:\n\
             VOXEL_SERVER_CONFIG.\n\
             Optional: content_dir: \"path/to/content\" (default: the content/ folder beside the\n\
             executable, else the one of the folder the server is started from; a development\n\
             build: of the repository it was built from).\n\
             Optional: seed: 123 (default: {DEFAULT_SEED}), the seed of a NEW world only,\n\
             used when world_name does not exist yet. An existing world keeps its own: a seed\n\
             set here or by VOXEL_SEED that differs refuses the start (never a silent new\n\
             world); the default never does. Choose a new world_name to use another seed.\n\
             Optional: allow_cheats: true (default: false), whether a NEW world allows cheats\n\
             (flying, teleporting, noclip...) for everyone; chosen once, like the seed, and\n\
             a value set here that differs from an existing world's refuses the start.\n\
             Optional: on_death: Drop or Keep (default: what the game pack proposes), whether\n\
             who dies in a NEW world leaves what they held on the ground; chosen once, as above.\n\
             Optional: mode: \"name\" (default: the one the game pack proposes), the mode the players\n\
             of a NEW world start in, a file of a pack's rules/modes/; chosen once, as above (a player's\n\
             own changes with /mode).\n\
             Optional: game_pack: \"id\" (default: the only game pack of content_dir), the\n\
             game a NEW world is made with; an existing world keeps its own, and a value set\n\
             here that differs from it refuses the start.\n\
             Optional: packs: [\"id\", \"id\"] (default: none), the packs of content_dir added to\n\
             the game in a NEW world, with all they depend on; an existing world keeps its\n\
             own (the packs line of its world.ron, which may be edited while it is closed),\n\
             and a list set here that differs from it refuses the start.\n\
             The netcode key is never written here: VOXEL_NETCODE_KEY (64 hex digits) or\n\
             VOXEL_NETCODE_KEY_FILE (a file holding them).",
        ))
        .field("version", "Format version of this file.", &CONFIG_VERSION)
        .field(
            "bind_addr",
            "UDP address to listen on. Loopback, or a private LAN address with allow_lan.\n\
             0.0.0.0, :: and public addresses are always refused before the X1 gate (INV-20).",
            &DEFAULT_BIND_ADDR,
        )
        .field(
            "allow_lan",
            "Allow a private LAN bind address (development only: lightyear 0.31.0 lets a\n\
             connected client exhaust memory, never forward the port).",
            &false,
        )
        .field(
            "max_players",
            &format!("Simultaneous connections. Range: 1 to {MAX_PLAYERS} (code ceiling)."),
            &DEFAULT_MAX_PLAYERS,
        )
        .field(
            "world_name",
            &format!(
                "The world to open, created on first start: the folder worlds_dir/world_name/\n\
                 (its world.ron, written once, holds the seed and the world generator settings\n\
                 it was created with). 1 to {MAX_WORLD_NAME_LEN} of a-z, 0-9, _ and -, starting with a\n\
                 letter or a digit, not a Windows device name (con, nul, com1...)."
            ),
            &DEFAULT_WORLD_NAME,
        )
        .field(
            "worlds_dir",
            "Folder holding the worlds, relative to the working directory unless absolute.",
            &PathBuf::from(DEFAULT_WORLDS_DIR),
        )
        .field(
            "spawn_pregen_radius",
            &format!(
                "Radius, in chunks, of the area around the spawn generated at startup and\n\
                 kept loaded (the rest of the world is generated on demand around the players).\n\
                 Range: 0 to {MAX_SPAWN_PREGEN_RADIUS} (code ceiling)."
            ),
            &DEFAULT_SPAWN_PREGEN_RADIUS,
        );
        Self::file_settings_template(template).finish()
    }
}

/// The start-up log: one `name = value (origin)` line per setting. The seed is left out (it
/// reveals the whole world: `debug` level only) and the key shows only its origin.
impl Display for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        let mut line = |name: &str, value: &dyn Display| -> fmt::Result {
            if !first {
                f.write_str("\n")?;
            }
            first = false;
            write!(f, "  {name} = {value}")
        };
        line("bind_addr", &self.bind_addr)?;
        line("allow_lan", &self.allow_lan)?;
        line("max_players", &self.max_players)?;
        line("world_name", &self.world_name)?;
        line("allow_cheats", &self.allow_cheats)?;
        match self.on_death.value {
            Some(on_death) => line(
                "on_death",
                &format_args!("{on_death:?} ({})", self.on_death.origin),
            )?,
            None => line("on_death", &"the game pack's")?,
        }
        match &self.mode.value {
            Some(mode) => line("mode", &format_args!("{mode} ({})", self.mode.origin))?,
            None => line("mode", &"the packs' first")?,
        }
        line("game_pack", &self.game_pack)?;
        let packs: Vec<&str> = self.packs.value.iter().map(String::as_str).collect();
        line(
            "packs",
            &format_args!("[{}] ({})", packs.join(", "), self.packs.origin),
        )?;
        line(
            "worlds_dir",
            &format_args!(
                "{} ({})",
                self.worlds_dir.value.display(),
                self.worlds_dir.origin
            ),
        )?;
        line("spawn_pregen_radius", &self.spawn_pregen_radius)?;
        self.file_setting_lines(&mut line)?;
        line(
            "content_dir",
            &format_args!(
                "{} ({})",
                self.content_dir.value.display(),
                self.content_dir.origin
            ),
        )?;
        line(
            "netcode_key",
            &format_args!("[REDACTED] ({})", self.netcode_key.origin),
        )
    }
}
