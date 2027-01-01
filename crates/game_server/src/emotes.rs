//! The emotes players play for the others to see (ADR 0074): the packs' rules ([`EmoteRules`]), what
//! each player's client asked last ([`AskedEmote`], `ClientIntent::Emote`), and the one played, a
//! state replicated to those who see the player (`PlayerEmote`).
//!
//! A request names the last tick its client had simulated and is answered at the next one, when the
//! steps and the blocks before it have been: a client that stops walking or mining and plays at once
//! is not refused for what it did before (ADR 0070 does the same for edits).
//!
//! An emote is refused when no pack has it, when it comes too soon after the last one
//! ([`EmoteLimits`]), while its player mines or consumes an item, or moves and the emote does not go on then. It ends at
//! its time, when another one starts, when its player asks for none, mines, consumes, places, uses or breaks a
//! block, and, unless it goes on then, moves.
//!
//! The mods' scripts (ADR 0050) may have a say ([`Emoting`]). While one hears `emotes.asked`, a
//! request is only told to it ([`EmoteAsked`]), one an emote's cooldown at most, and nothing plays
//! but what a script plays. A script may also offer a player a list: the client is sent it
//! ([`tell_offers`]) and shows it, and a request outside it is refused here, whatever the client
//! shows.

use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::emotes::PackEmotes;
use game_net::{EmotePlayed, PlayerAction, PlayerEmote, WorldChannel, asks_to_move};
use game_protocol::{BoundedList, EmoteName, MAX_OFFERED_EMOTES, WorldToClient};
use game_sim::{MoveState, TICK_HZ, Tick};
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::gauges::Dead;
use crate::session::SessionPlayer;
use crate::streaming::ChunkStream;
use crate::ticks::is_ahead;

/// Default of `emote_cooldown_ticks` in `server.ron`: half a second.
pub const DEFAULT_EMOTE_COOLDOWN_TICKS: u32 = 15;
/// Range of `emote_cooldown_ticks`.
pub const EMOTE_COOLDOWN_TICKS_RANGE: RangeInclusive<u32> = 1..=600;

/// How often a player may start an emote (`ServerConfig::emote_limits`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct EmoteLimits {
    /// Ticks between two starts: each is sent to everyone who sees the player.
    pub cooldown: u32,
}

impl Default for EmoteLimits {
    fn default() -> Self {
        Self {
            cooldown: DEFAULT_EMOTE_COOLDOWN_TICKS,
        }
    }
}

/// The emotes of the world's packs.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub struct EmoteRules(pub PackEmotes);

/// On a player: what its client asked of its emote.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
#[require(PlayerEmote)]
pub(crate) struct AskedEmote {
    /// The last one asked, or none any more, not answered yet, and its client's tick.
    pending: Option<(Tick, Option<EmoteName>)>,
    /// The tick of its last start.
    started: Option<Tick>,
    /// The tick the one played ends at.
    ends: Option<u32>,
    /// What its player had done when it started: a block more ends it.
    done: (u8, u8),
    /// The requests refused so far.
    refused: u32,
    /// The emotes a script offers this player; without it, every one.
    offered: Option<Vec<EmoteName>>,
    /// Whether its client has yet to be told the offer, and when it last was.
    untold: bool,
    told: Option<Tick>,
    /// The tick a request was last told to the scripts.
    relayed: Option<Tick>,
}

impl AskedEmote {
    /// It takes the place of the last one asked: constant work, and memory, a message.
    pub(crate) fn ask(&mut self, tick: Tick, emote: Option<EmoteName>) {
        self.pending = Some((tick, emote));
    }

    /// Whether what was asked is to be answered at `now`: after its tick, whose edits are applied
    /// once it is simulated.
    fn is_due(&self, now: Tick) -> bool {
        (self.pending.as_ref()).is_some_and(|(tick, _)| *tick != now && !is_ahead(*tick, now))
    }

    /// Whether its player is offered `name`.
    fn may_pick(&self, name: &EmoteName) -> bool {
        (self.offered.as_ref()).is_none_or(|offered| offered.contains(name))
    }

