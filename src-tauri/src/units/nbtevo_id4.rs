//! NBT EVO with iDrive 4: Apple CarPlay and Android Auto by Kordoff (`cars-done/NBT-EVO-ID4-AACP`).
//!
//! SSH ends on the board `hu-jacinto`, iDrive runs on `hu-omap`. The files of that board are under `OMAP`, and
//! `on -f OMAP command` runs a command there. The package has two folders in the writable data of iDrive.
//! Nothing of BMW is changed.
//!
//! The steps are those of the project's own installer (`installer/headunit.py`): all new files are copied next
//! to the old ones and compared, and only then they are switched over by a rename. iDrive keeps its libraries
//! open, so they cannot be written over. If the cable is pulled before that, the installed version is untouched.

use crate::core::archive::{extract_archive_from_path, ArchiveEntry};
use crate::core::logger::Logger;
use crate::core::ssh::{posix_cksum, SshAuth, SshSession};
use crate::releases::catalog::UnitFamily;
use crate::units::own_work::{Changing, Operation};
use crate::units::{
    complete_answer, parse_df_mount_kb, probe_ssh_unit, OperationResult, SshConnectionParams, OMAP,
};
use std::path::Path;
use std::time::Duration;

const LOG_SRC: &str = "nbtevo_id4";
const PACKAGE_ID: &str = "nbtevo_id4_aacp";

/// Paths as hu-omap sees them.
pub(super) const PLUGINS: &str = "/fs/sda1/opt/hmi/data/ID4/Plugins";
pub(super) const DISK: &str = "/fs/sda1";
pub(super) const SOFTWARE: &str = "/fs/sda0/opt/sys/etc/nbt_version.txt";
pub(super) const AA_FOLDER: &str = "NbtAad4";
pub(super) const CARPLAY_FOLDER: &str = "NbtCarPlay4";
const FOLDERS: [&str; 2] = [AA_FOLDER, CARPLAY_FOLDER];
/// Only folders with this file belong to the project.
const MARKER: &str = ".installed-by-nbt-aad";
const VERSION: &str = "NbtAad4/VERSION";
const SCRIPT: &str = "NbtAad4/aa.sh";
/// The car's own hotspot settings, there as long as they are not back.
const HOTSPOT_COPY: &str = "NbtAad4/ap.bak";

/// Every file of a package, in the order in which they are switched over. iDrive looks for a `.manifest`, so
/// those two come last.
const FILES: [&str; 15] = [
    "NbtAad4/nbt-aad-id4",
    "NbtAad4/nbt-carplay",
    "NbtAad4/nbt-wifi",
    "NbtAad4/wifi/wifi-firmware.pack",
    SCRIPT,
    "NbtAad4/libNbtAad4.so",
    "NbtCarPlay4/libNbtCarPlay4.so",
    "NbtAad4/NbtAad4.xml",
    "NbtCarPlay4/NbtCarPlay4.xml",
    "NbtAad4/NbtAad4_ALL_Texts.zip",
    "NbtCarPlay4/NbtCarPlay4_ALL_Texts.zip",
    "NbtAad4/NbtAad4_ALL_Images.zip",
    "NbtCarPlay4/NbtCarPlay4_ALL_Images.zip",
    "NbtAad4/NbtAad4.manifest",
    "NbtCarPlay4/NbtCarPlay4.manifest",
];
/// Only for USB Wi-Fi adapters. The project leaves them out when there is no room.
const WIFI: [&str; 2] = ["NbtAad4/nbt-wifi", "NbtAad4/wifi/wifi-firmware.pack"];
/// Up to 1.7 beta the firmware of the adapters came in single files.
const OLD_FIRMWARE: [&str; 10] = [
    "mt7610u.bin",
    "mt7662.bin",
    "mt7662_rom_patch.bin",
    "rtl8188eufw.bin",
    "rtl8821aufw.bin",
    "rtw8812a_fw.bin",
    "rtw8814a_fw.bin",
    "rtw8821c_fw.bin",
    "rtw8822b_fw.bin",
    "rtw8822c_fw.bin",
];
/// Stays free after copying, for the settings and for iDrive itself.
const SPARE_KB: u64 = 1024;
/// The head unit software that the project has run on.
const KNOWN_SOFTWARE: [&str; 8] = [
    "NBTevo_D15182I",
    "NBTevo_D15252I",
    "NBTevo_E15351B",
    "NBTevo_E15413A",
    "NBTevo_E15501A",
    "NBTevo_E16202A",
    "NBTevo_E16382A",
    "NBTevo_E17235A",
];

fn is_elf(name: &str) -> bool {
    name.ends_with(".so") || ["/nbt-aad-id4", "/nbt-carplay", "/nbt-wifi"].iter().any(|p| name.ends_with(p))
}

fn is_program(name: &str) -> bool {
    is_elf(name) || name.ends_with(".sh")
}

/// The name in the software version file of the head unit, e.g. "NBTevo_E16382A".
pub(super) fn software_name(text: &str) -> Option<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').find(|word| word.len() > 3 && word.starts_with("NBT"))
}

/// What to tell the user before the installation, if nobody has tried this software.
pub(super) fn untried_software(name: Option<&str>) -> Option<String> {
    let name = name.unwrap_or("unknown");
    (!KNOWN_SOFTWARE.contains(&name)).then(|| {
        format!(
            "The project has not listed this head unit software yet: {name}. The package may not work on it. \
             Install it only if you accept that."
        )
    })
}

