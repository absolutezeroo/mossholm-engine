//! Items that are drawn, and those thrown at once (ADR 0106): a player holds its use on what is in its hand, which
//! gathers power, and lets go of it. What comes of that is noted ([`Released`]) for `flights`, which throws, and for
//! the scripts.
//!
//! The client says when it begins (`ClientIntent::Consume`, as for what is consumed) and when it lets go
//! (`ClientIntent::LetGo`): the time between is the server's, from the tick it answers each. A request names the last
//! tick its client had simulated and is answered at the next one (as emotes, ADR 0070).
//!
//! It ends for nothing when its client says it stops, when its player dies, chooses another slot, mines, breaks, places
//! or uses a block, or when its stack is no longer in the hand or is worn out. Once its client has let go, what it takes
//! in hand next ends nothing: that message comes ahead of the ticks. One asked before the last was answered takes its
//! place, a use let go of before it was seen to begin included. An item with a `cooldown` starts it as it is let go.
//! What only `throws` is let go as it begins, with all its power. The mods' scripts are asked before it begins and before it
//! leaves ([`asked`]). Its tests are those of `flights`.

mod asked;

use bevy::prelude::*;
use game_content::items::Drawn;
use game_net::{Act, PlayerAction};
use game_protocol::ItemId;
use game_sim::{Items, PlayModes, PlayerMode, TICK_HZ, Tick, blow_ticks};
use game_voxel::ItemTypeId;
use lightyear::prelude::ControlledBy;

pub(crate) use asked::{AsksToDraw, DrawJudge, Handles, Handling, LetsDraw};

use crate::consuming::Consumes;
use crate::edit::EditLimits;
use crate::gauges::{Dead, GaugeStep};
use crate::inventory::{Draws, ItemSystem, SelectedSlot};
use crate::lying::LyingTurn;
use crate::rights::{Rights, ServerRights, edit_rights};
use crate::session::{Cooldowns, Placing, SessionPlayer};
use crate::ticks::is_ahead;

/// Ticks between two starts of a player: each is sent to everyone who sees it. One asked sooner waits.
const BETWEEN_STARTS: u32 = TICK_HZ / 5;

/// The step in which what is drawn begins and is let go.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct DrawsAndLetsGo;

/// What its client asked last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wants {
    /// The use of this item is held.
    Begins(ItemTypeId),
    /// It is held no more, for nothing.
    Stops,
    /// It is let go.
    LetsGo,
}

/// On a player: what it draws, and what its client asked of it.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Drawing {
    /// Not answered yet, and its client's tick.
    pending: Option<(Tick, Wants)>,
    under_way: Option<UnderWay>,
    /// The tick of its last start.
    started: Option<Tick>,
    /// The requests refused so far.
    refused: u32,
}

/// An item being drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct UnderWay {
    kind: ItemTypeId,
    /// The stack it is, and its slot.
    stack: (u16, ItemId),
    since: Tick,
    drawn: Drawn,
    /// How many ticks before the end of its cooldown it began: added to the next one.
    early: u32,
    /// The blocks its player had broken and used by then: one more ends it.
    done: (u8, u8),
}

impl Drawing {
    /// Its client holds the use of `item`, or no more for `None`. It takes the place of the last one asked: constant work,
    /// and memory, a message.
    pub(crate) fn ask(&mut self, tick: Tick, item: Option<ItemTypeId>) {
        self.pending = Some((tick, item.map_or(Wants::Stops, Wants::Begins)));
    }

    /// Its client lets go.
    pub(crate) fn let_go(&mut self, tick: Tick) {
        self.pending = Some((tick, Wants::LetsGo));
    }

    /// What is under way ends, and what was asked is not answered.
    pub(crate) fn cut_short(&mut self) {
        (self.pending, self.under_way) = (None, None);
    }

