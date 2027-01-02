//! Keeps what this app does to a head unit apart, on all pages: one installation or removal at a time, no SSH
//! unlocker during it, and no restart from its first change on. The gateway resets whatever head unit is
//! connected, also one that does not answer over SSH, and then nobody else can tell whether something runs
//! there.

use crate::core::ssh::{SshSession, UnseenEnds};
use crate::releases::catalog::UnitFamily;
use std::marker::PhantomData;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a job or command without a known end may still run. The messages about a lost connection say the same.
pub(crate) const LOST_JOB: Duration = Duration::from_secs(5 * 60);
/// How long a head unit that took a restart may still be on its way down. Until then it can start a job and
/// cut it off. The messages about the restart say the same.
const GOING_DOWN: Duration = Duration::from_secs(3 * 60);

pub(crate) const UNIT_RESTARTS: &str = "Not started: this app is restarting the head unit. Nothing was changed on it. Wait 3 minutes, then try again.";
pub const OWN_JOB_MAY_RUN: &str = "Not restarted: what this app started on the head unit may still be running. Keep the ignition on for 5 minutes, then connect again and check.";
const UNLOCKER_IS_OPEN: &str = "Not restarted: the SSH unlocker that this app opened is still open and may be writing to the head unit. Let it finish and close its window, then try again.";
const OPERATION_RUNS: &str = "Not started: another installation, removal or check of this app is still running. Wait until it has ended, then try again.";
const DECK_IS_OPEN: &str = "Not restarted: the iDriveDeck installer that this app opened is still open and may be writing to the head unit. Let it finish and press Quit on its page, then try again. If you closed its page, show it again on the Extra Apps page. If Quit does not work, end ID6AppsInstaller in Activity Monitor or Task Manager, but only when it is not working on the head unit.";
const DECK_CAN_WRITE: &str = "Not started: the iDriveDeck installer that this app opened is still open and may be writing to the head unit. Let it finish and press Quit on its page, then try again. If you closed its page, show it again on the Extra Apps page. If Quit does not work, end ID6AppsInstaller in Activity Monitor or Task Manager, but only when it is not working on the head unit.";
const DECK_MAY_GO_ON: &str = "Not restarted: this app did not see the iDriveDeck installer end with Quit. What it started may still be running on the head unit. Keep the ignition on for 5 minutes, then try again.";
const UNLOCKER_CAN_RESTART: &str = "Not started: the SSH unlocker that this app opened is still open and can restart the head unit at any time. Let it finish and close its window, then try again.";

/// Two calls from the window can overlap, so everything is counted.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OwnWork {
    /// An installation, a removal or a check, from the click to its result.
    pub operation: bool,
    /// Work from the moment before its first change until this app saw its end or lost it.
    pub jobs: usize,
    /// A lost job may run on an EntryNav2 until then.
    pub lost_until: Option<Instant>,
    /// The same for a command on an NBT or NBT EVO, which cannot be asked.
    pub lost_command_until: Option<Instant>,
    /// Open windows of the unlocker that writes to the head unit.
    pub unlockers: usize,
    /// Open iDriveDeck installers, which write to the head unit too.
    pub decks: usize,
    /// What an iDriveDeck installer started may run on any head unit until then. None can be asked: an EntryNav2
    /// knows only the jobs of this app.
    pub lost_deck_until: Option<Instant>,
    /// Restarts that are being tried.
    pub restarts: usize,
    /// The head unit took a restart and may still be up until then.
    pub going_down_until: Option<Instant>,
}

impl OwnWork {
    pub const NONE: Self = Self {
        operation: false,
        jobs: 0,
        lost_until: None,
        lost_command_until: None,
        unlockers: 0,
        decks: 0,
        lost_deck_until: None,
        restarts: 0,
        going_down_until: None,
    };

    fn allows_a_job(&self) -> Result<(), String> {
        if self.restarts > 0 || is_ahead(self.going_down_until) {
            return Err(UNIT_RESTARTS.into());
        }
        Ok(())
    }

