//! Saves the logs of a head unit in a zip on this computer, without personal data. Nothing is uploaded.
//!
//! Read only on the unit: it only runs `test`, `cat`, `tail`, `ls`, `uname`, `date`, `df`, `pidin` and
//! `sloginfo`. It reads only files that the packages name as their logs and whose format is known:
//! - NBT: `save_logs` of valinet/nbt-aacp (`installer/nbt_aa_installer.py`, `scripts/nbt-aa-boot.sh`)
//! - NBT EVO Android Auto: `tools/nbtpkg/README.md` of Sq00ky/Supra-iDrive6-Android-Auto
//! - NBT EVO CarPlay Advanced: `LOGS` in `tools/nbtapps_pkg.py` of st1ng/nbtevo-carplay-advanced. It leaves out
//!   the log of its iPod hook, which can hold the route, and so does this.
//! - NBT EVO iDrive 4: `save_logs` in `installer/headunit.py` of cars-done/NBT-EVO-ID4-AACP
//! - EntryNav2 CarPlay: `desktop/internal/unit/logs.go` of oguzkarcan/EntryNav2-CarPlay
//! - EntryNav2 Android Auto: `docs/MAINTENANCE.md` of Jiraiya43/EntryNav2-Android-Auto
//!
//! Never read: keys, certificates, pairing and settings files, screenshots, raw bus traces, the list of paired
//! phones. The raw texts stay in memory. Only what `Redactor` returned goes to the disk or anywhere else.

