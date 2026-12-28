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
    installed, remote, run_job, JobKind, BUSY, DRYRUN, SPACE, UNINSTALLER,
};
use crate::units::{
    parse_df_avail_kb, probe_ssh_unit, safe_segment, OperationResult, SshConnectionParams,
};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const LOG_SOURCE: &str = "entrynav2";

/// Head unit library search path used by both EntryNav2 upstream projects.
const ENTRYNAV2_LIBS: &str = "/usr/local/lib:/opt/hmi/lib:/usr/lib:/lib";

// EntryNav2-CarPlay (oguzkarcan/EntryNav2-CarPlay) remote paths & limits
const CARPLAY_STAGE: &str = "/tmp/carplay-stage";
const CARPLAY_BACKUP: &str = "/var/local/data/CarPlay/.install-backup";
const CARPLAY_PLUGIN: &str = "/opt/hmi/data/ro/Plugins/EntryCarPlay";
const CARPLAY_MIN_FREE_KB: u64 = 8 * 1024;

// EntryNav2-Android-Auto (Jiraiya43/EntryNav2-Android-Auto) remote paths & limits
const AA_STAGE: &str = "/tmp/entrynav2-aa-stage";
const AA_DIR: &str = "/opt/aa";
const AA_PLUGIN: &str = "/opt/hmi/data/ro/Plugins/EntryAad";
const AA_DATA: &str = "/var/local/data/AA";
const AA_MIN_FREE_KB: u64 = 16 * 1024;
/// Started in front of a command that changes files: it goes on when the cable comes off.
const KEEP_GOING: &str = "trap '' HUP INT TERM PIPE;";
const AA_REQUIRED_BINARIES: [&str; 3] = [
    "opt/aa/entry-aad",
    "opt/aa/aa-supervisor",
    "opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so",
];