    /// Whether the scripts may be told at `now` that `name` is asked for, or why not: as often
    /// as an emote may start, and no more.
    fn relay(
        &mut self,
        name: &EmoteName,
        now: Tick,
        rules: &EmoteRules,
        limits: EmoteLimits,
    ) -> Result<(), &'static str> {
        rules.0.get(name.as_str()).ok_or("no pack has it")?;
        if (self.relayed).is_some_and(|last| now.0.saturating_sub(last.0) < limits.cooldown) {
            return Err("too soon after the last one");
        }
        self.relayed = Some(now);
        Ok(())
    }

    /// The emote `name` as it starts at `now`, or why not.
    fn start(
        &mut self,
        name: EmoteName,
        now: Tick,
        state: &MoveState,
        action: &PlayerAction,
        rules: &EmoteRules,
        limits: EmoteLimits,
    ) -> Result<EmotePlayed, &'static str> {
        let rule = rules.0.get(name.as_str()).ok_or("no pack has it")?;
        let since = |started: Tick| now.0.saturating_sub(started.0);
        if self
            .started
            .is_some_and(|last| since(last) < limits.cooldown)
        {
            return Err("too soon after the last one");
        }
        if action.act.shows_at(now) {
            return Err("its player is busy");
        }
        if !rule.while_moving && asks_to_move(state) {
            return Err("its player moves");
        }
        self.started = Some(now);
        self.ends = rule.lasts_ms.map(|ms| now.0.saturating_add(ticks(ms)));
        self.done = (action.broken, action.used);
        Ok(EmotePlayed {
            emote: name,
            since: now.0,
            still: !rule.while_moving,
        })
    }
}

/// Whether a script decides what plays: while one hears `emotes.asked`.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct ScriptsDecide(bool);

/// A player asked for an emote, for the scripts that decide them.
#[derive(Event, Clone, Debug)]
pub(crate) struct EmoteAsked {
    pub player: Entity,
    pub emote: EmoteName,
}

/// What scripts do with the players' emotes.
#[derive(SystemParam)]
pub(crate) struct Emoting<'w, 's> {
    tick: Res<'w, Tick>,
    rules: Res<'w, EmoteRules>,
    limits: Res<'w, EmoteLimits>,
    decide: ResMut<'w, ScriptsDecide>,
    players: Query<
        'w,
        's,
        (
            &'static mut AskedEmote,
            &'static MoveState,
            &'static PlayerAction,
            &'static mut PlayerEmote,
            Has<Dead>,
        ),
    >,
}

impl Emoting<'_, '_> {
    pub(crate) fn scripts_decide(&mut self, decide: bool) {
        self.decide.set_if_neq(ScriptsDecide(decide));
    }

    /// Makes `player` act `name` out, within the emote's own rule, or says why not.
    pub(crate) fn play(&mut self, player: Entity, name: &str) -> Result<(), &'static str> {
        let name = EmoteName::new(name).ok_or("no pack has it")?;
        let Ok((mut asked, state, action, mut emote, dead)) = self.players.get_mut(player) else {
            return Err("the player acts no emote out");
        };
        if dead {
            return Err("the player is dead");
        }
        let played = asked.start(name, *self.tick, state, action, &self.rules, *self.limits)?;
        emote.played = Some(played);
        Ok(())
    }

    /// Offers `player` those emotes alone, in that order.
    pub(crate) fn offer(&mut self, player: Entity, names: &[String]) -> Result<(), &'static str> {
        if names.len() > MAX_OFFERED_EMOTES {
            return Err("too many emotes to offer");
        }
        let offered = (names.iter())
            .map(|name| {
                EmoteName::new(name).filter(|name| self.rules.0.get(name.as_str()).is_some())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("no pack has one of the emotes")?;
        let Ok((mut asked, ..)) = self.players.get_mut(player) else {
            return Err("the player acts no emote out");
        };
        if asked.offered.as_ref() != Some(&offered) {
            asked.offered = Some(offered);
            asked.untold = true;
        }
        Ok(())
    }
}

