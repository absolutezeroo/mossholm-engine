//! The modules of the script API: the one place that says what a script sees and may ask.

use super::{Command, Event, Field, Kind, Module, Read, Type};

const fn field(name: &'static str, kind: Kind, doc: &'static str) -> Field {
    Field {
        name,
        of: Type::One(kind),
        doc,
    }
}

const PLAYER: Field = field("player", Kind::Player, "The player.");
const AT: Field = field("at", Kind::Pos, "The block's cell.");
/// Which one of a realm made on demand an event is about.
const KEY_TOLD: Field = Field {
    name: "key",
    of: Type::Optional(Kind::Text),
    doc: "Which one, of a realm made on demand: nothing for the others.",
};
/// The file of a realm, and which one of it: what names one that is open or not.
const REALM_NAMED: Field = field("realm", Kind::Text, "Its file, `pack:name`.");
const REALM_KEY: Field = Field {
    name: "key",
    of: Type::Optional(Kind::Text),
    doc: "Which one, of a realm made on demand (`kept: false`): any text of 1 to 64 bytes. Left out for the others, of which there is one.",
};
const REALM_NUMBER: Field = field(
    "number",
    Kind::Realm,
    "Its number, as the `realm` of a place.",
);
/// Which realm a question or a command without a place is about.
const REALM: Field = Field {
    name: "realm",
    of: Type::Optional(Kind::Realm),
    doc: "The number of a realm, as the `realm` of a place: the main one when left out.",
};
// What every event says of the block of its cell.
const ORIGIN: Field = field(
    "origin",
    Kind::Pos,
    "The first cell of the block, the same whichever of its cells is meant: `at` for a block \
     of one cell. What to file a block under.",
);
const PART: Field = field(
    "part",
    Kind::Count,
    "Which of its block's cells `at` is, from 0, the first.",
);
const WAS: Field = field(
    "was",
    Kind::Block,
    "What `blocks.get` gave there before: `mossholm:air` for an empty cell.",
);
const REVISION: Field = field(
    "revision",
    Kind::Count,
    "The number of the chunk of `at` once this was done, as `blocks.revision` gives it.",
);
const SLOT: Field = field("slot", Kind::Count, "The slot, from 1.");
/// What new items carry, and what a stack is to carry from now on.
const DATA_GIVEN: Field = Field {
    name: "data",
    of: Type::Optional(Kind::Value),
    doc: "What this mod keeps on each of them: none for plain items.",
};
const DATA_SET: Field = Field {
    name: "value",
    of: Type::Optional(Kind::Value),
    doc: "Numbers, strings, booleans and tables of them; `nil` takes away what was there.",
};
const LINES: Field = Field {
    name: "lines",
    of: Type::List(Kind::LabelLine),
    doc: "Lines under the item's name, 4 at most: each a text or a language key of 64 bytes, \
          alone or followed by up to 4 values that stand for `{0}`, `{1}`... in it.",
};
const BAR: Field = Field {
    name: "bar",
    of: Type::Optional(Kind::Amount),
    doc: "A bar under them, from 0 (empty) to 1 (full); none for no bar.",
};
/// A tooltip written on a stack.
const LABEL_WRITE: &str = "Shows lines and a bar on the tooltip of the stack in a slot: what \
                           this mod shows there, kept with its data and replaced whole; `nil` \
                           lines and no bar take it away. Stacks whose tooltips differ do not \
                           stack.";
const RECIPE: Field = field("recipe", Kind::Text, "The recipe, `pack:name`.");
const TIMES: Field = field("times", Kind::Count, "How many times, from 1 to 1024.");
/// How a craft asked by a script goes.
const CRAFT: &str = "Takes what the recipe takes anywhere in it and puts there what it gives: all of \
     it, or nothing. Stacks with data are left alone, but by an ingredient that keeps data. The \
     kind of place the recipe is made at is not asked for.";
const TABLE: Field = field(
    "table",
    Kind::Text,
    "The table, a file of `crafting/loot/`, `pack:name`.",
);
const AFTER_NAME: Field = Field {
    name: "after",
    of: Type::Optional(Kind::Text),
    doc: "Those after this one alone: the last of those given before.",
};
const ID: Field = field("id", Kind::Count, "The stack that lies there.");
const HOW_MANY: Field = field("count", Kind::Count, "How many, 1 or more.");
const HOLDER: Field = field("slot", Kind::Count, "The slot of what holds them, from 1.");
const FROM_SLOT: Field = field("from_slot", Kind::Count, "The slot to move from, from 1.");
const INNER_SLOT: Field = field("inner_slot", Kind::Count, "The slot inside, from 1.");
const INSIDE: &str = "The stacks inside the stack in a slot, those that hold something: empty for a \
     stack that holds none (an item holds stacks when its file says `holds`).";
const PUT_INSIDE: &str = "Moves items from another slot into the stack in a slot: all of the count, \
     or none. They are the same items, with their wear and what mods keep on them; a stack inside \
     may pass its item's usual stack, up to the holder's `per_slot`. Nothing goes into itself, \
     and a stack that holds something goes into no other.";
const TAKE_INSIDE: &str = "Moves items from a slot inside the stack in a slot out to the other \
     slots, in stacks of their usual size: all of the count, or none.";
/// What a stack is improved by.
const IMPROVEMENTS: &str = "What the stack in a slot is improved by, in the order of the names, with the level of \
     each. One whose pack is gone is told too, and does nothing. None for an empty slot.";
const IMPROVE: &str = "Improves the stack in a slot: one level more than it has, or the level said, 0 taking \
     the improvement away. Refused when the improvement is not for that item, when what it \
     has excludes it, or when it has as high a level already. Made with every command about \
     items and fluids of its handler or not at all, as `set_data`: what is taken for it is \
     taken only if it is done.";
const MEND: &str = "Gives its uses back to the item in a slot, as many as it has lost at most. It stays the same \
     stack, with what mods keep on it. Refused when it has all its uses, or when its item never \
     wears. Made with every command about items and fluids of its handler or not at all, as \
     `set_data`: what is taken for it is taken only if it is done.";
const USES: Field = field("uses", Kind::Count, "How many, 1 to 65535.");
const OF_ITEM: Field = field("item", Kind::Item, "The item, `pack:name`.");
/// Who or what holds the stack that an event tells of: one of the two.
const HOLDING_PLAYER: Field = Field {
    name: "player",
    of: Type::Optional(Kind::Player),
    doc: "Who holds it, nothing for one in a container.",
};
const HOLDING_CELL: Field = Field {
    name: "at",
    of: Type::Optional(Kind::Pos),
    doc: "The cell of the container that holds it, nothing for a player's.",
};
const IMPROVEMENT: Field = field("name", Kind::Text, "The improvement, `pack:name`.");
const LEVEL: Field = Field {
    name: "level",
    of: Type::Optional(Kind::Count),
    doc: "The level, from 0 to 100; none for one more.",
};
const DATA_WRITE: &str = "Keeps a value of this mod on a stack: on each of its items, a split copying it. Stacks \
     merge only when what they carry is the same. In a handler that writes data, every command \
     about items and fluids is made at once or none is, and then nothing else it asked: see \
     `server.on_refused`. `storage` and `timers` are not part of it: what was written there is \
     undone by the handler of the refusal. A handler that decides an action writes no data: if it \
     asks to, nothing it asked is made, its refusal apart.";
const FLUID: Field = field("fluid", Kind::Block, "The fluid.");
const FLUID_AMOUNT: Field = field("amount", Kind::Count, "Thousandths of a source, 1 or more.");
const SCREEN: Field = field("screen", Kind::Text, "The screen, `pack:name`.");
const VALUE: Field = field("name", Kind::Text, "The value's name in the screen's file.");
const INPUT: Field = field("name", Kind::Text, "The input's name in the screen's file.");
const LIST: Field = field("list", Kind::Text, "The list's name in the screen's file.");
const SOURCE: Field = field(
    "source",
    Kind::Key,
    "The name of the rows, this mod's own: 1 to 256 bytes.",
);
const OPTION: Field = field(
    "option",
    Kind::Text,
    "The option's key in the screen's file.",
);
/// Of an item that is worn.
const PLACE: Field = field(
    "place",
    Kind::Text,
    "The slot it is worn in, `pack:name`, a file of `player/worn_slots/`.",
);
const PLACE_SLOT: Field = field(
    "slot",
    Kind::Count,
    "Which slot of the player's inventory that is, from 1, as `items.slot` takes it. The number may be \
     another once the server starts again.",
);
const GAUGE: Field = field("gauge", Kind::Gauge, "The gauge, `pack:name`.");
const STATUS: Field = field("status", Kind::Status, "The status, `pack:name`.");
const HARM: Field = field("harm", Kind::Harm, "The kind of harm, `pack:name`.");
const CREATURE: Field = field("id", Kind::Count, "The creature.");
const CREATURE_KIND: Field = field("kind", Kind::Text, "Its kind, `pack:name`.");
const CREATURE_AT: Field = field("at", Kind::Pos, "The cell its feet are in.");
const CREATURE_GAUGE: Field = field("gauge", Kind::Gauge, "A gauge of its kind, `pack:name`.");

