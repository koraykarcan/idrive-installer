//! Restarts a head unit over SSH with the command its own projects use, and checks that it happened.

use crate::core::ssh::SshSession;
use crate::releases::catalog::UnitFamily;
use crate::units::nbtevo::detect_omap_target;
use std::time::Duration;

/// Printed by a unit that is still running some time after it accepted the restart.
const STILL_UP: &str = "IDI_STILL_UP";
const NO_TOOL: &str = "IDI_NO_TOOL";

#[derive(Debug, PartialEq, Eq)]
pub enum SshRestart {
    /// The unit went down.
    Restarting,
    /// The unit accepted the restart and is still shutting down.
    Accepted,
    /// The unit has no working restart command, with the reason.
    Failed(String),
}

/// systemd stops BMW's services first, which can take a few minutes.
const ENTRYNAV2: &str = "sync; systemctl reboot </dev/null || reboot </dev/null || exit 1; sleep 20; echo IDI_STILL_UP";

/// `nbt_reset` comes with the NBT packages and is not on the PATH. It also tells the package that this
/// restart is no crash. Same search order as the projects' own installer.
const NBT: &str = "R=/var/opt/hmi/data/rw/NbtAndroidAutoRT; S=/fs/ram3/nbt-aa-slot; \
    test -x $S/nbt_reset || S=$R/slot-`sed 1q $R/slot 2>/dev/null`; \
    test -x $S/nbt_reset || S=$R; \
    test -x $S/nbt_reset || { echo IDI_NO_TOOL; exit 0; }; \
    sync; LD_LIBRARY_PATH=/opt/sys/lib:/lib:/usr/lib $S/nbt_reset || exit 1; sleep 15; echo IDI_STILL_UP";

/// Runs on hu-omap. BMW's own tool: only `appreset` is ever used, other commands of it switch the unit
/// into persistent modes. The two marker files tell CarPlay Advanced Settings that this restart is no
/// failed start. On some software the tool returns 0 and nothing happens, hence the check at the end.
const NBTEVO: &str = "D=/var/opt/hmi/data/rw/carplaymenu; T=; N=; \
    for f in /opt/core/bin/OnOffDSICommander /opt/car/bin/OnOffDSICommander; do [ -z \"$T\" ] && [ -f $f ] && T=$f; done; \
    if [ -z \"$T\" ] && [ -f /net/hu-jacinto/opt/car/bin/OnOffDSICommander ]; then T=/opt/car/bin/OnOffDSICommander; N=\"on -f hu-jacinto\"; fi; \
    [ -n \"$T\" ] || { echo IDI_NO_TOOL; exit 0; }; \
    rm -f $D/boot_pending; [ -d $D ] && echo 1 > $D/restart_asked; \
    sync; $N $T appreset || exit 1; sleep 20; echo IDI_STILL_UP";

pub async fn restart_over_ssh(session: &SshSession, unit: UnitFamily) -> SshRestart {
    let (command, are_you_there) = match unit {
        UnitFamily::Entrynav2 => (ENTRYNAV2.to_string(), "true".to_string()),
        UnitFamily::Nbt => (NBT.to_string(), "true".to_string()),
        UnitFamily::Nbtevo => match detect_omap_target(session).await {
            Ok(omap) => (omap.ksh_cmd(NBTEVO), omap.ksh_cmd("true")),
            Err(e) => return SshRestart::Failed(e),
        },
        UnitFamily::Cic => return SshRestart::Failed("CIC HIGH has no SSH.".into()),
    };
    // Proves that the link works, so that a lost connection below means that the unit went down.
    if let Err(e) = session.exec(&are_you_there, Duration::from_secs(10)).await {
        return SshRestart::Failed(e);
    }
    let mut reply = session
        .exec(&command, Duration::from_secs(60))
        .await
        .map(|out| (out.exit_code, out.stdout));
    // The command failed, or the board it ran on went down while another board keeps the connection.
    if reply.as_ref().is_ok_and(|(code, _)| *code != 0) {
        let there = session.exec(&are_you_there, Duration::from_secs(10)).await;
        if !there.is_ok_and(|out| out.exit_code == 0) {
            reply = Err("the unit went down".into());
        }
    }
    judge(unit, reply)
}

fn judge(unit: UnitFamily, reply: Result<(i32, String), String>) -> SshRestart {
    match reply {
        // The connection ended with the unit.
        Err(_) => SshRestart::Restarting,
        Ok((_, out)) if out.contains(NO_TOOL) => {
            SshRestart::Failed("The head unit has no restart command.".into())
        }
        Ok((_, out)) if out.contains(STILL_UP) => match unit {
            UnitFamily::Entrynav2 => SshRestart::Accepted,
            _ => SshRestart::Failed("The head unit accepted the restart but is still running.".into()),
        },
        Ok((0, _)) => SshRestart::Restarting,
        Ok((code, _)) => SshRestart::Failed(format!("The restart command failed (exit {code}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_unit_that_went_down_counts_as_restarting() {
        let ok = |out: &str| Ok((0, out.to_string()));
        for unit in [UnitFamily::Entrynav2, UnitFamily::Nbt, UnitFamily::Nbtevo] {
            assert_eq!(judge(unit, Err("closed".into())), SshRestart::Restarting);
            assert!(matches!(judge(unit, Ok((1, String::new()))), SshRestart::Failed(_)));
            assert!(matches!(judge(unit, ok(NO_TOOL)), SshRestart::Failed(_)));
        }
        assert!(matches!(judge(UnitFamily::Nbt, ok(STILL_UP)), SshRestart::Failed(_)));
        assert!(matches!(judge(UnitFamily::Nbtevo, ok(STILL_UP)), SshRestart::Failed(_)));
        assert_eq!(judge(UnitFamily::Entrynav2, ok(STILL_UP)), SshRestart::Accepted);
    }

    #[test]
    fn commands_print_the_markers_and_fit_into_the_ksh_quotes() {
        for command in [ENTRYNAV2, NBT, NBTEVO] {
            assert!(command.contains(STILL_UP));
        }
        assert!(NBT.contains(NO_TOOL) && NBTEVO.contains(NO_TOOL));
        assert!(!NBTEVO.contains('\''));
    }
}
