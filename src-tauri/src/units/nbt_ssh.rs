//! What is left to do on an original NBT after the SSH unlock file: SSH that stays without the USB stick, and BMW's
//! online services, which the start entry of that file blocks. Both follow src/sshopen.rs of
//! kdrcoding/bmw-headunit-carplay (GPL-3.0-only), but stop where that goes on without a clear answer.

use crate::core::logger::Logger;
use crate::core::net::ssh_answers;
use crate::core::ssh::{SshAuth, SshSession, Terminal, TERMINAL_QUIET};
use crate::releases::catalog::UnitFamily;
use crate::units::nbt::SRM_GUARD;
use crate::units::own_work::{Changing, Operation};
use crate::units::{complete_answer, probe_ssh_unit, OperationResult, SshConnectionParams, ANSWER_END};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LOG_SRC: &str = "nbt_ssh";
/// Where the SSH server of the unlock file answers.
const STICK_PORT: u16 = 31;
/// Where the SSH server of the head unit itself answers.
const OWN_PORT: u16 = 22;

async fn connect_to_nbt(params: &SshConnectionParams, logger: &Logger) -> Result<SshSession, String> {
    logger.info(LOG_SRC, format!("Connecting via SSH to {}@{}:{}...", params.user, params.host, params.port));
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    let probe = probe_ssh_unit(&session, UnitFamily::Nbt).await?;
    if !probe.matches_expected {
        return Err(format!(
            "Unit mismatch: expected NBT (iDrive 4), detected {:?} ({}). Nothing was changed.",
            probe.detected_unit, probe.os_info
        ));
    }
    Ok(session)
}

fn result(session: &SshSession, message: String, requires_reboot: bool, details: &[&str]) -> OperationResult {
    OperationResult {
        success: true,
        message,
        verified: true,
        requires_reboot,
        host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
        details: details.iter().map(|line| line.to_string()).collect(),
    }
}

// ---------------------------------------------------------------------------------------------- Permanent SSH

/// The shell for the terminal, with the libraries that the login of the unit sets.
const SHELL: &str = "LD_LIBRARY_PATH=/boot/lib:/lib:/usr/lib:/opt/sys/lib; export LD_LIBRARY_PATH; sh";
/// The ways to start the program for the settings of the unit. Starting it changes nothing.
const START: [&str; 3] = [
    "/opt/sys/bin/sysetshell",
    "(. /etc/profile 2>/dev/null; exec sysetshell)",
    "on -f hu-intel /opt/sys/bin/sysetshell",
];
const READ: &str = "getk SYS_DEBUG";
const SET: &str = "setk SYS_DEBUG=0x01";
const STORE: &str = "store";
/// An answer with one of these is an error. There is no other sign of one.
const BAD_WORDS: [&str; 13] = [
    "not found", "error", "denied", "invalid", "unknown", "fail", "incorrect", "no such", "not allowed", "refused",
    "cannot", "timeout", "timed out",
];
const AFTER_STORING: [&str; 4] = [
    "1. If you want, install a package now over port 31. Leave the USB stick in for that.",
    "2. Then take the stick out, unplug the cables, lock the car and let it sleep for about 15 minutes.",
    "3. After that SSH should answer on port 22 without the stick, with the same password. Keep the stick until you have seen that.",
    "4. A BMW diagnosis may then list a fault about access to the head unit. That is normal.",
];

/// The last line without the spaces around it. A prompt stands there.
fn last_line(text: &str) -> &str {
    text.rsplit('\n').next().unwrap_or(text).trim()
}

/// "syset:>", and "syset:Diagnose>" after the login.
fn in_sysetshell(text: &str) -> bool {
    let prompt = last_line(text);
    prompt.starts_with("syset") && prompt.ends_with('>') && !prompt.contains(char::is_whitespace)
}

/// "#", or the prompt of the unit's own login: "hu-intel:/dev/shmem>".
fn in_shell(text: &str) -> bool {
    let prompt = last_line(text);
    matches!(prompt, "#" | "$") || (prompt.ends_with('>') && prompt.contains(":/") && !prompt.contains(char::is_whitespace))
}

/// The value in a clean answer to `READ`. A real NBT gives a list with NAME, TYPE, ID and more, and only the line
/// VALUE counts there. Anything that is not clearly one number is none.
fn debug_value(answer: &str) -> Option<u32> {
    let lines: Vec<&str> = answer.lines().map(str::trim).filter(|line| !line.is_empty() && !in_sysetshell(line)).collect();
    let values: Vec<&str> = lines.iter().filter_map(|line| line.strip_prefix("VALUE:")).collect();
    let value = match (&values[..], &lines[..]) {
        ([value], _) => value,
        ([], [line]) => line.strip_prefix("SYS_DEBUG").map_or(*line, |rest| rest.trim_start_matches([' ', '=', ':'])),
        _ => return None,
    }
    .trim();
    match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => value.parse().ok(),
    }
}

/// `sysetshell` on the head unit.
struct Settings<'a> {
    terminal: Terminal<'a>,
    logger: &'a Logger,
}

