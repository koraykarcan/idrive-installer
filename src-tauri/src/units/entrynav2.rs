//! EntryNav2 (EntryEvo, Linux ARM) installer & uninstaller.
//!
//! Supports:
//! - `entrynav2_carplay`: oguzkarcan/EntryNav2-CarPlay
//! - `entrynav2_aa`: Jiraiya43/EntryNav2-Android-Auto
//!
//! Archive structure is validated locally before any SSH connection is opened.
//! After connecting, `probe_ssh_unit` verifies the target is an EntryNav2 head unit
//! before any files are staged or written.

use crate::core::archive::{extract_archive_from_path, ArchiveEntry};
use crate::core::logger::Logger;
use crate::core::ssh::{SshAuth, SshSession};
use crate::releases::catalog::UnitFamily;
use crate::units::entrynav2_job::{
    came_to_its_end, clear_stage, installed, new_stage, remote, run_job, upload_uninstaller, JobKind,
    BUSY, DRYRUN, STAGE,
};
use crate::units::own_work::Operation;
use crate::units::{
    complete_answer, parse_df_avail_kb, parse_df_root_kb, probe_ssh_unit, safe_segment, OperationResult,
    SshConnectionParams, ANSWER_END,
};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const LOG_SOURCE: &str = "entrynav2";

/// Head unit library search path used by both EntryNav2 upstream projects.
const ENTRYNAV2_LIBS: &str = "/usr/local/lib:/opt/hmi/lib:/usr/lib:/lib";

/// The unused space that `/` must have for every package.
const ROOT_MIN_KB: u64 = 32 * 1024;
/// ext4 keeps up to 4096 blocks of 4 KB for itself (Linux 3.10 and later). They count as unused, but not
/// even root can fill them: a completely full `/` still shows these 16 MB.
const EXT4_RESERVE_KB: u64 = 16 * 1024;
const ROOT_MARGIN_KB: u64 = 1024;

// EntryNav2-CarPlay (oguzkarcan/EntryNav2-CarPlay) remote paths & limits
const CARPLAY_BACKUP: &str = "/var/local/data/CarPlay/.install-backup";
const CARPLAY_PLUGIN: &str = "/opt/hmi/data/ro/Plugins/EntryCarPlay";

// EntryNav2-Android-Auto (Jiraiya43/EntryNav2-Android-Auto) remote paths & limits
const AA_DIR: &str = "/opt/aa";
const AA_PLUGIN: &str = "/opt/hmi/data/ro/Plugins/EntryAad";
const AA_DATA: &str = "/var/local/data/AA";
const AA_REQUIRED_BINARIES: [&str; 3] = [
    "opt/aa/entry-aad",
    "opt/aa/aa-supervisor",
    "opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so",
];

#[derive(Debug, Clone)]
struct ValidatedCarPlayArchive {
    /// All entries to stage under `/tmp/carplay-stage/<path>`.
    entries: Vec<ArchiveEntry>,
    /// Expected `(md5_hex, relative_path_on_car)` for every file that `install.sh` copies.
    expected_installed: Vec<(String, String)>,
}

/// The files under `deploy/` that `install.sh` copies, and where to. It copies the systemd unit only if the
/// head unit has the folder for it.
const CARPLAY_SERVICE: &str = "etc/systemd/system/entry-carplay.service";
const CARPLAY_SYSTEM_FILES: [(&str, &str); 2] = [
    ("deploy/entry-carplay.service", CARPLAY_SERVICE),
    (
        "deploy/99-ipod_entrycarplay-usbcfg.rules",
        "etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules",
    ),
];

#[derive(Debug, Clone)]
struct ValidatedAaArchive {
    /// Raw `MD5SUMS` content to stage at `/tmp/carplay-stage/MD5SUMS`.
    md5sums_bytes: Vec<u8>,
    /// Verified entries `(relative_path_on_car, data)` listed in `MD5SUMS`.
    files: Vec<(String, Vec<u8>)>,
    /// Expected `(md5_hex, relative_path_on_car)` parsed from `MD5SUMS`.
    expected_installed: Vec<(String, String)>,
}

/// Installs an EntryNav2 package (`entrynav2_carplay` or `entrynav2_aa`) over SSH.
pub async fn install_entrynav2(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    match package_id {
        "entrynav2_carplay" => install_carplay(operation, params, archive_path, logger).await,
        "entrynav2_aa" => install_aa(operation, params, archive_path, logger).await,
        other => Err(format!(
            "Unsupported EntryNav2 package '{other}'. Expected 'entrynav2_carplay' or 'entrynav2_aa'."
        )),
    }
}

/// Safely uninstalls an EntryNav2 package (`entrynav2_carplay` or `entrynav2_aa`) over SSH.
pub async fn uninstall_entrynav2(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    logger: &Logger,
) -> Result<OperationResult, String> {
    match package_id {
        "entrynav2_carplay" => uninstall_carplay(operation, params, logger).await,
        "entrynav2_aa" => uninstall_aa(operation, params, logger).await,
        other => Err(format!(
            "Unsupported EntryNav2 package '{other}'. Expected 'entrynav2_carplay' or 'entrynav2_aa'."
        )),
    }
}

// ---------------------------------------------------------------------------
// EntryNav2 Apple CarPlay (oguzkarcan/EntryNav2-CarPlay)
// ---------------------------------------------------------------------------

async fn install_carplay(
    operation: &Operation,
    params: &SshConnectionParams,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    logger.info(
        LOG_SOURCE,
        format!(
            "Validating EntryNav2 Apple CarPlay archive: {}",
            archive_path.display()
        ),
    );
    let path_owned = archive_path.to_path_buf();
    let validated = tokio::task::spawn_blocking(move || {
        let entries = extract_archive_from_path(&path_owned)?;
        validate_carplay_archive(entries)
    })
    .await
    .map_err(|e| format!("Archive validation task failed: {e}"))??;
    logger.success(
        LOG_SOURCE,
        format!(
            "Archive validated ({} staged files, {} target files)",
            validated.entries.len(),
            validated.expected_installed.len()
        ),
    );

    let (session, fp) = connect_and_probe_entrynav2(params, logger).await?;

    // Log head unit software version
    let sw = session
        .exec("head -n 1 /etc/version 2>/dev/null || uname -r", Duration::from_secs(10))
        .await?
        .stdout
        .trim()
        .to_string();
    logger.info(LOG_SOURCE, format!("Head unit software: {sw}"));

    let before = installed(&session).await?;
    if before.busy {
        return Err(BUSY.into());
    }
    // An interrupted installation can have all files, but nothing to remove them with: install again.
    if before.complete {
        let (same, all) = compare_carplay(&session, &validated.expected_installed).await?;
        if same == all {
            logger.success(
                LOG_SOURCE,
                "EntryNav2 Apple CarPlay is already installed with identical files.",
            );
            return Ok(OperationResult {
                success: true,
                message: "EntryNav2 Apple CarPlay is already installed with identical files."
                    .into(),
                verified: true,
                requires_reboot: false,
                host_key_fingerprint: Some(fp),
                details: vec![
                    format!("Software: {sw}"),
                    format!("Verified {same}/{all} files already match this release."),
                ],
            });
        }
    }
    if before.any {
        logger.info(
            LOG_SOURCE,
            "CarPlay is already on this head unit: updating. Settings and pairings stay.",
        );
    }

    let unpacked: usize = validated.entries.iter().map(|e| e.data.len()).sum();
    let stage = new_stage(operation, &session).await?;
    let staged = match check_carplay_space(&stage.space, unpacked as u64 / 1024 + 1) {
        Ok(()) => stage_carplay(&session, &validated, logger).await,
        Err(e) => Err(e),
    };
    let notes = match staged {
        Ok(notes) => notes,
        Err(e) => {
            clear_stage(&session).await;
            return Err(e);
        }
    };

    logger.info(
        LOG_SOURCE,
        "Installing. The head unit goes on by itself if the cable comes off; keep the ignition on.",
    );
    let session = run_job(session, &SshAuth::from(params), stage, JobKind::Install, logger).await?;

    // The job has compared every file already. This reads them back once more, from the outside.
    let (same, all) = compare_carplay(&session, &validated.expected_installed).await?;
    if same != all {
        return Err(format!(
            "Post-install verification failed: only {same} of {all} files matched expected MD5 on flash. Do not restart the head unit; install again."
        ));
    }

    let mut details = vec![
        format!("Software: {sw}"),
        format!("Verified {same}/{all} installed files on flash."),
        format!("Backup created at {CARPLAY_BACKUP}"),
        "Reboot the head unit, pair iPhone via Bluetooth for audio, then open iDrive > Media > Apple CarPlay.".into(),
    ];
    if before.any {
        details.push("Updated over the installed version. Settings and pairings were kept.".into());
    }
    for n in notes {
        details.push(format!("Compatibility note: {n}"));
    }

    logger.success(
        LOG_SOURCE,
        "EntryNav2 Apple CarPlay installed and verified. Reboot the head unit to activate.",
    );

    Ok(OperationResult {
        success: true,
        message: "EntryNav2 Apple CarPlay installed and verified. Reboot required.".into(),
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: Some(fp),
        details,
    })
}

