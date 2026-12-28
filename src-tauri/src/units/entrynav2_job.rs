//! Changes an EntryNav2 head unit with a job that runs there by itself.
//!
//! The scripts are those of the EntryNav2-CarPlay project's own desktop installer
//! (`desktop/internal/unit/scripts`), with the changes listed in `NOTICE.md`. The job goes on when the
//! cable comes off. For CarPlay it keeps settings and pairings on an update, and puts the previous
//! version back when a step fails. Android Auto uses the same staging folder, lock and job, because two
//! jobs at once would switch `/` between writable and read-only under each other.

use crate::core::logger::Logger;
use crate::core::ssh::{posix_cksum, SshAuth, SshSession};
use std::future::Future;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LOG_SOURCE: &str = "entrynav2";
/// Packages are uploaded here before the job uses them (`STAGE` in `common.sh`).
pub const STAGE: &str = "/tmp/carplay-stage";
const JOB_LIMIT: Duration = Duration::from_secs(15 * 60);
const RECONNECT_FOR: Duration = Duration::from_secs(3 * 60);
const POLL_EVERY: Duration = Duration::from_secs(2);
const COMMAND: Duration = Duration::from_secs(30);
/// A pulled cable gives no error for minutes. After this time a question to the unit counts as lost.
const ANSWER: Duration = Duration::from_secs(20);
/// The same with a new connection, which needs longer.
const CONNECT: Duration = Duration::from_secs(60);

const COMMON: &str = include_str!("entrynav2_scripts/common.sh");
const LAUNCH: &str = include_str!("entrynav2_scripts/launch.sh");
const JOB: &str = include_str!("entrynav2_scripts/job.sh");
const POLL: &str = include_str!("entrynav2_scripts/poll.sh");
pub const DRYRUN: &str = include_str!("entrynav2_scripts/dryrun.sh");
const NEW_STAGE: &str = include_str!("entrynav2_scripts/stage.sh");
const CLEAR_STAGE: &str = include_str!("entrynav2_scripts/unstage.sh");
/// Removes every published version. The copy on the unit is not used: it is on a partition that is
/// always writable, and no published version checks the paths in its manifest before it removes and
/// writes them as root. All of them write the same manifest, and this script knows the files of all.
const UNINSTALLER: &str = include_str!("entrynav2_scripts/uninstall.sh");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Installs, or updates and keeps settings and pairings.
    Install,
    /// Removes CarPlay and its pairings. After an update carplay.conf can stay behind.
    Uninstall,
    /// Copies the staged Android Auto files over an older version, if there is one.
    AaInstall,
    AaUninstall,
}

