//! Each command that a script asked, judged as a player's action would be, and made or refused: in the realm of the place it
//! names, the main one when it names none ([`Makes::realm_of`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::realms::MAIN_REALM;
use game_content::screens::ValueKind;
use game_persistence::{MAX_REALM_MEMBERS, ModSpace, ModWrite, RealmId};
use game_protocol::{
    EffectName, ParticlesStarted, PlayerId, ScreenValue, SoundName, SoundStarted, StartsAt,
};
use game_script::{
    AreasProtectCommand, Asked, BlocksSetCommand, Command, PlayersTeleportCommand, Pos, read_scalar,
};
use game_sim::{Blocks, Items};
use game_voxel::{Aabb, BlockRegistry};

use super::super::block_data::{BlockWrites, Planned};
use super::super::commands::{About, Effect, Place};
use super::super::containers::ScriptContainers;
use super::super::creatures::{Ground, ScriptCreatures};
use super::super::flights::ScriptFlights;
use super::super::items::{Hands, Written};
use super::super::lone::{MainAlone, NOT_SET};
use super::super::sky::{NOT_OPEN, Sky};
use super::super::tell::Lines;
use super::super::world::{Land, Lent, Looked, Waits};
use super::super::{Happened, Heard, ScriptSettings, hear, lists, pack_of, screens};
use super::present::{ELSEWHERE, GONE, Present};
use super::together::{Refused, Together};
use super::{SetBlock, block_pos, feet_of};
use crate::edit::{FlowContext, FrameEdits};
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::emotes::Emoting;
use crate::gauges::Moment;
use crate::inventory::{Changes, ItemSystem};
use crate::mechanisms::BlockScripts;
use crate::mode_switch::ModeSwitch;
use crate::passage::{BACK, Destination, Going, goes};
use crate::protected::{Area, AreaRules, ChangesAreas};
use crate::realm::{RealmFile, RealmKey, Realms};
use crate::realms::{RealmLimits, RealmName, WorldRealms};
use crate::session::{Placing, put_at};
use crate::waiting::Waiting;
use crate::world::{
    ChunkGenerator, ModifiedCaps, RealmChunks, RealmChunksItem, WorldClock, WorldLimits,
    ticks_since,
};

/// Why a pack changes nothing out of the main realm.
const KNOWS_NONE: &str = "the pack does not say `realms: true`: it knows the main realm alone";
/// Why one that no file has made on demand is not found by a key.
const NO_KEY: &str = "there is one of that realm: it has no key";
/// Why a pack does nothing with one made on demand for another.
const NOT_MINE: &str = "a realm made on demand is made and ended by the scripts of its own pack";
/// Why nobody is put in a cell that is of no land.
const PAST_EXTENT: &str = "the cell is past how far that realm goes";
/// Why what is made together, or about two places, is not.
const TWO_REALMS: &str = "what it names is in two realms";

/// What the commands change of a realm, beside what the other parameters of the run hold.
#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct MadeLand {
    pub chunks: RealmChunks,
    pub frame: &'static mut FrameEdits,
    particles: &'static mut ParticlesAsked,
    sounds: &'static mut SoundsAsked,
    pub generator: Option<&'static ChunkGenerator>,
    pub file: Option<&'static RealmFile>,
    pub key: Option<&'static RealmKey>,
}

/// All that the commands change, and that is lent to the scripts in between.
#[derive(SystemParam)]
pub(in crate::scripts) struct Makes<'w, 's> {
    pub(super) lands: Realms<'w, 's, MadeLand>,
    pub(super) present: Present<'w, 's>,
    pub(super) inventories: ItemSystem<'w, 's>,
    pub(super) containers: ScriptContainers<'w, 's>,
    pub(super) writes: BlockWrites<'w, 's>,
    pub(super) creatures: ScriptCreatures<'w, 's>,
    flights: ScriptFlights<'w, 's>,
    pub(super) sky: Sky<'w, 's>,
    areas: ChangesAreas<'w, 's>,
    pub(super) lines: ResMut<'w, Lines>,
    /// The two look at what a player is at.
    pub(super) at: ParamSet<'w, 's, (Emoting<'w, 's>, ModeSwitch<'w, 's>)>,
    pub(super) blocks: Res<'w, Blocks>,
    pub(super) items: Option<Res<'w, Items>>,
    pub(super) settings: Res<'w, ScriptSettings>,
    world_limits: Res<'w, WorldLimits>,
    pub(super) tick: Res<'w, game_sim::Tick>,
    pub(super) clock: Res<'w, WorldClock>,
    pub(super) realms: Option<ResMut<'w, WorldRealms>>,
    waits: Query<'w, 's, &'static mut Waiting>,
    sends: Sends<'w, 's>,
    alone: Option<Res<'w, MainAlone>>,
    commands: Commands<'w, 's>,
}

/// The players that go to other realms.
#[derive(SystemParam)]
struct Sends<'w, 's> {
    limits: Option<Res<'w, RealmLimits>>,
    going: Query<'w, 's, &'static Going>,
    /// When scripts last sent each player to another realm, for as long as it matters.
    last: Local<'s, BTreeMap<u32, game_sim::Tick>>,
}

