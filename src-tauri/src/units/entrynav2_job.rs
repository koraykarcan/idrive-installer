//! Installs, updates and removes EntryNav2-CarPlay with a job that runs on the head unit by itself.
//!
//! The scripts are those of the project's own desktop installer (EntryNav2-CarPlay,
//! `desktop/internal/unit/scripts`). The job goes on when the cable comes off, keeps settings and
//! pairings on an update, and puts the previous version back when a step fails.

use crate::core::logger::Logger;
use crate::core::ssh::{SshAuth, SshSession};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LOG_SOURCE: &str = "entrynav2";
const JOB_FILE: &str = "/tmp/carplay-stage/job.sh";
const JOB_LIMIT: Duration = Duration::from_secs(15 * 60);
const RECONNECT_FOR: Duration = Duration::from_secs(3 * 60);
const POLL_EVERY: Duration = Duration::from_secs(2);
const COMMAND: Duration = Duration::from_secs(30);

const COMMON: &str = include_str!("entrynav2_scripts/common.sh");
const LAUNCH: &str = include_str!("entrynav2_scripts/launch.sh");
const JOB: &str = include_str!("entrynav2_scripts/job.sh");
const POLL: &str = include_str!("entrynav2_scripts/poll.sh");
pub const DRYRUN: &str = include_str!("entrynav2_scripts/dryrun.sh");
/// Prints the free space, and removes old uploads first.
pub const SPACE: &str = include_str!("entrynav2_scripts/space.sh");
/// For a unit without its own copy, for example after an interrupted installation.
pub const UNINSTALLER: &str = include_str!("entrynav2_scripts/uninstall.sh");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Installs, or updates and keeps settings and pairings.
    Install,
    /// Removes CarPlay and its pairings. After an update carplay.conf can stay behind.
    Uninstall,
}