/// The restart of the project. Its script first stops both programs and puts the car's hotspot settings back,
/// then it asks BMW's own tool for a planned restart. It refuses while a software update runs.
pub(super) fn restart_command() -> String {
    format!(
        "[ -e {OMAP}{PLUGINS}/{SCRIPT} ] || {{ echo IDI_NO_TOOL; exit 0; }}; \
         on -f {OMAP} sh {PLUGINS}/{SCRIPT} reboot </dev/null 2>&1 || exit 1; sleep 20; echo IDI_STILL_UP"
    )
}

#[derive(Debug)]
struct PackageFile {
    name: &'static str,
    data: Vec<u8>,
}

#[derive(Debug)]
struct Package {
    version: String,
    /// In the order of `FILES`.
    files: Vec<PackageFile>,
}

/// The archive for an installation by hand: one folder with the two plugin folders, a menu for the shell and texts.
fn parse_package(entries: Vec<ArchiveEntry>) -> Result<Package, String> {
    let bad = |what: String| format!("Payload damaged: the iDrive 4 package {what}. Nothing was sent to the car.");
    let last = FILES[FILES.len() - 2];
    let top = entries
        .iter()
        .find_map(|e| e.path.strip_suffix(last))
        .filter(|top| top.is_empty() || top.ends_with('/'))
        .ok_or_else(|| bad(format!("has no {last}")))?
        .to_string();

    let mut version = None;
    let mut found: Vec<PackageFile> = Vec::new();
    for entry in entries {
        let Some(name) = entry.path.strip_prefix(&top) else { continue };
        if !FOLDERS.iter().any(|f| name.strip_prefix(f).is_some_and(|rest| rest.starts_with('/'))) {
            continue;
        }
        if name == VERSION {
            version = Some(String::from_utf8_lossy(&entry.data).trim().to_string());
            continue;
        }
        if name.ends_with(&format!("/{MARKER}")) {
            continue;
        }
        // A file that is left out here would be missing in the car.
        let Some(known) = FILES.iter().find(|known| **known == name) else {
            return Err(format!(
                "This release has a file that this app does not know ({name}). Choose release 1.7.1 or newer, update this app, \
                 or use the project's own installer. Nothing was sent to the car."
            ));
        };
        if found.iter().any(|f| f.name == *known) {
            return Err(bad(format!("has {name} twice")));
        }
        let data = entry.data;
        if data.is_empty() {
            return Err(bad(format!("has an empty {name}")));
        }
        // 32-bit ARM, as on hu-omap.
        if is_elf(name) && !(data.starts_with(b"\x7fELF\x01\x01") && data.get(18..20) == Some(&[0x28, 0])) {
            return Err(bad(format!("has a {name} that is no program for this head unit")));
        }
        if name.ends_with(".sh") && data.contains(&b'\r') {
            return Err(bad(format!("has a {name} with Windows line ends")));
        }
        found.push(PackageFile { name: known, data });
    }
    if let Some(missing) = FILES.iter().find(|name| !found.iter().any(|f| f.name == **name)) {
        return Err(format!(
            "This release lacks a file that this app needs ({missing}). Choose release 1.7.1 or newer. Nothing was sent to the car."
        ));
    }
    found.sort_by_key(|f| FILES.iter().position(|name| *name == f.name));
    let version = version
        .filter(|v| !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c)))
        .ok_or_else(|| bad("does not say its version".into()))?;
    Ok(Package { version, files: found })
}

/// What the head unit has. Reading it changes nothing.
#[derive(Debug, Default)]
struct UnitState {
    answer: String,
}

impl UnitState {
    async fn read(session: &SshSession) -> Result<Self, String> {
        let command = format!(
            "P={OMAP}{PLUGINS}; [ -d {OMAP}/fs/sda1/opt/hmi/data/ID4 ] && echo HAS_DATA; \
             [ -e {OMAP}/fs/sda0/lib/libdce.so.1 ] && echo HAS_DECODER; \
             for F in {AA_FOLDER} {CARPLAY_FOLDER}; do \
             [ -e $P/$F ] && echo THERE_$F; [ -e $P/$F/{MARKER} ] && echo OURS_$F; done; \
             for F in {SCRIPT} {HOTSPOT_COPY} {}; do [ -e $P/$F ] && echo FILE_$F; done; \
             on -f {OMAP} ls /dev/i2c/i2c_1/acp >/dev/null 2>&1 && echo HAS_APPLE_CHIP; \
             echo '---DF---'; on -f {OMAP} df -k 2>/dev/null; \
             echo '---SOFTWARE---'; cat {OMAP}{SOFTWARE} 2>/dev/null; echo; echo IDI_ANSWER_END",
            WIFI[0]
        );
        let out = session.exec(&command, Duration::from_secs(30)).await.and_then(complete_answer)?;
        Ok(Self { answer: out.stdout })
    }

    fn has(&self, line: &str) -> bool {
        self.answer.lines().take_while(|l| *l != "---DF---").any(|l| l == line)
    }

    fn part(&self, title: &str) -> &str {
        self.answer.split_once(title).map_or("", |(_, rest)| rest)
    }

    fn free_kb(&self) -> Option<u64> {
        parse_df_mount_kb(self.part("---DF---"), DISK)
    }

    fn software(&self) -> Option<&str> {
        software_name(self.part("---SOFTWARE---"))
    }

    fn there(&self, folder: &str) -> bool {
        self.has(&format!("THERE_{folder}"))
    }

    fn ours(&self, folder: &str) -> bool {
        self.has(&format!("OURS_{folder}"))
    }

    fn has_file(&self, name: &str) -> bool {
        self.has(&format!("FILE_{name}"))
    }
}

