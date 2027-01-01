//! "Check" for the original NBT: says what of CarPlay / Android Auto is fine, what is not and what to do.
//!
//! Strictly read only. The scripts below only use `test`, `cat`, `sed`, `ls`, `tail`, `df`, `date`, `pidin`
//! and `sloginfo`; they write no file, stop nothing and start nothing. The paths and their meaning are those of
//! valinet/nbt-aacp (`scripts/nbt-aa-boot.sh`, `src/idrive/aa_loader.c`, `src/srm/aa_service.h`,
//! `src/android_auto/nbt_native_service.c`, `docs/TROUBLESHOOTING.md`).
//!
//! What the unit did not answer is "could not check" and never "fine". So every part of an answer carries the
//! exit code of its command, and a part without one counts as not answered.
//!
//! The check is an `Operation` like an installation: neither starts while the other runs. It would not
//! damage an installation, but it would describe a half-written package and ask the user to act on that.

use crate::core::logger::Logger;
use crate::core::ssh::{SshAuth, SshSession};
use crate::releases::catalog::UnitFamily;
use crate::units::nbt::{
    MARGIN_KB, NO_HMI_DATA, PLUGIN_DIR, RT_DIR, SLOT_INFO, SLOT_MARK, SRM_GUARD, UPDATE_DIR,
};
use crate::units::nbt_ssh::{is_unlock_entry, OnlineStep, SRM_CFG, SRM_OFF};
use crate::units::own_work::Operation;
use crate::units::{parse_df_avail_kb, probe_ssh_unit, SshConnectionParams, ANSWER_END};
use chrono::Datelike;
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;

const LOG_SRC: &str = "check";
const DATA_DIR: &str = "/var/opt/hmi/data/rw";
/// Where the services of the package run and log while the unit is up.
pub(super) const NATIVE_DIR: &str = "/fs/ram3/nbt-aa-native";
/// Loaded by the loader, in each slot.
const MAIN_PLUGIN: &str = "libNbtAndroidAutoMain.so";
/// Versions from before December 2026 had no slots: their programs are in `RT_DIR` itself.
const OLD_PROGRAM: &str = "boot.sh";
/// With this file on a USB stick the loader starts nothing.
const OFF_STICKS: [&str; 2] = ["/fs/usb0/disable_aacp.txt", "/fs/usb1/disable_aacp.txt"];
/// Fewer USB errors than this also come from a phone that is unplugged.
const MANY_USB_ERRORS: usize = 3;

const RESTART: &str = "Restart the head unit. Ignition off and on is not enough.";
const INSTALL_AGAIN: &str = "Install the package again, then restart the head unit.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Ok,
    Problem,
    /// The unit did not say. Never to be shown like `Ok`.
    Unknown,
    /// Neither good nor bad.
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckItem {
    pub state: CheckState,
    pub text: String,
    /// What to do next.
    pub action: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NbtCheckReport {
    pub state: CheckState,
    pub summary: String,
    pub items: Vec<CheckItem>,
    /// What this app can do about the SSH unlock file that blocks the BMW online services.
    pub online_step: Option<OnlineStep>,
    pub host_key_fingerprint: String,
}

impl NbtCheckReport {
    /// For the archive with the logs of the head unit.
    pub(super) fn as_text(&self) -> String {
        let mut out = format!("{}\n\n", self.summary);
        for item in &self.items {
            let state = match item.state {
                CheckState::Ok => "OK     ",
                CheckState::Problem => "PROBLEM",
                CheckState::Unknown => "UNKNOWN",
                CheckState::Note => "NOTE   ",
            };
            out.push_str(&format!("{state} {}\n", item.text));
            if let Some(action) = &item.action {
                out.push_str(&format!("        -> {action}\n"));
            }
        }
        out
    }
}

/// One part of the answer of the unit.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    /// The command ended well.
    Text(String),
    /// It ended with an error, so the text can be incomplete.
    Failed(String),
    /// The file does not exist.
    Missing,
    /// No complete answer.
    Unknown,
}

#[derive(Default)]
struct Answers(HashMap<String, Part>);

impl Answers {
    fn add(&mut self, stdout: &str) {
        let mut open: Option<(&str, Vec<&str>)> = None;
        for line in stdout.lines() {
            if let Some(name) = line.strip_prefix("IDI_PART ") {
                open = Some((name.trim(), Vec::new()));
            } else if let Some(code) = line.strip_prefix("IDI_CODE ") {
                let Some((name, lines)) = open.take() else { continue };
                let text = lines.join("\n").trim().to_string();
                let part = match code.trim() {
                    "0" => Part::Text(text),
                    "none" => Part::Missing,
                    _ => Part::Failed(text),
                };
                self.0.insert(name.to_string(), part);
            } else if let Some((_, lines)) = &mut open {
                lines.push(line);
            }
        }
    }

    fn part(&self, name: &str) -> &Part {
        self.0.get(name).unwrap_or(&Part::Unknown)
    }