/// The unused space that `/` must have to write `files_kb` of files.
fn root_need_kb(files_kb: u64) -> u64 {
    ROOT_MIN_KB.max(files_kb + EXT4_RESERVE_KB + ROOT_MARGIN_KB)
}

/// Reads the output of `stage.sh`. /tmp holds the package and a copy of the installed version for the way
/// back. iDrive can keep the old plugin open, so removing it may free nothing on /: the space that is free
/// now must hold the new version, and after a failure the old one in its place. The space reserved for root
/// counts only on /: the services of the unit write to the others.
fn check_carplay_space(out: &str, unpacked_kb: u64) -> Result<(), String> {
    let section = |name: &str| {
        out.split("@@")
            .find_map(|part| part.strip_prefix(name)?.strip_prefix('\n'))
            .unwrap_or("")
    };
    let sum_kb = |name: &str| -> u64 {
        section(name)
            .lines()
            .filter_map(|l| l.split_whitespace().next()?.parse::<u64>().ok())
            .sum()
    };
    let (used_kb, backup_kb) = (sum_kb("used"), sum_kb("backup"));
    for (path, free_kb, need_kb) in [
        ("/tmp", parse_df_avail_kb(section("tmp")), unpacked_kb + used_kb + backup_kb + 2048),
        ("/", parse_df_root_kb(section("root")), root_need_kb(unpacked_kb.max(used_kb))),
        ("/var/local/data", parse_df_avail_kb(section("data")), backup_kb + 1024),
    ] {
        match free_kb {
            Some(kb) if kb < need_kb => {
                return Err(format!(
                    "Not enough free space on {path}: {} MB available, {} MB required. Nothing was written.",
                    kb / 1024,
                    need_kb.div_ceil(1024)
                ))
            }
            None if path == "/" => {
                return Err("Could not determine free space on /. Nothing was written.".into())
            }
            _ => {}
        }
    }
    Ok(())
}

/// Uploads the package to /tmp and lets it check the head unit. Changes nothing on the unit.
async fn stage_carplay(
    session: &SshSession,
    validated: &ValidatedCarPlayArchive,
    logger: &Logger,
) -> Result<Vec<String>, String> {
    logger.info(
        LOG_SOURCE,
        format!(
            "Staging {} files into {STAGE} (verified via POSIX cksum)...",
            validated.entries.len()
        ),
    );
    upload_uninstaller(session).await?;
    for entry in &validated.entries {
        let remote_path = format!("{STAGE}/{}", entry.path);
        let executable = is_carplay_executable(&entry.path);
        session
            .upload_verified(&remote_path, &entry.data, executable)
            .await?;
    }
    logger.success(
        LOG_SOURCE,
        format!("All {} files staged and cksum-verified.", validated.entries.len()),
    );

    // Run upstream compatibility check (read-only)
    logger.info(
        LOG_SOURCE,
        "Running carplayd --compat compatibility check on head unit (up to 60s)...",
    );
    let compat_cmd = format!(
        "cd /tmp/ && LD_LIBRARY_PATH={ENTRYNAV2_LIBS} XDG_RUNTIME_DIR=/run/system/0 WAYLAND_DISPLAY=wayland-0 HOME=/tmp/ \
         busybox timeout -t 60 '{STAGE}/install-root/opt/carplay/carplayd' --compat"
    );
    let (compat_out, exit_code) = run_compat(session, &compat_cmd).await?;
    let notes = parse_carplay_compat_verdict(&compat_out)?;
    check_compat_exit(exit_code, false)?;
    for n in &notes {
        logger.warn(LOG_SOURCE, format!("Compatibility warning: {n}"));
    }
    logger.success(LOG_SOURCE, "Compatibility check passed.");

    rehearse_carplay(session, JobKind::Install, logger).await?;
    Ok(notes)
}

/// Runs a compatibility check on the unit and returns its output and exit code. The shell there prints the
/// code, because SSH reports none for a program that was killed or a connection that broke.
async fn run_compat(session: &SshSession, command: &str) -> Result<(String, Option<i32>), String> {
    let out = session
        .exec(&format!("{command}; R=$?; echo; echo EN_EXIT=$R"), Duration::from_secs(90))
        .await?;
    let exit_code = out
        .stdout
        .lines()
        .find_map(|l| l.trim().strip_prefix("EN_EXIT=")?.parse().ok());
    Ok((format!("{}\n{}", out.stdout, out.stderr), exit_code))
}

/// A crash or a timeout can come after the first lines of a good result. `usb_only`: a check that found
/// wireless to be blocked may say so with its exit code too. From 124 on it never means that: these are the
/// codes for a timeout, a program that could not start and one that was killed (BusyBox `timeout` lets the
/// program end by SIGTERM, which gives 143).
fn check_compat_exit(exit_code: Option<i32>, usb_only: bool) -> Result<(), String> {
    match exit_code {
        Some(0) => Ok(()),
        Some(1..=123) if usb_only => Ok(()),
        _ => Err(format!(
            "Head unit compatibility check did not finish (exit {}). Nothing was installed. Reboot the head unit and try again.",
            exit_code.map_or("unknown".to_string(), |c| c.to_string())
        )),
    }
}

async fn rehearse_carplay(session: &SshSession, kind: JobKind, logger: &Logger) -> Result<(), String> {
    logger.info(LOG_SOURCE, "Running the upstream scripts as a dry run...");
    let dry = session
        .exec(&remote(DRYRUN, &kind.vars()), Duration::from_secs(90))
        .await?;
    if dry.exit_code != 0 {
        return Err(format!(
            "Dry run failed (exit {}): {}. Nothing was changed.",
            dry.exit_code,
            last_non_empty_lines(&format!("{}\n{}", dry.stdout, dry.stderr), 3)
        ));
    }
    if !came_to_its_end(&dry) {
        return Err("Dry run failed (exit 0): the head unit did not report its end. Nothing was changed.".into());
    }
    logger.success(LOG_SOURCE, "Dry run passed.");
    Ok(())
}

