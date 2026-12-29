//! Keeps what this app changes on a head unit and its restarts apart, on all pages. The gateway resets
//! whatever head unit is connected, also one that does not answer over SSH, and then nobody else can tell
//! whether something runs there.

use crate::core::ssh::{ExecOutput, SshSession, COMMAND_REFUSED};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a job without a known end may still run. The messages about a lost connection say the same.
pub(crate) const LOST_JOB: Duration = Duration::from_secs(5 * 60);
/// How long a head unit that took a restart may still be on its way down. Until then it can start a job and
/// cut it off. The messages about the restart say the same.
const GOING_DOWN: Duration = Duration::from_secs(3 * 60);

pub(crate) const UNIT_RESTARTS: &str = "Not started: this app is restarting the head unit. Nothing was changed on it. Wait 3 minutes, then try again.";
pub const OWN_JOB_MAY_RUN: &str = "Not restarted: what this app started on the head unit may still be running. Keep the ignition on for 5 minutes, then connect again and check.";
const UNLOCKER_IS_OPEN: &str = "Not restarted: the SSH unlocker that this app opened is still open and may be writing to the head unit. Let it finish and close its window, then try again.";

/// Two calls from the window can overlap, so everything is counted.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OwnWork {
    /// Work from the moment before its first change until this app saw its end or lost it.
    pub jobs: usize,
    /// A lost job may run until then.
    pub lost_until: Option<Instant>,
    /// Open windows of the unlocker that writes to the head unit.
    pub unlockers: usize,
    /// Restarts that are being tried.
    pub restarts: usize,
    /// The head unit took a restart and may still be up until then.
    pub going_down_until: Option<Instant>,
}

impl OwnWork {
    pub const NONE: Self = Self { jobs: 0, lost_until: None, unlockers: 0, restarts: 0, going_down_until: None };

    fn allows_a_job(&self) -> Result<(), String> {
        if self.restarts > 0 || is_ahead(self.going_down_until) {
            return Err(UNIT_RESTARTS.into());
        }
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

/// Said again in `Following::start`, which counts. Before that it saves the user from waiting for nothing.
pub fn may_start_a_job() -> Result<(), String> {
    own_work().allows_a_job()
}

/// Whether a job of this app may still change the head unit. `unit_says_no`: the head unit itself has just
/// said that no job runs there. This settles it for a lost job, but not for one that is only starting.
pub fn own_job_may_run(unit_says_no: bool) -> bool {
    let own = own_work();
    own.jobs > 0 || (!unit_says_no && is_ahead(own.lost_until))
}

/// Work from the moment before its first change. If nobody sees the end of what runs on the head unit, it
/// counts as lost.
pub(crate) struct Following {
    pub ended: bool,
    /// The job that was lost before this one, if the end of this one proves that it is over.
    pub settles: Option<Instant>,
}

impl Following {
    /// A job that goes on by itself: `entrynav2_job.rs`. The head unit runs one at a time, and only from the
    /// last staging folder, so it settles an earlier one. Refuses while this app restarts the head unit. The
    /// other way round, see `Restarting::start`.
    pub fn start() -> Result<Self, String> {
        let mut own = own_work();
        own.allows_a_job()?;
        own.jobs += 1;
        Ok(Self { ended: false, settles: own.lost_until })
    }

    /// Work that this app does command by command. Without the link nothing follows, so only a command that
    /// `exec` runs can be lost. Nothing on these head units keeps two of them apart: it settles nothing.
    pub fn steps() -> Result<Self, String> {
        let mut work = Self::start()?;
        work.ended = true;
        work.settles = None;
        Ok(work)
    }

    /// Runs a command that takes long and goes on without the link.
    pub async fn exec(
        &mut self,
        session: &SshSession,
        command: &str,
        timeout: Duration,
    ) -> Result<ExecOutput, String> {
        self.ended = false;
        let out = session.exec(command, timeout).await;
        self.ended = !out.as_ref().is_err_and(|e| !e.starts_with(COMMAND_REFUSED));
        out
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

/// An open window of the unlocker that writes to the head unit through the gateway. It works by itself, and
/// this app only sees when it is closed.
pub(crate) struct Unlocker(());

impl Unlocker {
    pub fn start() -> Result<Self, String> {
        let mut own = own_work();
        own.allows_a_job()?;
        own.unlockers += 1;
        Ok(Self(()))
    }
}

impl Drop for Unlocker {
    fn drop(&mut self) {
        own_work().unlockers -= 1;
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

            let work = Following::steps().unwrap();
            assert!(Restarting::start().is_err());
            drop(work);
            let restart = Restarting::start().unwrap();
            assert!(Following::steps().is_err() && Unlocker::start().is_err());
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
        let run = |reply: fn() -> Vec<Step>, timeout| {
            with_own_work(OwnWork::NONE, || {
                block_on(async {
                    let (session, _) = connect(move |_| reply()).await;
                    let mut work = Following::steps().unwrap();
                    let _ = work.exec(&session, "script", timeout).await;
                });
                (own_job_may_run(false), own_work().jobs)
            })
        };
        assert_eq!(run(|| done(0, ""), LONG), (false, 0));
        assert_eq!(run(|| done(1, ""), LONG), (false, 0));
        assert_eq!(run(|| vec![Step::Refuse], LONG), (false, 0));
        assert_eq!(run(|| vec![Step::Eof, Step::Close], LONG), (true, 0));
        assert_eq!(run(|| vec![Step::Disconnect], LONG), (true, 0));
        assert_eq!(run(|| vec![], Duration::from_millis(100)), (true, 0));
    }

    #[test]
    fn work_that_nobody_waits_for_is_lost_only_during_its_script() {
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
                    let mut work = Following::steps().unwrap();
                    work.exec(&session, "script", LONG).await
                };
                tokio::select! {
                    _ = work => panic!("no answer yet"),
                    _ = asked.notified() => {}
                }
                assert!(own_job_may_run(false));
            });
        });
        with_own_work(OwnWork::NONE, || {
            drop(Following::steps().unwrap());
            assert!(!own_job_may_run(false));
        });
    }

    #[test]
    fn work_in_steps_does_not_settle_a_lost_job() {
        let lost = OwnWork { lost_until: Some(Instant::now() + LONG), ..OwnWork::NONE };
        with_own_work(lost, || {
            drop(Following::steps().unwrap());
            assert!(own_job_may_run(false));
        });
    }
}