    /// Whether what was asked is to be answered at `now`: after its tick, whose edits are applied once it is
    /// simulated, and for a start, some time after the last one.
    fn is_due(&self, now: Tick) -> bool {
        self.pending.is_some_and(|(tick, wants)| {
            let soon = (self.started)
                .is_some_and(|started| now.0.wrapping_sub(started.0) < BETWEEN_STARTS);
            let begins = matches!(wants, Wants::Begins(_));
            tick != now && !is_ahead(tick, now) && !(begins && soon)
        })
    }
}

impl UnderWay {
    fn act(&self) -> Act {
        Act::drawing(self.since, blow_ticks(self.drawn.full_ms))
    }

    /// Its power when it is let go at `now`, `tolerance` ticks early at most: the start may have been answered late.
    fn power(&self, now: Tick, tolerance: u32) -> Option<u8> {
        let spent = now.0.wrapping_sub(self.since.0);
        let ms = |ticks: u32| u64::from(ticks) * 1000 / u64::from(TICK_HZ);
        let after = |ticks: u32| u32::try_from(ms(ticks)).unwrap_or(u32::MAX);
        let early = || {
            let near = self.drawn.power(after(spent.saturating_add(tolerance)));
            near.map(|_| 1)
        };
        self.drawn.power(after(spent)).or_else(early)
    }
}

/// An item that a player let go of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Released {
    pub player: Entity,
    pub kind: ItemTypeId,
    /// Its slot, in the hand, and the stack there.
    pub stack: (u16, ItemId),
    /// In percent.
    pub power: u8,
    /// How many ticks before the end of its cooldown it began.
    pub early: u32,
}

/// What was let go of in this tick, until `flights` has seen to it.
#[derive(Resource, Default, Debug)]
pub(crate) struct Releases(pub Vec<Released>);

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, Drawing>();
    app.init_resource::<Releases>().add_systems(
        FixedPostUpdate,
        // Every tick, those simulated together in a late frame included.
        draw.in_set(DrawsAndLetsGo)
            .after(Consumes)
            .before(LyingTurn)
            .before(GaugeStep::Told)
            .run_if(crate::schedule::running),
    );
}

type Drawer = (
    Entity,
    &'static mut Drawing,
    &'static mut PlayerAction,
    &'static mut Draws,
    &'static Cooldowns,
    Option<&'static ControlledBy>,
    Option<&'static SelectedSlot>,
    Option<&'static PlayerMode>,
    Has<Dead>,
);