/// What goes on from one command of a run to the next.
pub(super) struct Made<'a> {
    pub looked: &'a mut Looked,
    /// The packs that know of other realms than the main one.
    pub know_realms: &'a BTreeSet<String>,
    /// What the packs wrote in this tick, and what one may.
    pub written: &'a mut (Written, usize),
    /// The boxes of the players of each realm where a block was to be set: no block is set in them.
    pub boxes: &'a mut BTreeMap<RealmId, Vec<Aabb>>,
    /// What scripts are told of the creatures they asked for, heard at the next run.
    pub creatures_made: &'a mut Vec<Happened>,
    /// The realms whose blocks may have changed.
    pub changed: &'a mut BTreeSet<RealmId>,
}

impl Made<'_> {
    pub(super) fn knows_realms(&self, asked: &Asked) -> bool {
        self.know_realms.contains(pack_of(&asked.script))
    }
}

/// What the flow and the blocks set are written to.
fn context<'c>(
    chunks: &'c mut RealmChunksItem<'_, '_>,
    registry: &'c BlockRegistry,
    caps: ModifiedCaps,
    now: u32,
) -> FlowContext<'c> {
    FlowContext {
        world: &mut chunks.world,
        registry,
        residency: &mut chunks.residency,
        caps,
        messages: &mut chunks.messages,
        now,
    }
}

impl Makes<'_, '_> {
    /// Has `heard` take what was done in `realm` and the stacks that came to rest there.
    pub(super) fn take_heard(
        &mut self,
        realm: RealmId,
        heard: &mut Heard,
        scripted: Option<&BlockScripts>,
    ) {
        let rested = self.inventories.take_rested(realm);
        let Some(mut there) = self.lands.get_mut(realm) else {
            return;
        };
        heard.take_deeds(realm, &mut there.frame);
        if let Some(scripted) = scripted.filter(|_| !rested.is_empty()) {
            hear::rested(heard, &self.blocks, &there.chunks.world, scripted, rested);
        }
    }

    /// What scripts read of `realm`, of which nothing is lent yet.
    pub(super) fn land(&mut self, realm: RealmId, now: u64) -> Land {
        let (data, networks) = self.writes.shared(realm);
        let there = self.lands.get(realm);
        let (generator, file, key) = there.map_or((None, None, None), |there| {
            (
                there.generator.cloned(),
                there.file.and_then(|file| file.0.clone()),
                there.key.map(|key| Arc::clone(&key.0)),
            )
        });
        Land {
            lent: Lent::default(),
            data,
            networks,
            generator,
            sky: self.sky.view(realm, now),
            file,
            key,
        }
    }

    /// Moves what the scripts read out of the realms of `looked`, marking nothing as changed. Nothing may look at them before
    /// [`Self::take_back`].
    pub(super) fn lend(&mut self, looked: &mut Looked) {
        for (realm, land) in looked.lands.iter_mut() {
            let (world, messages) = match self.lands.get_mut(realm) {
                Some(mut there) => {
                    let world = &mut there.chunks.world.bypass_change_detection().0;
                    let messages = there.chunks.messages.bypass_change_detection();
                    (std::mem::take(world), std::mem::take(messages))
                }
                None => Default::default(),
            };
            land.lent = Lent {
                world,
                messages,
                containers: self.containers.lend(realm),
                fluids: self.writes.lend(realm),
                ground: self.inventories.lend_ground(realm),
                creatures: self.creatures.lend(realm),
            };
        }
        looked.lists = std::mem::take(self.present.lists.bypass_change_detection());
    }

    /// Puts everything back where [`Self::lend`] found it.
    pub(super) fn take_back(&mut self, looked: &mut Looked) {
        for (realm, land) in looked.lands.iter_mut() {
            // Without `..`: what is lent and not given back is lost, so a new field has to be named here.
            let Lent {
                world,
                messages,
                containers,
                fluids,
                ground,
                creatures,
            } = std::mem::take(&mut land.lent);
            if let Some(mut there) = self.lands.get_mut(realm) {
                there.chunks.world.bypass_change_detection().0 = world;
                *there.chunks.messages.bypass_change_detection() = messages;
            }
            self.containers.give_back(realm, containers);
            self.writes.give_back(realm, fluids);
            self.inventories.give_back_ground(realm, ground);
            self.creatures.give_back(realm, creatures);
        }
        *self.present.lists.bypass_change_detection() = std::mem::take(&mut looked.lists);
    }

    /// What the blocks changed in the frame of `realm` kept is gone before anything reads it.
    pub(super) fn follow(&mut self, realm: RealmId) {
        if let Some(mut there) = self.lands.get_mut(realm) {
            let mut saves = self.inventories.saves().of_mut(realm);
            (self.writes).follow(&mut there.frame, &self.blocks, &mut saves);
        }
    }

