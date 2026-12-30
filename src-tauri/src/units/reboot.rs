//! Restarts a head unit over SSH with the command its own projects use, and checks that it happened.

use crate::core::ssh::{SshSession, COMMAND_REFUSED, LOGIN_TIMED_OUT};
use crate::releases::catalog::UnitFamily;
use crate::units::entrynav2_job::installed;
use crate::units::nbtevo::detect_omap_target;
use crate::units::nbtevo_id4;
use crate::units::{probe_ssh_unit, NoTarget, OMAP};
use std::time::Duration;

/// Printed by a unit that is still running some time after it accepted the restart.
const STILL_UP: &str = "IDI_STILL_UP";
const NO_TOOL: &str = "IDI_NO_TOOL";
/// Printed on EntryNav2 when `systemctl reboot` itself took the restart.
const ACCEPTED: &str = "IDI_ACCEPTED";
/// A unit that goes down can answer for some more seconds.
const PROBE_PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });

#[derive(Debug, PartialEq, Eq)]
pub enum SshRestart {
    /// The unit went down.
    Restarting,
    /// The unit accepted the restart and is still shutting down.
    Accepted,
    /// The unit did not restart over SSH, with the reason. Another way may work.
    Failed(String),
    /// This unit must not be restarted at all, with the reason.
    Refused(String),
}

impl SshRestart {
    /// A changed host key can mean another device. A unit that wants another password, or does not end the
    /// login, is there and may be busy. Any other error means that SSH is not usable.
    pub fn without_connection(unit: UnitFamily, error: String) -> Self {
        if error.starts_with("HOST_KEY_MISMATCH") {
            Self::Refused(error)
        } else if error.starts_with("SSH authentication failed") || error == LOGIN_TIMED_OUT {
            no_clear_answer(unit, error)
        } else {
            Self::Failed(error)
        }
    }
}

pub const CIC_HAS_NO_SSH: &str = "CIC HIGH has no SSH.";
const NO_ANSWER: &str = "The head unit did not answer over SSH before the restart.";
const UPDATE_RUNS: &str = "Not restarted: a software update of the car is running. Let it finish, and do not switch the head unit off meanwhile.";
const SAID_NOTHING: &str = "The head unit did not say whether it restarts. Wait 3 minutes. If it did not restart by then, try again.";
const JOB_RUNS: &str = "Not restarted: the head unit is still installing or removing a package. Wait a few minutes, then try again.";

/// The unit is there, but gave no answer that can be used. An EntryNav2 may be busy with a job, and an NBT EVO
/// with iDrive 4 with a software update, which any restart would cut off: it must say clearly that it is not.
/// Without a connection this is never asked.
fn no_clear_answer(unit: UnitFamily, reason: String) -> SshRestart {
    if unit == UnitFamily::NbtevoId4 {
        return SshRestart::Refused(format!(
            "Not restarted: the head unit did not say whether a software update of the car is running. Wait a few minutes, then try again. \
             If no update is running, hold the head unit power button for about 30 seconds. ({reason})"
        ));
    }
    if unit != UnitFamily::Entrynav2 {
        return SshRestart::Failed(reason);
    }
    SshRestart::Refused(format!(
        "Not restarted: the head unit did not say whether it is still installing or removing a package. Wait a few minutes, then try again. \
         If nothing changes, hold the head unit power button for about 30 seconds. ({reason})"
    ))
}

/// systemd stops BMW's services first, which can take a few minutes.
const ENTRYNAV2: &str = "sync; if systemctl reboot </dev/null; then echo IDI_ACCEPTED; else reboot </dev/null || exit 1; fi; \
    sleep 20; echo IDI_STILL_UP";

/// `nbt_reset` comes with the NBT packages and is not on the PATH. It also tells the package that this
/// restart is no crash. Same search order as the projects' own installer. The slot file is only read as
/// `a` or `b`: its content must not become part of a root command.
const NBT: &str = r#"R=/var/opt/hmi/data/rw/NbtAndroidAutoRT; S=/fs/ram3/nbt-aa-slot
test -x "$S/nbt_reset" || case `sed 1q "$R/slot" 2>/dev/null` in a) S="$R/slot-a";; b) S="$R/slot-b";; esac
test -x "$S/nbt_reset" || S="$R"
test -x "$S/nbt_reset" || { echo IDI_NO_TOOL; exit 0; }
sync; LD_LIBRARY_PATH=/opt/sys/lib:/lib:/usr/lib "$S/nbt_reset" || exit 1; sleep 15; echo IDI_STILL_UP"#;