pub(crate) fn draw(
    tick: Res<'_, Tick>,
    kinds: Option<Res<'_, Items>>,
    (limits, modes): (Res<'_, EditLimits>, PlayModes<'_>),
    mut items: ItemSystem<'_, '_>,
    mut asks: AsksToDraw<'_, '_>,
    mut releases: ResMut<'_, Releases>,
    (server, rights): (Option<Res<'_, ServerRights>>, Query<'_, '_, &Rights>),
    mut players: Query<'_, '_, Drawer, Without<Placing>>,
) {
    let Some(kinds) = kinds else {
        return;
    };
    let now = *tick;
    let tolerance = limits.mining_tolerance_ticks;
    for (player, mut drawing, mut action, mut draws, cooldowns, link, slot, mode, dead) in
        &mut players
    {
        // Read first: most players draw nothing, and a mutable access marks what it touches changed.
        let asked = drawing.is_due(now);
        if !asked && drawing.under_way.is_none() {
            // Cut short since, with a change of mode.
            if draws.0.is_some() {
                draws.0 = None;
            }
            continue;
        }
        let slot = slot.map_or(0, |slot| slot.0);
        if let Some(way) = drawing.under_way {
            let let_go = matches!(drawing.pending, Some((_, Wants::LetsGo)));
            let hand = if let_go { way.stack.0 } else { slot };
            let free = modes.rules(mode).free_items;
            // It may have worn out, or turned into another at its end, and be the same stack still.
            let held = items.held(player, hand).filter(|held| {
                let kind = kinds.get(way.kind).filter(|kind| kind.name == held.name);
                kind.is_some_and(|kind| free || !kind.is_worn_out(held.wear))
            });
            let same = held.map(|held| (hand, held.item)) == Some(way.stack) && !dead;
            if !same || action.act != way.act() || (action.broken, action.used) != way.done {
                ends(&mut drawing, &mut action);
            }
        }
        if asked && let Some((_, wants)) = drawing.pending.take() {
            // What was under way ends, whatever is asked now.
            let way = drawing.under_way;
            ends(&mut drawing, &mut action);
            match wants {
                Wants::Stops => {}
                Wants::LetsGo => {
                    let power = way.and_then(|way| Some((way, way.power(now, tolerance)?)));
                    if let Some((way, power)) = power {
                        releases.0.push(Released {
                            player,
                            kind: way.kind,
                            stack: way.stack,
                            power,
                            early: way.early,
                        });
                    }
                }
                Wants::Begins(kind) => 'begins: {
                    let Some(item) = kinds.get(kind) else {
                        break 'begins;
                    };
                    // Any other use of an item is not its concern.
                    if item.drawn.is_none() && item.throws.is_none() {
                        break 'begins;
                    }
                    let rules = modes.rules(mode);
                    let free = rules.free_items;
                    let began = (|| {
                        if dead {
                            return Err("its player is dead");
                        }
                        let rights = link.and_then(|link| rights.get(link.owner).ok());
                        if !edit_rights(server.as_deref(), rights, rules).1 {
                            return Err("its player may not interact");
                        }
                        if action.act.shows_at(now) {
                            return Err("its player is busy");
                        }
                        if !items.saves().accepts_edits() {
                            return Err("what it does could not be saved");
                        }
                        let held = (items.held(player, slot))
                            .filter(|held| held.name == item.name)
                            .ok_or("its player holds none")?;
                        if item.is_worn_out(held.wear) && !free {
                            return Err("it is worn out");
                        }
                        let stack = (slot, held.item);
                        let cooldown = item.cooldown.as_ref().filter(|_| !free);
                        let early = cooldown.map_or(0, |it| cooldowns.left(&it.group, now));
                        if early > tolerance {
                            return Err("its player still waits to use it again");
                        }
                        if let Some(throws) = item.throws.as_ref().filter(|throws| !throws.itself())
                            && !free
                            && (items.ammunition(player, slot, |kind| throws.takes(kind))).is_none()
                        {
                            return Err("its player has nothing to throw");
                        }
                        Ok((stack, early))
                    })();
                    // Last: what the server refuses by itself is asked of nobody.
                    let began = began.and_then(|began| {
                        if item.drawn.is_none() {
                            return Ok(began);
                        }
                        // Refused or not, the next one waits: scripts are asked no oftener than a player may begin.
                        drawing.started = Some(now);
                        let does = (item.name.as_str(), Handles::Draws);
                        let lets = asks.lets(&items, player, does);
                        lets.then_some(began).ok_or("a script refuses it")
                    });
                    let (stack, early) = match began {
                        Ok(began) => began,
                        Err(reason) => {
                            drawing.refused = drawing.refused.saturating_add(1);
                            debug!(?player, reason, "drawing an item refused");
                            break 'begins;
                        }
                    };
                    drawing.started = Some(now);
                    match item.drawn {
                        Some(drawn) => {
                            let way = UnderWay {
                                kind,
                                stack,
                                since: now,
                                drawn,
                                early,
                                done: (action.broken, action.used),
                            };
                            action.act = way.act();
                            drawing.under_way = Some(way);
                        }
                        None => releases.0.push(Released {
                            player,
                            kind,
                            stack,
                            power: 100,
                            early,
                        }),
                    }
                }
            }
        }
        draws.set_if_neq(Draws(drawing.under_way.map(|way| way.stack.0)));
    }
}

/// What is under way is no more.
fn ends(drawing: &mut Drawing, action: &mut PlayerAction) {
    if let Some(way) = drawing.under_way.take()
        && action.act == way.act()
    {
        action.act = Act::Nothing;
    }
}
