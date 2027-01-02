//! Capabilities: registered once at start-up, each given a small id (in registration order,
//! like block ids within a run; never stored: storage uses names), checked through a bitset.

use std::collections::BTreeMap;

/// The longest capability name, in bytes.
pub const MAX_CAPABILITY_NAME_LEN: usize = 64;

/// The capability to fly (ADR 0026): a player flies iff its effective
/// capabilities hold it, at its role's fly speed quota (`ResolvedRole::max_fly_speed`). A
/// cheat: held by nobody in a world that forbids cheats.
pub const FLY: &str = "mossholm.fly";

/// Placing and breaking blocks (ADR 0041 checks it on every `Place`, `Break` and `BreakPart`).
pub const BUILD: &str = "mossholm.build";

/// Interacting with blocks, opening a gate (ADR 0041): players and above, never visitors (the
/// owner's choice of 2026-12-20).
pub const INTERACT: &str = "mossholm.interact";

/// The capability to noclip (ADR 0031): `/noclip`, and the simulation honours
/// `MoveInput::NOCLIP` while flying. A cheat; useless without [`FLY`] (noclip only while
/// flying).
pub const NOCLIP: &str = "mossholm.noclip";

/// The capability to pour and remove fluids (ADR 0047): `/pour`, `/drain`. A cheat.
pub const FLUID: &str = "mossholm.fluid";
/// The capability to put items in one's own inventory: `/give`. A cheat.
pub const GIVE: &str = "mossholm.give";
/// The capability to mend the item in one's hand: `/repair`. A cheat.
pub const REPAIR: &str = "mossholm.repair";
/// The capability to put improvements on the item in one's hand, and to take them away: `/improve`. A cheat.
pub const IMPROVE: &str = "mossholm.improve";

/// The capability to take another body (ADR 0055): `/body`. A cheat: a body may jump higher, run
/// faster or reach further.
pub const BODY: &str = "mossholm.body";

/// The capability to change of mode (ADR 0099), and to change that of who ranks below: `/mode`. A cheat: a mode
/// may give any item.
pub const MODE: &str = "mossholm.mode";

/// The capability to set one's own gauges (ADR 0086): `/gauge`. A cheat.
pub const GAUGE: &str = "mossholm.gauge";

/// The capability to set the hour (ADR 0080): `/time`. A cheat.
pub const TIME: &str = "mossholm.time";

/// The capability to choose the weather (ADR 0081): `/weather`. A cheat.
pub const WEATHER: &str = "mossholm.weather";

/// The capability to put creatures in the world (ADR 0096): `/creature`. A cheat.
pub const CREATURE: &str = "mossholm.creature";

/// The capability to have players see particles (ADR 0083): `/particle`. They change nothing: no cheat.
pub const PARTICLES: &str = "mossholm.particles";

/// The capability to have players hear sounds (ADR 0084): `/sound`. As little a cheat.
pub const SOUNDS: &str = "mossholm.sounds";

/// The capability to say whether players may harm one another in the world (ADR 0101): `/pvp`. It gives nobody
/// anything: no cheat.
pub const PVP: &str = "mossholm.pvp";

/// The capability to say how dangerous the world is (ADR 0108): `/danger`. A rule of the world: no cheat.
pub const DANGER: &str = "mossholm.danger";

/// The capability to go to a realm, and to send there who ranks below: `/realm` (ADR 0109). A cheat: one leaves a danger by
/// it, and a pack says how its realms are entered.
pub const REALM: &str = "mossholm.realm";

/// The capability to see which realms are open and why one does not open: `/realms` (ADR 0109). It opens none: no cheat.
pub const REALMS: &str = "mossholm.realms";
/// `/held` of another player: see what waits for them from a realm that ended, and give it.
pub const HELD: &str = "mossholm.held";

/// The capability to load the packs' scripts again and see what they cost: `/scripts`
/// (ADR 0050). What a script does is the server owner's choice: no cheat.
pub const SCRIPTS: &str = "mossholm.scripts";