/// Runs on hu-omap. BMW's own tool: only `appreset` is ever used, other commands of it switch the unit
/// into persistent modes. The two marker files tell CarPlay Advanced Settings that this restart is no
/// failed start. On some software the tool returns 0 and nothing happens, hence the check at the end.
const NBTEVO: &str = "D=/var/opt/hmi/data/rw/carplaymenu; T=; N=; \
    for f in /opt/core/bin/OnOffDSICommander /opt/car/bin/OnOffDSICommander; do [ -z \"$T\" ] && [ -f $f ] && T=$f; done; \
    if [ -z \"$T\" ] && [ -f /net/hu-jacinto/opt/car/bin/OnOffDSICommander ]; then T=/opt/car/bin/OnOffDSICommander; N=\"on -f hu-jacinto\"; fi; \
    [ -n \"$T\" ] || { echo IDI_NO_TOOL; exit 0; }; \
    rm -f $D/boot_pending; [ -d $D ] && echo 1 > $D/restart_asked; \
    sync; $N $T appreset || exit 1; sleep 20; echo IDI_STILL_UP";

/// `taken` is true from the moment the unit may be going down, also if this future is dropped then.
pub async fn restart_over_ssh(session: &SshSession, unit: UnitFamily, taken: &mut bool) -> SshRestart {
    restart(session, unit, PROBE_PAUSE, taken).await
}

async fn restart(session: &SshSession, unit: UnitFamily, pause: Duration, taken: &mut bool) -> SshRestart {
    // Without a working link, the checks below could not tell a wrong unit from no answer.
    if !answers(session, "true").await {
        return no_clear_answer(unit, NO_ANSWER.into());
    }
    let (command, are_you_there) = match unit {
        UnitFamily::Entrynav2 | UnitFamily::Nbt | UnitFamily::NbtevoId4 => {
            match probe_ssh_unit(session, unit).await {
                Ok(probe) if probe.matches_expected => {}
                Ok(probe) => return SshRestart::Refused(wrong_unit(unit, probe.detected_unit)),
                Err(NoTarget::NoAnswer(e)) => return no_clear_answer(unit, e),
                Err(NoTarget::WrongUnit(e)) => return SshRestart::Refused(e),
            }
            if unit == UnitFamily::Entrynav2 {
                match installed(session).await {
                    Ok(state) if !state.busy => {}
                    Ok(_) => return SshRestart::Refused(JOB_RUNS.into()),
                    Err(e) => return no_clear_answer(unit, e),
                }
            }
            match unit {
                UnitFamily::NbtevoId4 => (nbtevo_id4::restart_command(), format!("on -f {OMAP} sh -c true")),
                UnitFamily::Nbt => (NBT.to_string(), "true".to_string()),
                _ => (ENTRYNAV2.to_string(), "true".to_string()),
            }
        }
        UnitFamily::Nbtevo => match detect_omap_target(session).await {
            Ok(omap) => (omap.ksh_cmd(NBTEVO), omap.ksh_cmd("true")),
            Err(NoTarget::NoAnswer(e)) => return SshRestart::Failed(e),
            Err(NoTarget::WrongUnit(e)) => return SshRestart::Refused(e),
        },
        UnitFamily::Cic => return SshRestart::Refused(CIC_HAS_NO_SSH.into()),
    };
    // Only a unit that answers now can be seen to go down below.
    if !answers(session, &are_you_there).await {
        return match unit {
            UnitFamily::NbtevoId4 => no_clear_answer(unit, NO_ANSWER.into()),
            _ => SshRestart::Failed(NO_ANSWER.into()),
        };
    }
    *taken = true;
    // The script on an iDrive 4 unit first stops its programs, which can take minutes, and may have to do it twice.
    let timeout = Duration::from_secs(if unit == UnitFamily::NbtevoId4 { 540 } else { 60 });
    let reply = session
        .exec(&command, timeout)
        .await
        .map(|out| (out.exit_code, out.stdout));
    let printed = |marker| reply.as_ref().is_ok_and(|(_, out)| out.contains(marker));
    let still_up =
        printed(STILL_UP) || printed(NO_TOOL) || keeps_answering(session, &are_you_there, pause).await;
    // The script has said no. A unit that is slow after that, as during an update, does not restart.
    let said_no = unit == UnitFamily::NbtevoId4 && matches!(&reply, Ok((1, out)) if !out.trim().is_empty());
    if (still_up || said_no) && did_not_begin(&reply) {
        *taken = false;
    }
    if unit == UnitFamily::NbtevoId4 && (still_up || said_no) {
        if let Some(refused) = id4_refusal(&reply) {
            return refused;
        }
    }
    judge(reply, still_up)
}

