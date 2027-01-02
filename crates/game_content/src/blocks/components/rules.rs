//! The combination rules of block components: what a component needs beside it on its block,
//! and what it never shares a block with, as one table ([`RULES`], one row per component),
//! judged by [`problems`] over every list of a block, its permutations' included.
//!
//! Judging every list together is exact, not merely cautious: each component that needs
//! something is per type (root list only, so in every state), and each excluded pair holds a
//! per-type component, so two components present anywhere meet in at least one state (a
//! permutation's condition always matches a state). Judging the root list alone missed a
//! `shape` in a permutation of a connected block; judging one permutation alone would refuse
//! a need the root meets (another engine's bug, MCPE-238086). Tests in `components/tests.rs` hold
//! both properties, one row per component, and that no row needs what it, or what it needs,
//! excludes (rules that contradict each other, the check Bevy's archetype-invariant proposal
//! names).

use super::{BlockEntry, Component, Family, InteractAction, Placed, PushReaction};

/// A component a rule's subject needs on its block, and why.
#[derive(Debug)]
pub(super) struct Need {
    /// The needed component's name, or a refined name (`orientable(family: horizontal)`).
    pub name: &'static str,
    pub why: &'static str,
}

/// The combination rule of one component.
#[derive(Debug)]
pub(super) struct Rule {
    /// The component's name ([`Component::name`]).
    pub subject: &'static str,
    /// What its block must also hold.
    pub needs: &'static [Need],
    /// What its block never holds beside it; each pair is written in one row only.
    pub excludes: &'static [&'static str],
    /// Why it holds none of `excludes`.
    pub excludes_because: &'static str,
}

/// `orientable(family: horizontal)`: a block with a front, upright.
const HORIZONTAL: &str = "orientable(family: horizontal)";
/// The families that turn by less than a quarter turn.
const EIGHT_WAY: &str = "orientable(family: eight_way)";
const SIXTEEN_WAY: &str = "orientable(family: sixteen_way)";
/// An `interact` that changes nothing: the block is used.
const USE: &str = "interact(action: use)";
/// A `push` nothing moves, and the other reactions.
const STAYS: &str = "push(reaction: stays)";
const MOVES: &str = "push(reaction: moves)";
const PUSHED: &str = "push(reaction: pushed)";
const BREAKS: &str = "push(reaction: breaks)";