async fn uninstall_carplay(
    operation: &Operation,
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let (session, fp) = connect_and_probe_entrynav2(params, logger).await?;

    let before = installed(&session).await?;
    if before.busy {
        return Err(BUSY.into());
    }
    if !before.any {
        logger.info(
            LOG_SOURCE,
            "EntryNav2 Apple CarPlay is not installed; nothing to remove.",
        );
        return Ok(OperationResult {
            success: true,
            message: "EntryNav2 Apple CarPlay is not installed; nothing to remove.".into(),
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: Some(fp),
            details: vec![format!("Found neither {CARPLAY_PLUGIN} nor {CARPLAY_BACKUP}/manifest.txt")],
        });
    }

    let stage = new_stage(operation, &session).await?;
    let ready = match upload_uninstaller(&session).await {
        Ok(()) => rehearse_carplay(&session, JobKind::Uninstall, logger).await,
        Err(e) => Err(e),
    };
    if let Err(e) = ready {
        clear_stage(&session).await;
        return Err(e);
    }

    logger.info(
        LOG_SOURCE,
        "Removing EntryNav2 Apple CarPlay and restoring backed-up files...",
    );
    let session = run_job(session, &SshAuth::from(params), stage, JobKind::Uninstall, logger).await?;
    let left = session
        .exec(
            "test -e /opt/carplay/carplayd && echo CP_LEFT; echo CP_CHECKED",
            Duration::from_secs(10),
        )
        .await?;
    if left.stdout.contains("CP_LEFT") || !left.stdout.contains("CP_CHECKED") {
        return Err("Could not remove EntryNav2 Apple CarPlay. Restart the head unit and try again.".into());
    }

    logger.success(
        LOG_SOURCE,
        "EntryNav2 Apple CarPlay uninstalled and original files restored. Reboot required.",
    );

    Ok(OperationResult {
        success: true,
        message: "EntryNav2 Apple CarPlay uninstalled. Reboot the head unit now.".into(),
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: Some(fp),
        details: vec![
            "Removed /opt/carplay and EntryCarPlay plugin.".into(),
            "Restored all backed-up system files.".into(),
            "Removed the CarPlay pairings.".into(),
        ],
    })
}

// ---------------------------------------------------------------------------
// EntryNav2 Android Auto (Jiraiya43/EntryNav2-Android-Auto)
// ---------------------------------------------------------------------------

async fn install_aa(
    operation: &Operation,
    params: &SshConnectionParams,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    logger.info(
        LOG_SOURCE,
        format!(
            "Validating EntryNav2 Android Auto archive: {}",
            archive_path.display()
        ),
    );
    let path_owned = archive_path.to_path_buf();
    let validated = tokio::task::spawn_blocking(move || {
        let entries = extract_archive_from_path(&path_owned)?;
        validate_aa_archive(entries)
    })
    .await
    .map_err(|e| format!("Archive validation task failed: {e}"))??;
    logger.success(
        LOG_SOURCE,
        format!(
            "Archive validated ({} files verified against MD5SUMS)",
            validated.expected_installed.len()
        ),
    );

    let (session, fp) = connect_and_probe_entrynav2(params, logger).await?;

    let sw = session
        .exec("head -n 1 /etc/version 2>/dev/null || uname -r", Duration::from_secs(10))
        .await?
        .stdout
        .trim()
        .to_string();
    logger.info(LOG_SOURCE, format!("Head unit software: {sw}"));

    // What a running job has not finished says nothing about the unit.
    if installed(&session).await?.busy {
        return Err(BUSY.into());
    }
    if aa_is_running(&session).await? {
        return Err(
            "Android Auto is currently running. On iDrive choose Media > Android Auto > Stop Android Auto, then try again."
                .into(),
        );
    }

    let unpacked: usize = validated.files.iter().map(|(_, data)| data.len()).sum();
    let need_kb = root_need_kb(unpacked as u64 / 1024 + 1);
    let free_kb = check_root_free_space_kb(&session, need_kb).await?;
    logger.info(
        LOG_SOURCE,
        format!("Free space on /: {} MB (minimum {} MB)", free_kb / 1024, need_kb.div_ceil(1024)),
    );

    let stage = new_stage(operation, &session).await?;
    let (notes, usb_only) = match stage_aa(&session, &validated, logger).await {
        Ok(checked) => checked,
        Err(e) => {
            clear_stage(&session).await;
            return Err(e);
        }
    };

    logger.info(
        LOG_SOURCE,
        format!("Copying files to {AA_DIR} and {AA_PLUGIN}. The head unit goes on by itself if the cable comes off; keep the ignition on."),
    );
    let session = run_job(session, &SshAuth::from(params), stage, JobKind::AaInstall, logger).await?;

    // Read back from flash
    let on_car = read_remote_md5s(&session, &validated.expected_installed).await?;
    let same = count_matching_md5s(&validated.expected_installed, &on_car);
    if same != validated.expected_installed.len() {
        return Err(format!(
            "Post-install verification failed: {same} of {} files matched MD5SUMS on flash. Restart the head unit and retry.",
            validated.expected_installed.len()
        ));
    }
    logger.success(
        LOG_SOURCE,
        format!("Verified {same}/{} files on flash.", validated.expected_installed.len()),
    );

    let mut details = vec![
        format!("Software: {sw}"),
        format!(
            "Verified {}/{} installed files on flash via md5sum.",
            validated.expected_installed.len(),
            validated.expected_installed.len()
        ),
        format!("Installed into {AA_DIR} and {AA_PLUGIN}"),
        "After reboot: iDrive > Media > Android Auto > Start Android Auto. Pair the phone by Bluetooth after that, not before.".into(),
    ];
    if usb_only {
        details.push(
            "USB-only mode: wireless is not supported on this car. Enable 'USB cable instead of wireless' in the iDrive Android Auto menu before starting."
                .into(),
        );
    }
    for n in notes {
        details.push(format!("Compatibility note: {n}"));
    }

    logger.success(
        LOG_SOURCE,
        "EntryNav2 Android Auto installed and verified. Reboot the head unit to activate.",
    );

    Ok(OperationResult {
        success: true,
        message: "EntryNav2 Android Auto installed and verified. Reboot required.".into(),
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: Some(fp),
        details,
    })
}

/// Uploads the package to /tmp and checks it and the head unit. Changes nothing on the unit.
async fn stage_aa(
    session: &SshSession,
    validated: &ValidatedAaArchive,
    logger: &Logger,
) -> Result<(Vec<String>, bool), String> {
    logger.info(
        LOG_SOURCE,
        format!(
            "Staging {} files + MD5SUMS into {STAGE} (verified via POSIX cksum)...",
            validated.files.len()
        ),
    );
    session
        .upload_verified(&format!("{STAGE}/MD5SUMS"), &validated.md5sums_bytes, false)
        .await?;
    for (rel_path, data) in &validated.files {
        let remote_path = format!("{STAGE}/{rel_path}");
        let executable = is_aa_executable(rel_path);
        session.upload_verified(&remote_path, data, executable).await?;
    }

    // Verify staged files against MD5SUMS on the head unit
    let md5_stage = session
        .exec(
            &format!("cd '{STAGE}' && md5sum -c MD5SUMS"),
            Duration::from_secs(30),
        )
        .await?;
    let stage_oks = count_md5sum_c_oks(&md5_stage.stdout);
    if md5_stage.exit_code != 0 || stage_oks != validated.expected_installed.len() {
        return Err(format!(
            "Staged MD5SUMS check failed on head unit ({stage_oks} of {} files OK).",
            validated.expected_installed.len()
        ));
    }
    logger.success(
        LOG_SOURCE,
        format!("Staged {stage_oks}/{} files verified on head unit.", validated.expected_installed.len()),
    );

    logger.info(LOG_SOURCE, "Checking ARM dynamic loader libraries and symbols...");
    check_loader(session).await?;
    logger.success(LOG_SOURCE, "Dynamic loader library and symbol check passed.");

    // Upstream compatibility check (read-only rehearsal)
    logger.info(
        LOG_SOURCE,
        "Running aa-supervisor --compat compatibility check on head unit (up to 60s)...",
    );
    let compat_cmd = format!(
        "cd '{STAGE}' && LD_LIBRARY_PATH={ENTRYNAV2_LIBS} XDG_RUNTIME_DIR=/run/system/0 WAYLAND_DISPLAY=wayland-0 HOME=/tmp/ \
         busybox timeout -t 60 ./opt/aa/aa-supervisor --compat"
    );
    let (compat_out, exit_code) = run_compat(session, &compat_cmd).await?;
    let (notes, usb_only) = parse_aa_compat_verdict(&compat_out)?;
    check_compat_exit(exit_code, usb_only)?;
    for n in &notes {
        logger.warn(LOG_SOURCE, format!("Compatibility note: {n}"));
    }
    logger.success(LOG_SOURCE, "Compatibility check passed.");

    // Re-check service is not running before the copy
    if aa_is_running(session).await? {
        return Err(
            "Android Auto started while preparing installation. Stop Android Auto in iDrive and retry."
                .into(),
        );
    }

    Ok((notes, usb_only))
}