/// The capability to ask why a block did what it did (`/why`), and what one's own gauges do (`/vitals`). It
/// tells of cells however far, and of gauges kept from their player, but changes nothing: no cheat.
pub const TRACE: &str = "mossholm.trace";

/// A capability's id for this run: an index into [`CapabilitySet`]s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CapabilityId(pub u16);

/// A registered capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityDef {
    /// `namespace.name` (`mossholm.build`).
    pub name: String,
    pub description: String,
    /// The built-in roles that hold it without configuration (lower roles pass it upward
    /// through inheritance: `player` holds what `visitor` does).
    pub default_roles: Vec<String>,
    /// Bypasses survival rules (give, fly, noclip, teleport): counts only in a world that
    /// allows cheats (ADR 0031).
    pub cheat: bool,
}

/// The engine's own capabilities, registered first: (name, description, default role, cheat).
pub const BUILTIN_CAPABILITIES: &[(&str, &str, &str, bool)] = &[
    (
        "mossholm.basic",
        "Run the basic commands (help, whoami, apart)",
        "visitor",
        false,
    ),
    ("mossholm.chat", "Send chat messages", "visitor", false),
    (BUILD, "Place and break blocks", "player", false),
    (
        INTERACT,
        "Interact with blocks (open and close gates)",
        "player",
        false,
    ),
    ("mossholm.kick", "Disconnect a player", "moderator", false),
    ("mossholm.see_hidden", "See spectators", "moderator", false),
    (
        "mossholm.teleport",
        "Teleport self or others",
        "admin",
        true,
    ),
    (FLY, "Fly", "admin", true),
    (NOCLIP, "Fly through blocks", "admin", true),
    (FLUID, "Pour and remove fluids", "admin", true),
    (BODY, "Take another body", "admin", true),
    (MODE, "Change of mode", "admin", true),
    (GAUGE, "Set one's own gauges", "admin", true),
    (GIVE, "Give oneself items", "admin", true),
    (REPAIR, "Mend the item in one's hand", "admin", true),
    (IMPROVE, "Improve the item in one's hand", "admin", true),
    (TIME, "Set the hour", "admin", true),
    (WEATHER, "Choose the weather", "admin", true),
    (CREATURE, "Put creatures in the world", "admin", true),
    (PARTICLES, "Start particles", "admin", false),
    (SOUNDS, "Start sounds", "admin", false),
    (
        PVP,
        "Say whether players may harm one another",
        "admin",
        false,
    ),
    (DANGER, "Say how dangerous the world is", "admin", false),
    (REALM, "Go to a realm", "admin", true),
    (REALMS, "See which realms are open", "admin", false),
    (HELD, "See and give what waits for a player", "admin", false),
    (SCRIPTS, "Load the mods' scripts again", "admin", false),
    (
        TRACE,
        "Ask why blocks and one's own gauges do what they do",
        "admin",
        false,
    ),
    ("mossholm.spectate", "Become a spectator", "admin", true),
    (
        "mossholm.role.assign",
        "Assign roles below one's own rank",
        "admin",
        false,
    ),
    (
        "mossholm.capability.grant",
        "Grant single capabilities one holds",
        "admin",
        false,
    ),
];

/// Why a capability cannot be registered (start-up: a programming or mod error).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CapabilityError {
    #[error("`{0}` is not a capability name (`namespace.name`, a-z, 0-9, `_`, at most 64 bytes)")]
    InvalidName(String),
    #[error("capability `{0}` is registered twice")]
    Duplicate(String),
    #[error("too many capabilities (at most {})", usize::from(u16::MAX) + 1)]
    TooMany,
}

/// Whether `name` is a capability name: two or more `[a-z0-9_]+` parts joined by dots, at
/// most [`MAX_CAPABILITY_NAME_LEN`] bytes.
pub fn valid_capability_name(name: &str) -> bool {
    name.len() <= MAX_CAPABILITY_NAME_LEN
        && name.split('.').count() >= 2
        && name.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Every capability of this run.
#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    defs: Vec<CapabilityDef>,
    by_name: BTreeMap<String, CapabilityId>,
}