use crate::core::logger::Logger;
use crate::core::privacy::{refuse_link, without_terminal_commands, write_shared_file, Redactor};
use crate::core::ssh::{SshAuth, SshSession};
use crate::releases::catalog::UnitFamily;
use crate::units::nbt::{NO_HMI_DATA, PLUGIN_DIR, RT_DIR, SLOT_INFO, UPDATE_DIR};
use crate::units::nbt_check::{read_nbt_state, NbtCheckReport, NATIVE_DIR};
use crate::units::nbtevo::{detect_omap_target, HMI_VERSION};
use crate::units::nbtevo_id4;
use crate::units::own_work::Operation;
use crate::units::{probe_ssh_unit, safe_segment, SshConnectionParams, OMAP};
use chrono::Utc;
use serde::Serialize;
use std::io::{Cursor, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use zip::write::SimpleFileOptions;

const LOG_SRC: &str = "logs";
/// Of a longer file only the end is saved.
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
/// All texts together, before they are compressed.
const MAX_TOTAL_BYTES: usize = 24 * 1024 * 1024;
/// The newest ones of a folder.
const MAX_FOLDER_FILES: usize = 16;
/// Such a line is no line of a log.
const MAX_LINE_BYTES: usize = 8 * 1024;
const FILE_TIMEOUT: Duration = Duration::from_secs(45);
/// For all files together.
const READ_LIMIT: Duration = Duration::from_secs(4 * 60);
/// The exit code of the commands below when a file or folder is not there.
const NOT_THERE: i32 = 44;
/// The same when it is a link. Only the unit knows where it leads, and that can be a file with keys.
const IS_LINK: i32 = 45;

#[derive(Debug, Clone, Serialize)]
pub struct MissingLog {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedUnitLogs {
    /// Every log that the unit has is in the archive.
    pub complete: bool,
    pub message: String,
    /// What is there but could not be read. Files that the unit does not have are only named in the archive.
    pub missing: Vec<MissingLog>,
    pub host_key_fingerprint: String,
}

enum Source {
    File(String),
    /// The files of a folder whose name this function knows.
    Folder(String, fn(&str) -> bool),
    /// `(name in the archive, command, the lines to keep)`
    Lines(String, String, fn(&str) -> bool),
}

fn all_lines(_: &str) -> bool {
    true
}

/// `name` is one of `kinds`, with a number or "last" and ".log" behind it.
fn session_log(name: &str, kinds: &[&str]) -> bool {
    kinds.iter().any(|kind| {
        name.strip_prefix(kind)
            .and_then(|rest| rest.strip_prefix('-')?.strip_suffix(".log"))
            .is_some_and(|n| n == "last" || (!n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit())))
    })
}

const NBT_SESSIONS: [&str; 5] = ["carplay", "capture", "nbt_decoder", "decoder", "hwvideo"];

/// The folder in the RAM also holds the programs, keys and the Wi-Fi settings.
fn nbt_ram_log(name: &str) -> bool {
    session_log(name, &NBT_SESSIONS)
        || ["native.log", "wifi.log", "wifi.log.1", "iapgate.log", "btlink.log", "status.txt", "switch.log", "reset.log"]
            .contains(&name)
}

/// Not the raw traces of the MOST bus: they hold the lists of the telephone as bytes.
fn nbt_kept_log(name: &str) -> bool {
    nbt_ram_log(name)
        || ["states.txt", "nbt-aa-boot.log", "nbt-aa-plugin.log", "cluster-tail.log"].contains(&name)
}

/// `-ap.` in a name stands for files with the settings of the hotspot.
fn id4_log(name: &str) -> bool {
    let log = name.strip_suffix(".a").or(name.strip_suffix(".b")).unwrap_or(name);
    name == "nbt-aad-state"
        || (name.starts_with("nbt-") && !name.contains("-ap.") && (log.ends_with(".log") || name.ends_with(".state")))
}

/// The report of the watchdog: the time each program used before a freeze.
fn watchdog_log(name: &str) -> bool {
    name.starts_with("wd_err") && name.ends_with(".log")
}

/// Not the messages of the MOST bus with their bytes.
fn no_bus_message(line: &str) -> bool {
    !line.contains(" len=")
}

/// The programs of the packages in a list of processes.
fn package_process(line: &str) -> bool {
    let mut words = line.split_whitespace().skip(1);
    let name = words.next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    ["native_service", "oneplus_native", "nbt_", "NmeCmdLine", "decode_runner"].iter().any(|p| name.starts_with(p))
}

/// The log of the whole unit has the lines of every program. Only those about USB, crashes and this package,
/// and none that could be about a person.
fn known_system_line(line: &str) -> bool {
    let line = line.to_lowercase();
    let about = |words: &[&str]| words.iter().any(|word| line.contains(word));
    about(&[
        "usb", "native_service", "nbt_", "nbtandroidauto", "nmecmdline", "oneplus_native", "medialaunch", "sigsegv",
        "sigbus", "sigabrt", "memory fault", "watchdog", "nvrm",
    ]) && !about(&[
        "ssid", "pass", "psk", "wifi", "wi-fi", "wlan", "bluetooth", "phonebook", "contact", "call", "sms", "navi",
        "street", "address", "gps", "position", "vin", "user", "title", "artist", "key=", "token",
    ])
}

/// Stands before a command that reads this file.
fn plain_file(path: &str) -> String {
    format!("test -h '{path}' && exit {IS_LINK}; test -f '{path}' || exit {NOT_THERE};")
}

/// The logs of the packages for this unit. `prefix`: where the files of the right board are.
fn sources(unit: UnitFamily, prefix: &str) -> Vec<Source> {
    let file = |path: &str| Source::File(format!("{prefix}{path}"));
    match unit {
        UnitFamily::Nbt => vec![
            Source::Lines(
                "overview.txt".into(),
                format!("uname -a; date; df -k {RT_DIR}; ls -l '{RT_DIR}' '{RT_DIR}/slot-a' '{RT_DIR}/slot-b' '{PLUGIN_DIR}'; echo end"),
                all_lines,
            ),
            Source::Lines("processes.txt".into(), "pidin ar".into(), package_process),
            file(SLOT_INFO),
            file(&format!("{RT_DIR}/slot")),
            file(&format!("{RT_DIR}/slot-a/version")),
            file(&format!("{RT_DIR}/slot-b/version")),
            file(&format!("{UPDATE_DIR}/request")),
            file(&format!("{UPDATE_DIR}/slot/version")),
            file("/fs/ram3/nbt-aa-state"),
            file("/fs/ram3/nbt-aa-boot.log"),
            file("/fs/ram3/nbt-aa-plugin.log"),
            file("/fs/ram3/nbt-reboot.log"),
            file("/fs/ram3/nbt-cluster.log"),
            Source::Folder(NATIVE_DIR.into(), nbt_ram_log),
            Source::Lines(
                format!("{NATIVE_DIR}/knob.log"),
                format!("{} tail -4000 '{NATIVE_DIR}/knob.log'", plain_file(&format!("{NATIVE_DIR}/knob.log"))),
                no_bus_message,
            ),
            Source::Folder(format!("{RT_DIR}/logs"), nbt_kept_log),
            Source::Folder(format!("{RT_DIR}/logs.prev"), nbt_kept_log),
            Source::Folder("/var/dump".into(), watchdog_log),
            Source::Folder("/var/dump/save".into(), watchdog_log),
            Source::Lines("slog.txt".into(), "sloginfo | tail -3000".into(), known_system_line),
        ],
        UnitFamily::Nbtevo => vec![
            Source::Lines("overview.txt".into(), "uname -a; date; df -k; echo end".into(), all_lines),
            file(HMI_VERSION),
            file("/dev/shmem/nbt-aad.log"),
            file("/dev/shmem/nbt-aad-app.log"),
            file("/dev/shmem/nbt-aad-pf_aa.out"),
            file("/dev/shmem/carplaymenu.log"),
        ],
        UnitFamily::NbtevoId4 => {
            let plugins = format!("{prefix}{}", nbtevo_id4::PLUGINS);
            let (aa, carplay) = (nbtevo_id4::AA_FOLDER, nbtevo_id4::CARPLAY_FOLDER);
            let mut all = vec![
                Source::Lines(
                    "overview.txt".into(),
                    format!("uname -a; date; on -f {OMAP} df -k; ls -l {plugins}/{aa} {plugins}/{carplay}; echo end"),
                    all_lines,
                ),
                file(nbtevo_id4::SOFTWARE),
                file(&format!("{}/{aa}/VERSION", nbtevo_id4::PLUGINS)),
                Source::Folder(format!("{prefix}/dev/shmem"), id4_log),
            ];
            // Of this start of the head unit and the two before.
            all.extend(["now", "1", "2"].map(|start| Source::Folder(format!("{plugins}/{aa}/logs/{start}"), id4_log)));
            all
        }
        UnitFamily::Entrynav2 => vec![
            Source::Lines("overview.txt".into(), "uname -a; date; df -k; echo end".into(), all_lines),
            file("/var/local/data/CarPlay/app.log"),
            file("/var/local/data/CarPlay/app.old.log"),
            file("/var/local/data/CarPlay/carplayd.log"),
            file("/var/local/data/CarPlay/carplayd.old.log"),
            file("/tmp/entry-carplay-service.log"),
            file("/var/local/data/AA/app.log"),
            file("/var/local/data/AA/app.old.log"),
            file("/var/local/data/AA/service.log"),
            file("/var/local/data/AA/service.old.log"),
            file("/tmp/entry-aa-service.log"),
        ],
        UnitFamily::Cic => Vec::new(),
    }
}

/// A file of the unit as it was read. Not cleaned yet.
struct RawLog {
    name: String,
    text: String,
    cut: bool,
}

#[derive(Default)]
struct Collected {
    logs: Vec<RawLog>,
    missing: Vec<MissingLog>,
    /// What the unit does not have.
    absent: Vec<String>,
    bytes: usize,
}

struct Reader<'a> {
    session: &'a SshSession,
    until: Instant,
    /// Commands in a row that nobody answered. After two the link is lost or the unit is down.
    silent: usize,
    found: Collected,
}