    fn allows_an_operation(&self, unit: UnitFamily) -> Result<(), String> {
        // An EntryNav2 says itself whether a lost job still runs there, and no other unit passes for one.
        self.allows_after_a_loss(self.lost_command_until.filter(|_| unit != UnitFamily::Entrynav2))
    }

    /// The SSH unlocker or the iDriveDeck installer.
    fn allows_a_tool(&self) -> Result<(), String> {
        self.allows_a_job()?;
        // The gateway restarts whatever head unit is connected and asks none of them. The iDriveDeck installer
        // does not ask for a job of this app either.
        self.allows_after_a_loss(self.lost_command_until.max(self.lost_until))
    }

    /// Nothing else runs, and what was lost before has ended. `lost_until`: it may still run until then.
    fn allows_after_a_loss(&self, lost_until: Option<Instant>) -> Result<(), String> {
        if self.operation {
            return Err(OPERATION_RUNS.into());
        }
        if self.unlockers > 0 {
            return Err(UNLOCKER_CAN_RESTART.into());
        }
        if self.decks > 0 {
            return Err(DECK_CAN_WRITE.into());
        }
        if let Some(minutes) = minutes_until(self.lost_deck_until) {
            return Err(format!(
                "Not started: this app did not see the iDriveDeck installer end with Quit. What it started may still be running on the head unit. Keep the ignition on and try again in {minutes} min."
            ));
        }
        if let Some(minutes) = minutes_until(lost_until) {
            return Err(format!(
                "Not started: this app lost contact with the head unit during an earlier installation or removal, which may still be running there. Keep the ignition on and try again in {minutes} min."
            ));
        }
        Ok(())
    }

    fn start_a_job(&mut self) -> Result<(), String> {
        self.allows_a_job()?;
        self.jobs += 1;
        Ok(())
    }
}

static OWN_WORK: Mutex<OwnWork> = Mutex::new(OwnWork::NONE);

fn own_work() -> MutexGuard<'static, OwnWork> {
    OWN_WORK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_ahead(time: Option<Instant>) -> bool {
    time.is_some_and(|t| Instant::now() < t)
}

/// Full minutes from now on, rounded up. None if that time has passed.
fn minutes_until(time: Option<Instant>) -> Option<u128> {
    let left = time?.saturating_duration_since(Instant::now());
    (!left.is_zero()).then(|| left.as_nanos().div_ceil(Duration::from_secs(60).as_nanos()))
}

/// Said again in `Following::start`, which counts. Before that it saves the user from waiting for nothing.
pub fn may_start_a_job() -> Result<(), String> {
    own_work().allows_a_job()
}

/// Whether this app may still change the head unit. `unit_says_no`: an EntryNav2 has just said that no job
/// runs there. This settles it for a lost job, but not for one that is only starting, and it says nothing
/// about a command on another unit.
pub fn own_job_may_run(unit_says_no: bool) -> bool {
    let own = own_work();
    own.jobs > 0 || is_ahead(own.lost_command_until) || (!unit_says_no && is_ahead(own.lost_until))
}

/// An installation or removal, from the click to its result. One at a time on all pages: it decides by what
/// it reads first, so another one must not change that in between. Reading the state or the logs of a head
/// unit is one too: it must not describe a unit that an installation is changing. This holds for head units at different
/// addresses too, because one unit can have several. Nothing changes a head unit without this value.
pub struct Operation(());

impl Operation {
    /// Does not ask for a restart: the head unit can be up again when the first change comes.
    pub fn start(unit: UnitFamily) -> Result<Self, String> {
        let mut own = own_work();
        own.allows_an_operation(unit)?;
        own.operation = true;
        Ok(Self(()))
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        own_work().operation = false;
    }
}

/// A job on an EntryNav2, which goes on by itself: `entrynav2_job.rs`. If nobody sees its end, it counts as
/// lost.
pub(crate) struct Following {
    pub ended: bool,
    /// The job that was lost before this one, if the end of this one proves that it is over.
    pub settles: Option<Instant>,
}

