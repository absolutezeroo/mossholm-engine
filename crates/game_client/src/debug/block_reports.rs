//! Why the block under the crosshair did what it did, as the integrated server says it (single
//! player): the signals it hears, the rules that answered, what stops a push. The block inspector
//! shows it ([`super::inspector`]), and the panel of the light what creatures go by there ([`super::lighting`]).
//!
//! Two mailboxes of one place each, made with each session by the `game` binary
//! ([`block_reports_feed`]): the client names the block aimed at while one of the two is seen, the
//! server's thread answers a few times a second and keeps nothing once none is named. Neither ever
//! waits for the other (`try_lock`): what finds the place taken is written at the next turn. Against a
//! remote server there are none, and nothing is asked: `/why` answers whoever has the right.
//!
//! The report is the client's own type, as `crate::net::edit_decisions`'.

use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use bevy::prelude::*;
use game_voxel::BlockPos;

use super::seen::Seen;
use crate::debug_options::shown::Entry;
use crate::player::aim::TargetedBlock;

/// What the server says of a block, a sentence a line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockReport {
    /// The cell it was asked about.
    pub pos: BlockPos,
    pub lines: Vec<String>,
    /// The light that creatures go by on it, which the server works out by itself, and the cell where they would
    /// stand.
    pub light: Option<(BlockPos, u8)>,
}

type Place<T> = Arc<Mutex<Option<T>>>;

/// The lock if free. A poisoned one is taken all the same: under it a value is only replaced whole.
fn try_lock<T>(place: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match place.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// New mailboxes: the server's thread takes the first two, the client app the last, a resource.
pub fn block_reports_feed() -> (BlockWanted, BlockReportPublisher, BlockReports) {
    let (wanted, report) = (Place::default(), Place::default());
    (
        BlockWanted {
            place: Arc::clone(&wanted),
            last: None,
        },
        BlockReportPublisher {
            place: Arc::clone(&report),
        },
        BlockReports {
            wanted,
            report,
            latest: None,
        },
    )
}

/// Which block the client asks about, for the server's thread.
#[derive(Debug)]
pub struct BlockWanted {
    place: Place<BlockPos>,
    last: Option<BlockPos>,
}

impl BlockWanted {
    /// The block asked about now; the one of the last call while the client writes another.
    pub fn read(&mut self) -> Option<BlockPos> {
        if let Some(place) = try_lock(&self.place) {
            self.last = *place;
        }
        self.last
    }
}

/// Where the server's thread puts its reports.
#[derive(Debug)]
pub struct BlockReportPublisher {
    place: Place<BlockReport>,
}

impl BlockReportPublisher {
    /// `report` takes the place of the one before. Lost while the client reads: another comes soon.
    pub fn publish(&self, report: BlockReport) {
        if let Some(mut place) = try_lock(&self.place) {
            *place = Some(report);
        }
    }
}

/// The client's end of both mailboxes, a resource of a session with a server in this process.
#[derive(Resource, Debug)]
pub struct BlockReports {
    wanted: Place<BlockPos>,
    report: Place<BlockReport>,
    latest: Option<BlockReport>,
}

impl BlockReports {
    /// Asks about `wanted`, and takes what came. A report on another block than the one asked about is
    /// dropped: it would be read as this one's.
    pub fn exchange(&mut self, wanted: Option<BlockPos>) {
        if let Some(mut place) = try_lock(&self.wanted) {
            *place = wanted;
        }
        if let Some(report) = try_lock(&self.report).and_then(|mut place| place.take()) {
            self.latest = Some(report);
        }
        if self.latest.as_ref().map(|report| report.pos) != wanted {
            self.latest = None;
        }
    }

    /// What the server says of the block at `pos`; empty until it answered.
    pub fn lines(&self, pos: BlockPos) -> &[String] {
        let report = self.latest.as_ref().filter(|report| report.pos == pos);
        report.map_or(&[], |report| &report.lines)
    }

    /// The light for creatures on the block asked about, and its cell.
    pub fn light(&self) -> Option<(BlockPos, u8)> {
        self.latest.as_ref().and_then(|report| report.light)
    }
}

/// Runs while a session has the mailboxes, which end with it: the `game` binary makes others for the next.
pub fn plugin(app: &mut App) {
    app.add_systems(
        OnExit(crate::app_state::AppState::Session),
        (|mut commands: Commands<'_, '_>| commands.remove_resource::<BlockReports>())
            .in_set(crate::session::SessionReset),
    )
    .add_systems(
        Update,
        ask_about_the_target
            .in_set(crate::schedule::ClientSet::Receive)
            .run_if(resource_exists::<BlockReports>),
    );
}

/// Asks about the block aimed at while the inspector or the panel of the light shows it.
pub fn ask_about_the_target(
    mut reports: ResMut<'_, BlockReports>,
    targeted: Option<Res<'_, TargetedBlock>>,
    seen: Seen<'_>,
) {
    let is_shown = seen.has(Entry::Inspector) || seen.has(Entry::Light);
    let target = targeted.filter(|_| is_shown).and_then(|target| target.0);
    reports.exchange(target.map(|hit| hit.block));
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: BlockPos = BlockPos::new(1, 2, 3);
    const THERE: BlockPos = BlockPos::new(4, 5, 6);

    fn report(pos: BlockPos, line: &str) -> BlockReport {
        BlockReport {
            pos,
            lines: vec![line.to_owned()],
            light: Some((pos, 7)),
        }
    }

    #[test]
    fn a_report_is_shown_for_its_own_block_alone() {
        let (mut wanted, publisher, mut reports) = block_reports_feed();
        assert_eq!(wanted.read(), None);
        reports.exchange(Some(HERE));
        assert_eq!(wanted.read(), Some(HERE));
        publisher.publish(report(HERE, "old"));
        publisher.publish(report(HERE, "new"));
        reports.exchange(Some(HERE));
        assert_eq!(reports.lines(HERE), ["new"]);
        assert_eq!(reports.light(), Some((HERE, 7)));
        assert!(reports.lines(THERE).is_empty());
        // Kept until the next one comes, gone with the aim.
        reports.exchange(Some(HERE));
        assert_eq!(reports.lines(HERE), ["new"]);
        reports.exchange(Some(THERE));
        assert!(reports.lines(HERE).is_empty());
        assert_eq!(reports.light(), None);
        publisher.publish(report(HERE, "late"));
        reports.exchange(Some(THERE));
        assert!(reports.lines(HERE).is_empty() && reports.lines(THERE).is_empty());
        reports.exchange(None);
        assert_eq!(wanted.read(), None);
    }

    #[test]
    fn neither_side_waits_for_the_other() {
        let (mut wanted, publisher, mut reports) = block_reports_feed();
        reports.exchange(Some(HERE));
        assert_eq!(wanted.read(), Some(HERE));
        let (asked, told) = (Arc::clone(&reports.wanted), Arc::clone(&reports.report));
        {
            let _held = (asked.lock().unwrap(), told.lock().unwrap());
            assert_eq!(wanted.read(), Some(HERE), "the last one known");
            publisher.publish(report(HERE, "lost"));
            reports.exchange(Some(THERE));
        }
        assert_eq!(wanted.read(), Some(HERE), "not written yet");
        reports.exchange(Some(THERE));
        assert_eq!(wanted.read(), Some(THERE));
        assert!(reports.lines(HERE).is_empty());
    }
}