impl Reader<'_> {
    fn miss(&mut self, name: &str, reason: impl Into<String>) {
        self.found.missing.push(MissingLog { name: name.into(), reason: reason.into() });
    }

    /// The output of a command, or `None` after noting why there is none.
    async fn run(&mut self, name: &str, command: &str) -> Option<String> {
        let left = self.until.saturating_duration_since(Instant::now());
        if self.silent >= 2 {
            self.miss(name, "the connection was lost");
            return None;
        }
        if left.is_zero() {
            self.miss(name, "the time was up");
            return None;
        }
        match self.session.exec(command, left.min(FILE_TIMEOUT)).await {
            Ok(out) => {
                self.silent = 0;
                match out.exit_code {
                    0 => return Some(out.stdout),
                    NOT_THERE => self.found.absent.push(name.into()),
                    IS_LINK => self.miss(name, "is a link to another place"),
                    code => self.miss(name, format!("could not be read (exit {code})")),
                }
            }
            Err(e) if e.contains("safety limit") => self.miss(name, "is too big"),
            Err(_) => {
                self.silent += 1;
                self.miss(name, "no answer from the head unit");
            }
        }
        None
    }

    fn keep(&mut self, name: &str, text: String, keep_line: fn(&str) -> bool) {
        if !is_text(&text) {
            return self.miss(name, "is not a text file");
        }
        let (text, cut) = tidy(&text, keep_line);
        if self.found.bytes + text.len() > MAX_TOTAL_BYTES {
            return self.miss(name, "the archive is full");
        }
        self.found.bytes += text.len();
        self.found.logs.push(RawLog { name: name.trim_start_matches('/').into(), text, cut });
    }

    async fn read_file(&mut self, prefix: &str, path: &str) {
        let name = path.strip_prefix(prefix).unwrap_or(path);
        if !path.strip_prefix('/').is_some_and(|p| p.split('/').all(safe_segment)) {
            return self.miss("a file with an unusual name", "was left out");
        }
        let command = format!("{} cat '{path}'", plain_file(path));
        if let Some(text) = self.run(name, &command).await {
            self.keep(name, text, all_lines);
        }
    }

    async fn read_folder(&mut self, dir: &str, known: fn(&str) -> bool) {
        // The folders of the system can be links. The list has its own line, because `for` hides how `ls` ended.
        let own = [RT_DIR, NATIVE_DIR].iter().any(|package| dir.starts_with(package)) || dir.contains(nbtevo_id4::PLUGINS);
        let link = if own { format!("test -h '{dir}' && exit {IS_LINK}; ") } else { String::new() };
        let command = format!(
            "{link}test -d '{dir}' || exit {NOT_THERE}; cd '{dir}' || exit 1; L=`ls -t` || exit 1; \
             for F in $L; do if test -h \"$F\"; then echo \"-> $F\"; elif test -f \"$F\"; then echo \"$F\"; fi; done; echo ."
        );
        let Some(listing) = self.run(dir, &command).await else { return };
        for name in listing.lines().filter_map(|line| line.strip_prefix("-> ")) {
            if safe_segment(name) && known(name) {
                self.miss(&format!("{dir}/{name}"), "is a link to another place");
            }
        }
        // The names come from the unit, so only names that this app knows go into a command or the archive.
        let mut names = listing.lines().map(str::trim).filter(|name| safe_segment(name) && known(name));
        for name in names.by_ref().take(MAX_FOLDER_FILES) {
            self.read_file("", &format!("{dir}/{name}")).await;
        }
        let older = names.count();
        if older > 0 {
            self.found.absent.push(format!("{older} older files in {dir}"));
        }
    }

    async fn read(&mut self, prefix: &str, source: Source) {
        match source {
            Source::File(path) => self.read_file(prefix, &path).await,
            Source::Folder(dir, known) => self.read_folder(&dir, known).await,
            Source::Lines(name, command, keep_line) => {
                if let Some(text) = self.run(&name, &command).await {
                    // A tool that is missing prints nothing, and the end of a pipe hides its error.
                    if text.trim().is_empty() {
                        return self.miss(&name, "is empty");
                    }
                    self.keep(&name, text, keep_line);
                }
            }
        }
    }
}

