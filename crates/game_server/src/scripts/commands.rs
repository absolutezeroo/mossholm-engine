//! What is known of each command a script may ask, before it is made and after: how scripts name it, what a
//! refusal of it tells, what it costs, what it changes that scripts read. One `match` says it all: a
//! command that is new to the API does not compile until all of it is said here.
//!
//! How a command is made is not here ([`super::run`], [`super::items`]...).

use game_script::{Command, Pos, ServerRefusedEvent};

/// The commands a tick counts for one that copies or reads many stacks or rows, or tries a body in the land.
const HEAVY: usize = 16;

/// What a command changes of what the next handler reads, beside the world itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Effect {
    /// Nothing the server has to lend or copy again for it.
    Other,
    /// Stacks, in the inventory of the player it names if it names one: it is with the others of its call where
    /// those are made whole or not at all.
    Stacks,
    /// What waits for its player, which comes in its inventory: made alone, whatever its call makes together.
    Waiting,
    /// The mode of its player, whose stacks may be exchanged for others.
    Mode,
    /// The gauges or the statuses of its player.
    Vitals,
    /// The hour or the weather.
    Sky,
}

/// A command as the run of a tick knows it.
#[derive(Clone, Copy, Debug)]
pub(super) struct About<'a> {
    /// `module.name`, as a script writes it.
    command: &'static str,
    /// The player it is about.
    player: Option<u32>,
    at: Option<Pos>,
    /// Where it is: the realm it is made in is that of all it names ([`Self::place`]).
    place: Place,
    /// The block, the item, the screen... it names.
    name: Option<&'a str>,
    count: Option<u32>,
    /// What it counts for against the commands of a tick.
    pub cost: usize,
    pub effect: Effect,
}

/// What says which realm a command is made in.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Place {
    /// Two cells at most, and a realm named by itself.
    pub cells: [Option<Pos>; 2],
    pub realm: Option<u32>,
    /// A creature or a stack that lies, where that is.
    pub creature: Option<u32>,
    pub stack: Option<u32>,
    /// Who it leaves from when no cell is said.
    pub from: Option<u32>,
}

impl<'a> About<'a> {
    fn new(command: &'static str) -> Self {
        Self {
            command,
            player: None,
            at: None,
            place: Place::default(),
            name: None,
            count: None,
            cost: 1,
            effect: Effect::Other,
        }
    }

    fn stacks(command: &'static str) -> Self {
        Self::new(command).does(Effect::Stacks)
    }

    fn does(self, effect: Effect) -> Self {
        Self { effect, ..self }
    }

    fn player(self, player: u32) -> Self {
        Self {
            player: Some(player),
            ..self
        }
    }

    fn at(self, at: Pos) -> Self {
        Self {
            at: Some(at),
            ..self.within(at)
        }
    }

    /// It is about the cell `at` too.
    fn within(mut self, at: Pos) -> Self {
        let [first, second] = &mut self.place.cells;
        *(if first.is_none() { first } else { second }) = Some(at);
        self
    }

    /// It is made in `realm`, the main one without.
    fn in_realm(mut self, realm: Option<u32>) -> Self {
        self.place.realm = realm;
        self
    }

    fn creature(mut self, id: u32) -> Self {
        self.place.creature = Some(id);
        self
    }

    fn stack(mut self, id: u32) -> Self {
        self.place.stack = Some(id);
        self
    }

    fn named(self, name: &'a str) -> Self {
        Self {
            name: Some(name),
            ..self
        }
    }

    fn count(self, count: u32) -> Self {
        Self {
            count: Some(count),
            ..self
        }
    }

    fn heavy(self) -> Self {
        Self {
            cost: HEAVY,
            ..self
        }
    }

