//! Changes an EntryNav2 head unit with a job that runs there by itself.
//!
//! The scripts are those of the EntryNav2-CarPlay project's own desktop installer
//! (`desktop/internal/unit/scripts`), with the changes listed in `NOTICE.md`. The job goes on when the
//! cable comes off. For CarPlay it keeps settings and pairings on an update, and puts the previous
//! version back when a step fails. Android Auto uses the same staging folder, lock and job, because two
//! jobs at once would switch `/` between writable and read-only under each other.

use crate::core::logger::Logger;
use crate::core::ssh::{posix_cksum, ExecOutput, SshAuth, SshSession};
use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};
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
/// How long a job without a known end may still run. The messages about a lost connection say the same.
const LOST_JOB: Duration = Duration::from_secs(5 * 60);
/// How long a head unit that took a restart may still be on its way down. Until then it can start a job and
/// cut it off. The messages about the restart say the same.
const GOING_DOWN: Duration = Duration::from_secs(3 * 60);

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
    let out = session.exec(&remote(script, &[]), COMMAND).await?;
    let has = |mark: &str| out.stdout.lines().any(|l| l.trim() == mark);
    if !came_to_its_end(&out) {
        return Err("The head unit did not say what is installed. Nothing was changed.".into());
    }
    Ok(Installed { busy: has("@@busy"), any: has("@@any"), complete: has("@@complete") })
}

/// The scripts print this line last. Without it the answer can be cut off.
pub fn came_to_its_end(out: &ExecOutput) -> bool {
    out.exit_code == 0 && out.stdout.lines().last().is_some_and(|l| l.trim() == "@@end")
}

/// What this app does with the head unit. The gateway can also reset a head unit that does not answer over
/// SSH, and then nobody else can tell whether a job runs there. Two calls from the window can overlap, so
/// jobs and restarts are counted.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OwnWork {
    /// Jobs from the moment before they are started until this app saw their end or lost them.
    pub jobs: usize,
    /// A lost job may run until then.
    pub lost_until: Option<Instant>,
    /// Restarts that are being tried.
    pub restarts: usize,
    /// The head unit took a restart and may still be up until then.
    pub going_down_until: Option<Instant>,
}