/// Every component's rule, in [`Component`]'s order. A new component gets its row here: the
/// tests refuse a component without one.
pub(super) const RULES: &[Rule] = &[
    Rule {
        subject: "orientable",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "half",
        needs: &[],
        excludes: &["half_cell"],
        excludes_because: "both choose the half the block takes: keep one",
    },
    // ADR 0034 amendment of 2026-12-24.
    Rule {
        subject: "mount",
        needs: &[Need {
            name: HORIZONTAL,
            why: "laid on its back or hung, it still points one of four ways",
        }],
        excludes: &["half", "half_cell", "corners", "swing", "joins"],
        excludes_because: "they read an upright block's sides or its half, which a block laid on \
                           its back does not have",
    },
    // ADR 0036 amendment.
    Rule {
        subject: "half_cell",
        needs: &[Need {
            name: "shape",
            why: "its states are made from its lower half's shape (for example \
                  `shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))`)",
        }],
        excludes: &["requires_support", EIGHT_WAY, SIXTEEN_WAY],
        excludes_because: "its halves may share a cell with another block's: a support rule \
                           would judge one half alone, and a half turned finely would cross the \
                           other",
    },
    Rule {
        subject: "replaceable",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "requires_support",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "connects",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "shape",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "support",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "corners",
        needs: &[Need {
            name: HORIZONTAL,
            why: "a corner is chosen from the facings of the block and its neighbours",
        }],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0041.
    Rule {
        subject: "swing",
        needs: &[Need {
            name: HORIZONTAL,
            why: "it opens away from the player, toward the side its facing names",
        }],
        excludes: &[],
        excludes_because: "",
    },
    // One press makes one transition.
    Rule {
        subject: "interact",
        needs: &[],
        excludes: &["swing"],
        excludes_because: "one press makes one transition",
    },
    Rule {
        subject: "joins",
        needs: &[Need {
            name: HORIZONTAL,
            why: "its sides are its facing's",
        }],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0034 amendment of 2026-12-19.
    Rule {
        subject: "connected",
        needs: &[Need {
            name: "connects",
            why: "the group says which blocks it joins",
        }],
        excludes: &["corners", "shape", "orientable", "half", "half_cell"],
        excludes_because: "its shape is its post and arms",
    },
    Rule {
        subject: "tapered",
        needs: &[
            Need {
                name: "connects",
                why: "the group says which blocks continue the stack",
            },
            Need {
                name: "half",
                why: "`half` says whether it rises from the floor or hangs",
            },
        ],
        excludes: &["corners", "connected", "shape", "orientable", "half_cell"],
        excludes_because: "its shape is its three parts",
    },
    Rule {
        subject: "light",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "sky_cap",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0042 (amendment of 2026-12-23).
    Rule {
        subject: "dampens",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0034 (amendment of 2026-12-21) and ADR 0045: what holds it up is
    // its link to the ground, never a cell's support.
    Rule {
        subject: "branching",
        needs: &[],
        excludes: &[
            "orientable",
            "half",
            "half_cell",
            "corners",
            "connected",
            "tapered",
            "connects",
            "shape",
            "support",
            "requires_support",
        ],
        excludes_because: "its shape is its core and the arms its neighbours choose",
    },
    Rule {
        subject: "collapse",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "placed",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0047: its cells take the shape its level gives, in a fluid layer of their own.
    Rule {
        subject: "fluid",
        needs: &[],
        excludes: &[
            "orientable",
            "half",
            "half_cell",
            "branching",
            "placed",
            "corners",
            "connected",
            "tapered",
            "connects",
            "joins",
            "swing",
            "interact",
            "shape",
            "support",
            "requires_support",
            "replaceable",
            "collapse",
        ],
        excludes_because: "a fluid's cells take the shape its level gives, in a layer of their \
                           own",
    },
    // ADR 0047's pair rule: which blocks a fluid may share a cell with.
    Rule {
        subject: "holds_fluid",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid lies in its own layer and never holds another",
    },
    // ADR 0045 (amendment of 2026-12-22).
    Rule {
        subject: "falls",
        needs: &[],
        excludes: &[
            "requires_support",
            "half_cell",
            "branching",
            "collapse",
            "fluid",
        ],
        excludes_because: "a block that comes down whole has one answer to a lost hold, and a \
                           cell of its own",
    },
    // ADR 0047: a fluid entering a cell shares it or washes its block away.
    Rule {
        subject: "floodable",
        needs: &[],
        excludes: &["fluid", "holds_fluid"],
        excludes_because: "a fluid never washes another away, and a block that shares its cell \
                           with a fluid stays in it",
    },
    // ADR 0033 (amendment of 2026-12-23): what is left takes the whole cell.
    Rule {
        subject: "becomes",
        needs: &[],
        excludes: &["half_cell", "fluid"],
        excludes_because: "what it leaves takes the whole cell, which a half shares and a fluid \
                           does not hold",
    },
    // ADR 0056: a part is told by its state alone, and goes with the others or not at all.
    Rule {
        subject: "multi_cell",
        needs: &[],
        excludes: &[
            EIGHT_WAY,
            SIXTEEN_WAY,
            "half_cell",
            "corners",
            "connected",
            "tapered",
            "branching",
            "collapse",
            "falls",
            "fluid",
        ],
        excludes_because: "each of its cells is one part of one block: whole, turned by quarter \
                           turns, its shape its own, and never taken alone",
    },
    // ADR 0057.
    Rule {
        subject: "pushes",
        needs: &[],
        excludes: &[
            "half_cell",
            "corners",
            "connected",
            "tapered",
            "branching",
            "collapse",
            "fluid",
            "falls",
            "multi_cell",
        ],
        excludes_because: "a block that pushes is a whole block of one cell, and stays where it \
                           is",
    },
    Rule {
        subject: "push",
        needs: &[],
        excludes: &["collapse", "fluid"],
        excludes_because: "a member of a structure is held by the others, and a fluid gives way",
    },
    // ADR 0051: a fluid is never stood on, and its `motion` already moves a body in it; two
    // sources of movement data for one cell would have no defined order.
    Rule {
        subject: "surface",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid's `motion` moves a body in it, and nothing stands on a fluid",
    },
    // ADR 0051, for the same reason as a surface.
    Rule {
        subject: "climbable",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid's `motion` moves a body in it",
    },
    // ADR 0051, for the same reason as a surface.
    Rule {
        subject: "drag",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid's `motion` moves a body in it",
    },
    // ADR 0051, for the same reason as a surface.
    Rule {
        subject: "carries",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid's `motion` moves a body in it",
    },
    // ADR 0051, for the same reason as a surface.
    Rule {
        subject: "lift",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid's `motion` moves a body in it",
    },
    // ADR 0093.
    Rule {
        subject: "field",
        needs: &[],
        excludes: &["half_cell", "fluid"],
        excludes_because: "it draws to the middle of a cell the block has to itself, and a fluid's \
                           `motion` moves a body in it",
    },
    // ADR 0058.
    Rule {
        subject: "responds",
        needs: &[],
        excludes: &["branching", "collapse", "fluid"],
        excludes_because: "a member of a structure stands and falls with the others, and a fluid \
                           lies in a layer of its own",
    },
    // ADR 0053: one cell has one time.
    Rule {
        subject: "timed",
        needs: &[],
        excludes: &["half_cell", "branching", "collapse", "fluid"],
        excludes_because: "the time it counts is its cell's, which a half shares, a member of a \
                           structure loses with the others and a fluid does not hold",
    },
    // ADR 0060: a cover takes whole cells, as itself.
    Rule {
        subject: "spreads",
        needs: &[],
        excludes: &["half_cell", "branching", "collapse", "fluid", "multi_cell"],
        excludes_because: "a cell it takes becomes one block, whole and alone: not a half, a member \
                           of a structure, a fluid or a part of a larger block",
    },
    // ADR 0075.
    Rule {
        subject: "signal",
        needs: &[],
        excludes: &["half_cell", "branching", "collapse", "fluid"],
        excludes_because: "it goes from a whole block to the one beside it: not through a cell two \
                           halves share, a member of a structure or a fluid",
    },
    Rule {
        subject: "senses",
        needs: &[],
        excludes: &["half_cell", "branching", "collapse", "fluid", "multi_cell"],
        excludes_because: "it counts around one block, whole and alone in its cell: not a half, a \
                           member of a structure, a fluid or a part of a larger block",
    },
    // ADR 0094.
    Rule {
        subject: "matches",
        needs: &[],
        excludes: &["half_cell", "branching", "collapse", "fluid", "multi_cell"],
        excludes_because: "a structure is drawn around one block, whole and alone in its cell: not a \
                           half, a block that falls with others, a fluid or a part of a larger block",
    },
    Rule {
        subject: "network",
        needs: &[],
        excludes: &["half_cell", "fluid"],
        excludes_because: "a network joins blocks face to face: not a cell two halves share, nor a \
                           fluid",
    },
    // ADR 0086.
    Rule {
        subject: "hurts",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid says what it does to a body in its `contact`",
    },
    Rule {
        subject: "cushions",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a fluid says whether it ends a fall in its `contact`",
    },
    // ADR 0091.
    Rule {
        subject: "destroys_items",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0109.
    Rule {
        subject: "leads_to",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "a body is in a fluid by its depth, not by a cell it touches",
    },
    Rule {
        subject: "script",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0088.
    Rule {
        subject: "container",
        needs: &[
            Need {
                name: USE,
                why: "using the block is what opens it",
            },
            Need {
                name: STAYS,
                why: "its stacks belong to the cell: a push would leave them behind",
            },
        ],
        excludes: &[
            "half",
            "half_cell",
            "falls",
            "fluid",
            "multi_cell",
            "branching",
            "collapse",
            "replaceable",
            "requires_support",
            "floodable",
            MOVES,
            PUSHED,
            BREAKS,
        ],
        excludes_because: "it holds its stacks in one whole cell, and nothing but a break of it \
                           takes it away",
    },
    // ADR 0092.
    Rule {
        subject: "opens",
        needs: &[Need {
            name: USE,
            why: "using the block is what opens it",
        }],
        excludes: &["container"],
        excludes_because: "a block opens one screen",
    },
    // Data of mods (`docs/specs/mod-data.md`).
    Rule {
        subject: "keeps_data",
        needs: &[Need {
            name: STAYS,
            why: "its data belongs to the cell: a push would leave it behind",
        }],
        excludes: &[
            "half",
            "half_cell",
            "falls",
            "fluid",
            "multi_cell",
            "branching",
            "collapse",
            "replaceable",
            "requires_support",
            "floodable",
            MOVES,
            PUSHED,
            BREAKS,
        ],
        excludes_because: "its data is of one whole cell, and does not move",
    },
    // ADR 0092.
    Rule {
        subject: "works",
        needs: &[Need {
            name: "container",
            why: "it takes what it works on from the stacks it holds, and gives what it makes to them",
        }],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0095. Both need a `container`: told once the screens are read (`movers::group_problems`), a need here
    // being of what is one for the whole type.
    Rule {
        subject: "gathers",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "throws",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    // ADR 0098.
    Rule {
        subject: "reservoir",
        needs: &[Need {
            name: STAYS,
            why: "what it holds belongs to the cell: a push would leave it behind",
        }],
        excludes: &[
            "half",
            "half_cell",
            "falls",
            "fluid",
            "multi_cell",
            "branching",
            "collapse",
            "replaceable",
            "requires_support",
            "floodable",
            MOVES,
            PUSHED,
            BREAKS,
        ],
        excludes_because: "what it holds is of one whole cell, and nothing but a break of it takes it \
                           away",
    },
    // Both need a `reservoir`: told with their values (`reservoirs::problems`), as those that move stacks.
    Rule {
        subject: "draws",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "drains",
        needs: &[],
        excludes: &[],
        excludes_because: "",
    },
    Rule {
        subject: "worked",
        needs: &[],
        excludes: &["fluid"],
        excludes_because: "nobody aims at a fluid",
    },
];

/// Whether `component` answers to `name`: its own name, or for `orientable` its refined name
/// with its family.
pub(super) fn answers_to(component: &Component, name: &str) -> bool {
    component.name() == name || refined_name(component) == Some(name)
}

/// The refined name a need may ask for: `orientable` with its family.
pub(super) const fn refined_name(component: &Component) -> Option<&'static str> {
    match component {
        Component::Orientable {
            family: Family::Horizontal,
        } => Some(HORIZONTAL),
        Component::Orientable {
            family: Family::Facing,
        } => Some("orientable(family: facing)"),
        Component::Orientable {
            family: Family::Axis,
        } => Some("orientable(family: axis)"),
        Component::Orientable {
            family: Family::EightWay,
        } => Some(EIGHT_WAY),
        Component::Orientable {
            family: Family::SixteenWay,
        } => Some(SIXTEEN_WAY),
        Component::Interact {
            action: InteractAction::Use,
            ..
        } => Some(USE),
        Component::Push { reaction, .. } => Some(match reaction {
            PushReaction::Moves => MOVES,
            PushReaction::Pushed => PUSHED,
            PushReaction::Breaks => BREAKS,
            PushReaction::Stays => STAYS,
        }),
        _ => None,
    }
}

/// One broken combination rule: the component it is reported at, its path in the file
/// (`components[2]`, `permutations[0].components[1]`) and the message.
#[derive(Debug)]
pub(super) struct Problem<'a> {
    pub placed: &'a Placed,
    pub at: String,
    pub message: String,
}

/// Every combination rule `block` breaks, over all its lists: a missing need at its subject,
/// an excluded component at each place it is written.
pub(super) fn problems(block: &BlockEntry) -> Vec<Problem<'_>> {
    let present: Vec<(&Placed, String)> = block
        .components
        .iter()
        .enumerate()
        .map(|(index, placed)| (placed, format!("components[{index}]")))
        .chain(
            block
                .permutations
                .iter()
                .enumerate()
                .flat_map(|(which, permutation)| {
                    permutation
                        .components
                        .iter()
                        .enumerate()
                        .map(move |(index, placed)| {
                            (placed, format!("permutations[{which}].components[{index}]"))
                        })
                }),
        )
        .collect();
    let holds = |name: &str| {
        present
            .iter()
            .any(|(placed, _)| answers_to(&placed.component, name))
    };
    let mut problems = Vec::new();
    for rule in RULES {
        // The subject's first place: a per-type component written twice is `check`'s error.
        let Some((subject, subject_at)) = present
            .iter()
            .find(|(placed, _)| placed.component.name() == rule.subject)
        else {
            continue;
        };
        for need in rule.needs.iter().filter(|need| !holds(need.name)) {
            problems.push(Problem {
                placed: subject,
                at: subject_at.clone(),
                message: format!("`{}` needs `{}`: {}", rule.subject, need.name, need.why),
            });
        }
        for excluded in rule.excludes {
            for (placed, at) in present
                .iter()
                .filter(|(placed, _)| answers_to(&placed.component, excluded))
            {
                problems.push(Problem {
                    placed,
                    at: at.clone(),
                    message: format!(
                        "`{}` and `{excluded}` on one block: {}",
                        rule.subject, rule.excludes_because
                    ),
                });
            }
        }
    }
    problems
}
