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

/// Every module, in the order the files list them.
pub const API: &[Module] = &[
    Module {
        name: "blocks",
        doc: "The blocks of the world.",
        experimental: false,
        events: &[
            Event {
                name: "broken",
                doc: "A player broke a block.",
                fields: &[PLAYER, AT, field("block", Kind::Block, "What was there.")],
            },
            Event {
                name: "placed",
                doc: "A player placed a block.",
                fields: &[
                    PLAYER,
                    AT,
                    field("block", Kind::Block, "What is there now."),
                ],
            },
            Event {
                name: "used",
                doc: "A player used a block that answers to it, one that opens and closes.",
                fields: &[
                    PLAYER,
                    AT,
                    field("block", Kind::Block, "What is there now."),
                ],
            },
        ],
        reads: &[Read {
            name: "get",
            doc: "The block of a cell, nothing where the world is not loaded or ends.",
            takes: &[AT],
            gives: Type::Optional(Kind::Block),
        }],
        commands: &[Command {
            name: "set",
            doc: "Puts a block in a loaded cell. `mossholm:air` empties it.",
            takes: &[AT, field("block", Kind::Block, "What to put there.")],
        }],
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
        ],
        reads: &[
            Read {
                name: "position",
                doc: "The cell a player's feet are in, nothing for one who left.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Pos),
            },
            Read {
                name: "held",
                doc: "What a player holds, nothing for an empty hand.",
                takes: &[PLAYER],
                gives: Type::Optional(Kind::Item),
            },
        ],
        commands: &[],
    },
    Module {
        name: "items",
        doc: "The players' things.",
        experimental: false,
        events: &[],
        reads: &[],
        commands: &[Command {
            name: "give",
            doc: "Puts items in a player's inventory: what fits, the rest is not given.",
            takes: &[
                PLAYER,
                field("item", Kind::Item, "What to give."),
                field("count", Kind::Count, "How many, 1 or more."),
            ],
        }],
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
];