/// A log has lines of text. Anything else could hold data that no rule can see.
fn is_text(text: &str) -> bool {
    let odd = text
        .chars()
        .filter(|c| *c == char::REPLACEMENT_CHARACTER || (c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x1b')))
        .count();
    !text.contains('\0') && odd * 50 <= text.chars().count()
}

/// The lines to keep, from the end of the text, and whether some at the start are left out. Colours go first:
/// they can stand in the middle of a word that `keep_line` looks for. Other control characters stay until
/// `Redactor::clean`, because a word ends at them.
fn tidy(text: &str, keep_line: fn(&str) -> bool) -> (String, bool) {
    let mut start = text.len().saturating_sub(MAX_FILE_BYTES);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let cut = start > 0;
    let mut part = &text[start..];
    if cut {
        // The first line is not whole, so the rules could miss something in it.
        part = part.split_once('\n').map_or("", |(_, rest)| rest);
    }
    let part = without_terminal_commands(part);
    let mut out = String::with_capacity(part.len());
    for line in part.lines().filter(|line| keep_line(line)) {
        out.push_str(if line.len() > MAX_LINE_BYTES { "<long line removed>" } else { line });
        out.push('\n');
    }
    (out, cut)
}

/// What the archive holds, already cleaned: `(name, text)`.
struct Contents {
    files: Vec<(String, String)>,
}

/// Everything is cleaned here, with the names of phones and networks from all texts together.
fn clean_all(
    unit: UnitFamily,
    found: &Collected,
    check: Option<&Result<NbtCheckReport, String>>,
    session_log: &str,
    mut redactor: Redactor,
) -> Contents {
    redactor.learn(session_log);
    for log in &found.logs {
        redactor.learn(&log.text);
    }
    let mut files = Vec::new();
    let mut info = format!(
        "iDrive Installer {} on {}\nHead unit: {unit:?}\nSaved: {}\n\n\
         Personal data was removed where the app knows it. It does not know everything: look through these files\n\
         before you share them. The app has sent them to nobody.\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        Utc::now().format("%Y-%m-%d %H:%M UTC"),
    );
    let mut list = |title: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            info.push_str(&format!("\n{title}\n"));
            lines.iter().for_each(|line| info.push_str(&format!("  {line}\n")));
        }
    };
    list(
        "Could not be read:",
        found.missing.iter().map(|m| format!("{}: {}", m.name, m.reason)).collect(),
    );
    list("Only the last part:", found.logs.iter().filter(|l| l.cut).map(|l| l.name.clone()).collect());
    list("Not on the head unit, or left out:", found.absent.clone());
    files.push(("info.txt".to_string(), redactor.clean(&info)));
    match check {
        Some(Ok(report)) => files.push(("check.txt".into(), redactor.clean(&report.as_text()))),
        Some(Err(e)) => files.push(("check.txt".into(), redactor.clean(&format!("The check failed: {e}\n")))),
        None => {}
    }
    files.push(("session-log.txt".into(), redactor.clean(session_log)));
    for log in &found.logs {
        files.push((format!("unit/{}", log.name), redactor.clean(&log.text)));
    }
    Contents { files }
}

fn zip_of(contents: &Contents) -> Result<Vec<u8>, String> {
    let failed = |e: String| format!("Failed to build the log archive: {e}");
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in &contents.files {
        zip.start_file(name.as_str(), options).map_err(|e| failed(e.to_string()))?;
        zip.write_all(text.as_bytes()).map_err(|e| failed(e.to_string()))?;
    }
    Ok(zip.finish().map_err(|e| failed(e.to_string()))?.into_inner())
}