    /// What is known of `command`.
    pub fn of(command: &'a Command) -> Self {
        use Effect::{Mode, Sky, Vitals};
        match command {
            Command::BlocksSet(set) => Self::new("blocks.set").at(set.at).named(&set.block),
            Command::BlocksSetData(set) => Self::new("blocks.set_data").at(set.at),
            Command::BlocksSetLabel(set) => Self::new("blocks.set_label").at(set.at),
            Command::BlocksRefuse(_) => Self::new("blocks.refuse"),
            Command::PlayersSend(send) => Self::new("players.send")
                .player(send.player)
                .named(&send.realm),
            Command::PlayersRefuse(_) => Self::new("players.refuse"),
            // A land is made for it, or a row read.
            Command::RealmsOpen(open) => Self::new("realms.open").named(&open.realm).heavy(),
            Command::RealmsClose(close) => Self::new("realms.close").named(&close.realm),
            Command::HeldGive(give) => Self::new("held.give")
                .player(give.player)
                .does(Effect::Waiting),
            Command::PlayersTell(tell) => Self::new("players.tell").player(tell.player),
            Command::PlayersTeleport(to) => {
                Self::new("players.teleport").player(to.player).at(to.at)
            }
            Command::ItemsGive(give) => Self::stacks("items.give")
                .player(give.player)
                .named(&give.item)
                .count(give.count),
            Command::ItemsTake(take) => Self::stacks("items.take")
                .player(take.player)
                .named(&take.item)
                .count(take.count),
            Command::ItemsTakeSlot(take) => Self::stacks("items.take_slot")
                .player(take.player)
                .count(take.count),
            Command::ItemsSetData(set) => Self::stacks("items.set_data").player(set.player),
            Command::ItemsImprove(improve) => Self::stacks("items.improve")
                .player(improve.player)
                .named(&improve.name),
            Command::ItemsMend(mend) => Self::stacks("items.mend")
                .player(mend.player)
                .count(mend.uses),
            Command::ItemsSetLabel(set) => Self::stacks("items.set_label").player(set.player),
            // A craft reads all that is held.
            Command::ItemsCraft(craft) => Self::stacks("items.craft")
                .player(craft.player)
                .named(&craft.recipe)
                .count(craft.times)
                .heavy(),
            // A move in or out of a holder copies all it holds, which may be a thousand stacks.
            Command::ItemsPutInside(put) => Self::stacks("items.put_inside")
                .player(put.player)
                .count(put.count)
                .heavy(),
            Command::ItemsTakeInside(take) => Self::stacks("items.take_inside")
                .player(take.player)
                .count(take.count)
                .heavy(),
            Command::ItemsRefuse(_) => Self::new("items.refuse"),
            Command::ItemsGiveMore(more) => Self::new("items.give_more")
                .named(&more.item)
                .count(more.count),
            Command::ItemsGiveLess(less) => Self::new("items.give_less")
                .named(&less.item)
                .count(less.count),
            Command::CreaturesRefuse(_) => Self::new("creatures.refuse"),
            Command::ContainersLoad(load) => Self::new("containers.load").at(load.at),
            Command::ContainersGive(give) => Self::stacks("containers.give")
                .at(give.at)
                .named(&give.item)
                .count(give.count),
            Command::ContainersTake(take) => Self::stacks("containers.take")
                .at(take.at)
                .named(&take.item)
                .count(take.count),
            Command::ContainersTakeSlot(take) => Self::stacks("containers.take_slot")
                .at(take.at)
                .count(take.count),
            Command::ContainersSetData(set) => Self::stacks("containers.set_data").at(set.at),
            Command::ContainersImprove(improve) => Self::stacks("containers.improve")
                .at(improve.at)
                .named(&improve.name),
            Command::ContainersMend(mend) => {
                Self::stacks("containers.mend").at(mend.at).count(mend.uses)
            }
            Command::ContainersSetLabel(set) => Self::stacks("containers.set_label").at(set.at),
            Command::ContainersCraft(craft) => Self::stacks("containers.craft")
                .at(craft.at)
                .named(&craft.recipe)
                .count(craft.times)
                .heavy(),
            Command::ContainersPutInside(put) => Self::stacks("containers.put_inside")
                .at(put.at)
                .count(put.count)
                .heavy(),
            Command::ContainersTakeInside(take) => Self::stacks("containers.take_inside")
                .at(take.at)
                .count(take.count)
                .heavy(),
            Command::ContainersDeposit(moved) => Self::stacks("containers.deposit")
                .player(moved.player)
                .at(moved.at)
                .named(&moved.item)
                .count(moved.count),
            Command::ContainersWithdraw(moved) => Self::stacks("containers.withdraw")
                .player(moved.player)
                .at(moved.at)
                .named(&moved.item)
                .count(moved.count),
            Command::ContainersRefuse(_) => Self::new("containers.refuse"),
            Command::FluidsPut(put) => Self::new("fluids.put")
                .at(put.at)
                .named(&put.fluid)
                .count(put.amount),
            Command::FluidsTake(take) => Self::new("fluids.take")
                .at(take.at)
                .named(&take.fluid)
                .count(take.amount),
            Command::FluidsMove(moved) => Self::new("fluids.move")
                .at(moved.at)
                .within(moved.to)
                .count(moved.amount),
            Command::GroundRefuse(_) => Self::new("ground.refuse"),
            Command::ProjectilesRefuse(_) => Self::new("projectiles.refuse"),
            // A look at the ground copies what lies in a chunk.
            Command::GroundDrop(drop) => Self::stacks("ground.drop")
                .at(drop.at)
                .named(&drop.item)
                .count(drop.count)
                .heavy(),
            Command::GroundTake(take) => Self::stacks("ground.take")
                .stack(take.id)
                .count(take.count)
                .heavy(),
            Command::GroundStore(store) => Self::stacks("ground.store")
                .stack(store.id)
                .at(store.at)
                .count(store.count)
                .heavy(),
            Command::GroundGive(give) => Self::stacks("ground.give")
                .stack(give.id)
                .player(give.player)
                .count(give.count)
                .heavy(),
            Command::GroundSetGathered(set) => {
                Self::stacks("ground.set_gathered").stack(set.id).heavy()
            }
            Command::GroundEjectContainer(eject) => Self::stacks("ground.eject_container")
                .at(eject.at)
                .within(eject.to)
                .count(eject.count)
                .heavy(),
            Command::GroundEjectPlayer(eject) => Self::stacks("ground.eject_player")
                .player(eject.player)
                .within(eject.to)
                .count(eject.count)
                .heavy(),
            Command::ParticlesEmit(emit) => {
                Self::new("particles.emit").at(emit.at).named(&emit.effect)
            }
            Command::SoundsPlay(play) => Self::new("sounds.play").at(play.at).named(&play.sound),
            Command::TimeSet(set) => Self::new("time.set").in_realm(set.realm).does(Sky),
            Command::TimeSetRate(set) => Self::new("time.set_rate").in_realm(set.realm).does(Sky),
            Command::WeatherSet(set) => Self::new("weather.set")
                .in_realm(set.realm)
                .named(&set.weather)
                .does(Sky),
            Command::WeatherFree(free) => Self::new("weather.free").in_realm(free.realm).does(Sky),
            Command::AreasProtect(area) => Self::new("areas.protect")
                .within(area.first)
                .within(area.second)
                .named(&area.name),
            Command::AreasRelease(area) => Self::new("areas.release").named(&area.name),
            Command::ScreensOpen(open) => Self::new("screens.open")
                .player(open.player)
                .named(&open.screen),
            Command::ScreensClose(close) => Self::new("screens.close")
                .player(close.player)
                .named(&close.screen),
            Command::ScreensSetNumber(set) => Self::new("screens.set_number")
                .player(set.player)
                .named(&set.name),
            Command::ScreensSetFlag(set) => Self::new("screens.set_flag")
                .player(set.player)
                .named(&set.name),
            Command::ScreensSetText(set) => Self::new("screens.set_text")
                .player(set.player)
                .named(&set.name),
            Command::ScreensSetItem(set) => Self::new("screens.set_item")
                .player(set.player)
                .named(&set.name),
            Command::ScreensSetInput(set) => Self::new("screens.set_input")
                .player(set.player)
                .named(&set.name),
            Command::ScreensRefuseOption(set) => Self::new("screens.refuse_option")
                .player(set.player)
                .named(&set.name),
            Command::ScreensAllowOption(set) => Self::new("screens.allow_option")
                .player(set.player)
                .named(&set.name),
            Command::ScreensShowList(show) => Self::new("screens.show_list")
                .player(show.player)
                .named(&show.list),
            Command::DisplaysShow(show) => Self::new("displays.show")
                .player(show.player)
                .named(&show.screen),
            Command::DisplaysHide(hide) => Self::new("displays.hide")
                .player(hide.player)
                .named(&hide.screen),
            Command::DisplaysSetNumber(set) => Self::new("displays.set_number")
                .player(set.player)
                .named(&set.name),
            Command::DisplaysSetFlag(set) => Self::new("displays.set_flag")
                .player(set.player)
                .named(&set.name),
            Command::DisplaysSetText(set) => Self::new("displays.set_text")
                .player(set.player)
                .named(&set.name),
            Command::ListsCreate(create) => Self::new("lists.create").named(&create.source),
            Command::ListsAllow(allow) => Self::new("lists.allow")
                .player(allow.player)
                .named(&allow.source),
            Command::ListsForbid(forbid) => Self::new("lists.forbid")
                .player(forbid.player)
                .named(&forbid.source),
            // Each may hold some hundred rows, read, written and compared.
            Command::ListsSet(set) => Self::new("lists.set").named(&set.source).heavy(),
            Command::ListsRemove(remove) => Self::new("lists.remove").named(&remove.source).heavy(),
            Command::ListsDrop(drop) => Self::new("lists.drop").named(&drop.source),
            Command::GaugesAdd(add) => Self::new("gauges.add")
                .player(add.player)
                .named(&add.gauge)
                .does(Vitals),
            Command::GaugesSet(set) => Self::new("gauges.set")
                .player(set.player)
                .named(&set.gauge)
                .does(Vitals),
            Command::StatusesGive(give) => Self::new("statuses.give")
                .player(give.player)
                .named(&give.status)
                .does(Vitals),
            Command::StatusesTake(take) => Self::new("statuses.take")
                .player(take.player)
                .named(&take.status)
                .does(Vitals),
            Command::HarmsDeal(deal) => Self::new("harms.deal")
                .player(deal.player)
                .named(&deal.harm)
                .does(Vitals),
            Command::TransactionsOpen(open) => Self {
                player: open.player,
                ..Self::new("transactions.open").named(&open.tag)
            },
            Command::ModsSend(send) => Self::new("mods.send").named(&send.to),
            // An exchange moves and records every stack.
            Command::ModesSet(set) => Self::new("modes.set")
                .player(set.player)
                .named(&set.mode)
                .does(Mode)
                .heavy(),
            // Its body is tried in the land, and its row written.
            Command::CreaturesSpawn(spawn) => Self::new("creatures.spawn")
                .at(spawn.at)
                .named(&spawn.kind)
                .heavy(),
            Command::CreaturesRemove(remove) => Self::new("creatures.remove").creature(remove.id),
            Command::CreaturesHarm(harm) => Self {
                player: harm.by,
                ..Self::new("creatures.harm")
                    .creature(harm.id)
                    .named(&harm.harm)
            },
            Command::CreaturesSetData(set) => Self::new("creatures.set_data").creature(set.id),
            Command::CreaturesAdd(add) => Self::new("creatures.add")
                .creature(add.id)
                .named(&add.gauge),
            Command::CreaturesRequestDeed(request) => {
                let about = Self::new("creatures.request_deed")
                    .creature(request.id)
                    .named(&request.deed);
                Self {
                    player: request.player,
                    ..request.at.map_or(about, |at| about.within(at))
                }
            }
            Command::CreaturesSetTrust(set) => Self::new("creatures.set_trust")
                .creature(set.id)
                .player(set.player),
            Command::CreaturesGiveStatus(give) => {
                (Self::new("creatures.give_status").creature(give.id)).named(&give.status)
            }
            Command::CreaturesTakeStatus(take) => {
                (Self::new("creatures.take_status").creature(take.id)).named(&take.status)
            }
            Command::ProjectilesLaunch(launch) => {
                let mut about = Self::new("projectiles.launch").named(&launch.projectile);
                about.place.from = launch.by;
                Self {
                    player: launch.by,
                    ..launch.at.map_or(about, |at| about.at(at))
                }
            }
            Command::EmotesPlay(play) => Self::new("emotes.play")
                .player(play.player)
                .named(&play.emote),
            Command::EmotesOffer(offer) => Self::new("emotes.offer").player(offer.player),
        }
    }

    /// What says which realm it is made in: the main one when nothing does.
    pub fn place(&self) -> Place {
        self.place
    }

    /// The player whose inventory it changes: the server has to hold that inventory while it is made.
    pub fn touched_player(&self) -> Option<u32> {
        (self.player)
            .filter(|_| matches!(self.effect, Effect::Stacks | Effect::Mode | Effect::Waiting))
    }

    /// The player whose gauges or statuses it changes.
    pub fn changed_vitals(&self) -> Option<u32> {
        self.player.filter(|_| self.effect == Effect::Vitals)
    }

    /// What the script that asked it is told when it is not made.
    pub fn refused(&self, why: String) -> ServerRefusedEvent {
        ServerRefusedEvent {
            command: self.command.to_owned(),
            why,
            player: self.player,
            at: self.at,
            name: self.name.map(str::to_owned),
            count: self.count,
        }
    }
}

#[cfg(test)]
mod tests;