impl Following {
    /// The head unit runs one job at a time, and only from the last staging folder, so this one settles an
    /// earlier one. Refuses while this app restarts the head unit. The other way round, see
    /// `Restarting::start`.
    pub fn start() -> Result<Self, String> {
        let mut own = own_work();
        own.start_a_job()?;
        Ok(Self { ended: false, settles: own.lost_until })
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let mut own = own_work();
        own.jobs -= 1;
        if !self.ended {
            own.lost_until = Some(Instant::now() + LOST_JOB);
        } else if own.lost_until == self.settles {
            own.lost_until = None;
        }
    }
}

/// Work on an NBT or NBT EVO from the moment before its first change, command by command. The session knows
/// whether each of them ended, so no change can be forgotten here. Nothing on these units says whether an
/// earlier one still runs.
pub(crate) struct Changing<'a> {
    operation: PhantomData<&'a Operation>,
    unseen_ends: UnseenEnds,
    unseen_before: usize,
    /// Something was lost on an earlier connection, and nobody knows yet that it does not matter.
    lost_before: bool,
}

impl<'a> Changing<'a> {
    pub fn start(_: &'a Operation, session: &SshSession) -> Result<Self, String> {
        own_work().start_a_job()?;
        let unseen_ends = session.unseen_ends().clone();
        Ok(Self { operation: PhantomData, unseen_before: unseen_ends.count(), unseen_ends, lost_before: false })
    }

    /// The same work goes on over another connection to the same head unit. It never stopped: a restart was
    /// refused all the time. What was lost before stays lost until `settle`.
    pub fn go_on(&mut self, session: &SshSession) {
        self.lost_before = self.lost();
        self.unseen_ends = session.unseen_ends().clone();
        self.unseen_before = self.unseen_ends.count();
    }

    /// The head unit has shown that what was lost on earlier connections did no harm and can do none any more.
    pub fn settle(&mut self) {
        self.lost_before = false;
    }

    /// Whether something of this work may still run on the head unit, because nobody saw its end. A command
    /// that never started there does not count.
    pub fn lost(&self) -> bool {
        self.lost_before || self.unseen_ends.count() != self.unseen_before
    }

    /// The error of this work for the user. After a loss the next installation or removal has to wait, which
    /// the text of the connection does not say.
    pub fn explain(&self, error: String) -> String {
        if !self.lost() {
            return error;
        }
        format!("This app lost contact with the head unit while changing it ({error}). The last step may still be running there: keep the ignition on for 5 minutes, then check the unit and try again.")
    }
}

impl Drop for Changing<'_> {
    fn drop(&mut self) {
        let mut own = own_work();
        own.jobs -= 1;
        if self.lost() {
            own.lost_command_until = Some(Instant::now() + LOST_JOB);
        }
    }
}

/// An open window of the unlocker that writes to an NBT EVO through the gateway and restarts it. It works by
/// itself, and this app only sees when it is closed.
pub(crate) struct Unlocker(());

impl Unlocker {
    pub fn may_start() -> Result<(), String> {
        own_work().allows_a_tool()
    }

    pub fn start() -> Result<Self, String> {
        let mut own = own_work();
        own.allows_a_tool()?;
        own.unlockers += 1;
        Ok(Self(()))
    }
}

impl Drop for Unlocker {
    fn drop(&mut self) {
        own_work().unlockers -= 1;
    }
}

/// The iDriveDeck installer, from the moment before it is unpacked until its process ends. It writes to an NBT EVO
/// or EntryNav2 by itself. This app does not see one that the user started by hand.
pub(crate) struct DeckInstaller {
    may_go_on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeckState {
    Open,
    /// It did not end with Quit, see `DeckInstaller::end`.
    Lost,
    Closed,
}

impl DeckInstaller {
    pub fn may_start() -> Result<(), String> {
        own_work().allows_a_tool()
    }

    pub fn start() -> Result<Self, String> {
        let mut own = own_work();
        own.allows_a_tool()?;
        own.decks += 1;
        Ok(Self { may_go_on: false })
    }

    /// One that may be open already. It asks nobody, so this is counted whatever else runs.
    pub fn found() -> Self {
        own_work().decks += 1;
        Self { may_go_on: false }
    }