/// Why the script on an iDrive 4 unit did not restart it. It refuses during a software update of the car, and
/// while the hotspot has other settings than the car's own. Then the gateway must not reset the unit either.
/// So this is the answer to everything but the few replies that show that nothing speaks against a reset.
fn id4_refusal(reply: &Result<(i32, String), String>) -> Option<SshRestart> {
    let reason = match reply {
        Err(e) if e.starts_with(COMMAND_REFUSED) => return Some(no_clear_answer(UnitFamily::NbtevoId4, e.clone())),
        Err(e) => e.as_str(),
        Ok((_, out)) if [NO_TOOL, nbtevo_id4::RESTART_ASKED, "OnOffDSICommander not found"].iter().any(|ok| out.contains(ok)) => {
            return None;
        }
        Ok((_, out)) if out.contains(nbtevo_id4::UPDATE_RUNS) => return Some(SshRestart::Refused(UPDATE_RUNS.into())),
        // The shell can have ended because the unit goes down.
        Ok((_, out)) if out.trim().is_empty() => return Some(SshRestart::Refused(SAID_NOTHING.into())),
        Ok((_, out)) => out.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default(),
    };
    Some(SshRestart::Refused(format!(
        "Not restarted: the package on the head unit did not allow it ({reason}). Wait a few minutes, then try again. \
         If it says the same again, hold the head unit power button for about 30 seconds."
    )))
}

/// Whether the reply proves that no restart began: the command did not run, found no tool, or ended with its
/// own `exit 1` after every way to restart failed. Another code can come from a shell that the unit has
/// stopped.
fn did_not_begin(reply: &Result<(i32, String), String>) -> bool {
    match reply {
        Err(e) => e.starts_with(COMMAND_REFUSED),
        Ok((code, out)) => out.contains(NO_TOOL) || (*code == 1 && !out.contains(ACCEPTED)),
    }
}

fn wrong_unit(expected: UnitFamily, detected: Option<UnitFamily>) -> String {
    let detected = detected.map_or("unknown".to_string(), |unit| format!("{unit:?}"));
    format!(
        "Not restarted: this is not the selected head unit (expected {expected:?}, detected {detected}). \
         If iDrive is still starting, wait 2 minutes and try again."
    )
}

async fn answers(session: &SshSession, command: &str) -> bool {
    session
        .exec(command, Duration::from_secs(10))
        .await
        .is_ok_and(|out| out.exit_code == 0)
}

/// False as soon as the unit, or the board that restarts, does not answer. A refused command is an answer.
async fn keeps_answering(session: &SshSession, are_you_there: &str, pause: Duration) -> bool {
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(pause).await;
        }
        match session.exec(are_you_there, Duration::from_secs(10)).await {
            Ok(out) if out.exit_code == 0 => {}
            Err(e) if e.starts_with(COMMAND_REFUSED) => {}
            _ => return false,
        }
    }
    true
}