impl<'a> Settings<'a> {
    async fn ask(&mut self, line: &str) -> (String, Result<(), String>) {
        let limit = Duration::from_secs(if line == STORE { 60 } else { 30 });
        // Nothing can be read back after `store`, so an error that comes late must be seen here.
        let quiet = TERMINAL_QUIET * if line == STORE { 10 } else { 1 };
        let (text, end) = self.terminal.ask(line, limit, quiet, |text| in_sysetshell(text) || in_shell(text)).await;
        let shown: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        self.logger.info(LOG_SRC, format!("Terminal: {}", shown.join(" | ")));
        (text, end)
    }

    /// Starts `sysetshell` in a new terminal.
    async fn open(session: &'a SshSession, logger: &'a Logger) -> Result<Settings<'a>, String> {
        let terminal = session.open_terminal(SHELL, Duration::from_secs(30), in_shell).await?;
        let mut settings = Self { terminal, logger };
        match settings.start().await {
            Ok(()) => Ok(settings),
            Err(e) => {
                settings.terminal.leave().await;
                Err(e)
            }
        }
    }

    async fn start(&mut self) -> Result<(), String> {
        for line in START {
            let (text, end) = self.ask(line).await;
            end?;
            if in_sysetshell(&text) {
                return Ok(());
            }
        }
        Err("sysetshell did not start on the head unit".into())
    }

    /// Runs one line. Its answer, if nothing in it speaks against it.
    async fn clean(&mut self, line: &str) -> Result<String, String> {
        let (text, end) = self.ask(line).await;
        end?;
        // The first one is the line itself, which the terminal repeats.
        let answer = text.split_once(line).map(|(_, answer)| answer).filter(|_| in_sysetshell(&text));
        let answer = answer.ok_or_else(|| format!("no clear answer to \"{line}\""))?;
        let lower = answer.to_lowercase();
        match BAD_WORDS.iter().find(|word| lower.contains(*word)) {
            Some(word) => Err(format!("the answer to \"{line}\" was an error: {word}")),
            None => Ok(answer.to_string()),
        }
    }

    async fn value(&mut self) -> Result<u32, String> {
        debug_value(&self.clean(READ).await?).ok_or_else(|| "the value of SYS_DEBUG could not be read".into())
    }
}

