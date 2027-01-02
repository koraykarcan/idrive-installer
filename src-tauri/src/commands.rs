use crate::core::logger::{LogEntry, Logger};
use crate::core::privacy::{write_shared_file, Redactor};
use crate::core::net::{discover_head_units, discover_gateway_udp, gateway_reboot_hu, Discovery, PortState};
use crate::core::ssh::{SshAuth, SshSession};
use crate::core::usb::{eject_drive, list_removable_drives, validate_removable_mount, UsbDrive};
use crate::releases::catalog::{PackageCatalogItem, UnitFamily, CATALOG};
use crate::releases::{
    ensure_release_cached_with_client, latest_updater_manifest_url, list_releases_cached,
    ReleaseCache, ReleaseInfo, APP_REPO,
};
use crate::units::cic::{prepare_cic_usb, read_cic_usb_logs, CicStickMode, CicStickReport};
use crate::units::entrynav2::{install_entrynav2, uninstall_entrynav2};
use crate::units::idrivedeck::open_idrivedeck;
use crate::units::nbt::{install_nbt, prepare_nbt_valinet_usb, uninstall_nbt, write_nbt_off_stick};
use crate::units::nbt_check::{check_nbt, NbtCheckReport};
use crate::units::nbt_ssh::{make_nbt_ssh_permanent, switch_nbt_online_services, OnlineStep};
use crate::units::nbtevo::{install_nbtevo, uninstall_nbtevo};
use crate::units::nbtevo_id4::{install_nbtevo_id4, uninstall_nbtevo_id4};
use crate::units::own_work::{may_start_a_job, own_job_may_run, DeckInstaller, DeckState, Operation, Restarting, OWN_JOB_MAY_RUN};
use crate::units::reboot::{restart_over_ssh, SshRestart, CIC_HAS_NO_SSH};
use crate::units::ssh_unlock::{
    launch_bavarian_ssh_client, launch_xayanix_evo_ssh_unlocker, write_user_nbt_ssh_bin_to_usb,
};
use crate::units::unit_logs::{save_unit_logs, SavedUnitLogs};
use crate::units::{identify_ssh_unit, probe_ssh_unit, OperationResult, SshConnectionParams, UnitProbeResult};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::PathBuf;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