    /// It has ended. `may_go_on`: not with Quit, which it refuses while it works, so what it started on the head
    /// unit may go on or be rolled back there.
    pub fn end(mut self, may_go_on: bool) {
        self.may_go_on = may_go_on;
    }

    pub fn is_open() -> bool {
        own_work().decks > 0
    }

    pub fn state() -> DeckState {
        let own = own_work();
        if own.decks > 0 {
            DeckState::Open
        } else if is_ahead(own.lost_deck_until) {
            DeckState::Lost
        } else {
            DeckState::Closed
        }
    }
}

impl Drop for DeckInstaller {
    fn drop(&mut self) {
        let mut own = own_work();
        own.decks -= 1;
        if self.may_go_on {
            own.lost_deck_until = Some(Instant::now() + LOST_JOB);
        }
    }
}

/// A restart from the moment before it is tried. No job of this app starts while this value exists, so it has
/// to live as long as the restart can still be sent.
pub struct Restarting {
    /// The head unit took the restart, or may have.
    pub taken: bool,
}

impl Restarting {
    /// Refuses while this app works on the head unit.
    pub fn start() -> Result<Self, &'static str> {
        let mut own = own_work();
        if own.jobs > 0 {
            return Err(OWN_JOB_MAY_RUN);
        }
        if own.unlockers > 0 {
            return Err(UNLOCKER_IS_OPEN);
        }
        if own.decks > 0 {
            return Err(DECK_IS_OPEN);
        }
        if is_ahead(own.lost_deck_until) {
            return Err(DECK_MAY_GO_ON);
        }
        own.restarts += 1;
        Ok(Self { taken: false })
    }

    /// Runs `gateway_reboot_hu`. Goes with it into its blocking task, which does not end when nobody waits for
    /// it any more.
    pub fn over_gateway(mut self, reset: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let before = std::mem::replace(&mut self.taken, true);
        let result = reset();
        // After any other error the request may have arrived.
        if result.as_ref().is_err_and(|e| {
            e.starts_with("Cannot reach HSFZ gateway") || e.starts_with("Head unit refused reset")
        }) {
            self.taken = before;
        }
        result
    }
}

impl Drop for Restarting {
    fn drop(&mut self) {
        let mut own = own_work();
        own.restarts -= 1;
        if self.taken {
            own.going_down_until = Some(Instant::now() + GOING_DOWN);
        }
    }
}