/// Says whether something is at one of the places of Android Auto. A link counts too, also one that leads
/// nowhere, which `test -e` alone does not see: the installation refuses it, so the removal has to take it
/// away.
fn aa_is_there() -> String {
    format!(
        "for f in '{AA_DIR}' '{AA_PLUGIN}'; do if test -e \"$f\" || test -L \"$f\"; then echo EN_HAS; fi; done; echo EN_CHECKED"
    )
}

async fn uninstall_aa(
    operation: &Operation,
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let (session, fp) = connect_and_probe_entrynav2(params, logger).await?;

    if installed(&session).await?.busy {
        return Err(BUSY.into());
    }
    let has = session.exec(&aa_is_there(), Duration::from_secs(10)).await?;
    if !has.stdout.contains("EN_CHECKED") {
        return Err("The head unit did not say what is installed. Nothing was changed.".into());
    }
    if !has.stdout.contains("EN_HAS") {
        logger.info(
            LOG_SOURCE,
            "EntryNav2 Android Auto is not installed; nothing to remove.",
        );
        return Ok(OperationResult {
            success: true,
            message: "EntryNav2 Android Auto is not installed; nothing to remove.".into(),
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: Some(fp),
            details: vec![format!("Neither {AA_DIR} nor {AA_PLUGIN} exists on the head unit.")],
        });
    }

    if aa_is_running(&session).await? {
        return Err(
            "Android Auto is currently running. On iDrive choose Media > Android Auto > Stop Android Auto, then try again."
                .into(),
        );
    }

    logger.info(
        LOG_SOURCE,
        format!("Removing {AA_DIR}, {AA_PLUGIN}, and {AA_DATA}..."),
    );
    let stage = new_stage(operation, &session).await?;
    let session = run_job(session, &SshAuth::from(params), stage, JobKind::AaUninstall, logger).await?;

    let left = session.exec(&aa_is_there(), Duration::from_secs(10)).await?;
    if left.stdout.contains("EN_HAS") || !left.stdout.contains("EN_CHECKED") {
        return Err(
            "Could not completely remove EntryNav2 Android Auto. Restart the head unit and try again."
                .into(),
        );
    }

    logger.success(
        LOG_SOURCE,
        "EntryNav2 Android Auto removed and verified. Reboot the head unit now.",
    );

    Ok(OperationResult {
        success: true,
        message: "EntryNav2 Android Auto uninstalled. Reboot the head unit now.".into(),
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: Some(fp),
        details: vec![
            format!("Removed {AA_DIR}"),
            format!("Removed {AA_PLUGIN}"),
            format!("Removed settings/logs in {AA_DATA}"),
        ],
    })
}

/// Asks the dynamic loader for missing libraries and symbols. It does not run the programs. No output means
/// that nothing is missing, so the answer must be complete.
async fn check_loader(session: &SshSession) -> Result<(), String> {
    let command = format!(
        "cd '{STAGE}' || exit 1; for f in opt/aa/entry-aad opt/aa/aa-supervisor opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so; do \
         LD_TRACE_LOADED_OBJECTS=1 LD_WARN=yes LD_BIND_NOW=yes LD_LIBRARY_PATH={ENTRYNAV2_LIBS} /lib/ld-linux-armhf.so.3 ./$f 2>&1 | \
         grep -E 'not found|undefined symbol|not defined in file'; done; echo {ANSWER_END}"
    );
    let out = complete_answer(session.exec(&command, Duration::from_secs(30)).await?)?.stdout;
    let missing = out.trim_end().trim_end_matches(ANSWER_END).trim();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!("This head unit lacks required libraries/symbols; nothing was installed:\n{missing}"))
}

async fn aa_is_running(session: &SshSession) -> Result<bool, String> {
    let command =
        format!("pidof entry-aad aa-supervisor >/dev/null 2>&1 && echo EN_RUNNING; echo {ANSWER_END}");
    let out = complete_answer(session.exec(&command, Duration::from_secs(10)).await?)?;
    Ok(out.stdout.contains("EN_RUNNING"))
}

// ---------------------------------------------------------------------------
// Shared SSH connection, unit probing & system checks
// ---------------------------------------------------------------------------

async fn connect_and_probe_entrynav2(
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<(SshSession, String), String> {
    logger.info(
        LOG_SOURCE,
        format!(
            "Connecting via SSH to {}@{}:{}...",
            params.user, params.host, params.port
        ),
    );
    let auth = SshAuth::from(params);
    let session = SshSession::connect(&auth).await?;
    let fp = session.host_key_fingerprint.clone();
    logger.info(LOG_SOURCE, format!("SSH connected (host key: {fp}). Probing unit..."));

    let probe = probe_ssh_unit(&session, UnitFamily::Entrynav2).await?;
    if !probe.matches_expected {
        let msg = format!(
            "Refused: connected unit is {:?} ({}), expected EntryNav2. No changes were made.",
            probe.detected_unit, probe.os_info
        );
        logger.error(LOG_SOURCE, &msg);
        return Err(msg);
    }

    logger.success(
        LOG_SOURCE,
        format!("Verified EntryNav2 head unit ({}, arch {}).", probe.os_info, probe.arch),
    );
    Ok((session, fp))
}

async fn check_root_free_space_kb(session: &SshSession, min_kb: u64) -> Result<u64, String> {
    let df = session.exec("df -k /", Duration::from_secs(15)).await?;
    match parse_df_root_kb(&df.stdout) {
        Some(kb) if kb < min_kb => Err(format!(
            "Not enough free space on /: {} MB available, {} MB required. Nothing was written.",
            kb / 1024,
            min_kb.div_ceil(1024)
        )),
        Some(kb) => Ok(kb),
        None => Err("Could not determine free space on /. Nothing was written.".into()),
    }
}

async fn read_remote_md5s(
    session: &SshSession,
    expected: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    let paths = expected
        .iter()
        .map(|(_, p)| format!("'/{p}'"))
        .collect::<Vec<_>>()
        .join(" ");
    let out = session
        .exec(
            &format!("for f in {paths}; do test -f \"$f\" && md5sum \"$f\"; done"),
            Duration::from_secs(30),
        )
        .await?;
    let sums = out
        .stdout
        .lines()
        .filter_map(|l| {
            let (sum, path) = parse_md5_line(l)?;
            (sum.len() == 32 && sum.bytes().all(|b| b.is_ascii_hexdigit())).then(|| {
                (
                    sum.to_ascii_lowercase(),
                    path.trim_start_matches('/').to_string(),
                )
            })
        })
        .collect();
    Ok(sums)
}

/// Compares the head unit with the package: how many files are the same, and how many there should be.
async fn compare_carplay(
    session: &SshSession,
    expected: &[(String, String)],
) -> Result<(usize, usize), String> {
    let folder = session
        .exec("test -d /etc/systemd/system || echo EN_NO_SYSTEMD", Duration::from_secs(10))
        .await?;
    let mut expected = expected.to_vec();
    if folder.stdout.contains("EN_NO_SYSTEMD") {
        expected.retain(|(_, path)| path != CARPLAY_SERVICE);
    }
    let on_car = read_remote_md5s(session, &expected).await?;
    Ok((count_matching_md5s(&expected, &on_car), expected.len()))
}

fn count_matching_md5s(expected: &[(String, String)], on_car: &[(String, String)]) -> usize {
    let on_car_map: HashMap<&str, &str> = on_car
        .iter()
        .map(|(sum, path)| (path.as_str(), sum.as_str()))
        .collect();
    expected
        .iter()
        .filter(|(s, p)| on_car_map.get(p.as_str()) == Some(&s.as_str()))
        .count()
}

fn count_md5sum_c_oks(output: &str) -> usize {
    output
        .lines()
        .filter(|l| l.trim_end().ends_with(": OK"))
        .count()
}

fn last_non_empty_lines(text: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(max_lines)..].join(" | ")
}