impl JobKind {
    pub fn vars(self) -> [(&'static str, String); 2] {
        let (action, keep) = match self {
            JobKind::Install => ("install", "1"),
            JobKind::Uninstall => ("uninstall", "0"),
        };
        [("JOB_ACTION", action.into()), ("JOB_KEEP", keep.into())]
    }
}

/// Git on Windows can add carriage returns, which break sh.
pub fn unix(script: &str) -> String {
    script.replace("\r\n", "\n")
}

/// A command for the unit. The values come from this program, never from the user.
pub fn remote(script: &str, vars: &[(&str, String)]) -> String {
    let vars: String = vars.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    format!("{}{vars}{}", unix(COMMON), unix(script))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Installed {
    /// A job of an earlier attempt still runs. Its files in /tmp must not be touched.
    pub busy: bool,
    /// CarPlay is there, maybe only in part.
    pub any: bool,
    /// Installed with everything needed to remove it again.
    pub complete: bool,
}

pub async fn installed(session: &SshSession) -> Result<Installed, String> {
    let script = "job_running && echo @@busy\nhave_install && echo @@any\n\
        [ -f \"$BACKUP/manifest.txt\" ] && [ -f \"$BACKUP/uninstall.sh\" ] && echo @@complete\necho @@end\n";
    let out = session.exec(&remote(script, &[]), COMMAND).await?.stdout;
    let has = |mark: &str| out.lines().any(|l| l.trim() == mark);
    if !has("@@end") {
        return Err("The head unit did not say what is installed. Nothing was changed.".into());
    }
    Ok(Installed { busy: has("@@busy"), any: has("@@any"), complete: has("@@complete") })
}

pub const BUSY: &str = "An installation is still running on the head unit. Wait a few minutes, then try again.";

pub struct JobError {
    pub message: String,
    /// The job may still use its files in /tmp.
    pub keep_stage: bool,
}

fn job_error(message: impl Into<String>, keep_stage: bool) -> JobError {
    JobError { message: message.into(), keep_stage }
}

#[derive(Debug, PartialEq, Eq)]
struct Poll {
    run: String,
    code: Option<i32>,
    state: String,
    log: String,
}

fn parse_poll(out: &str) -> Option<Poll> {
    let (head, log) = out.split_once('\n')?;
    let fields: Vec<&str> = head.split_whitespace().collect();
    let ["@@job", run, code, state] = fields[..] else {
        return None;
    };
    Some(Poll { run: run.into(), code: code.parse().ok(), state: state.into(), log: log.into() })
}

/// What the job wrote about the unit when it failed.
fn failure_text(state: &str) -> String {
    let (base, writable) = match state.strip_suffix("_writable") {
        Some(base) => (base, " Restart the head unit before you drive."),
        None => (state, ""),
    };
    let text = match base {
        "unchanged" => "The operation failed. Nothing was changed on the head unit.",
        "rolled_back" => "The operation failed. The previous version is installed again.",
        "not_installed" => "The operation failed. The incomplete installation was removed; CarPlay is not installed.",
        "partial" => "The operation failed and the previous state could not be restored completely. Do not restart the head unit; try again.",
        _ => "The job ended without a result. Check the head unit again before you go on.",
    };
    format!("{text}{writable}")
}

fn last_lines(log: &str, n: usize) -> String {
    let lines: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("@@"))
        .collect();
    lines[lines.len().saturating_sub(n)..].join(" | ")
}

/// Starts the job and follows it, also over a new connection when this one breaks. The package must
/// be in `/tmp/carplay-stage`. Returns a session that works.
pub async fn run_job(
    session: SshSession,
    auth: &SshAuth,
    kind: JobKind,
    logger: &Logger,
) -> Result<SshSession, JobError> {
    let job = unix(COMMON) + &unix(JOB);
    session
        .upload_verified(JOB_FILE, job.as_bytes(), false)
        .await
        .map_err(|e| job_error(format!("{e} Nothing was changed on the head unit."), false))?;

    let id = format!(
        "{:x}-{:x}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
    );
    let mut vars = kind.vars().to_vec();
    vars.push(("JOB_ID", id.clone()));
    vars.push(("JOB_SIZE", job.len().to_string()));
    // launch.sh reads the job from its standard input.
    let launch = format!("exec < {JOB_FILE} || exit 1\n{}", remote(LAUNCH, &vars));
    let reply = session.exec(&launch, COMMAND).await.map(|o| (o.stdout, o.stderr));
    let mut started = false;
    match &reply {
        Ok((out, _)) if out.contains("@@started") => started = true,
        Ok((out, _)) if out.contains("@@busy") => return Err(job_error(BUSY, true)),
        Ok((out, err)) if out.contains("@@short") || !err.trim().is_empty() => {
            return Err(job_error(
                format!("The installation could not be started: {} Nothing was changed on the head unit.", err.trim()),
                false,
            ))
        }
        // It may have started: ask below.
        _ => logger.warn(LOG_SOURCE, "The connection was lost while the installation was starting."),
    }

    // The same unit must answer after a reconnect.
    let auth = SshAuth { expected_host_key: Some(session.host_key_fingerprint.clone()), ..auth.clone() };
    let mut link = Some(session);
    let limit = Instant::now() + JOB_LIMIT;
    let mut last_answer = Instant::now();
    let mut shown = 0;
    let poll = remote(POLL, &[("JOB_ID", id)]);
    loop {
        let answer = ask(&mut link, &auth, &poll).await;
        let p = match answer {
            Ok(p) => p,
            Err(e) => {
                if link.take().is_some() {
                    logger.warn(
                        LOG_SOURCE,
                        "Connection lost. The head unit goes on by itself; keep the ignition on. Reconnecting...",
                    );
                }
                if last_answer.elapsed() > RECONNECT_FOR {
                    return Err(job_error(
                        format!("The connection to the head unit is lost, but the work goes on there. Keep the ignition on for 5 minutes, then connect again and check. ({e})"),
                        true,
                    ));
                }
                tokio::time::sleep(POLL_EVERY).await;
                continue;
            }
        };
        last_answer = Instant::now();

        let lines: Vec<&str> = p.log.lines().collect();
        // The last line can be incomplete while the job runs.
        let ready = if p.run == "running" { lines.len().saturating_sub(1) } else { lines.len() };
        for line in lines.iter().take(ready).skip(shown).filter(|l| !l.trim().is_empty()) {
            logger.info(LOG_SOURCE, *line);
        }
        shown = shown.max(ready);

        match (p.run.as_str(), p.code) {
            ("none", _) if !started => {
                return Err(job_error("The installation did not start. Nothing was changed on the head unit.", false))
            }
            ("none", _) => {
                return Err(job_error(
                    "The head unit restarted during the installation. Check it again before you go on.",
                    false,
                ))
            }
            (_, Some(0)) => {
                return link.ok_or_else(|| job_error("The connection to the head unit is lost.", false))
            }
            ("running", None) if Instant::now() < limit => {}
            ("running", None) => return Err(job_error(BUSY, true)),
            _ => {
                return Err(job_error(
                    format!("{} ({})", failure_text(&p.state), last_lines(&p.log, 4)),
                    p.state == "partial",
                ))
            }
        }
        started = true;
        tokio::time::sleep(POLL_EVERY).await;
    }
}

async fn ask(link: &mut Option<SshSession>, auth: &SshAuth, poll: &str) -> Result<Poll, String> {
    let session = match link.take() {
        Some(session) => session,
        None => SshSession::connect(auth).await?,
    };
    let session = link.insert(session);
    let out = session.exec(poll, COMMAND).await?.stdout;
    parse_poll(&out).ok_or_else(|| "unexpected answer from the head unit".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_state_of_the_job() {
        let p = parse_poll("@@job ended 1 rolled_back\n@@step backup done\nERROR: x\n").unwrap();
        assert_eq!((p.run.as_str(), p.code, p.state.as_str()), ("ended", Some(1), "rolled_back"));
        assert_eq!(last_lines(&p.log, 3), "ERROR: x");
        let p = parse_poll("@@job running - -\n").unwrap();
        assert_eq!((p.run.as_str(), p.code), ("running", None));
        for cut in ["", "@@job", "@@job ended 1", "sh: not found\n", "@@job ended 1\n"] {
            assert_eq!(parse_poll(cut), None, "{cut:?}");
        }
    }

    #[test]
    fn every_result_says_what_is_on_the_unit() {
        assert!(failure_text("rolled_back").ends_with("installed again."));
        assert!(failure_text("rolled_back_writable").contains("Restart the head unit before you drive"));
        assert!(failure_text("partial").contains("Do not restart"));
        assert!(failure_text("-").contains("without a result"));
    }

    #[test]
    fn commands_have_unix_line_ends_and_the_variables_before_the_script() {
        assert_eq!(unix("a\r\nb\n"), "a\nb\n");
        let c = remote(DRYRUN, &JobKind::Uninstall.vars());
        let at = |t: &str| c.find(t).unwrap();
        assert!(at("have_install()") < at("JOB_KEEP=0\n") && at("JOB_KEEP=0\n") < at("--dry-run"));
        assert!(UNINSTALLER.contains("--keep-data"));
    }
}