impl OwnWork {
    pub const NONE: Self = Self { jobs: 0, lost_until: None, restarts: 0, going_down_until: None };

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

/// Whether a job of this app may still change the head unit. `unit_says_no`: the head unit itself has just
/// said that no job runs there. This settles it for a lost job, but not for one that is only starting.
pub fn own_job_may_run(unit_says_no: bool) -> bool {
    let own = own_work();
    own.jobs > 0 || (!unit_says_no && is_ahead(own.lost_until))
}

/// A job from the moment before it is started. If nobody sees its end, it counts as lost.
pub(crate) struct Following {
    ended: bool,
    /// The job that was lost before this one. It is over if this one ran: the head unit runs one at a time,
    /// and only from the last staging folder.
    settles: Option<Instant>,
}

impl Following {
    /// Refuses while this app restarts the head unit. The other way round, see `Restarting::start`.
    pub fn start() -> Result<Self, String> {
        let mut own = own_work();
        own.allows_a_job()?;
        own.jobs += 1;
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

/// A restart from the moment before it is tried. No job of this app starts while this value exists, so it has
/// to live as long as the restart can still be sent.
pub struct Restarting {
    /// The head unit took the restart, or may have.
    pub taken: bool,
}

impl Restarting {
    /// None if a job of this app runs.
    pub fn start() -> Option<Self> {
        let mut own = own_work();
        if own.jobs > 0 {
            return None;
        }
        own.restarts += 1;
        Some(Self { taken: false })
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

/// The staging folder of one operation. The head unit starts a job only from the folder with its number, and
/// only once.
pub struct Stage {
    id: String,
    /// The free space, see `stage.sh`.
    pub space: String,
}

pub const BUSY: &str = "An installation is still running on the head unit. Wait a few minutes, then try again.";
const UNIT_RESTARTS: &str = "Not started: this app is restarting the head unit. Nothing was changed on it. Wait 3 minutes, then try again.";

/// Makes an empty staging folder.
pub async fn new_stage(session: &SshSession) -> Result<Stage, String> {
    // Said again in `Following::start`, which counts. Here it saves the upload.
    own_work().allows_a_job()?;
    let id = format!(
        "{:x}-{:x}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
    );
    let out = session.exec(&remote(NEW_STAGE, &[("JOB_ID", id.clone())]), COMMAND).await?;
    if out.stdout.contains("@@busy") {
        return Err(BUSY.into());
    }
    if !came_to_its_end(&out) {
        return Err(format!("Failed to prepare staging directory {STAGE}: {}", out.stderr.trim()));
    }
    Ok(Stage { id, space: out.stdout })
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
    stage: Stage,
    kind: JobKind,
    logger: &Logger,
) -> Result<SshSession, String> {
    // The same unit must answer after a reconnect.
    let auth = SshAuth { expected_host_key: Some(session.host_key_fingerprint.clone()), ..auth.clone() };
    let mut link = Some(session);
    let result = follow_job(&mut link, &auth, stage.id, kind, logger).await;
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
    id: String,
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

    let mut vars = kind.vars().to_vec();
    vars.push(("JOB_ID", id.clone()));
    vars.push(("JOB_CRC", posix_cksum(job.as_bytes()).to_string()));
    vars.push(("JOB_SIZE", job.len().to_string()));
    let mut started = false;
    let mut following = Following::start()?;
    match within(COMMAND, session.exec(&remote(LAUNCH, &vars), COMMAND)).await {
        Ok(o) if o.stdout.contains("@@started") => started = true,
        // Another job runs there, so this one stays "not ended" and nothing resets the unit under it.
        Ok(o) if o.stdout.contains("@@busy") => return Err(BUSY.into()),
        Ok(o) if o.stdout.contains("@@failed") => {
            following.ended = true;
            // It never ran.
            following.settles = None;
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
            // Without a sign of the job it can still be on its way.
            following.ended = started || p.run != "none";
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
    use crate::core::ssh::fake::{block_on, connect, done, Seen, Step};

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

    /// Runs a job on a unit that answers launch.sh with `launch` and poll.sh with `poll`. Returns the result,
    /// what the app thought of the job when it was asked for its state, and what it thinks afterwards.
    fn run(launch: fn() -> Vec<Step>, poll: &'static str) -> (Result<(), String>, Vec<bool>, bool, Seen) {
        run_while(OwnWork::NONE, launch, poll)
    }

    /// The same while the app already does something else.
    fn run_while(
        own: OwnWork,
        launch: fn() -> Vec<Step>,
        poll: &'static str,
    ) -> (Result<(), String>, Vec<bool>, bool, Seen) {
        with_own_work(own, || {
            block_on(async {
                let sum = std::sync::Arc::new(Mutex::new(Vec::new()));
                let known = sum.clone();
                let script = unix(COMMON) + &unix(JOB);
                let cksum = format!("{} {} x", posix_cksum(script.as_bytes()), script.len());
                let (session, seen) = connect(move |command| match command {
                    c if c.starts_with("cksum") => done(0, &cksum),
                    c if c.contains("answer=$(") => launch(),
                    c if c.contains("echo \"@@job $run") => {
                        known.lock().unwrap().push(own_job_may_run(true));
                        done(0, poll)
                    }
                    _ => done(0, ""),
                })
                .await;
                let auth = SshAuth {
                    host: "127.0.0.1".into(),
                    port: 1,
                    user: "root".into(),
                    password: String::new(),
                    expected_host_key: None,
                };
                let dir = std::env::temp_dir().join(format!("idi-job-{}", std::process::id()));
                let logger = Logger::new(dir.clone());
                let stage = Stage { id: "1-a".into(), space: String::new() };
                let result = run_job(session, &auth, stage, JobKind::Install, &logger).await;
                let _ = std::fs::remove_dir_all(&dir);
                let during = sum.lock().unwrap().clone();
                (result.map(|_| ()), during, own_job_may_run(false), seen)
            })
        })
    }

    #[test]
    fn the_app_knows_about_its_job_until_it_saw_the_end() {
        let started = || done(0, "@@started\n");
        let (result, during, after, seen) = run(started, "@@job ended 0 installed\n");
        assert_eq!((result, during, after), (Ok(()), vec![true], false));
        // launch.sh and poll.sh ask for the staging folder of this operation.
        let commands = seen.commands.lock().unwrap();
        assert_eq!(commands.iter().filter(|c| c.contains("\nJOB_ID=1-a\n")).count(), 2);

        let (result, _, after, _) = run(started, "@@job ended 1 rolled_back\n");
        assert!(result.is_err() && !after);
        // The unit restarted: the job is gone.
        assert!(!run(started, "@@job none - -\n").2);
        assert!(!run(|| done(1, "@@failed\n"), "").2);

        // Another job runs, or nobody knows whether this one started.
        let (result, _, after, _) = run(|| done(0, "@@busy\n"), "");
        assert_eq!((result, after), (Err(BUSY.into()), true));
        let (result, _, after, _) = run(|| vec![Step::Eof, Step::Close], "@@job none - -\n");
        assert!(result.unwrap_err().contains("not known whether") && after);
    }

    fn in_a_minute() -> Option<Instant> {
        Some(Instant::now() + Duration::from_secs(60))
    }

    #[test]
    fn no_job_starts_while_this_app_restarts_the_unit() {
        let restarts = OwnWork { restarts: 1, ..OwnWork::NONE };
        let goes_down = OwnWork { going_down_until: in_a_minute(), ..OwnWork::NONE };
        for own in [restarts, goes_down] {
            // The restart came after the staging folder was made: the folder goes, and no job counts as lost.
            let (result, _, may_run, seen) = run_while(own, || done(0, "@@started\n"), "@@job ended 0 installed\n");
            assert_eq!((result, may_run), (Err(UNIT_RESTARTS.into()), false));
            let commands = seen.commands.lock().unwrap();
            assert!(!commands.iter().any(|c| c.ends_with(&unix(LAUNCH))));
            assert!(commands.last().unwrap().ends_with(&unix(CLEAR_STAGE)));

            // Before that, nothing is sent at all.
            with_own_work(own, || {
                block_on(async {
                    let (session, seen) = connect(|_| done(0, "@@end\n")).await;
                    assert_eq!(new_stage(&session).await.map(|_| ()), Err(UNIT_RESTARTS.into()));
                    assert!(seen.commands.lock().unwrap().is_empty());
                })
            });
        }
        let is_up_again = OwnWork { going_down_until: Some(Instant::now()), ..OwnWork::NONE };
        assert_eq!(run_while(is_up_again, || done(0, "@@started\n"), "@@job ended 0 installed\n").0, Ok(()));
    }

    #[test]
    fn a_restart_and_a_job_shut_each_other_out() {
        let may_start = || Following::start().map(|mut job| job.ended = true).is_ok();
        with_own_work(OwnWork::NONE, || {
            let job = Following::start().unwrap();
            assert!(Restarting::start().is_none());
            drop(job);
            // A lost job does not keep a restart from being tried: the head unit can be asked for it.
            let (first, second) = (Restarting::start().unwrap(), Restarting::start().unwrap());
            assert!(!may_start());
            drop(first);
            assert!(!may_start());
            // Given up before anything was sent.
            drop(second);
            assert!(may_start());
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
                assert!(Restarting::start().is_some());
            });
        }
        let ends = || own_work().going_down_until.is_some_and(|t| t <= Instant::now() + GOING_DOWN);
        with_own_work(OwnWork::NONE, || {
            let _ = std::panic::catch_unwind(|| Restarting::start().unwrap().over_gateway(|| panic!("in the task")));
            assert!(own_work().restarts == 0 && ends());
        });
    }

    #[test]
    fn the_end_of_one_job_says_nothing_about_another() {
        let ends = |mut job: Following| job.ended = true;
        with_own_work(OwnWork::NONE, || {
            let (first, second) = (Following::start().unwrap(), Following::start().unwrap());
            ends(first);
            assert!(own_job_may_run(true));
            ends(second);
            assert!(!own_job_may_run(false));

            // Lost after the other one started, so that one does not settle it.
            let (first, second) = (Following::start().unwrap(), Following::start().unwrap());
            drop(second);
            assert!(own_job_may_run(true));
            ends(first);
            assert!(own_job_may_run(false) && !own_job_may_run(true));
            // The next one ran, so the lost one is over.
            ends(Following::start().unwrap());
            assert!(!own_job_may_run(false));
        });
        // One that never ran settles nothing.
        let lost = OwnWork { lost_until: in_a_minute(), ..OwnWork::NONE };
        assert!(run_while(lost, || done(1, "@@failed\n"), "").2);
        assert!(!run_while(lost, || done(0, "@@started\n"), "@@job ended 0 installed\n").2);
    }

    #[test]
    fn a_cut_answer_about_the_unit_is_an_error() {
        let ask = |code, answer: &'static str| {
            block_on(async {
                let (session, _) = connect(move |_| done(code, answer)).await;
                installed(&session).await
            })
        };
        let state = ask(0, "@@busy\n@@any\n@@end\n").unwrap();
        assert!(state.busy && state.any && !state.complete);
        assert!(!ask(0, "@@end\n").unwrap().busy);
        for (code, cut) in [(0, ""), (0, "@@any\n"), (143, "@@any\n@@end\n"), (0, "@@end\n@@an")] {
            assert!(ask(code, cut).is_err(), "{code} {cut:?}");
        }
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
        // pid_is_job recognises a command by this name. Old kernels show 4096 bytes of a command line.
        assert!(remote(NEW_STAGE, &[]).find("carplay-installer").unwrap() < 4000);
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
        release_without_service_and_rule
        links_among_the_settings_lead_nowhere
        backup_that_is_a_link_is_refused
        data_folders_that_are_links_are_refused
        a_backup_folder_with_links_inside_is_refused
        records_that_are_no_plain_files_are_refused
        a_carplay_conf_that_is_no_file_is_refused
        only_one_of_many_starters_gets_the_lock
        old_locks_do_not_block
        a_job_of_the_other_app_keeps_the_lock
        a_lock_that_cannot_work_is_refused
        a_lock_without_room_is_not_a_running_job
        a_number_that_another_program_has_now
        a_command_killed_in_the_lock_does_not_block
        a_command_killed_later_does_not_block
        a_job_killed_at_its_start_does_not_block
        a_starter_killed_at_any_line_does_not_block
        starter_killed_before_the_job_has_the_lock
        starter_killed_before_the_answer
        a_staging_folder_is_used_once
        what_a_killed_job_leaves_running_keeps_the_lock
        a_job_killed_during_a_look_does_not_free_the_lock
        the_starter_leaves_the_login_group_first
        staging_folder_stays_while_a_job_runs
        staging_folder_is_not_made_through_a_link
        damaged_job_does_not_start
        unexpected_end_leaves_no_private_copies
        android_auto
    }
}
