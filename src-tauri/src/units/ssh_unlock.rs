use crate::core::archive::{extract_archive_from_path, write_entries_to_dir};
use crate::core::http::{download_verified_with_client, sha256_hex};
use crate::core::logger::Logger;
use crate::core::net::{
    discover_gateway_udp, gateway_read, parse_svk_swfl, verify_evo_007_family,
};
use crate::core::usb::write_verified_file;
use crate::units::own_work::Unlocker;
use crate::units::{detect_python3, OperationResult};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;

const LOG_SRC: &str = "ssh_unlock";

/// Standard BMW NBT software-update filename on FAT32 USB stick.
const NBT_USB_STICK_NAME: &str = "UPD12345.BIN";
const MIN_NBT_SSH_BIN_BYTES: usize = 512;
const MAX_NBT_SSH_BIN_BYTES: usize = 1024 * 1024; // 1 MB

/// Known SHA-256 of the public HU Tool NBT-SSH unlock file (never bundled; user supplies their own).
const KNOWN_HUTOOL_NBT_SSH_SHA256: &str =
    "7cb83e5524aa8921fa698e1cd21b4bac23c3110324196171866dfa1f6799d711";

const BAVARIAN_BASE_URL: &str = "https://ssh.bavarian-aa.uk/downloads";
const BAVARIAN_SHA256SUMS_URL: &str = "https://ssh.bavarian-aa.uk/downloads/SHA256SUMS";

/// Pinned Xayanix/nbt-evo-ssh-unlocker commit and the SHA-256 of each file that it needs. This version writes only
/// after the unit has reported its normal state, and can take a unit out of transport mode. Its author has tested
/// that part only without a head unit.
const XAYANIX_COMMIT: &str = "be3dec1c00c26774425afbae1b83d8b604a95fd6";
const XAYANIX_FILES: [(&str, &str); 3] = [
    (
        "nbt_optdebug_flash.py",
        "1c02cc60b63426b615ee5dda3f53535a0d65926c26ccb69a3e55baef79d6d2e3",
    ),
    (
        "nbt_ssh_unlock_gui.py",
        "b303d7d06702d262796fcea76a27f38055f09ea04125ef08eb8e6305773e8427",
    ),
    (
        "Start_SSH_Unlock.bat",
        "6bc500fcd5adcc1791da3a41c528c52a5dcd53cc32c91a24f0b067a1142d5dd3",
    ),
];

/// Validates that raw bytes look like a genuine BMW NBT software-update tar archive (`NBT_SSH.BIN`).
pub fn validate_nbt_ssh_bin_bytes(data: &[u8]) -> Result<(), String> {
    if data.is_empty() {
        return Err("NBT_SSH.BIN is empty.".into());
    }
    if data.len() < MIN_NBT_SSH_BIN_BYTES {
        return Err(format!(
            "NBT_SSH.BIN is too small ({} bytes; expected at least {MIN_NBT_SSH_BIN_BYTES} bytes).",
            data.len()
        ));
    }
    if data.len() > MAX_NBT_SSH_BIN_BYTES {
        return Err(format!(
            "NBT_SSH.BIN is too large ({} bytes; maximum allowed is 1 MB).",
            data.len()
        ));
    }
    if data.get(257..262) != Some(b"ustar") {
        return Err(
            "File is not a valid BMW NBT software-update archive (missing POSIX tar 'ustar' magic at offset 257)."
                .into(),
        );
    }
    Ok(())
}

fn is_ignored_os_usb_entry(name: &str) -> bool {
    name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case(".DS_Store")
        || name.eq_ignore_ascii_case(".Spotlight-V100")
        || name.eq_ignore_ascii_case(".fseventsd")
        || name.eq_ignore_ascii_case(".Trashes")
        || name.starts_with("._")
}