pub struct AppState {
    pub logger: Logger,
    pub pending_update: tokio::sync::Mutex<Option<Update>>,
    pub cache_dir: PathBuf,
    pub tools_dir: PathBuf,
    pub http_client: reqwest::Client,
    pub release_cache: ReleaseCache,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReleaseListResponse {
    pub releases: Vec<ReleaseInfo>,
    pub offline: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AppInfo {
    pub version: String,
    pub repo: String,
    pub os: String,
    pub arch: String,
    pub log_file: String,
    pub cache_dir: String,
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        repo: APP_REPO.to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        log_file: state.logger.log_file_path().to_string_lossy().into_owned(),
        cache_dir: state.cache_dir.to_string_lossy().into_owned(),
    }
}

#[tauri::command]
pub fn get_catalog() -> Vec<PackageCatalogItem> {
    CATALOG.to_vec()
}

#[tauri::command]
pub fn get_logs(state: State<'_, AppState>) -> Vec<LogEntry> {
    state.logger.snapshot()
}

#[tauri::command]
pub fn clear_logs(state: State<'_, AppState>) {
    state.logger.clear();
}

#[tauri::command]
pub async fn save_logs_to_file(path: String, state: State<'_, AppState>) -> Result<String, String> {
    save_session_log(path, state.logger.clone()).await
}

/// Users attach this file to public reports, so it goes out without personal data. That takes a moment for a long
/// log, and the window must not wait for it.
async fn save_session_log(path: String, logger: Logger) -> Result<String, String> {
    /// Two at the same time could write into the same file.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE_AT_A_TIME.lock().await;
    let shown = path.clone();
    tokio::task::spawn_blocking(move || {
        let text = logger.export_text();
        let mut redactor = Redactor::new();
        redactor.learn(&text);
        write_shared_file(std::path::Path::new(&path), redactor.clean(&text).as_bytes())?;
        logger.info("logs", format!("Saved session logs to {path}"));
        Ok(path)
    })
    .await
    .map_err(|e| format!("Failed to save logs to {shown}: {e}"))?
}

#[tauri::command]
pub async fn discover_units_cmd(state: State<'_, AppState>) -> Result<Discovery, String> {
    state.logger.info("net", "Scanning ENET / HSFZ / ARP for BMW head units...");
    let found = tokio::task::spawn_blocking(discover_head_units)
        .await
        .map_err(|e| format!("Discovery task failed: {e}"))?;
    for unit in &found.units {
        let ports: Vec<String> = unit
            .ports
            .iter()
            .map(|p| {
                let says = match p.state {
                    PortState::Ssh => "SSH answers",
                    PortState::NotSsh => "open, but not SSH",
                    PortState::Refused => "closed",
                    PortState::NoAnswer => "no answer",
                };
                format!("port {} {says}", p.port)
            })
            .collect();
        state.logger.info("net", format!("{} ({}): {}", unit.ip, unit.source, ports.join(", ")));
    }
    state.logger.info("net", format!("Discovery finished: {:?}, {} address(es) answered.", found.state, found.units.len()));
    Ok(found)
}

#[tauri::command]
pub async fn list_usb_drives_cmd() -> Result<Vec<UsbDrive>, String> {
    tokio::task::spawn_blocking(list_removable_drives)
        .await
        .map_err(|e| format!("USB scan task failed: {e}"))?
}

#[tauri::command]
pub async fn eject_usb_drive_cmd(
    mount_or_id: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    state.logger.info("usb", format!("Ejecting removable drive {mount_or_id}..."));
    let res = tokio::task::spawn_blocking(move || eject_drive(&mount_or_id))
        .await
        .map_err(|e| format!("USB eject task failed: {e}"))??;
    state.logger.success("usb", &res);
    Ok(res)
}

#[tauri::command]
pub async fn fetch_releases_cmd(
    package_id: String,
    include_stable: bool,
    include_beta: bool,
    include_prerelease: bool,
    state: State<'_, AppState>,
) -> Result<ReleaseListResponse, String> {
    state.logger.info("releases", format!("Loading releases for {package_id}..."));
    let (releases, offline) = list_releases_cached(
        &state.http_client,
        &state.release_cache,
        &state.cache_dir,
        &package_id,
        include_stable,
        include_beta,
        include_prerelease,
    )
    .await?;
    if offline {
        state.logger.warn(
            "releases",
            format!("Offline mode: showing {} cached release(s) for {package_id}.", releases.len()),
        );
    } else {
        state.logger.info(
            "releases",
            format!("Loaded {} release(s) for {package_id}.", releases.len()),
        );
    }
    Ok(ReleaseListResponse { releases, offline })
}

#[derive(Debug, Serialize)]
pub struct DownloadedRelease {
    pub path: String,
    /// Whether the file was compared with a digest that its project published.
    pub verified: bool,
}

const NOT_VERIFIED: &str = "not verified: no SHA-256 of its project is known for this file";

#[tauri::command]
pub async fn download_release_cmd(
    release: ReleaseInfo,
    state: State<'_, AppState>,
) -> Result<DownloadedRelease, String> {
    state.logger.info(
        "releases",
        format!("Downloading {} ({})...", release.asset.name, release.tag_name),
    );
    let (path, sha, from_cache, digest_verified) =
        ensure_release_cached_with_client(&state.http_client, &state.cache_dir, &release).await?;
    match (from_cache, digest_verified) {
        (true, true) => state.logger.success("releases", format!("Verified cached package (SHA-256: {sha}).")),
        (false, true) => state.logger.success("releases", format!("Downloaded & verified package (SHA-256: {sha}).")),
        (true, false) => state.logger.warn("releases", format!("Using cached package ({NOT_VERIFIED}; local SHA-256: {sha}).")),
        (false, false) => state.logger.warn("releases", format!("Downloaded package ({NOT_VERIFIED}; local SHA-256: {sha}).")),
    }
    Ok(DownloadedRelease { path: path.to_string_lossy().into_owned(), verified: digest_verified })
}

/// The package for a USB stick. The log says if nothing is known to compare it with.
async fn package_for_usb(release: &ReleaseInfo, state: &AppState) -> Result<PathBuf, String> {
    let (path, sha, _, digest_verified) =
        ensure_release_cached_with_client(&state.http_client, &state.cache_dir, release).await?;
    if !digest_verified {
        state.logger.warn("usb", format!("{} is {NOT_VERIFIED} (local SHA-256: {sha}).", release.asset.name));
    }
    Ok(path)
}

#[tauri::command]
pub async fn probe_unit_cmd(
    params: SshConnectionParams,
    expected_unit: UnitFamily,
    state: State<'_, AppState>,
) -> Result<UnitProbeResult, String> {
    state.logger.info(
        "probe",
        format!("Probing head unit at {}:{} (expecting {:?})...", params.host, params.port, expected_unit),
    );
    let auth = SshAuth::from(&params);
    let session = SshSession::connect(&auth).await?;
    let report = probe_ssh_unit(&session, expected_unit).await?;
    if report.matches_expected {
        state.logger.success(
            "probe",
            format!(
                "Unit verified: {:?} ({}) — host key {}",
                report.detected_unit, report.os_info, report.host_key_fingerprint
            ),
        );
    } else {
        state.logger.error(
            "probe",
            format!(
                "Unit mismatch! Expected {:?}, detected {:?}.",
                expected_unit, report.detected_unit
            ),
        );
    }
    Ok(report)
}

/// Read-only identification for users who do not know which head unit they have.
#[tauri::command]
pub async fn identify_unit_cmd(
    params: SshConnectionParams,
    state: State<'_, AppState>,
) -> Result<UnitProbeResult, String> {
    state.logger.info(
        "identify",
        format!("Identifying head unit at {}:{} (read-only)...", params.host, params.port),
    );
    let auth = SshAuth::from(&params);
    let session = SshSession::connect(&auth).await?;
    let report = identify_ssh_unit(&session).await?;
    match report.detected_unit {
        Some(unit) => state.logger.success(
            "identify",
            format!("Head unit identified: {unit:?} ({})", report.os_info),
        ),
        None => state.logger.warn(
            "identify",
            format!("Not a supported head unit ({}).", report.os_info),
        ),
    }
    Ok(report)
}

/// Says what of CarPlay / Android Auto works on an NBT. Changes nothing there.
#[tauri::command]
pub async fn check_nbt_cmd(
    params: SshConnectionParams,
    state: State<'_, AppState>,
) -> Result<NbtCheckReport, String> {
    check_installed(&params, &state.logger).await
}

async fn check_installed(params: &SshConnectionParams, logger: &Logger) -> Result<NbtCheckReport, String> {
    let operation = start_reading(UnitFamily::Nbt)?;
    check_nbt(&operation, params, logger).await
}

/// Saves the logs of a head unit in a zip on this computer. Changes nothing on the unit.
#[tauri::command]
pub async fn save_unit_logs_cmd(
    params: SshConnectionParams,
    unit: UnitFamily,
    path: PathBuf,
    state: State<'_, AppState>,
) -> Result<SavedUnitLogs, String> {
    let operation = start_reading(unit)?;
    save_unit_logs(&operation, &params, unit, &path, &state.logger).await
}

/// Makes the SSH that the USB unlock file has opened on an NBT stay without the stick.
#[tauri::command]
pub async fn make_nbt_ssh_permanent_cmd(
    params: SshConnectionParams,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    let operation = Operation::start(UnitFamily::Nbt)?;
    make_nbt_ssh_permanent(&operation, &params, &state.logger).await
}

/// Renames the start entry of the SSH unlock file on an NBT, which blocks the BMW online services, or undoes that.
#[tauri::command]
pub async fn switch_nbt_online_cmd(
    params: SshConnectionParams,
    step: OnlineStep,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    let operation = Operation::start(UnitFamily::Nbt)?;
    switch_nbt_online_services(&operation, &params, step, &state.logger).await
}

/// Reading a head unit counts as an operation, see `Operation`. A unit that this app restarts would only give
/// half an answer.
fn start_reading(unit: UnitFamily) -> Result<Operation, String> {
    may_start_a_job()?;
    Operation::start(unit)
}

#[tauri::command]
pub async fn install_ssh_package_cmd(
    params: SshConnectionParams,
    unit: UnitFamily,
    package_id: String,
    release: ReleaseInfo,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    install_ssh_package(params, unit, package_id, release, &state).await
}

async fn install_ssh_package(
    params: SshConnectionParams,
    unit: UnitFamily,
    package_id: String,
    release: ReleaseInfo,
    state: &AppState,
) -> Result<OperationResult, String> {
    let operation = Operation::start(unit)?;
    let (archive_path, sha, _, digest_verified) =
        ensure_release_cached_with_client(&state.http_client, &state.cache_dir, &release).await?;
    let status = if digest_verified { "SHA-256 verified" } else { NOT_VERIFIED };
    state.logger.info(
        "install",
        format!("Starting install of {package_id} {} ({status}: {sha})...", release.tag_name),
    );

    match unit {
        UnitFamily::Entrynav2 => {
            install_entrynav2(&operation, &params, &package_id, &archive_path, &state.logger).await
        }
        UnitFamily::Nbt => {
            install_nbt(&operation, &params, &package_id, &archive_path, &state.logger).await
        }
        UnitFamily::Nbtevo => {
            install_nbtevo(&operation, &params, &package_id, &archive_path, &state.logger).await
        }
        UnitFamily::NbtevoId4 => {
            install_nbtevo_id4(&operation, &params, &package_id, &archive_path, &state.logger).await
        }
        UnitFamily::Cic => Err("CIC HIGH uses USB stick installation, not SSH.".into()),
    }
}

#[tauri::command]
pub async fn uninstall_ssh_package_cmd(
    params: SshConnectionParams,
    unit: UnitFamily,
    package_id: String,
    release: Option<ReleaseInfo>,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    uninstall_ssh_package(params, unit, package_id, release, &state).await
}

async fn uninstall_ssh_package(
    params: SshConnectionParams,
    unit: UnitFamily,
    package_id: String,
    release: Option<ReleaseInfo>,
    state: &AppState,
) -> Result<OperationResult, String> {
    let operation = Operation::start(unit)?;
    state.logger.info("uninstall", format!("Starting uninstall of {package_id}..."));
    match unit {
        UnitFamily::Entrynav2 => uninstall_entrynav2(&operation, &params, &package_id, &state.logger).await,
        UnitFamily::Nbt => uninstall_nbt(&operation, &params, &state.logger).await,
        UnitFamily::Nbtevo => {
            // Android Auto is removed by a script of this app; CarPlay Advanced by the one in its release.
            let archive = match release.filter(|r| r.package_id == package_id) {
                Some(r) if package_id == "nbtevo_carplay_adv" => {
                    let cached = ensure_release_cached_with_client(&state.http_client, &state.cache_dir, &r).await?;
                    Some(cached.0)
                }
                _ => None,
            };
            uninstall_nbtevo(&operation, &params, &package_id, archive.as_deref(), &state.logger).await
        }
        UnitFamily::NbtevoId4 => uninstall_nbtevo_id4(&operation, &params, &package_id, &state.logger).await,
        UnitFamily::Cic => Err("CIC HIGH uses USB stick uninstallation, not SSH.".into()),
    }
}

#[tauri::command]
pub async fn reboot_unit_cmd(
    params: Option<SshConnectionParams>,
    unit: UnitFamily,
    gateway_ip: Option<String>,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    reboot_unit(params, unit, gateway_ip, &state.logger).await
}

async fn reboot_unit(
    params: Option<SshConnectionParams>,
    unit: UnitFamily,
    gateway_ip: Option<String>,
    logger: &Logger,
) -> Result<OperationResult, String> {
    // Neither SSH nor the gateway reset is meant for this unit.
    if unit == UnitFamily::Cic {
        return Err(CIC_HAS_NO_SSH.into());
    }
    let refuse = |reason: &str| {
        logger.error("reboot", reason);
        Err(reason.to_string())
    };
    // From here to the end no job of this app starts, on whatever page.
    let mut restarting = match Restarting::start() {
        Ok(restarting) => restarting,
        Err(reason) => return refuse(reason),
    };
    // Only an EntryNav2 can be asked below whether a lost job still runs.
    if unit != UnitFamily::Entrynav2 && own_job_may_run(false) {
        return refuse(OWN_JOB_MAY_RUN);
    }
    let mut unit_says_no_job = false;
    if let Some(p) = params {
        logger.info("reboot", format!("Restarting over SSH at {}:{}...", p.host, p.port));
        let (restart, host_key) = match SshSession::connect(&SshAuth::from(&p)).await {
            Ok(session) => {
                let restart = restart_over_ssh(&session, unit, &mut restarting.taken).await;
                (restart, Some(session.host_key_fingerprint))
            }
            Err(e) => (SshRestart::without_connection(unit, e), None),
        };
        let done = match restart {
            SshRestart::Restarting => Some(("The head unit is restarting.", true)),
            SshRestart::Accepted => Some((
                "The head unit accepted the restart. The screen can stay black for about 3 minutes.",
                false,
            )),
            SshRestart::Failed(reason) => {
                logger.warn("reboot", format!("No restart over SSH: {reason}"));
                // A connected EntryNav2 gets here only after it was asked.
                unit_says_no_job = unit == UnitFamily::Entrynav2 && host_key.is_some();
                None
            }
            // Not the expected unit, not ready or busy: the gateway reset must not reach it either.
            SshRestart::Refused(reason) => return refuse(&reason),
        };
        if let Some((message, verified)) = done {
            logger.success("reboot", message);
            return Ok(OperationResult {
                success: true,
                message: message.into(),
                verified,
                requires_reboot: false,
                host_key_fingerprint: host_key,
                details: vec![],
            });
        }
    }

    // The gateway resets whatever head unit is connected and cannot ask it first.
    if own_job_may_run(unit_says_no_job) {
        return refuse(OWN_JOB_MAY_RUN);
    }
    logger.info("reboot", "Falling back to HSFZ UDS ECU hard reset (11 01)...");
    let gw: IpAddr = match gateway_ip.and_then(|s| s.parse().ok()) {
        Some(ip) => ip,
        None => tokio::task::spawn_blocking(discover_gateway_udp)
            .await
            .map_err(|e| e.to_string())?
            .map(IpAddr::V4)
            .ok_or_else(|| "No HSFZ gateway found. Hold the head unit power button for ~30 seconds to restart manually. If the button does nothing, lock the car, keep the key away for 10 to 30 minutes, then switch the ignition on.".to_string())?,
    };
    tokio::task::spawn_blocking(move || restarting.over_gateway(|| gateway_reboot_hu(gw)))
        .await
        .map_err(|e| e.to_string())??;
    logger.success("reboot", format!("Head unit accepted HSFZ reset via {gw}."));
    Ok(OperationResult {
        success: true,
        message: format!("Head unit accepted HSFZ hard reset via {gw}."),
        verified: true,
        requires_reboot: false,
        host_key_fingerprint: None,
        details: vec![],
    })
}

#[tauri::command]
pub async fn prepare_nbt_usb_cmd(
    release: ReleaseInfo,
    usb_mount: String,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    let archive_path = package_for_usb(&release, &state).await?;
    let logger = state.logger.clone();
    tokio::task::spawn_blocking(move || {
        let mount = std::path::Path::new(&usb_mount);
        validate_removable_mount(mount)?;
        prepare_nbt_valinet_usb(&archive_path, mount, &logger)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn write_nbt_off_stick_cmd(usb_mount: String, state: State<'_, AppState>) -> Result<OperationResult, String> {
    let logger = state.logger.clone();
    tokio::task::spawn_blocking(move || {
        let drive = validate_removable_mount(std::path::Path::new(&usb_mount))?;
        write_nbt_off_stick(&drive, &logger)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn prepare_cic_usb_cmd(
    package_id: String,
    release: ReleaseInfo,
    usb_mount: String,
    cert_path: Option<String>,
    key_path: Option<String>,
    mode: CicStickMode,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    let mut release = release;
    if let Some(asset) = release.uninstall_asset.take().filter(|_| mode == CicStickMode::Uninstall) {
        release.asset = asset;
    }
    let archive_path = package_for_usb(&release, &state).await?;
    let logger = state.logger.clone();
    tokio::task::spawn_blocking(move || {
        let mount = std::path::Path::new(&usb_mount);
        validate_removable_mount(mount)?;
        prepare_cic_usb(
            &package_id,
            &archive_path,
            mount,
            cert_path.as_deref().map(std::path::Path::new),
            key_path.as_deref().map(std::path::Path::new),
            mode,
            &logger,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_cic_usb_logs_cmd(
    usb_mount: String,
    state: State<'_, AppState>,
) -> Result<CicStickReport, String> {
    let logger = state.logger.clone();
    tokio::task::spawn_blocking(move || {
        let mount = std::path::Path::new(&usb_mount);
        validate_removable_mount(mount)?;
        read_cic_usb_logs(mount, &logger)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn write_nbt_ssh_usb_cmd(
    bin_path: String,
    usb_mount: String,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    let logger = state.logger.clone();
    tokio::task::spawn_blocking(move || {
        let mount = std::path::Path::new(&usb_mount);
        validate_removable_mount(mount)?;
        write_user_nbt_ssh_bin_to_usb(std::path::Path::new(&bin_path), mount, &logger)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn launch_bavarian_ssh_cmd(state: State<'_, AppState>) -> Result<OperationResult, String> {
    launch_bavarian_ssh_client(&state.http_client, &state.tools_dir, &state.logger).await
}

#[tauri::command]
pub async fn launch_xayanix_evo_ssh_cmd(
    gateway_override: Option<String>,
    state: State<'_, AppState>,
) -> Result<OperationResult, String> {
    launch_xayanix_evo_ssh_unlocker(
        &state.http_client,
        &state.tools_dir,
        gateway_override.as_deref(),
        &state.logger,
    )
    .await
}

#[tauri::command]
pub async fn open_idrivedeck_cmd(state: State<'_, AppState>) -> Result<OperationResult, String> {
    open_idrivedeck(&state.http_client, &state.tools_dir, &state.logger).await
}

/// Whether the iDriveDeck installer is still open. Its page asks for this to take back what it said before.
#[tauri::command]
pub fn idrivedeck_state_cmd() -> DeckState {
    DeckInstaller::state()
}

#[derive(Debug, Serialize)]
pub struct AppUpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

/// Checks for a newer app version, beta releases included.
#[tauri::command]
pub async fn check_app_update_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<AppUpdateInfo>, String> {
    let mut pending = state.pending_update.lock().await;
    *pending = None;
    let Some(manifest) = latest_updater_manifest_url(&state.http_client).await? else {
        return Ok(None);
    };
    let endpoint = manifest
        .parse()
        .map_err(|e| format!("Invalid update address {manifest}: {e}"))?;
    let update = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|e| format!("Update check failed: {e}"))?
        .build()
        .map_err(|e| format!("Update check failed: {e}"))?
        .check()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;
    let info = update.as_ref().map(|u| AppUpdateInfo {
        version: u.version.clone(),
        notes: u.body.clone(),
    });
    match &info {
        Some(u) => state.logger.info("updater", format!("New version available: v{}", u.version)),
        None => state.logger.info("updater", "The app is up to date."),
    }
    *pending = update;
    Ok(info)
}

/// Installs the update found by `check_app_update_cmd`. The updater verifies its signature.
#[tauri::command]
pub async fn install_app_update_cmd(state: State<'_, AppState>) -> Result<(), String> {
    let pending = state.pending_update.lock().await;
    let update = pending
        .as_ref()
        .ok_or_else(|| "Check for updates first.".to_string())?;
    state.logger.info("updater", format!("Installing v{}...", update.version));
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("Update failed: {e}"))?;
    state.logger.success("updater", format!("v{} installed. Restart the app.", update.version));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::net::hsfz_frame;
    use crate::core::ssh::fake::{block_on, done, listen, Step};
    use crate::releases::cache_path_for;
    use crate::units::own_work::{with_own_work, Following, OwnWork};
    use crate::units::{entrynav2, nbt, nbtevo, nbtevo_id4};
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    #[test]
    fn a_cic_is_refused_before_any_connection() {
        let dir = std::env::temp_dir().join(format!("idi-reboot-cic-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        // Nothing but this computer can be reached.
        let here = SshConnectionParams {
            host: "127.0.0.1".into(),
            port: 1,
            user: "root".into(),
            password: String::new(),
            expected_host_key: None,
        };
        for params in [None, Some(here)] {
            let result = block_on(reboot_unit(params, UnitFamily::Cic, Some("127.0.0.1".into()), &logger));
            assert_eq!(result.unwrap_err(), "CIC HIGH has no SSH.");
        }
        assert!(logger.snapshot().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_saved_session_log_holds_no_personal_data() {
        let dir = std::env::temp_dir().join(format!("idi-save-log-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        logger.info("cic", "Found VIN WBA1C31000V123456, phone name=\"Kermit\"");
        logger.warn("cic", "Kermit is gone, 12:34:56:ab:cd:ef too");
        // The log keeps the colours of a tool as text. They must not hide where a value begins or ends.
        logger.info("cic", "\u{1b}[1mpassword\u{1b}[0m: \u{1b}[33mSwordfish9\u{1b}[0m, 12:34:\u{1b}[31m56:ab:cd:ef\u{1b}[0m");
        let path = dir.join("saved.log");
        std::fs::write(&path, "an older and much longer file ".repeat(100)).unwrap();
        let save = |path: std::path::PathBuf| block_on(save_session_log(path.to_string_lossy().into_owned(), logger.clone()));
        save(path.clone()).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        for private in ["123456", "Kermit", "ab:cd", "Swordfish9", "[33m"] {
            assert!(!saved.contains(private), "{private} is in {saved}");
        }
        assert!(saved.contains("[WARN] [cic] <name> is gone, <address removed> too\n"), "{saved}");
        assert_eq!(saved.lines().count(), 3);

        assert!(save(dir.join("missing/saved.log")).unwrap_err().starts_with("Failed to save logs to "));
        #[cfg(unix)]
        {
            let link = dir.join("link.log");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            let refused = save(link).unwrap_err();
            assert!(refused.starts_with("Refused saving logs through symlink: "), "{refused}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One thread, like that of the window: it goes on with its work while the log is cleaned and written.
    #[test]
    fn saving_a_long_session_log_does_not_stop_the_window() {
        let dir = std::env::temp_dir().join(format!("idi-save-long-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        for n in 0..3000 {
            logger.info("nbt", format!("usb: a transfer ended, {n} bytes moved, ssid=Froschteich{n} ch=6"));
        }
        let path = dir.join("saved.log");
        let save = || save_session_log(path.to_string_lossy().into_owned(), logger.clone());
        let window = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        window.block_on(async {
            // The first one also prepares the rules.
            save().await.unwrap();
            let (start, mut last, mut longest) = (Instant::now(), Instant::now(), Duration::ZERO);
            let saving = tokio::spawn(save());
            while !saving.is_finished() {
                tokio::time::sleep(Duration::from_millis(1)).await;
                longest = longest.max(last.elapsed());
                last = Instant::now();
            }
            saving.await.unwrap().unwrap();
            assert!(longest < start.elapsed() / 2, "it stood still for {longest:?} of {:?}", start.elapsed());
        });
        // The log and the line about the first saving.
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 3001);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn at_port(port: u16) -> Option<SshConnectionParams> {
        Some(SshConnectionParams {
            host: "127.0.0.1".into(),
            port,
            user: "root".into(),
            password: String::new(),
            expected_host_key: None,
        })
    }

    /// Restarts with this computer in place of the gateway, which has nothing that answers there.
    async fn restart(params: Option<SshConnectionParams>, unit: UnitFamily) -> String {
        let dir = std::env::temp_dir().join(format!("idi-reboot-job-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        let result = reboot_unit(params, unit, Some("127.0.0.1".into()), &logger).await;
        let _ = std::fs::remove_dir_all(&dir);
        result.unwrap_err()
    }

    const GATEWAY: &str = "Cannot reach HSFZ gateway";
    const HOUR: Duration = Duration::from_secs(60 * 60);

    /// A lost job on an EntryNav2, and a lost command on another unit.
    const LOST: [fn(Instant) -> OwnWork; 2] = [
        |until| OwnWork { lost_until: Some(until), ..OwnWork::NONE },
        |until| OwnWork { lost_command_until: Some(until), ..OwnWork::NONE },
    ];

    #[test]
    fn the_gateway_does_not_reset_a_unit_while_an_own_job_may_run() {
        for (unit, params) in [
            (UnitFamily::Entrynav2, None),
            (UnitFamily::Entrynav2, at_port(1)),
            // The page of another unit resets the same one.
            (UnitFamily::Nbt, None),
        ] {
            let run = |own| with_own_work(own, || block_on(restart(params.clone(), unit)));
            with_own_work(OwnWork::NONE, || {
                assert!(block_on(restart(params.clone(), unit)).starts_with(GATEWAY));
                // No reset was sent.
                assert!(Following::start().is_ok());
            });
            assert_eq!(run(OwnWork { jobs: 1, ..OwnWork::NONE }), OWN_JOB_MAY_RUN);
            for lost in LOST {
                assert_eq!(run(lost(Instant::now() + HOUR)), OWN_JOB_MAY_RUN);
                // Later the reset is the way to recover again.
                assert!(run(lost(Instant::now())).starts_with(GATEWAY));
            }
        }
    }

    /// An EntryNav2 without a job that answers the restart command with `reply`.
    async fn entrynav2(reply: impl Fn() -> Vec<Step> + Send + Sync + 'static) -> Option<SshConnectionParams> {
        a_unit(UnitFamily::Entrynav2, reply).await
    }

    /// A unit on which nothing runs that answers the restart command with `reply`.
    async fn a_unit(
        unit: UnitFamily,
        reply: impl Fn() -> Vec<Step> + Send + Sync + 'static,
    ) -> Option<SshConnectionParams> {
        let (port, _) = listen(move |command| match command {
            c if c.contains("IDI_STILL_UP") => reply(),
            c if c.starts_with("uname") && unit == UnitFamily::Entrynav2 => {
                done(0, "Linux entrynav 3.8.13 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\nIDI_ANSWER_END\n")
            }
            c if c.starts_with("uname") => {
                done(0, "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_INTEL\nHAS_NBT_RW\nIDI_ANSWER_END\n")
            }
            c if c.starts_with("echo S=") => done(0, "S=QNX\nN=hu-omap\nEVO_ID5\nIDI_ANSWER_END\n"),
            c if c.contains("job_running && echo @@busy") => done(0, "@@end\n"),
            _ => done(0, ""),
        })
        .await;
        at_port(port)
    }

    /// Neither the SSH restart nor the gateway reset may cut off a script that lost its link.
    #[test]
    fn an_nbt_or_nbt_evo_is_not_restarted_while_a_lost_script_may_run() {
        for unit in [UnitFamily::Nbt, UnitFamily::Nbtevo] {
            let run = |own, reply: fn() -> Vec<Step>| {
                with_own_work(own, || block_on(async { restart(a_unit(unit, reply).await, unit).await }))
            };
            for lost in LOST {
                let in_an_hour = lost(Instant::now() + HOUR);
                assert_eq!(run(in_an_hour, || panic!("restarted")), OWN_JOB_MAY_RUN, "{unit:?}");
                // Later both ways are open again.
                let error = run(lost(Instant::now()), || done(1, ""));
                assert!(error.starts_with(GATEWAY), "{unit:?}: {error}");
            }
        }
    }

    #[test]
    fn no_job_starts_on_a_unit_that_may_be_going_down() {
        let dir = std::env::temp_dir().join(format!("idi-reboot-accepted-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        // systemd can still be stopping services when the connection is gone.
        let accepted: fn() -> Vec<Step> = || {
            assert!(Following::start().is_err());
            done(0, "IDI_ACCEPTED\nIDI_STILL_UP\n")
        };
        let gone: fn() -> Vec<Step> = || vec![Step::Disconnect];
        for (unit, reply, says) in [
            (UnitFamily::Entrynav2, accepted, "accepted the restart"),
            (UnitFamily::Entrynav2, gone, "is restarting"),
            (UnitFamily::Nbt, gone, "is restarting"),
            (UnitFamily::Nbtevo, gone, "is restarting"),
        ] {
            with_own_work(OwnWork::NONE, || {
                block_on(async {
                    let params = a_unit(unit, reply).await;
                    let result = reboot_unit(params, unit, None, &logger).await.unwrap();
                    assert!(result.message.contains(says), "{}", result.message);
                });
                assert!(Following::start().is_err(), "{unit:?}: {says}");
            });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ssh_restart_that_nobody_waits_for_still_keeps_jobs_away() {
        let dir = std::env::temp_dir().join(format!("idi-reboot-dropped-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        with_own_work(OwnWork::NONE, || {
            block_on(async {
                let asked = std::sync::Arc::new(tokio::sync::Notify::new());
                let there = asked.clone();
                let unit = entrynav2(move || {
                    there.notify_one();
                    vec![Step::Wait(Duration::from_secs(60))]
                })
                .await;
                tokio::select! {
                    _ = reboot_unit(unit, UnitFamily::Entrynav2, None, &logger) => panic!("no answer yet"),
                    _ = asked.notified() => {}
                }
            });
            assert!(Following::start().is_err());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The gateway is asked because the unit is still up after the command. That is no sign that it stays up.
    #[test]
    fn a_gateway_that_does_not_help_does_not_let_jobs_start() {
        let run = |reply: fn() -> Vec<Step>, may_start| {
            let error = block_on(async { restart(entrynav2(reply).await, UnitFamily::Entrynav2).await });
            assert_eq!(Following::start().is_ok(), may_start, "{error}");
            // The way out if nothing happens.
            assert!(Restarting::start().is_ok());
            error
        };
        // `systemctl` failed and `reboot` took it.
        let took_it: fn() -> Vec<Step> = || done(0, "IDI_STILL_UP\n");
        with_own_work(OwnWork::NONE, || assert!(run(took_it, false).starts_with(GATEWAY)));
        with_own_work(OwnWork::NONE, || {
            let gateway = std::net::TcpListener::bind("127.0.0.1:6801").unwrap();
            let car = std::thread::spawn(move || {
                let mut link = gateway.accept().unwrap().0;
                link.read_exact(&mut [0; 10]).unwrap();
                link.write_all(&hsfz_frame(0x0001, &[0x63, 0xF4, 0x7F, 0x11, 0x22])).unwrap();
            });
            assert!(run(took_it, false).starts_with("Head unit refused reset"));
            car.join().unwrap();
        });
        // Both commands failed and the unit is still up: nothing holds the jobs back.
        with_own_work(OwnWork::NONE, || assert!(run(|| done(1, ""), true).starts_with(GATEWAY)));
    }

    #[test]
    fn a_reset_that_nobody_waits_for_still_keeps_jobs_away() {
        let dir = std::env::temp_dir().join(format!("idi-reboot-gateway-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        with_own_work(OwnWork::NONE, || {
            // This computer is the gateway.
            let gateway = std::net::TcpListener::bind("127.0.0.1:6801").unwrap();
            let (arrived, request) = tokio::sync::oneshot::channel();
            let (answer, may_answer) = std::sync::mpsc::channel();
            let car = std::thread::spawn(move || {
                let mut link = gateway.accept().unwrap().0;
                link.read_exact(&mut [0; 10]).unwrap();
                arrived.send(()).unwrap();
                may_answer.recv().unwrap();
                link.write_all(&hsfz_frame(0x0001, &[0x63, 0xF4, 0x51, 0x01])).unwrap();
            });
            block_on(async {
                tokio::select! {
                    _ = reboot_unit(None, UnitFamily::Nbt, Some("127.0.0.1".into()), &logger) => panic!("no answer yet"),
                    _ = request => {}
                }
                // The command is dropped here. Its task still talks to the gateway.
                assert!(Following::start().is_err());
                answer.send(()).unwrap();
            });
            car.join().unwrap();
            // The end of `block_on` waited for the task. The head unit took the reset and can still be up.
            assert!(Following::start().is_err());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_busy_entrynav2_is_neither_restarted_nor_reset() {
        let run = |own, answer: &'static str| {
            with_own_work(own, || {
                block_on(async {
                    let (port, seen) = listen(move |command| match command {
                        c if c.starts_with("uname") => done(
                            0,
                            "Linux entrynav 3.8.13 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\nIDI_ANSWER_END\n",
                        ),
                        c if c.contains("job_running && echo @@busy") => done(0, answer),
                        c if c.contains("systemctl reboot") => done(1, ""),
                        _ => done(0, ""),
                    })
                    .await;
                    let error = restart(at_port(port), UnitFamily::Entrynav2).await;
                    let asked = seen.commands.lock().unwrap().iter().any(|c| c.contains("systemctl reboot"));
                    (error, asked)
                })
            })
        };
        let (error, asked) = run(OwnWork::NONE, "@@busy\n@@end\n");
        assert!(error.contains("still installing or removing") && !asked, "{error}");
        let (error, asked) = run(OwnWork::NONE, "@@any\n");
        assert!(error.contains("did not say whether") && !asked, "{error}");
        // This app starts a job at this moment. The unit cannot know that yet.
        let (error, asked) = run(OwnWork { jobs: 1, ..OwnWork::NONE }, "@@end\n");
        assert!(error == OWN_JOB_MAY_RUN && !asked, "{error}");
        // The unit says that a lost job is over: both ways are open.
        let [lost_job, lost_command] = LOST.map(|lost| lost(Instant::now() + HOUR));
        let (error, asked) = run(lost_job, "@@end\n");
        assert!(error.starts_with(GATEWAY) && asked, "{error}");
        // It knows nothing about a command on another unit, and the gateway cannot tell them apart.
        let (error, asked) = run(lost_command, "@@end\n");
        assert!(error == OWN_JOB_MAY_RUN && asked, "{error}");
    }

    const SSH_FAMILIES: [UnitFamily; 4] =
        [UnitFamily::Entrynav2, UnitFamily::Nbt, UnitFamily::Nbtevo, UnitFamily::NbtevoId4];

    /// The app without its window.
    fn app(name: &str) -> (AppState, PathBuf) {
        let dir = std::env::temp_dir().join(format!("idi-{name}-{}", std::process::id()));
        let state = AppState {
            logger: Logger::new(dir.join("logs")),
            pending_update: Default::default(),
            cache_dir: dir.join("cache"),
            tools_dir: dir.join("tools"),
            http_client: reqwest::Client::new(),
            release_cache: ReleaseCache::default(),
        };
        (state, dir)
    }

    /// Answers of a head unit with no package on it.
    fn empty_unit(unit: UnitFamily, command: &str) -> Vec<Step> {
        done(0, match unit {
            UnitFamily::Entrynav2 if command.starts_with("uname") => {
                "Linux entrynav 3.8.13 armv7l GNU/Linux\nHAS_EN2\nIDI_ANSWER_END\n"
            }
            UnitFamily::Entrynav2 => "@@end\n",
            UnitFamily::Nbt => "QNX hu 6.5.0 x86pc x86\nQNX\nHAS_NBT_RW\nOK_HMI\nIDI_ANSWER_END\n",
            UnitFamily::NbtevoId4 => "QNX hu-jacinto 6.5.0 J5 armle\nHAS_ID4\nHAS_DATA\nHAS_DECODER\nIDI_ANSWER_END\n",
            _ => "QNX hu-omap 6.5.0 omap armle\nHAS_ID5\nS=QNX\nN=hu-omap\nEVO_ID5\nIDI_ANSWER_END\n",
        })
    }

    /// Installs a package that is in the cache already, or one that cannot be downloaded.
    async fn install(app: &AppState, port: u16, unit: UnitFamily, cached: bool) -> Result<OperationResult, String> {
        let (package, name, data) = match unit {
            UnitFamily::Entrynav2 => entrynav2::tests::small_package(),
            UnitFamily::Nbt => nbt::tests::small_package(),
            UnitFamily::NbtevoId4 => nbtevo_id4::tests::small_package(),
            _ => nbtevo::tests::small_package(),
        };
        let tag = if cached { "v1" } else { "v2" };
        if cached {
            let path = cache_path_for(&app.cache_dir, package, tag, name).unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, data).unwrap();
        }
        let release = serde_json::from_value(serde_json::json!({
            "package_id": package, "repo": "", "tag_name": tag, "name": "", "published_at": "",
            "channel": "stable", "html_url": "", "notes": "", "cached_locally": cached, "cached_path": null,
            "asset": { "name": name, "download_url": "", "size": 0, "sha256": null }
        }))
        .unwrap();
        install_ssh_package(at_port(port).unwrap(), unit, package.into(), release, app).await
    }

    async fn uninstall(app: &AppState, port: u16, unit: UnitFamily) -> Result<OperationResult, String> {
        let package = match unit {
            UnitFamily::Entrynav2 => "entrynav2_carplay",
            UnitFamily::Nbt => "nbt_valinet",
            UnitFamily::NbtevoId4 => "nbtevo_id4_aacp",
            _ => "nbtevo_aa",
        };
        uninstall_ssh_package(at_port(port).unwrap(), unit, package.into(), None, app).await
    }

    #[test]
    fn a_check_and_work_on_a_unit_keep_each_other_away() {
        let (app, dir) = app("check");
        let busy = "Not started: another installation, removal or check";
        with_own_work(OwnWork::NONE, || {
            block_on(async {
                for check_first in [true, false] {
                    let asked = std::sync::Arc::new(tokio::sync::Notify::new());
                    let there = asked.clone();
                    let (at_work, _) = listen(move |command| {
                        there.notify_one();
                        let mut steps = vec![Step::Wait(Duration::from_millis(50))];
                        steps.extend(empty_unit(UnitFamily::Nbt, command));
                        steps
                    })
                    .await;
                    let (other, seen) = listen(|command| empty_unit(UnitFamily::Nbt, command)).await;
                    let params = |port| at_port(port).unwrap();
                    let meanwhile = async {
                        asked.notified().await;
                        let check = check_installed(&params(other), &app.logger).await;
                        assert!(check.unwrap_err().starts_with(busy));
                        for refused in [install(&app, other, UnitFamily::Nbt, false).await, uninstall(&app, other, UnitFamily::Nbt).await] {
                            assert!(refused.unwrap_err().starts_with(busy));
                        }
                    };
                    let work = async {
                        if check_first {
                            check_installed(&params(at_work), &app.logger).await.map(|_| ())
                        } else {
                            uninstall(&app, at_work, UnitFamily::Nbt).await.map(|_| ())
                        }
                    };
                    let (done, ()) = tokio::join!(work, meanwhile);
                    done.unwrap();
                    assert!(seen.commands.lock().unwrap().is_empty());
                }
            });
        });
        // A unit that goes down gives half an answer.
        with_own_work(OwnWork { restarts: 1, ..OwnWork::NONE }, || {
            let refused = block_on(check_installed(&at_port(1).unwrap(), &app.logger)).unwrap_err();
            assert_eq!(refused, crate::units::own_work::UNIT_RESTARTS);
        });
        // A check that lost its unit has changed nothing, so nothing has to wait for it.
        with_own_work(OwnWork::NONE, || {
            block_on(async {
                let (port, _) = listen(|command| match command {
                    c if c.starts_with("uname") => empty_unit(UnitFamily::Nbt, c),
                    _ => vec![Step::Disconnect],
                })
                .await;
                assert!(check_installed(&at_port(port).unwrap(), &app.logger).await.is_err());
                assert!(!own_job_may_run(false) && Operation::start(UnitFamily::Nbt).is_ok());
            });
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_operation_is_refused_from_the_first_command_of_the_first_one() {
        let (app, dir) = app("second-operation");
        let all = SSH_FAMILIES.iter().flat_map(|unit| [(*unit, true), (*unit, false)]);
        for (first, installs) in all {
            for second in SSH_FAMILIES {
                let pages = format!("{first:?} installs: {installs}, {second:?}");
                with_own_work(OwnWork::NONE, || {
                    block_on(async {
                        let asked = std::sync::Arc::new(tokio::sync::Notify::new());
                        let there = asked.clone();
                        let (at_work, _) = listen(move |command| {
                            there.notify_one();
                            let mut steps = vec![Step::Wait(Duration::from_millis(50))];
                            steps.extend(empty_unit(first, command));
                            steps
                        })
                        .await;
                        let (other, seen) = listen(move |command| empty_unit(second, command)).await;
                        let meanwhile = async {
                            asked.notified().await;
                            for refused in [install(&app, other, second, false).await, uninstall(&app, other, second).await] {
                                let error = refused.unwrap_err();
                                assert!(error.starts_with("Not started: another installation, removal or check"), "{pages}: {error}");
                            }
                            assert!(seen.commands.lock().unwrap().is_empty(), "{pages}");
                        };
                        let work = async {
                            if installs {
                                let _ = install(&app, at_work, first, true).await;
                            } else {
                                let _ = uninstall(&app, at_work, first).await;
                            }
                        };
                        tokio::join!(work, meanwhile);
                        // Nothing stays behind, also when the first one failed.
                        assert!(!own_job_may_run(false), "{pages}");
                        let _ = uninstall(&app, other, second).await;
                        assert!(!seen.commands.lock().unwrap().is_empty(), "{pages}");
                    });
                });
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_operation_that_must_wait_does_nothing() {
        let (app, dir) = app("no-operation");
        let unlocker = OwnWork { unlockers: 1, ..OwnWork::NONE };
        let deck = OwnWork { decks: 1, ..OwnWork::NONE };
        let lost_deck = OwnWork { lost_deck_until: Some(Instant::now() + HOUR), ..OwnWork::NONE };
        let [lost_job, lost_command] = LOST.map(|lost| lost(Instant::now() + HOUR));
        // Only the EntryNav2 can be asked, and it says itself when a job still runs there.
        let entrynav2 = |unit| unit == UnitFamily::Entrynav2;
        for (own, says, starts) in [
            (unlocker, "SSH unlocker", (|_| false) as fn(UnitFamily) -> bool),
            (deck, "iDriveDeck installer", |_| false),
            (lost_deck, "end with Quit", |_| false),
            (lost_command, "lost contact", entrynav2),
            (lost_job, "", |_| true),
        ] {
            for unit in SSH_FAMILIES {
                with_own_work(own, || {
                    block_on(async {
                        let (port, seen) = listen(move |command| empty_unit(unit, command)).await;
                        let installed = install(&app, port, unit, false).await.unwrap_err();
                        let removed = uninstall(&app, port, unit).await;
                        let asked = !seen.commands.lock().unwrap().is_empty();
                        assert_eq!(asked, starts(unit), "{unit:?} {says}: {removed:?}");
                        assert_eq!(installed.starts_with("Not started: "), !asked, "{unit:?}: {installed}");
                        if !asked {
                            let removed = removed.unwrap_err();
                            assert!(installed.contains(says) && removed.contains(says), "{unit:?}: {removed}");
                        }
                    })
                });
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn after_a_lost_link_the_script_on_the_unit_keeps_its_folder() {
        let (app, dir) = app("lost-operation");
        with_own_work(OwnWork::NONE, || {
            block_on(async {
                let (port, seen) = listen(|command| match command {
                    c if c.contains("rm -rf ") => vec![Step::Disconnect],
                    c => empty_unit(UnitFamily::Nbtevo, c),
                })
                .await;
                uninstall(&app, port, UnitFamily::Nbtevo).await.unwrap_err();
                let commands = seen.commands.lock().unwrap().len();
                for unit in [UnitFamily::Nbt, UnitFamily::Nbtevo] {
                    for refused in [install(&app, port, unit, false).await, uninstall(&app, port, unit).await] {
                        let error = refused.unwrap_err();
                        assert!(error.ends_with("try again in 5 min."), "{unit:?}: {error}");
                    }
                }
                assert_eq!(seen.commands.lock().unwrap().len(), commands);
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