// ---------------------------------------------------------------------------
// Archive loading & validation (local, pre-connect)
// ---------------------------------------------------------------------------

fn has_safe_segments(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(safe_segment)
}

fn is_carplay_executable(path: &str) -> bool {
    path.ends_with(".sh")
        || path.ends_with(".so")
        || path == "install-root/opt/carplay/carplayd"
        || path == "install-root/opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay"
}

fn is_aa_executable(rel_path: &str) -> bool {
    AA_REQUIRED_BINARIES.contains(&rel_path) || rel_path.ends_with(".so")
}

fn validate_carplay_archive(entries: Vec<ArchiveEntry>) -> Result<ValidatedCarPlayArchive, String> {
    if entries.is_empty() {
        return Err("Archive is empty.".into());
    }

    let mut expected_installed = Vec::new();
    let mut staged = Vec::with_capacity(entries.len());

    for entry in entries {
        let inside =
            entry.path.starts_with("install-root/") || entry.path.starts_with("deploy/");
        if !inside || !has_safe_segments(&entry.path) {
            return Err(format!(
                "Refused, nothing sent: unexpected or unsafe file in EntryNav2-CarPlay archive: {}",
                entry.path
            ));
        }
        let on_car = entry.path.strip_prefix("install-root/").or_else(|| {
            CARPLAY_SYSTEM_FILES.iter().find(|(file, _)| *file == entry.path).map(|(_, target)| *target)
        });
        if let Some(rel) = on_car {
            let digest = format!("{:x}", md5::compute(&entry.data));
            expected_installed.push((digest, rel.to_string()));
        }
        staged.push(entry);
    }

    for required in [
        "deploy/install.sh",
        "deploy/uninstall.sh",
        "install-root/opt/carplay/carplayd",
    ] {
        if !staged.iter().any(|e| e.path == required) {
            return Err(format!(
                "Invalid EntryNav2-CarPlay archive: required file '{required}' is missing."
            ));
        }
    }

    expected_installed.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(ValidatedCarPlayArchive {
        entries: staged,
        expected_installed,
    })
}

fn validate_aa_archive(entries: Vec<ArchiveEntry>) -> Result<ValidatedAaArchive, String> {
    if entries.is_empty() {
        return Err("Archive is empty.".into());
    }

    // Locate MD5SUMS (either at archive root or inside a single top-level directory such as
    // `entrynav2-android-auto-1.1.0/MD5SUMS`).
    let root_prefix = entries
        .iter()
        .find(|e| {
            e.path == "MD5SUMS"
                || (e.path.ends_with("/MD5SUMS") && e.path.matches('/').count() == 1)
        })
        .ok_or_else(|| {
            "Invalid EntryNav2-Android-Auto archive: missing MD5SUMS manifest.".to_string()
        })?
        .path
        .strip_suffix("MD5SUMS")
        .unwrap_or("")
        .to_string();

    // Every entry in the archive must live under root_prefix and have safe path segments.
    let mut by_rel: HashMap<String, Vec<u8>> = HashMap::with_capacity(entries.len());
    for entry in entries {
        if !has_safe_segments(&entry.path) {
            return Err(format!(
                "Refused, nothing sent: unsafe filename in EntryNav2-Android-Auto archive: {}",
                entry.path
            ));
        }
        let rel = if root_prefix.is_empty() {
            entry.path
        } else {
            entry
                .path
                .strip_prefix(&root_prefix)
                .ok_or_else(|| {
                    format!(
                        "Refused, nothing sent: '{}' is outside archive root '{}'",
                        entry.path, root_prefix
                    )
                })?
                .to_string()
        };
        by_rel.insert(rel, entry.data);
    }

    let md5sums_bytes = by_rel.remove("MD5SUMS").ok_or_else(|| {
        "Invalid EntryNav2-Android-Auto archive: missing MD5SUMS manifest.".to_string()
    })?;
    let md5_text = String::from_utf8_lossy(&md5sums_bytes);
    let expected_installed = parse_aa_md5sums(&md5_text)?;

    for req in AA_REQUIRED_BINARIES {
        if !expected_installed.iter().any(|(_, p)| p == req) {
            return Err(format!(
                "Invalid EntryNav2-Android-Auto archive: required binary '{req}' is missing from MD5SUMS."
            ));
        }
    }

    let mut files = Vec::with_capacity(expected_installed.len());
    for (want_md5, rel_path) in &expected_installed {
        let data = by_rel.remove(rel_path).ok_or_else(|| {
            format!(
                "Invalid EntryNav2-Android-Auto archive: file '{rel_path}' listed in MD5SUMS is missing."
            )
        })?;
        let actual_md5 = format!("{:x}", md5::compute(&data));
        if &actual_md5 != want_md5 {
            return Err(format!(
                "Invalid EntryNav2-Android-Auto archive: MD5 mismatch for '{rel_path}' (expected {want_md5}, got {actual_md5})."
            ));
        }
        files.push((rel_path.clone(), data));
    }

    Ok(ValidatedAaArchive {
        md5sums_bytes,
        files,
        expected_installed,
    })
}

/// Parses `"<32-hex>  <path>"` or `"<32-hex> *<path>"` lines.
fn parse_md5_line(line: &str) -> Option<(&str, &str)> {
    let (sum, rest) = line.split_once(' ')?;
    let path = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('*'))?;
    Some((sum, path))
}

fn parse_aa_md5sums(md5sums: &str) -> Result<Vec<(String, String)>, String> {
    let aa_prefix = format!("{}/", &AA_DIR[1..]);
    let plugin_prefix = format!("{}/", &AA_PLUGIN[1..]);
    let mut list = Vec::new();
    for line in md5sums.lines().filter(|l| !l.trim().is_empty()) {
        let (sum, path) = parse_md5_line(line)
            .ok_or_else(|| "Invalid EntryNav2-Android-Auto archive: malformed MD5SUMS line.".to_string())?;
        let inside = path.starts_with(&aa_prefix) || path.starts_with(&plugin_prefix);
        if sum.len() != 32
            || !sum.bytes().all(|b| b.is_ascii_hexdigit())
            || !inside
            || !has_safe_segments(path)
        {
            return Err(format!(
                "Refused, nothing sent: MD5SUMS references an unexpected or unsafe path ({path})."
            ));
        }
        list.push((sum.to_ascii_lowercase(), path.to_string()));
    }
    if list.is_empty() {
        return Err("Invalid EntryNav2-Android-Auto archive: MD5SUMS is empty.".into());
    }
    Ok(list)
}

// ---------------------------------------------------------------------------
// Compatibility output & df parsers
// ---------------------------------------------------------------------------

fn parse_carplay_compat_verdict(out: &str) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let mut blocks = Vec::new();
    let mut any = false;

    for line in out.lines().map(str::trim) {
        let Some(rest) = line.strip_prefix('@') else {
            continue;
        };
        any = true;
        let mut it = rest.splitn(3, '|');
        let level = it.next().unwrap_or("");
        let point = it.next().unwrap_or("");
        let detail = it.next().unwrap_or("");
        let text = if detail.is_empty() {
            point.to_string()
        } else {
            format!("{point}: {detail}")
        };
        match level {
            "block" => blocks.push(text),
            "warn" => notes.push(text),
            _ => {}
        }
    }

    if !any {
        return Err(
            "Head unit compatibility check gave no response. Nothing was installed. Reboot the head unit and try again."
                .into(),
        );
    }
    if !blocks.is_empty() {
        return Err(format!(
            "Head unit compatibility check blocked installation ({}). Nothing was installed.",
            blocks.join("; ")
        ));
    }
    Ok(notes)
}