/// Validates a user-supplied `NBT_SSH.BIN` (we do NOT bundle it), copies it onto the USB drive as
/// `UPD12345.BIN`, and verifies the written file's SHA-256.
pub fn write_user_nbt_ssh_bin_to_usb(
    nbt_ssh_bin_path: &Path,
    usb_mount: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    if !nbt_ssh_bin_path.is_file() {
        return Err(format!(
            "Unlock file not found: {}",
            nbt_ssh_bin_path.display()
        ));
    }
    if !usb_mount.is_dir() {
        return Err(format!(
            "USB mount path is not a directory: {}",
            usb_mount.display()
        ));
    }

    let data = fs::read(nbt_ssh_bin_path)
        .map_err(|e| format!("Cannot read {}: {e}", nbt_ssh_bin_path.display()))?;
    validate_nbt_ssh_bin_bytes(&data)?;

    let expected_sha = sha256_hex(&data);
    logger.info(
        LOG_SRC,
        format!(
            "Validated user NBT_SSH.BIN ({} bytes, sha256 {expected_sha}).",
            data.len()
        ),
    );

    let mut details = vec![
        format!("Source: {}", nbt_ssh_bin_path.display()),
        format!("Size: {} bytes", data.len()),
        format!("SHA-256: {expected_sha}"),
    ];
    if expected_sha == KNOWN_HUTOOL_NBT_SSH_SHA256 {
        logger.info(
            LOG_SRC,
            "Matches known HU Tool NBT-SSH unlock file (opens SSH on port 31).",
        );
        details.push("Recognized HU Tool NBT-SSH unlock file.".into());
    } else if !data.windows(4).any(|w| w == b"sshd") {
        let warn = "Note: file does not reference 'sshd'. If SSH does not open on port 31, regenerate NBT_SSH.BIN in HU Tool.";
        logger.warn(LOG_SRC, warn);
        details.push(warn.into());
    }

    // NBT requires the update file to be alone on an empty FAT32 USB stick
    let others: Vec<String> = fs::read_dir(usb_mount)
        .map_err(|e| format!("Cannot read USB directory {}: {e}", usb_mount.display()))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !is_ignored_os_usb_entry(n))
        .collect();
    if !others.is_empty() {
        return Err(format!(
            "USB drive {} is not empty (found: {}). BMW NBT requires UPD12345.BIN to be alone on a FAT32 USB stick. Nothing was written or deleted.",
            usb_mount.display(),
            others.join(", ")
        ));
    }

    let dest = usb_mount.join(NBT_USB_STICK_NAME);
    write_verified_file(&dest, &data)?;

    details.push(format!("Written to: {}", dest.display()));
    logger.success(
        LOG_SRC,
        format!("USB stick ready: {} (SHA-256 verified).", dest.display()),
    );

    Ok(OperationResult {
        success: true,
        message: format!(
            "Wrote and verified {} on {}. Eject safely, insert in the NBT USB port, and run iDrive > Settings > Software Update (an error at the end is normal). Leave the stick in for 10 minutes with the ignition on, then restart the head unit with the stick still in: SSH opens on port 31. One owner needed 30 minutes, and some NBT software does not take the stick.",
            NBT_USB_STICK_NAME,
            usb_mount.display()
        ),
        verified: true,
        requires_reboot: false,
        host_key_fingerprint: None,
        details,
    })
}

/// Parses a standard `SHA256SUMS` file and returns the 64-char lowercase hex digest for `asset_name`.
pub fn parse_sha256sums(text: &str, asset_name: &str) -> Result<String, String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash_raw) = parts.next() else {
            continue;
        };
        let Some(file_raw) = parts.next() else {
            continue;
        };
        let hash = hash_raw.to_ascii_lowercase();
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let cleaned_name = file_raw
            .trim_start_matches('*')
            .trim_start_matches("./");
        let base_name = cleaned_name.rsplit('/').next().unwrap_or(cleaned_name);
        if cleaned_name == asset_name || base_name == asset_name {
            return Ok(hash);
        }
    }
    Err(format!(
        "Asset '{asset_name}' not found in official SHA256SUMS."
    ))
}

fn bavarian_asset_name_for_current_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "bavarian-ssh-client-macos.zip"
    } else if cfg!(target_os = "linux") {
        "bavarian-ssh-client-linux.zip"
    } else {
        "bavarian-ssh-client-windows.zip"
    }
}