/// Reads the logs of `unit` and writes the archive to `path`, the place that the user chose.
pub async fn save_unit_logs(
    _: &Operation,
    params: &SshConnectionParams,
    unit: UnitFamily,
    path: &Path,
    logger: &Logger,
) -> Result<SavedUnitLogs, String> {
    if unit == UnitFamily::Cic {
        return Err("CIC HIGH has no SSH.".into());
    }
    refuse_link(path)?;
    logger.info(LOG_SRC, format!("Reading the logs of the head unit at {}:{} (read-only)...", params.host, params.port));
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    let probe = probe_ssh_unit(&session, unit).await?;
    if !probe.matches_expected {
        return Err(format!(
            "Unit mismatch: expected {unit:?}, detected {:?} ({}). Nothing was changed.",
            probe.detected_unit, probe.os_info
        ));
    }
    let prefix = match unit {
        UnitFamily::Nbtevo => detect_omap_target(&session).await?.fs_prefix,
        UnitFamily::NbtevoId4 => OMAP.into(),
        _ => String::new(),
    };
    let check = match unit {
        UnitFamily::Nbt => Some(read_nbt_state(&session).await),
        _ => None,
    };
    // Not the board with the package, so there is nothing to save.
    if let Some(Err(e)) = check.as_ref().filter(|c| c.as_ref().is_err_and(|e| e == NO_HMI_DATA)) {
        return Err(e.clone());
    }

    let mut reader =
        Reader { session: &session, until: Instant::now() + READ_LIMIT, silent: 0, found: Collected::default() };
    if matches!(check, Some(Err(_))) {
        reader.miss("check.txt", "the check failed");
    }
    for source in sources(unit, &prefix) {
        reader.read(&prefix, source).await;
    }
    let found = reader.found;
    // The overview is about the unit, not a log of a package.
    let logs = found.logs.iter().filter(|log| log.name.contains('/')).count();
    if found.logs.is_empty() {
        return Err("The logs of the head unit could not be read. Check the cable and the ignition, then try again. Nothing was saved.".into());
    }

    let mut redactor = Redactor::new();
    redactor.add_secret(&params.password);
    let missing = found.missing.clone();
    let session_log = logger.export_text();
    let target = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let contents = clean_all(unit, &found, check.as_ref(), &session_log, redactor);
        write_shared_file(&target, &zip_of(&contents)?)
    })
    .await
    .map_err(|e| format!("Failed to build the log archive: {e}"))??;

    let shown = path.display();
    let message = match (logs, missing.len()) {
        (0, 0) => format!("The head unit has no logs of CarPlay or Android Auto yet. The archive has only the overview and the log of this app: {shown}"),
        (_, 0) => format!("Logs of the head unit saved (files: {logs}): {shown}"),
        (_, n) => format!("Only a part of the logs was saved (files: {logs}, missing: {n}): {shown}"),
    };
    if missing.is_empty() {
        logger.success(LOG_SRC, &message);
    } else {
        logger.warn(LOG_SRC, &message);
    }
    Ok(SavedUnitLogs {
        complete: missing.is_empty(),
        message,
        missing,
        host_key_fingerprint: session.host_key_fingerprint.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ssh::fake::{block_on, connect, done, listen, Step};
    use crate::units::own_work::{with_own_work, OwnWork};
    use std::collections::HashMap;
    use std::io::Read;
    use std::path::PathBuf;

    #[cfg(unix)]
    const NBT: &str = "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_INTEL\nHAS_NBT_RW\nIDI_ANSWER_END\n";
    const EVO: &str = "QNX hu-omap 6.5.0 omap armle\nHAS_ID5\nS=QNX\nN=hu-omap\nEVO_ID5\nIDI_ANSWER_END\n";
    const EN2: &str = "Linux entrynav 3.8.13 armv7l GNU/Linux\nHAS_EN2\nIDI_ANSWER_END\n";

    fn unzip(bytes: &[u8]) -> HashMap<String, String> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut file = zip.by_index(i).unwrap();
                let mut text = String::new();
                file.read_to_string(&mut text).unwrap();
                (file.name().unwrap().into_owned(), text)
            })
            .collect()
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("idi-unit-logs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_logs_of_idrive_4_come_without_the_files_of_the_hotspot() {
        for log in ["nbt-aad-id4.log", "nbt-carplay.log.a", "nbt-wifi.log.b", "nbt-x.state", "nbt-aad-state", "nbt-aad4-app.log", "nbt-cp4-app.log.a"] {
            assert!(id4_log(log), "{log}");
        }
        for other in ["nbt-aad-id4-ap.log", "nbt-aad-id4-ap.conf", "nbt-aad-id4-cp.cfg", "ap.bak", "ap.key", "stick.cfg", "other.log", "nbt-x.log.c"] {
            assert!(!id4_log(other), "{other}");
        }
        let (result, archive, _) = save("id4", UnitFamily::NbtevoId4, |command| {
            let answer = |text: &str| done(0, text);
            match command {
                c if c.starts_with("uname -a; echo") => answer("QNX hu-jacinto 6.5.0 J5 armle\nHAS_ID4\nHAS_OMAP\nIDI_ANSWER_END\n"),
                c if c.starts_with("uname -a; date; on -f /net/hu-omap df -k") => answer("QNX hu-jacinto\nend\n"),
                c if c.contains("ls -t") && c.contains("/dev/shmem'") => answer("nbt-aad-id4.log\nnbt-aad-id4-ap.conf\n.\n"),
                c if c.contains("ls -t") && c.contains("/logs/1'") => answer("nbt-carplay.log.a\n.\n"),
                c if c.contains("ls -t") => done(NOT_THERE as u32, ""),
                c if c.contains("cat '/net/hu-omap/dev/shmem/nbt-aad-id4.log'") => answer("started, password=Swordfish9\n"),
                c if c.contains("nbt-carplay.log.a'") => answer("an older start\n"),
                c if c.contains("cat '/net/hu-omap/fs/") => answer("NBTevo_E16382A\n"),
                c => panic!("{c}"),
            }
        });
        let (result, archive) = (result.unwrap(), archive.unwrap());
        assert!(result.complete && result.message.contains("(files: 4)"), "{result:?}");
        let all: String = archive.values().cloned().collect();
        assert!(all.contains("an older start") && all.contains("NBTevo_E16382A") && !all.contains("Swordfish9"));
    }

    /// Saves the logs of a unit that answers like this. Returns the result, the archive and the session log.
    fn save(
        name: &str,
        unit: UnitFamily,
        answer: impl Fn(&str) -> Vec<Step> + Send + Sync + 'static,
    ) -> (Result<SavedUnitLogs, String>, Option<HashMap<String, String>>, String) {
        let dir = folder(name);
        let path = dir.join("logs.zip");
        let logger = Logger::new(dir.join("session"));
        logger.info("test", "Found VIN WBA1C31000V123456");
        let result = with_own_work(OwnWork::NONE, || {
            block_on(async {
                let (port, _) = listen(answer).await;
                let params = SshConnectionParams {
                    host: "127.0.0.1".into(),
                    port,
                    user: "root".into(),
                    password: "s3cretword".into(),
                    expected_host_key: None,
                };
                let operation = Operation::start(unit).unwrap();
                save_unit_logs(&operation, &params, unit, &path, &logger).await
            })
        });
        let archive = std::fs::read(&path).ok().map(|bytes| unzip(&bytes));
        // The archive is the only file. No raw text is left anywhere.
        let mut files: Vec<String> =
            std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        assert_eq!(files, if archive.is_some() { vec!["logs.zip", "session"] } else { vec!["session"] });
        let session = std::fs::read_to_string(logger.log_file_path()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (result, archive, session)
    }

    #[test]
    fn only_known_names_are_logs() {
        for name in ["carplay-1.log", "carplay-last.log", "capture-19.log", "nbt_decoder-3.log", "native.log", "wifi.log.1"] {
            assert!(nbt_ram_log(name), "{name}");
        }
        for name in [
            "key.pem", "cert.pem", "ca.pem", "wifi.conf", "wifi.up", "bt-list", "carplay-.log", "carplay-1.log.gz", "carplay-1x.log",
            "carplay-123456abcdef.log", "native_service", "service.lock", "nbt-keygen.log", "pairing", "carplay.conf", "most-boot-82.txt",
            "sn-01.pgm", "", "knob.log",
        ] {
            assert!(!nbt_ram_log(name) && !nbt_kept_log(name), "{name}");
        }
        assert!(watchdog_log("wd_err_12.log") && !watchdog_log("wd_err_12.core") && !watchdog_log("other.log"));
        // Nothing that holds keys, pairings or settings is named anywhere.
        for unit in [UnitFamily::Nbt, UnitFamily::Nbtevo, UnitFamily::Entrynav2] {
            for source in sources(unit, "") {
                let text = match source {
                    Source::File(path) | Source::Folder(path, _) => path,
                    Source::Lines(_, command, _) => command,
                };
                for secret in [".pem", ".key", ".conf", "wifi.up", "bt-list", "/usb", "/bt", "pair", "rghook", "keygen"] {
                    assert!(!text.contains(secret), "{text}");
                }
            }
        }
        assert!(sources(UnitFamily::Cic, "").is_empty());
    }

    #[test]
    fn binary_data_long_lines_and_the_start_of_a_big_file_are_left_out() {
        assert!(is_text("a\r\n\tb \x1b[1m \u{e7}") && is_text(""));
        assert!(!is_text("ELF\0") && !is_text(&"\u{fffd}a".repeat(50)) && !is_text(&"\x01\x02ab".repeat(9)));
        assert_eq!(tidy("a\r\n\x1b[1mb\x07c\x1b[0m", all_lines), ("a\nb\x07c\n".into(), false));
        let long = format!("x\n{}\ny", "z".repeat(MAX_LINE_BYTES + 1));
        assert_eq!(tidy(&long, all_lines).0, "x\n<long line removed>\ny\n");
        let big = "0123456789\u{e7}\n".repeat(MAX_FILE_BYTES / 10);
        let (text, cut) = tidy(&big, all_lines);
        assert!(cut && text.len() <= MAX_FILE_BYTES && text.starts_with("0123") && text.ends_with("9\u{e7}\n"));
        assert_eq!(tidy(&"z".repeat(MAX_FILE_BYTES + 1), all_lines), (String::new(), true));
    }

    #[test]
    fn only_known_lines_of_the_system_log_are_kept() {
        for line in ["Dec 29 12:00:00 2 14 0 io-usb: Error on Control Transfer", "native_service terminated SIGSEGV", "NVRM wait"] {
            assert!(known_system_line(line), "{line}");
        }
        for line in ["btmgr: something new", "usb: phonebook of the phone read", "NVRM ssid=x", "wpa: usb psk", "navi: usb map", ""] {
            assert!(!known_system_line(line), "{line}");
        }
        assert!(package_process("  4711 ./native_service x") && package_process("5 /x/nbt_cluster"));
        assert!(!package_process("  12 wpa_supplicant -p secret native_service") && !package_process("     pid Arguments"));
        assert!(!no_bus_message("1.5 0142->2020 CA/00 len=4: 42 6f 62 00") && no_bus_message("link up"));
    }

    /// A folder of this computer as the unit, with the real shell.
    #[cfg(unix)]
    #[test]
    fn an_nbt_gives_its_logs_without_personal_data() {
        use crate::units::nbt_check::tests::FakeUnit;
        let unit = FakeUnit::new("logs");
        let log = |name: &str| format!("{NATIVE_DIR}/{name}");
        unit.write(&log("carplay-2.log"), "1.0 airplay: iPhone \"Kermit\" (iPhone17,3)\n2.0 step: ready\nssid=\"Froschteich\" ch=6\n");
        unit.write(&log("native.log"), "Kermit came back with s3cretword\nserial: AB12CD34EF\n");
        unit.write(&log("knob.log"), "link up\n1.5 0142->2020 CA/00 len=4: 4b 65 72 6d\n");
        unit.write(&log("capture-1.log"), "ELF\0\0\0");
        unit.write(&log("key.pem"), "TOP SECRET KEY");
        unit.write(&log("wifi.conf"), "TOP SECRET WIFI");
        unit.write(&log("carplay-3.log; touch x"), "TOP SECRET NAME");
        unit.write("/fs/ram3/nbt-keygen.log", "TOP SECRET KEYGEN");
        unit.write(&format!("{RT_DIR}/bt-list"), "123456abcdef\t0000\tKermit\n");
        unit.write(&format!("{RT_DIR}/logs/most-boot-82.txt"), "TOP SECRET TRACE");
        unit.write(&format!("{RT_DIR}/logs.prev/states.txt"), "12:00 state=running\n");
        unit.write("/var/dump/wd_err_1.log", "cpu 99%\n");
        unit.write("/var/dump/other.log", "TOP SECRET DUMP");
        unit.write("/sloginfo", "Time  Sev Major Minor Args\n1 io-usb: reset\n2 btmgr: TOP SECRET CONTACT\n");
        std::os::unix::fs::symlink(unit.0.join("fs/ram3/nbt-keygen.log"), unit.0.join(log("switch.log").trim_start_matches('/'))).unwrap();

        let folder = std::mem::ManuallyDrop::new(FakeUnit(unit.0.clone()));
        let (result, archive, session) = save("nbt", UnitFamily::Nbt, move |command| match command {
            c if c.starts_with("uname -a; echo '---MARKER---'") => done(0, NBT),
            c => folder.run(c),
        });
        let (saved, archive) = (result.unwrap(), archive.unwrap());
        // The binary file is there, but cannot be saved.
        assert!(!saved.complete, "{saved:?}");
        let missing: Vec<(&str, &str)> = saved.missing.iter().map(|m| (m.name.as_str(), m.reason.as_str())).collect();
        assert_eq!(
            missing,
            [
                ("/fs/ram3/nbt-aa-native/switch.log", "is a link to another place"),
                ("/fs/ram3/nbt-aa-native/capture-1.log", "is not a text file"),
            ]
        );
        assert!(saved.message.starts_with("Only a part of the logs was saved (files: "), "{}", saved.message);

        let all: String = archive.iter().map(|(name, text)| format!("{name}\n{text}\n")).collect();
        for private in ["TOP SECRET", "Kermit", "Froschteich", "s3cretword", "AB12CD34EF", "123456", "4b 65"] {
            assert!(!all.contains(private), "{private} is in {all}");
            assert!(!session.contains(private) || private == "123456", "{private} is in the session log: {session}");
        }
        assert_eq!(archive["unit/fs/ram3/nbt-aa-native/native.log"], "<name> came back with <removed>\nserial: <removed>\n");
        assert_eq!(archive["unit/fs/ram3/nbt-aa-native/knob.log"], "link up\n");
        assert_eq!(archive["unit/var/dump/wd_err_1.log"], "cpu 99%\n");
        assert_eq!(archive["unit/var/opt/hmi/data/rw/NbtAndroidAutoRT/logs.prev/states.txt"], "12:00 state=running\n");
        assert_eq!(archive["unit/slog.txt"], "1 io-usb: reset\n");
        assert_eq!(archive["unit/processes.txt"], "    4711 ./native_service x\n");
        assert!(archive["check.txt"].contains("The CarPlay / Android Auto service is running."), "{}", archive["check.txt"]);
        assert!(archive["session-log.txt"].contains("<VIN removed>"));
        let info = &archive["info.txt"];
        assert!(info.contains("look through these files") && info.contains("capture-1.log: is not a text file"), "{info}");
        assert!(info.contains("Not on the head unit, or left out:\n") && info.contains("  /fs/ram3/nbt-cluster.log\n"), "{info}");
        for name in archive.keys() {
            assert!(!name.starts_with('/') && name.split('/').all(safe_segment), "{name}");
        }
        assert!(!archive.keys().any(|n| n.contains("switch.log") || n.contains("pem") || n.contains("conf")), "{:?}", archive.keys());
    }

    #[test]
    fn the_right_board_and_files_of_the_other_units() {
        for (unit, probe, expected, count) in [
            (UnitFamily::Nbtevo, EVO, "unit/dev/shmem/nbt-aad.log", 5),
            (UnitFamily::Entrynav2, EN2, "unit/var/local/data/CarPlay/carplayd.log", 10),
        ] {
            let (result, archive, _) = save("others", unit, move |command| match command {
                c if c.starts_with("uname -a; echo") || c.starts_with("echo S=") => done(0, probe),
                c if c.contains("cat '") || c.starts_with("uname") => done(0, "a line\n"),
                _ => done(1, ""),
            });
            let (saved, archive) = (result.unwrap(), archive.unwrap());
            assert!(saved.complete && saved.missing.is_empty(), "{saved:?}");
            assert!(saved.message.starts_with(&format!("Logs of the head unit saved (files: {count}): ")), "{}", saved.message);
            assert_eq!(archive[expected], "a line\n");
            assert!(!archive.contains_key("check.txt"));
        }
    }

    /// Over the other board of an NBT EVO, and with the names of the files as on the board that has them.
    #[test]
    fn an_evo_is_read_over_its_bridge() {
        let probe = "QNX hu-jacinto 6.5.0 J5 armle\nHAS_ID5\nHAS_OMAP\nS=QNX\nN=hu-jacinto\nEVO_ID5\nEVO_OMAP\nIDI_ANSWER_END\n";
        let (result, archive, _) = save("bridge", UnitFamily::Nbtevo, move |command| match command {
            c if c.starts_with("uname -a; echo") || c.starts_with("echo S=") => done(0, probe),
            c if c.contains("cat '/net/hu-omap/dev/shmem/nbt-aad.log'") || c.starts_with("uname") => done(0, "a line\n"),
            _ => done(NOT_THERE as u32, ""),
        });
        assert!(result.unwrap().complete);
        assert_eq!(archive.unwrap()["unit/dev/shmem/nbt-aad.log"], "a line\n");
    }

    #[test]
    fn what_is_missing_is_named_and_nothing_is_called_complete() {
        // No answer from the third file on.
        let (result, archive, _) = save("lost", UnitFamily::Entrynav2, |command| match command {
            c if c.starts_with("uname -a; echo") => done(0, EN2),
            c if c.contains("/CarPlay/app.log") || c.starts_with("uname") => done(0, "a line\n"),
            c if c.contains("/CarPlay/app.old.log") => done(1, "half a li"),
            _ => vec![Step::Disconnect],
        });
        let saved = result.unwrap();
        assert!(!saved.complete);
        assert!(saved.message.starts_with("Only a part of the logs was saved (files: 1, missing: 9): "), "{}", saved.message);
        assert_eq!(saved.missing[0].reason, "could not be read (exit 1)");
        assert_eq!(saved.missing[1].reason, "no answer from the head unit");
        assert_eq!(saved.missing.last().unwrap().reason, "the connection was lost");
        let info = &archive.unwrap()["info.txt"];
        assert!(info.contains("/tmp/entry-aa-service.log: the connection was lost"), "{info}");

        // Nothing at all: no archive.
        let (result, archive, _) = save("nothing", UnitFamily::Entrynav2, |command| match command {
            c if c.starts_with("uname -a; echo") => done(0, EN2),
            _ => vec![Step::Disconnect],
        });
        assert!(result.unwrap_err().ends_with("Nothing was saved.") && archive.is_none());

        // A unit without a package is no error and no success with logs.
        let (result, archive, _) = save("empty", UnitFamily::Entrynav2, |command| match command {
            c if c.starts_with("uname -a; echo") => done(0, EN2),
            c if c.starts_with("uname") => done(0, "Linux\n"),
            _ => done(NOT_THERE as u32, ""),
        });
        assert!(result.unwrap().message.starts_with("The head unit has no logs of CarPlay or Android Auto yet."));
        assert!(archive.unwrap()["info.txt"].contains("/var/local/data/AA/app.log"));
    }

    #[test]
    fn another_unit_gives_nothing() {
        let (result, archive, _) = save("other-unit", UnitFamily::Nbtevo, |_| done(0, EN2));
        let error = result.unwrap_err();
        assert!(error.starts_with("Unit mismatch: expected Nbtevo") && error.ends_with("Nothing was changed."), "{error}");
        assert!(archive.is_none());
    }

    /// A link in the place of a log can lead to a key.
    #[cfg(unix)]
    #[test]
    fn links_are_not_followed_and_a_folder_that_cannot_be_listed_is_not_empty() {
        use crate::units::nbt_check::tests::FakeUnit;
        use std::os::unix::fs::symlink;
        let unit = FakeUnit::new("links");
        let there = |path: &str| unit.0.join(path.trim_start_matches('/'));
        unit.write("/fs/ram3/nbt-keygen.log", "TOP SECRET KEYGEN");
        unit.write("/fs/sda0/elsewhere/carplay-1.log", "TOP SECRET PLACE");
        for name in ["/fs/ram3/nbt-cluster.log".to_string(), format!("{NATIVE_DIR}/knob.log"), format!("{RT_DIR}/logs/native.log")] {
            std::fs::create_dir_all(there(&name).parent().unwrap()).unwrap();
            symlink(there("/fs/ram3/nbt-keygen.log"), there(&name)).unwrap();
        }
        symlink(there("/fs/sda0/elsewhere"), there(&format!("{RT_DIR}/logs.prev"))).unwrap();
        // `ls` of this folder fails.
        unit.write("/var/dump/wd_err_1.log", "cpu 99%\n");
        let folder = std::mem::ManuallyDrop::new(FakeUnit(unit.0.clone()));
        let (result, archive, _) = save("links", UnitFamily::Nbt, move |command| match command {
            c if c.starts_with("uname -a; echo '---MARKER---'") => done(0, NBT),
            c if c.contains("cd '/var/dump' ") => folder.run(&format!("ls() {{ return 2; }}; {c}")),
            c => folder.run(c),
        });
        let (saved, archive) = (result.unwrap(), archive.unwrap());
        let mut missing: Vec<(&str, &str)> = saved.missing.iter().map(|m| (m.name.as_str(), m.reason.as_str())).collect();
        missing.sort();
        assert_eq!(
            missing,
            [
                ("/fs/ram3/nbt-aa-native/knob.log", "is a link to another place"),
                ("/fs/ram3/nbt-cluster.log", "is a link to another place"),
                ("/var/dump", "could not be read (exit 1)"),
                (&format!("{RT_DIR}/logs.prev"), "is a link to another place"),
                (&format!("{RT_DIR}/logs/native.log"), "is a link to another place"),
            ]
        );
        assert!(!saved.complete);
        let all: String = archive.iter().map(|(name, text)| format!("{name}\n{text}\n")).collect();
        assert!(!all.contains("TOP SECRET"), "{all}");
    }

    /// The names in a folder come from the unit.
    #[test]
    fn odd_names_do_not_get_into_a_command_or_the_archive() {
        let odd = "carplay-1.log\n../../etc/passwd\n/etc/shadow\n-rf\ncarplay-2.log'; rm -rf '/\ncarplay-3.log $(x)\n.\n..\n\nWBA1C31000V123456.log\n";
        let found = block_on(async {
            let (session, seen) = connect(move |command| done(0, if command.contains("ls -t") { odd } else { "x\n" })).await;
            let mut reader = Reader {
                session: &session,
                until: Instant::now() + READ_LIMIT,
                silent: 0,
                found: Collected::default(),
            };
            reader.read_folder("/a", nbt_kept_log).await;
            let commands = seen.commands.lock().unwrap().clone();
            assert_eq!(commands.len(), 2, "{commands:?}");
            assert!(commands[1].ends_with("cat '/a/carplay-1.log'"), "{commands:?}");
            // Never from this app, but checked all the same.
            reader.read_file("", "/a/b'c").await;
            reader.read_file("", "relative").await;
            assert_eq!(seen.commands.lock().unwrap().len(), 2);
            reader.found
        });
        assert_eq!(found.logs.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["a/carplay-1.log"]);
        assert!(found.missing.iter().all(|m| m.name == "a file with an unusual name"));
    }

    #[test]
    fn the_time_and_the_size_have_a_limit() {
        block_on(async {
            let (session, seen) = connect(|_| done(0, "x\n")).await;
            let mut reader = Reader { session: &session, until: Instant::now(), silent: 0, found: Collected::default() };
            reader.read_file("", "/a").await;
            assert_eq!(reader.found.missing[0].reason, "the time was up");
            reader.until = Instant::now() + READ_LIMIT;
            reader.found.bytes = MAX_TOTAL_BYTES;
            reader.read_file("", "/b").await;
            assert_eq!(reader.found.missing[1].reason, "the archive is full");
            assert_eq!(seen.commands.lock().unwrap().len(), 1);
            assert!(reader.found.logs.is_empty());

            let names: String = (1..=30).map(|n| format!("carplay-{n}.log\n")).collect();
            let (session, _) = connect(move |c| done(0, if c.contains("ls -t") { &names } else { "x\n" })).await;
            let mut reader =
                Reader { session: &session, until: Instant::now() + READ_LIMIT, silent: 0, found: Collected::default() };
            reader.read_folder("/a", nbt_ram_log).await;
            assert_eq!(reader.found.logs.len(), MAX_FOLDER_FILES);
            assert_eq!(reader.found.absent, ["14 older files in /a"]);
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_refused_before_any_connection() {
        let dir = folder("link");
        std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join("logs.zip")).unwrap();
        let logger = Logger::new(dir.join("session"));
        let params = SshConnectionParams {
            host: "127.0.0.1".into(),
            port: 1,
            user: "root".into(),
            password: String::new(),
            expected_host_key: None,
        };
        let error = with_own_work(OwnWork::NONE, || {
            let operation = Operation::start(UnitFamily::Nbt).unwrap();
            block_on(save_unit_logs(&operation, &params, UnitFamily::Nbt, &dir.join("logs.zip"), &logger)).unwrap_err()
        });
        assert!(error.starts_with("Refused saving logs through symlink: "), "{error}");
        assert!(!dir.join("elsewhere").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