impl JobKind {
    pub fn vars(self) -> [(&'static str, String); 2] {
        let (action, keep) = match self {
            JobKind::Install => ("install", "1"),
            JobKind::Uninstall => ("uninstall", "0"),
            JobKind::AaInstall => ("aa-install", "0"),
            JobKind::AaUninstall => ("aa-uninstall", "0"),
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

/// Makes an empty staging folder and returns the free space, see `stage.sh`.
pub async fn new_stage(session: &SshSession) -> Result<String, String> {
    let out = session.exec(&remote(NEW_STAGE, &[]), COMMAND).await?;
    if out.stdout.contains("@@busy") {
        return Err(BUSY.into());
    }
    if !out.stdout.contains("@@end") {
        return Err(format!("Failed to prepare staging directory {STAGE}: {}", out.stderr.trim()));
    }
    Ok(out.stdout)
}

/// Removes the staging folder. The unit refuses while a job runs.
pub async fn clear_stage(session: &SshSession) {
    let _ = within(COMMAND, session.exec(&remote(CLEAR_STAGE, &[]), COMMAND)).await;
}

pub async fn upload_uninstaller(session: &SshSession) -> Result<(), String> {
    session
        .upload_verified(&format!("{STAGE}/uninstall.sh"), unix(UNINSTALLER).as_bytes(), true)
        .await
}

async fn within<T>(
    limit: Duration,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(limit, work)
        .await
        .unwrap_or_else(|_| Err("no answer from the head unit".into()))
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
        "incomplete" => "The operation failed. Android Auto is not complete on the head unit. Restart the head unit and try again.",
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

/// Starts the job, follows it and removes the staging folder. The package must be in the staging folder.
/// Returns a session that works, which can be a new one.
pub async fn run_job(
    session: SshSession,
    auth: &SshAuth,
    kind: JobKind,
    logger: &Logger,
) -> Result<SshSession, String> {
    // The same unit must answer after a reconnect.
    let auth = SshAuth { expected_host_key: Some(session.host_key_fingerprint.clone()), ..auth.clone() };
    let mut link = Some(session);
    let result = follow_job(&mut link, &auth, kind, logger).await;
    if let Some(session) = &link {
        clear_stage(session).await;
    }
    result?;
    link.ok_or_else(|| "The connection to the head unit is lost.".into())
}

/// Follows the job over a new connection when the old one breaks. `link` is empty afterwards if there is
/// none that works.
async fn follow_job(
    link: &mut Option<SshSession>,
    auth: &SshAuth,
    kind: JobKind,
    logger: &Logger,
) -> Result<(), String> {
    let Some(session) = link.as_ref() else {
        return Err("The connection to the head unit is lost.".into());
    };
    let job = unix(COMMON) + &unix(JOB);
    session
        .upload_verified(&format!("{STAGE}/job.sh"), job.as_bytes(), false)
        .await
        .map_err(|e| format!("Nothing was changed on the head unit. {e}"))?;

    let id = format!(
        "{:x}-{:x}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
    );
    let mut vars = kind.vars().to_vec();
    vars.push(("JOB_ID", id.clone()));
    vars.push(("JOB_CRC", posix_cksum(job.as_bytes()).to_string()));
    vars.push(("JOB_SIZE", job.len().to_string()));
    let mut started = false;
    match within(COMMAND, session.exec(&remote(LAUNCH, &vars), COMMAND)).await {
        Ok(o) if o.stdout.contains("@@started") => started = true,
        Ok(o) if o.stdout.contains("@@busy") => return Err(BUSY.into()),
        Ok(o) if o.stdout.contains("@@failed") => {
            return Err(format!(
                "The installation could not be started: {} Nothing was changed on the head unit.",
                o.stderr.trim()
            ))
        }
        // It may have started: ask below.
        other => logger.warn(
            LOG_SOURCE,
            format!(
                "The connection was lost while the installation was starting. {}",
                other.map_or_else(|e| e, |o| o.stderr.trim().to_string())
            ),
        ),
    }

    let limit = Instant::now() + JOB_LIMIT;
    let mut last_answer = Instant::now();
    let mut shown = 0;
    let poll = remote(POLL, &[("JOB_ID", id)]);
    loop {
        let p = match ask(link, auth, &poll).await {
            Ok(p) => p,
            Err(e) => {
                if link.take().is_some() {
                    logger.warn(
                        LOG_SOURCE,
                        "Connection lost. The head unit goes on by itself; keep the ignition on. Reconnecting...",
                    );
                }
                if let Some(message) = give_up(&e, last_answer.elapsed()) {
                    return Err(message);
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

        if let Some(result) = outcome(&p, started) {
            return result;
        }
        if Instant::now() > limit {
            return Err(BUSY.into());
        }
        started = true;
        tokio::time::sleep(POLL_EVERY).await;
    }
}

/// What to report when the unit does not answer, or None to try again.
fn give_up(error: &str, silent_for: Duration) -> Option<String> {
    // Another device answers at this address. The app looks for this word at the start.
    if error.starts_with("HOST_KEY_MISMATCH") {
        return Some(format!(
            "{error} The work that was started may still go on. Keep the ignition on for 5 minutes, then connect to the same head unit again and check."
        ));
    }
    (silent_for > RECONNECT_FOR).then(|| {
        format!("The connection to the head unit is lost, but the work goes on there. Keep the ignition on for 5 minutes, then connect again and check. ({error})")
    })
}

/// The result of the job, or None while it runs. `started` is false until the unit said that it started.
fn outcome(p: &Poll, started: bool) -> Option<Result<(), String>> {
    match (p.run.as_str(), p.code) {
        ("running", _) => None,
        ("none", _) if !started => Some(Err(
            "The connection was lost while the installation was starting. It is not known whether anything was changed. Check the head unit again before you go on.".into(),
        )),
        ("none", _) => Some(Err(
            "The head unit restarted during the installation. Check it again before you go on.".into(),
        )),
        (_, Some(0)) => Some(Ok(())),
        _ => Some(Err(format!("{} ({})", failure_text(&p.state), last_lines(&p.log, 4)))),
    }
}

async fn ask(link: &mut Option<SshSession>, auth: &SshAuth, poll: &str) -> Result<Poll, String> {
    let limit = if link.is_some() { ANSWER } else { CONNECT };
    within(limit, async {
        let session = match link {
            Some(session) => session,
            None => link.insert(SshSession::connect(auth).await?),
        };
        let out = session.exec(poll, COMMAND).await?.stdout;
        parse_poll(&out).ok_or_else(|| "unexpected answer from the head unit".to_string())
    })
    .await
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
    fn a_lost_start_does_not_claim_that_nothing_happened() {
        let p = |text: &str| parse_poll(text).unwrap();
        assert_eq!(outcome(&p("@@job running - -\n"), true), None);
        // The exit file is written a moment before the job ends.
        assert_eq!(outcome(&p("@@job running 0 installed\n"), true), None);
        assert_eq!(outcome(&p("@@job ended 0 installed\n"), true), Some(Ok(())));
        let error = |text: &str, started| outcome(&p(text), started).unwrap().unwrap_err();
        assert!(error("@@job none - -\n", false).contains("not known whether anything was changed"));
        assert!(error("@@job none - -\n", true).contains("restarted during"));
        assert!(error("@@job ended 1 unchanged\nERROR: x\n", true).contains("Nothing was changed"));
    }

    #[test]
    fn another_host_key_stops_at_once_and_other_errors_are_tried_again() {
        let mismatch = "HOST_KEY_MISMATCH: expected a, head unit presented b. Aborted before sending password.";
        let message = give_up(mismatch, Duration::ZERO).unwrap();
        assert!(message.starts_with(mismatch) && message.contains("may still go on"));
        assert_eq!(give_up("no answer", RECONNECT_FOR), None);
        assert!(give_up("no answer", RECONNECT_FOR + POLL_EVERY).unwrap().contains("(no answer)"));
    }

    #[test]
    fn a_dead_link_does_not_block() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let dead = std::future::pending::<Result<(), String>>();
        assert!(runtime.block_on(within(Duration::from_millis(5), dead)).is_err());
        assert_eq!(runtime.block_on(within(COMMAND, async { Ok(1) })), Ok(1));
    }

    #[test]
    fn commands_have_unix_line_ends_and_the_variables_before_the_script() {
        assert_eq!(unix("a\r\nb\n"), "a\nb\n");
        let c = remote(DRYRUN, &JobKind::Uninstall.vars());
        let at = |t: &str| c.find(t).unwrap();
        assert!(at("have_install()") < at("JOB_KEEP=0\n") && at("JOB_KEEP=0\n") < at("--dry-run"));
        assert!(UNINSTALLER.contains("--keep-data"));
        // pid_is_job recognises a starter by this name. Old kernels show 4096 bytes of a command line.
        assert!(remote(LAUNCH, &[]).find("carplay-installer").unwrap() < 4000);
    }

    /// Runs the scripts in a temporary directory, see `entrynav2_scripts/tests/run.sh`.
    #[cfg(unix)]
    fn run_scripts(test: &str) {
        let runner = concat!(env!("CARGO_MANIFEST_DIR"), "/src/units/entrynav2_scripts/tests/run.sh");
        let out = std::process::Command::new("sh").args([runner, test]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        println!("{text}");
        assert!(out.status.success(), "{text}\n{}", String::from_utf8_lossy(&out.stderr));
        assert!(text.ends_with(&format!("ok: {test}\n")));
    }

    macro_rules! script_tests {
        ($($name:ident)*) => {
            #[cfg(unix)]
            mod scripts {
                $(#[test] fn $name() { super::run_scripts(stringify!($name)); })*

                #[test]
                fn every_test_in_the_script_is_listed() {
                    let script = include_str!("entrynav2_scripts/tests/run.sh");
                    let there = script.lines().filter(|l| l.starts_with("test_")).count();
                    assert_eq!(there, [$(stringify!($name)),*].len());
                }
            }
        };
    }

    script_tests! {
        install
        update_keeps_settings
        failed_copy_brings_the_old_version_back
        failed_first_install_leaves_nothing
        wrong_file_brings_the_old_version_back
        interrupted_install_is_repaired
        removal
        removal_without_manifest
        manifest_with_restore_lines
        records_without_manifest
        bad_manifest_line_is_refused
        only_one_of_many_starters_gets_the_lock
        a_starter_owns_the_lock
        a_lock_taken_over_a_moment_ago_stays
        staging_folder_stays_while_a_job_runs
        staging_folder_is_not_made_through_a_link
        damaged_job_does_not_start
        unexpected_end_leaves_no_private_copies
        android_auto
    }
}