/// Fetches official SHA256SUMS for Bavarian SSH Client, downloads and verifies the OS-specific ZIP,
/// unpacks safely into `tools_dir/bavarian-ssh-client/`, and launches it.
pub async fn launch_bavarian_ssh_client(
    client: &reqwest::Client,
    tools_dir: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let asset_name = bavarian_asset_name_for_current_os();
    logger.info(
        LOG_SRC,
        format!("Fetching official SHA256SUMS from {BAVARIAN_SHA256SUMS_URL}..."),
    );

    let resp = client
        .get(BAVARIAN_SHA256SUMS_URL)
        .send()
        .await
        .map_err(|e| format!("Failed fetching Bavarian SSH Client SHA256SUMS: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "HTTP {} while fetching {BAVARIAN_SHA256SUMS_URL}",
            resp.status()
        ));
    }
    let sums_text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading SHA256SUMS body: {e}"))?;
    let expected_sha = parse_sha256sums(&sums_text, asset_name)?;
    let pinned_sha = match asset_name {
        "bavarian-ssh-client-macos.zip" => Some("bbf622cd8a216f461c0a92d7bf9fb2edbe178dba9ae404c95cc8763de5e881f1"),
        "bavarian-ssh-client-linux.zip" => Some("e2ab32a76f4d217d395b8468adff6c08f5673da752ecbf7b2f38f7a469e9c311"),
        "bavarian-ssh-client-windows.zip" => Some("737c5f0dbcf48831fd4230d90b894ee3df8a7d69e8a62553393a92e8a7880369"),
        _ => None,
    };
    if let Some(pin) = pinned_sha {
        if expected_sha != pin {
            return Err(format!(
                "Bavarian SSH Client SHA-256 changed upstream ({expected_sha} != pinned v0.2.3 {pin}). Refused until verified."
            ));
        }
    }
    logger.info(
        LOG_SRC,
        format!("Verified pinned digest for {asset_name}: {expected_sha}"),
    );

    let download_url = format!("{BAVARIAN_BASE_URL}/{asset_name}");
    let zip_dest = tools_dir.join(asset_name);
    let (zip_path, actual_sha, from_cache) =
        download_verified_with_client(client, &download_url, &zip_dest, Some(&expected_sha))
            .await?;
    logger.info(
        LOG_SRC,
        format!(
            "{} {} (sha256 {actual_sha}).",
            if from_cache { "Using verified cached" } else { "Downloaded & verified" },
            zip_path.display()
        ),
    );

    let extract_dir = tools_dir.join("bavarian-ssh-client");
    let extract_dir_owned = extract_dir.clone();
    let written = tokio::task::spawn_blocking(move || {
        let entries = extract_archive_from_path(&zip_path)?;
        write_entries_to_dir(&entries, &extract_dir_owned)
    })
    .await
    .map_err(|e| format!("Archive extraction task failed: {e}"))??;

    let launched = launch_bavarian_binary(&extract_dir, &written)?;
    logger.success(
        LOG_SRC,
        format!("Launched Bavarian SSH Client: {}", launched.display()),
    );

    Ok(OperationResult {
        success: true,
        message: "Bavarian SSH Client verified and launched. Leave Car IP blank and click Enable SSH; SSH stays active until the head unit restarts.".into(),
        verified: true,
        requires_reboot: false,
        host_key_fingerprint: None,
        details: vec![
            format!("Asset: {asset_name}"),
            format!("SHA-256: {actual_sha}"),
            format!("Launched: {}", launched.display()),
        ],
    })
}

fn launch_bavarian_binary(extract_dir: &Path, written: &[PathBuf]) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        // Prefer .app bundle if present
        if let Some(app_bundle) = find_app_bundle(extract_dir) {
            set_macos_bundle_exec_bits(&app_bundle);
            Command::new("open")
                .arg(&app_bundle)
                .spawn()
                .map_err(|e| format!("Failed launching {}: {e}", app_bundle.display()))?;
            return Ok(app_bundle);
        }
        let bin = find_named_executable(written, "bavarian-ssh-client")
            .ok_or_else(|| "Could not find Bavarian SSH Client app or binary in extracted ZIP.".to_string())?;
        set_unix_executable(&bin);
        Command::new(&bin)
            .current_dir(extract_dir)
            .spawn()
            .map_err(|e| format!("Failed launching {}: {e}", bin.display()))?;
        return Ok(bin);
    }

    #[cfg(target_os = "linux")]
    {
        let bin = find_named_executable(written, "bavarian-ssh-client")
            .or_else(|| {
                written
                    .iter()
                    .find(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("AppImage"))
                    })
                    .cloned()
            })
            .ok_or_else(|| "Could not find Bavarian SSH Client executable in extracted ZIP.".to_string())?;
        set_unix_executable(&bin);
        Command::new(&bin)
            .current_dir(extract_dir)
            .spawn()
            .map_err(|e| format!("Failed launching {}: {e}", bin.display()))?;
        return Ok(bin);
    }

    #[cfg(target_os = "windows")]
    {
        let exe = written
            .iter()
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("bavarian-ssh-client.exe"))
            })
            .or_else(|| {
                written.iter().find(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                })
            })
            .cloned()
            .ok_or_else(|| "Could not find bavarian-ssh-client.exe in extracted ZIP.".to_string())?;
        Command::new(&exe)
            .current_dir(extract_dir)
            .spawn()
            .map_err(|e| format!("Failed launching {}: {e}", exe.display()))?;
        return Ok(exe);
    }
}