/// Runs `test` while the app does this. One test at a time.
#[cfg(test)]
pub(crate) fn with_own_work<T>(own: OwnWork, test: impl FnOnce() -> T) -> T {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    *own_work() = own;
    let result = test();
    *own_work() = OwnWork::NONE;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ssh::fake::{block_on, connect, done, Step};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SSH_FAMILIES: [UnitFamily; 4] =
        [UnitFamily::Entrynav2, UnitFamily::Nbt, UnitFamily::Nbtevo, UnitFamily::NbtevoId4];

    /// Whatever was lost.
    fn operation() -> Operation {
        Operation::start(UnitFamily::Entrynav2).unwrap()
    }

    fn refusal<T>(started: Result<T, String>) -> String {
        started.err().unwrap_or_default()
    }

    #[test]
    fn one_installation_or_removal_at_a_time() {
        with_own_work(OwnWork::NONE, || {
            for first in SSH_FAMILIES {
                for second in SSH_FAMILIES {
                    let operation = Operation::start(first).unwrap();
                    assert_eq!(refusal(Operation::start(second)), OPERATION_RUNS, "{first:?}, {second:?}");
                    // The refused one does not end the other.
                    assert_eq!(refusal(Unlocker::start()), OPERATION_RUNS);
                    drop(operation);
                    assert!(Operation::start(second).is_ok(), "{first:?}, {second:?}");
                }
            }
        });
    }

    #[test]
    fn the_open_unlocker_keeps_everything_else_away() {
        with_own_work(OwnWork::NONE, || {
            let unlocker = Unlocker::start().unwrap();
            for unit in SSH_FAMILIES {
                assert_eq!(refusal(Operation::start(unit)), UNLOCKER_CAN_RESTART, "{unit:?}");
            }
            assert_eq!(refusal(Unlocker::start()), UNLOCKER_CAN_RESTART);
            drop(unlocker);
            assert!(Operation::start(UnitFamily::Nbtevo).is_ok());
        });
    }

    #[test]
    fn the_open_deck_installer_keeps_everything_else_away() {
        with_own_work(OwnWork::NONE, || {
            let deck = DeckInstaller::start().unwrap();
            for unit in SSH_FAMILIES {
                assert_eq!(refusal(Operation::start(unit)), DECK_CAN_WRITE, "{unit:?}");
            }
            assert_eq!(refusal(Unlocker::start()), DECK_CAN_WRITE);
            assert_eq!(refusal(DeckInstaller::start()), DECK_CAN_WRITE);
            assert_eq!(Restarting::start().err(), Some(DECK_IS_OPEN));
            drop(deck);
            assert!(!DeckInstaller::is_open() && Restarting::start().is_ok());

            // The other way round.
            let operation = operation();
            assert_eq!(refusal(DeckInstaller::start()), OPERATION_RUNS);
            drop(operation);
            let unlocker = Unlocker::start().unwrap();
            assert_eq!(refusal(DeckInstaller::start()), UNLOCKER_CAN_RESTART);
            drop(unlocker);
            let restart = Restarting::start().unwrap();
            assert_eq!(refusal(DeckInstaller::may_start()), UNIT_RESTARTS);
            drop(restart);
            own_work().lost_until = Some(Instant::now() + LOST_JOB);
            assert!(refusal(DeckInstaller::start()).contains("lost contact"));
        });
    }

    #[test]
    fn a_deck_installer_that_ended_without_quit_keeps_every_unit_waiting() {
        with_own_work(OwnWork::NONE, || {
            let deck = DeckInstaller::start().unwrap();
            assert_eq!(DeckInstaller::state(), DeckState::Open);
            deck.end(true);
            assert_eq!(DeckInstaller::state(), DeckState::Lost);
            let waits = |refused: String| {
                assert!(refused.contains("did not see the iDriveDeck installer end with Quit"), "{refused}");
                assert!(refused.ends_with("try again in 5 min."), "{refused}");
            };
            // The EntryNav2 too: it knows only the jobs of this app.
            for unit in SSH_FAMILIES {
                waits(refusal(Operation::start(unit)));
            }
            waits(refusal(Unlocker::start()));
            waits(refusal(DeckInstaller::start()));
            assert_eq!(Restarting::start().err(), Some(DECK_MAY_GO_ON));

            own_work().lost_deck_until = Some(Instant::now());
            assert_eq!(DeckInstaller::state(), DeckState::Closed);
            assert!(Restarting::start().is_ok());
            drop(operation());
            assert!(DeckInstaller::start().is_ok());
        });
    }

    /// Starts something again and again and says how often it could.
    fn compete<T>(start: impl Fn() -> Result<T, String>, held: &AtomicUsize) -> usize {
        let one_round = |_: &usize| {
            let Ok(started) = start() else { return false };
            assert_eq!(held.fetch_add(1, Ordering::SeqCst), 0, "two at once");
            std::thread::yield_now();
            held.fetch_sub(1, Ordering::SeqCst);
            drop(started);
            true
        };
        (0..20_000).filter(one_round).count()
    }

    #[test]
    fn calls_at_the_same_moment_never_both_pass() {
        with_own_work(OwnWork::NONE, || {
            let held = AtomicUsize::new(0);
            std::thread::scope(|threads| {
                let all = [
                    threads.spawn(|| compete(|| Operation::start(UnitFamily::Nbtevo), &held)),
                    threads.spawn(|| compete(|| Operation::start(UnitFamily::Entrynav2), &held)),
                    threads.spawn(|| compete(Unlocker::start, &held)),
                    threads.spawn(|| compete(Unlocker::start, &held)),
                ];
                assert!(all.into_iter().map(|thread| thread.join().unwrap()).sum::<usize>() > 0);
            });
        });
    }

    #[test]
    fn after_a_lost_command_the_next_operation_waits_and_then_starts() {
        // Tests wait for each other before they look at the clock.
        let lost = |ago| own_work().lost_command_until = Some(Instant::now() + LOST_JOB - ago);
        for (ago, minutes) in [(5, 5), (50, 5), (70, 4), (230, 2), (250, 1), (290, 1)] {
            with_own_work(OwnWork::NONE, || {
                lost(Duration::from_secs(ago));
                let wait = format!(" in {minutes} min.");
                for unit in [UnitFamily::Nbt, UnitFamily::Nbtevo] {
                    let refused = refusal(Operation::start(unit));
                    assert!(refused.contains("lost contact") && refused.ends_with(&wait), "{ago}: {refused}");
                }
                assert!(refusal(Unlocker::start()).ends_with(&wait));
                // It can be asked, and it is not the unit that was lost.
                assert!(Operation::start(UnitFamily::Entrynav2).is_ok());
            });
        }
        with_own_work(OwnWork::NONE, || {
            lost(LOST_JOB);
            assert!(SSH_FAMILIES.iter().all(|unit| Operation::start(*unit).is_ok()) && Unlocker::start().is_ok());
        });
        // A lost job on an EntryNav2: a new attempt repairs it, but the unlocker would restart that unit too.
        with_own_work(OwnWork::NONE, || {
            let lost_job = |ago| own_work().lost_until = Some(Instant::now() + LOST_JOB - ago);
            lost_job(Duration::from_secs(70));
            assert!(SSH_FAMILIES.iter().all(|unit| Operation::start(*unit).is_ok()));
            for refused in [refusal(Unlocker::may_start()), refusal(Unlocker::start())] {
                assert!(refused.contains("lost contact") && refused.ends_with(" in 4 min."), "{refused}");
            }
            // It waits for whatever ends last.
            lost(Duration::from_secs(130));
            assert!(refusal(Unlocker::start()).ends_with(" in 4 min."));
            lost(Duration::from_secs(10));
            assert!(refusal(Unlocker::start()).ends_with(" in 5 min."));
            lost(LOST_JOB);
            lost_job(LOST_JOB);
            assert!(Unlocker::start().is_ok());
        });
    }

    #[test]
    fn a_restart_and_a_job_shut_each_other_out() {
        let may_start = || Following::start().map(|mut job| job.ended = true).is_ok();
        with_own_work(OwnWork::NONE, || {
            let job = Following::start().unwrap();
            assert!(Restarting::start().is_err());
            drop(job);
            // A lost job does not keep a restart from being tried: the head unit can be asked for it.
            let (first, second) = (Restarting::start().unwrap(), Restarting::start().unwrap());
            assert!(!may_start());
            drop(first);
            assert!(!may_start());
            // Given up before anything was sent.
            drop(second);
            assert!(may_start());

            let session = block_on(async { connect(|_| vec![]).await.0 });
            let operation = operation();
            let work = Changing::start(&operation, &session).unwrap();
            assert!(Restarting::start().is_err());
            drop(work);
            let restart = Restarting::start().unwrap();
            assert_eq!(refusal(Changing::start(&operation, &session)), UNIT_RESTARTS);
            drop(operation);
            assert_eq!(refusal(Unlocker::start()), UNIT_RESTARTS);
            drop(restart);
        });
    }

    #[test]
    fn a_reset_that_may_have_arrived_keeps_jobs_away_for_a_while() {
        for (answer, arrived) in [
            (Ok(()), true),
            (Err("HSFZ write error: broken pipe"), true),
            (Err("Timed out waiting for HSFZ gateway response"), true),
            (Err("Cannot reach HSFZ gateway 169.254.1.1:6801 (timed out)"), false),
            (Err("Head unit refused reset (UDS NRC 0x22)"), false),
        ] {
            with_own_work(OwnWork::NONE, || {
                let answer = answer.map_err(String::from);
                let result = Restarting::start().unwrap().over_gateway(|| {
                    assert!(Following::start().is_err());
                    answer.clone()
                });
                assert_eq!(result, answer);
                assert_eq!(Following::start().is_err(), arrived, "{answer:?}");
            });
        }
        // What the head unit took over SSH before that stays true, and a further restart can be tried.
        for error in ["Cannot reach HSFZ gateway x", "Head unit refused reset (UDS NRC 0x22)"] {
            with_own_work(OwnWork::NONE, || {
                let mut restarting = Restarting::start().unwrap();
                restarting.taken = true;
                restarting.over_gateway(|| Err(error.into())).unwrap_err();
                assert!(Following::start().is_err());
                assert!(Restarting::start().is_ok());
            });
        }
        let ends = || own_work().going_down_until.is_some_and(|t| t <= Instant::now() + GOING_DOWN);
        with_own_work(OwnWork::NONE, || {
            let _ = std::panic::catch_unwind(|| Restarting::start().unwrap().over_gateway(|| panic!("in the task")));
            assert!(own_work().restarts == 0 && ends());
        });
    }

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn a_command_whose_end_nobody_saw_counts_as_lost() {
        let run = |before: fn() -> Vec<Step>, reply: fn() -> Vec<Step>, timeout| {
            with_own_work(OwnWork::NONE, || {
                block_on(async {
                    let (session, _) = connect(move |c| if c == "before" { before() } else { reply() }).await;
                    let _ = session.exec("before", timeout).await;
                    let operation = operation();
                    let work = Changing::start(&operation, &session).unwrap();
                    let _ = session.exec("change", timeout).await;
                    // What comes later does not hide it.
                    let _ = session.exec("change", timeout).await;
                    drop(work);
                });
                (own_job_may_run(true), own_work().jobs)
            })
        };
        let ended: fn() -> Vec<Step> = || done(0, "");
        assert_eq!(run(ended, ended, LONG), (false, 0));
        assert_eq!(run(ended, || done(1, ""), LONG), (false, 0));
        assert_eq!(run(ended, || vec![Step::Refuse], LONG), (false, 0));
        assert_eq!(run(ended, || vec![Step::Eof, Step::Close], LONG), (true, 0));
        assert_eq!(run(ended, || vec![Step::Disconnect], LONG), (true, 0));
        assert_eq!(run(ended, || vec![], Duration::from_millis(200)), (true, 0));
        // Before the first change nothing can be lost.
        assert_eq!(run(|| vec![], ended, Duration::from_millis(200)), (false, 0));
        assert_eq!(run(|| vec![Step::Disconnect], ended, LONG), (false, 0));
    }

    #[test]
    fn an_upload_whose_end_nobody_saw_counts_as_lost() {
        let run = |reply: fn() -> Vec<Step>| {
            with_own_work(OwnWork::NONE, || {
                block_on(async {
                    let (session, _) = connect(move |_| reply()).await;
                    let operation = operation();
                    let _work = Changing::start(&operation, &session).unwrap();
                    session.upload_verified("/x", b"hello", false).await.unwrap_err();
                });
                own_job_may_run(true)
            })
        };
        assert!(run(|| vec![Step::Disconnect]));
        assert!(run(|| vec![Step::Close]));
        assert!(!run(|| vec![Step::Err("full".into()), Step::Exit(1), Step::Close]));
        assert!(!run(|| vec![Step::Refuse]));
    }

    #[test]
    fn work_goes_on_over_another_connection() {
        let run = |first: fn() -> Vec<Step>, settles: bool, second: fn() -> Vec<Step>| {
            with_own_work(OwnWork::NONE, || {
                let lost = block_on(async {
                    let operation = operation();
                    let (session, _) = connect(move |_| first()).await;
                    let mut work = Changing::start(&operation, &session).unwrap();
                    let _ = session.exec("change", LONG).await;
                    // The old connection need not live any longer.
                    drop(session);
                    let (session, _) = connect(move |_| second()).await;
                    let _ = session.exec("look", LONG).await;
                    work.go_on(&session);
                    // It is one job all the time.
                    assert!(own_work().jobs == 1 && Restarting::start().is_err());
                    if settles {
                        work.settle();
                    }
                    let _ = session.exec("change", LONG).await;
                    assert_eq!(work.explain("x".into()) != "x", work.lost());
                    work.lost()
                });
                assert_eq!((own_job_may_run(true), own_work().jobs), (lost, 0));
                lost
            })
        };
        let (ended, cut): (fn() -> Vec<Step>, fn() -> Vec<Step>) = (|| done(0, ""), || vec![Step::Eof, Step::Close]);
        assert!(!run(ended, false, ended));
        assert!(run(cut, false, ended));
        assert!(!run(cut, true, ended));
        // Only what was lost before is settled.
        assert!(run(cut, true, cut));
        assert!(run(ended, false, cut));
    }

    #[test]
    fn work_that_nobody_waits_for_is_lost_only_during_a_command() {
        with_own_work(OwnWork::NONE, || {
            block_on(async {
                let asked = std::sync::Arc::new(tokio::sync::Notify::new());
                let there = asked.clone();
                let (session, _) = connect(move |_| {
                    there.notify_one();
                    vec![]
                })
                .await;
                let work = async {
                    let operation = operation();
                    let _work = Changing::start(&operation, &session).unwrap();
                    session.exec("change", LONG).await
                };
                tokio::select! {
                    _ = work => panic!("no answer yet"),
                    _ = asked.notified() => {}
                }
                assert!(own_job_may_run(true));
                // The operation is over, but not on the head unit.
                assert!(refusal(Operation::start(UnitFamily::Nbt)).ends_with(" in 5 min."));
                assert!(Operation::start(UnitFamily::Entrynav2).is_ok());
            });
        });
        with_own_work(OwnWork::NONE, || {
            let session = block_on(async { connect(|_| vec![]).await.0 });
            drop(Changing::start(&operation(), &session).unwrap());
            assert!(!own_job_may_run(false) && Operation::start(UnitFamily::Nbt).is_ok());
        });
    }

    #[test]
    fn the_end_of_another_command_does_not_hide_a_lost_one() {
        let run = |reply: fn() -> Vec<Step>| {
            with_own_work(OwnWork::NONE, || {
                block_on(async {
                    let [asked, answered] = [(); 2].map(|_| std::sync::Arc::new(tokio::sync::Notify::new()));
                    let there = asked.clone();
                    let (session, _) = connect(move |command| {
                        if command == "change" {
                            return reply();
                        }
                        there.notify_one();
                        [vec![Step::Wait(Duration::from_millis(100))], done(0, "")].into_iter().flatten().collect()
                    })
                    .await;
                    // It starts before the work and ends during it.
                    let read = async {
                        session.exec("read", LONG).await.unwrap();
                        answered.notify_one();
                    };
                    let work = async {
                        asked.notified().await;
                        let operation = operation();
                        let _work = Changing::start(&operation, &session).unwrap();
                        let _ = session.exec("change", LONG).await;
                        answered.notified().await;
                    };
                    tokio::join!(read, work);
                });
                own_job_may_run(true)
            })
        };
        assert!(run(|| vec![Step::Close]));
        assert!(!run(|| done(1, "")));
    }

    #[test]
    fn a_lost_job_and_a_lost_command_do_not_settle_each_other() {
        let in_an_hour = Some(Instant::now() + LONG * 60);
        let session = block_on(async { connect(|_| vec![]).await.0 });
        with_own_work(OwnWork { lost_until: in_an_hour, ..OwnWork::NONE }, || {
            drop(Changing::start(&operation(), &session).unwrap());
            assert!(own_job_may_run(false) && !own_job_may_run(true));
        });
        with_own_work(OwnWork { lost_command_until: in_an_hour, ..OwnWork::NONE }, || {
            drop(Changing::start(&operation(), &session).unwrap());
            Following::start().unwrap().ended = true;
            // Also when the EntryNav2 says that no job runs.
            assert!(own_job_may_run(true));
        });
    }
}