/// Every module, in the order the files list them.
pub const API: &[Module] = &[
    Module {
        name: "blocks",
        doc: "The blocks of the world.",
        experimental: false,
        events: &[
            Event {
                name: "breaking",
                doc: "A player is about to break a block, or a part of it: asked before, so that \
                      `blocks.refuse` keeps it. The server's own rules may still refuse it, and \
                      `blocks.on_broken` says what happened.",
                fields: &[PLAYER, AT, field("block", Kind::Block, "What would go.")],
            },
            Event {
                name: "placing",
                doc: "A player is about to place a block: asked before, so that `blocks.refuse` \
                      keeps it out.",
                fields: &[
                    PLAYER,
                    field("at", Kind::Pos, "The cell it would go to."),
                    field("block", Kind::Block, "What would be placed."),
                ],
            },
            Event {
                name: "using",
                doc: "A player is about to use a block that answers to it: asked before, so that \
                      `blocks.refuse` leaves it as it is.",
                fields: &[PLAYER, AT, field("block", Kind::Block, "What is there.")],
            },
            Event {
                name: "broken",
                doc: "A player broke a block.",
                fields: &[
                    PLAYER,
                    AT,
                    ORIGIN,
                    PART,
                    field("block", Kind::Block, "What was there."),
                    WAS,
                    REVISION,
                ],
            },
            Event {
                name: "placed",
                doc: "A player placed a block.",
                fields: &[
                    PLAYER,
                    AT,
                    ORIGIN,
                    PART,
                    field("block", Kind::Block, "What is there now."),
                    WAS,
                    REVISION,
                ],
            },
            Event {
                name: "used",
                doc: "A player used a block that answers to it: one with an `interact`, whose \
                      `action: use` changes nothing.",
                fields: &[
                    PLAYER,
                    AT,
                    ORIGIN,
                    PART,
                    field("block", Kind::Block, "What is there now."),
                    WAS,
                    REVISION,
                ],
            },
            Event {
                name: "changed",
                doc: "A cell of a block that names this script (`script(id: ..)`), or one that \
                      now holds such a block, changed: placed, gone, moved (gone from one cell, \
                      come to another) or in another state, whatever did it. That script alone \
                      hears it.",
                fields: &[
                    AT,
                    ORIGIN,
                    PART,
                    field("was", Kind::Block, "What was there."),
                    field("block", Kind::Block, "What is there now."),
                    REVISION,
                ],
            },
            Event {
                name: "item_rested",
                doc: "A stack came to rest in the cell of a block that names this script, or on \
                      top of it. That script alone hears it. One whose block is taken from under \
                      it and rests again is heard again.",
                fields: &[
                    field("at", Kind::Pos, "Where the script's block is."),
                    field("block", Kind::Block, "The script's block."),
                    field("id", Kind::Count, "The stack that lies there."),
                    field("item", Kind::Item, "What it is."),
                    field("count", Kind::Count, "How many."),
                ],
            },
            Event {
                name: "neighbor_changed",
                doc: "A cell against a face of a block that names this script changed. That \
                      script alone hears it, once for each of its blocks beside the cell.",
                fields: &[
                    field("at", Kind::Pos, "Where the script's block is."),
                    ORIGIN,
                    PART,
                    field("block", Kind::Block, "The script's block."),
                    field("beside", Kind::Pos, "The cell that changed."),
                    field("there", Kind::Block, "What is there now."),
                ],
            },
            Event {
                name: "signalled",
                doc: "A signal changed a block that names this script (`script(id: ..)`): a \
                      block that reads one, as it comes or goes. That script alone hears it. To \
                      send one, `blocks.set` a block that gives a signal, in the state where it \
                      does.",
                fields: &[
                    AT,
                    ORIGIN,
                    PART,
                    field("block", Kind::Block, "What is there now."),
                    WAS,
                    REVISION,
                    field(
                        "strength",
                        Kind::Count,
                        "How strong the signal that comes to the block is as it answers, from 0 to 15: 0 too for \
                         one already gone that it answers all the same.",
                    ),
                    field("came", Kind::Flag, "Whether a signal came, or went."),
                ],
            },
            Event {
                name: "matched",
                doc: "The structure around a block that names this script (`script(id: ..)`) came, or \
                      is there no more: a block with a `matches`, once it shows it. That script alone \
                      hears it.",
                fields: &[
                    AT,
                    ORIGIN,
                    PART,
                    field("block", Kind::Block, "What is there now."),
                    WAS,
                    REVISION,
                    field("stands", Kind::Flag, "Whether the structure is there now."),
                    field(
                        "turns",
                        Kind::Count,
                        "How it stands: so many quarter turns from the drawing of its file, 0 to 3, \
                         counter-clockwise seen from above. One turn sends what is drawn to the north to \
                         the west. 0 when it is there no more.",
                    ),
                    field(
                        "mirrored",
                        Kind::Flag,
                        "Whether it stands the other way round, the east of the drawing to the west, before \
                         it is turned.",
                    ),
                ],
            },
        ],
        reads: &[
            Read {
                name: "get",
                doc: "The block of a cell, nothing where the world is not loaded or ends.",
                takes: &[AT],
                gives: Type::Optional(Kind::Block),
            },
            Read {
                name: "get_box",
                doc: "The blocks of every cell of a box, 4096 cells at most, in one list: along x first, then z, \
                      then y. In a box `w` wide along x and `d` along z, the cell at `(dx, dy, dz)` from the \
                      lowest corner is at `1 + dx + dz * w + dy * w * d`. `false` where the world is not loaded \
                      or ends, never air. Counts as a question for each 32 cells begun.",
                takes: &[
                    field("first", Kind::Pos, "One corner of the box."),
                    field("second", Kind::Pos, "The other one, whichever way round."),
                ],
                gives: Type::One(Kind::BlockBox),
            },
            Read {
                name: "params",
                doc: "The `params` a block's `script` component gives this script, nothing for a \
                  block without one or with another script's.",
                takes: &[field("block", Kind::Block, "The block.")],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "data",
                doc: "What this mod keeps on the block of a cell, nothing for none or where the \
                      world is not loaded. A table is a copy. After `set_data` in the same \
                      handler, what was set.",
                takes: &[AT],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "origin",
                doc: "The first cell of the block of a cell, the same for every cell of a block of several: \
                      the cell itself for any other. Nothing where the world is not loaded or ends.",
                takes: &[AT],
                gives: Type::Optional(Kind::Pos),
            },
            Read {
                name: "revision",
                doc: "The number of the chunk of a cell: one more at each change of the chunk, whichever of \
                      its cells it is, and 0 again after 2^32. Not the one an event gave: something changed \
                      since, so look again. Nothing where the world is not loaded, nor while an action is \
                      decided.",
                takes: &[AT],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "properties",
                doc: "The properties of a block's state by name, a table: booleans, numbers, and strings for \
                      the rest. Nothing for a name that is no block's.",
                takes: &[field("block", Kind::Block, "The block.")],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "structure",
                doc: "Where the cells of the structure that stands around the core at `at` are, the core \
                      first, then from the lowest layer up, 256 at a time. Nothing where no core says its \
                      structure stands, where a cell of it is not loaded, nor while an action is decided. \
                      Counts as 8 questions.",
                takes: &[
                    AT,
                    Field {
                        name: "letter",
                        of: Type::Optional(Kind::Text),
                        doc: "The cells of this letter of the drawing alone.",
                    },
                    Field {
                        name: "after",
                        of: Type::Optional(Kind::Pos),
                        doc: "Those after this one alone: the last of those given before.",
                    },
                ],
                gives: Type::OptionalList(Kind::Pos),
            },
        ],
        commands: &[
            Command {
                name: "set",
                doc: "Puts a block in a loaded cell. `mossholm:air` empties it. With `was`, only if the cell \
                      holds that then, else it is refused: for what was decided from an event or late. A block \
                      of several cells changes whole, whichever is named, and only to another state of its \
                      own.",
                takes: &[
                    AT,
                    field("block", Kind::Block, "What to put there."),
                    Field {
                        name: "was",
                        of: Type::Optional(Kind::Block),
                        doc: "What the cell has to hold, `mossholm:air` for an empty one: no condition when left out.",
                    },
                ],
            },
            Command {
                name: "set_data",
                doc: "Keeps a value of this mod on the block of a cell, one that says \
                      `keeps_data`: it goes with the block, and a change of the cell to another \
                      block takes it away. Refused past the server's sizes. In a handler that \
                      writes data, `set` of this cell before it is made first, then what it asks \
                      of items, fluids and data together or none of it: see `server.on_refused`. A \
                      handler that decides an action writes no data.",
                takes: &[AT, DATA_SET],
            },
            Command {
                name: "set_label",
                doc: "Shows lines and a bar on the tooltip of the item that the block of a cell \
                      gives back when broken: one that says `keeps_data`. Kept with the block's \
                      data, under the same rules as `set_data`.",
                takes: &[AT, LINES, BAR],
            },
            Command {
                name: "refuse",
                doc: "Refuses what a player is about to do: from `on_breaking`, `on_placing` or \
                      `on_using` alone. The other scripts are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player, 256 bytes at most; nothing is said when empty.",
                )],
            },
        ],
    },
    Module {
        name: "players",
        doc: "Who plays.",
        experimental: false,
        events: &[
            Event {
                name: "joined",
                doc: "A player is now in the world.",
                fields: &[PLAYER],
            },
            Event {
                name: "left",
                doc: "A player left. A command naming them is refused from now on.",
                fields: &[PLAYER],
            },
            Event {
                name: "realm_changed",
                doc: "A player went from one realm to another, whoever sent it: it is there, and the land around it loads. \
                      Heard by the packs that say `realms: true` alone.",
                fields: &[
                    PLAYER,
                    Field {
                        name: "from",
                        of: Type::Optional(Kind::Realm),
                        doc: "The realm it left, nothing for the main one.",
                    },
                    Field {
                        name: "to",
                        of: Type::Optional(Kind::Realm),
                        doc: "The realm it is in, nothing for the main one. `realms.name` says which that is.",
                    },
                ],
            },
            Event {
                name: "going",
                doc: "A player is about to go to a realm beside the main one, whoever sends it there: asked before, and before \
                      that realm opens, so that `players.refuse` keeps it where it is. Of the players only that one is \
                      read, and only the realm it is in. Never asked of who goes to the main realm, goes `back` or comes back from \
                      death: nobody is kept in a realm. Heard by the packs that say `realms: true` alone.",
                fields: &[
                    PLAYER,
                    field("to", Kind::Text, "Where it goes: `pack:name`."),
                    KEY_TOLD,
                ],
            },
            Event {
                name: "realm_refused",
                doc: "A player who was to go to another realm stays where it is, whoever sent it. Heard by the packs that \
                      say `realms: true` alone.",
                fields: &[
                    PLAYER,
                    field(
                        "to",
                        Kind::Text,
                        "Where it was to go: `pack:name`, `main`, or `back` for where it was before.",
                    ),
                    KEY_TOLD,
                    field(
                        "why",
                        Kind::Text,
                        "`there` (it is in that realm), `dead`, `closed` (the realm does not open, or is there no more), \
                         `slow` (it took too long to), `unsaved` (the world does not save now), `slots` (it has as \
                         many inventories aside as one may), `others` (the realm is for the players listed as it was opened), \
                         `refused` (a script did, in `players.on_going`) or `replaced` (it goes to another realm instead).",
                    ),
                ],
            },
        ],
        reads: &[
            Read {
                name: "position",
                doc: "The cell a player's feet are in, nothing for one who left.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Pos),
            },
            Read {
                name: "all",
                doc: "Who is in the world now, by number.",
                takes: &[],
                gives: Type::List(Kind::Player),
            },
            Read {
                name: "yaw",
                doc: "Where a player looks around it, in degrees from 0 to under 360: 0 is \
                      towards -z, 90 towards -x. Nothing for one who left.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Amount),
            },
            Read {
                name: "pitch",
                doc: "How far up a player looks, in degrees: 90 straight up, -90 straight \
                      down. What its client says, no more.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Amount),
            },
            Read {
                name: "slot",
                doc: "The slot a player holds, from 1; nothing before it has chosen one.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "held",
                doc: "What a player holds, nothing for an empty hand.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Item),
            },
        ],
        commands: &[
            Command {
                name: "tell",
                doc: "Shows a player a line over the game, 4 a tick at most.",
                takes: &[
                    PLAYER,
                    field(
                        "text",
                        Kind::Text,
                        "The line, 256 bytes at most, as plain text.",
                    ),
                    field(
                        "seconds",
                        Kind::Count,
                        "How long, from 1 to 60; 8 when left out.",
                    ),
                ],
            },
            Command {
                name: "teleport",
                doc: "Moves a player to a cell, its feet in the middle of it. Once the world there \
                  is loaded, one put in blocks is lifted out of them, and one for whom there is \
                  no room goes to the spawn point. To another realm, it is asked as with `send`.",
                takes: &[PLAYER, field("at", Kind::Pos, "The cell.")],
            },
            Command {
                name: "send",
                doc: "Sends a player to a realm of the packs, where one comes in it. The realm opens first if it is not open, \
                      and the player plays on meanwhile: `players.on_realm_changed` says that it is there, \
                      `players.on_realm_refused` that it does not go. What it was at ends, as its screen. Refused for a realm of \
                      no pack, for a player who is dead, for one that a script or a block sent just \
                      before (`realm_passage_cooldown_ms`), and for a pack that does not say `realms: true`.",
                takes: &[
                    PLAYER,
                    field(
                        "realm",
                        Kind::Text,
                        "`pack:name`, `main`, or `back` for where it was before the one it is in.",
                    ),
                    Field {
                        name: "key",
                        of: Type::Optional(Kind::Text),
                        doc: "Which one, of a realm made on demand: as `realms.open` takes it. One that is not open yet opens, or is \
                              made, for a script of its pack alone.",
                    },
                ],
            },
            Command {
                name: "refuse",
                doc: "Keeps a player where it is: from `on_going` alone. The other scripts are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player, 256 bytes at most; nothing is said when empty.",
                )],
            },
        ],
    },
    Module {
        name: "items",
        doc: "The players' things.",
        experimental: false,
        events: &[
            Event {
                name: "used",
                doc: "A player pressed use with an item that neither places a block nor is consumed, on \
                  no block that answers: a tool of a mod. The player holds it and may interact; \
                  `at` is within its reach and in no area that keeps it out.",
                fields: &[
                    PLAYER,
                    field("item", Kind::Item, "The item."),
                    Field {
                        name: "at",
                        of: Type::Optional(Kind::Pos),
                        doc: "The block it looks at, if any.",
                    },
                ],
            },
            Event {
                name: "consumed",
                doc: "A player consumed an item: it is gone, or worn by one use, and what it does is \
                  done.",
                fields: &[PLAYER, field("item", Kind::Item, "The item.")],
            },
            Event {
                name: "crafted",
                doc: "A player made a recipe in the grid of a screen. What it gives by \
                      chance is not said, `recipes.get` says what it may give. A block that \
                      works by itself is not heard here: `containers.on_taken` tells who \
                      takes what it made.",
                fields: &[
                    PLAYER,
                    field(
                        "recipe",
                        Kind::Text,
                        "The recipe, `pack:name`, as `recipes.get` takes it.",
                    ),
                    field("times", Kind::Count, "How many times it was made at once."),
                ],
            },
            Event {
                name: "crafting",
                doc: "A player is about to make a recipe, at a grid or by its name: asked before, so that \
                      `items.refuse` keeps it from being made, once however many times it would be made \
                      at once. Nothing is taken when it is refused. Not asked for what a script makes, \
                      `items.craft` and `containers.craft`, nor a block that works by itself; nor as \
                      what a recipe takes is laid in a grid, which makes nothing yet.",
                fields: &[
                    PLAYER,
                    field(
                        "recipe",
                        Kind::Text,
                        "The recipe, `pack:name`, as `recipes.get` takes it.",
                    ),
                    field(
                        "times",
                        Kind::Count,
                        "How many times it would be made: no more than there is what it takes and room for.",
                    ),
                ],
            },
            Event {
                name: "improved",
                doc: "A script or a command improved a stack, of a player or of a container, or took an \
                      improvement away: heard once it is done. A craft that improves is `on_crafted`, and \
                      `recipes.get` says what it puts there. Not heard of what a handler of this event, of \
                      `on_mended` or of a change of blocks asks. Many at once may leave some unheard.",
                fields: &[
                    HOLDING_PLAYER,
                    HOLDING_CELL,
                    SLOT,
                    field("item", Kind::Item, "The item."),
                    field("improvement", Kind::Text, "The improvement, `pack:name`."),
                    field(
                        "level",
                        Kind::Count,
                        "The level it has now, 0 for one taken away.",
                    ),
                    field(
                        "was",
                        Kind::Count,
                        "The level it had, 0 for one it did not have.",
                    ),
                ],
            },
            Event {
                name: "mended",
                doc: "A script or a command gave uses back to an item, of a player or of a container: heard \
                      as `on_improved`. A craft that mends is `on_crafted`.",
                fields: &[
                    HOLDING_PLAYER,
                    HOLDING_CELL,
                    SLOT,
                    field("item", Kind::Item, "The item."),
                    field("uses", Kind::Count, "How many uses it got back."),
                ],
            },
            Event {
                name: "block_gives",
                doc: "What a block that went gives is drawn and about to be made: asked before, \
                      so that `items.give_more` and `items.give_less` change it. The scripts are \
                      asked in the order they are loaded, each being given what those before it \
                      left. A script that fails changes nothing, nor does any once a tick has \
                      spent the steps it has for this: the block gives what its pack says. Not \
                      asked for a block whose breaking gives nothing at all (the wrong tool, a \
                      mode without `drops`), nor for what a container held; a creature has \
                      `on_creature_gives`. The block is gone already, but `blocks.data` still reads what this mod kept \
                      on it. Of the players only the one who broke it is read.",
                fields: &[
                    Field {
                        name: "player",
                        of: Type::Optional(Kind::Player),
                        doc: "Who broke it, nothing when nobody did or they left since.",
                    },
                    Field {
                        name: "at",
                        of: Type::One(Kind::Pos),
                        doc: "The cell it was in, or came down in.",
                    },
                    Field {
                        name: "block",
                        of: Type::One(Kind::Block),
                        doc: "The block, as it last stood.",
                    },
                    Field {
                        name: "way",
                        of: Type::One(Kind::Text),
                        doc: "How it went, as `by` in the `drops` of a block: `broken`, \
                              `unsupported`, `washed`, `landed`, `crushed` or `changed`.",
                    },
                    Field {
                        name: "tool",
                        of: Type::Optional(Kind::Item),
                        doc: "The tool that did the work, nothing for a hand; for a block that goes at \
                              once, whatever was in hand.",
                    },
                    Field {
                        name: "gives",
                        of: Type::List(Kind::Stack),
                        doc: "What it gives so far, each item once, none when it gives nothing. Not \
                              what a script added with data or a tooltip.",
                    },
                ],
            },
            Event {
                name: "creature_gives",
                doc: "What a creature that died leaves is drawn and about to be made: asked before, \
                      as `on_block_gives`, so that `items.give_more` and `items.give_less` change \
                      it, whether its kind leaves something or not. A script that fails changes \
                      nothing, nor does any once a tick has spent the steps it has for this. The \
                      creature is gone already, but `creatures.data` still reads what this mod kept \
                      on it. Of the players only the one whose blow killed it is read. Heard before \
                      `creatures.on_died`; not for one a script or a command removed.",
                fields: &[
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player whose blow killed it, nothing when none did or they left \
                              since.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What that player struck with, nothing for an empty hand.",
                    },
                    Field {
                        name: "by_creature",
                        of: Type::Optional(Kind::Count),
                        doc: "The creature whose blow killed it, when one did.",
                    },
                    Field {
                        name: "gives",
                        of: Type::List(Kind::Stack),
                        doc: "What it leaves so far, as `on_block_gives` says it.",
                    },
                ],
            },
            Event {
                name: "wearing",
                doc: "A player is about to put an item on: asked before, so that `items.refuse` keeps it \
                      off. When it takes the place of another, `on_taking_off` is asked of that one first. \
                      What a script, a command or a mode does is not asked.",
                fields: &[
                    PLAYER,
                    field("item", Kind::Item, "What would be worn."),
                    PLACE,
                    PLACE_SLOT,
                    Field {
                        name: "from_slot",
                        of: Type::Optional(Kind::Count),
                        doc: "The slot of the player's inventory it comes from, as `items.data` takes it; \
                              nothing when it comes from a container.",
                    },
                ],
            },
            Event {
                name: "taking_off",
                doc: "A player is about to take off an item it wears, to drop it or to make it go, asked as \
                      `on_wearing`. What a death takes is not asked.",
                fields: &[
                    PLAYER,
                    field("item", Kind::Item, "What is worn."),
                    PLACE,
                    PLACE_SLOT,
                ],
            },
            Event {
                name: "worn",
                doc: "A player wears an item it did not wear, whatever put it there. Not heard as they join, \
                      `items.worn` says with what, nor when it goes from one slot to another where it is \
                      worn too.",
                fields: &[
                    PLAYER,
                    field("item", Kind::Item, "The item."),
                    PLACE,
                    PLACE_SLOT,
                ],
            },
            Event {
                name: "taken_off",
                doc: "A player no longer wears an item, whatever took it: themselves, a death, its last use, \
                      a mode with an inventory of its own, a script. Heard before `on_worn` of what took its \
                      place.",
                fields: &[
                    PLAYER,
                    field("item", Kind::Item, "The item."),
                    PLACE,
                    PLACE_SLOT,
                ],
            },
            Event {
                name: "drawing",
                doc: "A player is about to draw an item (`drawn` in its file): asked before, so that \
                      `items.refuse` keeps it from beginning. Not asked of one that is thrown at once, \
                      without being drawn.",
                fields: &[PLAYER, field("item", Kind::Item, "The item.")],
            },
            Event {
                name: "releasing",
                doc: "A player is about to let go of an item that is drawn, or to throw one that is not: \
                      asked before, so that `items.refuse` has nothing leave, nothing taken and nothing \
                      worn, and no wait begin. Not asked when nothing could be thrown.",
                fields: &[
                    PLAYER,
                    field("item", Kind::Item, "The item."),
                    field(
                        "power",
                        Kind::Count,
                        "How much of its power it gathered, in percent, 1 to 100: all of it when it is not drawn.",
                    ),
                    Field {
                        name: "throws",
                        of: Type::Optional(Kind::Item),
                        doc: "What would leave: the item itself, or the one it takes. Nothing for an item \
                              that throws none.",
                    },
                    Field {
                        name: "from_slot",
                        of: Type::Optional(Kind::Count),
                        doc: "The slot it would leave, from 1; that of the worn stack it is in, for one that \
                              is in another. Nothing when it is taken from no one.",
                    },
                ],
            },
            Event {
                name: "released",
                doc: "A player lets go of an item that is drawn (`drawn` in its file) after long enough \
                      for it to do something. Heard once what it throws has left; not heard when nothing \
                      could be thrown, nor for an item thrown without being drawn.",
                fields: &[
                    PLAYER,
                    Field {
                        name: "item",
                        of: Type::One(Kind::Item),
                        doc: "The item.",
                    },
                    Field {
                        name: "power",
                        of: Type::One(Kind::Count),
                        doc: "How much of its power it had gathered, in percent, 1 to 100.",
                    },
                ],
            },
        ],
        reads: &[
            Read {
                name: "kind",
                doc: "What the file of an item says of it, the same for every item of that name: nothing for \
                      a name that is none. What its tools, its blows or what it gives come to for a player is \
                      the server's to work out.",
                takes: &[OF_ITEM],
                gives: Type::Optional(Kind::ItemKind),
            },
            Read {
                name: "goes_on",
                doc: "Whether an item may be placed against a block, as its file says (`places.on`), named with \
                      or without its state: false for an item that places nothing. What the block it places \
                      needs to stay there is its own.",
                takes: &[
                    OF_ITEM,
                    field(
                        "block",
                        Kind::Block,
                        "The block it would be placed against.",
                    ),
                ],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "shoots",
                doc: "Whether the use of an item throws another of which it takes one, as its file says \
                      (`throws.takes`): a bow and an arrow.",
                takes: &[OF_ITEM, field("other", Kind::Item, "What it would throw.")],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "all",
                doc: "The items a player holds, each named once, but for what it wears.",
                takes: &[PLAYER],
                gives: Type::List(Kind::Item),
            },
            Read {
                name: "slot",
                doc: "What a slot of a player's inventory holds, nothing for an empty one. The \
                      slot a player holds is `players.slot`.",
                takes: &[PLAYER, field("slot", Kind::Count, "The slot, from 1.")],
                gives: Type::Optional(Kind::Stack),
            },
            Read {
                name: "worn",
                doc: "What a player wears, slot by slot. Each has its `slot`, for `items.slot`, `items.data`, \
                      `items.set_data` and `items.take_slot`.",
                takes: &[PLAYER],
                gives: Type::List(Kind::WornStack),
            },
            Read {
                name: "inside",
                doc: INSIDE,
                takes: &[PLAYER, HOLDER],
                gives: Type::List(Kind::InnerStack),
            },
            Read {
                name: "data",
                doc: "What this mod keeps on the stack in a slot of a player's inventory, \
                      nothing for none. A table is a copy. After `set_data` in the same \
                      handler, what was set.",
                takes: &[PLAYER, SLOT],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "improvements",
                doc: IMPROVEMENTS,
                takes: &[PLAYER, SLOT],
                gives: Type::List(Kind::Improvement),
            },
            Read {
                name: "count",
                doc: "How many of an item a player holds, over all its slots, those with data \
                      (any mod's) and those it wears left out: what `take` may take.",
                takes: &[PLAYER, field("item", Kind::Item, "What to count.")],
                gives: Type::One(Kind::Count),
            },
        ],
        commands: &[
            Command {
                name: "give",
                doc: "Puts items in a player's inventory: what fits, the rest is not given.",
                takes: &[
                    PLAYER,
                    field("item", Kind::Item, "What to give."),
                    field("count", Kind::Count, "How many, 1 or more."),
                    DATA_GIVEN,
                    LINES,
                    BAR,
                ],
            },
            Command {
                name: "take",
                doc: "Takes items from a player, worn tools first: all of the count, or none. \
                      Stacks with data are left alone.",
                takes: &[
                    PLAYER,
                    field("item", Kind::Item, "What to take."),
                    field("count", Kind::Count, "How many, 1 or more."),
                ],
            },
            Command {
                name: "take_slot",
                doc: "Takes items from the stack in a slot, whatever it carries: all of the \
                      count, or none.",
                takes: &[
                    PLAYER,
                    SLOT,
                    field("count", Kind::Count, "How many, 1 or more."),
                ],
            },
            Command {
                name: "set_data",
                doc: DATA_WRITE,
                takes: &[PLAYER, SLOT, DATA_SET],
            },
            Command {
                name: "improve",
                doc: IMPROVE,
                takes: &[PLAYER, SLOT, IMPROVEMENT, LEVEL],
            },
            Command {
                name: "mend",
                doc: MEND,
                takes: &[PLAYER, SLOT, USES],
            },
            Command {
                name: "craft",
                doc: CRAFT,
                takes: &[PLAYER, RECIPE, TIMES],
            },
            Command {
                name: "set_label",
                doc: LABEL_WRITE,
                takes: &[PLAYER, SLOT, LINES, BAR],
            },
            Command {
                name: "put_inside",
                doc: PUT_INSIDE,
                takes: &[
                    PLAYER,
                    HOLDER,
                    FROM_SLOT,
                    field("count", Kind::Count, "How many."),
                ],
            },
            Command {
                name: "take_inside",
                doc: TAKE_INSIDE,
                takes: &[
                    PLAYER,
                    HOLDER,
                    INNER_SLOT,
                    field("count", Kind::Count, "How many."),
                ],
            },
            Command {
                name: "refuse",
                doc: "Refuses what a player is about to do, the whole of its action: from `on_crafting`, \
                      `on_wearing`, `on_taking_off`, `on_drawing` or `on_releasing` alone. The other scripts \
                      are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player, 256 bytes at most; nothing is said when empty.",
                )],
            },
            Command {
                name: "give_more",
                doc: "Has the block or the creature give so many more of an item, new: from \
                      `on_block_gives` or `on_creature_gives` alone. Scripts bring what one gives to \
                      16 stacks at most, those with data or a tooltip included: these are in no \
                      `event.gives`, and `give_less` leaves them. Refused when a stack would carry \
                      more data than it may, or the pack writes more of it than a tick lets it.",
                takes: &[
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many, 1 or more."),
                    DATA_GIVEN,
                    LINES,
                    BAR,
                ],
            },
            Command {
                name: "give_less",
                doc: "Has the block or the creature give so many fewer of an item, none when it \
                      gives no more than that: from `on_block_gives` or `on_creature_gives` alone.",
                takes: &[
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many, 1 or more."),
                ],
            },
        ],
    },
    Module {
        name: "containers",
        doc: "The stacks a block with a `container` component holds; they belong to its cell. \
              They are read from the world when asked: `load` a cell, then what is below \
              answers for it from `on_loaded`, until its chunk leaves memory. Nothing answers \
              while an edit is decided.",
        experimental: false,
        events: &[
            Event {
                name: "loaded",
                doc: "The stacks of a cell this script asked for are read.",
                fields: &[AT],
            },
            Event {
                name: "putting",
                doc: "A player is about to put items in a slot of a container: asked before, so that \
                      `containers.refuse` keeps them out. Heard once a slot, moves within \
                      the container included.",
                fields: &[
                    PLAYER,
                    AT,
                    field("item", Kind::Item, "What would go there."),
                    field("count", Kind::Count, "How many."),
                    field(
                        "slot",
                        Kind::Count,
                        "The slot, from 1, among those the block's screen shows.",
                    ),
                ],
            },
            Event {
                name: "taking",
                doc: "A player is about to take items out of a slot of a container, asked as \
                      `on_putting`.",
                fields: &[
                    PLAYER,
                    AT,
                    field("item", Kind::Item, "What would leave it."),
                    field("count", Kind::Count, "How many."),
                    field(
                        "slot",
                        Kind::Count,
                        "The slot, from 1, among those the block's screen shows.",
                    ),
                ],
            },
            Event {
                name: "put",
                doc: "A player put items in a container. Heard once for each item, after it \
                      is done; moving stacks about inside is not heard.",
                fields: &[
                    PLAYER,
                    AT,
                    field("item", Kind::Item, "What was put there."),
                    field("count", Kind::Count, "How many."),
                ],
            },
            Event {
                name: "taken",
                doc: "A player took items out of a container, heard as `on_put`.",
                fields: &[
                    PLAYER,
                    AT,
                    field("item", Kind::Item, "What was taken."),
                    field("count", Kind::Count, "How many."),
                ],
            },
        ],
        reads: &[
            Read {
                name: "count",
                doc: "How many of an item a container holds; nothing where there is none, or \
                      its stacks are not read.",
                takes: &[AT, field("item", Kind::Item, "The item.")],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "space",
                doc: "How many more of an item it takes; nothing as `count`, or for no item.",
                takes: &[AT, field("item", Kind::Item, "The item.")],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "slot",
                doc: "What a slot holds, among those the block's screen shows; nothing for an \
                      empty one, or as `count`.",
                takes: &[AT, field("slot", Kind::Count, "The slot, from 1.")],
                gives: Type::Optional(Kind::Stack),
            },
            Read {
                name: "inside",
                doc: INSIDE,
                takes: &[AT, HOLDER],
                gives: Type::List(Kind::InnerStack),
            },
            Read {
                name: "data",
                doc: "What this mod keeps on the stack in a slot; nothing for none, or as \
                      `count`. After `set_data` in the same handler, what was set.",
                takes: &[AT, SLOT],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "improvements",
                doc: IMPROVEMENTS,
                takes: &[AT, SLOT],
                gives: Type::List(Kind::Improvement),
            },
            Read {
                name: "items",
                doc: "The items it holds, each named once; none as `count` gives nothing.",
                takes: &[AT],
                gives: Type::List(Kind::Item),
            },
        ],
        commands: &[
            Command {
                name: "load",
                doc: "Asks for the stacks of a cell: `on_loaded` follows, or \
                      `server.on_refused`.",
                takes: &[AT],
            },
            Command {
                name: "give",
                doc: "Puts new items in a container: all of the count, or none.",
                takes: &[
                    AT,
                    field("item", Kind::Item, "What to put there."),
                    field("count", Kind::Count, "1 to 65535."),
                    DATA_GIVEN,
                    LINES,
                    BAR,
                ],
            },
            Command {
                name: "take",
                doc: "Takes items out of a container, worn tools first: all of the count, or \
                      none. Stacks with data are left alone.",
                takes: &[
                    AT,
                    field("item", Kind::Item, "What to take."),
                    field("count", Kind::Count, "1 to 65535."),
                ],
            },
            Command {
                name: "take_slot",
                doc: "Takes items from the stack in a slot, whatever it carries: all of the \
                      count, or none.",
                takes: &[AT, SLOT, field("count", Kind::Count, "1 to 65535.")],
            },
            Command {
                name: "set_data",
                doc: DATA_WRITE,
                takes: &[AT, SLOT, DATA_SET],
            },
            Command {
                name: "improve",
                doc: IMPROVE,
                takes: &[AT, SLOT, IMPROVEMENT, LEVEL],
            },
            Command {
                name: "mend",
                doc: MEND,
                takes: &[AT, SLOT, USES],
            },
            Command {
                name: "craft",
                doc: CRAFT,
                takes: &[AT, RECIPE, TIMES],
            },
            Command {
                name: "set_label",
                doc: LABEL_WRITE,
                takes: &[AT, SLOT, LINES, BAR],
            },
            Command {
                name: "put_inside",
                doc: PUT_INSIDE,
                takes: &[
                    AT,
                    HOLDER,
                    FROM_SLOT,
                    field("count", Kind::Count, "1 to 65535."),
                ],
            },
            Command {
                name: "take_inside",
                doc: TAKE_INSIDE,
                takes: &[
                    AT,
                    HOLDER,
                    INNER_SLOT,
                    field("count", Kind::Count, "1 to 65535."),
                ],
            },
            Command {
                name: "deposit",
                doc: "Moves items from a player into a container, all of the count or none. \
                      Use this rather than `items.take` and `give`, which would make a worn \
                      tool new.",
                takes: &[
                    PLAYER,
                    AT,
                    field("item", Kind::Item, "What to move."),
                    field("count", Kind::Count, "1 to 65535."),
                ],
            },
            Command {
                name: "withdraw",
                doc: "Moves items from a container to a player, as `deposit` the other way.",
                takes: &[
                    PLAYER,
                    AT,
                    field("item", Kind::Item, "What to move."),
                    field("count", Kind::Count, "1 to 65535."),
                ],
            },
            Command {
                name: "refuse",
                doc: "Refuses what a player is about to do, the whole of its action: from \
                      `on_putting` or `on_taking` alone. The other scripts are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player, 256 bytes at most; nothing is said when empty.",
                )],
            },
        ],
    },
    Module {
        name: "fluids",
        doc: "The fluids that blocks with a `reservoir` component keep, in thousandths of a \
              source: 1000 is what a source that lies in the world comes to. A block keeps one \
              fluid at a time, named by its block without a state, `ns:block`. What a script asks \
              passes by no side of the block. Nothing answers while an edit is decided.",
        experimental: false,
        events: &[],
        reads: &[
            Read {
                name: "held",
                doc: "Which fluid the block of a cell keeps; nothing for an empty one, or one that keeps \
                      none.",
                takes: &[AT],
                gives: Type::Optional(Kind::Block),
            },
            Read {
                name: "amount",
                doc: "How much it keeps, 0 for an empty one; nothing where no block keeps a fluid.",
                takes: &[AT],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "capacity",
                doc: "The most it keeps, nothing as `amount`.",
                takes: &[AT],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "space",
                doc: "How much more of a fluid it takes: 0 for one it does not accept, or while it keeps \
                      another; nothing as `amount`, or for no fluid.",
                takes: &[AT, FLUID],
                gives: Type::Optional(Kind::Count),
            },
        ],
        commands: &[
            Command {
                name: "put",
                doc: "Puts some of a fluid in a block: all of the amount, or none.",
                takes: &[AT, FLUID, FLUID_AMOUNT],
            },
            Command {
                name: "take",
                doc: "Takes some of a fluid out of a block: all of the amount, or none.",
                takes: &[AT, FLUID, FLUID_AMOUNT],
            },
            Command {
                name: "move",
                doc: "Moves some of what a block keeps into another, wherever the two are: all of the \
                      amount, or none.",
                takes: &[
                    field("at", Kind::Pos, "The cell of the one it leaves."),
                    field("to", Kind::Pos, "The cell of the one it goes to."),
                    FLUID_AMOUNT,
                ],
            },
        ],
    },
    Module {
        name: "recipes",
        doc: "What is made of what, as the packs say (`crafting/recipes/<name>.ron`).",
        experimental: false,
        events: &[],
        reads: &[
            Read {
                name: "get",
                doc: "A recipe, nothing for a name that is none.",
                takes: &[RECIPE],
                gives: Type::Optional(Kind::Recipe),
            },
            Read {
                name: "giving",
                doc: "The recipes that give an item, 64 at most, in name order.",
                takes: &[field("item", Kind::Item, "What is given."), AFTER_NAME],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "taking",
                doc: "The recipes that take an item, 64 at most, in name order.",
                takes: &[field("item", Kind::Item, "What is taken."), AFTER_NAME],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "at",
                doc: "The recipes made at a kind of place, 64 at most, in name order.",
                takes: &[
                    field("kind", Kind::Text, "The kind, `pack:name`."),
                    AFTER_NAME,
                ],
                gives: Type::List(Kind::Text),
            },
        ],
        commands: &[],
    },
    Module {
        name: "loot",
        doc: "The tables of what is given at random (`crafting/loot/<name>.ron`), as they are once the packs \
              changed them. What the file of a block says in its own `drops` is none of them.",
        experimental: false,
        events: &[],
        reads: &[
            Read {
                name: "all",
                doc: "Every table there is, 64 at most, in name order.",
                takes: &[AFTER_NAME],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "in_group",
                doc: "The tables of a group, 64 at most, in name order: none for a name that is no group.",
                takes: &[
                    field(
                        "group",
                        Kind::Text,
                        "The group, a file of `tags/loot/`, `pack:name`, without a `#`.",
                    ),
                    AFTER_NAME,
                ],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "entries",
                doc: "What a table says, 64 entries at most, in the order they are read, fewer when they have many \
                      `choices`: nothing for a name that is no table, an empty list for one that gives nothing or \
                      past its end. Counts as 8 questions.",
                takes: &[
                    TABLE,
                    Field {
                        name: "after",
                        of: Type::Optional(Kind::Count),
                        doc: "Those after this many: as many as were given before, until none comes.",
                    },
                ],
                gives: Type::OptionalList(Kind::LootEntry),
            },
            Read {
                name: "draw",
                doc: "What comes out of a table this time, each item once: nothing for a name that is no table, an \
                      empty list when nothing came. It is only drawn: nobody is given anything until the script gives it, \
                      and two draws are two chances. No block goes and nobody breaks one: what an entry asks \
                      of a block's state is not so, the block `itself` is nothing, and the way it goes is `changed`. \
                      What improves a tool has nothing give more. Counts as 8 questions, and as steps for each \
                      entry it looks at: past those of an event, the script is stopped as one that ran too long.",
                takes: &[
                    TABLE,
                    Field {
                        name: "at",
                        of: Type::Optional(Kind::Pos),
                        doc: "The cell whose biomes the entries ask about, loaded or not; without it, those that \
                              ask for a biome do not give.",
                    },
                    Field {
                        name: "tool",
                        of: Type::Optional(Kind::Item),
                        doc: "The tool that the entries ask about, as if in hand; without it, none is.",
                    },
                ],
                gives: Type::OptionalList(Kind::LootDrawn),
            },
        ],
        commands: &[],
    },
    Module {
        name: "improvements",
        doc: "What stacks may be improved by, as the packs say (`rules/improvements/<name>.ron`). What one \
              carries is `items.improvements` and `containers.improvements`.",
        experimental: false,
        events: &[],
        reads: &[
            Read {
                name: "all",
                doc: "Every improvement there is, 64 at most, in name order.",
                takes: &[AFTER_NAME],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "fitting",
                doc: "Those that may be on an item, 64 at most, in name order. What a stack of it carries may \
                      still exclude one, and it carries 16 at most.",
                takes: &[OF_ITEM, AFTER_NAME],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "levels",
                doc: "The highest level of an improvement, 1 or more; nothing for a name that is none.",
                takes: &[IMPROVEMENT],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "excludes",
                doc: "Whether two improvements are never on one stack together; false for a name that is none.",
                takes: &[
                    IMPROVEMENT,
                    field("other", Kind::Text, "The other, `pack:name`."),
                ],
                gives: Type::One(Kind::Flag),
            },
        ],
        commands: &[],
    },
    Module {
        name: "ground",
        doc: "The stacks that lie in the world. Each has an `id`, good while it lies there and \
              never to be kept: once the server restarts it may name another. Nothing answers \
              while an action is decided, but for `on_picking_up`.",
        experimental: false,
        events: &[
            Event {
                name: "picking_up",
                doc: "A player walks over a stack and is about to pick up what of it has room: asked \
                      before, so that `ground.refuse` leaves it there, for others too. Of the players \
                      only that one is read; `ground.stack` and `ground.data` read the stack. One \
                      refused is asked about again 2 seconds later while the player stays on it, and \
                      the reason is said the first time alone. Past 64 of these questions in a tick, \
                      the others wait for the next one. Not asked for what a script gives, nor of a \
                      block that gathers stacks: `ground.set_gathered` has it leave one there.",
                fields: &[
                    PLAYER,
                    field("id", Kind::Count, "The stack, as `ground.data` takes it."),
                    field("at", Kind::Pos, "The cell it lies in."),
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many would be picked up."),
                ],
            },
            Event {
                name: "throwing",
                doc: "A player is about to throw items, out of what it carries or of a container: \
                      asked before, so that `ground.refuse` leaves them where they are. Asked too of \
                      what a grid that closes has no room to give back: refused, it stays in the grid, \
                      comes back once there is room, and is asked about again every 2 seconds, the \
                      reason said the first time alone. Of the players only that one is read then. Not \
                      asked for what a death leaves.",
                fields: &[
                    PLAYER,
                    Field {
                        name: "from_slot",
                        of: Type::Optional(Kind::Count),
                        doc: "The slot of the player's inventory they come from, as `items.data` \
                              takes it; nothing when they come from a container.",
                    },
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many would be thrown."),
                ],
            },
            Event {
                name: "picked_up",
                doc: "A player picked up a stack that lay in the world, or a part of it when all of it had no room. \
                      The same items may be thrown and picked up again and again: to know what a player \
                      has, ask `items.count`; to count what they gather, look at `source`.",
                fields: &[
                    PLAYER,
                    field(
                        "id",
                        Kind::Count,
                        "The stack that lay there. While a part of it does, `ground.stack` finds it.",
                    ),
                    field("at", Kind::Pos, "The cell it lay in."),
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many were picked up."),
                    Field {
                        name: "source",
                        of: Type::Optional(Kind::Text),
                        doc: "Where the stack came from: `block` (given by one that went, one a player had \
                              placed too, or by one that was worked or changed and stays), `creature` (left by one that died), `player` (thrown), `container` \
                              (it was in one that went) or `script`. Nothing when that is not sure: two \
                              stacks of different sources that joined, one that lay there before the server \
                              started or its chunk was loaded, what a dead player or a closing grid leaves, \
                              what a block throws.",
                    },
                ],
            },
            Event {
                name: "thrown",
                doc: "A player threw items, out of what it carries or of a container. Not \
                      heard for what a death or a grid that closes leaves.",
                fields: &[
                    PLAYER,
                    field(
                        "id",
                        Kind::Count,
                        "The stack that lies there now, which `ground.stack` finds while it does. Its number goes when it joins another like it.",
                    ),
                    field("at", Kind::Pos, "The cell it left from."),
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many were thrown."),
                ],
            },
        ],
        reads: &[
            Read {
                name: "stack",
                doc: "The stack an id names, nothing once it is gone.",
                takes: &[ID],
                gives: Type::Optional(Kind::GroundStack),
            },
            Read {
                name: "stacks",
                doc: "The stacks whose middle is in the cells from one corner to the other, 16 \
                      cells a side at most: 64 at most, by id.",
                takes: &[
                    field("from_corner", Kind::Pos, "One corner of the box."),
                    field("to_corner", Kind::Pos, "The other one."),
                    Field {
                        name: "after",
                        of: Type::Optional(Kind::Count),
                        doc: "Those after this id alone: the last of those given before.",
                    },
                ],
                gives: Type::List(Kind::GroundStack),
            },
            Read {
                name: "data",
                doc: "What this mod keeps on a stack that lies there, nothing for none. A table \
                      is a copy.",
                takes: &[ID],
                gives: Type::Optional(Kind::Value),
            },
        ],
        commands: &[
            Command {
                name: "refuse",
                doc: "Refuses what a player is about to do: from `on_picking_up` or `on_throwing` \
                      alone. The other scripts are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player, 256 bytes at most; nothing is said when empty.",
                )],
            },
            Command {
                name: "drop",
                doc: "Makes items that lie in a cell: all of the count, or none.",
                takes: &[
                    AT,
                    field("item", Kind::Item, "What to make."),
                    HOW_MANY,
                    DATA_GIVEN,
                    LINES,
                    BAR,
                ],
            },
            Command {
                name: "take",
                doc: "Destroys items of a stack that lies there: all of the count, or none. A \
                      stack with stacks inside is left alone.",
                takes: &[ID, HOW_MANY],
            },
            Command {
                name: "store",
                doc: "Puts items of a stack that lies there into a container, with what is on \
                      them: all of the count, or none.",
                takes: &[ID, AT, HOW_MANY],
            },
            Command {
                name: "give",
                doc: "Puts items of a stack that lies there into a player's inventory, with what \
                      is on them: all of the count, or none.",
                takes: &[ID, PLAYER, HOW_MANY],
            },
            Command {
                name: "set_gathered",
                doc: "Has the blocks that gather what lies leave a stack there, or pick it up again, whatever the \
                      file of its item says (`gathered` of `lies`). Players pick it up all the same: \
                      `on_picking_up` refuses them. Kept with the world while it lies there, and gone once it is \
                      picked up: said again of one thrown again, as `on_thrown` tells of it. It joins no stack of \
                      which this was not said.",
                takes: &[
                    ID,
                    field("gathered", Kind::Flag, "Whether these blocks pick it up."),
                ],
            },
            Command {
                name: "eject_container",
                doc: "Puts items of a container's slot on the ground, with what is on them: all \
                      of the count, or none.",
                takes: &[
                    AT,
                    SLOT,
                    HOW_MANY,
                    field("to", Kind::Pos, "The cell they lie in."),
                ],
            },
            Command {
                name: "eject_player",
                doc: "Puts items of a slot of a player's inventory on the ground, with what is on \
                      them: all of the count, or none.",
                takes: &[
                    PLAYER,
                    SLOT,
                    HOW_MANY,
                    field("to", Kind::Pos, "The cell they lie in."),
                ],
            },
        ],
    },
    Module {
        name: "storage",
        doc: "What a mod keeps: saved with the world, the same for every script of its pack and \
              seen by no other. Its changes are made at once, and kept only if every handler of \
              the event ends well. A pack whose `pack.ron` raises `data_version` hears \
              `on_upgrade` before anything else; one older than its world's data runs no script.",
        experimental: false,
        events: &[Event {
            name: "upgrade",
            doc: "The data was kept by an older `data_version` of the pack: brought to this one \
                  by one handler, in one script, whose writes and the new version are saved \
                  together or not at all. It has far more steps, questions and written bytes than \
                  an ordinary event.",
            fields: &[
                field(
                    "was",
                    Kind::Count,
                    "The version of the data, 0 for none said, a new world's too.",
                ),
                field("version", Kind::Count, "The pack's `data_version`."),
            ],
        }],
        reads: &[
            Read {
                name: "get",
                doc: "What is kept under a key, nothing for one never set. A table is a copy.",
                takes: &[field("key", Kind::Key, "1 to 256 bytes of text.")],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "set",
                doc: "Keeps a value under a key, `nil` to forget it. `false` when there is no \
                      room left for it, nothing then being changed.",
                takes: &[
                    field("key", Kind::Key, "1 to 256 bytes of text."),
                    Field {
                        name: "value",
                        of: Type::Optional(Kind::Value),
                        doc: "Numbers, strings, booleans and tables of them.",
                    },
                ],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "keys",
                doc: "The keys that begin with a text, in byte order, 256 at a time.",
                takes: &[
                    field(
                        "prefix",
                        Kind::Text,
                        "What they begin with, 256 bytes at most.",
                    ),
                    Field {
                        name: "after",
                        of: Type::Optional(Kind::Key),
                        doc: "Those after this one alone: the last of those given before.",
                    },
                ],
                gives: Type::List(Kind::Key),
            },
        ],
        commands: &[],
    },
    Module {
        name: "particles",
        doc: "Effects seen around a place.",
        experimental: false,
        events: &[],
        reads: &[],
        commands: &[Command {
            name: "emit",
            doc: "Starts an effect for the players near.",
            takes: &[field("effect", Kind::Effect, "What to start."), AT],
        }],
    },
    Module {
        name: "sounds",
        doc: "Sounds heard around a place.",
        experimental: false,
        events: &[],
        reads: &[],
        commands: &[Command {
            name: "play",
            doc: "Starts a sound for the players near; a player whose packs lack it hears nothing.",
            takes: &[
                field("sound", Kind::Sound, "What to play, `pack:name`."),
                AT,
            ],
        }],
    },
    Module {
        name: "time",
        doc: "The world's own time, and the hour of its sky.",
        experimental: false,
        events: &[Event {
            name: "part",
            doc: "A part of the day began in the main realm (the sky's `day.parts`), by time passing or by \
                  `/time`. Not heard as the server starts, nor for what a script set.",
            fields: &[field(
                "part",
                Kind::Text,
                "Its name in the sky's file, `night` for instance.",
            )],
        }],
        reads: &[
            Read {
                name: "now",
                doc: "Seconds the world has run for: it stands still while the server is down.",
                takes: &[],
                gives: Type::One(Kind::Count),
            },
            Read {
                name: "hour",
                doc: "The hour of the sky, from 0 to under 24: 18.5 is half past six in the \
                      evening. 12 under a sky without a day, and in a realm that is not open.",
                takes: &[REALM],
                gives: Type::One(Kind::Amount),
            },
            Read {
                name: "day",
                doc: "The day of the world, from 1.",
                takes: &[REALM],
                gives: Type::One(Kind::Count),
            },
        ],
        commands: &[
            Command {
                name: "set",
                doc: "Moves the sky forward to the next such hour: the number of the day never \
                      falls. Refused under a sky without a day. What grows, and `time.now`, \
                      are not touched. A realm whose hour is set goes on by itself from there, \
                      where it followed the main one.",
                takes: &[field("hour", Kind::Amount, "From 0 to under 24."), REALM],
            },
            Command {
                name: "set_rate",
                doc: "Makes the hours pass faster or slower than the sky's file says, until \
                      asked otherwise. Refused under a sky without a day.",
                takes: &[
                    field(
                        "times",
                        Kind::Amount,
                        "1 is as the file says, 0 stops the sky, 100 at most.",
                    ),
                    REALM,
                ],
            },
        ],
    },
    Module {
        name: "weather",
        doc: "The weather of the sky (`weathers/<name>.ron`), the same everywhere in a realm. That of the main one is the \
              others' too, until theirs is set.",
        experimental: false,
        events: &[Event {
            name: "changed",
            doc: "Another weather is there, in the main realm, by itself or by `/weather`. Not heard as the server \
                  starts, nor for what a script set.",
            fields: &[field("weather", Kind::Weather, "What the weather is now.")],
        }],
        reads: &[
            Read {
                name: "current",
                doc: "The weather there is, nothing under a sky without one.",
                takes: &[REALM],
                gives: Type::Optional(Kind::Weather),
            },
            Read {
                name: "left",
                doc: "Seconds before that weather ends, nothing when it holds until asked \
                      otherwise.",
                takes: &[REALM],
                gives: Type::Optional(Kind::Seconds),
            },
        ],
        commands: &[
            Command {
                name: "set",
                doc: "Chooses the weather. Refused under a sky without one, or once too many \
                      were chosen in the last days.",
                takes: &[
                    field("weather", Kind::Weather, "Its whole name, `pack:name`."),
                    Field {
                        name: "seconds",
                        of: Type::Optional(Kind::Seconds),
                        doc: "How long it holds, a week at most; until asked otherwise when \
                              left out.",
                    },
                    REALM,
                ],
            },
            Command {
                name: "free",
                doc: "Lets the weather go on by itself again.",
                takes: &[REALM],
            },
        ],
    },
    Module {
        name: "timers",
        doc: "A script's own timers, saved with the world. They count the world's time: none \
              runs while the server is down.",
        experimental: false,
        events: &[Event {
            name: "fired",
            doc: "A timer of this script is due, heard once. It is gone as the handler runs.",
            fields: &[
                field("name", Kind::Key, "The name it was started under."),
                Field {
                    name: "value",
                    of: Type::Optional(Kind::Value),
                    doc: "What it was started with.",
                },
            ],
        }],
        reads: &[
            Read {
                name: "start",
                doc: "Starts a timer, or starts it again. It is due in that many seconds, never \
                      within the tick that starts it. `false` when the script has as many as it \
                      may, or the value is larger than a timer carries (1 KiB).",
                takes: &[
                    field("name", Kind::Key, "Its name."),
                    field("seconds", Kind::Seconds, "How long it waits, 0 or more."),
                    Field {
                        name: "value",
                        of: Type::Optional(Kind::Value),
                        doc: "What it gives back when due.",
                    },
                ],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "stop",
                doc: "Stops a timer. `false` when there was none of that name.",
                takes: &[field("name", Kind::Key, "Its name.")],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "left",
                doc: "Seconds before a timer is due, nothing if there is none of that name.",
                takes: &[field("name", Kind::Key, "Its name.")],
                gives: Type::Optional(Kind::Seconds),
            },
        ],
        commands: &[],
    },
    Module {
        name: "areas",
        doc: "Areas where only the listed players may break or place. The server keeps and applies \
              them: a script that fails opens none. Each pack has its own, saved with the world.",
        experimental: false,
        events: &[],
        reads: &[],
        commands: &[
            Command {
                name: "protect",
                doc: "Protects the box between two cells, under a name of the pack, in place of \
                      any there. What the world does on its own (a fall, a flow, a push) and what \
                      a script sets are not kept out.",
                takes: &[
                    field("name", Kind::Key, "Its name."),
                    field("first", Kind::Pos, "A corner."),
                    field("second", Kind::Pos, "The opposite corner."),
                    Field {
                        name: "allowed",
                        of: Type::List(Kind::Player),
                        doc: "Who may act inside, 64 players at most.",
                    },
                    field(
                        "usable",
                        Kind::Flag,
                        "Whether anyone may use what is there.",
                    ),
                    field(
                        "harmless",
                        Kind::Flag,
                        "Whether nothing harms who is inside, listed or not.",
                    ),
                ],
            },
            Command {
                name: "release",
                doc: "Ends the protection of that name.",
                takes: &[field("name", Kind::Key, "Its name.")],
            },
        ],
    },
    Module {
        name: "screens",
        doc: "The screens of the packs (`screens/<name>.ron`), shown to a player: what each \
              holds is in its files, a script says which one opens and what its values are.",
        experimental: false,
        events: &[
            Event {
                name: "pressed",
                doc: "A player pressed what asks the server for one of the screen's actions. One of `confirms` can be \
                      pressed again only once every value it is `of` is set again, even to the same.",
                fields: &[
                    PLAYER,
                    SCREEN,
                    field(
                        "action",
                        Kind::Text,
                        "The action's name in the screen's file.",
                    ),
                    Field {
                        name: "inputs",
                        of: Type::Optional(Kind::Value),
                        doc: "What each input held as it was pressed, by name; nothing for a screen \
                              without any.",
                    },
                ],
            },
            Event {
                name: "closed",
                doc: "A player closed a screen. Not heard for one a script closed or replaced, \
                      nor for one who left.",
                fields: &[PLAYER, SCREEN],
            },
            Event {
                name: "entered",
                doc: "A player gave an input of a screen another value, which the server took. Not heard \
                      for one a script set. It may have given another since: what is told in answer, a price for \
                      instance, goes by `input`.",
                fields: &[
                    PLAYER,
                    SCREEN,
                    INPUT,
                    Field {
                        name: "value",
                        of: Type::Optional(Kind::Value),
                        doc: "What it holds now, as its kind is: the key of the option, for a choice; the `id` of the \
                              row, for a row, nothing for none.",
                    },
                ],
            },
        ],
        reads: &[
            Read {
                name: "shown",
                doc: "The screen a player has open, nothing when it has none.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Text),
            },
            Read {
                name: "input",
                doc: "What an input of the open screen holds, as `on_entered` tells it; nothing if the \
                      player does not have that screen open, or for a row while none is chosen: one that went \
                      is chosen no more.",
                takes: &[PLAYER, SCREEN, INPUT],
                gives: Type::Optional(Kind::Value),
            },
        ],
        commands: &[
            Command {
                name: "open",
                doc: "Opens a screen for a player, in place of the one it has open.",
                takes: &[PLAYER, SCREEN],
            },
            Command {
                name: "close",
                doc: "Closes that screen, if it is the one the player has open.",
                takes: &[PLAYER, SCREEN],
            },
            Command {
                name: "set_number",
                doc: "Sets a number of the open screen, within the bounds of its file.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    field("number", Kind::Number, "The number."),
                ],
            },
            Command {
                name: "set_flag",
                doc: "Sets a yes or no of the open screen.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    field("flag", Kind::Flag, "Yes or no."),
                ],
            },
            Command {
                name: "set_text",
                doc: "Sets a text of the open screen, no longer than its file says.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    field("text", Kind::Text, "The text."),
                ],
            },
            Command {
                name: "set_item",
                doc: "Shows an item in the open screen: a picture, no stack of anyone's.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What to show, nothing to empty it.",
                    },
                    field("count", Kind::Count, "How many, 1 or more."),
                ],
            },
            Command {
                name: "set_input",
                doc: "Sets an input of the open screen, also to an option refused to the player. As after a choice of the \
                      player, an action that commits to it waits for its values: set them after it.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    INPUT,
                    Field {
                        name: "value",
                        of: Type::Optional(Kind::Value),
                        doc: "What it is to hold, as its kind is: the key of an option, for a choice; the `id` of a row \
                              of the list the player looks at, for a row, `nil` for none.",
                    },
                ],
            },
            Command {
                name: "refuse_option",
                doc: "Refuses the player an option of the open screen, from now on. If it is the one made it \
                      stays made, but no action that commits to it can be pressed.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    INPUT,
                    OPTION,
                    field(
                        "reason",
                        Kind::Text,
                        "Why, one of the `reasons` of the input in the screen's file.",
                    ),
                ],
            },
            Command {
                name: "allow_option",
                doc: "Allows an option of the open screen again.",
                takes: &[PLAYER, SCREEN, INPUT, OPTION],
            },
            Command {
                name: "show_list",
                doc: "Shows the rows of a source of `lists` in a list of the open screen, until it is closed or that list is \
                      shown another. Refused for a player the source is not for, and for a source of another list.",
                takes: &[PLAYER, SCREEN, LIST, SOURCE],
            },
        ],
    },
    Module {
        name: "displays",
        doc: "What scripts write over the game of a player, a quest or a score: the values of a \
              screen (`screens/<name>.ron`) that has nothing else, drawn by the displays that \
              say `shows` (`assets/ui/hud/<name>.ron`). Nothing is asked of the player there. \
              None of it is saved, and a reload of the scripts hides them all: show it again as \
              the player joins.",
        experimental: false,
        events: &[],
        reads: &[],
        commands: &[
            Command {
                name: "show",
                doc: "Shows a display to a player, 16 at most at once, with nothing written \
                      until its values are given. One that is shown stays as it is.",
                takes: &[PLAYER, SCREEN],
            },
            Command {
                name: "hide",
                doc: "Hides a display and forgets what it says; nothing when it is not shown.",
                takes: &[PLAYER, SCREEN],
            },
            Command {
                name: "set_number",
                doc: "Sets a number of a display that is shown, within the bounds of its file. \
                      The player is told once a tick at most, and only when it differs.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    field("number", Kind::Number, "The number."),
                ],
            },
            Command {
                name: "set_flag",
                doc: "Sets a yes or no of a display that is shown.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    field("flag", Kind::Flag, "Yes or no."),
                ],
            },
            Command {
                name: "set_text",
                doc: "Sets a text of a display that is shown, no longer than its file says. It \
                      is written as it is, never looked up in the language files.",
                takes: &[
                    PLAYER,
                    SCREEN,
                    VALUE,
                    field("text", Kind::Text, "The text."),
                ],
            },
        ],
    },
    Module {
        name: "lists",
        doc: "What the lists of the screens show: a *source* is rows under a name, filled once for all who look. A mod has \
              its own, 1024 at most, of 100000 rows and 8 MiB in all. They are not saved, and a reload of the scripts drops them: keep in \
              `storage` what they are made of, and fill one before it is shown if this script did not yet.",
        experimental: false,
        events: &[],
        reads: &[],
        commands: &[
            Command {
                name: "create",
                doc: "Makes an empty source for a list of a screen, in place of one of that name: whoever looked at that one \
                      is left with an empty list, until it is shown another.",
                takes: &[
                    SOURCE,
                    SCREEN,
                    LIST,
                    Field {
                        name: "players",
                        of: Type::OptionalList(Kind::Player),
                        doc: "Whom it is for, 1024 at most: it can be shown to nobody else. For everyone when left out; an \
                              empty table is for nobody yet.",
                    },
                ],
            },
            Command {
                name: "allow",
                doc: "Has a source be for one more player. Refused for a source for everyone.",
                takes: &[SOURCE, PLAYER],
            },
            Command {
                name: "forbid",
                doc: "Has a source no longer be for a player, whose list is empty at once if it shows it. Refused for a \
                      source for everyone.",
                takes: &[SOURCE, PLAYER],
            },
            Command {
                name: "set",
                doc: "Adds rows after those there are, or puts them in the place of those of the same `id`: all of them, or \
                      none if one is refused. Whoever looks is told what changed. A source has 5000 rows and 1 MiB at most; \
                      a mod sets and removes 1000 rows a tick at most, in all.",
                takes: &[
                    SOURCE,
                    field(
                        "rows",
                        Kind::Rows,
                        "A table of rows, 16 KiB at most, about 150 of them, and what one event asks is 64 KiB at most: \
                         fill a long list in several events, with `timers`. Each row is `{ id = \"..\", column = value }` with \
                         every column of the list, an item by its name, or left out to show none. `refused` is why nobody \
                         may choose it, one of the `reasons` of the list; `false` as if left out.",
                    ),
                ],
            },
            Command {
                name: "remove",
                doc: "Takes rows away: who had chosen one has chosen none. An `id` that is not there is nothing.",
                takes: &[
                    SOURCE,
                    Field {
                        name: "ids",
                        of: Type::List(Kind::Text),
                        doc: "The `id` of each, 1000 at most.",
                    },
                ],
            },
            Command {
                name: "drop",
                doc: "Ends a source: the lists that show it are empty.",
                takes: &[SOURCE],
            },
        ],
    },
    Module {
        name: "gauges",
        doc: "What measures a player (`rules/gauges/<name>.ron`): each pack says which there are. \
              Values are in the units the gauge's file writes, to a thousandth.",
        experimental: false,
        events: &[Event {
            name: "reached",
            doc: "A gauge of a player reached its lowest or its highest value. Several of one tick \
                  for one gauge are told once, with the last value. Nothing tells each move.",
            fields: &[
                PLAYER,
                GAUGE,
                field("value", Kind::Amount, "What it holds now."),
            ],
        }],
        reads: &[
            Read {
                name: "get",
                doc: "What a player has of a gauge now, nothing for one who left or a gauge of no \
                      pack.",
                takes: &[PLAYER, GAUGE],
                gives: Type::Optional(Kind::Amount),
            },
            Read {
                name: "max",
                doc: "The highest value a player's gauge may hold, nothing for one who left or a \
                      gauge of no pack.",
                takes: &[PLAYER, GAUGE],
                gives: Type::Optional(Kind::Amount),
            },
        ],
        commands: &[
            Command {
                name: "add",
                doc: "Adds to a gauge of a player, or takes away under 0. It stays within the \
                      gauge's bounds, and what it does at its ends is done as ever. No harm is \
                      dealt by it: use `harms.deal` for that.",
                takes: &[
                    PLAYER,
                    GAUGE,
                    field(
                        "amount",
                        Kind::Amount,
                        "How much, a million at most either way.",
                    ),
                ],
            },
            Command {
                name: "set",
                doc: "Sets a gauge of a player, brought within the gauge's bounds.",
                takes: &[
                    PLAYER,
                    GAUGE,
                    field("value", Kind::Amount, "What it holds then."),
                ],
            },
        ],
    },
    Module {
        name: "statuses",
        doc: "What lasts on a player (`rules/statuses/<name>.ron`). A status is how a script changes a \
              player's speed: it never sets one itself. A status that a gauge gives (`gives`) is \
              undone at the next tick if a script gives or ends it.",
        experimental: false,
        events: &[
            Event {
                name: "started",
                doc: "A player has a status they did not have.",
                fields: &[PLAYER, STATUS],
            },
            Event {
                name: "ended",
                doc: "A player no longer has a status.",
                fields: &[
                    PLAYER,
                    STATUS,
                    field(
                        "why",
                        Kind::Text,
                        "`time` (it ran out), `taken` (a command took it), `fluid` or `death`.",
                    ),
                ],
            },
        ],
        reads: &[
            Read {
                name: "has",
                doc: "Whether a player has a status; `false` for one who left.",
                takes: &[PLAYER, STATUS],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "left",
                doc: "Seconds before a player's status ends, nothing for one they do not have or \
                      one that does not end.",
                takes: &[PLAYER, STATUS],
                gives: Type::Optional(Kind::Seconds),
            },
        ],
        commands: &[
            Command {
                name: "give",
                doc: "Gives a player a status, as its file says it is given again. Refused when \
                      that changes nothing.",
                takes: &[
                    PLAYER,
                    STATUS,
                    Field {
                        name: "seconds",
                        of: Type::Optional(Kind::Seconds),
                        doc: "How long it lasts, more than 0; as long as its file says without it.",
                    },
                ],
            },
            Command {
                name: "take",
                doc: "Takes a status off a player. Refused when they do not have it.",
                takes: &[PLAYER, STATUS],
            },
        ],
    },
    Module {
        name: "harms",
        doc: "What harms a player (`rules/harms/<name>.ron`). No handler is asked before a harm: a shield \
              is a status, a safe place an area.",
        experimental: false,
        events: &[
            Event {
                name: "dealt",
                doc: "A harm struck a player and took from them. What takes from a gauge as time \
                      passes is not one. Heard at the next tick.",
                fields: &[
                    PLAYER,
                    HARM,
                    field("amount", Kind::Amount, "What it took."),
                    field(
                        "source",
                        Kind::Text,
                        "`fall`, `block`, `fluid`, `status`, `command`, `script`, `item` or `player`, one struck by another.",
                    ),
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player whose blow it was, when it was one.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What that player struck with, nothing for an empty hand.",
                    },
                ],
            },
            Event {
                name: "died",
                doc: "A player died.",
                fields: &[
                    PLAYER,
                    Field {
                        name: "harm",
                        of: Type::Optional(Kind::Harm),
                        doc: "What killed them, when a kind of harm did.",
                    },
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player whose blow killed them, when one did.",
                    },
                ],
            },
            Event {
                name: "respawned",
                doc: "A player who died is back.",
                fields: &[PLAYER],
            },
        ],
        reads: &[],
        commands: &[Command {
            name: "deal",
            doc: "Harms a player, as a block would: what resists it takes less, and one who builds \
                  freely is spared.",
            takes: &[
                PLAYER,
                HARM,
                field(
                    "amount",
                    Kind::Amount,
                    "How much, more than 0 and a million at most.",
                ),
            ],
        }],
    },
    Module {
        name: "commands",
        doc: "What players type to a mod: `/name`, which everyone may run. A name the engine or \
              a script loaded before has already is left to it.",
        experimental: false,
        events: &[Event {
            name: "typed",
            doc: "A player typed one of the commands this script added.",
            fields: &[
                PLAYER,
                field("name", Kind::Text, "The command, without its `/`."),
                field("args", Kind::Text, "What follows it on the line, as typed."),
                field(
                    "admin",
                    Kind::Flag,
                    "Whether the player may run `/scripts`.",
                ),
            ],
        }],
        reads: &[Read {
            name: "add",
            doc: "Adds `/name`, 1 to 32 of a-z, 0-9, `_` and `-`, 16 a script at most. Called \
                  as the script loads.",
            takes: &[field("name", Kind::Text, "The command's name.")],
            gives: Type::One(Kind::Flag),
        }],
        commands: &[],
    },
    Module {
        name: "server",
        doc: "What the server answers a script.",
        experimental: false,
        events: &[Event {
            name: "refused",
            doc: "A command this script asked was not made.",
            fields: &[
                field("command", Kind::Text, "Its name, as `items.give`."),
                field("why", Kind::Text, "Why, in words."),
                Field {
                    name: "player",
                    of: Type::Optional(Kind::Player),
                    doc: "The player it named, if it named one.",
                },
                Field {
                    name: "at",
                    of: Type::Optional(Kind::Pos),
                    doc: "The cell it named, if it named one.",
                },
                Field {
                    name: "name",
                    of: Type::Optional(Kind::Text),
                    doc: "The block, item, fluid, effect, sound, emote, gauge, status or harm it named, if one.",
                },
                Field {
                    name: "count",
                    of: Type::Optional(Kind::Count),
                    doc: "How many it asked for, if it asked a number.",
                },
            ],
        }],
        reads: &[],
        commands: &[],
    },
    Module {
        name: "networks",
        doc: "The blocks joined by their `network` component: what is in one, and when it \
              changes. The server keeps them and saves nothing of them: a number holds while it \
              runs and the network is not cut or joined into a larger one.",
        experimental: false,
        events: &[Event {
            name: "changed",
            doc: "A network with one of this script's blocks changed, or came with its chunks. \
                  Told once a tick for each network, whatever changed in it. What the handler \
                  asks of blocks tells nobody of them, nor of their networks.",
            fields: &[
                field(
                    "kind",
                    Kind::Text,
                    "Its kind, as the blocks' files name it.",
                ),
                field("network", Kind::Count, "Its number."),
                field(
                    "at",
                    Kind::Pos,
                    "Where one of this script's blocks is in it.",
                ),
            ],
        }],
        reads: &[
            Read {
                name: "at",
                doc: "The network of that kind the block of a cell is in.",
                takes: &[AT, field("kind", Kind::Text, "The kind, `ns:name`.")],
                gives: Type::Optional(Kind::Count),
            },
            Read {
                name: "count",
                doc: "How many blocks a network holds, or how many of one block; 0 for a number \
                      that is gone.",
                takes: &[
                    field("network", Kind::Count, "Its number."),
                    Field {
                        name: "block",
                        of: Type::Optional(Kind::Block),
                        doc: "Only this block, in any state.",
                    },
                ],
                gives: Type::One(Kind::Count),
            },
            Read {
                name: "members",
                doc: "Where the blocks of a network are, or those of one block: 256 at most, in \
                      an order that holds while it does not change.",
                takes: &[
                    field("network", Kind::Count, "Its number."),
                    Field {
                        name: "block",
                        of: Type::Optional(Kind::Block),
                        doc: "Only this block, in any state.",
                    },
                    Field {
                        name: "after",
                        of: Type::Optional(Kind::Pos),
                        doc: "The last place of the page before: those after it are given.",
                    },
                ],
                gives: Type::List(Kind::Pos),
            },
        ],
        commands: &[],
    },
    Module {
        name: "transactions",
        doc: "An exchange that is one operation: what a call asks of items, containers, fluids, \
              blocks and their data is made at once or not at all.",
        experimental: false,
        events: &[Event {
            name: "ended",
            doc: "A transaction a call of this script opened was made, or was not.",
            fields: &[
                field("tag", Kind::Text, "The tag it was opened with."),
                field("done", Kind::Flag, "Whether all of it was made."),
                Field {
                    name: "why",
                    of: Type::Optional(Kind::Text),
                    doc: "Why nothing was made, in words.",
                },
                Field {
                    name: "player",
                    of: Type::Optional(Kind::Player),
                    doc: "The player it was opened for, if one was named.",
                },
            ],
        }],
        reads: &[],
        commands: &[Command {
            name: "open",
            doc: "Makes what this call asks at once or not at all, wherever in the call it is \
                  asked: items, containers, fluids, blocks and their data, a gift whole and the blocks set \
                  all of them, each cell once. What the handler writes in `storage`, its timers \
                  and `mods.send` follow it. What else it asks is made only if it is. Once in a \
                  call, and never while an action is decided.",
            takes: &[
                field(
                    "tag",
                    Kind::Text,
                    "What `transactions.on_ended` names it, 256 bytes at most.",
                ),
                Field {
                    name: "player",
                    of: Type::Optional(Kind::Player),
                    doc: "A player to be told of it with the end.",
                },
            ],
        }],
    },
    Module {
        name: "mods",
        doc: "Reaching other mods: a message heard by one of their scripts, and what a pack \
              publishes. No script runs inside another.",
        experimental: false,
        events: &[Event {
            name: "message",
            doc: "A script sent this one a message, in an earlier tick.",
            fields: &[
                field(
                    "sender",
                    Kind::Text,
                    "The script that sent it, `pack:name`, as the engine knows it.",
                ),
                field("topic", Kind::Text, "What the sender says it is about."),
                Field {
                    name: "value",
                    of: Type::Optional(Kind::Value),
                    doc: "What it carries.",
                },
            ],
        }],
        reads: &[
            Read {
                name: "has",
                doc: "Whether that script is loaded and running.",
                takes: &[field("script", Kind::Text, "`pack:name`.")],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "read",
                doc: "What a pack keeps under a key that begins with `public:`, as its `storage.set` \
                      left it at the end of an event; nothing for any other key.",
                takes: &[
                    field("pack", Kind::Text, "The pack's name."),
                    field(
                        "key",
                        Kind::Key,
                        "1 to 256 bytes of text, beginning with `public:`.",
                    ),
                ],
                gives: Type::Optional(Kind::Value),
            },
        ],
        commands: &[Command {
            name: "send",
            doc: "Sends a script a message, which it hears with `mods.on_message` in a later \
                  tick. Refused if it does not run or hears none, and past what a pack may set \
                  in a tick.",
            takes: &[
                field("to", Kind::Text, "The script, `pack:name`."),
                field("topic", Kind::Text, "What it is about, 256 bytes at most."),
                Field {
                    name: "value",
                    of: Type::Optional(Kind::Value),
                    doc: "What to carry, as `storage.set` takes it.",
                },
            ],
        }],
    },
    Module {
        name: "realms",
        doc: "The lands beside the main one (`realms/<name>.ron`), each open while it is of use. One has a number, which the \
              `realm` of a place is: the same each time it opens, and never that of another land. A pack hears of \
              what happens in them, and reads and changes them, when its `pack.ron` says `realms: true`. Of a file that says \
              `kept: false` there are as many as scripts ask for, each by a key of theirs, until each ends.",
        experimental: false,
        events: &[
            Event {
                name: "opened",
                doc: "A realm is open, whoever asked for it: who was sent there comes in. Its land loads around them alone, so \
                      nothing is built in it before somebody is there. Heard each time it opens.",
                fields: &[
                    REALM_NAMED,
                    KEY_TOLD,
                    REALM_NUMBER,
                    field(
                        "made",
                        Kind::Flag,
                        "Whether it was made for this: what must be known of it later is kept in `storage`.",
                    ),
                ],
            },
            Event {
                name: "refused",
                doc: "A realm that was asked for does not open. It is tried again by itself where time may mend it, as long as \
                      somebody asks for it: this is heard once for the same reason.",
                fields: &[
                    REALM_NAMED,
                    KEY_TOLD,
                    field("why", Kind::Text, "Why, in words."),
                ],
            },
            Event {
                name: "emptied",
                doc: "The last player of a realm left it. It closes after a while if nobody comes nor asks for it, and one made \
                      on demand ends later still, as its file says.",
                fields: &[REALM_NAMED, KEY_TOLD, REALM_NUMBER],
            },
            Event {
                name: "ended",
                doc: "A realm made on demand is no more, with all that was in it: what its players brought there is \
                      theirs again, or not, as its file says. Its key may be used again, for another.",
                fields: &[
                    REALM_NAMED,
                    KEY_TOLD,
                    field(
                        "number",
                        Kind::Realm,
                        "The number it had, which no other will have.",
                    ),
                ],
            },
        ],
        reads: &[
            Read {
                name: "all",
                doc: "Every realm the packs describe, `pack:name`, open or not. The main one is none of them.",
                takes: &[],
                gives: Type::List(Kind::Text),
            },
            Read {
                name: "numbers",
                doc: "The numbers of those that are open, the main one apart.",
                takes: &[],
                gives: Type::List(Kind::Count),
            },
            Read {
                name: "name",
                doc: "Which realm a number is: `pack:name`, `main` when it is left out, nothing for one that is not open.",
                takes: &[REALM],
                gives: Type::Optional(Kind::Text),
            },
            Read {
                name: "is_open",
                doc: "Whether that realm is open: what is asked of one that is not gives nothing, and what is asked for \
                      there is refused. The main one always is.",
                takes: &[REALM],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "players",
                doc: "Who is in a realm now, by number.",
                takes: &[REALM],
                gives: Type::List(Kind::Player),
            },
            Read {
                name: "key",
                doc: "The key of a realm made on demand, which is open; nothing for any other.",
                takes: &[REALM],
                gives: Type::Optional(Kind::Text),
            },
            Read {
                name: "find",
                doc: "The number of a realm that is open, nothing if it is not.",
                takes: &[REALM_NAMED, REALM_KEY],
                gives: Type::Optional(Kind::Realm),
            },
        ],
        commands: &[
            Command {
                name: "open",
                doc: "Opens a realm, which `realms.on_opened` tells, and keeps it open for a while, in which somebody has to come. \
                      One made on demand is made if there is none of that key, for a script of its pack alone: as many in an hour as \
                      `realms_made_per_hour` and `pack_realms_made_per_hour` say. One that is open stays as it is. \
                      `players.send` opens one too.",
                takes: &[
                    REALM_NAMED,
                    REALM_KEY,
                    Field {
                        name: "players",
                        of: Type::OptionalList(Kind::Player),
                        doc: "Who may come in one made on demand, from now on: 1 to 64, in the game or not. Left out, as it was; anybody, for one that \
                              was given none. Who is in it stays.",
                    },
                ],
            },
            Command {
                name: "close",
                doc: "Ends a realm made on demand, for a script of its pack alone: who is in it goes back where they came from, \
                      nobody else comes in, and it is no more once `realms.on_ended` is heard.",
                takes: &[REALM_NAMED, REALM_KEY],
            },
        ],
    },
    Module {
        name: "held",
        doc: "What waits for players: the things they brought in a realm made on demand that ended, where its file \
              says `hold` or `way_back`. `/held` gives them without any script. Nothing answers while an action is decided.",
        experimental: false,
        events: &[
            Event {
                name: "added",
                doc: "Something waits for a player who is in the game: a realm ended, or the player joined and it is there still. \
                      Heard once for many stacks, and again while the realm is emptied of what it held.",
                fields: &[
                    PLAYER,
                    field(
                        "realm",
                        Kind::Text,
                        "The realm they were left in, `pack:name`.",
                    ),
                ],
            },
            Event {
                name: "taken",
                doc: "Some of what waited for a player is in its slots: by `held.give`, by `/held take`, or by itself where the file \
                      of the realm says `way_back`. Heard once for an item, however many stacks of it came together.",
                fields: &[
                    PLAYER,
                    field(
                        "realm",
                        Kind::Text,
                        "The realm they were left in, `pack:name`.",
                    ),
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many."),
                ],
            },
            Event {
                name: "expired",
                doc: "Nobody took a stack for as long as it waits: it is gone. Heard of players in the game.",
                fields: &[
                    PLAYER,
                    field(
                        "realm",
                        Kind::Text,
                        "The realm it was left in, `pack:name`.",
                    ),
                    field("item", Kind::Item, "The item."),
                    field("count", Kind::Count, "How many."),
                ],
            },
        ],
        reads: &[Read {
            name: "list",
            doc: "The stacks that wait for a player in the game, in the order they were left: the first 256, the others once some of these \
                  are taken.",
            takes: &[PLAYER],
            gives: Type::List(Kind::WaitingStack),
        }],
        commands: &[Command {
            name: "give",
            doc: "Gives a player a stack that waits for it, as much of it as there is room for. Refused without room for any, for a \
                  player who is dead, and where the realm it is in lends it other slots: what is put there stays there.",
            takes: &[
                PLAYER,
                field("slot", Kind::Count, "Which, as `held.list` gives it."),
            ],
        }],
    },
    Module {
        name: "modes",
        doc: "The modes players are in (`rules/modes/<name>.ron`): what each lets them do. One is \
                  chosen for each player, and is saved with them.",
        experimental: false,
        events: &[Event {
            name: "changed",
            doc: "A player is in another mode, by `/mode` for instance, their stacks already \
                      those of its inventory. Not heard as they join, nor for what a script set.",
            fields: &[
                PLAYER,
                Field {
                    name: "was",
                    of: Type::Optional(Kind::Mode),
                    doc: "The mode they were in, if one.",
                },
                field("mode", Kind::Mode, "The one they are in."),
            ],
        }],
        reads: &[
            Read {
                name: "of",
                doc: "The mode a player is in: nothing for one who left, or where the packs have \
                          no mode.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Mode),
            },
            Read {
                name: "rule",
                doc: "Whether a rule of their mode holds, under the name its field has in the \
                          mode's file: `harmed`, `free_blocks`... Ask this rather than a mode's name: \
                          other mods bring their own. Nothing for one who left, and for a field that \
                          is not yes or no.",
                takes: &[PLAYER, field("rule", Kind::Text, "The field's name.")],
                gives: Type::Optional(Kind::Flag),
            },
            Read {
                name: "all",
                doc: "Every mode there is, by name.",
                takes: &[],
                gives: Type::List(Kind::Mode),
            },
        ],
        commands: &[Command {
            name: "set",
            doc: "Puts a player in a mode, now and each time they come back. Their screen closes, \
                      what they were at ends, and where the two modes keep apart inventories their \
                      stacks are exchanged: what the handler gives next goes to the new one. Refused \
                      for a mode of no pack, and while the world does not save.",
            takes: &[
                PLAYER,
                field("mode", Kind::Mode, "Its whole name, `pack:name`."),
            ],
        }],
    },
    Module {
        name: "creatures",
        doc: "The creatures of the world (`creatures/<name>.ron`). Each has an `id`, good while \
              it is there and never to be kept: once its land leaves the memory and comes back, \
              or the server restarts, it has another. `on_using` and `on_harming` are asked before \
              a player does something to one, and `refuse` there refuses it: the reads answer in \
              them, but not while an action on blocks or on slots is decided.",
        experimental: false,
        events: &[
            Event {
                name: "using",
                doc: "A player is about to use an item, or an empty hand, on a creature, and \
                      nothing else keeps it from doing so: asked before anything is spent or done, \
                      of what `used` would tell. `refuse` refuses it.",
                fields: &[
                    PLAYER,
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What is in hand, nothing for an empty one.",
                    },
                ],
            },
            Event {
                name: "harming",
                doc: "A player's blow is about to harm a creature: asked before it takes anything. \
                      `refuse` spares this one: it is not harmed nor pushed, and still stands in \
                      the blow's way. A harm of another creature or of a script is not asked.",
                fields: &[
                    PLAYER,
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What the player strikes with, nothing for an empty hand.",
                    },
                    HARM,
                ],
            },
            Event {
                name: "harmed",
                doc: "A harm took from a creature, and it lives: one that dies of it is told by \
                      `died` alone. Whoever did it, a script too.",
                fields: &[
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    HARM,
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player whose harm it was, when one did.",
                    },
                    Field {
                        name: "by_creature",
                        of: Type::Optional(Kind::Count),
                        doc: "The creature that struck it, when one did.",
                    },
                ],
            },
            Event {
                name: "deed",
                doc: "A creature began a deed its file marks `told`, or it is over. One that \
                      dies, is taken away or leaves the memory says no end.",
                fields: &[
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    field(
                        "deed",
                        Kind::Text,
                        "The name of the deed in its kind's file.",
                    ),
                    field(
                        "phase",
                        Kind::Text,
                        "`began`; `done`, `failed` or `cut` by another as it ends; `refused` for \
                         one asked for and not begun.",
                    ),
                    Field {
                        name: "player",
                        of: Type::Optional(Kind::Player),
                        doc: "The player its steps are about, when one is.",
                    },
                    Field {
                        name: "other",
                        of: Type::Optional(Kind::Count),
                        doc: "The other creature its steps are about, when one is.",
                    },
                ],
            },
            Event {
                name: "used",
                doc: "A player used an item, or an empty hand, on a creature, and nothing kept \
                      it from doing so. Heard for what its kind's file takes and for what a \
                      script asked with `add_use`, at the next tick.",
                fields: &[
                    PLAYER,
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What was in hand, nothing for an empty one.",
                    },
                    field(
                        "taken",
                        Kind::Flag,
                        "Whether a rule of its kind's file took it, and the item its cost.",
                    ),
                ],
            },
            Event {
                name: "died",
                doc: "A creature died. It is in the world no more. One a script or a command \
                      removed did not die.",
                fields: &[
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player whose blow killed it, when one did.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What that player struck with, nothing for an empty hand.",
                    },
                    Field {
                        name: "by_creature",
                        of: Type::Optional(Kind::Count),
                        doc: "The creature whose blow killed it, when one did.",
                    },
                ],
            },
            Event {
                name: "made",
                doc: "A creature this script asked for is there. Heard at the next tick, by \
                      the script that asked alone.",
                fields: &[
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    Field {
                        name: "tag",
                        of: Type::Optional(Kind::Text),
                        doc: "What the script gave to know it by.",
                    },
                ],
            },
            Event {
                name: "came",
                doc: "A creature appeared, whoever or whatever made it; every script hears it. \
                      One that comes back with its land has another id: what was kept on it says \
                      which it is.",
                fields: &[
                    CREATURE,
                    CREATURE_KIND,
                    CREATURE_AT,
                    field(
                        "how",
                        Kind::Text,
                        "`wild` (the spawn rules brought it), `spawned` (a script or a command \
                         made it), `back` (with its land) or `grown` (it took the place of one).",
                    ),
                    Field {
                        name: "was",
                        of: Type::Optional(Kind::Count),
                        doc: "For one that grew, the id that is no more.",
                    },
                ],
            },
        ],
        reads: &[
            Read {
                name: "get",
                doc: "The creature an id names, nothing once it is gone.",
                takes: &[CREATURE],
                gives: Type::Optional(Kind::Creature),
            },
            Read {
                name: "around",
                doc: "The creatures within some blocks of a cell, 32 at most: 64 at most, by id.",
                takes: &[
                    AT,
                    field("within", Kind::Count, "How far, in blocks."),
                    Field {
                        name: "kind",
                        of: Type::Optional(Kind::Text),
                        doc: "Those of this kind alone.",
                    },
                    Field {
                        name: "after",
                        of: Type::Optional(Kind::Count),
                        doc: "Those after this id alone: the last of those given before.",
                    },
                ],
                gives: Type::List(Kind::Creature),
            },
            Read {
                name: "gauge",
                doc: "What a creature has of a gauge, nothing for one its kind has not.",
                takes: &[CREATURE, CREATURE_GAUGE],
                gives: Type::Optional(Kind::Amount),
            },
            Read {
                name: "trust",
                doc: "How much a creature trusts a player, from 0, a stranger, to 100; nothing once \
                      the creature is gone.",
                takes: &[CREATURE, PLAYER],
                gives: Type::Optional(Kind::Amount),
            },
            Read {
                name: "has_status",
                doc: "Whether a creature has a status; `false` for one that is gone.",
                takes: &[CREATURE, STATUS],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "status_left",
                doc: "Seconds before a creature's status ends, nothing for one it does not have or \
                      one that does not end.",
                takes: &[CREATURE, STATUS],
                gives: Type::Optional(Kind::Seconds),
            },
            Read {
                name: "kind_is",
                doc: "Whether a kind of creatures is in a group of creatures (`tags/creatures/`); \
                      `false` for a kind or a group no pack has.",
                takes: &[
                    field("kind", Kind::Text, "The kind, `pack:name`."),
                    field(
                        "tag",
                        Kind::Text,
                        "The group, `pack:name`, `#` before it or not.",
                    ),
                ],
                gives: Type::One(Kind::Flag),
            },
            Read {
                name: "deed",
                doc: "The name of the deed a creature is at, nothing between two and for one that is \
                      gone.",
                takes: &[CREATURE],
                gives: Type::Optional(Kind::Text),
            },
            Read {
                name: "data",
                doc: "What this mod keeps on a creature, nothing for none. In `died` it still reads \
                      what the one that died kept. A table is a copy. After `set_data` in the same \
                      handler, what was set.",
                takes: &[CREATURE],
                gives: Type::Optional(Kind::Value),
            },
            Read {
                name: "add_use",
                doc: "Has presses with an item, or an empty hand, be for the creatures of a kind, \
                      beside what its file takes: `used` tells of them. Called as the script \
                      loads, 32 times at most.",
                takes: &[
                    Field {
                        name: "kind",
                        of: Type::Optional(Kind::Text),
                        doc: "The kind, `pack:name`; every kind without one.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "The item; an empty hand without one.",
                    },
                ],
                gives: Type::One(Kind::Flag),
            },
        ],
        commands: &[
            Command {
                name: "spawn",
                doc: "Makes a creature stand in a cell, which stays with the world as any other. \
                      Refused where its body is not free, and past what the server allows.",
                takes: &[
                    field("kind", Kind::Text, "Its kind, `pack:name`."),
                    AT,
                    Field {
                        name: "tag",
                        of: Type::Optional(Kind::Text),
                        doc: "Given back by `made`, to know which this one is.",
                    },
                ],
            },
            Command {
                name: "remove",
                doc: "Takes a creature out of the world. It leaves nothing.",
                takes: &[CREATURE],
            },
            Command {
                name: "request_deed",
                doc: "Asks a creature for a deed of its kind's file, at its next thought: it cuts \
                      what it is at, unless that is of a higher rank. Refused for one no player is \
                      near, which does not move, and about one who is not there. It is about one thing \
                      at most: a player, another creature, or a place.",
                takes: &[
                    CREATURE,
                    field("deed", Kind::Text, "The name of the deed."),
                    Field {
                        name: "player",
                        of: Type::Optional(Kind::Player),
                        doc: "The player the steps that name `player` are about.",
                    },
                    Field {
                        name: "creature",
                        of: Type::Optional(Kind::Count),
                        doc: "The other creature the steps that name its kind are about.",
                    },
                    Field {
                        name: "at",
                        of: Type::Optional(Kind::Pos),
                        doc: "Where the step `go_to_place` goes: 48 blocks from it at most.",
                    },
                ],
            },
            Command {
                name: "set_trust",
                doc: "Sets how much a creature trusts a player, kept with it: 0 to 100, 0 for a \
                      stranger again. A handler that decides may not: nothing it asked is made.",
                takes: &[CREATURE, PLAYER, field("value", Kind::Amount, "The trust.")],
            },
            Command {
                name: "give_status",
                doc: "Gives a creature a status of the players', as its file says it is given again: it \
                      moves the gauges of the same names, changes its body and its blows. Saved with \
                      the creature; its time runs while the creature is away. Refused when that \
                      changes nothing.",
                takes: &[
                    CREATURE,
                    STATUS,
                    Field {
                        name: "seconds",
                        of: Type::Optional(Kind::Seconds),
                        doc: "How long it lasts, more than 0; as long as its file says without it.",
                    },
                ],
            },
            Command {
                name: "take_status",
                doc: "Takes a status off a creature. Refused when it does not have it.",
                takes: &[CREATURE, STATUS],
            },
            Command {
                name: "harm",
                doc: "Harms a creature, by the gauge of its kind that the harm names. One in an \
                      area where nothing harms is spared.",
                takes: &[
                    CREATURE,
                    HARM,
                    field(
                        "amount",
                        Kind::Amount,
                        "How much, more than 0 and a million at most.",
                    ),
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player it is the blow of, whom the creature blames.",
                    },
                ],
            },
            Command {
                name: "set_data",
                doc: "Keeps a value of this mod on a creature: saved with it, and kept by what it \
                      grows into, whose id is another. 4096 bytes on a creature, all mods' together. \
                      Refused for one that only passes, which is saved nowhere. A handler that decides \
                      an action writes no data: if it asks to, nothing it asked is made.",
                takes: &[CREATURE, DATA_SET],
            },
            Command {
                name: "add",
                doc: "Adds to a gauge of a creature, or takes from it: one that kills and is \
                      emptied so is a death.",
                takes: &[
                    CREATURE,
                    CREATURE_GAUGE,
                    field("amount", Kind::Amount, "How much, fewer than 0 to take."),
                ],
            },
            Command {
                name: "refuse",
                doc: "Refuses what a player is about to do to a creature: from `on_using` or \
                      `on_harming` alone. The other scripts are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player, 256 bytes at most; nothing is said when empty.",
                )],
            },
        ],
    },
    Module {
        name: "emotes",
        doc: "What players act out. While a script hears `asked`, only what a script plays is played.",
        experimental: true,
        events: &[Event {
            name: "asked",
            doc: "A player asked for an emote.",
            fields: &[PLAYER, field("emote", Kind::Emote, "The one asked for.")],
        }],
        reads: &[],
        commands: &[
            Command {
                name: "play",
                doc: "Makes a player act an emote out, within the emote's own rule.",
                takes: &[PLAYER, field("emote", Kind::Emote, "What to play.")],
            },
            Command {
                name: "offer",
                doc: "Says which emotes a player may pick.",
                takes: &[
                    PLAYER,
                    Field {
                        name: "emotes",
                        of: Type::List(Kind::Emote),
                        doc: "The whole list, in the order shown.",
                    },
                ],
            },
        ],
    },
    Module {
        name: "projectiles",
        doc: "What flies: what items throw, and what a script launches. What one is, how it goes \
              and what it does where it ends is a file of `projectiles/`.",
        experimental: false,
        events: &[
            Event {
                name: "striking",
                doc: "Something that flies is about to strike a player or a creature: asked before it does \
                      anything to them, so that `projectiles.refuse` has it go through them and on. Asked \
                      once of each it comes to, those that it would harm in nothing included; not of a \
                      block, nor of those around where it ends. Of the players, whose blow it is and whom \
                      it strikes alone are there to be read, while they are in the world, alive.",
                fields: &[
                    Field {
                        name: "projectile",
                        of: Type::One(Kind::Text),
                        doc: "What flies, `pack:name`, a file of `projectiles/`.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "The item it is, or is drawn as, if one.",
                    },
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player it is the blow of, when it is one's.",
                    },
                    Field {
                        name: "at",
                        of: Type::One(Kind::Pos),
                        doc: "The cell where it meets them.",
                    },
                    Field {
                        name: "player",
                        of: Type::Optional(Kind::Player),
                        doc: "The player it would strike.",
                    },
                    Field {
                        name: "creature",
                        of: Type::Optional(Kind::Count),
                        doc: "The id of the creature it would strike.",
                    },
                ],
            },
            Event {
                name: "met",
                doc: "Something that flew met a block or a body, or its time was over: heard once what its \
                      file says of that is done, whoever threw it. One that is thrown back, or goes \
                      through bodies, is heard each time. Many at once may leave some unheard.",
                fields: &[
                    Field {
                        name: "projectile",
                        of: Type::One(Kind::Text),
                        doc: "What flew, `pack:name`, a file of `projectiles/`.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "The item it was, or was drawn as, if one.",
                    },
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player it is the blow of, when it is one's.",
                    },
                    Field {
                        name: "at",
                        of: Type::One(Kind::Pos),
                        doc: "The cell it was in: in front of the block it met.",
                    },
                    Field {
                        name: "block",
                        of: Type::Optional(Kind::Pos),
                        doc: "The cell of the block it met.",
                    },
                    Field {
                        name: "player",
                        of: Type::Optional(Kind::Player),
                        doc: "The player it met.",
                    },
                    Field {
                        name: "creature",
                        of: Type::Optional(Kind::Count),
                        doc: "The id of the creature it met.",
                    },
                    Field {
                        name: "ends",
                        of: Type::One(Kind::Flag),
                        doc: "Whether it flies no further.",
                    },
                    Field {
                        name: "stack",
                        of: Type::Optional(Kind::Count),
                        doc: "The stack that it is from now on, as `ground.stack` takes it, with what mods keep on \
                          it. Nothing when none is left to pick up.",
                    },
                ],
            },
        ],
        reads: &[],
        commands: &[
            Command {
                name: "refuse",
                doc: "Has what flies go through whom it is about to strike, as if they were not there: from \
                      `on_striking` alone. The other scripts are not asked.",
                takes: &[field(
                    "why",
                    Kind::Text,
                    "Said to the player whose blow it is, 256 bytes at most; nothing is said when empty.",
                )],
            },
            Command {
                name: "launch",
                doc: "Makes something fly, as its file says it does: nothing is taken from anyone, and \
                      nothing is left to pick up. Refused past what the server lets fly, and where the \
                      world is not loaded.",
                takes: &[
                    Field {
                        name: "projectile",
                        of: Type::One(Kind::Text),
                        doc: "What flies, `pack:name`, a file of `projectiles/`.",
                    },
                    Field {
                        name: "yaw",
                        of: Type::One(Kind::Amount),
                        doc: "Which way, in degrees, as `players.yaw` gives it.",
                    },
                    Field {
                        name: "pitch",
                        of: Type::One(Kind::Amount),
                        doc: "How far up, in degrees, as `players.pitch` gives it.",
                    },
                    Field {
                        name: "speed",
                        of: Type::One(Kind::Amount),
                        doc: "In blocks a second, from 1 to 100.",
                    },
                    Field {
                        name: "at",
                        of: Type::Optional(Kind::Pos),
                        doc: "From the middle of this cell; from the eyes of `by` when left out.",
                    },
                    Field {
                        name: "by",
                        of: Type::Optional(Kind::Player),
                        doc: "The player it is the blow of, whom it does not strike as it leaves; nobody's when \
                              left out.",
                    },
                    Field {
                        name: "item",
                        of: Type::Optional(Kind::Item),
                        doc: "What it is drawn as; as its file says when left out.",
                    },
                ],
            },
        ],
    },
];
