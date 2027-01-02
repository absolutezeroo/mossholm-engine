//! What a mod's script sees and may ask (ADR 0050, "one source for the API"): the description
//! of the script API, from which [`files`] writes the WIT package the runtime is built on, the
//! definition file a modder's editor reads, and the reference. No script runs from here.
//!
//! The rules every part of it keeps are [`RULES`]: events tell what happened, commands are
//! asked and checked by the server, and nothing of it is ever on a player's computer (INV-17).

mod description;
mod luau;
mod reference;
mod wit;

pub use description::API;

/// The version of the script API, apart from the content's and the protocol's. Before 1.0, any
/// change of what a script sees raises the minor number.
pub const VERSION: &str = "0.38.0";

/// What holds for every script, as the reference and the definition file say it.
pub const RULES: [&str; 11] = [
    "Scripts run on the server only: a player's computer never receives them.",
    "An event says what has happened, and no handler can cancel it, but for `blocks.on_breaking`, \
     `on_placing`, `on_using`, `containers.on_putting` and `on_taking`, `items.on_crafting`, \
     `on_wearing`, `on_taking_off`, `on_drawing` and `on_releasing`, `ground.on_picking_up` and \
     `on_throwing`, `creatures.on_using` and `on_harming`, `projectiles.on_striking`, `players.on_going`: they are asked before, \
     and the module's `refuse` there refuses. A script that fails as it decides refuses that one; \
     one that is stopped refuses everything it would be asked about, until a reload. \
     `items.on_block_gives` and `on_creature_gives` are asked before too, to change what is \
     given: a script that fails there changes nothing.",
    "A command is asked, not done: the server makes the commands once the tick's handlers have \
     run, in the order asked, so a handler's own reads do not see them. It judges each; one it \
     refuses is logged, the others run.",
    "A command that is refused takes nothing back: what the handler kept in `storage` stays. \
     The script that asked hears `server.on_refused`, but not for what it asks from that handler.",
    "A change a script made raises no event of what players do, but `blocks.on_changed` and \
     `on_neighbor_changed` tell it, as `items.on_improved` and `on_mended` do, unless a handler \
     of one of the four asked for it, so two scripts cannot call each other for ever. What the engine does because of a change, a block \
     that falls or a status that follows another, is told; so is what a player no longer wears.",
    "A read gives what the world holds now, which may be newer than the event.",
    "A place is in a realm, the main one when its `realm` is left out. Nothing that happens in another one is told to a pack \
     whose `pack.ron` does not say `realms: true`, and nothing there is read or changed by it.",
    "When the server is busy, or the pack's scripts asked more commands than they may in a tick, a handler \
     runs on a later tick. Each script hears events in the order they happened.",
    "Every script hearing an event gets it, the first loaded first while the server keeps up.",
    "A script that fails loses that event: nothing it asked is made, nothing it kept stays, and it \
     hears the next one. What it changed in its local variables stays changed: change them last. \
     One that ran too long or out of memory is loaded again, its local variables lost: what matters \
     is kept in `storage`. If it decides, it is stopped at once instead, as what it protects may \
     rest on them. One that goes on failing is stopped until the next reload, but its own errors as \
     it decides do not count: each refuses that action alone. Those in `items.on_block_gives` and \
     `on_creature_gives` do.",
    "`print` writes a line to the server's log: at most 16 an event, of 1024 bytes each.",
];