/// Sends each client the offer made to its player, once a cooldown at most: a script that
/// changes it at every tick sends no more for that.
pub(crate) fn tell_offers(
    tick: Res<'_, Tick>,
    limits: Res<'_, EmoteLimits>,
    mut players: Query<'_, '_, (&mut AskedEmote, &ControlledBy)>,
    mut links: Query<'_, '_, (&mut MessageSender<WorldToClient>, Option<&ChunkStream>)>,
) {
    for (mut asked, controlled) in &mut players {
        let since = |told: Tick| tick.0.saturating_sub(told.0);
        // Read first: a mutable access marks it changed.
        if !asked.untold || asked.told.is_some_and(|told| since(told) < limits.cooldown) {
            continue;
        }
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        asked.untold = false;
        asked.told = Some(*tick);
        if let Some(emotes) = asked.offered.clone().and_then(BoundedList::new) {
            sender.send::<WorldChannel>(WorldToClient::EmotesOffered { emotes });
        }
    }
}

/// At least one.
fn ticks(ms: u32) -> u32 {
    (ms.saturating_mul(TICK_HZ) / 1000).max(1)
}

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, AskedEmote>();
    // Every tick, those simulated together in a late frame included, after its movement.
    app.init_resource::<EmoteLimits>()
        .init_resource::<EmoteRules>()
        .init_resource::<ScriptsDecide>()
        // What a player does ends what it plays, in the same tick.
        .add_systems(
            FixedPostUpdate,
            play_emotes
                .after(crate::consuming::Consumes)
                .after(crate::item_use::Uses),
        );
}

