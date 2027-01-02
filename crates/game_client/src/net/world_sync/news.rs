//! What the server says beside the blocks, passed on to whoever shows it. Nothing of it touches the world the
//! client holds, so nothing of it can be refused; what this client has nobody to show is passed over.

use bevy::ecs::component::Mutable;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_protocol::{DayTime, EnterRealm};

use crate::net::command_answers::{CommandNamesArrived, CommandReplied};
use crate::session::{ModNotices, SavesStopped};
use crate::terrain::fall::StructureFell;
use crate::texts::Texts;

/// How long a player is told that it stays in its realm, in seconds: a line to read, as a mod's would be.
const STAYS_SECONDS: u8 = 8;

#[derive(SystemParam)]
pub(crate) struct News<'w, 's> {
    pub(super) replies: MessageWriter<'w, CommandReplied>,
    pub(super) command_names: MessageWriter<'w, CommandNamesArrived>,
    pub(super) fell: MessageWriter<'w, StructureFell>,
    pub(super) commands: Commands<'w, 's>,
}

impl News<'_, '_> {
    /// Has `change` made to the resource `R` of whoever shows it, once this system is over: it is not one of its
    /// parameters, which are many already, and the client may not have it.
    pub(super) fn tell<R: Resource<Mutability = Mutable>>(
        &mut self,
        change: impl FnOnce(&mut R) + Send + 'static,
    ) {
        self.commands.queue(move |world: &mut World| {
            if let Some(mut told) = world.get_resource_mut::<R>() {
                change(&mut told);
            }
        });
    }

    /// The hour, which follows it from there (`crate::skies`).
    pub(super) fn hour(&mut self, time: DayTime) {
        self.commands
            .queue(move |world: &mut World| crate::skies::hour::tell(world, time));
    }

    /// The player is in another realm: the land shown is left, once what came before is passed on.
    pub(super) fn enter(&mut self, told: EnterRealm) {
        self.commands
            .queue(move |world: &mut World| crate::session::land::enter(world, told));
    }

    /// A line of a mod, shown for `seconds` from the moment it is passed on.
    pub(super) fn notice(&mut self, text: String, seconds: u8) {
        self.commands.queue(move |world: &mut World| {
            let now = world.get_resource::<Time>().map(Time::elapsed);
            if let Some(mut said) = world.get_resource_mut::<ModNotices>() {
                said.add(&text, seconds, now.unwrap_or_default());
            }
        });
    }

    /// The player goes to no other realm: said in its language, as a line of a mod.
    pub(super) fn stays_in_realm(&mut self) {
        self.commands.queue(move |world: &mut World| {
            let now = world.get_resource::<Time>().map(Time::elapsed);
            let Some(text) = world.get_resource::<Texts>() else {
                return;
            };
            let text = text.get("mossholm.notice.stays_in_realm");
            if let Some(mut said) = world.get_resource_mut::<ModNotices>() {
                said.add(&text, STAYS_SECONDS, now.unwrap_or_default());
            }
        });
    }

    /// The world is no longer saved: once a session, however often a hostile host says it.
    pub(super) fn saves_stopped(&mut self) {
        self.commands.queue(|world: &mut World| {
            if !world.contains_resource::<SavesStopped>() {
                warn!("the server can no longer save this world");
                world.insert_resource(SavesStopped);
            }
        });
    }
}