#[cfg(target_os = "macos")]
fn find_app_bundle(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.extension().and_then(|e| e.to_str()) == Some("app") {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(nested) = find_app_bundle(&p) {
                return Some(nested);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn set_macos_bundle_exec_bits(app_bundle: &Path) {
    let macos_dir = app_bundle.join("Contents").join("MacOS");
    if let Ok(rd) = fs::read_dir(&macos_dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                set_unix_executable(&e.path());
            }
        }
    }
}

#[cfg(unix)]
pub(super) fn set_unix_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(perms.mode() | 0o755);
        let _ = fs::set_permissions(path, perms);
    }
}

#[cfg(unix)]
fn find_named_executable(written: &[PathBuf], name: &str) -> Option<PathBuf> {
    written
        .iter()
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .cloned()
}

/// Opens an unlocker that writes to the head unit when its user says so, and restarts it before and after
/// that. A reset in the middle can leave a unit that does not start. Its process does all the work, so nothing
/// goes on after it has ended.
fn open_unlocker(command: Command, name: &str) -> Result<(), String> {
    let open = Unlocker::start()?;
    open_tool(command, name, move |_| drop(open))
}

/// Runs another program and calls `ended` when its process has ended.
pub(super) fn open_tool(
    mut command: Command,
    name: &str,
    ended: impl FnOnce(std::io::Result<std::process::ExitStatus>) + Send + 'static,
) -> Result<(), String> {
    let mut child = command.spawn().map_err(|e| format!("Failed to launch {name}: {e}"))?;
    std::thread::spawn(move || {
        ended(child.wait());
    });
    Ok(())
}