    /// The realm that `place` is in; `None` when it says none, or names what is no more. To a pack that does not know (`knows`) of
    /// other realms than the main one, what is in them is not there either.
    fn named_realm(&self, place: &Place, knows: bool) -> Result<Option<RealmId>, &'static str> {
        let seen = |realm: &RealmId| knows || realm.is_main();
        let numbered = |realm: Option<u32>| {
            realm
                .map_or(Some(RealmId::MAIN), RealmId::new)
                .ok_or(NOT_OPEN)
        };
        let mut found = None;
        let mut is_in = |realm: RealmId| match found.replace(realm) {
            Some(other) if other != realm => Err(TWO_REALMS),
            _ => Ok(()),
        };
        for at in place.cells.iter().flatten() {
            is_in(numbered(at.realm)?)?;
        }
        if place.realm.is_some() {
            is_in(numbered(place.realm)?)?;
        }
        let creature = place.creature.and_then(|id| self.creatures.realm_of(id));
        let stack = (place.stack).and_then(|id| self.inventories.realm_of_lying(id));
        for realm in [creature, stack].into_iter().flatten().filter(seen) {
            is_in(realm)?;
        }
        if found.is_none() {
            let from = place.from.and_then(|player| self.present.entity(player));
            found = from.and_then(|player| self.present.realm_of(player));
        }
        Ok(found)
    }

    /// The realm in which what is in `realm` is made, asked by a pack that `knows` of others than the main one or not.
    fn made_in(&self, realm: Option<RealmId>, knows: bool) -> Result<RealmId, &'static str> {
        let realm = realm.unwrap_or_default();
        if !realm.is_main() && !knows {
            return Err(KNOWS_NONE);
        }
        self.lands.get(realm).map(|_| realm).ok_or(NOT_OPEN)
    }

    /// What `set` asks, if that block may be in `realm`.
    fn block_to_set(&self, realm: RealmId, set: &BlocksSetCommand) -> Result<SetBlock, String> {
        let asked = SetBlock::of(&self.blocks, set)?;
        let lets = (self.alone.as_ref()).is_none_or(|alone| alone.lets(asked.to, realm));
        lets.then_some(asked).ok_or_else(|| NOT_SET.to_owned())
    }

    /// Makes what `call` asks together, all of it in one realm, or nothing; the command at fault, and why.
    pub(super) fn make_together<'c>(
        &mut self,
        call: &'c Together,
        made: &mut Made<'_>,
    ) -> Result<(), Refused<'c>> {
        let mut realm = None;
        for asked in call.commands() {
            let knows = made.knows_realms(asked);
            let named = self.named_realm(&About::of(&asked.command).place(), knows);
            let named = named.map_err(|why| (asked, why.to_owned()))?;
            if realm.is_some() && named.is_some() && realm != named {
                return Err((asked, TWO_REALMS.to_owned()));
            }
            realm = realm.or(named);
            (self.made_in(named, knows)).map_err(|why| (asked, why.to_owned()))?;
        }
        let realm = realm.unwrap_or_default();
        for asked in call.commands() {
            if let Command::BlocksSet(set) = &asked.command {
                (self.block_to_set(realm, set)).map_err(|why| (asked, why))?;
            }
        }
        let boxes = (made.boxes.entry(realm)).or_insert_with(|| self.present.boxes(realm));
        made.changed.insert(realm);
        let plan = {
            let Some(there) = self.lands.get(realm) else {
                return Ok(());
            };
            let mut hands = Hands {
                items: self.items.as_deref(),
                inventories: &mut self.inventories,
                containers: &mut self.containers,
                present: &self.present,
                world: there.chunks.world,
            };
            call.plan(realm, &self.blocks, &mut hands, &self.writes, made.written)?
        };
        let Some(mut there) = self.lands.get_mut(realm) else {
            return Ok(());
        };
        let (caps, now) = (self.world_limits.modified_caps(), self.tick.0);
        let mut ctx = context(&mut there.chunks, &self.blocks, caps, now);
        let on = (&mut *there.frame, &mut ctx, boxes.as_slice());
        plan.make(
            on,
            &mut self.writes,
            &mut self.inventories,
            &mut self.containers,
        )
    }

    /// Makes what `asked` asks, and has what the next handlers read follow it; why not, in words.
    pub(super) fn make(&mut self, asked: &Asked, made: &mut Made<'_>) -> Result<(), String> {
        let about = About::of(&asked.command);
        let knows = made.knows_realms(asked);
        let realm = self.made_in(self.named_realm(&about.place(), knows)?, knows)?;
        let done = self.make_in(realm, asked, made);
        let now = self.clock.ticks();
        if about.effect == Effect::Sky
            && let Some(land) = made.looked.lands.get_mut(realm)
        {
            land.sky = self.sky.view(realm, now);
        }
        if let Some(player) = about.changed_vitals()
            && let Some(seen) = made.looked.players.get_mut(&player)
        {
            let next = game_sim::Tick(self.tick.0.wrapping_add(1));
            self.present.read_again(seen, (now, next));
        }
        done
    }

    /// [`Self::make`], in `realm`, which is open.
    fn make_in(
        &mut self,
        realm: RealmId,
        asked: &Asked,
        made: &mut Made<'_>,
    ) -> Result<(), String> {
        let pack = pack_of(&asked.script);
        match &asked.command {
            // A decision takes its own before they come here.
            Command::BlocksRefuse(_)
            | Command::ContainersRefuse(_)
            | Command::ItemsRefuse(_)
            | Command::GroundRefuse(_)
            | Command::ProjectilesRefuse(_)
            | Command::PlayersRefuse(_)
            | Command::CreaturesRefuse(_) => Err("only while an action is decided".to_owned()),
            Command::ItemsGiveMore(more) => {
                let carries = more.data.is_some() || !more.lines.is_empty() || more.bar.is_some();
                let mut why = not_given(self.items.as_deref(), &more.item);
                if carries {
                    why.push_str(NOT_CARRIED);
                }
                Err(why)
            }
            Command::ItemsGiveLess(less) => Err(not_given(self.items.as_deref(), &less.item)),
            // Taken apart before, with what is made together: never among the rest.
            Command::BlocksSetData(_)
            | Command::BlocksSetLabel(_)
            | Command::TransactionsOpen(_)
            // The runtime takes these before they come here.
            | Command::ModsSend(_) => Ok(()),
            Command::BlocksSet(set) => {
                let set = self.block_to_set(realm, set)?;
                let boxes = (made.boxes.entry(realm)).or_insert_with(|| self.present.boxes(realm));
                made.changed.insert(realm);
                let mut there = self.lands.get_mut(realm).ok_or(NOT_OPEN)?;
                let (caps, now) = (self.world_limits.modified_caps(), self.tick.0);
                let mut ctx = context(&mut there.chunks, &self.blocks, caps, now);
                there.frame.quietly(asked.of_a_change, asked.of_a_network);
                let done = set.make(&mut there.frame, &mut ctx, boxes);
                there.frame.quietly(false, false);
                done
            }
            Command::PlayersTeleport(to) => self.teleport(realm, to, made.knows_realms(asked), made),
            Command::PlayersSend(send) => {
                if !made.knows_realms(asked) {
                    return Err(KNOWS_NONE.to_owned());
                }
                let to = match (send.realm.as_str(), &send.key) {
                    (MAIN_REALM | BACK, Some(_)) => return Err(NO_KEY.to_owned()),
                    (MAIN_REALM, None) => Destination::Main,
                    (BACK, None) => Destination::Back,
                    (name, key) => {
                        let (realm, mine) = self.realm_named(pack, name, key.as_deref())?;
                        // One that is there is for whom its own pack says.
                        let there = (self.realms.as_ref()).is_some_and(|all| all.knows(&realm));
                        if !mine && !there {
                            return Err(NOT_MINE.to_owned());
                        }
                        Destination::Realm {
                            name: realm,
                            makes: mine,
                        }
                    }
                };
                self.send(send.player, to)
            }
            command @ (Command::RealmsOpen(_) | Command::RealmsClose(_)) => {
                if !made.knows_realms(asked) {
                    return Err(KNOWS_NONE.to_owned());
                }
                self.of_realms(command, pack)
            }
            Command::HeldGive(give) => {
                let player = self.present.living(give.player)?;
                if !self.at.p1().has_own_slots(player) {
                    return Err("the realm it is in lends it other slots".to_owned());
                }
                // Scripts count from 1.
                let slot = give.slot.checked_sub(1).and_then(|slot| u16::try_from(slot).ok());
                let slot = slot.ok_or("nothing waits there")?;
                let mut waits = self.waits.get_mut(player).map_err(|_| GONE)?;
                if waits.take((player, slot), &mut self.inventories)? == 0 {
                    return Err("there is no room for it".to_owned());
                }
                if let Some(seen) = made.looked.players.get_mut(&give.player) {
                    seen.waiting = self.waiting_for(player);
                }
                Ok(())
            }
            Command::PlayersTell(tell) => {
                let entity = self.present.entity(tell.player).ok_or(GONE)?;
                (self.lines.tell(entity, &tell.text, tell.seconds)).map_err(str::to_owned)
            }
            command @ (Command::ScreensOpen(_)
            | Command::ScreensClose(_)
            | Command::ScreensSetNumber(_)
            | Command::ScreensSetFlag(_)
            | Command::ScreensSetText(_)
            | Command::ScreensSetItem(_)
            | Command::ScreensSetInput(_)
            | Command::ScreensRefuseOption(_)
            | Command::ScreensAllowOption(_)
            | Command::ScreensShowList(_)) => self.on_screen(command, pack, made),
            command @ (Command::DisplaysShow(_)
            | Command::DisplaysHide(_)
            | Command::DisplaysSetNumber(_)
            | Command::DisplaysSetFlag(_)
            | Command::DisplaysSetText(_)) => self.present.display(command),
            command @ (Command::ListsCreate(_)
            | Command::ListsAllow(_)
            | Command::ListsForbid(_)
            | Command::ListsSet(_)
            | Command::ListsRemove(_)
            | Command::ListsDrop(_)) => {
                let id_of = |name: &str| self.items.as_deref()?.id_of(name);
                let of = (&self.present.screens.defs, &mut *self.present.lists);
                lists::ask(command, pack, of, id_of)
            }
            Command::ContainersLoad(load) => {
                let there = self.lands.get(realm).ok_or(NOT_OPEN)?;
                let cell = (realm, block_pos(load.at));
                let world = there.chunks.world;
                (self.containers)
                    .load(&asked.script, cell, asked.of_a_refusal, world)
                    .map_err(str::to_owned)
            }
            command @ (Command::ItemsGive(_)
            | Command::ItemsTake(_)
            | Command::ItemsTakeSlot(_)
            | Command::ItemsSetData(_)
            | Command::ItemsImprove(_)
            | Command::ContainersImprove(_)
            | Command::ItemsMend(_)
            | Command::ContainersMend(_)
            | Command::ItemsSetLabel(_)
            | Command::ContainersSetLabel(_)
            | Command::ContainersGive(_)
            | Command::ContainersTake(_)
            | Command::ContainersTakeSlot(_)
            | Command::ContainersSetData(_)
            | Command::ContainersDeposit(_)
            | Command::ContainersWithdraw(_)
            | Command::ItemsPutInside(_)
            | Command::ItemsTakeInside(_)
            | Command::ContainersPutInside(_)
            | Command::ContainersTakeInside(_)
            | Command::ItemsCraft(_)
            | Command::ContainersCraft(_)
            | Command::GroundDrop(_)
            | Command::GroundTake(_)
            | Command::GroundStore(_)
            | Command::GroundGive(_)
            | Command::GroundSetGathered(_)
            | Command::GroundEjectContainer(_)
            | Command::GroundEjectPlayer(_)) => {
                self.of_stacks(realm, command, asked, made)
            }
            command @ (Command::FluidsPut(_)
            | Command::FluidsTake(_)
            | Command::FluidsMove(_)) => {
                self.of_fluids(realm, command)
            }
            command @ (Command::CreaturesSpawn(_)
            | Command::CreaturesRemove(_)
            | Command::CreaturesAdd(_)
            | Command::CreaturesHarm(_)
            | Command::CreaturesSetData(_)
            | Command::CreaturesRequestDeed(_)
            | Command::CreaturesSetTrust(_)
            | Command::CreaturesGiveStatus(_)
            | Command::CreaturesTakeStatus(_)) => self.of_creatures(realm, command, asked, made),
            Command::ProjectilesLaunch(launch) => {
                let by = launch.by.map(|player| self.present.attacker(player, realm));
                let by = by.transpose()?;
                let there = self.lands.get(realm).ok_or(NOT_OPEN)?;
                let land = (realm, &there.chunks.world.0);
                self.flights.launch(launch, by, land, self.items.as_deref())
            }
            command @ (Command::TimeSet(_)
            | Command::TimeSetRate(_)
            | Command::WeatherSet(_)
            | Command::WeatherFree(_)) => self.of_the_sky(realm, command),
            command @ (Command::GaugesAdd(_)
            | Command::GaugesSet(_)
            | Command::StatusesGive(_)
            | Command::StatusesTake(_)
            | Command::HarmsDeal(_)) => self.of_a_body(command),
            Command::AreasProtect(area) => self.protect(realm, pack, area),
            Command::AreasRelease(area) => {
                if !self.areas.release(pack, &area.name) {
                    return Err(format!("no area {:?}", area.name));
                }
                let gone = area_write(pack, &area.name, None);
                self.inventories.record_mod_data([gone]);
                Ok(())
            }
            Command::ParticlesEmit(emit) => {
                let effect = EffectName::new(&emit.effect).ok_or("no effect name")?;
                let at = starts_at(emit.at)?;
                let mut there = self.lands.get_mut(realm).ok_or(NOT_OPEN)?;
                (there.particles.ask(ParticlesStarted { effect, at }))
                    .then_some(())
                    .ok_or_else(|| "too many particles in this tick".to_owned())
            }
            Command::SoundsPlay(play) => {
                let sound = SoundName::new(&play.sound).ok_or("no sound name")?;
                let at = starts_at(play.at)?;
                let mut there = self.lands.get_mut(realm).ok_or(NOT_OPEN)?;
                (there.sounds.ask(SoundStarted { sound, at }))
                    .then_some(())
                    .ok_or_else(|| "too many sounds in this tick".to_owned())
            }
            Command::ModesSet(set) => {
                let asked = (set.player, set.mode.as_str());
                // What has no room is thrown where the player stands.
                let is_in = (self.present.entity(set.player))
                    .and_then(|player| self.present.realm_of(player));
                let there = is_in.and_then(|realm| self.lands.get(realm));
                let world = there.as_ref().map(|there| &there.chunks.world.0);
                let mut modes = self.at.p1();
                let (mode, shows) =
                    (self.present).set_mode(&mut modes, asked, &mut self.inventories, world)?;
                // What later handlers read; its inventory is lent to them again once all is made.
                if let Some(seen) = made.looked.players.get_mut(&set.player) {
                    seen.mode = Some(mode);
                    seen.screen = seen.screen.take().filter(|_| shows);
                }
                Ok(())
            }
            Command::EmotesPlay(play) => {
                let player = self.present.entity(play.player).ok_or(GONE)?;
                (self.at.p0().play(player, &play.emote)).map_err(ToOwned::to_owned)
            }
            Command::EmotesOffer(offer) => {
                let player = self.present.entity(offer.player).ok_or(GONE)?;
                (self.at.p0().offer(player, &offer.emotes)).map_err(ToOwned::to_owned)
            }
        }
    }

    /// Makes what `command`, one about stacks, asks of those of `realm` and of its players.
    fn of_stacks(
        &mut self,
        realm: RealmId,
        command: &Command,
        asked: &Asked,
        made: &mut Made<'_>,
    ) -> Result<(), String> {
        let pack = pack_of(&asked.script);
        let there = self.lands.get(realm).ok_or(NOT_OPEN)?;
        let mut hands = Hands {
            items: self.items.as_deref(),
            inventories: &mut self.inventories,
            containers: &mut self.containers,
            present: &self.present,
            world: there.chunks.world,
        };
        let mut changes = Changes::of(realm);
        changes.quietly(asked.of_a_change);
        hands.work_out(&mut changes, command, (pack, false), made.written)?;
        hands.commit(&mut changes)
    }

    /// Makes what `command`, one of the module `fluids`, asks of the blocks of `realm`.
    fn of_fluids(&mut self, realm: RealmId, command: &Command) -> Result<(), String> {
        // What the blocks set before it replaced held is gone.
        self.follow(realm);
        let saving = self.inventories.saves().accepts_edits();
        let mut planned = Planned::default();
        let there = self.lands.get(realm).ok_or(NOT_OPEN)?;
        let cells = (&there.chunks.world.0, &self.blocks.0);
        (self.writes).pour(&mut planned, realm, cells, command, saving)?;
        let mut there = self.lands.get_mut(realm).ok_or(NOT_OPEN)?;
        let mut saves = self.inventories.saves().of_mut(realm);
        (self.writes).commit(planned, &mut there.frame, &self.blocks, &mut saves);
        Ok(())
    }

    /// Makes what `command`, one of `time` or `weather`, asks of the sky of `realm`.
    fn of_the_sky(&mut self, realm: RealmId, command: &Command) -> Result<(), String> {
        let now = self.clock.ticks();
        match command {
            Command::TimeSet(set) => {
                (self.sky).set_hour(realm, set.hour, now, self.inventories.saves())
            }
            Command::TimeSetRate(set) => {
                (self.sky).set_rate(realm, set.times, now, self.inventories.saves())
            }
            Command::WeatherSet(set) => {
                let asked = (set.weather.as_str(), set.seconds);
                (self.sky).set_weather(realm, asked, now, self.inventories.saves())
            }
            Command::WeatherFree(_) => {
                (self.sky).free_weather(realm, now, self.inventories.saves())
            }
            _ => Err("not about the sky".to_owned()),
        }
    }

    /// Makes what `command` asks of the gauges, the statuses or the life of a player, wherever it is.
    fn of_a_body(&mut self, command: &Command) -> Result<(), String> {
        let now = self.clock.ticks();
        match command {
            Command::GaugesAdd(add) => {
                (self.present).add_to_gauge(add.player, &add.gauge, add.amount, now)
            }
            Command::GaugesSet(set) => {
                (self.present).put_gauge(set.player, &set.gauge, set.value, now)
            }
            Command::StatusesGive(give) => {
                let status = (give.status.as_str(), give.seconds);
                (self.present).give_status(give.player, status, self.moment(), now)
            }
            Command::StatusesTake(take) => {
                (self.present).take_status(take.player, &take.status, self.moment(), now)
            }
            Command::HarmsDeal(deal) => {
                let harm = (deal.harm.as_str(), deal.amount);
                (self.present).deal_harm(deal.player, harm, self.moment(), now)
            }
            _ => Err("not about a body".to_owned()),
        }
    }

    fn moment(&self) -> Moment {
        Moment::after(*self.tick, *self.clock)
    }

    /// Puts a player in a cell of `realm`, or has it go there from another one.
    fn teleport(
        &mut self,
        realm: RealmId,
        to: &PlayersTeleportCommand,
        knows: bool,
        made: &mut Made<'_>,
    ) -> Result<(), String> {
        let cell = block_pos(to.at);
        if !cell.is_in_world() {
            return Err("the cell is past the world's edge".to_owned());
        }
        let player = self.present.entity(to.player).ok_or(GONE)?;
        let from = self.present.realm_of(player).ok_or(GONE)?;
        if !self.present.has_room(player, cell) {
            return Err("that is past the world's edge for a player".to_owned());
        }
        if from != realm && !knows {
            return Err(ELSEWHERE.to_owned());
        }
        let land = self.lands.get(realm).ok_or(NOT_OPEN)?;
        if !land.chunks.world.holds(cell) {
            return Err(PAST_EXTENT.to_owned());
        }
        let feet = feet_of(cell);
        if from != realm {
            let name = (self.realms.as_ref()).and_then(|realms| realms.name_of(realm).cloned());
            return self.send(to.player, Destination::Place { realm, name, feet });
        }
        let placed = put_at(feet, Placing::at_place(*self.tick));
        self.commands.entity(player).insert(placed);
        // Where later handlers find the player.
        if let Some(seen) = made.looked.players.get_mut(&to.player) {
            seen.feet = Some(to.at);
        }
        Ok(())
    }

    /// What waits for `player`, as scripts read it.
    pub(super) fn waiting_for(&mut self, player: Entity) -> Waits {
        let now = self.clock.ticks();
        let waits = self.waits.get_mut(player);
        // Listed, which changes nothing of it.
        let listed = waits.map(|mut waits| waits.bypass_change_detection().listed());
        Waits {
            listed: listed.unwrap_or_default(),
            now,
        }
    }

    /// The realm of the file `name` that `key` names, and whether `pack` may make and end it: one made on demand is its own pack's.
    fn realm_named(
        &self,
        pack: &str,
        name: &str,
        key: Option<&str>,
    ) -> Result<(RealmName, bool), String> {
        let packs = self.realms.as_deref().map(WorldRealms::packs);
        let found = packs.and_then(|packs| packs.get(name));
        let described = found.ok_or_else(|| format!("no realm {name:?}"))?;
        let key = match (described.ends.is_some(), key) {
            (false, Some(_)) => return Err(NO_KEY.to_owned()),
            (true, None | Some("")) => {
                return Err("a realm made on demand is named by a key too".to_owned());
            }
            (_, key) => key.unwrap_or_default().to_owned(),
        };
        let mine = described.ends.is_none() || pack_of(name) == pack;
        let name = name.to_owned();
        Ok((RealmName { name, key }, mine))
    }

    /// Makes what `command`, one of the module `realms`, asks.
    fn of_realms(&mut self, command: &Command, pack: &str) -> Result<(), String> {
        let (name, key) = match command {
            Command::RealmsOpen(open) => (&open.realm, &open.key),
            Command::RealmsClose(close) => (&close.realm, &close.key),
            _ => return Err("not about realms".to_owned()),
        };
        let (realm, mine) = self.realm_named(pack, name, key.as_deref())?;
        if !mine {
            return Err(NOT_MINE.to_owned());
        }
        let limits = self.sends.limits.as_deref().copied().unwrap_or_default();
        let now = *self.tick;
        let realms = self.realms.as_mut().ok_or(NOT_OPEN)?;
        let Command::RealmsOpen(open) = command else {
            let ends = realms.end(&realm);
            return (ends.then_some(())).ok_or_else(|| "that realm is kept".to_owned());
        };
        if open.players.is_some() && realm.key.is_empty() {
            return Err("players are listed for a realm made on demand alone".to_owned());
        }
        let members = open.players.as_deref().map(members_of).transpose()?;
        (realms.open_for(&realm, members, &limits, now))
            .map(|_| ())
            .map_err(|why| why.to_string())
    }

    /// Has a player go to another realm, unless scripts sent it to one just before: two of them would have it go to and fro for
    /// ever, a land shown again each time.
    fn send(&mut self, player: u32, to: Destination) -> Result<(), String> {
        let entity = self.present.living(player)?;
        let now = *self.tick;
        let Sends {
            limits,
            going,
            last,
        } = &mut self.sends;
        let limits = limits.as_deref().copied().unwrap_or_default();
        last.retain(|_, sent| ticks_since(now, *sent) < limits.passage_cooldown_ticks);
        if last.contains_key(&player) {
            return Err("the player was sent to another realm just before".to_owned());
        }
        last.insert(player, now);
        goes(
            &mut self.commands,
            (entity, going.get(entity).ok()),
            to,
            now,
        );
        Ok(())
    }

    /// Makes what `command`, one of the module `screens`, asks on the screen of a player.
    fn on_screen(
        &mut self,
        command: &Command,
        pack: &str,
        made: &mut Made<'_>,
    ) -> Result<(), String> {
        let present = &mut self.present;
        // Whose screen is read again by the next handlers.
        let changed = match command {
            Command::ScreensOpen(open) => {
                if present.is_dead(open.player) {
                    return Err("the player is dead".to_owned());
                }
                present.with_screen(open.player, &open.screen, |number, _, on| {
                    on.open(number);
                    Ok(())
                })?;
                open.player
            }
            Command::ScreensClose(close) => {
                present.with_open(close.player, &close.screen, |_, on| {
                    on.dismiss();
                    Ok(())
                })?;
                if let Some(seen) = made.looked.players.get_mut(&close.player) {
                    seen.screen = None;
                }
                return Ok(());
            }
            Command::ScreensSetNumber(set) => {
                return present.set_value(set.player, &set.screen, &set.name, |kind| {
                    screens::number(kind, set.number)
                });
            }
            Command::ScreensSetFlag(set) => {
                return present.set_value(set.player, &set.screen, &set.name, |kind| {
                    screens::flag(kind, set.flag)
                });
            }
            Command::ScreensSetText(set) => {
                return present.set_value(set.player, &set.screen, &set.name, |kind| {
                    screens::text(kind, &set.text)
                });
            }
            Command::ScreensSetItem(set) => {
                let id_of = |name: &str| self.items.as_deref()?.id_of(name);
                let shown = screens::shown_item(set.item.as_deref(), set.count, id_of)?;
                return present.set_value(set.player, &set.screen, &set.name, |kind| {
                    (kind == ValueKind::Item).then_some(ScreenValue::Item(shown))
                });
            }
            Command::ScreensSetInput(set) => {
                present.with_open(set.player, &set.screen, |shown, on| {
                    // What cannot be read is no wish for nothing.
                    let to = (set.value.as_deref())
                        .map(|value| read_scalar(value).ok_or("no input takes that value"))
                        .transpose()?;
                    screens::set((shown, on), &set.name, to.as_ref())
                })?;
                set.player
            }
            Command::ScreensRefuseOption(set) => {
                return present.with_open(set.player, &set.screen, |shown, on| {
                    let option = (set.name.as_str(), set.option.as_str());
                    screens::refuse((shown.definition, on), option, Some(&set.reason))
                });
            }
            Command::ScreensAllowOption(set) => {
                return present.with_open(set.player, &set.screen, |shown, on| {
                    let option = (set.name.as_str(), set.option.as_str());
                    screens::refuse((shown.definition, on), option, None)
                });
            }
            Command::ScreensShowList(show) => {
                present.show_list(show, pack)?;
                show.player
            }
            _ => return Err("not about screens".to_owned()),
        };
        if let Some(seen) = made.looked.players.get_mut(&changed) {
            self.present.read_screen(seen);
        }
        Ok(())
    }

    /// Makes what `command`, one of the module `creatures`, asks of those of `realm`.
    fn of_creatures(
        &mut self,
        realm: RealmId,
        command: &Command,
        asked: &Asked,
        made: &mut Made<'_>,
    ) -> Result<(), String> {
        let by = match command {
            Command::CreaturesHarm(harm) => {
                let by = harm.by.map(|player| self.present.attacker(player, realm));
                by.transpose()?
            }
            _ => None,
        };
        let pack = pack_of(&asked.script);
        let kept = match command {
            Command::CreaturesSetData(set) => set.value.as_ref().map_or(0, Vec::len),
            _ => 0,
        };
        let (written, most) = &mut *made.written;
        written.add(pack, kept, *most)?;
        let saving = self.inventories.saves().accepts_edits();
        let there = self.lands.get(realm).ok_or(NOT_OPEN)?;
        let ground = Ground {
            realm,
            world: there.chunks.world,
            blocks: &self.blocks,
            bodies: &self.present.bodies,
            areas: self.areas.of(realm),
            saving,
        };
        let event = self.creatures.ask(command, &ground, (pack, by))?;
        let told = |event| Happened::Told(asked.script.clone(), event);
        made.creatures_made.extend(event.map(told));
        Ok(())
    }

    fn protect(
        &mut self,
        realm: RealmId,
        pack: &str,
        area: &AreasProtectCommand,
    ) -> Result<(), String> {
        let rules = AreaRules {
            usable: area.usable,
            harmless: area.harmless,
        };
        let (first, second) = (block_pos(area.first), block_pos(area.second));
        let new = Area::new(first, second, &area.allowed, rules);
        let saved = new.encode(realm);
        let name = (pack, area.name.as_str());
        if !(self.areas).protect(self.settings.areas, realm, name, new) {
            return Err("the mod protects as many areas as it may".to_owned());
        }
        let write = area_write(pack, &area.name, Some(saved));
        self.inventories.record_mod_data([write]);
        Ok(())
    }
}