    fn text(&self, name: &str) -> Option<&str> {
        match self.part(name) {
            Part::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Whether this path exists. `None`: the unit did not say.
    fn exists(&self, path: &str) -> Option<bool> {
        self.text("paths")?.lines().find_map(|line| match line.split_once(' ') {
            Some(("yes", p)) if p == path => Some(true),
            Some(("no", p)) if p == path => Some(false),
            _ => None,
        })
    }

    /// The value of `name=` in a small file.
    fn value(&self, part: &str, name: &str) -> Option<&str> {
        self.text(part)?.lines().find_map(|l| l.trim().strip_prefix(name)?.strip_prefix('='))
    }
}

/// What iDrive loads. It starts the plugin of a slot.
fn loader() -> String {
    format!("{PLUGIN_DIR}/libNbtAndroidAuto.so")
}

fn slot_file(slot: char, name: &str) -> String {
    format!("{RT_DIR}/slot-{slot}/{name}")
}

/// Shell functions that print a file or the output of a command with its exit code after it.
const PARTS: &str = r#"file() { echo "IDI_PART $1"; if test -e "$2"; then cat "$2" 2>/dev/null; C=$?; else C=none; fi; echo; echo "IDI_CODE $C"; }
part() { echo "IDI_PART $1"; shift; "$@" 2>/dev/null; C=$?; echo; echo "IDI_CODE $C"; }
"#;

/// Small files and simple facts.
fn facts_script() -> String {
    let mut paths = vec![
        DATA_DIR.to_string(),
        loader(),
        SRM_GUARD.to_string(),
        format!("{RT_DIR}/disabled"),
        format!("{RT_DIR}/carplay.off"),
        format!("{RT_DIR}/{OLD_PROGRAM}"),
        format!("{DATA_DIR}/Plugins/NbtAad"),
    ];
    paths.extend(OFF_STICKS.map(String::from));
    for slot in ['a', 'b'] {
        paths.extend([MAIN_PLUGIN, SLOT_MARK].map(|name| slot_file(slot, name)));
    }
    let paths: Vec<String> = paths.iter().map(|p| format!("'{p}'")).collect();
    // The names of the ticks hold serial numbers and device addresses, so they are only counted there.
    format!(
        r#"{PARTS}paths() {{ for F in {}; do if test -e "$F"; then echo "yes $F"; else echo "no $F"; fi; done; }}
ticks() {{ if test -d "$1"; then N=0; for F in "$1"/*.on; do if test -e "$F"; then N=$((N+1)); fi; done; echo $N; else echo none; fi; }}
lock() {{ P=`cat '{NATIVE_DIR}/service.lock' 2>/dev/null`; case "$P" in ''|*[!0-9]*) echo none ;; *) if test -d "/proc/$P"; then echo alive; else echo gone; fi ;; esac; }}
part paths paths
file info '{SLOT_INFO}'
file slot '{RT_DIR}/slot'
file version-a '{RT_DIR}/slot-a/version'
file version-b '{RT_DIR}/slot-b/version'
file request '{UPDATE_DIR}/request'
file version-new '{UPDATE_DIR}/slot/version'
file guard /fs/ram3/nbt-aa-guard
file state /fs/ram3/nbt-aa-state
file srm '{SRM_CFG}'
file srm-off '{SRM_OFF}'
part usb ticks '{RT_DIR}/usb'
part bt ticks '{RT_DIR}/bt'
part lock lock
part space df -k {DATA_DIR}
part clock date -u '+%Y-%m-%d %H:%M'
file boot /fs/ram3/nbt-aa-boot.log
echo {ANSWER_END}"#,
        paths.join(" ")
    )
}

/// All processes. They are searched on this computer: a search on the unit would find itself.
fn processes_script() -> String {
    format!("{PARTS}part processes pidin ar\necho {ANSWER_END}")
}

/// What the check looks for in the log of a phone. No line holds two of them.
const PHONE_LINES: [&str; 9] = [
    "step: ",
    "AA_STEP ",
    "lockdown: no answer",
    "Protocol refused",
    "usb: no CarPlay configuration",
    USB_BROKE_OFF[0],
    USB_BROKE_OFF[1],
    USB_BROKE_OFF[2],
    LOG_WAS_CUT,
];

const USB_BROKE_OFF: [&str; 3] =
    ["usb: the iPhone was unplugged", "usb: the iPhone kept re-connecting", "usb: the iPhone did not stay connected"];

/// When the RAM disk is full, the service takes the middle out of a long log and leaves this line there.
const LOG_WAS_CUT: &str = "KB cut out here";

/// The newest log of a phone. Only the lines that are used below, so names of phones and networks mostly stay on
/// the unit. Only a file is read: a link could lead anywhere, and something else may never end.
///
/// One log is one connection. "ready" comes once, with the first picture, and thousands of lines can follow on a
/// long drive. So `sed` reads the whole file in one pass: that keeps the order, prints each line once, and its exit
/// code says whether the file could be read.
fn phone_script() -> String {
    format!(
        r#"{PARTS}phone() {{ F=`ls -td '{NATIVE_DIR}'/carplay-*.log '{NATIVE_DIR}'/capture-*.log '{RT_DIR}'/logs/carplay-*.log '{RT_DIR}'/logs/capture-*.log 2>/dev/null | sed 1q`
if test -z "$F"; then test "`ls -d / | sed 1q`" = / && echo IDI_NO_LOG; return; fi
test -h "$F" && return 1; test -f "$F" || return 1
echo "$F"; sed -n {lines} "$F"; }}
part phone phone
echo {ANSWER_END}"#,
        lines = PHONE_LINES.map(|text| format!("-e '/{text}/p'")).join(" ")
    )
}

/// The USB errors of the unit.
fn slog_script() -> String {
    format!(
        r#"{PARTS}slog() {{ sloginfo | sed -n -e 1p -e '/Error on Control Transfer/p' | tail -50; }}
part slog slog
echo {ANSWER_END}"#
    )
}

/// What a version file of the unit says, if it looks like a version.
fn version(text: Option<&str>) -> Option<String> {
    let version = text?.lines().next()?.trim();
    let fits = !version.is_empty()
        && version.len() <= 60
        && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'));
    fits.then(|| version.to_string())
}

fn shown(version: Option<String>) -> String {
    version.unwrap_or_else(|| "(unknown)".into())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Service {
    Running,
    NotRunning,
    Unknown,
}

/// `native_service` is the one program that has to run all the time. The others come with a phone or belong
/// to an option.
fn service(answers: &Answers) -> Service {
    let (list, ended_well) = match answers.part("processes") {
        Part::Text(list) => (list, true),
        Part::Failed(list) => (list, false),
        Part::Missing | Part::Unknown => return Service::Unknown,
    };
    let processes: Vec<(u32, &str)> = list
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse().ok()?;
            Some((pid, words.next()?.rsplit('/').next()?))
        })
        .collect();
    // The name of the program itself. A shell or a search that only mentions it is another program.
    if processes.iter().any(|(_, name)| *name == "native_service") {
        return Service::Running;
    }
    // Process 1 is the kernel: without it this is no list of processes.
    let whole = ended_well && processes.iter().any(|(pid, _)| *pid == 1);
    match answers.text("lock") {
        Some("gone" | "none") if whole => Service::NotRunning,
        _ => Service::Unknown,
    }
}

#[derive(Default)]
struct Findings(Vec<CheckItem>);

impl Findings {
    fn add(&mut self, state: CheckState, text: impl Into<String>, action: Option<&str>) {
        self.0.push(CheckItem { state, text: text.into(), action: action.map(String::from) });
    }

    fn ok(&mut self, text: impl Into<String>) {
        self.add(CheckState::Ok, text, None);
    }

    fn note(&mut self, text: impl Into<String>, action: Option<&str>) {
        self.add(CheckState::Note, text, action);
    }

    fn problem(&mut self, text: impl Into<String>, action: &str) {
        self.add(CheckState::Problem, text, Some(action));
    }

    fn unknown(&mut self, what: &str) {
        self.add(CheckState::Unknown, format!("Could not check {what}."), None);
    }

    fn count(&self, state: CheckState) -> usize {
        self.0.iter().filter(|item| item.state == state).count()
    }
}

/// Whether something of the package is on the unit. Empty folders of an upload that broke off do not count.
/// `None`: the unit did not say.
fn is_installed(answers: &Answers) -> Option<bool> {
    let found = [
        loader(),
        SRM_GUARD.to_string(),
        slot_file('a', MAIN_PLUGIN),
        slot_file('b', MAIN_PLUGIN),
        format!("{RT_DIR}/{OLD_PROGRAM}"),
    ]
    .map(|path| answers.exists(&path));
    if found.contains(&Some(true)) {
        return Some(true);
    }
    (!found.contains(&None)).then_some(false)
}

/// Which version the unit started and whether another one is installed.
fn check_version(answers: &Answers, found: &mut Findings) {
    let has = |path: &str| answers.exists(path);
    // Without the loader, srm.cfg can start the package. `None`: that file could not be read.
    let srm_starts = match answers.part("srm") {
        Part::Text(cfg) => Some(cfg.contains("libnbt_aa_guard.so")),
        Part::Missing => Some(false),
        Part::Failed(_) | Part::Unknown => None,
    };
    match (has(&loader()), has(SRM_GUARD), srm_starts) {
        (Some(true), ..) | (_, Some(true), Some(true)) => {}
        (Some(false), Some(false), _) | (Some(false), Some(true), Some(false)) => {
            found.problem("The part that iDrive loads at its start is missing.", INSTALL_AGAIN);
        }
        _ => found.unknown("whether the part that iDrive loads is there"),
    }

    // As the loader reads it: no file means slot A.
    let selected = match answers.part("slot") {
        Part::Text(text) if text.to_ascii_lowercase().starts_with('b') => Some('b'),
        Part::Text(_) | Part::Missing => Some('a'),
        _ => None,
    };
    let installed = |slot: char| version(answers.text(&format!("version-{slot}")));
    let slots = ['a', 'b'].map(|slot| has(&slot_file(slot, MAIN_PLUGIN)));
    let info = match answers.part("info") {
        Part::Text(info) => info,
        // Nothing says what an old version started.
        Part::Missing if slots == [Some(false); 2] && has(&format!("{RT_DIR}/{OLD_PROGRAM}")) == Some(true) => {
            return found.note(
                "An old version of the package is installed.",
                Some("Install the current version, then restart the head unit."),
            );
        }
        // A first installation puts its version in a slot at the next start.
        Part::Missing if slots == [Some(false); 2] => {
            if !answers.text("request").is_some_and(|r| r.starts_with("install")) {
                found.problem("The installation is not complete.", INSTALL_AGAIN);
            }
            return;
        }
        Part::Missing => {
            let new = shown(selected.and_then(installed));
            return found.problem(
                format!("Version {new} is installed, but iDrive has not loaded it since its last start."),
                "Restart the head unit. Ignition off and on is not enough. If this stays, REMOTE_HMI is not active in the coding of the head unit.",
            );
        }
        _ => return found.unknown("which version runs"),
    };
    let running = match info.lines().find_map(|l| l.trim().strip_prefix("running=")) {
        Some("a") => 'a',
        Some("b") => 'b',
        Some("none") => {
            return found.problem("No installed version can start: they are incomplete or failed at their first start.", INSTALL_AGAIN)
        }
        Some("disabled") => {
            if has(&format!("{RT_DIR}/disabled")) == Some(true) {
                return found.problem("CarPlay / Android Auto is switched off on the head unit.", INSTALL_AGAIN);
            }
            if OFF_STICKS.iter().any(|path| has(path) == Some(true)) {
                return found.problem(
                    "CarPlay / Android Auto is switched off by a USB stick with the file disable_aacp.txt.",
                    "Take the USB stick out, then restart the head unit.",
                );
            }
            return found.problem(
                "CarPlay / Android Auto did not start: it was switched off, or an installation at the start failed.",
                INSTALL_AGAIN,
            );
        }
        _ => return found.unknown("which version runs"),
    };
    let now = installed(running);
    let Some(selected) = selected else {
        return found.unknown("which version starts next");
    };
    let slot = running.to_ascii_uppercase();
    if selected != running {
        let (new, now) = (shown(installed(selected)), shown(now));
        return match has(&slot_file(selected, SLOT_MARK)) {
            Some(true) => found.problem(
                format!("Version {new} did not pass its first start, so version {now} runs."),
                "Install the new version again and restart the head unit. Then keep the ignition on until its 2-minute test has ended.",
            ),
            Some(false) => found.problem(format!("Version {new} is installed, but version {now} still runs."), RESTART),
            None => found.unknown("why another version runs than the installed one"),
        };
    }
    // The slot can have been written again since the start. The last start of the services names its version.
    let started = answers
        .text("boot")
        .and_then(|log| log.lines().rfind(|l| l.starts_with("version ")))
        .map(|line| line.trim_start_matches("version ").split_whitespace().next().unwrap_or_default());
    match (now, version(started)) {
        (Some(now), Some(started)) if now == started => {
            found.ok(format!("Version {now} is installed and was started (slot {slot})."));
            if has(&slot_file(running, SLOT_MARK)) == Some(true) {
                found.note("The 2-minute test of this version is still running.", Some("Keep the ignition on until it has ended."));
            }
        }
        (Some(now), Some(started)) => {
            found.problem(format!("Version {now} is installed, but version {started} still runs."), RESTART);
        }
        _ => found.unknown("which version runs"),
    }
}

fn check_request(answers: &Answers, found: &mut Findings) {
    match answers.part("request") {
        Part::Missing => found.ok("No installation or removal is waiting for a restart."),
        Part::Text(request) if request.starts_with("install") => {
            let new = shown(version(answers.text("version-new")));
            found.problem(format!("Version {new} waits for the next start of the head unit."), RESTART);
        }
        Part::Text(request) if request.starts_with("uninstall") => {
            found.problem("The removal of the package waits for the next start of the head unit.", RESTART);
        }
        _ => found.unknown("whether an installation or removal is waiting"),
    }
}

fn check_service(answers: &Answers, service: Service, found: &mut Findings) {
    // Only the package of JayJay3071 has this guard.
    if answers.text("guard").is_some_and(|guard| guard.contains("blocked")) {
        found.problem(
            "After several quick restarts the head unit started without CarPlay / Android Auto.",
            "Unplug the phone and restart the head unit. Plug the phone in when iDrive has started.",
        );
    }
    match service {
        Service::Running => found.ok("The CarPlay / Android Auto service is running."),
        Service::NotRunning => {
            // What was found before is the reason, and its advice comes first.
            let first = found.count(CheckState::Problem) == 0;
            found.add(
                CheckState::Problem,
                "The CarPlay / Android Auto service is not running.",
                first.then_some("Wait until iDrive has been on for 2 minutes and check again. If it is still not running, restart the head unit. If that does not help, install the package again."),
            );
        }
        Service::Unknown => found.unknown("whether the CarPlay / Android Auto service is running"),
    }
    match answers.exists(&format!("{RT_DIR}/carplay.off")) {
        Some(true) => found.problem(
            "CarPlay is switched off (file carplay.off). Only Android Auto works.",
            "Remove the package and install it again, then restart the head unit.",
        ),
        Some(false) => {}
        None => found.unknown("whether CarPlay is switched off"),
    }
}

fn check_phones(answers: &Answers, service: Service, found: &mut Findings) {
    match (answers.text("usb"), answers.text("bt")) {
        (Some("none"), Some("none")) if service == Service::Running => {
            found.note("This version has no list of ticked phones.", None);
        }
        // The service makes the list when it starts.
        (Some("none"), Some("none")) => found.note("There is no list of ticked phones yet.", None),
        (Some(usb), Some(bt)) => match (usb.parse::<u32>().or(count(usb)), bt.parse::<u32>().or(count(bt))) {
            (Ok(0), Ok(0)) => found.problem(
                "No phone is ticked, so CarPlay / Android Auto uses none.",
                "Plug the phone in. Then open CarPlay / Android Auto on the head unit and tick the phone under Settings > Connections.",
            ),
            (Ok(usb), Ok(bt)) => found.ok(format!("Ticked phones: {usb} for the cable, {bt} for wireless.")),
            _ => found.unknown("whether a phone is ticked"),
        },
        _ => found.unknown("whether a phone is ticked"),
    }
    // The file stays when the service ends, so it says something only while the service runs.
    if service != Service::Running {
        return;
    }
    match answers.value("state", "state") {
        Some("usb_not_enabled") => found.problem(
            "The phone on the cable is not ticked.",
            "Open CarPlay / Android Auto on the head unit and tick the phone under Settings > Connections > Wired.",
        ),
        Some("several_devices") => {
            found.problem("More than one phone is on the cable.", "Leave only one phone plugged in.");
        }
        Some("unsupported_device") => found.problem(
            "The device on the cable is not supported.",
            "Plug in an iPhone or an Android phone with a data cable.",
        ),
        Some("replug_required") => found.problem("The phone has to be plugged in again.", "Unplug the phone and plug it in again."),
        Some(_) => {}
        None => found.unknown("whether a phone is connected"),
    }
    if answers.value("state", "reboot") == Some("1") {
        found.problem("The picture comes back only after a restart.", RESTART);
    }
}

/// A folder that does not exist has no ticks.
fn count(text: &str) -> Result<u32, ()> {
    (text == "none").then_some(0).ok_or(())
}

/// The last connection of a phone, from its own log.
fn check_last_connection(answers: &Answers, found: &mut Findings) {
    let Some(log) = answers.text("phone").filter(|log| !log.is_empty()) else {
        return found.unknown("the last connection of a phone");
    };
    if log == "IDI_NO_LOG" {
        return found.note("There is no log of a phone connection yet.", None);
    }
    let (path, lines) = log.split_once('\n').unwrap_or((log, ""));
    let iphone = path.rsplit('/').next().is_some_and(|name| name.starts_with("carplay-"));
    if lines.trim().is_empty() {
        return found.unknown("the last connection of a phone");
    }
    let has = |text: &str| lines.contains(text);
    let last_step = lines
        .lines()
        .filter_map(|l| l.split_once("step: ").map(|(_, step)| step).or_else(|| Some(l.split_once("AA_STEP ")?.1)))
        .next_back()
        .unwrap_or_default()
        .trim();
    if lines.lines().any(|l| (l.contains("step: ") || l.contains("AA_STEP ")) && l.trim_end().ends_with(" ready")) {
        return found.ok(if iphone { "The last iPhone connection worked." } else { "The last Android connection worked." });
    }
    // The line with the picture can have been in the part that is gone.
    if has(LOG_WAS_CUT) {
        return found.unknown("the last connection of a phone");
    }
    if iphone {
        if has("lockdown: no answer") {
            found.problem("The iPhone did not answer over the cable.", "Unlock the iPhone and plug it in again. If this stays, use another data cable.");
        } else if has("usb: no CarPlay configuration") {
            found.problem(
                "The iPhone did not switch to CarPlay.",
                "Restart the iPhone and check that CarPlay is allowed in its settings. If this stays, use another data cable.",
            );
        } else if last_step.ends_with("Tap Trust on the iPhone") {
            found.problem("The iPhone was waiting for Trust.", "Unlock the iPhone, plug it in again and tap Trust.");
        } else if USB_BROKE_OFF.into_iter().any(has) {
            found.problem(
                "The connection to the iPhone broke off before the picture came.",
                "Use a short, good data cable straight in the USB port of the car, and clean the port of the iPhone. If this stays, tick \"Limit supplied power for connected device\" under Settings > Connections > Wired.",
            );
        } else {
            unfinished(found, "iPhone");
        }
    } else if has("Protocol refused") {
        found.problem("The Android phone refused the connection.", "Update Android Auto and Google Play services on the phone, restart it and plug it in again.");
    } else if last_step.ends_with("Android Auto: version exchange") {
        found.problem("The Android phone did not answer.", "Unlock the phone and plug it in again. If this stays, use another data cable.");
    } else if last_step.ends_with("Android Auto: TLS handshake") {
        found.problem(
            "The secure connection to the Android phone failed.",
            "Check the date and time in iDrive and on the phone, update Android Auto on the phone, then plug it in again.",
        );
    } else {
        unfinished(found, "Android");
    }
}

fn unfinished(found: &mut Findings, phone: &str) {
    found.note(
        format!("The last {phone} connection did not get to a picture, and its log shows no known reason."),
        Some("If CarPlay / Android Auto does not work, connect the phone again and save the head unit logs."),
    );
}

fn check_unit(answers: &Answers, computer_year: i32, found: &mut Findings) {
    match answers.text("slog") {
        // The first line is a heading, so an empty answer is none.
        Some(log) if !log.is_empty() => {
            let errors = log.lines().filter(|l| l.contains("Error on Control Transfer")).count();
            if errors >= MANY_USB_ERRORS {
                found.problem(
                    format!("The USB port of the head unit reports errors ({errors})."),
                    "Use another data cable, straight in the USB port of the car and without a hub.",
                );
            }
        }
        _ => found.unknown("the USB errors of the head unit"),
    }
    match answers.text("space").and_then(parse_df_avail_kb) {
        Some(kb) if kb < MARGIN_KB => found.problem(
            format!("Only {} MB are free on the head unit.", kb / 1024),
            "A new version may not fit. Remove other add-ons that you no longer need.",
        ),
        Some(kb) => found.ok(format!("Free space on the head unit: {} MB.", kb / 1024)),
        None => found.unknown("the free space on the head unit"),
    }
    let date = answers.text("clock").filter(|date| {
        date.len() <= 16 && date.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b' '))
    });
    match date.and_then(|date| Some((date, date.split('-').next()?.parse::<i32>().ok()?))) {
        // The clock of this computer can be wrong too, but it is not before this program.
        Some((date, year)) if year < 2020 || year > computer_year.max(2026) + 1 => found.problem(
            format!("The date of the head unit is wrong: {date}."),
            "Set the date and time in iDrive and plug the phone in again. With a wrong date Android Auto breaks off.",
        ),
        Some((date, _)) => found.ok(format!("The date of the head unit is plausible: {date} (UTC).")),
        None => found.unknown("the date of the head unit"),
    }
    match answers.part("srm") {
        Part::Text(cfg) if cfg.contains("<SRM-config>") && cfg.contains("/../var/opt/sys/libsrm<") => found.problem(
            "The SSH unlock file blocks the BMW online services (/var/opt/sys/srm.cfg).",
            match online_step(answers) {
                Some(_) => "First make sure that SSH answers on port 22. Then let this app rename the file, and restart the head unit.",
                None => "This app does not change that file: it is not certain that only the unlock file uses it. Ask on the project's page before you change it.",
            },
        ),
        Part::Text(cfg) if cfg.contains("libnbt_aa_guard.so") => {
            found.ok("No SSH unlock file blocks the BMW online services.");
        }
        Part::Missing => found.ok("No SSH unlock file blocks the BMW online services."),
        _ => found.unknown("whether an SSH unlock file blocks the BMW online services (/var/opt/sys/srm.cfg)"),
    }
    if answers.exists(&format!("{DATA_DIR}/Plugins/NbtAad")) == Some(true) {
        found.problem("Another Android Auto add-on (NbtAad) is on the head unit.", "Remove one of the two. They disturb each other.");
    }
}

/// What can be done about the unlock file. Nothing when a package may start from the same file.
fn online_step(answers: &Answers) -> Option<OnlineStep> {
    if answers.exists(SRM_GUARD) != Some(false) {
        return None;
    }
    match (answers.part("srm"), answers.part("srm-off")) {
        (Part::Text(cfg), Part::Missing) if is_unlock_entry(cfg) => Some(OnlineStep::Fix),
        // The stick was used again after the fix.
        (Part::Text(cfg), Part::Text(old)) if is_unlock_entry(cfg) && is_unlock_entry(old) => Some(OnlineStep::Fix),
        (Part::Missing, Part::Text(cfg)) if is_unlock_entry(cfg) => Some(OnlineStep::Undo),
        _ => None,
    }
}

/// `(state, summary, items)`.
fn judge(answers: &Answers, computer_year: i32) -> (CheckState, String, Vec<CheckItem>) {
    let mut found = Findings::default();
    let installed = is_installed(answers);
    let service = service(answers);
    match installed {
        Some(true) => check_version(answers, &mut found),
        Some(false) => found.note("CarPlay / Android Auto is not installed.", None),
        None => found.unknown("whether CarPlay / Android Auto is installed"),
    }
    check_request(answers, &mut found);
    // On a unit without the package these say nothing.
    if installed != Some(false) {
        check_service(answers, service, &mut found);
        check_phones(answers, service, &mut found);
        check_last_connection(answers, &mut found);
    }
    check_unit(answers, computer_year, &mut found);

    let (problems, unknown) = (found.count(CheckState::Problem), found.count(CheckState::Unknown));
    let (state, summary) = match (problems, unknown) {
        (0, 0) if installed == Some(false) => {
            (CheckState::Note, "CarPlay / Android Auto is not installed on this head unit.".to_string())
        }
        (0, 0) if installed == Some(true) && service == Service::Running => {
            (CheckState::Ok, "All good: CarPlay / Android Auto is installed and running.".to_string())
        }
        (0, _) => (CheckState::Unknown, format!("No problem found, but not everything could be checked ({unknown}).")),
        (_, 0) => (CheckState::Problem, format!("Problems found: {problems}.")),
        _ => (CheckState::Problem, format!("Problems found: {problems}. Not checked: {unknown}.")),
    };
    (state, summary, found.0)
}

/// Reads and judges. The caller has made sure that this is an NBT and that no installation of this app runs.
pub(super) async fn read_nbt_state(session: &SshSession) -> Result<NbtCheckReport, String> {
    let mut answers = Answers::default();
    answers.add(&session.exec(&facts_script(), Duration::from_secs(30)).await?.stdout);
    if answers.exists(DATA_DIR) == Some(false) {
        return Err(NO_HMI_DATA.into());
    }
    // One command each: a tool that hangs costs its own part only. That stays unknown.
    for (script, seconds) in [(processes_script(), 20), (phone_script(), 40), (slog_script(), 20)] {
        if let Ok(out) = session.exec(&script, Duration::from_secs(seconds)).await {
            answers.add(&out.stdout);
        }
    }
    let (state, summary, items) = judge(&answers, chrono::Local::now().year());
    let online_step = online_step(&answers);
    Ok(NbtCheckReport { state, summary, items, online_step, host_key_fingerprint: session.host_key_fingerprint.clone() })
}

pub async fn check_nbt(
    _: &Operation,
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<NbtCheckReport, String> {
    logger.info(LOG_SRC, format!("Checking the NBT at {}:{} (read-only)...", params.host, params.port));
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    let probe = probe_ssh_unit(&session, UnitFamily::Nbt).await?;
    if !probe.matches_expected {
        return Err(format!(
            "Unit mismatch: expected NBT (iDrive 4), detected {:?} ({}). Nothing was changed.",
            probe.detected_unit, probe.os_info
        ));
    }
    let report = read_nbt_state(&session).await?;
    for item in &report.items {
        match item.state {
            CheckState::Ok | CheckState::Note => logger.info(LOG_SRC, &item.text),
            CheckState::Problem | CheckState::Unknown => logger.warn(LOG_SRC, &item.text),
        }
    }
    match report.state {
        CheckState::Ok => logger.success(LOG_SRC, &report.summary),
        CheckState::Note => logger.info(LOG_SRC, &report.summary),
        CheckState::Problem | CheckState::Unknown => logger.warn(LOG_SRC, &report.summary),
    }
    Ok(report)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::core::privacy::Redactor;
    use crate::core::ssh::fake::{block_on, block_on_with_fast_clock, connect, done, Step};

    const YEAR: i32 = 2026;
    const VERSION: &str = "2026.12.29.199-6cc5944b";

    /// What a unit answers on which all is well, part by part.
    fn healthy() -> Vec<(&'static str, String)> {
        let yes = [loader(), DATA_DIR.to_string(), slot_file('a', MAIN_PLUGIN)];
        let no = [
            SRM_GUARD.to_string(),
            format!("{RT_DIR}/disabled"),
            format!("{RT_DIR}/carplay.off"),
            format!("{RT_DIR}/{OLD_PROGRAM}"),
            format!("{DATA_DIR}/Plugins/NbtAad"),
            OFF_STICKS[0].to_string(),
            OFF_STICKS[1].to_string(),
            slot_file('a', SLOT_MARK),
            slot_file('b', SLOT_MARK),
            slot_file('b', MAIN_PLUGIN),
        ];
        let paths: Vec<String> = yes
            .iter()
            .map(|p| format!("yes {p}"))
            .chain(no.iter().map(|p| format!("no {p}")))
            .collect();
        vec![
            ("paths", paths.join("\n")),
            ("info", "running=a\nselected=a".into()),
            ("slot", "a".into()),
            ("version-a", VERSION.into()),
            ("version-b", "none".into()),
            ("request", "none".into()),
            ("version-new", "none".into()),
            ("guard", "none".into()),
            ("state", "state=running\nphone=1\nsession=4\nreboot=0\nkind=carplay".into()),
            ("srm", "none".into()),
            ("srm-off", "none".into()),
            ("usb", "1".into()),
            ("bt", "0".into()),
            ("lock", "alive".into()),
            ("space", "/dev/hd0t177 2048000 1024000 1024000 50% /var/opt/hmi/".into()),
            ("clock", "2026-12-29 12:34".into()),
            ("boot", format!("version 1.0 (slot-a)\nversion {VERSION} (slot-a)\nnative_service started pid=4711")),
            ("processes", "     pid Arguments\n       1 procnto-smp-instr -v\n  462881 ./native_service /fs/ram3/nbt-aa-native".into()),
            ("phone", "/fs/ram3/nbt-aa-native/carplay-1.log\n  12.345 step: CarPlay: starting\n  15.000 step: ready".into()),
            ("slog", "Time             Sev Major Minor Args".into()),
        ]
    }

    /// Files that do not exist say "none", like the script.
    fn printed(parts: &[(&str, String)]) -> String {
        let files = ["info", "slot", "version-a", "version-b", "request", "version-new", "guard", "state", "srm", "srm-off", "boot"];
        parts
            .iter()
            .map(|(name, text)| match text.as_str() {
                "none" if files.contains(name) => format!("IDI_PART {name}\n\nIDI_CODE none\n"),
                "127" => format!("IDI_PART {name}\n\nIDI_CODE 127\n"),
                text => format!("IDI_PART {name}\n{text}\n\nIDI_CODE 0\n"),
            })
            .collect()
    }

    /// Every text of a report also goes into the archive with the logs, so it has to come through whole there.
    fn judged(parts: &[(&str, String)]) -> (CheckState, String, Vec<CheckItem>) {
        let mut answers = Answers::default();
        answers.add(&printed(parts));
        let (state, summary, items) = judge(&answers, YEAR);
        let report = NbtCheckReport { state, summary, items, online_step: None, host_key_fingerprint: String::new() };
        let text = report.as_text();
        assert_eq!(Redactor::new().clean(&text), text);
        (report.state, report.summary, report.items)
    }

    /// The healthy unit with other answers in some parts. "yes" and "no" change a path.
    fn with(changes: &[(&str, &str)]) -> (CheckState, String, Vec<CheckItem>) {
        let mut parts = healthy();
        for (name, text) in changes {
            if let Some((_, paths)) = parts.iter_mut().find(|(n, _)| *n == "paths" && name.starts_with('/')) {
                *paths = paths.lines().filter(|l| !l.ends_with(name)).collect::<Vec<_>>().join("\n");
                paths.push_str(&format!("\n{text} {name}"));
            } else {
                parts.iter_mut().find(|(n, _)| n == name).unwrap().1 = text.to_string();
            }
        }
        judged(&parts)
    }

    fn problems(items: &[CheckItem]) -> Vec<&str> {
        items.iter().filter(|i| i.state == CheckState::Problem).map(|i| i.text.as_str()).collect()
    }

    #[test]
    fn a_healthy_unit_is_all_good() {
        let (state, summary, items) = with(&[]);
        assert_eq!(state, CheckState::Ok);
        assert_eq!(summary, "All good: CarPlay / Android Auto is installed and running.");
        assert!(items.iter().all(|i| i.state == CheckState::Ok), "{items:#?}");
        assert!(items.iter().any(|i| i.text == format!("Version {VERSION} is installed and was started (slot A).")));
    }

    /// Without any single answer the check says so. What only explains another finding is left out here.
    #[test]
    fn what_the_unit_does_not_say_is_never_fine() {
        for missing in healthy().iter().map(|(name, _)| *name) {
            if ["version-b", "version-new", "guard", "lock", "srm-off"].contains(&missing) {
                continue;
            }
            let rest: Vec<_> = healthy().into_iter().filter(|(name, _)| *name != missing).collect();
            let mut failed = rest.clone();
            failed.push((missing, "127".into()));
            for parts in [rest, failed] {
                let (state, summary, items) = judged(&parts);
                assert_eq!(state, CheckState::Unknown, "{missing}: {summary}");
                assert!(summary.starts_with("No problem found, but not everything could be checked ("), "{missing}: {summary}");
                assert!(items.iter().any(|i| i.state == CheckState::Unknown), "{missing}");
            }
        }
        let (state, summary, items) = judged(&[]);
        assert_eq!(state, CheckState::Unknown, "{summary}");
        assert!(items.iter().all(|i| i.state == CheckState::Unknown), "{items:#?}");
    }

    /// Everything before the cut counts, and nothing of the part that was cut.
    #[test]
    fn a_cut_answer_is_not_fine() {
        let whole = printed(&healthy());
        for cut in (0..whole.len() - 1).step_by(7) {
            let mut answers = Answers::default();
            answers.add(&whole[..cut]);
            let (state, summary, items) = judge(&answers, YEAR);
            assert_eq!(state, CheckState::Unknown, "{cut}: {summary}");
            assert!(problems(&items).is_empty(), "{cut}: {items:#?}");
        }
    }

    #[test]
    fn a_service_that_does_not_run_is_never_all_good() {
        let list = |rows: &str| format!("     pid Arguments\n       1 procnto-smp-instr -v\n{rows}");
        for (rows, lock, expected) in [
            ("  4711 ./native_service /fs/ram3/nbt-aa-native", "alive", Service::Running),
            ("  4711 /fs/ram3/nbt-aa-native/native_service", "none", Service::Running),
            ("  4711 devb-eide", "none", Service::NotRunning),
            ("  4711 devb-eide", "gone", Service::NotRunning),
            // The search for the service, and programs that only mention it.
            ("  4711 grep native_service", "none", Service::NotRunning),
            ("  4711 /bin/sh -c pidin ar | grep native_service", "none", Service::NotRunning),
            ("  4711 slay native_service", "none", Service::NotRunning),
            ("  4711 native_service_old", "none", Service::NotRunning),
            // The list and the lock do not agree.
            ("  4711 devb-eide", "alive", Service::Unknown),
        ] {
            let mut answers = Answers::default();
            answers.add(&printed(&[("processes", list(rows)), ("lock", lock.into())]));
            assert_eq!(service(&answers), expected, "{rows}");
            let (state, summary, _) = with(&[("processes", &list(rows)), ("lock", lock)]);
            assert_eq!(state == CheckState::Ok, expected == Service::Running, "{rows}: {summary}");
            assert_eq!(summary.contains("All good"), expected == Service::Running, "{rows}: {summary}");
        }
        for no_list in ["", "pidin: cannot open /proc", "  4711 devb-eide", "127"] {
            let mut answers = Answers::default();
            answers.add(&printed(&[("processes", no_list.into()), ("lock", "none".into())]));
            assert_eq!(service(&answers), Service::Unknown, "{no_list}");
        }
    }

    #[test]
    fn each_finding_says_what_to_do() {
        let stopped = ("processes", "       1 procnto\n");
        let disabled = format!("{RT_DIR}/disabled");
        let mark_b = slot_file('b', SLOT_MARK);
        let main_a = slot_file('a', MAIN_PLUGIN);
        let old = format!("{RT_DIR}/{OLD_PROGRAM}");
        let (loader, off) = (loader(), format!("{RT_DIR}/carplay.off"));
        let aad = format!("{DATA_DIR}/Plugins/NbtAad");
        let unlock = crate::units::nbt_ssh::tests::UNLOCK_ENTRY;
        let log = |kind: &str, lines: &str| format!("/fs/ram3/nbt-aa-native/{kind}-3.log\n{lines}");
        for (changes, problem, action) in [
            // Which version runs
            (vec![("info", "none")], "Version 2026.12.29.199-6cc5944b is installed, but iDrive has not loaded it since", "REMOTE_HMI"),
            (vec![("info", "running=disabled\nselected=none"), (&disabled, "yes")], "CarPlay / Android Auto is switched off on the head unit.", INSTALL_AGAIN),
            (vec![("info", "running=disabled\nselected=none"), (OFF_STICKS[0], "yes")], "CarPlay / Android Auto is switched off by a USB stick", "Take the USB stick out"),
            (vec![("info", "running=disabled\nselected=none")], "CarPlay / Android Auto did not start", INSTALL_AGAIN),
            (vec![("info", "running=none\nselected=a")], "No installed version can start", INSTALL_AGAIN),
            (vec![("slot", "b"), ("version-b", "9.9")], "Version 9.9 is installed, but version 2026.12.29.199-6cc5944b still runs.", RESTART),
            (vec![("slot", "b"), ("version-b", "9.9"), (&mark_b, "yes")], "Version 9.9 did not pass its first start, so version 2026", "Install the new version again"),
            (vec![("version-a", "9.9")], "Version 9.9 is installed, but version 2026.12.29.199-6cc5944b still runs.", RESTART),
            (vec![(&loader, "no")], "The part that iDrive loads at its start is missing.", INSTALL_AGAIN),
            (vec![("info", "none"), (&main_a, "no")], "The installation is not complete.", INSTALL_AGAIN),
            // Requests
            (vec![("request", "install auto"), ("version-new", "9.9")], "Version 9.9 waits for the next start", RESTART),
            (vec![("request", "uninstall")], "The removal of the package waits for the next start", RESTART),
            // Services
            (vec![stopped, ("lock", "none")], "The CarPlay / Android Auto service is not running.", "Wait until iDrive has been on for 2 minutes"),
            (vec![("guard", "blocked")], "After several quick restarts the head unit started without", "Unplug the phone"),
            (vec![(&off, "yes")], "CarPlay is switched off (file carplay.off).", "Remove the package"),
            (vec![(&aad, "yes")], "Another Android Auto add-on (NbtAad)", "Remove one of the two"),
            // Phones
            (vec![("usb", "0"), ("bt", "0")], "No phone is ticked", "Settings > Connections"),
            (vec![("state", "state=usb_not_enabled\nreboot=0")], "The phone on the cable is not ticked.", "Settings > Connections > Wired"),
            (vec![("state", "state=several_devices\nreboot=0")], "More than one phone", "only one"),
            (vec![("state", "state=unsupported_device")], "The device on the cable is not supported.", "data cable"),
            (vec![("state", "state=replug_required")], "The phone has to be plugged in again.", "Unplug"),
            (vec![("state", "state=running\nreboot=1")], "The picture comes back only after a restart.", RESTART),
            // The last connection
            (vec![("phone", &log("carplay", "1.0 step: Tap Trust on the iPhone"))], "The iPhone was waiting for Trust.", "tap Trust"),
            (vec![("phone", &log("carplay", "1.0 step: Tap Trust on the iPhone\n9.0 lockdown: no answer"))], "The iPhone did not answer over the cable.", "data cable"),
            (vec![("phone", &log("carplay", "1.0 usb: no CarPlay configuration (multiplexor + NCM) after the request"))], "The iPhone did not switch to CarPlay.", "Restart the iPhone"),
            (vec![("phone", &log("carplay", "1.0 step: CarPlay: connecting to the iPhone\n2.0 usb: the iPhone was unplugged"))], "The connection to the iPhone broke off", "short, good data cable"),
            (vec![("phone", &log("capture", "AA_STEP 1.000 Android Auto: version exchange"))], "The Android phone did not answer.", "Unlock the phone"),
            (vec![("phone", &log("capture", "AA_STEP 1.000 Android Auto: TLS handshake"))], "The secure connection to the Android phone failed.", "date and time"),
            (vec![("phone", &log("capture", "[AASession] Protocol refused: 1.6 status=1"))], "The Android phone refused the connection.", "Update Android Auto"),
            // The unit
            (vec![("slog", "Time\nError on Control Transfer\nError on Control Transfer\nError on Control Transfer")], "The USB port of the head unit reports errors (3).", "data cable"),
            (vec![("space", "/dev/x 2048000 2040000 8000 99% /var/opt/hmi")], "Only 7 MB are free on the head unit.", "may not fit"),
            (vec![("clock", "2000-01-01 00:12")], "The date of the head unit is wrong: 2000-01-01 00:12.", "Set the date and time"),
            (vec![("clock", "2069-01-01 00:12")], "The date of the head unit is wrong: 2069-01-01 00:12.", "Set the date and time"),
            (vec![("srm", unlock)], "The SSH unlock file blocks the BMW online services", "SSH answers on port 22"),
            (vec![("srm", unlock), (SRM_GUARD, "yes")], "The SSH unlock file blocks the BMW online services", "does not change that file"),
            (vec![("srm", unlock), ("srm-off", "other")], "The SSH unlock file blocks the BMW online services", "does not change that file"),
        ] {
            let (state, summary, items) = with(&changes);
            assert_eq!(state, CheckState::Problem, "{changes:?}: {summary}");
            let found = items
                .iter()
                .find(|i| i.state == CheckState::Problem && i.text.starts_with(problem))
                .unwrap_or_else(|| panic!("{problem} is not in {items:#?}"));
            assert!(found.action.as_deref().unwrap_or_default().contains(action), "{found:?}");
            assert_eq!(summary, format!("Problems found: {}.", problems(&items).len()));
        }
        assert!(old.ends_with("boot.sh"));
    }

    /// The app offers a change only where `nbt_ssh.rs` would make it.
    #[test]
    fn the_unlock_file_can_be_renamed_and_put_back() {
        let unlock = crate::units::nbt_ssh::tests::UNLOCK_ENTRY;
        let with_more = unlock.replace("<StartupSpec>", "<ToolSpec><Name>/../other</Name></ToolSpec><StartupSpec>");
        for (srm, off, guard, expected) in [
            ("none", "none", "no", None),
            (unlock, "none", "no", Some(OnlineStep::Fix)),
            ("none", unlock, "no", Some(OnlineStep::Undo)),
            (unlock, unlock, "no", Some(OnlineStep::Fix)),
            (unlock, "mine", "no", None),
            (unlock, "none", "yes", None),
            ("none", unlock, "yes", None),
            (&with_more, "none", "no", None),
            ("none", "<SRM-config></SRM-config>", "no", None),
            ("127", "none", "no", None),
            ("none", "127", "no", None),
        ] {
            let mut answers = Answers::default();
            answers.add(&printed(&[("srm", srm.into()), ("srm-off", off.into()), ("paths", format!("{guard} {SRM_GUARD}"))]));
            assert_eq!(online_step(&answers), expected, "{srm} {off} {guard}");
        }
        assert_eq!(online_step(&Answers::default()), None);
    }

    #[test]
    fn states_that_are_no_problem() {
        let (main_a, old, loader) = (slot_file('a', MAIN_PLUGIN), format!("{RT_DIR}/{OLD_PROGRAM}"), loader());
        // Not installed, also with empty folders and a stick or an unlock file of somebody else around.
        let gone = [(loader.as_str(), "no"), (main_a.as_str(), "no"), ("info", "none"), ("processes", "1 procnto"), ("lock", "none")];
        let (state, summary, items) = with(&gone);
        assert_eq!((state, summary.as_str()), (CheckState::Note, "CarPlay / Android Auto is not installed on this head unit."));
        assert!(!items.iter().any(|i| i.text.contains("Auto service")), "{items:#?}");

        // The first installation waits for the start that puts it in place.
        let (_, _, items) = with(&[
            (&main_a, "no"), ("info", "none"), ("request", "install auto"), ("version-new", "9.9"),
            ("processes", "1 procnto"), ("lock", "none"), ("usb", "none"), ("bt", "none"),
        ]);
        assert_eq!(
            problems(&items),
            ["Version 9.9 waits for the next start of the head unit.", "The CarPlay / Android Auto service is not running."]
        );
        assert_eq!(items.iter().filter(|i| i.state == CheckState::Problem && i.action.is_some()).count(), 1);

        // Before the slots.
        let (_, _, items) = with(&[(&main_a, "no"), (&old, "yes"), ("info", "none"), ("usb", "none"), ("bt", "none")]);
        assert_eq!(items[0].text, "An old version of the package is installed.");
        assert!(items.iter().any(|i| i.text == "This version has no list of ticked phones."));

        // The package's own start file, and one that nobody knows.
        assert_eq!(with(&[("srm", "LD_PRELOAD=/var/opt/sys/libnbt_aa_guard.so")]).0, CheckState::Ok);
        assert_eq!(with(&[("srm", "<SRM-config>")]).0, CheckState::Unknown);
        // An unplugged phone after a picture is no error, and two USB errors are not many.
        let log = "/x/carplay-1.log\n1.0 step: ready\n9.0 usb: the iPhone was unplugged";
        assert_eq!(with(&[("phone", log), ("slog", "Time\nError on Control Transfer\nError on Control Transfer")]).0, CheckState::Ok);
        // A long log lost its middle, and the line with the picture can have been there.
        let cut = "/x/carplay-1.log\n1.0 step: Tap Trust on the iPhone\n=== 900 KB cut out here\n9.0 usb: the iPhone was unplugged";
        let (state, _, items) = with(&[("phone", cut)]);
        assert_eq!((state, problems(&items)), (CheckState::Unknown, vec![]));
        assert_eq!(with(&[("phone", &cut.replace("9.0 ", "8.0 step: ready\n9.0 "))]).0, CheckState::Ok);
        assert!(with(&[("phone", "IDI_NO_LOG")]).2.iter().any(|i| i.text == "There is no log of a phone connection yet."));
        // The state file of a service that has ended is old.
        let (_, _, items) = with(&[("processes", "1 procnto"), ("lock", "none"), ("state", "state=several_devices")]);
        assert_eq!(problems(&items), ["The CarPlay / Android Auto service is not running."]);
    }

    /// srm.cfg can start the package without the loader, so a file that nobody could read proves nothing.
    #[test]
    fn an_unreadable_start_file_is_no_missing_part() {
        const MISSING: &str = "The part that iDrive loads at its start is missing.";
        const UNKNOWN: &str = "Could not check whether the part that iDrive loads is there.";
        let loader = loader();
        for (guard, srm, expected) in [
            ("yes", "127", Some(UNKNOWN)),
            ("yes", "LD_PRELOAD=/var/opt/sys/libnbt_aa_guard.so", None),
            ("yes", "none", Some(MISSING)),
            ("yes", "<other/>", Some(MISSING)),
            // Without the guard there is nothing that the file could start.
            ("no", "127", Some(MISSING)),
        ] {
            let (_, _, items) = with(&[(&loader, "no"), (SRM_GUARD, guard), ("srm", srm)]);
            let found: Vec<_> = items.iter().filter(|i| [MISSING, UNKNOWN].contains(&i.text.as_str())).collect();
            assert_eq!(found.first().map(|i| i.text.as_str()), expected, "{guard} {srm}");
            assert!(found.iter().all(|i| (i.state == CheckState::Problem) == (i.text == MISSING)), "{found:?}");
        }
    }

    #[test]
    fn texts_of_the_unit_do_not_reach_the_report() {
        let odd = "x'; rm -rf / <b>";
        let (_, _, items) = with(&[("version-a", odd), ("clock", "2026 my home address"), ("boot", "version <b>")]);
        assert!(items.iter().all(|i| !i.text.contains("rm -rf") && !i.text.contains("<b>") && !i.text.contains("address")), "{items:#?}");
        // The name of a network is in the log of the phone.
        let (_, _, items) = with(&[("phone", "/x/carplay-1.log\n1.0 step: Wireless: Wi-Fi \"Kermit\" ready now")]);
        assert!(items.iter().all(|i| !i.text.contains("Kermit")));
    }

    #[test]
    fn the_scripts_only_read() {
        for script in [facts_script(), processes_script(), phone_script(), slog_script()] {
            for word in script.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
                for writes in [
                    "rm", "mv", "cp", "ln", "mkdir", "rmdir", "touch", "tee", "dd", "chmod", "chown", "kill", "slay",
                    "shutdown", "reboot", "mount", "umount", "sync", "ed", "exec", "eval",
                ] {
                    assert_ne!(word, writes, "{script}");
                }
            }
            assert!(!script.replace("2>/dev/null", "").contains('>'), "{script}");
        }
    }

    /// A folder of this computer in place of the unit, with the two tools that only QNX has.
    #[cfg(unix)]
    pub(in crate::units) struct FakeUnit(pub std::path::PathBuf);

    #[cfg(unix)]
    impl FakeUnit {
        pub fn new(name: &str) -> Self {
            // Tests run at the same time, and two of them can choose the same name.
            static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("idi-check-{name}-{}-{number}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let unit = Self(root);
            unit.write(&loader(), "ELF");
            unit.write(&slot_file('a', MAIN_PLUGIN), "ELF");
            unit.write(&slot_file('a', "version"), &format!("{VERSION}\n"));
            unit.write(&format!("{RT_DIR}/slot"), "a\n");
            unit.write(&format!("{RT_DIR}/usb/SERIAL123.on"), "");
            unit.write(&format!("{RT_DIR}/bt/123456abcdef.on"), "");
            unit.write(&format!("{RT_DIR}/bt/223456abcdef.on"), "");
            unit.write(SLOT_INFO, "running=a\nselected=a\n");
            unit.write("/fs/ram3/nbt-aa-boot.log", &format!("version {VERSION} (slot-a)\n"));
            unit.write("/fs/ram3/nbt-aa-state", "state=running\nphone=1\nsession=1\nreboot=0\nkind=carplay\n");
            unit.write(&format!("{NATIVE_DIR}/carplay-1.log"), "1.000 step: CarPlay: starting\n2.000 step: ready\n");
            unit.write(&format!("{NATIVE_DIR}/service.lock"), "4711");
            unit.write("/pidin", "     pid Arguments\n       1 procnto\n    4711 ./native_service x\n");
            unit.write("/sloginfo", "Time  Sev Major Minor Args\n");
            unit
        }

        pub fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path.trim_start_matches('/'));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        /// Runs a command of the app here. Every path of the unit leads into the folder.
        pub fn run(&self, command: &str) -> Vec<Step> {
            self.run_with(command, b"")
        }

        pub fn run_with(&self, command: &str, input: &[u8]) -> Vec<Step> {
            let root = self.0.to_str().unwrap();
            static PATHS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
            let paths = PATHS.get_or_init(|| regex::Regex::new(r#"(^|['" ])/(var|fs|dev/shmem|net|opt|proc|tmp)/"#).unwrap());
            let command = paths.replace_all(command, format!("${{1}}{root}/${{2}}/"));
            let command = format!("pidin() {{ cat {root}/pidin; }}; sloginfo() {{ cat {root}/sloginfo; }}; {command}");
            let mut steps = crate::core::ssh::fake::run_here_with(&command, input);
            for step in &mut steps {
                if let Step::Out(text) = step {
                    *text = text.replace(root, "");
                }
            }
            steps
        }

        fn files(&self) -> Vec<(std::path::PathBuf, std::time::SystemTime)> {
            fn walk(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, std::time::SystemTime)>) {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    out.push((path.clone(), path.metadata().unwrap().modified().unwrap()));
                    if path.is_dir() {
                        walk(&path, out);
                    }
                }
            }
            let mut out = Vec::new();
            walk(&self.0, &mut out);
            out.sort();
            out
        }
    }

    #[cfg(unix)]
    impl Drop for FakeUnit {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    fn read(unit: &FakeUnit) -> Result<NbtCheckReport, String> {
        // Dropping this one must not delete the folder.
        let folder = std::mem::ManuallyDrop::new(FakeUnit(unit.0.clone()));
        block_on(async {
            let (session, _) = connect(move |command| folder.run(command)).await;
            read_nbt_state(&session).await
        })
    }

    #[cfg(unix)]
    #[test]
    fn the_scripts_read_a_real_folder_and_leave_it_as_it_is() {
        let unit = FakeUnit::new("read");
        let before = unit.files();
        let report = read(&unit).unwrap();
        assert_eq!(report.state, CheckState::Ok, "{report:#?}");
        assert!(report.items.iter().any(|i| i.text == "Ticked phones: 1 for the cable, 2 for wireless."), "{report:#?}");
        let shown = format!("{report:?}");
        assert!(!shown.contains("SERIAL123") && !shown.contains("123456abcdef"));
        assert_eq!(unit.files(), before);

        // The newest log counts, and the version that is written while the old one runs.
        std::thread::sleep(Duration::from_millis(20));
        unit.write(&format!("{RT_DIR}/logs/capture-2.log"), "AA_STEP 1.0 Android Auto: version exchange\n");
        unit.write(&slot_file('a', "version"), "9.9");
        unit.write("/pidin", "       1 procnto\n    5000 grep native_service\n");
        let report = read(&unit).unwrap();
        assert_eq!(
            problems(&report.items),
            [
                format!("Version 9.9 is installed, but version {VERSION} still runs.").as_str(),
                "The CarPlay / Android Auto service is not running.",
                "The Android phone did not answer.",
            ],
            "{report:#?}"
        );

        // The lock is looked up in the folder of the unit, never among the processes of this computer.
        std::fs::create_dir_all(unit.0.join("proc/4711")).unwrap();
        let report = read(&unit).unwrap();
        assert!(!problems(&report.items).contains(&"The CarPlay / Android Auto service is not running."), "{report:#?}");
        let unclear = "Could not check whether the CarPlay / Android Auto service is running.";
        assert!(report.items.iter().any(|i| i.text == unclear), "{report:#?}");

        std::fs::remove_dir_all(unit.0.join("var/opt/hmi")).unwrap();
        assert_eq!(read(&unit).unwrap_err(), NO_HMI_DATA);
    }

    /// The line with the picture is the last step of a connection, and a drive writes thousands of lines after it.
    #[cfg(unix)]
    #[test]
    fn a_long_drive_does_not_hide_that_the_connection_worked() {
        let unit = FakeUnit::new("long");
        let name = format!("{NATIVE_DIR}/carplay-1.log");
        let start = "=== carplay-1.log, package 1.0\n1.0 step: CarPlay: starting\n2.0 step: Tap Trust on the iPhone\n";
        let drive: String = (0..5000)
            .map(|n| format!("{n}.0 screen: 300 frames (30.0/s)\n{n}.5 usb: pipe 85: a transfer ended, {n} bytes moved\n"))
            .collect();
        let last = |unit: &FakeUnit| read(unit).unwrap().items.into_iter().find(|i| i.text.contains("iPhone")).unwrap();

        unit.write(&name, &format!("{start}3.0 step: ready\n{drive}9999.0 usb: the iPhone was unplugged\n"));
        assert_eq!(last(&unit).text, "The last iPhone connection worked.");
        // The reason at the start of a long log counts too, and so does its order.
        unit.write(&name, &format!("{start}{drive}"));
        assert_eq!(last(&unit).text, "The iPhone was waiting for Trust.");
        unit.write(&name, &format!("{start}{drive}9999.0 step: CarPlay: securing the connection\n"));
        assert_eq!(last(&unit).state, CheckState::Note);

        // Only the lines that count leave the unit.
        let Some(Step::Out(text)) = unit.run(&phone_script()).into_iter().find(|s| matches!(s, Step::Out(_))) else {
            panic!("no answer");
        };
        assert!(text.contains("Tap Trust") && !text.contains("frames") && !text.contains("bytes moved"), "{text}");
    }

    /// A link could lead anywhere, and reading a pipe never ends. Neither is taken for "no log" or for an older one.
    #[cfg(unix)]
    #[test]
    fn only_a_file_is_read_as_the_log_of_a_phone() {
        const UNKNOWN: &str = "Could not check the last connection of a phone.";
        for kind in ["link", "folder", "pipe"] {
            let unit = FakeUnit::new(kind);
            unit.write("/elsewhere", "2.000 step: ready\n");
            // The newest one counts.
            let old = std::fs::File::options().write(true).open(unit.0.join(&NATIVE_DIR[1..]).join("carplay-1.log"));
            old.unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
            let odd = unit.0.join(&NATIVE_DIR[1..]).join("carplay-2.log");
            match kind {
                "link" => std::os::unix::fs::symlink(unit.0.join("elsewhere"), &odd).unwrap(),
                "folder" => unit.write(&format!("{NATIVE_DIR}/carplay-2.log/carplay-3.log"), "2.000 step: ready\n"),
                _ => assert!(std::process::Command::new("mkfifo").arg(&odd).status().unwrap().success()),
            }
            let report = read(&unit).unwrap();
            assert_eq!(report.state, CheckState::Unknown, "{kind}: {report:#?}");
            let unknown: Vec<&str> =
                report.items.iter().filter(|i| i.state == CheckState::Unknown).map(|i| i.text.as_str()).collect();
            assert_eq!(unknown, [UNKNOWN], "{kind}");
        }
    }

    /// Each of the slower parts hangs once. The others are there all the same.
    #[test]
    fn a_part_that_hangs_costs_only_itself() {
        for (hangs, unknown) in [
            ("processes", "Could not check whether the CarPlay / Android Auto service is running."),
            ("phone", "Could not check the last connection of a phone."),
            ("slog", "Could not check the USB errors of the head unit."),
        ] {
            let parts = healthy();
            let report = block_on_with_fast_clock(async {
                let (session, _) = connect(move |command| {
                    let asked = |name: &str| command.lines().any(|l| l.starts_with(&format!("part {name} ")) || l.starts_with(&format!("file {name} ")));
                    if asked(hangs) {
                        return vec![Step::Wait(Duration::from_secs(3600))];
                    }
                    let parts: Vec<_> = parts.iter().filter(|(name, _)| asked(name)).cloned().collect();
                    done(0, &printed(&parts))
                })
                .await;
                read_nbt_state(&session).await.unwrap()
            });
            let found: Vec<&str> =
                report.items.iter().filter(|i| i.state != CheckState::Ok).map(|i| i.text.as_str()).collect();
            assert_eq!(found[0], unknown, "{hangs}: {found:?}");
            // Without the list of programs nothing is said about the state file either.
            assert_eq!(found.len(), 1, "{hangs}: {found:?}");
        }
    }

    /// The commands of QNX are missing on this computer.
    #[cfg(unix)]
    #[test]
    fn missing_tools_are_not_fine() {
        use crate::core::ssh::fake::run_here;
        let unit = FakeUnit::new("tools");
        let report = block_on(async {
            let (session, _) = connect(move |c| if c.contains("paths()") { unit.run(c) } else { run_here(c) }).await;
            read_nbt_state(&session).await.unwrap()
        });
        assert_eq!(report.state, CheckState::Unknown, "{report:#?}");
        let unknown: Vec<&str> =
            report.items.iter().filter(|i| i.state == CheckState::Unknown).map(|i| i.text.as_str()).collect();
        assert!(unknown.contains(&"Could not check whether the CarPlay / Android Auto service is running."), "{unknown:?}");
        assert!(unknown.contains(&"Could not check the USB errors of the head unit."), "{unknown:?}");
    }

    #[test]
    fn a_dropped_link_is_an_error_or_unknown() {
        let healthy = printed(&healthy());
        for drops_at in 0..4 {
            let answer = healthy.clone();
            let result = block_on(async {
                let count = std::sync::atomic::AtomicUsize::new(0);
                let (session, _) = connect(move |_| {
                    if count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == drops_at {
                        return vec![Step::Disconnect];
                    }
                    let facts = answer.split("IDI_PART processes").next().unwrap();
                    done(0, facts)
                })
                .await;
                read_nbt_state(&session).await
            });
            match result {
                Err(e) => assert!(drops_at == 0 && e.contains("SSH connection closed"), "{e}"),
                Ok(report) => assert_eq!(report.state, CheckState::Unknown, "{drops_at}: {}", report.summary),
            }
        }
    }
}