/// Answers what players asked and ends what is over. Beside it only [`Emoting::play`] writes
/// `PlayerEmote`: what changes nothing is not sent.
pub(crate) fn play_emotes(
    tick: Res<'_, Tick>,
    rules: Res<'_, EmoteRules>,
    limits: Res<'_, EmoteLimits>,
    decide: Res<'_, ScriptsDecide>,
    mut commands: Commands<'_, '_>,
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &mut AskedEmote,
            &MoveState,
            &PlayerAction,
            &mut PlayerEmote,
            Has<Dead>,
        ),
    >,
) {
    for (player, mut asked, state, action, mut emote, dead) in &mut players {
        if let Some(played) = &emote.played {
            let over = asked.ends.is_some_and(|ends| tick.0 >= ends)
                || played.ends_in(state)
                || action.act.shows_at(*tick)
                || asked.done != (action.broken, action.used)
                || dead;
            if over {
                emote.played = None;
            }
        }
        // Read first: a mutable access marks it changed.
        if !asked.is_due(*tick) {
            continue;
        }
        let Some(name) = asked.pending.take().and_then(|(_, emote)| emote) else {
            // Its player may always stop.
            emote.set_if_neq(PlayerEmote::default());
            continue;
        };
        let answered = if dead {
            Err("its player is dead")
        } else if !asked.may_pick(&name) {
            Err("its player is not offered it")
        } else if decide.0 {
            (asked.relay(&name, *tick, &rules, *limits)).map(|()| {
                commands.trigger(EmoteAsked {
                    player,
                    emote: name,
                });
            })
        } else {
            (asked.start(name, *tick, state, action, &rules, *limits))
                .map(|played| emote.played = Some(played))
        };
        if let Err(reason) = answered {
            asked.refused = asked.refused.saturating_add(1);
            debug!(?player, reason, "emote refused");
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use game_content::emotes::EmoteRule;
    use game_net::Act;
    use game_protocol::MoveInput;

    use super::*;

    const WAVE: &str = "ns:wave";
    const SIT: &str = "ns:sit";
    const BOW: &str = "ns:bow";

    /// A player standing on the ground, in a world with three emotes.
    struct Game {
        app: App,
        player: Entity,
    }

    impl Game {
        fn new() -> Self {
            let mut app = App::new();
            app.init_resource::<Tick>().add_plugins(plugin);
            let rule = |lasts_ms, while_moving| EmoteRule {
                lasts_ms,
                while_moving,
            };
            let emotes = [
                (WAVE, rule(None, true)),
                (SIT, rule(None, false)),
                (BOW, rule(Some(1000), false)),
            ];
            app.insert_resource(EmoteRules(
                (emotes.into_iter())
                    .map(|(name, rule)| (name.to_owned(), rule))
                    .collect(),
            ));
            let stands = MoveState {
                on_ground: true,
                ..MoveState::default()
            };
            let player = (AskedEmote::default(), stands, PlayerAction::default());
            let player = app.world_mut().spawn(player).id();
            let mut game = Self { app, player };
            game.steps(1);
            game
        }

        /// Runs ticks; how many of them changed what is played.
        fn steps(&mut self, ticks: u32) -> u32 {
            (0..ticks)
                .map(|_| {
                    let world = self.app.world_mut();
                    world.resource_mut::<Tick>().0 += 1;
                    world.clear_trackers();
                    world.run_schedule(FixedPostUpdate);
                    let emote = world.entity(self.player).get_ref::<PlayerEmote>();
                    u32::from(emote.unwrap().is_changed())
                })
                .sum()
        }

        fn ask(&mut self, name: Option<&str>) {
            let name = name.map(|name| EmoteName::new(name).unwrap());
            let now = *self.app.world().resource::<Tick>();
            self.get::<AskedEmote>().ask(now, name);
        }

        fn get<T: Component<Mutability = bevy::ecs::component::Mutable>>(&mut self) -> Mut<'_, T> {
            self.app.world_mut().get_mut::<T>(self.player).unwrap()
        }

        fn played(&self) -> Option<&str> {
            let emote = self.app.world().get::<PlayerEmote>(self.player).unwrap();
            emote.played.as_ref().map(|played| played.emote.as_str())
        }

        /// Starts `name` once the last one's cooldown is past.
        fn play(&mut self, name: &str) {
            self.steps(DEFAULT_EMOTE_COOLDOWN_TICKS);
            self.ask(Some(name));
            self.steps(1);
            assert_eq!(self.played(), Some(name));
        }
    }

    #[test]
    fn an_emote_lasts_its_time_or_until_it_is_ended() {
        let mut game = Game::new();
        game.play(BOW);
        assert_eq!(game.steps(TICK_HZ - 1), 0, "one start is sent once");
        assert_eq!(game.played(), Some(BOW));
        assert_eq!(game.steps(1), 1);
        assert_eq!(game.played(), None);

        game.play(SIT);
        assert_eq!(game.steps(10_000), 0);
        game.play(WAVE);
        game.ask(None);
        assert_eq!(game.steps(1), 1);
        assert_eq!(game.played(), None);
        game.ask(None);
        assert_eq!(game.steps(1), 0, "nothing to end");
    }

    #[test]
    fn what_no_pack_has_or_comes_too_soon_is_refused() {
        let mut game = Game::new();
        game.ask(Some("ns:none"));
        assert_eq!(game.steps(1), 0);
        assert_eq!(game.get::<AskedEmote>().refused, 1);
        game.play(SIT);
        // Asked at every tick, it starts once a cooldown, whatever is ended in between.
        let asked = 10 * DEFAULT_EMOTE_COOLDOWN_TICKS;
        let changes: u32 = (0..asked)
            .map(|tick| {
                game.ask((tick % 2 == 0).then_some(WAVE));
                game.steps(1)
            })
            .sum();
        assert!(changes <= 2 * 11, "{changes}");
        assert!(game.get::<AskedEmote>().refused > 60);
    }

    #[test]
    fn moving_ends_what_is_played_still_and_nothing_else() {
        let walks = |game: &mut Game, buttons| game.get::<MoveState>().prev_buttons = buttons;
        let mut game = Game::new();
        game.play(SIT);
        walks(&mut game, MoveInput::FORWARD);
        game.steps(1);
        assert_eq!(game.played(), None);
        game.steps(DEFAULT_EMOTE_COOLDOWN_TICKS);
        game.ask(Some(SIT));
        assert_eq!(game.steps(1), 0, "it walks");
        game.play(WAVE);
        game.get::<MoveState>().on_ground = false;
        assert_eq!(game.steps(100), 0);
        assert_eq!(game.played(), Some(WAVE));
        walks(&mut game, 0);
        game.ask(Some(SIT));
        assert_eq!(game.steps(1), 0, "it falls");
        assert_eq!(game.played(), Some(WAVE), "a refusal ends nothing");
    }

    /// Its client leads: what it did before asking is not simulated here yet.
    #[test]
    fn a_request_waits_for_its_clients_tick() {
        let mut game = Game::new();
        game.steps(DEFAULT_EMOTE_COOLDOWN_TICKS);
        game.get::<MoveState>().prev_buttons = MoveInput::FORWARD;
        game.get::<PlayerAction>().used = 1;
        let ahead = |game: &Game, by| Tick(game.app.world().resource::<Tick>().0 + by);
        let tick = ahead(&game, 3);
        game.get::<AskedEmote>().ask(tick, EmoteName::new(SIT));
        assert_eq!(game.steps(3), 0);
        // It had stopped, and placed a block, by then.
        game.get::<MoveState>().prev_buttons = 0;
        game.get::<PlayerAction>().used = 2;
        assert_eq!(game.steps(2), 1);
        assert_eq!(game.played(), Some(SIT));
        assert_eq!(game.get::<AskedEmote>().refused, 0);

        // A tick no client leads by is not waited for.
        game.steps(DEFAULT_EMOTE_COOLDOWN_TICKS);
        let tick = ahead(&game, 10_000);
        game.get::<AskedEmote>().ask(tick, EmoteName::new(WAVE));
        game.steps(1);
        assert_eq!(game.played(), Some(WAVE));
    }

    #[test]
    fn what_the_hands_do_ends_it() {
        for name in [WAVE, SIT, BOW] {
            let mut game = Game::new();
            let now = *game.app.world().resource::<Tick>();
            game.get::<PlayerAction>().act = Act::mining(now, 5);
            game.ask(Some(name));
            assert_eq!(game.steps(1), 0, "it mines");
            // One that never says it stopped.
            game.steps(5 + Act::MINING_KEPT_TICKS);
            game.play(name);
            let now = *game.app.world().resource::<Tick>();
            game.get::<PlayerAction>().act = Act::mining(now, 5);
            game.steps(1);
            assert_eq!(game.played(), None);

            game.get::<PlayerAction>().act = Act::Nothing;
            game.play(name);
            game.get::<PlayerAction>().used = 1;
            game.steps(1);
            assert_eq!(game.played(), None);
            game.play(name);
            game.get::<PlayerAction>().broken = 1;
            game.steps(1);
            assert_eq!(game.played(), None);
        }
    }

    /// What the scripts were told a player asked for.
    #[derive(Resource, Default)]
    struct Told(Vec<EmoteName>);

    fn record(asked: On<'_, '_, EmoteAsked>, mut told: ResMut<'_, Told>) {
        told.0.push(asked.emote.clone());
    }

    #[test]
    fn a_script_that_decides_is_told_and_only_it_plays() {
        let mut game = Game::new();
        game.app.init_resource::<Told>().add_observer(record);
        game.app.world_mut().resource_mut::<ScriptsDecide>().0 = true;
        game.ask(Some(WAVE));
        game.steps(1);
        assert_eq!(game.played(), None);
        game.ask(Some(WAVE));
        game.steps(1);
        let told = &game.app.world().resource::<Told>().0;
        assert_eq!(told.len(), 1, "no more often than an emote starts");

        let player = game.player;
        let played = game
            .app
            .world_mut()
            .run_system_once(move |mut emoting: Emoting<'_, '_>| emoting.play(player, BOW));
        assert_eq!(played.unwrap(), Ok(()));
        assert_eq!(game.played(), Some(BOW));
        // Its player may always stop.
        game.ask(None);
        game.steps(1);
        assert_eq!(game.played(), None);
    }

    #[test]
    fn a_player_offered_a_list_plays_nothing_else() {
        let mut game = Game::new();
        let player = game.player;
        let offer = |game: &mut Game, names: Vec<String>| {
            let world = game.app.world_mut();
            (world
                .run_system_once(move |mut emoting: Emoting<'_, '_>| emoting.offer(player, &names)))
            .unwrap()
        };
        assert!(offer(&mut game, vec!["ns:none".to_owned()]).is_err());
        let many = vec![WAVE.to_owned(); MAX_OFFERED_EMOTES + 1];
        assert!(offer(&mut game, many).is_err());
        assert_eq!(offer(&mut game, vec![SIT.to_owned()]), Ok(()));
        game.ask(Some(WAVE));
        game.steps(1);
        assert_eq!(game.played(), None);
        game.play(SIT);
    }

    /// A name the content accepts is one the wire carries.
    #[test]
    fn names_have_one_bound() {
        assert_eq!(
            game_content::emotes::MAX_EMOTE_NAME_BYTES,
            game_protocol::MAX_EMOTE_NAME_BYTES
        );
    }
}