/// Those a realm is to be for, each a number that a player may have, and one at least: none would be anybody.
fn members_of(players: &[u32]) -> Result<Vec<PlayerId>, String> {
    let members: Option<Vec<_>> = players
        .iter()
        .map(|&player| PlayerId::new(player))
        .collect();
    (members.filter(|members| (1..=MAX_REALM_MEMBERS).contains(&members.len())))
        .ok_or_else(|| format!("a realm is for 1 to {MAX_REALM_MEMBERS} players"))
}

/// The cell `at`, for what starts there.
fn starts_at(at: Pos) -> Result<StartsAt, &'static str> {
    let at = block_pos(at);
    at.is_in_world()
        .then_some(StartsAt::Block(at))
        .ok_or("the cell is past the world's edge")
}

/// Why a change of what something gives comes here instead of being made there: it names no item, or nothing gives.
fn not_given(items: Option<&Items>, item: &str) -> String {
    if items.is_some_and(|items| items.id_of(item).is_none()) {
        return format!("no item {item:?}");
    }
    "only while a block or a creature gives: from `items.on_block_gives` or `on_creature_gives`"
        .to_owned()
}

/// What else may be why, when it was to carry something.
const NOT_CARRIED: &str =
    "; and no more data than a stack carries, nor than a pack writes in a tick";

/// The saved row of the area `name` of `pack`, `None` once released.
fn area_write(pack: &str, name: &str, value: Option<Vec<u8>>) -> ModWrite {
    ModWrite {
        pack: pack.to_owned(),
        space: ModSpace::Areas,
        key: name.to_owned(),
        value,
    }
}