#[derive(Debug, Clone)]
struct ValidatedCarPlayArchive {
    /// All entries to stage under `/tmp/carplay-stage/<path>`.
    entries: Vec<ArchiveEntry>,
    /// Expected `(md5_hex, relative_path_on_car)` for every file under `install-root/`.
    expected_installed: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct ValidatedAaArchive {
    /// Raw `MD5SUMS` content to stage at `/tmp/entrynav2-aa-stage/MD5SUMS`.
    md5sums_bytes: Vec<u8>,
    /// Verified entries `(relative_path_on_car, data)` listed in `MD5SUMS`.
    files: Vec<(String, Vec<u8>)>,
    /// Expected `(md5_hex, relative_path_on_car)` parsed from `MD5SUMS`.
    expected_installed: Vec<(String, String)>,
}

/// Installs an EntryNav2 package (`entrynav2_carplay` or `entrynav2_aa`) over SSH.
pub async fn install_entrynav2(
    params: &SshConnectionParams,
    package_id: &str,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    match package_id {
        "entrynav2_carplay" => install_carplay(params, archive_path, logger).await,
        "entrynav2_aa" => install_aa(params, archive_path, logger).await,
        other => Err(format!(
            "Unsupported EntryNav2 package '{other}'. Expected 'entrynav2_carplay' or 'entrynav2_aa'."
        )),
    }
}

/// Safely uninstalls an EntryNav2 package (`entrynav2_carplay` or `entrynav2_aa`) over SSH.
pub async fn uninstall_entrynav2(
    params: &SshConnectionParams,
    package_id: &str,
    logger: &Logger,
) -> Result<OperationResult, String> {
    match package_id {
        "entrynav2_carplay" => uninstall_carplay(params, logger).await,
        "entrynav2_aa" => uninstall_aa(params, logger).await,
        other => Err(format!(
            "Unsupported EntryNav2 package '{other}'. Expected 'entrynav2_carplay' or 'entrynav2_aa'."
        )),
    }
}

// ---------------------------------------------------------------------------
// EntryNav2 Apple CarPlay (oguzkarcan/EntryNav2-CarPlay)
// ---------------------------------------------------------------------------

async fn install_carplay(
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
            "Archive validated ({} staged files, {} target files under install-root/)",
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
        let on_car = read_remote_md5s(&session, &validated.expected_installed).await?;
        let same = count_matching_md5s(&validated.expected_installed, &on_car);
        if same == validated.expected_installed.len() {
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
                    format!(
                        "Verified {same}/{} files already match this release.",
                        validated.expected_installed.len()
                    ),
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
    let space = session.exec(&remote(SPACE, &[]), Duration::from_secs(30)).await?;
    check_carplay_space(&space.stdout, unpacked as u64 / 1024 + 1)?;

    // Stage all validated files into /tmp/carplay-stage (RAM/tmpfs) using verified uploads
    logger.info(
        LOG_SOURCE,
        format!(
            "Staging {} files into {CARPLAY_STAGE} (verified via POSIX cksum)...",
            validated.entries.len()
        ),
    );
    let prep = session
        .exec(
            &format!("mkdir -p '{CARPLAY_STAGE}'"),
            Duration::from_secs(15),
        )
        .await?;
    if prep.exit_code != 0 {
        return Err(format!(
            "Failed to prepare staging directory {CARPLAY_STAGE}: {}",
            prep.stderr.trim()
        ));
    }

    let notes = match stage_carplay(&session, &validated, logger).await {
        Ok(notes) => notes,
        Err(e) => {
            remove_carplay_stage(&session).await;
            return Err(e);
        }
    };

    logger.info(
        LOG_SOURCE,
        "Installing. The head unit goes on by itself if the cable comes off; keep the ignition on.",
    );
    let session = run_carplay_job(session, params, JobKind::Install, logger).await?;

    // The job has compared every file already. This reads them back once more, from the outside.
    let on_car = read_remote_md5s(&session, &validated.expected_installed).await?;
    let same = count_matching_md5s(&validated.expected_installed, &on_car);
    if same != validated.expected_installed.len() {
        return Err(format!(
            "Post-install verification failed: only {same} of {} files matched expected MD5 on flash. Do not restart the head unit; install again.",
            validated.expected_installed.len()
        ));
    }

    let mut details = vec![
        format!("Software: {sw}"),
        format!(
            "Verified {}/{} installed files on flash.",
            validated.expected_installed.len(),
            validated.expected_installed.len()
        ),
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

async fn remove_carplay_stage(session: &SshSession) {
    let _ = session
        .exec(&format!("rm -rf '{CARPLAY_STAGE}'"), Duration::from_secs(15))
        .await;
}

/// Runs the job and tidies up, unless the job may still need its files.
async fn run_carplay_job(
    session: SshSession,
    params: &SshConnectionParams,
    kind: JobKind,
    logger: &Logger,
) -> Result<SshSession, String> {
    let auth = SshAuth::from(params);
    match run_job(session, &auth, kind, logger).await {
        Ok(session) => {
            remove_carplay_stage(&session).await;
            Ok(session)
        }
        Err(e) => {
            if !e.keep_stage {
                if let Ok(session) = SshSession::connect(&auth).await {
                    remove_carplay_stage(&session).await;
                }
            }
            Err(e.message)
        }
    }
}

/// Reads the output of `space.sh`. /tmp holds the package and a copy of the installed version for the
/// way back. iDrive can keep the old plugin open, so its space on / is not free after the removal.
fn check_carplay_space(out: &str, unpacked_kb: u64) -> Result<(), String> {
    let section = |name: &str| {
        out.split("@@")
            .find_map(|part| part.strip_prefix(name)?.strip_prefix('\n'))
            .unwrap_or("")
    };
    let used_kb: u64 = section("used")
        .lines()
        .filter_map(|l| l.split_whitespace().next()?.parse::<u64>().ok())
        .sum();
    for (name, path, need_kb) in [
        ("tmp", "/tmp", unpacked_kb + used_kb + 2048),
        ("root", "/", CARPLAY_MIN_FREE_KB.max(unpacked_kb + 1024)),
        ("data", "/var/local/data", 1024),
    ] {
        match parse_df_avail_kb(section(name)) {
            Some(kb) if kb < need_kb => {
                return Err(format!(
                    "Not enough free space on {path}: {} MB available, {} MB required. Nothing was written.",
                    kb / 1024,
                    need_kb.div_ceil(1024)
                ))
            }
            None if name == "root" => {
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
    for entry in &validated.entries {
        let remote_path = format!("{CARPLAY_STAGE}/{}", entry.path);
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
         busybox timeout -t 60 '{CARPLAY_STAGE}/install-root/opt/carplay/carplayd' --compat"
    );
    let compat_out = session.exec(&compat_cmd, Duration::from_secs(90)).await?;
    let combined_compat = format!("{}\n{}", compat_out.stdout, compat_out.stderr);
    let notes = parse_carplay_compat_verdict(&combined_compat)?;
    if compat_out.exit_code != 0 {
        return Err(format!(
            "Head unit compatibility check did not finish (exit {}). Nothing was installed. Reboot the head unit and try again.",
            compat_out.exit_code
        ));
    }
    for n in &notes {
        logger.warn(LOG_SOURCE, format!("Compatibility warning: {n}"));
    }
    logger.success(LOG_SOURCE, "Compatibility check passed.");

    rehearse_carplay(session, JobKind::Install, logger).await?;
    Ok(notes)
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
    logger.success(LOG_SOURCE, "Dry run passed.");
    Ok(())
}

async fn uninstall_carplay(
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

    // Used when the unit has no uninstaller of its own.
    let _ = session
        .exec(&format!("rm -rf '{CARPLAY_STAGE}'"), Duration::from_secs(15))
        .await?;
    session
        .upload_verified(
            &format!("{CARPLAY_STAGE}/deploy/uninstall.sh"),
            crate::units::entrynav2_job::unix(UNINSTALLER).as_bytes(),
            true,
        )
        .await?;
    if let Err(e) = rehearse_carplay(&session, JobKind::Uninstall, logger).await {
        remove_carplay_stage(&session).await;
        return Err(e);
    }

    logger.info(
        LOG_SOURCE,
        "Removing EntryNav2 Apple CarPlay and restoring backed-up files...",
    );
    let session = run_carplay_job(session, params, JobKind::Uninstall, logger).await?;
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

    if aa_is_running(&session).await? {
        return Err(
            "Android Auto is currently running. On iDrive choose Media > Android Auto > Stop Android Auto, then try again."
                .into(),
        );
    }

    let free_kb = check_root_free_space_kb(&session, AA_MIN_FREE_KB).await?;
    logger.info(
        LOG_SOURCE,
        format!("Free space on /: {} MB (minimum {} MB)", free_kb / 1024, AA_MIN_FREE_KB / 1024),
    );

    // Stage into /tmp/entrynav2-aa-stage (RAM/tmpfs)
    logger.info(
        LOG_SOURCE,
        format!(
            "Staging {} files + MD5SUMS into {AA_STAGE} (verified via POSIX cksum)...",
            validated.files.len()
        ),
    );
    let prep = session
        .exec(
            &format!("rm -rf '{AA_STAGE}' && mkdir -p '{AA_STAGE}'"),
            Duration::from_secs(15),
        )
        .await?;
    if prep.exit_code != 0 {
        return Err(format!(
            "Failed to prepare staging directory {AA_STAGE}: {}",
            prep.stderr.trim()
        ));
    }

    let install_result = run_aa_staged_install(&session, &validated, logger).await;
    // Always clean up staging directory
    let _ = session
        .exec(&format!("rm -rf '{AA_STAGE}'"), Duration::from_secs(15))
        .await;
    let (notes, usb_only) = install_result?;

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

async fn run_aa_staged_install(
    session: &SshSession,
    validated: &ValidatedAaArchive,
    logger: &Logger,
) -> Result<(Vec<String>, bool), String> {
    session
        .upload_verified(&format!("{AA_STAGE}/MD5SUMS"), &validated.md5sums_bytes, false)
        .await?;
    for (rel_path, data) in &validated.files {
        let remote_path = format!("{AA_STAGE}/{rel_path}");
        let executable = is_aa_executable(rel_path);
        session.upload_verified(&remote_path, data, executable).await?;
    }

    // Verify staged files against MD5SUMS on the head unit
    let md5_stage = session
        .exec(
            &format!("cd '{AA_STAGE}' && md5sum -c MD5SUMS"),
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

    // Dynamic loader symbol & library check (does not execute binaries)
    logger.info(LOG_SOURCE, "Checking ARM dynamic loader libraries and symbols...");
    let loader_cmd = format!(
        "cd '{AA_STAGE}' && for f in opt/aa/entry-aad opt/aa/aa-supervisor opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so; do \
         LD_TRACE_LOADED_OBJECTS=1 LD_WARN=yes LD_BIND_NOW=yes LD_LIBRARY_PATH={ENTRYNAV2_LIBS} /lib/ld-linux-armhf.so.3 ./$f 2>&1 | \
         grep -E 'not found|undefined symbol|not defined in file'; done; true"
    );
    let loader_out = session.exec(&loader_cmd, Duration::from_secs(30)).await?;
    if !loader_out.stdout.trim().is_empty() {
        return Err(format!(
            "This head unit lacks required libraries/symbols; nothing was installed:\n{}",
            loader_out.stdout.trim()
        ));
    }
    logger.success(LOG_SOURCE, "Dynamic loader library and symbol check passed.");

    // Upstream compatibility check (read-only rehearsal)
    logger.info(
        LOG_SOURCE,
        "Running aa-supervisor --compat compatibility check on head unit (up to 60s)...",
    );
    let compat_cmd = format!(
        "cd '{AA_STAGE}' && LD_LIBRARY_PATH={ENTRYNAV2_LIBS} XDG_RUNTIME_DIR=/run/system/0 WAYLAND_DISPLAY=wayland-0 HOME=/tmp/ \
         busybox timeout -t 60 ./opt/aa/aa-supervisor --compat"
    );
    let compat_out = session.exec(&compat_cmd, Duration::from_secs(90)).await?;
    let combined_compat = format!("{}\n{}", compat_out.stdout, compat_out.stderr);
    let (notes, usb_only) = parse_aa_compat_verdict(&combined_compat)?;
    for n in &notes {
        logger.warn(LOG_SOURCE, format!("Compatibility note: {n}"));
    }
    logger.success(LOG_SOURCE, "Compatibility check passed.");

    // Re-check service is not running before remounting /
    if aa_is_running(session).await? {
        return Err(
            "Android Auto started while preparing installation. Stop Android Auto in iDrive and retry."
                .into(),
        );
    }

    // Remount / read-write only for the copy, then immediately sync and remount read-only
    logger.info(
        LOG_SOURCE,
        format!("Remounting / read-write and copying files to {AA_DIR} and {AA_PLUGIN}..."),
    );
    let install_cmd = format!(
        "{KEEP_GOING} mount -o remount,rw / || exit 3; \
         (mkdir -p '{AA_PLUGIN}' '{AA_DIR}' && rm -f '{AA_PLUGIN}'/* '{AA_DIR}'/* && cd '{AA_STAGE}' && \
          cp opt/hmi/data/ro/Plugins/EntryAad/* '{AA_PLUGIN}/' && cp opt/aa/* '{AA_DIR}/' && \
          chmod 755 '{AA_DIR}/entry-aad' '{AA_DIR}/aa-supervisor' '{AA_PLUGIN}/libEntryAad.so' && \
          touch '{AA_DIR}/.installed-by-entryaad' '{AA_PLUGIN}/.installed-by-entryaad' && rm -f '{AA_DATA}/update-pending'); R=$?; \
         sync; mount -o remount,ro / 2>/dev/null; exit $R"
    );
    let copy_out = session.exec(&install_cmd, Duration::from_secs(60)).await?;
    if copy_out.exit_code == 3 {
        return Err(
            "Could not remount / read-write. Nothing was written. Restart the head unit and try again."
                .into(),
        );
    }
    if copy_out.exit_code != 0 {
        return Err(format!(
            "File copy failed (exit {}): {}. Restart the head unit and try again.",
            copy_out.exit_code,
            last_non_empty_lines(&format!("{}\n{}", copy_out.stdout, copy_out.stderr), 3)
        ));
    }

    // Read back from flash with md5sum -c
    logger.info(LOG_SOURCE, "Verifying installed files on flash via md5sum -c...");
    let flash_chk = session
        .exec(
            &format!("cd / && md5sum -c '{AA_STAGE}/MD5SUMS'"),
            Duration::from_secs(30),
        )
        .await?;
    let flash_oks = count_md5sum_c_oks(&flash_chk.stdout);
    if flash_chk.exit_code != 0 || flash_oks != validated.expected_installed.len() {
        return Err(format!(
            "Post-install verification failed: {flash_oks} of {} files matched MD5SUMS on flash. Restart the head unit and retry.",
            validated.expected_installed.len()
        ));
    }
    logger.success(
        LOG_SOURCE,
        format!("Verified {flash_oks}/{} files on flash.", validated.expected_installed.len()),
    );

    Ok((notes, usb_only))
}

async fn uninstall_aa(
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let (session, fp) = connect_and_probe_entrynav2(params, logger).await?;

    let has = session
        .exec(
            &format!("test -e '{AA_DIR}' && echo EN_HAS; test -e '{AA_PLUGIN}' && echo EN_HAS"),
            Duration::from_secs(10),
        )
        .await?;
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
        format!("Remounting / read-write and removing {AA_DIR}, {AA_PLUGIN}, and {AA_DATA}..."),
    );
    let rm_cmd = format!(
        "{KEEP_GOING} mount -o remount,rw / || exit 3; rm -rf '{AA_PLUGIN}' '{AA_DIR}'; R=$?; sync; mount -o remount,ro / 2>/dev/null; rm -rf '{AA_DATA}'; exit $R"
    );
    let rm_out = session.exec(&rm_cmd, Duration::from_secs(60)).await?;
    if rm_out.exit_code == 3 {
        return Err(
            "Could not remount / read-write. Restart the head unit and try again.".into(),
        );
    }

    let left = session
        .exec(
            &format!("test -e '{AA_DIR}' -o -e '{AA_PLUGIN}' && echo EN_LEFT"),
            Duration::from_secs(10),
        )
        .await?;
    if rm_out.exit_code != 0 || left.stdout.contains("EN_LEFT") {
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

async fn aa_is_running(session: &SshSession) -> Result<bool, String> {
    let out = session
        .exec(
            "pidof entry-aad aa-supervisor >/dev/null 2>&1 && echo EN_RUNNING",
            Duration::from_secs(10),
        )
        .await?;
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

/// Size minus used, as the Android Auto project counts it: root may also use the reserved blocks, which
/// `Available` leaves out.
fn parse_df_unused_kb(out: &str) -> Option<u64> {
    let fields: Vec<&str> = out.lines().skip(1).flat_map(str::split_whitespace).collect();
    let percent = fields.iter().position(|f| f.ends_with('%') && f.len() > 1)?;
    let size: u64 = fields.get(percent.checked_sub(3)?)?.parse().ok()?;
    let used: u64 = fields.get(percent - 2)?.parse().ok()?;
    size.checked_sub(used)
}

async fn check_root_free_space_kb(session: &SshSession, min_kb: u64) -> Result<u64, String> {
    let df = session.exec("df -k /", Duration::from_secs(15)).await?;
    match parse_df_unused_kb(&df.stdout) {
        Some(kb) if kb < min_kb => Err(format!(
            "Not enough free space on /: {} MB available, {} MB required. Nothing was written.",
            kb / 1024,
            min_kb / 1024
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
        if let Some(rel) = entry.path.strip_prefix("install-root/") {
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
mod tests {
    use super::*;
    use crate::core::archive::extract_archive_by_name;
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
    fn carplay_needs_space_for_the_way_back() {
        let df = |kb: u64| format!("Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/x\n 500000 1 {kb} 1% /\n");
        let out = |tmp: u64, root: u64| {
            format!("@@tmp\n{}@@root\n{}@@data\n{}@@used\n6000\t/opt/carplay\n2000\t/x\n", df(tmp), df(root), df(9000))
        };
        assert!(check_carplay_space(&out(20048, 11024), 10000).is_ok());
        assert!(check_carplay_space(&out(20047, 11024), 10000).unwrap_err().contains("on /tmp:"));
        assert!(check_carplay_space(&out(20048, 11023), 10000).unwrap_err().contains("on /:"));
        assert!(check_carplay_space(&out(90000, 5000), 100).unwrap_err().contains("8 MB required"));
        assert!(check_carplay_space("", 100).is_err());
    }

    #[test]
    fn parses_df_output() {
        let normal = "Filesystem           1K-blocks      Used Available Use% Mounted on\n/dev/mmcblk0p2          512000    300000    212000  59% /\n";
        assert_eq!(parse_df_avail_kb(normal), Some(212000));

        let wrapped = "Filesystem           1K-blocks      Used Available Use% Mounted on\n/dev/mapper/very-long-root-device\n                        512000    300000     65536  87% /\n";
        assert_eq!(parse_df_avail_kb(wrapped), Some(65536));

        // 5% reserved blocks count as free.
        let reserved = "Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/x\n 512000 300000 186400 62% /\n";
        assert_eq!(parse_df_unused_kb(reserved), Some(212000));
        assert_eq!(parse_df_unused_kb("df: /: not found"), None);
    }
}