/// The kind of a value a script gets or gives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Player,
    Pos,
    Block,
    Item,
    Effect,
    Emote,
    Sound,
    Count,
    /// A whole number, below zero too.
    Number,
    /// What a mod's saved value is filed under.
    Key,
    /// A saved value: a number, a string, a boolean or a table of them.
    Value,
    /// Yes or no.
    Flag,
    /// Words that name nothing of the content.
    Text,
    /// The number of a realm.
    Realm,
    /// A time, in seconds, fractions included.
    Seconds,
    Gauge,
    Status,
    Harm,
    Weather,
    Mode,
    /// What a slot holds: the item, how many, and the uses a tool has taken.
    Stack,
    /// A stack inside another: its slot there, then as a [`Kind::Stack`].
    InnerStack,
    /// A stack that waits for a player: where it was left, until when, then as a [`Kind::Stack`].
    WaitingStack,
    /// A stack that is worn: where, then as a [`Kind::Stack`], one item.
    WornStack,
    /// An improvement a stack carries: its name and its level.
    Improvement,
    /// What the file of an item says of it.
    ItemKind,
    /// A line shown on a stack's tooltip: a text or a language key, and what stands in it.
    LabelLine,
    /// A quantity of a gauge, in the units its file writes, fractions included.
    Amount,
    /// A recipe: what it takes and gives, and where players make it.
    Recipe,
    /// An entry of a loot table: what it gives, how many and how often.
    LootEntry,
    /// What came out of a loot table: an item, and how many.
    LootDrawn,
    /// A stack that lies in the world.
    GroundStack,
    /// A creature of the world.
    Creature,
    /// The block of each cell of a box, in one list.
    BlockBox,
    /// Rows of a list of a screen: a table of them, each the table of its `id` and of what it holds.
    Rows,
}

/// A value's type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Type {
    One(Kind),
    /// Perhaps nothing.
    Optional(Kind),
    List(Kind),
    /// Perhaps no list at all, which is not an empty one.
    OptionalList(Kind),
}

#[derive(Debug)]
pub struct Field {
    pub name: &'static str,
    pub of: Type,
    pub doc: &'static str,
}

/// Something that happens, which a script hears with `module.on_<name>(handler)`.
#[derive(Debug)]
pub struct Event {
    pub name: &'static str,
    pub doc: &'static str,
    pub fields: &'static [Field],
}

/// A call answered at once: a question about the world, or anything on the mod's own storage.
#[derive(Debug)]
pub struct Read {
    pub name: &'static str,
    pub doc: &'static str,
    pub takes: &'static [Field],
    pub gives: Type,
}

/// Something a script asks the server to do.
#[derive(Debug)]
pub struct Command {
    pub name: &'static str,
    pub doc: &'static str,
    pub takes: &'static [Field],
}

/// What goes together: a table of the script's, with its events, reads and commands.
#[derive(Debug)]
pub struct Module {
    pub name: &'static str,
    pub doc: &'static str,
    /// May change or go: refused unless the server's owner opted in by name.
    pub experimental: bool,
    pub events: &'static [Event],
    pub reads: &'static [Read],
    pub commands: &'static [Command],
}

/// Why a script may not have a module it asks for.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Refusal {
    #[error("there is no script module `{0}`")]
    Unknown(String),
    #[error("the script module `{0}` is experimental and this server does not allow it")]
    Experimental(&'static str),
}

/// The modules that may change or go: a server's owner allows them.
pub fn experimental() -> impl Iterator<Item = &'static str> {
    (API.iter())
        .filter(|module| module.experimental)
        .map(|module| module.name)
}

/// Why each of `asked` a script may not have is refused, `allowed` being the experimental
/// modules the server's owner opted into.
pub fn refusals<'a>(asked: impl IntoIterator<Item = &'a str>, allowed: &[&str]) -> Vec<Refusal> {
    asked
        .into_iter()
        .filter_map(|name| {
            let Some(module) = API.iter().find(|module| module.name == name) else {
                return Some(Refusal::Unknown(name.to_owned()));
            };
            (module.experimental && !allowed.contains(&name))
                .then_some(Refusal::Experimental(module.name))
        })
        .collect()
}

/// Every file written from the description: its path under the repository, and what it holds.
#[must_use]
pub fn files() -> [(&'static str, String); 3] {
    [
        ("wit/mossholm.wit", wit::write()),
        ("docs/script-api/mossholm.d.luau", luau::write()),
        ("docs/script-api/README.md", reference::write()),
    ]
}

#[cfg(test)]
mod tests;