async fn connect(params: &SshConnectionParams, logger: &Logger) -> Result<SshSession, String> {
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    let probe = probe_ssh_unit(&session, UnitFamily::NbtevoId4).await?;
    if !probe.matches_expected {
        return Err(format!(
            "Unit mismatch: expected {:?}, detected {:?} ({}). Nothing was changed.",
            UnitFamily::NbtevoId4,
            probe.detected_unit,
            probe.os_info
        ));
    }
    logger.info(LOG_SRC, format!("NBT EVO with iDrive 4 verified ({}).", probe.os_info));
    Ok(session)
}

/// Runs a step that changes something. Any other exit code than 0 is an error.
async fn step(session: &SshSession, command: &str, timeout: u64) -> Result<(), String> {
    let out = session.exec(command, Duration::from_secs(timeout)).await?;
    if out.exit_code == 0 {
        return Ok(());
    }
    let said = if out.stderr.trim().is_empty() { &out.stdout } else { &out.stderr };
    Err(format!("exit {}: {}", out.exit_code, said.trim().lines().last().unwrap_or("no reason given")))
}

/// The files that are not on the head unit yet, or are not the same there.
async fn unlike<'f>(session: &SshSession, files: &[&'f PackageFile]) -> Result<Vec<&'f PackageFile>, String> {
    let path = |file: &PackageFile| format!("{OMAP}{PLUGINS}/{}", file.name);
    let list: Vec<String> = files.iter().map(|f| path(f)).collect();
    // It fails if one file is missing and still prints the others.
    let out = session.exec(&format!("cksum {} 2>/dev/null", list.join(" ")), Duration::from_secs(120)).await?;
    let mut unlike = Vec::new();
    for file in files {
        let same = if out.exit_code == 127 {
            // No `cksum` there, so the file comes back.
            match session.download_bytes(&path(file), Duration::from_secs(300)).await {
                Ok(there) => there == file.data,
                Err(e) if session.is_lost() => return Err(e),
                Err(_) => false,
            }
        } else {
            let want = format!("{} {} {}", posix_cksum(&file.data), file.data.len(), path(file));
            out.stdout.lines().any(|l| l.split_whitespace().collect::<Vec<_>>().join(" ") == want)
        };
        if !same {
            unlike.push(*file);
        }
    }
    Ok(unlike)
}

fn kilobytes(files: &[&PackageFile]) -> u64 {
    files.iter().map(|f| f.data.len() as u64).sum::<u64>() / 1024 + 1
}

/// Whether the new files fit next to the old ones, which stay until all are there. `Ok(false)`: only without
/// those for USB Wi-Fi adapters.
fn fits(free_kb: u64, new: &[&PackageFile], may_leave_out_wifi: bool) -> Result<bool, String> {
    let needed = |files: &[&PackageFile]| kilobytes(files) + SPARE_KB;
    if free_kb >= needed(new) {
        return Ok(true);
    }
    let rest: Vec<&PackageFile> = new.iter().filter(|f| !WIFI.contains(&f.name)).copied().collect();
    let least = if may_leave_out_wifi { needed(&rest) } else { needed(new) };
    if free_kb >= least {
        return Ok(false);
    }
    Err(format!(
        "The data disk of the head unit ({DISK}) is full: {free_kb} KB are free, {least} KB are needed. Nothing was changed. \
         Trips that the navigation has recorded can fill it. Ask on the project's page before you delete anything there."
    ))
}

pub async fn install_nbtevo_id4(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    if package_id != PACKAGE_ID {
        return Err(format!("Unsupported NBT EVO iDrive 4 package: {package_id}"));
    }
    let package = parse_package(extract_archive_from_path(archive_path)?)?;
    let session = connect(params, logger).await?;
    let state = UnitState::read(&session).await?;
    if !state.has("HAS_DATA") || !state.has("HAS_DECODER") {
        return Err("This head unit lacks the data folder of iDrive 4 or the video decoder. Nothing was changed.".into());
    }
    if let Some(folder) = FOLDERS.iter().find(|f| state.there(f) && !state.ours(f)) {
        return Err(format!(
            "The folder {folder} is on the head unit already, but it is not from this project. Nothing was changed."
        ));
    }

    let mut details = Vec::new();
    let mut note = |text: String| {
        logger.warn(LOG_SRC, &text);
        details.push(text);
    };
    logger.info(LOG_SRC, format!("Head unit software: {}", state.software().unwrap_or("unknown")));
    if let Some(warning) = untried_software(state.software()) {
        note(warning);
    }
    if !state.has("HAS_APPLE_CHIP") {
        note("The Apple chip of the head unit was not seen. Apple CarPlay needs it, Android Auto does not.".into());
    }

    let mut files: Vec<&PackageFile> = package.files.iter().collect();
    let mut new = unlike(&session, &files).await?;
    if !new.is_empty() {
        match state.free_kb() {
            None => note(format!("The head unit did not say how much space is free on {DISK}.")),
            // An older `nbt-wifi` must not stay with the new programs.
            Some(free) => {
                if !fits(free, &new, !state.has_file(WIFI[0]))? {
                    note("There is no room for the files for USB Wi-Fi adapters. They were left out, everything else is installed.".into());
                    files.retain(|f| !WIFI.contains(&f.name));
                    new.retain(|f| !WIFI.contains(&f.name));
                }
            }
        }
    }

    let work = Changing::start(operation, &session)?;
    logger.info(LOG_SRC, format!("Copying {} of {} files next to the installed ones...", new.len(), files.len()));
    if let Err(e) = copy(&session, &new).await {
        // What was installed is untouched. The next installation writes over what stays behind.
        if !session.is_lost() {
            let copies: Vec<String> = new.iter().map(|f| format!("{OMAP}{PLUGINS}/{}.new", f.name)).collect();
            let _ = step(&session, &format!("rm -f {}", copies.join(" ")), 30).await;
        }
        return Err(work.explain(format!("Copying the files failed ({e}). What was installed before is still there. Try again.")));
    }

    logger.info(LOG_SRC, "Switching over to the new files...");
    if let Err(e) = step(&session, &switch_command(&new, &files), 180).await {
        return Err(work.explain(unfinished(&e)));
    }
    let wrong = unlike(&session, &files).await.map_err(|e| work.explain(unfinished(&e)))?;
    if !wrong.is_empty() {
        let names: Vec<&str> = wrong.iter().map(|f| f.name).collect();
        return Err(work.explain(unfinished(&format!("not the same as the original: {}", names.join(", ")))));
    }

    let has_wifi = files.iter().any(|f| f.name == WIFI[0]);
    if let Err(e) = clean_up(&session, &package.version, has_wifi).await {
        return Err(work.explain(unfinished(&e)));
    }
    drop(work);

    let message = format!(
        "Apple CarPlay and Android Auto for iDrive 4 installed ({}). All files were read back and are the same. Restart the head unit.",
        package.version
    );
    logger.success(LOG_SRC, &message);
    Ok(OperationResult {
        success: true,
        message,
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
        details,
    })
}