fn parse_aa_compat_verdict(out: &str) -> Result<(Vec<String>, bool), String> {
    let mut notes = Vec::new();
    let mut blocks = Vec::new();
    let mut usb_only = false;
    let mut any = false;

    for line in out.lines().map(str::trim) {
        let Some(rest) = line.strip_prefix('@') else {
            continue;
        };
        any = true;
        let mut it = rest.splitn(3, '|');
        let level = it.next().unwrap_or("");
        let point = it.next().unwrap_or("");
        let detail = it.next().unwrap_or("");
        let text = if detail.is_empty() {
            point.to_string()
        } else {
            format!("{point}: {detail}")
        };
        match level {
            "block"
                if ["alps", "uuid", "spp"].contains(&point)
                    && detail.contains("wireless only") =>
            {
                usb_only = true;
                notes.push(format!("wireless unavailable ({text})"));
            }
            "block" => blocks.push(text),
            "warn" => notes.push(text),
            _ => {}
        }
    }

    if !any {
        return Err(
            "Head unit compatibility check gave no response. Nothing was installed. Reboot the head unit and try again."
                .into(),
        );
    }
    if !blocks.is_empty() {
        return Err(format!(
            "Head unit compatibility check blocked installation ({}). Nothing was installed.",
            blocks.join("; ")
        ));
    }
    Ok((notes, usb_only))
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::archive::extract_archive_by_name;
    use crate::core::ssh::fake::{block_on, connect, done, listen};
    use crate::units::own_work::{with_own_work, OwnWork};
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    const CARPLAY_TEST_FILES: [&str; 8] = [
        "opt/carplay/carplayd",
        "opt/carplay/THIRD_PARTY_NOTICES.md",
        "opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay",
        "opt/hmi/data/ro/Plugins/EntryCarPlay/libEntryCarPlay.so",
        "opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay_ALL_Images.zip",
        "opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay_ALL_Texts.zip",
        "opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay.xml",
        "opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay.manifest",
    ];

    const AA_TEST_FILES: [&str; 7] = [
        "opt/aa/aa-supervisor",
        "opt/aa/entry-aad",
        "opt/hmi/data/ro/Plugins/EntryAad/EntryAad.manifest",
        "opt/hmi/data/ro/Plugins/EntryAad/EntryAad.xml",
        "opt/hmi/data/ro/Plugins/EntryAad/EntryAad_ALL_Images.zip",
        "opt/hmi/data/ro/Plugins/EntryAad/EntryAad_ALL_Texts.zip",
        "opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so",
    ];

    fn make_tar_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, *path, *data).unwrap();
        }
        builder.into_inner().unwrap()
    }

    fn make_tar_gz_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
        let tar_bytes = make_tar_bytes(files);
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&tar_bytes).unwrap();
        enc.finish().unwrap()
    }

    fn build_carplay_entries(extra: &[(&str, &[u8])]) -> Vec<ArchiveEntry> {
        let mut files: Vec<(String, Vec<u8>)> = CARPLAY_TEST_FILES
            .iter()
            .map(|p| (format!("install-root/{p}"), p.as_bytes().to_vec()))
            .collect();
        files.push(("deploy/install.sh".into(), b"#!/bin/sh\n".to_vec()));
        files.push(("deploy/uninstall.sh".into(), b"#!/bin/sh\n".to_vec()));
        for (p, d) in extra {
            files.push(((*p).to_string(), d.to_vec()));
        }
        let refs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(p, d)| (p.as_str(), d.as_slice()))
            .collect();
        let gz = make_tar_gz_bytes(&refs);
        extract_archive_by_name("entrynav2-carplay-v0.4.3-armhf.tar.gz", &gz).unwrap()
    }

    fn build_aa_entries(root_dir: &str, extra: &[(&str, &[u8])]) -> Vec<ArchiveEntry> {
        let mut sums = String::new();
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for rel in AA_TEST_FILES {
            let data = format!("payload:{rel}").into_bytes();
            let digest = format!("{:x}", md5::compute(&data));
            sums.push_str(&format!("{digest}  {rel}\n"));
            let full = if root_dir.is_empty() {
                rel.to_string()
            } else {
                format!("{root_dir}/{rel}")
            };
            files.push((full, data));
        }
        let md5_path = if root_dir.is_empty() {
            "MD5SUMS".to_string()
        } else {
            format!("{root_dir}/MD5SUMS")
        };
        files.push((md5_path, sums.into_bytes()));
        for (p, d) in extra {
            files.push(((*p).to_string(), d.to_vec()));
        }
        let refs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(p, d)| (p.as_str(), d.as_slice()))
            .collect();
        let tar_bytes = make_tar_bytes(&refs);
        extract_archive_by_name("entrynav2-android-auto-1.1.0-armhf.tar", &tar_bytes).unwrap()
    }

    #[test]
    fn validates_valid_carplay_archive() {
        let entries = build_carplay_entries(&[]);
        let validated = validate_carplay_archive(entries).unwrap();
        assert_eq!(validated.expected_installed.len(), 8);
        assert!(validated
            .expected_installed
            .iter()
            .any(|(sum, p)| p == "opt/carplay/carplayd"
                && *sum == format!("{:x}", md5::compute("opt/carplay/carplayd"))));
    }

    #[test]
    fn the_udev_rule_and_the_service_are_checked_if_the_release_and_the_unit_have_them() {
        let service = ("deploy/entry-carplay.service", b"service".as_slice());
        let rule = ("deploy/99-ipod_entrycarplay-usbcfg.rules", b"rule".as_slice());
        let compare = |extra: &[(&str, &[u8])], systemd: bool, wrong: &'static str| {
            let expected = validate_carplay_archive(build_carplay_entries(extra)).unwrap().expected_installed;
            let on_car: String = expected
                .iter()
                .filter(|(_, path)| systemd || !path.starts_with("etc/systemd"))
                .map(|(sum, path)| format!("{}  /{path}\n", if path == wrong { "0".repeat(32) } else { sum.clone() }))
                .collect();
            block_on(async {
                let (session, _) = connect(move |command| match command {
                    c if c.starts_with("test -d /etc/systemd/system") => {
                        done(0, if systemd { "" } else { "EN_NO_SYSTEMD\n" })
                    }
                    _ => done(0, &on_car),
                })
                .await;
                compare_carplay(&session, &expected).await.unwrap()
            })
        };
        assert_eq!(compare(&[service, rule], true, ""), (10, 10));
        assert_eq!(compare(&[service, rule], true, "etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules"), (9, 10));
        assert_eq!(compare(&[service, rule], true, CARPLAY_SERVICE), (9, 10));
        // A unit without the folder, and a release without these files.
        assert_eq!(compare(&[service, rule], false, ""), (9, 9));
        assert_eq!(compare(&[], true, ""), (8, 8));
    }

    #[test]
    fn a_dry_run_must_come_to_its_end() {
        let dir = std::env::temp_dir().join(format!("idi-dry-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        let run = |code, answer: &'static str| {
            block_on(async {
                let (session, _) = connect(move |_| done(code, answer)).await;
                rehearse_carplay(&session, JobKind::Install, &logger).await
            })
        };
        assert_eq!(run(0, "[dry-run] x\n@@end\n"), Ok(()));
        for (code, answer) in [(0, ""), (0, "[dry-run] x\n"), (1, "[dry-run] x\n@@end\n")] {
            let error = run(code, answer).unwrap_err();
            assert!(error.starts_with(&format!("Dry run failed (exit {code}): ")), "{error}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_answer_does_not_pass_the_android_auto_checks() {
        let check = |code, answer: &'static str| {
            block_on(async {
                let (session, _) = connect(move |_| done(code, answer)).await;
                (aa_is_running(&session).await, check_loader(&session).await)
            })
        };
        assert_eq!(check(0, "IDI_ANSWER_END\n"), (Ok(false), Ok(())));
        assert_eq!(check(0, "EN_RUNNING\nIDI_ANSWER_END\n").0, Ok(true));
        let missing = check(0, "libx.so => not found\nIDI_ANSWER_END\n").1.unwrap_err();
        assert!(missing.ends_with("nothing was installed:\nlibx.so => not found"), "{missing}");
        // The shell on the unit was killed, or could not begin.
        for (code, cut) in [(128, ""), (0, ""), (143, "IDI_ANSWER_END\n")] {
            let (running, loader) = check(code, cut);
            for error in [running.unwrap_err(), loader.unwrap_err()] {
                assert!(error.starts_with("The head unit gave no complete answer"), "{error}");
            }
        }
    }

    /// Runs the check on this computer, where nothing is staged.
    #[cfg(unix)]
    #[test]
    fn the_loader_check_does_not_pass_without_the_staged_files() {
        block_on(async {
            let (session, _) = connect(crate::core::ssh::fake::run_here).await;
            let error = check_loader(&session).await.unwrap_err();
            assert!(error.starts_with("The head unit gave no complete answer (exit 1)"), "{error}");
        });
    }

    /// The id, file name and content of a small package that passes the check.
    pub(crate) fn small_package() -> (&'static str, &'static str, Vec<u8>) {
        let mut files: Vec<(String, Vec<u8>)> =
            build_aa_entries("", &[]).into_iter().map(|e| (e.path, e.data)).collect();
        files.sort();
        let files: Vec<(&str, &[u8])> = files.iter().map(|(p, d)| (p.as_str(), d.as_slice())).collect();
        ("entrynav2_aa", "entrynav2-android-auto-1.1.0-armhf.tar", make_tar_bytes(&files))
    }

    #[test]
    fn android_auto_does_not_look_at_a_unit_with_a_running_job() {
        let dir = std::env::temp_dir().join(format!("idi-aa-busy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logger = Logger::new(dir.join("logs"));
        let (_, name, data) = small_package();
        let archive = dir.join(name);
        std::fs::write(&archive, data).unwrap();
        with_own_work(OwnWork::NONE, || block_on(async {
            let (port, seen) = listen(|command| match command {
                c if c.starts_with("uname -a") => {
                    done(0, "Linux entrynav 3.8.13 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\nIDI_ANSWER_END\n")
                }
                c if c.contains("job_running && echo @@busy") => done(0, "@@busy\n@@end\n"),
                // In the middle of the other job nothing is there, and nothing runs.
                _ => done(0, "EN_CHECKED\n"),
            })
            .await;
            let params = SshConnectionParams {
                host: "127.0.0.1".into(),
                port,
                user: "root".into(),
                password: String::new(),
                expected_host_key: None,
            };
            let operation = Operation::start(UnitFamily::Entrynav2).unwrap();
            let removed = uninstall_aa(&operation, &params, &logger).await;
            assert_eq!(removed.map(|r| r.message), Err(BUSY.to_string()));
            let installed = install_aa(&operation, &params, &archive, &logger).await;
            assert_eq!(installed.map(|r| r.message), Err(BUSY.to_string()));
            let commands = seen.commands.lock().unwrap();
            for looks in ["test -e", "pidof", "df -k /", "rm -rf"] {
                let looked = commands.iter().any(|c| c.contains(looks) && !c.starts_with("uname -a"));
                assert!(!looked, "{looks}");
            }
        }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Removes Android Auto from a unit whose two places for it are `places` on this computer. The job there
    /// ends well and does `job` to them. Returns the result and whether the job ran.
    #[cfg(unix)]
    fn remove_aa_from(
        places: [&Path; 2],
        job: impl Fn() + Send + Sync + 'static,
    ) -> (Result<OperationResult, String>, bool) {
        let logs = std::env::temp_dir().join(format!("idi-aa-links-logs-{}", std::process::id()));
        let logger = Logger::new(logs.clone());
        let places = places.map(|p| p.to_str().unwrap().to_string());
        let script = crate::units::entrynav2_job::job_script();
        let sum = format!("{} {} x", crate::core::ssh::posix_cksum(script.as_bytes()), script.len());
        let result = with_own_work(OwnWork::NONE, || block_on(async {
            let (port, seen) = listen(move |command| match command {
                c if c.starts_with("uname -a") => {
                    done(0, "Linux entrynav 3.8.13 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\nIDI_ANSWER_END\n")
                }
                c if c.contains("EN_CHECKED") => {
                    let here = c.replace(AA_DIR, &places[0]).replace(AA_PLUGIN, &places[1]);
                    crate::core::ssh::fake::run_here(&here)
                }
                c if c.starts_with("pidof ") => done(0, "IDI_ANSWER_END\n"),
                c if c.starts_with("cksum ") => done(0, &sum),
                c if c.contains("answer=$(") => {
                    job();
                    done(0, "@@started\n")
                }
                c if c.contains("echo \"@@job $run") => done(0, "@@job ended 0 removed\n"),
                _ => done(0, "@@end\n"),
            })
            .await;
            let params = SshConnectionParams {
                host: "127.0.0.1".into(),
                port,
                user: "root".into(),
                password: String::new(),
                expected_host_key: None,
            };
            let operation = Operation::start(UnitFamily::Entrynav2).unwrap();
            let result = uninstall_aa(&operation, &params, &logger).await;
            let ran = seen.commands.lock().unwrap().iter().any(|c| c.contains("answer=$("));
            (result, ran)
        }));
        let _ = std::fs::remove_dir_all(&logs);
        result
    }

    /// The installation refuses these links, so "not installed" would leave no way out.
    #[cfg(unix)]
    #[test]
    fn android_auto_links_that_lead_nowhere_are_removed_and_seen_afterwards() {
        let dir = std::env::temp_dir().join(format!("idi-aa-links-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let places = [dir.join("aa"), dir.join("EntryAad")];
        let run = |job: fn(&Path)| {
            let links = places.clone();
            remove_aa_from([&places[0], &places[1]], move || links.iter().for_each(|link| job(link)))
        };
        let (result, ran) = run(|_| {});
        assert!(result.unwrap().message.contains("is not installed") && !ran);
        for link in &places {
            std::os::unix::fs::symlink(dir.join("nowhere"), link).unwrap();
            let (result, ran) = run(|_| {});
            assert!(result.unwrap_err().starts_with("Could not completely remove") && ran, "{link:?}");
            let (result, ran) = run(|link| _ = std::fs::remove_file(link));
            assert!(result.unwrap().message.contains("uninstalled") && ran, "{link:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_carplay_archives() {
        // Unexpected file outside install-root/ and deploy/
        let bad_outside = build_carplay_entries(&[("etc/passwd", b"root:x:0:0")]);
        assert!(validate_carplay_archive(bad_outside).is_err());

        // Unsafe shell characters in filename
        let bad_name = build_carplay_entries(&[("install-root/opt/carplay/$(reboot)", b"x")]);
        assert!(validate_carplay_archive(bad_name).is_err());

        // Missing deploy/uninstall.sh
        let mut missing_uninstall = build_carplay_entries(&[]);
        missing_uninstall.retain(|e| e.path != "deploy/uninstall.sh");
        assert!(validate_carplay_archive(missing_uninstall)
            .unwrap_err()
            .contains("deploy/uninstall.sh"));

        // Missing carplayd binary
        let mut missing_bin = build_carplay_entries(&[]);
        missing_bin.retain(|e| e.path != "install-root/opt/carplay/carplayd");
        assert!(validate_carplay_archive(missing_bin)
            .unwrap_err()
            .contains("carplayd"));
    }

    #[test]
    fn validates_valid_aa_archive() {
        let entries = build_aa_entries("entrynav2-android-auto-1.1.0", &[]);
        let validated = validate_aa_archive(entries).unwrap();
        assert_eq!(validated.expected_installed.len(), 7);
        assert_eq!(validated.files.len(), 7);

        // Also accepts future version folder names
        let entries_v2 = build_aa_entries("entrynav2-android-auto-1.2.0", &[]);
        assert_eq!(
            validate_aa_archive(entries_v2)
                .unwrap()
                .expected_installed
                .len(),
            7
        );
    }

    #[test]
    fn rejects_invalid_aa_archives() {
        // File outside top-level directory
        let outside = build_aa_entries("entrynav2-android-auto-1.1.0", &[("etc/passwd", b"x")]);
        assert!(validate_aa_archive(outside).unwrap_err().contains("outside"));

        // Unsafe filename
        let unsafe_name = build_aa_entries(
            "entrynav2-android-auto-1.1.0",
            &[("entrynav2-android-auto-1.1.0/a b", b"x")],
        );
        assert!(validate_aa_archive(unsafe_name).is_err());

        // Missing MD5SUMS
        let mut no_md5 = build_aa_entries("entrynav2-android-auto-1.1.0", &[]);
        no_md5.retain(|e| !e.path.ends_with("MD5SUMS"));
        assert!(validate_aa_archive(no_md5)
            .unwrap_err()
            .contains("MD5SUMS"));

        // Corrupted file (MD5 mismatch)
        let mut corrupted = build_aa_entries("entrynav2-android-auto-1.1.0", &[]);
        for e in &mut corrupted {
            if e.path.ends_with("opt/aa/entry-aad") {
                e.data = b"tampered".to_vec();
            }
        }
        assert!(validate_aa_archive(corrupted)
            .unwrap_err()
            .contains("MD5 mismatch"));

        // MD5SUMS referencing path outside opt/aa or EntryAad plugin
        assert!(parse_aa_md5sums("0123456789abcdef0123456789abcdef  etc/shadow\n").is_err());
        assert!(
            parse_aa_md5sums("0123456789abcdef0123456789abcdef  opt/aa/../../etc/x\n").is_err()
        );
        assert!(parse_aa_md5sums("0123456789abcdef0123456789abcdef  opt/aa/$(reboot)\n").is_err());
    }

    #[test]
    fn parses_compat_verdicts() {
        assert_eq!(
            parse_carplay_compat_verdict("@ok|abi|\n@warn|wifi|no 5 GHz\n@info|x|").unwrap(),
            vec!["wifi: no 5 GHz".to_string()]
        );
        assert!(parse_carplay_compat_verdict("@ok|abi|\n@block|video|no layer").is_err());
        assert!(parse_carplay_compat_verdict("sh: carplayd: not found").is_err());

        let (notes, usb_only) = parse_aa_compat_verdict(
            "@ok|abi|\n@block|alps|wireless only, USB mode does not use Bluetooth",
        )
        .unwrap();
        assert!(usb_only);
        assert_eq!(notes.len(), 1);
        assert!(parse_aa_compat_verdict("@ok|abi|\n@block|video|missing surface").is_err());
    }

    #[test]
    fn a_compat_check_that_crashed_does_not_pass() {
        assert!(check_compat_exit(Some(0), false).is_ok());
        assert!(check_compat_exit(Some(1), true).is_ok());
        assert!(check_compat_exit(Some(1), false).is_err());
        for usb_only in [false, true] {
            // Timeout, not found, SIGSEGV, SIGTERM from BusyBox timeout, connection lost.
            for code in [Some(124), Some(127), Some(139), Some(143), None] {
                assert!(check_compat_exit(code, usb_only).is_err(), "{code:?}");
            }
        }
    }

    #[test]
    fn carplay_needs_space_for_the_way_back() {
        // Elsewhere only `Available` counts, although more is unused. On / it is the other way round.
        let df = |kb: u64, path: &str| format!("Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/x\n 500000 1 {kb} 1% {path}\n");
        let out = |tmp: u64, root: u64| {
            format!(
                "@@tmp\n{}@@root\n{}@@data\n{}@@used\n20000\t/opt/carplay\n1500\t/x\n@@backup\n500\t/b\n@@end\n",
                df(tmp, "/tmp"), root_df(root), df(1524, "/var/local/data")
            )
        };
        assert!(check_carplay_space(&out(56048, 49408), 32000).is_ok());
        assert!(check_carplay_space(&out(56047, 49408), 32000).unwrap_err().contains("on /tmp:"));
        let error = check_carplay_space(&out(56048, 49407), 32000).unwrap_err();
        assert_eq!(error, "Not enough free space on /: 48 MB available, 49 MB required. Nothing was written.");
        // The old version is larger than the new one, and its copy goes back to where it came from.
        assert!(check_carplay_space(&out(90000, 38908), 100).is_ok());
        assert!(check_carplay_space(&out(90000, 38907), 100).unwrap_err().contains("on /:"));
        let full = out(90000, 90000).replace("500\t/b", "501\t/b");
        assert!(check_carplay_space(&full, 100).unwrap_err().contains("on /var/local/data:"));
        assert!(check_carplay_space("", 100).is_err());
    }

    /// `df` of `/` on a real unit, where `Available` says 0.
    fn root_df(unused_kb: u64) -> String {
        format!("Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/root 4932636 {} 0 100% /\n", 4932636 - unused_kb)
    }

    /// Two real units (issue 90 of EntryNav2-CarPlay), one at the limit, one just below it, a full one, and
    /// one whose numbers make no sense.
    fn root_cases() -> [(String, Result<(), &'static str>); 6] {
        [
            (root_df(268_400), Ok(())),
            (root_df(61_036), Ok(())),
            (root_df(32_768), Ok(())),
            (root_df(32_767), Err("Not enough free space on /: 31 MB available, 32 MB required. Nothing was written.")),
            (root_df(16_384), Err("Not enough free space on /: 16 MB available, 32 MB required. Nothing was written.")),
            ("/dev/root 4932636 4932637 90000 98% /\n".into(), Err("Could not determine free space on /. Nothing was written.")),
        ]
    }

    #[test]
    fn carplay_is_refused_on_a_full_unit() {
        for (df, expected) in root_cases() {
            let out = format!("@@root\n{df}@@used\n3000\t/opt/carplay\n@@end\n");
            assert_eq!(check_carplay_space(&out, 3000), expected.map_err(String::from), "{df}");
        }
    }

    #[test]
    fn android_auto_is_refused_on_a_full_unit() {
        let dir = std::env::temp_dir().join(format!("idi-aa-full-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logger = Logger::new(dir.join("logs"));
        let install = |data: Vec<u8>, df: String| {
            let archive = dir.join("entrynav2-android-auto-1.1.0-armhf.tar");
            std::fs::write(&archive, data).unwrap();
            with_own_work(OwnWork::NONE, || block_on(async {
                let (port, _) = listen(move |command| match command {
                    c if c.starts_with("uname -a") => {
                        done(0, "Linux entrynav 3.12.25 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\nIDI_ANSWER_END\n")
                    }
                    "df -k /" => done(0, &df),
                    c if c.starts_with("pidof ") => done(0, "IDI_ANSWER_END\n"),
                    // The first step after the check of the space.
                    c if c.contains("mkdir \"$STAGE\"") => done(1, ""),
                    _ => done(0, "@@end\n"),
                })
                .await;
                let params = SshConnectionParams {
                    host: "127.0.0.1".into(),
                    port,
                    user: "root".into(),
                    password: String::new(),
                    expected_host_key: None,
                };
                let operation = Operation::start(UnitFamily::Entrynav2).unwrap();
                install_aa(&operation, &params, &archive, &logger).await.unwrap_err()
            }))
        };
        const WENT_ON: &str = "Failed to prepare staging directory";
        for (df, expected) in root_cases() {
            let error = install(small_package().2, df.clone());
            assert!(error.starts_with(expected.err().unwrap_or(WENT_ON)), "{df}{error}");
        }

        // A large package needs more: 20000 KB of files, 1 KB for the others, the reserve and the margin.
        let mut files: Vec<(String, Vec<u8>)> =
            build_aa_entries("", &[]).into_iter().map(|e| (e.path, e.data)).collect();
        let data = vec![0; 20_000 * 1024];
        let sum = format!("{:x}  opt/aa/large\n", md5::compute(&data));
        files.iter_mut().find(|(path, _)| path == "MD5SUMS").unwrap().1.extend(sum.bytes());
        files.push(("opt/aa/large".into(), data));
        let files: Vec<(&str, &[u8])> = files.iter().map(|(p, d)| (p.as_str(), d.as_slice())).collect();
        let large = make_tar_bytes(&files);
        assert!(install(large.clone(), root_df(37_409)).starts_with(WENT_ON));
        let error = install(large, root_df(37_408));
        assert_eq!(error, "Not enough free space on /: 36 MB available, 37 MB required. Nothing was written.");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