fn judge(reply: Result<(i32, String), String>, still_up: bool) -> SshRestart {
    if !still_up {
        return SshRestart::Restarting;
    }
    match reply {
        Err(e) => SshRestart::Failed(format!("The head unit is still running ({e}).")),
        Ok((_, out)) if out.contains(NO_TOOL) => {
            SshRestart::Failed("The head unit has no restart command.".into())
        }
        Ok((_, out)) if out.contains(ACCEPTED) => SshRestart::Accepted,
        Ok((0, _)) => {
            SshRestart::Failed("The head unit accepted the restart but is still running.".into())
        }
        Ok((code, _)) => SshRestart::Failed(format!("The restart command failed (exit {code}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ssh::fake::{block_on, connect, done, Seen, Step};
    use crate::units::ANSWER_END;
    use std::sync::atomic::{AtomicBool, Ordering};

    const EN2_PROBE: &str = "Linux entrynav 3.8.13 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\n";
    const NBT_PROBE: &str = "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW\n";
    const STARTING_PROBE: &str = "QNX hu-jacinto 6.5.0 J5 armle\n---MARKER---\nHAS_NBT_RW\n";
    const ID4_PROBE: &str = "QNX hu-jacinto 6.5.0 J5 armle\n---MARKER---\nHAS_ID4\nHAS_OMAP\n";
    const EVO_TARGET: &str = "S=QNX\nN=hu-jacinto\nEVO_ID5\nEVO_OMAP\n";

    fn is_restart(command: &str) -> bool {
        command.contains(STILL_UP)
    }

    fn asks_for_a_job(command: &str) -> bool {
        command.contains("job_running && echo @@busy")
    }

    /// Restarts a unit that identifies as `probe` and answers the restart command with `reply`. After
    /// that, `true` ends with `after`, or the unit is gone.
    fn run(unit: UnitFamily, probe: &'static str, reply: fn() -> Vec<Step>, after: u32) -> (SshRestart, Seen) {
        let (result, seen, _) = run_and_mark(unit, probe, reply, after);
        (result, seen)
    }

    /// Also returns whether the unit may be going down.
    fn run_and_mark(
        unit: UnitFamily,
        probe: &'static str,
        reply: fn() -> Vec<Step>,
        after: u32,
    ) -> (SshRestart, Seen, bool) {
        block_on(async {
            let asked = AtomicBool::new(false);
            let (session, seen) = connect(move |command| {
                if is_restart(command) {
                    asked.store(true, Ordering::SeqCst);
                    reply()
                } else if command.starts_with("uname") || command.starts_with("echo S=") {
                    done(0, &format!("{probe}{ANSWER_END}\n"))
                } else if asks_for_a_job(command) {
                    done(0, "@@end\n")
                } else {
                    done(if asked.load(Ordering::SeqCst) { after } else { 0 }, "")
                }
            })
            .await;
            let mut taken = false;
            (restart(&session, unit, Duration::from_millis(10), &mut taken).await, seen, taken)
        })
    }

    #[test]
    fn a_unit_that_still_answers_is_not_restarting() {
        let no_status = || vec![Step::Eof, Step::Close];
        for (unit, probe) in [
            (UnitFamily::Entrynav2, EN2_PROBE),
            (UnitFamily::Nbt, NBT_PROBE),
            (UnitFamily::Nbtevo, EVO_TARGET),
        ] {
            for reply in [no_status, || done(0, ""), || done(1, ""), || done(0, NO_TOOL), || done(0, STILL_UP)] {
                let (result, _) = run(unit, probe, reply, 0);
                assert!(matches!(result, SshRestart::Failed(_)), "{unit:?}: {result:?}");
            }
        }
    }

    #[test]
    fn a_unit_that_stops_answering_is_restarting() {
        let gone = || vec![Step::Disconnect];
        assert_eq!(run(UnitFamily::Nbt, NBT_PROBE, gone, 0).0, SshRestart::Restarting);
        assert_eq!(run(UnitFamily::Entrynav2, EN2_PROBE, gone, 0).0, SshRestart::Restarting);
        // hu-jacinto keeps the connection while hu-omap is down.
        for reply in [|| done(0, ""), || done(1, "")] {
            assert_eq!(run(UnitFamily::Nbtevo, EVO_TARGET, reply, 1).0, SshRestart::Restarting);
            assert_eq!(run(UnitFamily::NbtevoId4, ID4_PROBE, reply, 1).0, SshRestart::Restarting);
        }
    }

    /// The gateway resets a unit after `Failed`, but not after `Refused`.
    #[test]
    fn the_script_on_an_idrive_4_unit_can_refuse_the_restart() {
        let update = run(UnitFamily::NbtevoId4, ID4_PROBE, || done(1, "a software update is running: no reboot\n"), 0).0;
        assert_eq!(update, SshRestart::Refused(UPDATE_RUNS.into()));
        for reply in [|| done(1, ""), || done(0, ""), || done(143, "")] {
            assert_eq!(run(UnitFamily::NbtevoId4, ID4_PROBE, reply, 0).0, SshRestart::Refused(SAID_NOTHING.into()));
        }
        let refusals: [fn() -> Vec<Step>; 5] = [
            // It waited for another start or stop.
            || done(1, "another start or stop has not ended after 150 s\n"),
            || done(1, "Killed\n"),
            || done(1, "stopped\nstop failed: no reboot\n"),
            || done(1, "the car's hotspot settings are not back: no reboot\n"),
            // It may still be stopping its programs.
            || vec![Step::Eof, Step::Close],
        ];
        for reply in refusals {
            let (result, _) = run(UnitFamily::NbtevoId4, ID4_PROBE, reply, 0);
            assert!(matches!(&result, SshRestart::Refused(e) if e.starts_with("Not restarted: the package")), "{result:?}");
        }
        // It did not get as far as the question about an update, or was not heard again after its answer.
        let (result, _, taken) = run_and_mark(UnitFamily::NbtevoId4, ID4_PROBE, || vec![Step::Refuse], 0);
        assert!(matches!(&result, SshRestart::Refused(e) if e.contains("did not say whether a software update")) && !taken);
        let (result, _, taken) =
            run_and_mark(UnitFamily::NbtevoId4, ID4_PROBE, || done(1, "a software update is running: no reboot\n"), 1);
        assert!(result == SshRestart::Refused(UPDATE_RUNS.into()) && !taken, "{result:?}");
        let failures: [fn() -> Vec<Step>; 3] = [
            || done(1, "OnOffDSICommander not found: no reboot\n"),
            || done(0, NO_TOOL),
            || done(0, "reboot: /opt/car/bin/OnOffDSICommander ecureset\nIDI_STILL_UP\n"),
        ];
        for (n, reply) in failures.into_iter().enumerate() {
            let (result, _, taken) = run_and_mark(UnitFamily::NbtevoId4, ID4_PROBE, reply, 0);
            // Number 2 took the restart and may still go down.
            assert!(matches!(result, SshRestart::Failed(_)) && taken == (n == 2), "{n}: {result:?}");
        }
    }

    #[test]
    fn entrynav2_may_take_its_time_only_after_systemctl_accepted() {
        let slow = || done(0, "IDI_ACCEPTED\nIDI_STILL_UP\n");
        assert_eq!(run(UnitFamily::Entrynav2, EN2_PROBE, slow, 0).0, SshRestart::Accepted);
        assert!(!NBT.contains(ACCEPTED) && !NBTEVO.contains(ACCEPTED));
    }

    #[test]
    fn a_unit_may_be_going_down_unless_it_proves_that_it_is_not() {
        let may_go_down: [fn() -> Vec<Step>; 7] = [
            || done(0, "IDI_ACCEPTED\nIDI_STILL_UP\n"),
            // The other command took the restart.
            || done(0, "IDI_STILL_UP\n"),
            || done(0, ""),
            // systemd stopped the shell.
            || done(143, ""),
            || done(1, "IDI_ACCEPTED\n"),
            // As after the 60 seconds: nobody knows.
            || vec![Step::Eof, Step::Close],
            || vec![Step::Disconnect],
        ];
        for (unit, probe) in
            [(UnitFamily::Entrynav2, EN2_PROBE), (UnitFamily::Nbt, NBT_PROBE), (UnitFamily::Nbtevo, EVO_TARGET)]
        {
            let mark = |reply, after| run_and_mark(unit, probe, reply, after).2;
            for reply in may_go_down {
                assert!(mark(reply, 0), "{unit:?} {}", reply().len());
            }
            for did_not_begin in [|| done(1, ""), || vec![Step::Refuse], || done(0, "IDI_NO_TOOL\n")] {
                assert!(!mark(did_not_begin, 0), "{unit:?}");
            }
            // It proves nothing if the unit is gone after that.
            assert!(mark(|| done(1, ""), 1), "{unit:?}");
        }
        // Nothing was sent.
        let (result, _, taken) = run_and_mark(UnitFamily::Entrynav2, NBT_PROBE, may_go_down[2], 0);
        assert!(matches!(result, SshRestart::Refused(_)) && !taken);
    }

    #[test]
    fn a_unit_that_does_not_answer_before_the_restart_gets_no_command() {
        block_on(async {
            let (session, seen) = connect(|_| done(1, "")).await;
            let result = restart(&session, UnitFamily::Nbt, Duration::ZERO, &mut false).await;
            assert!(matches!(result, SshRestart::Failed(_)));
            assert!(!seen.commands.lock().unwrap().iter().any(|c| is_restart(c)));
        });
    }

    /// Nobody has asked it for a software update then, so the gateway must not reset it.
    #[test]
    fn an_idrive_4_unit_without_a_clear_answer_is_not_reset() {
        let unclear = |result: SshRestart| {
            assert!(matches!(&result, SshRestart::Refused(e) if e.contains("did not say whether a software update")), "{result:?}")
        };
        // hu-omap runs no command, the probe is cut, nothing runs at all.
        let units: [fn(&str) -> Vec<Step>; 3] = [
            |c| if c.starts_with("on -f") { done(1, "") } else if c == "true" { done(0, "") } else { done(0, &format!("{ID4_PROBE}{ANSWER_END}\n")) },
            |c| if c == "true" { done(0, "") } else { done(143, "QNX") },
            |_| done(1, ""),
        ];
        for unit in units {
            block_on(async {
                let (session, seen) = connect(unit).await;
                unclear(restart(&session, UnitFamily::NbtevoId4, Duration::ZERO, &mut false).await);
                assert!(!seen.commands.lock().unwrap().iter().any(|c| is_restart(c)));
            });
        }
        for error in ["SSH authentication failed. Check root password.", LOGIN_TIMED_OUT] {
            unclear(SshRestart::without_connection(UnitFamily::NbtevoId4, error.into()));
        }
    }

    #[test]
    fn another_unit_gets_no_restart_command() {
        for (unit, probe) in [
            (UnitFamily::Entrynav2, NBT_PROBE),
            (UnitFamily::Nbt, EN2_PROBE),
            (UnitFamily::Nbt, ""),
            (UnitFamily::Nbtevo, "S=QNX\nN=hu-jacinto\n"),
            (UnitFamily::Nbtevo, "S=Linux\nN=entrynav\n"),
            // NBT EVO with iDrive 4, on either board.
            (UnitFamily::Nbt, "QNX hu-jacinto 6.5.0 J5 armle\n---MARKER---\nHAS_OMAP\nHAS_NBT_RW\n"),
            (UnitFamily::Nbtevo, "S=QNX\nN=hu-jacinto\nEVO_OMAP\n"),
            (UnitFamily::Nbtevo, "S=QNX\nN=hu-omap\n"),
            (UnitFamily::Nbt, ID4_PROBE),
            (UnitFamily::NbtevoId4, NBT_PROBE),
            (UnitFamily::NbtevoId4, "QNX hu-jacinto 6.5.0 J5 armle\n---MARKER---\nHAS_ID5\nHAS_ID4\nHAS_OMAP\n"),
        ] {
            let (result, seen) = run(unit, probe, || done(0, ""), 0);
            assert!(matches!(result, SshRestart::Refused(_)), "{unit:?}: {result:?}");
            assert!(!seen.commands.lock().unwrap().iter().any(|c| is_restart(c)));
        }
    }

    #[test]
    fn a_unit_that_is_still_starting_stops_the_restart() {
        for (unit, probe) in [
            (UnitFamily::Entrynav2, STARTING_PROBE),
            (UnitFamily::Nbt, STARTING_PROBE),
            (UnitFamily::Nbtevo, "S=QNX\nN=hu-jacinto\n"),
        ] {
            let (result, seen) = run(unit, probe, || done(0, ""), 0);
            assert!(
                matches!(&result, SshRestart::Refused(e) if e.starts_with("Could not tell yet")),
                "{unit:?}: {result:?}"
            );
            assert!(!seen.commands.lock().unwrap().iter().any(|c| is_restart(c)));
        }
    }

    #[test]
    fn a_unit_that_cannot_be_identified_for_lack_of_an_answer_leaves_the_other_way_open() {
        let cut: [fn() -> Vec<Step>; 4] = [
            || vec![Step::Disconnect],
            || done(143, ""),
            || done(128, "S=QNX\n"),
            || done(0, "S=QNX\nN=hu-jacinto\n"),
        ];
        for unit in [UnitFamily::Entrynav2, UnitFamily::Nbt, UnitFamily::Nbtevo] {
            for reply in cut {
                block_on(async {
                    let (session, seen) =
                        connect(move |command| if command == "true" { done(0, "") } else { reply() }).await;
                    let result = restart(&session, unit, Duration::ZERO, &mut false).await;
                    // An EntryNav2 could be busy with a job.
                    let open = matches!(result, SshRestart::Failed(_));
                    assert_eq!(open, unit != UnitFamily::Entrynav2, "{unit:?}: {result:?}");
                    assert!(!seen.commands.lock().unwrap().iter().any(|c| is_restart(c)));
                });
            }
        }
    }

    /// Restarts an EntryNav2 that answers `reply` when it is asked for a running job.
    fn run_with_job(reply: fn() -> Vec<Step>) -> SshRestart {
        block_on(async {
            let (session, seen) = connect(move |command| match command {
                c if c.starts_with("uname") => done(0, &format!("{EN2_PROBE}{ANSWER_END}\n")),
                c if asks_for_a_job(c) => reply(),
                _ => done(0, ""),
            })
            .await;
            let result = restart(&session, UnitFamily::Entrynav2, Duration::ZERO, &mut false).await;
            assert!(!seen.commands.lock().unwrap().iter().any(|c| is_restart(c)), "{result:?}");
            result
        })
    }

    #[test]
    fn an_entrynav2_with_a_running_job_is_not_restarted() {
        assert_eq!(run_with_job(|| done(0, "@@busy\n@@any\n@@end\n")), SshRestart::Refused(JOB_RUNS.into()));
    }

    #[test]
    fn an_unclear_answer_about_a_job_does_not_count_as_none() {
        let unclear: [fn() -> Vec<Step>; 6] = [
            || done(0, ""),
            || done(0, "@@any\n"),
            || done(143, "@@any\n@@end\n"),
            || done(127, "sh: not found\n"),
            || vec![Step::Out("@@end\n".into()), Step::Eof, Step::Close],
            || vec![Step::Disconnect],
        ];
        for reply in unclear {
            let result = run_with_job(reply);
            assert!(matches!(&result, SshRestart::Refused(e) if e.contains("did not say whether")), "{result:?}");
        }
    }

    #[test]
    fn an_entrynav2_that_runs_no_command_is_not_reset_either() {
        block_on(async {
            let (session, _) = connect(|_| vec![Step::Refuse]).await;
            let result = restart(&session, UnitFamily::Entrynav2, Duration::ZERO, &mut false).await;
            assert!(matches!(result, SshRestart::Refused(_)), "{result:?}");
        });
    }

    /// Runs the read-only script on this computer, where none of its tests is true.
    #[cfg(unix)]
    #[test]
    fn the_nbtevo_script_ends_well_when_nothing_is_found() {
        block_on(async {
            let (session, _) = connect(crate::core::ssh::fake::run_here).await;
            let result = restart(&session, UnitFamily::Nbtevo, Duration::ZERO, &mut false).await;
            assert!(matches!(&result, SshRestart::Refused(e) if e.starts_with("Expected QNX")), "{result:?}");
        });
    }

    #[test]
    fn only_a_changed_host_key_stops_the_other_way_to_restart() {
        let changed = "HOST_KEY_MISMATCH: expected SHA256:a, head unit presented SHA256:b.";
        for unit in [UnitFamily::Entrynav2, UnitFamily::Nbt] {
            assert_eq!(
                SshRestart::without_connection(unit, changed.into()),
                SshRestart::Refused(changed.into())
            );
            let unreachable = SshRestart::without_connection(unit, "Cannot connect to 1.2.3.4:22".into());
            assert!(matches!(unreachable, SshRestart::Failed(_)));
        }
    }

    #[test]
    fn a_login_that_fails_does_not_hide_a_job() {
        let wrong = "SSH authentication failed. Check root password (or leave empty on unlocked NBT EVO).";
        for error in [wrong, LOGIN_TIMED_OUT] {
            let result = SshRestart::without_connection(UnitFamily::Entrynav2, error.into());
            assert!(matches!(&result, SshRestart::Refused(e) if e.ends_with(&format!("({error})"))), "{result:?}");
            assert_eq!(
                SshRestart::without_connection(UnitFamily::Nbt, error.into()),
                SshRestart::Failed(error.into())
            );
        }
    }

    #[test]
    fn commands_print_the_markers_and_fit_into_the_ksh_quotes() {
        for command in [ENTRYNAV2, NBT, NBTEVO] {
            assert!(command.contains(STILL_UP));
        }
        assert!(NBT.contains(NO_TOOL) && NBTEVO.contains(NO_TOOL));
        assert!(ENTRYNAV2.contains(ACCEPTED));
        assert!(!NBTEVO.contains('\''));
    }

    /// Runs a restart command on this computer. Its PATH holds nothing but the given stand-ins, so no
    /// real restart tool can be reached.
    #[cfg(unix)]
    fn run_locally(dir: &std::path::Path, script: &str, tools: &[(&str, &str)]) -> String {
        let bin = dir.join("bin");
        for (name, body) in tools {
            write_tool(&bin.join(name), body);
        }
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", script])
            .env("PATH", &bin)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[cfg(unix)]
    fn write_tool(path: &std::path::Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("idi-restart-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn nbt_runs_only_the_tool_of_a_known_slot() {
        let dir = test_dir("nbt");
        let script = NBT
            .replace("/var/opt/hmi/data/rw/NbtAndroidAutoRT", dir.join("rt").to_str().unwrap())
            .replace("/fs/ram3/nbt-aa-slot", dir.join("link").to_str().unwrap());
        let tools = [("sync", ""), ("sleep", ""), ("sed", "while read -r l; do echo \"$l\"; break; done < \"$2\"")];
        let run = |slot: &str| {
            std::fs::write(dir.join("rt/slot"), slot).unwrap();
            run_locally(&dir, &script, &tools)
        };
        write_tool(&dir.join("rt/slot-a/nbt_reset"), "echo A");
        write_tool(&dir.join("rt/slot-b/nbt_reset"), "echo B");
        write_tool(&dir.join("evil/nbt_reset"), "echo EVIL");
        assert_eq!(run("a\n"), "A\nIDI_STILL_UP\n");
        assert_eq!(run("b\nx\n"), "B\nIDI_STILL_UP\n");
        for slot in ["a/../../evil\n", "c\n", "a b\n", ""] {
            assert_eq!(run(slot), "IDI_NO_TOOL\n", "{slot:?}");
        }
        // Search order: the running slot, the selected slot, the folder itself.
        write_tool(&dir.join("rt/nbt_reset"), "echo ROOT");
        assert_eq!(run("c\n"), "ROOT\nIDI_STILL_UP\n");
        assert_eq!(run("b\n"), "B\nIDI_STILL_UP\n");
        write_tool(&dir.join("link/nbt_reset"), "echo LINK");
        assert_eq!(run("b\n"), "LINK\nIDI_STILL_UP\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn entrynav2_reports_accepted_only_for_systemctl() {
        let dir = test_dir("en2");
        let run = |systemctl, reboot| {
            let tools = [("sync", ""), ("sleep", ""), ("systemctl", systemctl), ("reboot", reboot)];
            run_locally(&dir, ENTRYNAV2, &tools)
        };
        assert_eq!(run("exit 0", "exit 1"), "IDI_ACCEPTED\nIDI_STILL_UP\n");
        assert_eq!(run("exit 1", "exit 0"), "IDI_STILL_UP\n");
        assert_eq!(run("exit 1", "exit 1"), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