/// Stores `SYS_DEBUG=1`, with which the head unit starts its own SSH server.
pub async fn make_nbt_ssh_permanent(
    operation: &Operation,
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<OperationResult, String> {
    make_permanent(operation, params, [STICK_PORT, OWN_PORT], logger).await
}

async fn make_permanent(
    operation: &Operation,
    params: &SshConnectionParams,
    [stick_port, own_port]: [u16; 2],
    logger: &Logger,
) -> Result<OperationResult, String> {
    if params.port != stick_port {
        return Err(format!(
            "SSH can be made permanent only over port 31, which the SSH unlock file opens, and not over port {}. Nothing was changed.",
            params.port
        ));
    }
    let host = params.host.clone();
    let answers_already = || tokio::task::spawn_blocking(move || ssh_answers(&host, own_port));
    let session = match connect_to_nbt(params, logger).await {
        Ok(session) => session,
        Err(e) if e.starts_with("Cannot connect to ") && answers_already().await.unwrap_or(false) => {
            return Err(
                "SSH answers on port 22 of this address and not on port 31. If this is your NBT, its SSH is permanent already: choose port 22 on the NBT page. Nothing was changed."
                    .into(),
            );
        }
        Err(e) => return Err(e),
    };
    if answers_already().await.unwrap_or(false) {
        let message = "SSH is already permanent on this head unit: it answers on port 22. Nothing was changed.";
        logger.success(LOG_SRC, message);
        return Ok(result(&session, message.into(), false, &[]));
    }

    let unchanged = |e: String| format!("SSH was not made permanent ({e}). Nothing was changed on the head unit. Restart it with the USB stick still in, then try again.");
    let mut settings = Settings::open(&session, logger).await.map_err(unchanged)?;
    let done = store_debug(operation, &session, &mut settings, unchanged).await;
    settings.terminal.leave().await;
    match done {
        Ok(true) => {
            let message = "The setting for permanent SSH was stored without an error (SYS_DEBUG = 1).";
            logger.success(LOG_SRC, message);
            Ok(result(&session, message.into(), false, &AFTER_STORING))
        }
        Ok(false) => {
            let message = "The setting for permanent SSH is there already (SYS_DEBUG = 1). Nothing was changed.";
            logger.success(LOG_SRC, message);
            let mut details = vec!["If an earlier try broke off, restart the head unit with the USB stick still in and try again. Only then is it certain that the value is stored."];
            details.extend(AFTER_STORING);
            Ok(result(&session, message.into(), false, &details))
        }
        Err(e) => {
            logger.error(LOG_SRC, &e);
            Err(e)
        }
    }
}

/// Whether something was stored. `false`: the value was 1 already.
async fn store_debug(
    operation: &Operation,
    session: &SshSession,
    settings: &mut Settings<'_>,
    unchanged: impl Fn(String) -> String,
) -> Result<bool, String> {
    for line in ["connect", "login Diagnose"] {
        settings.clean(line).await.map_err(&unchanged)?;
    }
    match settings.value().await.map_err(&unchanged)? {
        0 => {}
        1 => return Ok(false),
        other => return Err(unchanged(format!("SYS_DEBUG has the unexpected value {other}"))),
    }

    let _work = Changing::start(operation, session)?;
    let not_stored = |e: String| format!("SSH was not made permanent ({e}). Nothing was stored. Wait 5 minutes, restart the head unit with the USB stick still in, then try again.");
    settings.clean(SET).await.map_err(not_stored)?;
    match settings.value().await.map_err(not_stored)? {
        1 => {}
        other => return Err(not_stored(format!("SYS_DEBUG is {other} after the change"))),
    }
    settings.clean(STORE).await.map_err(|e| {
        format!("It is not known whether the head unit has stored the setting for permanent SSH ({e}). Leave the ignition on for 5 minutes, restart the head unit with the USB stick still in, then try again: that shows what is stored.")
    })?;
    Ok(true)
}

// ---------------------------------------------------------------------------------------- BMW's online services

/// The start entry that the SSH unlock file leaves behind. It switches the packet filter off again and again, and
/// BMW's online connection needs that filter. A package that was installed "with SRM" starts from this file too.
pub(super) const SRM_CFG: &str = "/var/opt/sys/srm.cfg";
pub(super) const SRM_OFF: &str = "/var/opt/sys/srm.cfg.off";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineStep {
    /// Moves the start entry of the unlock file aside.
    Fix,
    /// Puts it back.
    Undo,
}

/// Whether this is the start entry of the unlock file and nothing else.
pub(super) fn is_unlock_entry(cfg: &str) -> bool {
    let cfg = cfg.trim();
    cfg.starts_with("<SRM-config>")
        && cfg.ends_with("</SRM-config>")
        && cfg.contains("<Name>/../var/opt/sys/libsrm</Name>")
        && cfg.matches("<Name>").count() == 1
        && !cfg.contains("libnbt_aa_guard")
}

/// What is at the two names and whether the package was installed with SRM. Reads only.
fn state_script(from: &str, to: &str) -> String {
    format!(
        r#"kind() {{ if test -h "$1"; then echo link; elif test -f "$1"; then echo file; elif test -e "$1"; then echo other; else echo none; fi; }}
kind '{from}'; kind '{to}'; kind '{SRM_GUARD}'
if test -f '{from}'; then cat '{from}' || exit 1; echo; fi
echo {ANSWER_END}"#
    )
}

#[derive(Debug, PartialEq)]
struct SrmState {
    from: String,
    to: String,
    guard: String,
    content: String,
}

async fn srm_state(session: &SshSession, from: &str, to: &str) -> Result<SrmState, String> {
    let out = session.exec(&state_script(from, to), Duration::from_secs(20)).await.and_then(complete_answer)?;
    let mut parts = out.stdout.splitn(4, '\n').map(str::to_string);
    let mut next = || parts.next().unwrap_or_default();
    let (from, to, guard, rest) = (next(), next(), next(), next());
    let content = rest.trim_end().strip_suffix(ANSWER_END).unwrap_or_default().trim_end().to_string();
    Ok(SrmState { from, to, guard, content })
}

/// Renames the start entry of the unlock file, or undoes that. It works from the next start of the head unit.
pub async fn switch_nbt_online_services(
    operation: &Operation,
    params: &SshConnectionParams,
    step: OnlineStep,
    logger: &Logger,
) -> Result<OperationResult, String> {
    switch_online(operation, params, step, OWN_PORT, logger).await
}

async fn switch_online(
    operation: &Operation,
    params: &SshConnectionParams,
    step: OnlineStep,
    own_port: u16,
    logger: &Logger,
) -> Result<OperationResult, String> {
    if params.port != own_port {
        return Err(format!(
            "This needs SSH on port 22, not on port {}: without the start entry of the SSH unlock file port 31 stays closed. Make SSH permanent first. Nothing was changed.",
            params.port
        ));
    }
    let session = connect_to_nbt(params, logger).await?;
    let (from, to) = match step {
        OnlineStep::Fix => (SRM_CFG, SRM_OFF),
        OnlineStep::Undo => (SRM_OFF, SRM_CFG),
    };
    let before = srm_state(&session, from, to).await?;
    if before.from == "none" {
        let message = format!("There is no {from} on the head unit, so there is nothing to do. Nothing was changed.");
        logger.info(LOG_SRC, &message);
        return Ok(result(&session, message, false, &[]));
    }
    // The unlock stick was used again after the fix, so both are its entry, and the older one can go.
    let replace = step == OnlineStep::Fix && before.to == "file" && {
        let old = srm_state(&session, to, from).await?;
        old.from == "file" && is_unlock_entry(&old.content)
    };
    let refused = if before.from != "file" {
        Some(format!("{from} is a link or no file"))
    } else if before.guard != "none" {
        Some(format!("CarPlay / Android Auto was installed with SRM and may start from {SRM_CFG}"))
    } else if !is_unlock_entry(&before.content) {
        Some(format!("{from} is not only the entry of the SSH unlock file"))
    } else if before.to != "none" && !replace {
        Some(format!("{to} is there already"))
    } else {
        None
    };
    if let Some(why) = refused {
        let message = format!("Refused: {why}. Nothing was changed.");
        logger.error(LOG_SRC, &message);
        return Err(message);
    }

    let work = Changing::start(operation, &session)?;
    let renamed = rename(&session, from, to, &before.content, replace).await.map_err(|e| work.explain(e));
    if let Err(e) = &renamed {
        logger.error(LOG_SRC, e);
    }
    renamed?;
    let (message, details): (_, &[&str]) = match step {
        OnlineStep::Fix => (
            format!("The SSH unlock file no longer blocks the BMW online services from the next start on: {from} is now {to}."),
            &[
                "Take the USB stick with the unlock file out, then restart the head unit.",
                "After the restart leave the ignition on for a few minutes. My BMW, remote lock and the automatic clock should then work again.",
                "SSH then answers only on port 22 and no longer on port 31.",
                "If SSH does not answer on port 22 either, start the head unit with the unlock stick again. That opens port 31, and the online services stop until you use this fix again.",
            ],
        ),
        OnlineStep::Undo => (
            format!("Undone: {from} is {to} again."),
            &[
                "Restart the head unit.",
                "The SSH unlock file then starts with the head unit again, and SSH answers on port 31 too.",
                "The BMW online services then stop working again.",
            ],
        ),
    };
    logger.success(LOG_SRC, &message);
    Ok(result(&session, message, true, details))
}

/// `replace`: `to` is a file that may go.
async fn rename(session: &SshSession, from: &str, to: &str, content: &str, replace: bool) -> Result<(), String> {
    let free = if replace { format!("test -f '{to}'") } else { format!("test ! -e '{to}'") };
    let mv = format!("test -f '{from}' && test ! -h '{from}' && {free} && test ! -h '{to}' && mv -f '{from}' '{to}'");
    let out = session.exec(&mv, Duration::from_secs(15)).await?;
    // The names say what has happened, not the exit status.
    let after = srm_state(session, to, from).await.map_err(|e| {
        if session.is_lost() {
            return e;
        }
        format!("It is not known whether {from} was renamed: the head unit gave no clear answer after that. Wait 2 minutes, then check the head unit again.")
    })?;
    if after.from == "file" && after.to == "none" && after.content == content {
        return Ok(());
    }
    let why = format!("exit {}: {}", out.exit_code, out.stderr.trim());
    if after.to == "file" && (after.from == "none" || replace) {
        return Err(format!("The head unit did not rename {from} ({why}). Nothing was changed."));
    }
    Err(format!("The head unit did not rename {from} as expected ({why}). Do not restart it. Check the head unit and try again."))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::core::ssh::fake::{block_on, done, listen, Seen, Step};
    use crate::units::own_work::{with_own_work, OwnWork};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Built like the entry of the unlock file.
    pub(in crate::units) const UNLOCK_ENTRY: &str = "<SRM-config><BaseSpec></BaseSpec><ToolSpec><ActionId>1</ActionId>\
        <Name>/../var/opt/sys/libsrm</Name></ToolSpec><StartupSpec></StartupSpec></SRM-config>";

    const NBT: &str = "QNX hu-intel 6.5.0 x86pc x86\n---MARKER---\nHAS_INTEL\nHAS_NBT_RW\n---DF---\nIDI_ANSWER_END\n";
    const NBT_EVO: &str = "QNX hu-jacinto 6.5.0 J5 armle\n---MARKER---\nHAS_ID5\nHAS_OMAP\n---DF---\nIDI_ANSWER_END\n";
    const PROMPT: &str = "syset:Diagnose> ";

    fn logger() -> Logger {
        Logger::new(std::env::temp_dir().join(format!("idi-nbt-ssh-{}", std::process::id())))
    }

    fn params(port: u16) -> SshConnectionParams {
        SshConnectionParams { host: "127.0.0.1".into(), port, user: "root".into(), password: String::new(), expected_host_key: None }
    }

    /// The answer of a real NBT (F10).
    fn list(value: &str) -> String {
        format!(
            " NAME: SYS_DEBUG\r\n TYPE: bool\r\n   ID: 0xf0004109\r\nMODIF: MODIFIER_SYSCTRL\r\nRGHTS: READ|WRITE\r\n SIZE: 0x1\r\nVALUE: {value}\r\n{PROMPT}"
        )
    }

    fn out(text: impl Into<String>) -> Vec<Step> {
        vec![Step::Out(text.into())]
    }

    /// A port of this computer on which nothing answers.
    fn closed_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// Makes SSH permanent on a unit where all goes well, except where `answer` has another answer to a line. It gets
    /// the number of values that were read before too. Returns the lines after the login.
    fn permanent(answer: impl Fn(usize, &str) -> Option<Vec<Step>> + Send + Sync + 'static) -> (Result<OperationResult, String>, Vec<String>) {
        let reads = AtomicUsize::new(0);
        let reply = move |line: &str| {
            let read_before = if line == READ { reads.fetch_add(1, Ordering::Relaxed) } else { reads.load(Ordering::Relaxed) };
            if let Some(steps) = answer(read_before, line) {
                return steps;
            }
            match line {
                _ if line.starts_with("uname -a;") => done(0, NBT),
                SHELL => out("# "),
                "/opt/sys/bin/sysetshell" => out("syset:> "),
                "connect" => out("connected\r\nsyset:> "),
                "login Diagnose" | SET | STORE => out(PROMPT),
                READ => out(list(if read_before == 0 { "0x00" } else { "0x01" })),
                "exit" => vec![Step::Close],
                other => panic!("not expected: {other}"),
            }
        };
        block_on(async {
            let (port, seen) = listen(reply).await;
            let operation = Operation::start(UnitFamily::Nbt).unwrap();
            let result = make_permanent(&operation, &params(port), [port, closed_port()], &logger()).await;
            (result, lines(&seen))
        })
    }

    /// What was typed in sysetshell.
    fn lines(seen: &Seen) -> Vec<String> {
        let all = seen.commands.lock().unwrap();
        all.iter().filter(|c| [READ, SET, STORE, "connect", "login Diagnose"].contains(&c.as_str())).cloned().collect()
    }

    const UNCHANGED: &str = "Nothing was changed on the head unit.";

    #[test]
    fn ssh_becomes_permanent_only_after_the_new_value_was_read() {
        with_own_work(OwnWork::NONE, || {
            let (result, lines) = permanent(|_, _| None);
            let result = result.unwrap();
            assert!(result.message.starts_with("The setting for permanent SSH was stored"), "{}", result.message);
            assert_eq!(result.details, AFTER_STORING);
            assert_eq!(lines, ["connect", "login Diagnose", READ, SET, READ, STORE]);
            // Nothing is left of it, so the next operation can start.
            assert!(Operation::start(UnitFamily::Nbt).is_ok());

            let (result, lines) = permanent(|_, line| (line == READ).then(|| out(list("0x01"))));
            assert!(result.unwrap().message.starts_with("The setting for permanent SSH is there already"));
            assert_eq!(lines, ["connect", "login Diagnose", READ]);
        });
    }

    #[test]
    fn nothing_is_stored_without_a_clean_answer_to_every_line() {
        with_own_work(OwnWork::NONE, || {
            let before: [(&str, Vec<&str>); 3] = [
                ("connect", vec!["connect"]),
                ("login Diagnose", vec!["connect", "login Diagnose"]),
                (READ, vec!["connect", "login Diagnose", READ]),
            ];
            for (bad_line, expected) in before {
                for bad in [
                    "sh: connect: cannot execute - No such file or directory\r\n# ".to_string(),
                    format!("Permission DENIED\r\n{PROMPT}"),
                    format!("login failed\r\n{PROMPT}"),
                    // Back in the shell without a word.
                    "\r\n# ".to_string(),
                ] {
                    let (result, lines) = permanent(move |_, line| (line == bad_line).then(|| out(bad.clone())));
                    let error = result.unwrap_err();
                    assert!(error.starts_with("SSH was not made permanent (") && error.contains(UNCHANGED), "{error}");
                    assert_eq!(lines, expected);
                }
            }
            // A value that is not clearly 0 or 1, before the change.
            for odd in ["0x02".to_string(), "0x".into(), "".into(), "0x00\r\nVALUE: 0x01".into()] {
                let (result, lines) = permanent(move |_, line| (line == READ).then(|| out(list(&odd))));
                assert!(result.unwrap_err().contains(UNCHANGED));
                assert_eq!(lines, ["connect", "login Diagnose", READ]);
            }
            // The change is refused.
            let (result, lines) = permanent(|_, line| (line == SET).then(|| out(format!("error 5\r\n{PROMPT}"))));
            assert!(result.unwrap_err().contains("Nothing was stored."));
            assert_eq!(lines, ["connect", "login Diagnose", READ, SET]);
            // The new value is another one, or cannot be read.
            for after in [list("0x00"), list("0x11"), format!("1 2\r\n{PROMPT}"), PROMPT.to_string()] {
                let (result, lines) = permanent(move |n, line| (line == READ && n == 1).then(|| out(after.clone())));
                let error = result.unwrap_err();
                assert!(error.starts_with("SSH was not made permanent (") && error.contains("Nothing was stored."), "{error}");
                assert_eq!(lines, ["connect", "login Diagnose", READ, SET, READ]);
            }
        });
    }

    #[test]
    fn a_link_that_drops_while_storing_leaves_it_open() {
        for steps in [
            || vec![Step::Disconnect],
            || vec![Step::Out("storing".into()), Step::Disconnect],
            || vec![Step::Out(format!("write error\r\n{PROMPT}"))],
            // Late, after the prompt.
            || vec![Step::Out(PROMPT.into()), Step::Wait(Duration::from_millis(60)), Step::Out(format!("\r\nstore failed\r\n{PROMPT}"))],
        ] {
            with_own_work(OwnWork::NONE, || {
                let (result, lines) = permanent(move |_, line| (line == STORE).then(steps));
                let error = result.unwrap_err();
                assert!(error.starts_with("It is not known whether the head unit has stored the setting"), "{error}");
                assert_eq!(lines.last().unwrap(), STORE);
            });
        }
        // A lost link keeps the next operation away for a while. An answer does not.
        with_own_work(OwnWork::NONE, || {
            permanent(|_, line| (line == STORE).then(|| vec![Step::Disconnect])).0.unwrap_err();
            assert!(Operation::start(UnitFamily::Nbt).err().unwrap().contains("this app lost contact with the head unit"));
        });
        // Before that nothing was stored.
        with_own_work(OwnWork::NONE, || {
            let (result, lines) = permanent(|n, line| (line == READ && n == 1).then(|| vec![Step::Disconnect]));
            assert!(result.unwrap_err().contains("Nothing was stored."));
            assert_eq!(lines.last().unwrap(), READ);
        });
        with_own_work(OwnWork::NONE, || {
            let (result, _) = permanent(|_, line| (line == "connect").then(|| vec![Step::Disconnect]));
            assert!(result.unwrap_err().contains(UNCHANGED));
            // Nothing was changing yet.
            assert!(Operation::start(UnitFamily::Nbt).is_ok());
        });
    }

    #[test]
    fn sysetshell_is_started_in_another_way_when_the_shell_does_not_find_it() {
        with_own_work(OwnWork::NONE, || {
            let missing = |line: &str| out(format!("sh: {line}: cannot execute - No such file or directory\r\nhu-intel:/dev/shmem> "));
            let (result, _) = permanent(move |_, line| match line {
                _ if line == START[0] || line == START[1] => Some(missing(line)),
                _ if line == START[2] => Some(out("syset:> ")),
                _ => None,
            });
            result.unwrap();
            let (result, lines) = permanent(move |_, line| START.contains(&line).then(|| missing(line)));
            assert!(result.unwrap_err().starts_with("SSH was not made permanent (sysetshell did not start on the head unit)."));
            assert!(lines.is_empty());
        });
    }

    #[test]
    fn only_an_nbt_on_the_port_of_the_unlock_file_is_changed() {
        with_own_work(OwnWork::NONE, || {
            block_on(async {
                let operation = Operation::start(UnitFamily::Nbt).unwrap();
                // Another port. Nothing connects.
                let (port, seen) = listen(|_| panic!("no command")).await;
                let error = make_nbt_ssh_permanent(&operation, &params(port), &logger()).await.unwrap_err();
                assert!(error.starts_with("SSH can be made permanent only over port 31"), "{error}");
                assert!(seen.commands.lock().unwrap().is_empty());

                // Other units. The probe is the only command.
                for unit in [NBT_EVO, "Linux entrynav 3.14 armv7l\n---MARKER---\nHAS_EN2\n---DF---\nIDI_ANSWER_END\n"] {
                    let (port, seen) = listen(move |_| done(0, unit)).await;
                    let error = make_permanent(&operation, &params(port), [port, closed_port()], &logger()).await.unwrap_err();
                    assert!(error.starts_with("Unit mismatch: expected NBT (iDrive 4)") && error.ends_with("Nothing was changed."), "{error}");
                    assert_eq!(seen.commands.lock().unwrap().len(), 1);
                }

                // SSH answers on the port of the unit itself too.
                let (port, seen) = listen(|_| done(0, NBT)).await;
                let (own_port, _) = listen(|_| panic!("no command")).await;
                let result = make_permanent(&operation, &params(port), [port, own_port], &logger()).await.unwrap();
                assert!(result.message.starts_with("SSH is already permanent on this head unit: it answers on port 22."));
                assert_eq!(seen.commands.lock().unwrap().len(), 1);

                // The stick is out, and only that port answers.
                let closed = closed_port();
                let error = make_permanent(&operation, &params(closed), [closed, own_port], &logger()).await.unwrap_err();
                assert!(error.starts_with("SSH answers on port 22 of this address and not on port 31."), "{error}");
            })
        });
    }

    #[test]
    fn reads_only_a_clear_value() {
        assert_eq!(debug_value(&list("0x00").replace('\r', "")), Some(0));
        assert_eq!(debug_value(&list("0x01").replace('\r', "")), Some(1));
        assert_eq!(debug_value("\nSYS_DEBUG = 0x00000001\nsyset:> "), Some(1));
        assert_eq!(debug_value("\n0\nsyset:> "), Some(0));
        for unclear in ["\nsyset:> ", "\n1 2\nsyset:> ", "\n0\n1\nsyset:> ", "\n ID: 0xf0004109\nsyset:> ", "\nVALUE: 0x01 (old)\nsyset:> ", "\nSYS_DEBUG_2 = 1\nsyset:> "] {
            assert_eq!(debug_value(unclear), None, "{unclear}");
        }
        assert!(in_shell("x\n# ") && in_shell("hu-intel:/dev/shmem> ") && !in_shell("syset:> "));
        assert!(in_sysetshell("connected\nsyset:> ") && !in_sysetshell("hu-intel:/dev/shmem> "));
        // Pieces of a line that is still on its way.
        for piece in ["(. /etc/profile 2>", "/opt/sys/bin/sysetshell", "syset", ""] {
            assert!(!in_shell(piece) && !in_sysetshell(piece), "{piece}");
        }
    }

    #[test]
    fn only_the_entry_of_the_unlock_file_alone_counts() {
        assert!(is_unlock_entry(UNLOCK_ENTRY) && is_unlock_entry(&format!("{UNLOCK_ENTRY}\n")));
        for other in [
            String::new(),
            UNLOCK_ENTRY.replace("libsrm", "libother"),
            UNLOCK_ENTRY.replace("<StartupSpec>", "<ToolSpec><Name>/../var/opt/sys/libnbt_aa_guard</Name></ToolSpec><StartupSpec>"),
            UNLOCK_ENTRY.replace("<StartupSpec>", "<ToolSpec><Name>/../opt/other</Name></ToolSpec><StartupSpec>"),
            UNLOCK_ENTRY.replace("</SRM-config>", ""),
            format!("{UNLOCK_ENTRY}more"),
        ] {
            assert!(!is_unlock_entry(&other), "{other}");
        }
    }

    #[cfg(unix)]
    mod on_a_folder {
        use super::*;
        use crate::units::nbt_check::tests::FakeUnit;
        use std::path::PathBuf;
        use std::sync::Arc;

        /// The step on this unit. Returns the commands that were no probe too.
        fn switch(unit: &Arc<FakeUnit>, step: OnlineStep, lose: &'static str) -> (Result<OperationResult, String>, usize) {
            let there = unit.clone();
            block_on(async {
                let (port, seen) = listen(move |command| match command {
                    c if c.starts_with("uname -a;") => done(0, NBT),
                    c if !lose.is_empty() && c.contains(lose) => vec![Step::Disconnect],
                    c => there.run(c),
                })
                .await;
                let operation = Operation::start(UnitFamily::Nbt).unwrap();
                let result = switch_online(&operation, &params(port), step, port, &logger()).await;
                let renames = seen.commands.lock().unwrap().iter().filter(|c| c.contains("mv ")).count();
                (result, renames)
            })
        }

        #[test]
        fn the_fix_works_again_after_the_stick_was_used_again() {
            with_own_work(OwnWork::NONE, || {
                let unit = Arc::new(FakeUnit::new("online-again"));
                let newer = UNLOCK_ENTRY.replace("<ActionId>1", "<ActionId>2");
                unit.write(SRM_OFF, UNLOCK_ENTRY);
                unit.write(SRM_CFG, &newer);
                // The way back would leave two of them.
                assert!(switch(&unit, OnlineStep::Undo, "").0.unwrap_err().contains("is there already"));
                assert!(switch(&unit, OnlineStep::Fix, "").0.unwrap().requires_reboot);
                assert!(!at(&unit, SRM_CFG).exists());
                assert_eq!(std::fs::read_to_string(at(&unit, SRM_OFF)).unwrap(), newer);
                let _ = std::fs::remove_dir_all(&unit.0);
            });
        }

        #[test]
        fn an_unclear_answer_after_the_rename_does_not_say_that_nothing_changed() {
            with_own_work(OwnWork::NONE, || {
                let unit = Arc::new(FakeUnit::new("online-unclear"));
                unit.write(SRM_CFG, UNLOCK_ENTRY);
                let (there, renamed) = (unit.clone(), AtomicUsize::new(0));
                let error = block_on(async {
                    let (port, _) = listen(move |command| match command {
                        c if c.starts_with("uname -a;") => done(0, NBT),
                        _ if renamed.load(Ordering::Relaxed) > 0 => done(143, ""),
                        c => {
                            renamed.fetch_add(c.contains("mv ") as usize, Ordering::Relaxed);
                            there.run(c)
                        }
                    })
                    .await;
                    let operation = Operation::start(UnitFamily::Nbt).unwrap();
                    switch_online(&operation, &params(port), OnlineStep::Fix, port, &logger()).await.unwrap_err()
                });
                assert!(at(&unit, SRM_OFF).exists() && !at(&unit, SRM_CFG).exists());
                assert!(error.starts_with("It is not known whether /var/opt/sys/srm.cfg was renamed") && !error.contains("Nothing was"), "{error}");
                let _ = std::fs::remove_dir_all(&unit.0);
            });
        }

        fn at(unit: &FakeUnit, path: &str) -> PathBuf {
            unit.0.join(path.trim_start_matches('/'))
        }

        #[test]
        fn the_unlock_file_is_renamed_and_put_back() {
            with_own_work(OwnWork::NONE, || {
                let unit = Arc::new(FakeUnit::new("online"));
                unit.write(SRM_CFG, UNLOCK_ENTRY);

                let (result, renames) = switch(&unit, OnlineStep::Fix, "");
                let result = result.unwrap();
                assert!(result.requires_reboot && renames == 1, "{result:?}");
                assert!(!at(&unit, SRM_CFG).exists());
                assert_eq!(std::fs::read_to_string(at(&unit, SRM_OFF)).unwrap(), UNLOCK_ENTRY);

                // Again: nothing to do.
                let (result, renames) = switch(&unit, OnlineStep::Fix, "");
                let result = result.unwrap();
                assert!(!result.requires_reboot && renames == 0 && result.message.ends_with("Nothing was changed."));

                let (result, renames) = switch(&unit, OnlineStep::Undo, "");
                assert!(result.unwrap().message.starts_with("Undone: ") && renames == 1);
                assert!(!at(&unit, SRM_OFF).exists());
                assert_eq!(std::fs::read_to_string(at(&unit, SRM_CFG)).unwrap(), UNLOCK_ENTRY);
                let (result, renames) = switch(&unit, OnlineStep::Undo, "");
                assert!(!result.unwrap().requires_reboot && renames == 0);
                let _ = std::fs::remove_dir_all(&unit.0);
            });
        }

        #[test]
        fn files_of_somebody_else_stay_as_they_are() {
            with_own_work(OwnWork::NONE, || {
                for (step, from, to) in [(OnlineStep::Fix, SRM_CFG, SRM_OFF), (OnlineStep::Undo, SRM_OFF, SRM_CFG)] {
                    let refused = |prepare: &dyn Fn(&FakeUnit), why: &str| {
                        let unit = Arc::new(FakeUnit::new("online-refused"));
                        prepare(&unit);
                        let content = std::fs::read(at(&unit, from));
                        let (result, renames) = switch(&unit, step, "");
                        let error = result.unwrap_err();
                        assert!(error.starts_with("Refused: ") && error.contains(why) && error.ends_with("Nothing was changed."), "{error}");
                        assert_eq!(renames, 0);
                        assert_eq!(std::fs::read(at(&unit, from)).ok(), content.ok());
                        let _ = std::fs::remove_dir_all(&unit.0);
                    };
                    refused(&|unit| unit.write(from, "<SRM-config><Name>/../bmw</Name></SRM-config>"), "not only the entry of the SSH unlock file");
                    refused(&|unit| unit.write(from, ""), "not only the entry of the SSH unlock file");
                    refused(
                        &|unit| {
                            unit.write(from, UNLOCK_ENTRY);
                            unit.write(SRM_GUARD, "ELF");
                        },
                        "was installed with SRM",
                    );
                    refused(
                        &|unit| {
                            unit.write("/var/opt/sys/elsewhere", UNLOCK_ENTRY);
                            std::os::unix::fs::symlink("elsewhere", at(unit, from)).unwrap();
                        },
                        "is a link or no file",
                    );
                    refused(
                        &|unit| {
                            unit.write(from, UNLOCK_ENTRY);
                            unit.write(to, "mine");
                        },
                        "is there already",
                    );
                    // A link that leads nowhere is there too.
                    refused(
                        &|unit| {
                            unit.write(from, UNLOCK_ENTRY);
                            std::os::unix::fs::symlink("nowhere", at(unit, to)).unwrap();
                        },
                        "is there already",
                    );
                }
            });
        }

        #[test]
        fn a_rename_that_does_not_happen_is_no_success() {
            with_own_work(OwnWork::NONE, || {
                let unit = Arc::new(FakeUnit::new("online-stuck"));
                unit.write(SRM_CFG, UNLOCK_ENTRY);
                // Something is in the way of the rename itself.
                let folder = std::fs::metadata(at(&unit, "/var/opt/sys")).unwrap().permissions();
                let mut read_only = folder.clone();
                read_only.set_readonly(true);
                std::fs::set_permissions(at(&unit, "/var/opt/sys"), read_only).unwrap();
                let (result, _) = switch(&unit, OnlineStep::Fix, "");
                std::fs::set_permissions(at(&unit, "/var/opt/sys"), folder).unwrap();
                // As root a folder is never read-only.
                if let Err(error) = result {
                    assert!(error.starts_with("The head unit did not rename /var/opt/sys/srm.cfg (exit ") && error.ends_with("Nothing was changed."), "{error}");
                    assert!(at(&unit, SRM_CFG).exists());
                }
                let _ = std::fs::remove_dir_all(&unit.0);
            });
            with_own_work(OwnWork::NONE, || {
                let unit = Arc::new(FakeUnit::new("online-lost"));
                unit.write(SRM_CFG, UNLOCK_ENTRY);
                let (result, _) = switch(&unit, OnlineStep::Fix, "mv ");
                assert!(result.unwrap_err().starts_with("This app lost contact with the head unit while changing it ("));
                let _ = std::fs::remove_dir_all(&unit.0);
            });
        }

        #[test]
        fn the_unlock_file_is_changed_only_over_port_22_and_only_on_an_nbt() {
            with_own_work(OwnWork::NONE, || {
                block_on(async {
                    let operation = Operation::start(UnitFamily::Nbt).unwrap();
                    for step in [OnlineStep::Fix, OnlineStep::Undo] {
                        let (port, seen) = listen(|_| done(0, NBT_EVO)).await;
                        let error = switch_nbt_online_services(&operation, &params(port), step, &logger()).await.unwrap_err();
                        assert!(error.starts_with("This needs SSH on port 22, not on port "), "{error}");
                        assert!(seen.commands.lock().unwrap().is_empty());
                        let error = switch_online(&operation, &params(port), step, port, &logger()).await.unwrap_err();
                        assert!(error.starts_with("Unit mismatch: expected NBT (iDrive 4)"), "{error}");
                        assert_eq!(seen.commands.lock().unwrap().len(), 1);
                    }
                })
            });
        }
    }
}