/// Old and new files can be mixed now, and a restart would load them.
fn unfinished(why: &str) -> String {
    format!("The installation is not complete ({why}). Do not restart the head unit. Install again.")
}

/// Puts the new files next to the old ones, each compared with the original.
async fn copy(session: &SshSession, new: &[&PackageFile]) -> Result<(), String> {
    let plugins = format!("{OMAP}{PLUGINS}");
    let own_folder = |path: &str| format!("{{ [ -d {path} ] || {{ mkdir {path} && echo nbt-aad > {path}/{MARKER}; }}; }}");
    let mut folders = vec![own_folder(&plugins)];
    folders.extend(FOLDERS.iter().map(|f| own_folder(&format!("{plugins}/{f}"))));
    if new.iter().any(|f| WIFI.contains(&f.name)) {
        folders.push(format!("{{ [ -d {plugins}/{AA_FOLDER}/wifi ] || mkdir {plugins}/{AA_FOLDER}/wifi; }}"));
    }
    step(session, &folders.join(" && "), 30).await?;
    for file in new {
        session.write_and_compare(&format!("{plugins}/{}.new", file.name), &file.data).await?;
    }
    let modes: Vec<String> = [("755", true), ("644", false)]
        .iter()
        .filter_map(|(mode, programs)| {
            let names: Vec<String> = new
                .iter()
                .filter(|f| is_program(f.name) == *programs)
                .map(|f| format!("{PLUGINS}/{}.new", f.name))
                .collect();
            (!names.is_empty()).then(|| format!("on -f {OMAP} chmod {mode} {}", names.join(" ")))
        })
        .collect();
    if modes.is_empty() {
        return Ok(());
    }
    step(session, &modes.join(" && "), 60).await
}

/// One command, so that a lost link does not stop it between two files.
fn switch_command(new: &[&PackageFile], all: &[&PackageFile]) -> String {
    let mut steps: Vec<String> = new
        .iter()
        .map(|f| format!("on -f {OMAP} mv -f {PLUGINS}/{name}.new {PLUGINS}/{name}", name = f.name))
        .collect();
    let programs: Vec<String> =
        all.iter().filter(|f| is_program(f.name)).map(|f| format!("{PLUGINS}/{}", f.name)).collect();
    steps.push(format!("on -f {OMAP} chmod 755 {}", programs.join(" ")));
    format!("trap '' 1; {}", steps.join(" && "))
}

/// The last step: the files of older releases, and the marks of an entry that has switched itself off after it
/// failed to start. With the new version it gets another try.
async fn clean_up(session: &SshSession, version: &str, has_wifi: bool) -> Result<(), String> {
    let mut old: Vec<String> = FOLDERS.iter().flat_map(|f| [format!("{f}/loading"), format!("{f}/crashed")]).collect();
    if has_wifi {
        old.extend(OLD_FIRMWARE.iter().map(|name| format!("{AA_FOLDER}/wifi/{name}")));
    }
    let old: Vec<String> = old.iter().map(|name| format!("{OMAP}{PLUGINS}/{name}")).collect();
    step(session, &format!("rm -f {}", old.join(" ")), 30).await?;
    session.write_and_compare(&format!("{OMAP}{PLUGINS}/{VERSION}"), format!("{version}\n").as_bytes()).await
}