/// Gated launcher for `Xayanix/nbt-evo-ssh-unlocker` (`XAYANIX_COMMIT`).
/// FIRST performs the read-only HSFZ/UDS `22 F1 01` SVK check and immediately refuses if any SWFL
/// is not `007.xxx` BEFORE downloading or opening anything. The gate keeps out units that the tool cannot fit. It
/// does not make the others safe: owners of 007.xxx units had black screens too.
pub async fn launch_xayanix_evo_ssh_unlocker(
    client: &reqwest::Client,
    tools_dir: &Path,
    gateway_override: Option<&str>,
    logger: &Logger,
) -> Result<OperationResult, String> {
    // Said again in `Unlocker::start`, which counts. Here it leaves the gateway alone and saves the download.
    Unlocker::may_start()?;

    // 1. Resolve gateway and perform read-only UDS 22 F1 01 SVK check BEFORE any download
    let gw_ip: IpAddr = match gateway_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s
            .parse::<IpAddr>()
            .map_err(|e| format!("Invalid gateway IP '{s}': {e}"))?,
        None => {
            logger.info(
                LOG_SRC,
                "Discovering BMW HSFZ gateway via UDP 6811 (read-only)...",
            );
            let found = tokio::task::spawn_blocking(discover_gateway_udp)
                .await
                .map_err(|e| format!("Gateway discovery task failed: {e}"))?;
            IpAddr::V4(found.ok_or_else(|| {
                "No BMW HSFZ gateway found on ENET. Connect ENET cable, turn ignition on, or specify the gateway IP manually. Nothing was downloaded or opened."
                    .to_string()
            })?)
        }
    };

    logger.info(
        LOG_SRC,
        format!("Reading NBT EVO SVK software versions via {gw_ip}:6801 (UDS 22 F1 01, read-only)..."),
    );
    let resp = tokio::task::spawn_blocking(move || gateway_read(gw_ip, 0x63, &[0x22, 0xF1, 0x01]))
        .await
        .map_err(|e| format!("HSFZ read task failed: {e}"))??;

    if resp.len() < 3 || resp[..3] != [0x62, 0xF1, 0x01] {
        return Err(format!(
            "Head unit did not return a valid SVK response ({:02X?}). Refused to prevent bricking. Nothing was downloaded or opened.",
            &resp[..resp.len().min(3)]
        ));
    }

    let swfl = parse_svk_swfl(&resp[3..])?;
    let swfl_list: Vec<String> = swfl
        .iter()
        .map(|(a, b, c)| format!("{a:03}.{b:03}.{c:03}"))
        .collect();
    logger.info(
        LOG_SRC,
        format!("Detected SWFL versions: {}", swfl_list.join(", ")),
    );

    if let Err(reason) = verify_evo_007_family(&swfl) {
        logger.error(LOG_SRC, &reason);
        return Err(format!(
            "BRICK PREVENTION REFUSAL: {reason} Nothing was downloaded or opened."
        ));
    }
    logger.success(
        LOG_SRC,
        "SVK check passed: all SWFL parts are in the 007.xxx family. This is no proof that the unlocker works on this unit.",
    );

    // 2. Download and SHA-256 verify all 3 pinned files
    let tool_dir = tools_dir.join(format!("nbt-evo-ssh-unlocker-{XAYANIX_COMMIT}"));
    let mut details = vec![
        format!("Gateway: {gw_ip}"),
        format!("SWFL: {}", swfl_list.join(", ")),
        format!("Commit: {XAYANIX_COMMIT}"),
    ];

    for (filename, expected_sha) in XAYANIX_FILES {
        let url = format!(
            "https://raw.githubusercontent.com/Xayanix/nbt-evo-ssh-unlocker/{XAYANIX_COMMIT}/{filename}"
        );
        let dest = tool_dir.join(filename);
        let (_, actual_sha, from_cache) =
            download_verified_with_client(client, &url, &dest, Some(expected_sha)).await?;
        logger.info(
            LOG_SRC,
            format!(
                "{} {filename} (sha256 {actual_sha})",
                if from_cache { "Verified cached" } else { "Downloaded & verified" }
            ),
        );
        details.push(format!("{filename}: {actual_sha}"));
    }

    // 3. Launch nbt_ssh_unlock_gui.py using Python 3
    let python = tokio::task::spawn_blocking(detect_python3)
        .await
        .map_err(|e| format!("Python detection task failed: {e}"))?
        .ok_or_else(|| {
            "Python 3 is required to run Xayanix NBT-Evo SSH Unlocker (`nbt_ssh_unlock_gui.py`), but neither python3 nor py was found on PATH."
                .to_string()
        })?;
    let gui_script = tool_dir.join("nbt_ssh_unlock_gui.py");

    let mut cmd = Command::new(&python);
    if python == "py" {
        cmd.arg("-3");
    }
    cmd.arg(&gui_script).current_dir(&tool_dir);
    open_unlocker(cmd, &format!("{} via {python}", gui_script.display()))?;

    logger.success(
        LOG_SRC,
        format!("Launched {} via {python}.", gui_script.display()),
    );

    Ok(OperationResult {
        success: true,
        message: "NBT-Evo SSH Unlocker started. In its window press Detect, then Test. Go on only if Test finds the head unit in its normal state. The 007.xxx software is no guarantee: some owners had a black screen. If that happens, do not unlock or revert again: press Test, then Exit transport mode.".into(),
        verified: true,
        requires_reboot: false,
        host_key_fingerprint: None,
        details,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A branch or a short name could later lead to other files.
    #[test]
    fn the_unlocker_is_pinned_completely() {
        let hex = |text: &str, len: usize| text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        assert!(hex(XAYANIX_COMMIT, 40));
        for (file, sha) in XAYANIX_FILES {
            assert!(hex(sha, 64), "{file}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn nothing_else_is_started_while_the_unlocker_is_open() {
        use crate::releases::catalog::UnitFamily;
        use crate::units::own_work::{with_own_work, Operation, OwnWork, Restarting};
        let open = std::env::temp_dir().join(format!("idi-unlocker-{}", std::process::id()));
        fs::write(&open, "").unwrap();
        with_own_work(OwnWork::NONE, || {
            // It is not opened while the unit goes down.
            let restarting = Restarting::start().unwrap();
            assert!(open_unlocker(Command::new("true"), "x").unwrap_err().starts_with("Not started: "));
            drop(restarting);

            // It ends by itself too, so that a failed test leaves nothing behind.
            let wait = "i=0; while [ -e \"$0\" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done";
            let mut window = Command::new("sh");
            window.args(["-c", wait]).arg(&open);
            open_unlocker(window, "x").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(Restarting::start().err().unwrap().contains("close its window"));
            assert!(Operation::start(UnitFamily::Nbtevo).err().unwrap().contains("close its window"));
            assert!(open_unlocker(Command::new("true"), "x").unwrap_err().contains("close its window"));

            fs::remove_file(&open).unwrap();
            let closed = std::time::Instant::now();
            while Restarting::start().is_err() {
                assert!(closed.elapsed().as_secs() < 20);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(open_unlocker(Command::new("/no/such/program"), "x").unwrap_err().starts_with("Failed to launch x: "));
            assert!(Restarting::start().is_ok() && Operation::start(UnitFamily::Nbtevo).is_ok());
        });
    }

    #[test]
    fn the_gateway_is_left_alone_while_an_operation_runs() {
        use crate::releases::catalog::UnitFamily;
        use crate::units::own_work::{with_own_work, Operation, OwnWork};
        let dir = std::env::temp_dir().join(format!("idi-unlocker-refused-{}", std::process::id()));
        let logger = Logger::new(dir.join("logs"));
        with_own_work(OwnWork::NONE, || {
            crate::core::ssh::fake::block_on(async {
                let launch = || async {
                    let client = reqwest::Client::new();
                    launch_xayanix_evo_ssh_unlocker(&client, &dir, Some("no address"), &logger).await.unwrap_err()
                };
                let operation = Operation::start(UnitFamily::Nbtevo).unwrap();
                assert!(launch().await.starts_with("Not started: another installation, removal or check"));
                drop(operation);
                assert!(launch().await.starts_with("Invalid gateway IP 'no address'"));
            })
        });
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_sha256sums_formats() {
        let sample = "\
# Bavarian SSH Client checksums
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  bavarian-ssh-client-macos.zip
BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB *bavarian-ssh-client-linux.zip
cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  ./downloads/bavarian-ssh-client-windows.zip
notahash  bavarian-ssh-client-broken.zip
";
        assert_eq!(
            parse_sha256sums(sample, "bavarian-ssh-client-macos.zip").unwrap(),
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        );
        assert_eq!(
            parse_sha256sums(sample, "bavarian-ssh-client-linux.zip").unwrap(),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        );
        assert_eq!(
            parse_sha256sums(sample, "bavarian-ssh-client-windows.zip").unwrap(),
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
        );
        assert!(parse_sha256sums(sample, "bavarian-ssh-client-broken.zip").is_err());
        assert!(parse_sha256sums(sample, "missing.zip").is_err());
    }

    #[test]
    fn validates_nbt_ssh_bin_constraints() {
        assert!(validate_nbt_ssh_bin_bytes(&[]).is_err());
        assert!(validate_nbt_ssh_bin_bytes(&vec![0u8; 100]).is_err());
        assert!(validate_nbt_ssh_bin_bytes(&vec![0u8; 1024]).is_err()); // missing ustar

        let mut oversized = vec![0u8; MAX_NBT_SSH_BIN_BYTES + 1];
        oversized[257..262].copy_from_slice(b"ustar");
        assert!(validate_nbt_ssh_bin_bytes(&oversized).is_err());

        let mut valid = vec![0u8; 2048];
        valid[257..262].copy_from_slice(b"ustar");
        assert!(validate_nbt_ssh_bin_bytes(&valid).is_ok());
    }

    #[test]
    fn writes_and_verifies_user_nbt_ssh_bin_to_usb() {
        let base = std::env::temp_dir().join(format!("nbt-ssh-usb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let usb = base.join("usb");
        let logs = base.join("logs");
        fs::create_dir_all(&usb).unwrap();
        let logger = Logger::new(logs);

        // OS metadata files should be ignored
        fs::write(usb.join(".DS_Store"), b"mac").unwrap();

        let mut valid = vec![0u8; 2048];
        valid[257..262].copy_from_slice(b"ustar");
        valid[600..604].copy_from_slice(b"sshd");
        let src = base.join("NBT_SSH.BIN");
        fs::write(&src, &valid).unwrap();

        let res = write_user_nbt_ssh_bin_to_usb(&src, &usb, &logger).unwrap();
        assert!(res.success && res.verified);
        assert_eq!(fs::read(usb.join(NBT_USB_STICK_NAME)).unwrap(), valid);

        // Non-empty USB stick (now containing UPD12345.BIN) should be refused
        let err = write_user_nbt_ssh_bin_to_usb(&src, &usb, &logger).unwrap_err();
        assert!(err.contains("not empty"));

        let _ = fs::remove_dir_all(&base);
    }
}