impl Capabilities {
    /// The engine's capabilities ([`BUILTIN_CAPABILITIES`]).
    pub fn builtin() -> Self {
        let mut capabilities = Self::default();
        for (name, description, role, cheat) in BUILTIN_CAPABILITIES {
            // The table is ours and valid (test `the_builtin_tables_are_valid`).
            let _ = capabilities.register(CapabilityDef {
                name: (*name).to_owned(),
                description: (*description).to_owned(),
                default_roles: vec![(*role).to_owned()],
                cheat: *cheat,
            });
        }
        capabilities
    }

    pub fn register(&mut self, def: CapabilityDef) -> Result<CapabilityId, CapabilityError> {
        if !valid_capability_name(&def.name) {
            return Err(CapabilityError::InvalidName(def.name));
        }
        if self.by_name.contains_key(&def.name) {
            return Err(CapabilityError::Duplicate(def.name));
        }
        let id =
            CapabilityId(u16::try_from(self.defs.len()).map_err(|_| CapabilityError::TooMany)?);
        self.by_name.insert(def.name.clone(), id);
        self.defs.push(def);
        Ok(id)
    }

    pub fn id(&self, name: &str) -> Option<CapabilityId> {
        self.by_name.get(name).copied()
    }

    pub fn def(&self, id: CapabilityId) -> Option<&CapabilityDef> {
        self.defs.get(usize::from(id.0))
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// Every capability, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (CapabilityId, &CapabilityDef)> {
        self.defs
            .iter()
            .enumerate()
            .map(|(index, def)| (CapabilityId(u16::try_from(index).unwrap_or(u16::MAX)), def))
    }

    /// Every capability.
    pub fn all(&self) -> CapabilitySet {
        let mut set = CapabilitySet::default();
        for (id, _) in self.iter() {
            set.insert(id);
        }
        set
    }

    /// The cheat capabilities.
    pub fn cheats(&self) -> CapabilitySet {
        let mut set = CapabilitySet::default();
        for (id, def) in self.iter() {
            if def.cheat {
                set.insert(id);
            }
        }
        set
    }
}

/// A set of capabilities: one bit each. Equal when the same bits are set, whatever the
/// length of the words behind them.
#[derive(Clone, Debug, Default)]
pub struct CapabilitySet {
    words: Vec<u64>,
}

impl PartialEq for CapabilitySet {
    fn eq(&self, other: &Self) -> bool {
        let longest = self.words.len().max(other.words.len());
        (0..longest).all(|index| {
            self.words.get(index).copied().unwrap_or(0)
                == other.words.get(index).copied().unwrap_or(0)
        })
    }
}

impl Eq for CapabilitySet {}

impl CapabilitySet {
    /// Whether every capability of `self` is in `other`.
    pub fn is_subset(&self, other: &CapabilitySet) -> bool {
        self.words
            .iter()
            .enumerate()
            .all(|(index, bits)| bits & !other.words.get(index).copied().unwrap_or(0) == 0)
    }

    pub fn insert(&mut self, id: CapabilityId) {
        let (word, bit) = (usize::from(id.0) / 64, id.0 % 64);
        if self.words.len() <= word {
            self.words.resize(word + 1, 0);
        }
        if let Some(slot) = self.words.get_mut(word) {
            *slot |= 1 << bit;
        }
    }

    pub fn contains(&self, id: CapabilityId) -> bool {
        let (word, bit) = (usize::from(id.0) / 64, id.0 % 64);
        self.words
            .get(word)
            .is_some_and(|slot| slot & (1 << bit) != 0)
    }

    /// Adds every capability of `other`.
    pub fn extend(&mut self, other: &CapabilitySet) {
        if self.words.len() < other.words.len() {
            self.words.resize(other.words.len(), 0);
        }
        for (slot, bits) in self.words.iter_mut().zip(&other.words) {
            *slot |= bits;
        }
    }

    /// Removes every capability of `other`.
    pub fn remove_all(&mut self, other: &CapabilitySet) {
        for (slot, bits) in self.words.iter_mut().zip(&other.words) {
            *slot &= !bits;
        }
    }
}