pub async fn uninstall_nbtevo_id4(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    logger: &Logger,
) -> Result<OperationResult, String> {
    if package_id != PACKAGE_ID {
        return Err(format!("Unsupported NBT EVO iDrive 4 package: {package_id}"));
    }
    let session = connect(params, logger).await?;
    let state = UnitState::read(&session).await?;
    let done = |message: &str, requires_reboot: bool| {
        logger.success(LOG_SRC, message);
        Ok(OperationResult {
            success: true,
            message: message.into(),
            verified: true,
            requires_reboot,
            host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
            details: vec![],
        })
    };
    let ours: Vec<&str> = FOLDERS.into_iter().filter(|f| state.ours(f)).collect();
    if ours.is_empty() {
        return done("The iDrive 4 package is not installed: nothing to remove.", false);
    }

    let work = Changing::start(operation, &session)?;
    let mut hotspot_changed = state.has_file(HOTSPOT_COPY);
    if state.has_file(SCRIPT) {
        logger.info(LOG_SRC, "Stopping Android Auto and Apple CarPlay...");
        // How the script ends does not matter. What counts is whether the hotspot settings are back.
        for (word, timeout) in [("stop-all", 300), ("restore", 120)] {
            if word == "restore" && !hotspot_changed {
                break;
            }
            session
                .exec(&format!("on -f {OMAP} sh {PLUGINS}/{SCRIPT} {word} </dev/null"), Duration::from_secs(timeout))
                .await
                .map_err(|e| work.explain(e))?;
            hotspot_changed = UnitState::read(&session).await.map_err(|e| work.explain(e))?.has_file(HOTSPOT_COPY);
        }
    }
    if hotspot_changed {
        return Err(work.explain(
            "Not removed: the car's own hotspot settings could not be put back. Restart the head unit and remove the package again.".into(),
        ));
    }

    logger.info(LOG_SRC, "Removing the files...");
    // Without its `.manifest` iDrive ignores a folder, whatever happens to the rest.
    let manifests: Vec<String> = ours.iter().map(|f| format!("{OMAP}{PLUGINS}/{f}/{f}.manifest")).collect();
    let mut steps = vec![format!("rm -f {}", manifests.join(" "))];
    steps.extend(ours.iter().map(|f| format!("on -f {OMAP} rm -rf {PLUGINS}/{f} && [ ! -e {OMAP}{PLUGINS}/{f} ]")));
    step(&session, &format!("trap '' 1; {}", steps.join(" && ")), 120).await.map_err(|e| {
        work.explain(format!("The package could not be removed completely ({e}). Restart the head unit and remove it again."))
    })?;
    // The folder around them goes only if this project made it and nobody else uses it.
    let _ = step(
        &session,
        &format!("[ \"`ls -A {OMAP}{PLUGINS}`\" = {MARKER} ] && on -f {OMAP} rm -rf {PLUGINS}"),
        30,
    )
    .await;
    drop(work);
    done("Apple CarPlay and Android Auto for iDrive 4 removed. The menu entries are gone after the next restart of the head unit.", true)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    const VERSION_TEXT: &str = "1.7.4 beta";

    fn content(name: &str, mark: &str) -> Vec<u8> {
        if name.ends_with(".sh") {
            // Notes how it is called. The settings are back after `restore`, unless the unit has `stuck`.
            return format!(
                "# {mark}\nD=`dirname $0`; echo $1 >> $D/../../calls\n\
                 [ $1 = restore ] && [ ! -e $D/stuck ] && rm -f $D/ap.bak\ntrue\n"
            )
            .into_bytes();
        }
        let mut data = if is_elf(name) { b"\x7fELF\x01\x01\0\0\0\0\0\0\0\0\0\0\x03\0\x28\0".to_vec() } else { Vec::new() };
        data.extend(format!("{name} {mark}").bytes());
        data
    }

    fn zip_with(mark: &str, change: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>, extra: &[&str]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let mut add = |name: &str, data: &[u8]| {
            zip.start_file(format!("NBT-Evo-ID4-1.7.4-beta-manual/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        };
        for name in FILES {
            if let Some(data) = change(name, content(name, mark)) {
                add(name, &data);
            }
        }
        for folder in FOLDERS {
            add(&format!("{folder}/{MARKER}"), b"nbt-aad\n");
        }
        for name in ["menu.sh", "aa.sh", "README.txt"].iter().chain(extra) {
            add(name, b"text\r\n");
        }
        if let Some(data) = change(VERSION, format!("{VERSION_TEXT}\n").into_bytes()) {
            add(VERSION, &data);
        }
        zip.finish().unwrap().into_inner()
    }

    fn zip_of(mark: &str) -> Vec<u8> {
        zip_with(mark, |_, data| Some(data), &[])
    }

    pub(crate) fn small_package() -> (&'static str, &'static str, Vec<u8>) {
        (PACKAGE_ID, "manual.zip", zip_of("new"))
    }

    fn parse(zip: &[u8]) -> Result<Package, String> {
        parse_package(crate::core::archive::extract_zip_bytes(zip).unwrap())
    }

    #[test]
    fn a_package_is_complete_or_refused() {
        let package = parse(&zip_of("new")).unwrap();
        assert_eq!(package.version, VERSION_TEXT);
        assert_eq!(package.files.iter().map(|f| f.name).collect::<Vec<_>>(), FILES);
        assert!(package.files.iter().all(|f| f.data == content(f.name, "new")));

        for name in FILES {
            let error = parse(&zip_with("", |n, d| (n != name).then_some(d), &[])).unwrap_err();
            assert!(error.contains(name) && error.contains("Nothing was sent"), "{error}");
        }
        let broken = |name: &'static str, data: &'static [u8]| {
            parse(&zip_with("", move |n, d| Some(if n == name { data.to_vec() } else { d }), &[])).unwrap_err()
        };
        assert!(broken("NbtAad4/NbtAad4.xml", b"").contains("empty"));
        assert!(broken("NbtAad4/nbt-carplay", b"\x7fELF\x02\x01").contains("no program for this head unit"));
        assert!(broken("NbtCarPlay4/libNbtCarPlay4.so", b"text").contains("no program for this head unit"));
        assert!(broken(SCRIPT, b"true\r\n").contains("Windows line ends"));
        for version in [&b""[..], b"1.7'; reboot"] {
            assert!(broken(VERSION, version).contains("does not say its version"));
        }
        let error = parse(&zip_with("", |_, d| Some(d), &["NbtAad4/wifi/mt7610u.bin"])).unwrap_err();
        assert!(error.starts_with("This release has a file that this app does not know (NbtAad4/wifi/mt7610u.bin)"), "{error}");
        assert!(parse_package(vec![]).is_err());
    }

    #[test]
    fn reads_the_name_of_the_software() {
        assert_eq!(software_name("VERSION=NBTevo_E16382A\r\n"), Some("NBTevo_E16382A"));
        assert_eq!(software_name("NBT\n4711"), None);
        for known in KNOWN_SOFTWARE {
            assert_eq!(untried_software(Some(known)), None);
        }
        assert!(untried_software(Some("NBTevo_A1")).unwrap().contains("NBTevo_A1"));
        assert!(untried_software(None).unwrap().contains("unknown"));
    }

    #[test]
    fn wifi_files_are_left_out_before_the_disk_is_called_full() {
        let file = |name, kb: usize| PackageFile { name, data: vec![0; kb * 1024] };
        let (wifi, other) = (file(WIFI[1], 4000), file(FILES[0], 1000));
        let new = [&wifi, &other];
        assert_eq!(fits(5001 + SPARE_KB, &new, true), Ok(true));
        assert_eq!(fits(5000 + SPARE_KB, &new, true), Ok(false));
        assert_eq!(fits(1001 + SPARE_KB, &new, true), Ok(false));
        assert!(fits(1000 + SPARE_KB, &new, true).unwrap_err().contains("2025 KB are needed"));
        // An old one is installed.
        assert!(fits(5000 + SPARE_KB, &new, false).unwrap_err().contains("6025 KB are needed"));
    }

    /// A head unit in a folder of this computer. The commands of the app run in its shell.
    #[cfg(unix)]
    mod on_a_unit {
        use super::*;
        use crate::core::ssh::fake::{block_on, listen_as, run_here_with, Seen, Step};
        use crate::units::own_work::{with_own_work, OwnWork};
        use std::collections::BTreeMap;
        use std::path::PathBuf;
        use std::sync::Arc;

        type Fault = fn(&str) -> Option<Vec<Step>>;
        const NO_FAULT: Fault = |_| None;

        struct Unit {
            root: PathBuf,
            seen: Seen,
        }

        impl Drop for Unit {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }

        impl Unit {
            fn new(name: &str) -> Self {
                let root = std::env::temp_dir().join(format!("idi-id4-{name}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&root);
                let unit = Self { root, seen: Seen::default() };
                for folder in ["bin", "fs/sda0/opt/hmi/ID4", "fs/sda1/opt/hmi/data/ID4", "dev/i2c/i2c_1/acp"] {
                    std::fs::create_dir_all(unit.root.join(folder)).unwrap();
                }
                unit.put("/fs/sda0/lib/libdce.so.1", "decoder");
                unit.put(SOFTWARE, "NBTevo_E16382A\n");
                unit.tool("uname", "echo QNX hu-jacinto 6.5.0 2014/01/01 J5 armle");
                unit.tool("on", "[ \"$1 $2\" = \"-f /net/hu-omap\" ] || return 99; shift 2; \"$@\"");
                unit.free(50_000);
                unit
            }

            fn put(&self, path: &str, text: &str) {
                let path = self.root.join(&path[1..]);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }

            /// A function of the shell. Linux can refuse to start a program that was written a moment ago.
            fn tool(&self, name: &str, script: &str) {
                std::fs::write(self.root.join("bin").join(name), format!("{name}() {{\n{script}\n}}\n")).unwrap();
            }

            fn free(&self, kb: u64) {
                self.tool("df", &format!("echo '/dev/hd0t177 900000 1 899999 1% /fs/sda0/'; echo '/dev/hd0t178 60000 1 {kb} 1% /fs/sda1/'"));
            }

            fn plugin(&self, name: &str) -> PathBuf {
                self.root.join(&PLUGINS[1..]).join(name)
            }

            /// Every file in the plugin folder.
            fn files(&self) -> BTreeMap<String, Vec<u8>> {
                fn walk(dir: &Path, base: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
                    for entry in std::fs::read_dir(dir).into_iter().flatten() {
                        let path = entry.unwrap().path();
                        if path.is_dir() {
                            walk(&path, base, found);
                        } else {
                            let name = path.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                            found.insert(name, std::fs::read(&path).unwrap());
                        }
                    }
                }
                let mut found = BTreeMap::new();
                let base = self.plugin("");
                walk(&base, &base, &mut found);
                found
            }

            /// How the script of the package was called.
            fn calls(&self) -> String {
                std::fs::read_to_string(self.root.join("fs/sda1/opt/hmi/data/ID4/calls")).unwrap_or_default().replace('\n', " ")
            }

            fn run(&self, zip: Option<&[u8]>, fault: Fault) -> Result<OperationResult, String> {
                let (root, seen) = (Arc::new(self.root.to_string_lossy().into_owned()), self.seen.clone());
                let archive = self.root.join("manual.zip");
                if let Some(zip) = zip {
                    std::fs::write(&archive, zip).unwrap();
                }
                let logger = Logger::new(self.root.join("log"));
                with_own_work(OwnWork::NONE, || {
                    block_on(async {
                        let input = seen.last_input.clone();
                        let port = listen_as(|_| 7, seen, move |command| {
                            if let Some(steps) = fault(command) {
                                return steps;
                            }
                            let here = command
                                .replace("/net/hu-omap/", "@@/")
                                .replace(" /fs/", &format!(" {root}/fs/"))
                                .replace(" /dev/i2c", &format!(" {root}/dev/i2c"))
                                .replace("@@/", &format!("{root}/"));
                            let steps = run_here_with(&format!("for T in {root}/bin/*; do . $T; done; {here}"), &input.lock().unwrap().clone());
                            // The unit answers with its own paths.
                            let there = |step| match step {
                                Step::Out(text) => Step::Out(text.replace(&format!("{root}/fs/"), "/net/hu-omap/fs/")),
                                step => step,
                            };
                            steps.into_iter().map(there).collect()
                        })
                        .await;
                        let params = SshConnectionParams {
                            host: "127.0.0.1".into(),
                            port,
                            user: "root".into(),
                            password: String::new(),
                            expected_host_key: None,
                        };
                        let operation = Operation::start(UnitFamily::NbtevoId4).unwrap();
                        match zip {
                            Some(_) => install_nbtevo_id4(&operation, &params, PACKAGE_ID, &archive, &logger).await,
                            None => uninstall_nbtevo_id4(&operation, &params, PACKAGE_ID, &logger).await,
                        }
                    })
                })
            }

            fn install(&self, mark: &str) -> Result<OperationResult, String> {
                self.run(Some(&zip_of(mark)), NO_FAULT)
            }

            fn uploads(&self) -> usize {
                self.seen.commands.lock().unwrap().iter().filter(|c| c.contains("cat >")).count()
            }
        }

        fn installed(mark: &str) -> BTreeMap<String, Vec<u8>> {
            let mut files: BTreeMap<String, Vec<u8>> = FILES.iter().map(|n| (n.to_string(), content(n, mark))).collect();
            files.insert(VERSION.into(), format!("{VERSION_TEXT}\n").into_bytes());
            for folder in ["", "NbtAad4/", "NbtCarPlay4/"] {
                files.insert(format!("{folder}{MARKER}"), b"nbt-aad\n".to_vec());
            }
            files
        }

        fn is_switch(command: &str) -> bool {
            command.contains("mv -f")
        }

        #[test]
        fn a_first_installation_puts_every_file_in_place() {
            use std::os::unix::fs::PermissionsExt;
            let unit = Unit::new("first");
            let result = unit.install("new").unwrap();
            assert!(result.verified && result.requires_reboot && result.details.is_empty(), "{result:?}");
            assert_eq!(unit.files(), installed("new"));
            for name in FILES {
                let mode = std::fs::metadata(unit.plugin(name)).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, if is_program(name) { 0o755 } else { 0o644 }, "{name}");
            }
            // iDrive looks for these two.
            let commands = unit.seen.commands.lock().unwrap();
            let switch = commands.iter().find(|c| is_switch(c)).unwrap();
            let manifests = switch.find("NbtAad4.manifest").unwrap();
            assert!(FILES[..13].iter().all(|name| switch.find(&format!("{name}.new")).unwrap() < manifests));
        }

        #[test]
        fn an_update_sends_what_changed_and_keeps_the_settings() {
            let unit = Unit::new("update");
            unit.install("old").unwrap();
            let settings = ["NbtAad4/settings", "NbtAad4/logs/now/nbt-aad.log", "NbtCarPlay4/pairing"];
            for name in settings {
                unit.put(&format!("{PLUGINS}/{name}"), "mine");
            }
            for name in ["NbtAad4/loading", "NbtCarPlay4/crashed", "NbtAad4/wifi/mt7662.bin"] {
                unit.put(&format!("{PLUGINS}/{name}"), "old");
            }
            // Someone else's plugin.
            unit.put(&format!("{PLUGINS}/Other/Other.manifest"), "other");
            let before = unit.uploads();
            let same_xml = zip_with("new", |n, d| Some(if n.ends_with(".xml") { content(n, "old") } else { d }), &[]);
            unit.run(Some(&same_xml), NO_FAULT).unwrap();
            // Without both .xml, and with VERSION.
            assert_eq!(unit.uploads() - before, FILES.len() - 2 + 1);
            let mut want = installed("new");
            for name in FILES.iter().filter(|n| n.ends_with(".xml")) {
                want.insert(name.to_string(), content(name, "old"));
            }
            settings.iter().for_each(|name| drop(want.insert(name.to_string(), b"mine".to_vec())));
            want.insert("Other/Other.manifest".into(), b"other".to_vec());
            assert_eq!(unit.files(), want);
        }

        #[test]
        fn an_installation_that_stops_while_copying_changes_nothing() {
            let unit = Unit::new("copy");
            unit.install("old").unwrap();
            let faults: [Fault; 3] = [
                |c| c.contains("cat > '/net/hu-omap/fs/sda1/opt/hmi/data/ID4/Plugins/NbtAad4/NbtAad4.xml.new").then(|| crate::core::ssh::fake::done(1, "")),
                |c| c.contains("cksum '/net").then(|| crate::core::ssh::fake::done(0, "1 1 x\n")),
                |c| c.contains("chmod 644").then(|| crate::core::ssh::fake::done(1, "")),
            ];
            for fault in faults {
                let error = unit.run(Some(&zip_of("new")), fault).unwrap_err();
                assert!(error.starts_with("Copying the files failed") && error.contains("still there"), "{error}");
                assert_eq!(unit.files(), installed("old"));
            }
            let lost: Fault = |c| c.contains("nbt-carplay.new").then(|| vec![Step::Disconnect]);
            let error = unit.run(Some(&zip_of("new")), lost).unwrap_err();
            assert!(error.starts_with("This app lost contact"), "{error}");
            let mut files = unit.files();
            files.retain(|name, _| !name.ends_with(".new"));
            assert_eq!(files, installed("old"));
            // The next one writes over what was left.
            unit.install("new").unwrap();
            assert_eq!(unit.files(), installed("new"));
        }

        #[test]
        fn a_switch_that_fails_warns_against_a_restart() {
            let unit = Unit::new("switch");
            let faults: [Fault; 2] = [
                |c| is_switch(c).then(|| crate::core::ssh::fake::done(1, "Resource busy")),
                // It says that all went well, and nothing happened.
                |c| is_switch(c).then(|| crate::core::ssh::fake::done(0, "")),
            ];
            for fault in faults {
                let error = unit.run(Some(&zip_of("new")), fault).unwrap_err();
                assert!(error.starts_with("The installation is not complete") && error.contains("Do not restart"), "{error}");
            }
            unit.install("new").unwrap();
            assert_eq!(unit.files(), installed("new"));
        }

        #[test]
        fn a_unit_without_cksum_gets_the_same_installation() {
            let unit = Unit::new("no-cksum");
            unit.tool("cksum", "return 127");
            unit.install("old").unwrap();
            unit.install("new").unwrap();
            assert_eq!(unit.files(), installed("new"));
            let before = unit.uploads();
            unit.install("new").unwrap();
            assert_eq!(unit.uploads() - before, 1);
        }

        #[test]
        fn a_unit_that_does_not_fit_is_left_alone() {
            let refused = |name: &str, change: fn(&Unit), says: &str| {
                let unit = Unit::new(name);
                change(&unit);
                let before = unit.files();
                let error = unit.install("new").unwrap_err();
                assert!(error.contains(says), "{name}: {error}");
                assert_eq!(unit.files(), before, "{name}");
                assert_eq!(unit.uploads(), 0, "{name}");
            };
            refused("foreign", |u| u.put(&format!("{PLUGINS}/NbtCarPlay4/x"), "?"), "is not from this project");
            refused("full", |u| u.free(1000), "is full: 1000 KB are free");
            refused("no-decoder", |u| std::fs::remove_file(u.root.join("fs/sda0/lib/libdce.so.1")).unwrap(), "video decoder");
            refused("id5", |u| std::fs::create_dir_all(u.root.join("fs/sda0/opt/hmi/ID5")).unwrap(), "Unit mismatch");
            refused("nbt", |u| std::fs::remove_dir_all(u.root.join("fs/sda0/opt/hmi")).unwrap(), "Could not tell yet");
        }

        #[test]
        fn what_the_user_must_know_is_in_the_result() {
            let unit = Unit::new("notes");
            unit.put(SOFTWARE, "NBTevo_Z99999X");
            std::fs::remove_dir_all(unit.root.join("dev/i2c")).unwrap();
            unit.tool("df", "return 1");
            let details = unit.install("new").unwrap().details;
            assert_eq!(details.len(), 3, "{details:?}");
            assert!(details[0].contains("NBTevo_Z99999X") && details[1].contains("Apple chip") && details[2].contains("space"));
        }

        #[test]
        fn without_room_the_wifi_files_are_left_out() {
            let unit = Unit::new("wifi");
            unit.free(1100);
            let big_wifi = zip_with("new", |n, mut d| {
                if WIFI.contains(&n) {
                    d.resize(200 * 1024, 7);
                }
                Some(d)
            }, &[]);
            let result = unit.run(Some(&big_wifi), NO_FAULT).unwrap();
            assert!(result.details[0].contains("USB Wi-Fi"), "{result:?}");
            let mut want = installed("new");
            WIFI.iter().for_each(|name| drop(want.remove(*name)));
            assert_eq!(unit.files(), want);
        }

        #[test]
        fn a_removal_puts_the_hotspot_back_and_leaves_nothing() {
            let unit = Unit::new("remove");
            let nothing = unit.run(None, NO_FAULT).unwrap();
            assert!(nothing.message.contains("not installed") && !nothing.requires_reboot);

            unit.install("new").unwrap();
            unit.put(&format!("{PLUGINS}/{HOTSPOT_COPY}"), "car");
            let result = unit.run(None, NO_FAULT).unwrap();
            assert!(result.verified && result.requires_reboot);
            assert_eq!(unit.calls(), "stop-all restore ");
            assert!(!unit.plugin("").exists());

            // The plugin of someone else stays, and so does the folder around it.
            unit.install("new").unwrap();
            unit.put(&format!("{PLUGINS}/Other/Other.manifest"), "other");
            unit.run(None, NO_FAULT).unwrap();
            assert_eq!(unit.files().into_keys().collect::<Vec<_>>(), [MARKER, "Other/Other.manifest"]);
        }

        #[test]
        fn nothing_is_removed_while_the_hotspot_has_other_settings() {
            let unit = Unit::new("hotspot");
            unit.install("new").unwrap();
            for name in [HOTSPOT_COPY, "NbtAad4/stuck"] {
                unit.put(&format!("{PLUGINS}/{name}"), "car");
            }
            let before = unit.files();
            let error = unit.run(None, NO_FAULT).unwrap_err();
            assert!(error.starts_with("Not removed: the car's own hotspot"), "{error}");
            assert_eq!(unit.files(), before);
        }

        #[test]
        fn a_folder_of_someone_else_is_not_removed() {
            let unit = Unit::new("foreign-remove");
            unit.put(&format!("{PLUGINS}/NbtAad4/NbtAad4.manifest"), "other");
            assert!(unit.run(None, NO_FAULT).unwrap().message.contains("not installed"));
            assert_eq!(unit.files().len(), 1);
        }
    }
}
