//! The commands a player may run, sent to its client for completion (step D5-10, ADR 0031
//! "completion, first phase": names only, the ADR's `CapabilitiesChanged`). When a link's
//! [`Rights`] change (its player spawned, a command or a grant's end changed them), the names
//! it may run now (`ServerRights::may_run`, the same test the dispatcher makes) are sent as
//! `WorldToClient::CommandNames` parts on the world channel, only if they differ from what was
//! last sent ([`SentCommandNames`]). The cost follows rights changes, never the world.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{
    BoundedList, BoundedText, CommandNamesPart, MAX_COMMAND_NAMES_PER_PART, WorldToClient,
};
use lightyear::prelude::MessageSender;

use super::{CommandRegistry, Rights, ServerRights};
use crate::streaming::ChunkStream;

// Every name the registry accepts fits the wire (else `parts` would leave a runnable command
// out of the completion without a word).
const _: () = assert!(crate::command::MAX_NAME_LEN <= game_protocol::MAX_COMMAND_NAME_BYTES);

/// The names last sent to a link.
#[derive(Component, Default, Debug, PartialEq, Eq)]
pub struct SentCommandNames(pub Vec<String>);

/// The names of the commands `rights` may run, in the registry's order (sorted by name).
pub(crate) fn runnable_names(
    server: &ServerRights,
    registry: &CommandRegistry,
    rights: &Rights,
) -> Vec<String> {
    registry
        .specs()
        .iter()
        .filter(|spec| server.may_run(rights, spec))
        .map(|spec| spec.name.clone())
        .collect()
}

/// `names` as wire parts: at most [`MAX_COMMAND_NAMES_PER_PART`] each, the first one marked;
/// an empty list is one empty first part (the client forgets what it knew). A name past the
/// wire's bound (never: the registry refuses one) is left out.
pub(crate) fn parts(names: &[String]) -> Vec<(bool, CommandNamesPart)> {
    let fitting: Vec<BoundedText<{ game_protocol::MAX_COMMAND_NAME_BYTES }>> = names
        .iter()
        .filter_map(|name| BoundedText::new(name))
        .collect();
    if fitting.is_empty() {
        return vec![(true, BoundedList::default())];
    }
    fitting
        .chunks(MAX_COMMAND_NAMES_PER_PART)
        .enumerate()
        .filter_map(|(index, chunk)| {
            BoundedList::new(chunk.to_vec()).map(|part| (index == 0, part))
        })
        .collect()
}

/// Sends each link whose rights changed the names it may now run, if they changed. Nothing to a
/// link cut off ([`ChunkStream::cut_off`]).
#[expect(
    clippy::type_complexity,
    reason = "a Bevy query's tuple of components and filters"
)]
pub(crate) fn send_command_names(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &Rights,
            Option<&SentCommandNames>,
            Option<&ChunkStream>,
            &mut MessageSender<WorldToClient>,
        ),
        Changed<Rights>,
    >,
    server: Option<Res<'_, ServerRights>>,
    registry: Option<Res<'_, CommandRegistry>>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(server), Some(registry)) = (server, registry) else {
        return;
    };
    for (link, rights, sent, stream, mut sender) in &mut links {
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        let names = runnable_names(&server, &registry, rights);
        if sent.is_some_and(|sent| sent.0 == names) {
            continue;
        }
        for (first, part) in parts(&names) {
            sender.send::<WorldChannel>(WorldToClient::CommandNames { first, names: part });
        }
        commands.entity(link).insert(SentCommandNames(names));
    }
}

#[cfg(test)]
mod tests;
