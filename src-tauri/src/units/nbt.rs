use crate::core::archive::{extract_archive_from_path, ArchiveEntry};
use crate::core::http::sha256_hex;
use crate::core::logger::Logger;
use crate::core::ssh::{posix_cksum, SshAuth, SshSession};
use crate::core::usb::write_verified_file;
use crate::releases::catalog::UnitFamily;
use crate::units::own_work::{Changing, Operation};
use crate::units::{
    complete_answer, detect_python3, parse_df_avail_kb, probe_ssh_unit, safe_segment,
    OperationResult, SshConnectionParams,
};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::time::Duration;

const LOG_SRC: &str = "nbt";
const RT_DIR: &str = "/var/opt/hmi/data/rw/NbtAndroidAutoRT";
const PLUGIN_DIR: &str = "/var/opt/hmi/data/rw/Plugins/NbtAndroidAuto";
/// valinet/nbt-aacp since 2026-12: the package waits here and the unit puts it in place at its next start.
const UPDATE_DIR: &str = "/var/opt/hmi/data/rw/NbtAndroidAutoUpdate";
/// A loader that applies what waits in `UPDATE_DIR` names that folder; older loaders do not.
const UPDATE_MARK: &[u8] = b"NbtAndroidAutoUpdate";
/// Optional SRM files (for units without REMOTE_HMI coding). Like upstream's default, never installed here.
const SRM_GUARD: &str = "/var/opt/sys/libnbt_aa_guard.so";
const SRM_FILES: [&str; 2] = [SRM_GUARD, "/var/opt/sys/srm.cfg"];
/// SSH can answer on a board of the NBT that has no HMI data. Files written there would do nothing, and
/// what is missing there says nothing about the installation.
const NO_HMI_DATA: &str = "This is an NBT, but the board that answers over SSH has no HMI data folder (/var/opt/hmi/data/rw). \
     If iDrive is still starting, wait 2 minutes and try again. Nothing was changed.";
const USB_UPDATE_NAME: &str = "UPD12345.BIN";
const SLOT_INFO: &str = "/fs/ram3/nbt-aa-slot-info";
const SLOT_LINK: &str = "/fs/ram3/nbt-aa-slot";
const SLOT_MARK: &str = "unproven";
const SLOT_PROVEN: &str = "proven";
const MARGIN_KB: u64 = 30 * 1024;
const MAX_USB_BIN_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
struct ManifestFile {
    target_template: String,
    mode: String,
    data: Vec<u8>,
}

#[derive(Debug, Clone)]
enum ValidatedNbtPayload {
    SlotManifest {
        version: String,
        files: Vec<ManifestFile>,
        /// The package's loader applies a staged package itself (see `UPDATE_DIR`).
        staged: bool,
    },
    DirectFiles {
        plugin_files: Vec<(String, Vec<u8>, bool)>,
        runtime_files: Vec<(String, Vec<u8>, bool)>,
    },
}

/// How long the services take to stop.
const STOPPING: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });

/// Files in `RT_DIR` that belong to the slots or the user's settings, not to an old package.
const RT_KEEP: [&str; 3] = ["slot", "vid.dpi", "disabled"];

/// Quoted paths in `RT_DIR` with the names of the files that now live in `slot_dir`, except those
/// that this package installs into `RT_DIR` itself.
fn pre_slot_files(slot_dir: &str, installed: &[String]) -> Result<Vec<String>, String> {
    let names: BTreeSet<&str> = installed
        .iter()
        .filter_map(|path| path.strip_prefix(slot_dir)?.strip_prefix('/'))
        .filter(|rest| !rest.contains('/') && !RT_KEEP.contains(rest))
        .chain(["VERSION"])
        .collect();
    names
        .into_iter()
        .map(|name| format!("{RT_DIR}/{name}"))
        .filter(|path| !installed.contains(path))
        .map(|path| quote_nbt_path(&path))
        .collect()
}

fn safe_nbt_path(p: &str) -> bool {
    let inside = [RT_DIR, PLUGIN_DIR, SLOT_LINK, UPDATE_DIR]
        .iter()
        .any(|d| p == *d || p.starts_with(&format!("{d}/")));
    inside && p.len() > 1 && p[1..].split('/').all(safe_segment)
}

fn quote_nbt_path(p: &str) -> Result<String, String> {
    if safe_nbt_path(p) {
        Ok(format!("'{p}'"))
    } else {
        Err(format!(
            "Refused unsafe NBT target path (outside allowed plugin/runtime directories): {p}"
        ))
    }
}

fn is_valid_octal_mode(mode: &str) -> bool {
    !mode.is_empty() && mode.len() <= 4 && mode.bytes().all(|b| (b'0'..=b'7').contains(&b))
}

fn parse_cksum_output(out: &str) -> HashMap<String, (u32, usize)> {
    out.lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let (crc, rest) = l.split_once(char::is_whitespace)?;
            let rest = rest.trim_start();
            let (size, path) = rest.split_once(char::is_whitespace)?;
            Some((
                path.trim().to_string(),
                (crc.parse().ok()?, size.parse().ok()?),
            ))
        })
        .collect()
}

/// Validates an NBT archive (`nbt_jayjay` or `nbt_valinet`) before establishing any SSH connection.
fn validate_nbt_archive(
    package_id: &str,
    archive_path: &Path,
) -> Result<ValidatedNbtPayload, String> {
    if package_id != "nbt_jayjay" && package_id != "nbt_valinet" {
        return Err(format!(
            "Unsupported NBT package '{package_id}'. Expected 'nbt_jayjay' or 'nbt_valinet'."
        ));
    }
    if !archive_path.is_file() {
        return Err(format!(
            "Archive file not found: {}",
            archive_path.display()
        ));
    }
    let entries = extract_archive_from_path(archive_path)?;
    validate_nbt_entries(package_id, entries)
}

fn validate_nbt_entries(
    package_id: &str,
    entries: Vec<ArchiveEntry>,
) -> Result<ValidatedNbtPayload, String> {
    if entries.is_empty() {
        return Err("Archive is empty; refusing to install.".into());
    }

    // 1. Check for slot-based manifest.json (standard JayJay3071/nbt-android-auto layout)
    if let Some(manifest_path) = entries
        .iter()
        .find(|e| e.path == "manifest.json" || e.path.ends_with("/manifest.json"))
        .map(|e| e.path.clone())
    {
        let base_prefix = manifest_path
            .rsplit_once('/')
            .map(|(p, _)| format!("{p}/"))
            .unwrap_or_default();

        let mut entry_map: HashMap<String, Vec<u8>> = entries
            .into_iter()
            .map(|e| (e.path, e.data))
            .collect();

        let manifest_data = entry_map
            .remove(&manifest_path)
            .ok_or_else(|| "manifest.json not found in archive.".to_string())?;
        let text = std::str::from_utf8(&manifest_data)
            .map_err(|_| "manifest.json is not valid UTF-8".to_string())?;
        let m: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("Invalid manifest.json: {e}"))?;

        if m["layout"].as_str() != Some("slots") {
            return Err(format!(
                "Unsupported manifest.json layout {:?}; expected 'slots'.",
                m["layout"]
            ));
        }

        let version = m["version"].as_str().unwrap_or("unknown").to_string();
        if version.is_empty() || !version.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("Invalid version string in manifest.json.".into());
        }

        let files_arr = m["files"]
            .as_array()
            .ok_or_else(|| "manifest.json is missing the 'files' array.".to_string())?;
        if files_arr.is_empty() {
            return Err("manifest.json contains no files.".into());
        }

        let mut files = Vec::with_capacity(files_arr.len());
        let mut has_plugin = false;
        let mut has_rt = false;
        let mut seen_targets = BTreeSet::new();

        for f in files_arr {
            let src = f["source"]
                .as_str()
                .ok_or("manifest.json entry missing 'source'")?;
            let target = f["target"]
                .as_str()
                .ok_or("manifest.json entry missing 'target'")?;
            let mode = f["mode"]
                .as_str()
                .ok_or("manifest.json entry missing 'mode'")?;
            let want_sha = f["sha256"]
                .as_str()
                .ok_or("manifest.json entry missing 'sha256'")?;

            if !src.split('/').all(safe_segment) || !is_valid_octal_mode(mode) {
                return Err(format!(
                    "Invalid manifest.json entry: source='{src}', mode='{mode}'"
                ));
            }
            if SRM_FILES.contains(&target) {
                continue;
            }
            let sample_target = target.replace("{slot}", &format!("{RT_DIR}/slot-a"));
            if !safe_nbt_path(&sample_target) {
                return Err(format!(
                    "Refused archive: manifest target '{target}' escapes allowed NBT directories."
                ));
            }
            if !seen_targets.insert(sample_target.clone()) {
                return Err(format!("Duplicate target in manifest.json: {target}"));
            }
            if sample_target.starts_with(&format!("{PLUGIN_DIR}/")) {
                has_plugin = true;
            } else if sample_target.starts_with(&format!("{RT_DIR}/")) {
                has_rt = true;
            }

            let lookup = format!("{base_prefix}{src}");
            let data = entry_map
                .remove(&lookup)
                .or_else(|| entry_map.remove(src))
                .ok_or_else(|| format!("Manifest references missing file '{src}' in archive."))?;

            let got_sha = sha256_hex(&data);
            if got_sha != want_sha.to_ascii_lowercase() {
                return Err(format!(
                    "SHA-256 mismatch for '{src}' inside archive (expected {want_sha}, got {got_sha})."
                ));
            }

            files.push(ManifestFile {
                target_template: target.to_string(),
                mode: mode.to_string(),
                data,
            });
        }

        if !has_plugin || !has_rt {
            return Err(
                "Incomplete NBT manifest: expected both plugin loader files and runtime slot files."
                    .into(),
            );
        }

        let staged = files.iter().any(|f| {
            f.target_template == format!("{PLUGIN_DIR}/libNbtAndroidAuto.so") && names_update_dir(&f.data)
        });
        return Ok(ValidatedNbtPayload::SlotManifest { version, files, staged });
    }

    // 2. Direct NBT plugin/runtime archive (e.g., valinet/nbt-aacp or classic layout)
    let has_usb_bin = entries.iter().any(|e| is_upd_bin_name(&e.path));
    let has_python_only = entries.iter().any(|e| e.path.ends_with(".py"));

    let mut plugin_files = Vec::new();
    let mut runtime_files = Vec::new();
    let mut has_manifest_or_so = false;

    for e in entries {
        let lower = e.path.to_ascii_lowercase();
        let file_name = e.path.rsplit('/').next().unwrap_or(&e.path).to_string();
        if !safe_segment(&file_name) {
            continue;
        }
        // Reject obvious wrong-platform archives (e.g. EntryNav2 armhf scripts/binaries)
        if lower.contains("entrynav2") || lower.contains("armhf") {
            return Err(
                "Refused archive: looks like an EntryNav2 package, not an NBT (iDrive 4) package."
                    .into(),
            );
        }

        let is_nbt_plugin = lower.ends_with(".manifest")
            || (lower.ends_with(".so")
                && (lower.contains("nbt")
                    || lower.contains("androidauto")
                    || lower.contains("aacp")
                    || lower.contains("plugin")));
        let is_nbt_runtime = lower.ends_with("boot.sh")
            || lower.ends_with("native_service")
            || lower.ends_with("nbt_cluster")
            || lower.contains("nbtandroidautort/")
            || lower.contains("nbt-aacp/");

        if is_nbt_plugin {
            has_manifest_or_so = true;
            let exec = lower.ends_with(".so");
            plugin_files.push((file_name, e.data, exec));
        } else if is_nbt_runtime {
            let exec = lower.ends_with(".sh")
                || lower.ends_with(".so")
                || file_name == "native_service"
                || file_name == "nbt_cluster";
            runtime_files.push((file_name, e.data, exec));
        }
    }

    if has_manifest_or_so && (!plugin_files.is_empty() || !runtime_files.is_empty()) {
        return Ok(ValidatedNbtPayload::DirectFiles {
            plugin_files,
            runtime_files,
        });
    }

    if package_id == "nbt_valinet" && (has_usb_bin || has_python_only) {
        return Err(
            "This valinet/nbt-aacp archive is a USB/Python installer rather than a direct SSH payload. Use 'Prepare USB Stick' (prepare_nbt_valinet_usb) instead."
                .into(),
        );
    }

    Err(format!(
        "Unrecognized NBT archive for '{package_id}': missing payload/manifest.json and expected NBT plugin files (.manifest / lib*.so)."
    ))
}

fn names_update_dir(loader: &[u8]) -> bool {
    loader.windows(UPDATE_MARK.len()).any(|w| w == UPDATE_MARK)
}

/// The files of a staged package as `(path below UPDATE_DIR, mode, data)`, in upstream's order.
fn staged_entries(version: &str, files: &[ManifestFile]) -> Result<Vec<(String, String, Vec<u8>)>, String> {
    let mut out = Vec::with_capacity(files.len() + 1);
    for f in files {
        let t = f.target_template.as_str();
        let rel = if let Some(r) = t.strip_prefix("{slot}/") {
            format!("slot/{r}")
        } else if let Some(r) = t.strip_prefix(PLUGIN_DIR).and_then(|r| r.strip_prefix('/')) {
            format!("plugin/{r}")
        } else if let Some(r) = t.strip_prefix(RT_DIR).and_then(|r| r.strip_prefix('/')) {
            format!("rt/{r}")
        } else {
            return Err(format!("Refused archive: the unit's update service does not support target '{t}'."));
        };
        out.push((rel, f.mode.clone(), f.data.clone()));
    }
    out.push(("slot/version".into(), "644".into(), format!("{version}\n").into_bytes()));
    Ok(out)
}

/// Builds the iDrive "Software update" file (`UPD12345.BIN`) from a staged package, the same way as
/// `build_swip_update` in upstream's `nbt_aa_installer.py`.
fn build_usb_update(version: &str, files: &[ManifestFile]) -> Result<Vec<u8>, String> {
    const PREFIX: &str = "SWIP_000014AF_002_255_077.xml";
    const IDENT: &str = "423/114";
    const MTIME: u64 = 1_735_689_600; // 2025-01-01, as upstream

    fn header(kind: tar::EntryType, mode: u32, size: usize) -> Result<tar::Header, String> {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(kind);
        h.set_mode(mode);
        h.set_uid(0);
        h.set_gid(0);
        h.set_mtime(MTIME);
        h.set_size(size as u64);
        h.set_username("root").map_err(|e| e.to_string())?;
        h.set_groupname("root").map_err(|e| e.to_string())?;
        Ok(h)
    }
    let below_var = |p: &str| p.strip_prefix("/var/").unwrap_or(p).to_string();
    let update_root = below_var(UPDATE_DIR);

    let mut entries: Vec<(String, String, Vec<u8>)> = staged_entries(version, files)?
        .into_iter()
        .map(|(rel, mode, data)| (format!("{update_root}/{rel}"), mode, data))
        .collect();
    // The loader goes straight to its place: it is what applies the rest at the next start.
    for f in files.iter().filter(|f| f.target_template.starts_with(&format!("{PLUGIN_DIR}/"))) {
        entries.push((below_var(&f.target_template), f.mode.clone(), f.data.clone()));
    }
    // The request is last, so an interrupted update is never applied.
    entries.push((format!("{update_root}/request"), "644".into(), b"install auto\n".to_vec()));

    let io = |e: std::io::Error| format!("Cannot build the USB update file: {e}");
    let mut b = tar::Builder::new(Vec::new());
    let mut link = header(tar::EntryType::Symlink, 0o777, 0)?;
    b.append_link(&mut link, format!("{PREFIX}/{IDENT}"), "/var").map_err(io)?;
    let mut mark = header(tar::EntryType::Regular, 0o644, 0)?;
    b.append_data(&mut mark, PREFIX, std::io::empty()).map_err(io)?;
    for (path, mode, data) in &entries {
        let mode = u32::from_str_radix(mode, 8).map_err(|e| format!("Invalid mode '{mode}': {e}"))?;
        let mut h = header(tar::EntryType::Regular, mode, data.len())?;
        b.append_data(&mut h, format!("{PREFIX}/{IDENT}/{path}"), data.as_slice()).map_err(io)?;
    }
    let mut out = b.into_inner().map_err(io)?;
    out.resize(out.len().next_multiple_of(10_240), 0); // tar's usual record size
    Ok(out)
}

fn is_upd_bin_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let upper = name.to_ascii_uppercase();
    upper.starts_with("UPD") && upper.ends_with(".BIN")
}

fn looks_like_bmw_update_tar(data: &[u8]) -> bool {
    data.len() >= 512 && data.len() <= MAX_USB_BIN_BYTES && data.get(257..262) == Some(b"ustar")
}

async fn nbt_preflight(session: &SshSession, logger: &Logger) -> Result<Vec<String>, String> {
    let cmd = "uname -s; uname -r; \
        test -d /var/opt/hmi/data/rw && echo OK_HMI; \
        test -x /opt/mm/bin/NmeCmdLine && echo OK_NME; \
        test -f /opt/mm/lib/cinemo/cinemo_classes.xml && echo OK_CINEMO; \
        test -f /opt/sys/lib/libsys_dsi_colibry.so.3 && echo OK_DSI; \
        test -e '/dev/DisplayManager:0' && echo OK_DM; \
        test -d /var/opt/hmi/data/rw/Plugins/NbtAad && echo AAD; \
        test -d /opt/hmi/ID5 && echo EVO_SIGN; \
        test -d /net/hu-omap && echo EVO_SIGN; echo IDI_ANSWER_END";
    let out = complete_answer(session.exec(cmd, Duration::from_secs(20)).await?)?.stdout;
    let has = |k: &str| out.lines().any(|l| l.trim() == k);

    if !has("QNX") {
        return Err("Refused: connected head unit is not QNX (expected original NBT iDrive 4).".into());
    }
    if has("EVO_SIGN") {
        return Err(
            "Refused: head unit shows NBT EVO (iDrive 5/6) markers (/opt/hmi/ID5 or /net/hu-omap). Do not install NBT iDrive 4 packages onto an NBT EVO."
                .into(),
        );
    }

    if !has("OK_HMI") {
        return Err(NO_HMI_DATA.into());
    }

    let mut warnings = Vec::new();
    for (flag, label, required) in [
        ("OK_NME", "Cinemo NmeCmdLine video decoder", true),
        ("OK_CINEMO", "Cinemo configuration", true),
        ("OK_DSI", "DSI library (iDrive controller)", false),
        ("OK_DM", "DisplayManager", false),
    ] {
        if !has(flag) {
            if required {
                return Err(format!(
                    "Unsupported head unit: required NBT component missing ({label})."
                ));
            }
            let msg = format!("Optional NBT component not detected: {label}");
            logger.warn(LOG_SRC, &msg);
            warnings.push(msg);
        }
    }
    if has("AAD") {
        let msg = "Another Android Auto plugin (NbtAad) is present; avoid running both simultaneously.".to_string();
        logger.warn(LOG_SRC, &msg);
        warnings.push(msg);
    }

    Ok(warnings)
}

async fn check_nbt_writable(session: &SshSession) -> Result<(), String> {
    let probe_file = quote_nbt_path(&format!("{RT_DIR}/.write-test"))?;
    let rt_q = quote_nbt_path(RT_DIR)?;
    let plugin_q = quote_nbt_path(PLUGIN_DIR)?;
    let wr = session
        .exec(
            &format!("mkdir -p {rt_q} {plugin_q} && touch {probe_file} && rm -f {probe_file} && echo OK_WRITE"),
            Duration::from_secs(15),
        )
        .await?;
    if !wr.stdout.contains("OK_WRITE") {
        return Err(
            "HMI data directory is not writable (read-only filesystem). Restart the head unit and retry."
                .into(),
        );
    }
    Ok(())
}

async fn check_nbt_free_space(session: &SshSession, needed_bytes: u64, logger: &Logger) -> Result<(), String> {
    let need_kb = needed_bytes / 1024 + MARGIN_KB;
    let out = session
        .exec("df -k /var/opt/hmi/data/rw 2>/dev/null", Duration::from_secs(15))
        .await?
        .stdout;
    if let Some(avail_kb) = parse_df_avail_kb(&out) {
        if avail_kb < need_kb {
            return Err(format!(
                "Insufficient space on NBT HMI partition: {} MB free, {} MB required. Nothing was written.",
                avail_kb / 1024,
                need_kb / 1024 + 1
            ));
        }
        logger.info(
            LOG_SRC,
            format!("HMI partition free space OK: {} MB available", avail_kb / 1024),
        );
    } else {
        logger.warn(
            LOG_SRC,
            "Could not parse free space on /var/opt/hmi/data/rw; proceeding with per-file verification.",
        );
    }
    Ok(())
}

async fn read_slot_state(session: &SshSession) -> Result<(Option<char>, char), String> {
    let out = session
        .exec(
            &format!("cat '{SLOT_INFO}' 2>/dev/null; echo '---'; cat '{RT_DIR}/slot' 2>/dev/null"),
            Duration::from_secs(15),
        )
        .await?
        .stdout;
    let (info, file) = out.split_once("---").unwrap_or((&out, ""));
    let running = info
        .lines()
        .find_map(|l| l.trim().strip_prefix("running="))
        .and_then(|r| r.chars().next())
        .filter(|c| *c == 'a' || *c == 'b');
    let selected = if file.trim().to_ascii_lowercase().starts_with('b') {
        'b'
    } else {
        'a'
    };
    Ok((running, selected))
}

async fn remote_cksums(session: &SshSession, paths: &[String]) -> Result<HashMap<String, (u32, usize)>, String> {
    let mut map = HashMap::new();
    for chunk in paths.chunks(30) {
        let mut quoted = Vec::with_capacity(chunk.len());
        for p in chunk {
            quoted.push(quote_nbt_path(p)?);
        }
        let out = session
            .exec(&format!("cksum {} 2>/dev/null", quoted.join(" ")), Duration::from_secs(20))
            .await?
            .stdout;
        map.extend(parse_cksum_output(&out));
    }
    Ok(map)
}

/// Uploads the loader and its manifest to a staging folder and swaps the folder in with one command.
async fn swap_plugin_folder(
    session: &SshSession,
    plugin_files: &[(String, String, Vec<u8>)],
    logger: &Logger,
) -> Result<(), String> {
    let staging = format!("{RT_DIR}/plugin.new");
    let backup = format!("{RT_DIR}/plugin.old");
    let prep_plug = session
        .exec(
            &format!("rm -rf '{staging}' '{backup}' && mkdir -p '{staging}'"),
            Duration::from_secs(15),
        )
        .await?;
    if prep_plug.exit_code != 0 {
        return Err(format!("Failed preparing plugin staging dir: {}", prep_plug.stderr));
    }
    for (path, mode, data) in plugin_files {
        let name = path.rsplit('/').next().unwrap_or(path);
        logger.info(LOG_SRC, format!("Staging plugin file {name} ({} bytes)...", data.len()));
        session.upload_verified_mode(&format!("{staging}/{name}"), data, Some(mode)).await?;
    }
    let swap = session
        .exec(
            &format!("(test ! -d '{PLUGIN_DIR}' || mv '{PLUGIN_DIR}' '{backup}') && mv '{staging}' '{PLUGIN_DIR}'"),
            Duration::from_secs(15),
        )
        .await?;
    if swap.exit_code != 0 {
        return Err(format!("Atomic plugin swap failed: {}", swap.stderr));
    }
    logger.success(
        LOG_SRC,
        "Plugin loader swapped atomically (previous copy backed up to plugin.old).",
    );
    Ok(())
}

/// Names in `listing` that belong to neither the package nor the slot's own bookkeeping.
fn stale_names(listing: &str, package_paths: &[String], slot_dir: &str) -> Vec<String> {
    let keep: BTreeSet<&str> = package_paths
        .iter()
        .filter_map(|p| p.strip_prefix(slot_dir)?.strip_prefix('/')?.split('/').next())
        .chain([SLOT_MARK, "version"])
        .collect();
    listing
        .split_whitespace()
        .filter(|n| safe_segment(n) && !keep.contains(n))
        .map(String::from)
        .collect()
}

async fn remove_stale_slot_files(
    session: &SshSession,
    slot_dir: &str,
    package_paths: &[String],
    logger: &Logger,
) -> Result<(), String> {
    let listing = session
        .exec(&format!("ls {}", quote_nbt_path(slot_dir)?), Duration::from_secs(15))
        .await?
        .stdout;
    for name in stale_names(&listing, package_paths, slot_dir) {
        logger.info(LOG_SRC, format!("Removing {name} (not part of this package)"));
        let _ = session
            .exec(
                &format!("rm -rf {}", quote_nbt_path(&format!("{slot_dir}/{name}"))?),
                Duration::from_secs(20),
            )
            .await;
    }
    Ok(())
}

/// valinet/nbt-aacp's install since 2026-12: the whole package waits in `UPDATE_DIR`, only the loader
/// goes in place now, and the request that makes the unit apply it is written last.
async fn install_staged(
    session: &SshSession,
    version: &str,
    files: &[ManifestFile],
    logger: &Logger,
) -> Result<(), String> {
    let staged = staged_entries(version, files)?;
    let total: u64 = staged.iter().map(|(_, _, d)| d.len() as u64).sum();
    // The unit copies the staged files into the slot, so both copies must fit for a moment.
    check_nbt_free_space(session, total * 2, logger).await?;

    let prep = session
        .exec(
            &format!("chmod 700 '{RT_DIR}'; rm -rf '{UPDATE_DIR}' && mkdir -p '{UPDATE_DIR}'"),
            Duration::from_secs(20),
        )
        .await?;
    if prep.exit_code != 0 {
        return Err(format!("Failed preparing {UPDATE_DIR}: {}", prep.stderr));
    }
    for (rel, mode, data) in &staged {
        logger.info(LOG_SRC, format!("Uploading {rel} ({} bytes)...", data.len()));
        session.upload_verified_mode(&format!("{UPDATE_DIR}/{rel}"), data, Some(mode)).await?;
    }
    let plugin_files: Vec<(String, String, Vec<u8>)> = files
        .iter()
        .filter(|f| f.target_template.starts_with(&format!("{PLUGIN_DIR}/")))
        .map(|f| (f.target_template.clone(), f.mode.clone(), f.data.clone()))
        .collect();
    swap_plugin_folder(session, &plugin_files, logger).await?;
    session.upload_verified_mode(&format!("{UPDATE_DIR}/request"), b"install auto\n", Some("644")).await
}

/// Whether the installed package removes itself when asked (upstream's `reads_requests`).
async fn unit_reads_requests(session: &SshSession) -> Result<bool, String> {
    let guard = session
        .exec(&format!("test -f '{SRM_GUARD}'"), Duration::from_secs(15))
        .await?;
    if guard.exit_code == 0 {
        return Ok(true);
    }
    let loader = format!("{PLUGIN_DIR}/libNbtAndroidAuto.so");
    let present = session
        .exec(&format!("test -f '{loader}'"), Duration::from_secs(15))
        .await?;
    if present.exit_code != 0 {
        return Ok(false);
    }
    let data = session.download_bytes(&loader, Duration::from_secs(60)).await?;
    Ok(names_update_dir(&data))
}

pub async fn install_nbt(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    logger.info(
        LOG_SRC,
        format!(
            "Validating NBT archive {} for package '{package_id}'...",
            archive_path.display()
        ),
    );
    let pkg_owned = package_id.to_string();
    let path_owned = archive_path.to_path_buf();
    let payload = tokio::task::spawn_blocking(move || validate_nbt_archive(&pkg_owned, &path_owned))
        .await
        .map_err(|e| format!("Archive validation task failed: {e}"))??;
    logger.success(LOG_SRC, "Archive structure and checksums validated.");

    logger.info(
        LOG_SRC,
        format!("Connecting via SSH to {}@{}:{}...", params.user, params.host, params.port),
    );
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    let host_fp = session.host_key_fingerprint.clone();
    logger.info(LOG_SRC, format!("Connected. Host key: {host_fp}"));

    let probe = probe_ssh_unit(&session, UnitFamily::Nbt).await?;
    if !probe.matches_expected {
        return Err(format!(
            "Unit mismatch: expected NBT (iDrive 4), detected {:?} ({}). Installation aborted before writing.",
            probe.detected_unit, probe.os_info
        ));
    }

    let mut details = vec![
        format!("Package: {package_id}"),
        format!("Host key: {host_fp}"),
        format!("System: {}", probe.os_info),
    ];
    details.extend(nbt_preflight(&session, logger).await?);
    let work = Changing::start(operation, &session)?;
    write_nbt(&session, payload, package_id, details, logger).await.map_err(|e| work.explain(e))
}

/// The installation from its first change on.
async fn write_nbt(
    session: &SshSession,
    payload: ValidatedNbtPayload,
    package_id: &str,
    mut details: Vec<String>,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let host_fp = session.host_key_fingerprint.clone();
    check_nbt_writable(session).await?;

    match payload {
        ValidatedNbtPayload::SlotManifest { version, files, staged: true } => {
            install_staged(session, &version, &files, logger).await?;
            details.push(format!("Version: {version}"));
            details.push(format!("Staged {} files for the next start.", files.len()));
            Ok(OperationResult {
                success: true,
                message: format!(
                    "NBT package {version} uploaded and verified. Reboot the head unit: it installs the package at its next start. \
                     After an update, plug the phone in, hold BACK and tick the phone once under OPTION > Settings > Connections."
                ),
                verified: true,
                requires_reboot: true,
                host_key_fingerprint: Some(host_fp),
                details,
            })
        }
        ValidatedNbtPayload::SlotManifest { version, files, staged: false } => {
            let total_bytes: u64 = files.iter().map(|f| f.data.len() as u64).sum();
            check_nbt_free_space(session, total_bytes, logger).await?;

            let _ = session
                .exec(&format!("chmod 700 '{}'", RT_DIR), Duration::from_secs(10))
                .await;

            let (running, selected) = read_slot_state(session).await?;
            let target_slot = match running {
                Some('a') => 'b',
                Some('b') => 'a',
                _ => selected,
            };
            let slot_dir = format!("{RT_DIR}/slot-{target_slot}");
            logger.info(
                LOG_SRC,
                format!(
                    "Installing NBT {version} into slot {} (currently running: {})",
                    target_slot.to_ascii_uppercase(),
                    running.map_or("none".to_string(), |c| c.to_ascii_uppercase().to_string())
                ),
            );
            details.push(format!("Version: {version}"));
            details.push(format!("Target slot: {}", target_slot.to_ascii_uppercase()));

            let mut plugin_files = Vec::new();
            let mut runtime_files = Vec::new();
            for f in files {
                let resolved = f.target_template.replace("{slot}", &slot_dir);
                quote_nbt_path(&resolved)?;
                if resolved.starts_with(&format!("{PLUGIN_DIR}/")) {
                    plugin_files.push((resolved, f.mode, f.data));
                } else {
                    runtime_files.push((resolved, f.mode, f.data));
                }
            }

            // 1. Mark slot unproven before writing
            let mark_path = format!("{slot_dir}/{SLOT_MARK}");
            let proven_path = format!("{slot_dir}/{SLOT_PROVEN}");
            let prep = session
                .exec(
                    &format!(
                        "mkdir -p '{}' && touch '{}' && rm -f '{}'",
                        slot_dir, mark_path, proven_path
                    ),
                    Duration::from_secs(15),
                )
                .await?;
            if prep.exit_code != 0 {
                return Err(format!("Failed preparing slot {slot_dir}: {}", prep.stderr));
            }

            // 2. Skip unchanged files, upload changed files with cksum verification
            let rt_paths: Vec<String> = runtime_files.iter().map(|(p, _, _)| p.clone()).collect();
            let existing_sums = remote_cksums(session, &rt_paths).await?;
            let mut uploaded = 0usize;
            let mut skipped = 0usize;

            for (path, mode, data) in &runtime_files {
                let want = (posix_cksum(data), data.len());
                if existing_sums.get(path) == Some(&want) {
                    skipped += 1;
                    let _ = session
                        .exec(&format!("chmod {mode} '{path}'"), Duration::from_secs(10))
                        .await;
                    continue;
                }
                logger.info(LOG_SRC, format!("Uploading {} ({} bytes)...", path, data.len()));
                session
                    .upload_verified_mode(path, data, Some(mode))
                    .await?;
                uploaded += 1;
            }
            logger.info(
                LOG_SRC,
                format!("Slot files complete: {uploaded} uploaded & verified, {skipped} unchanged."),
            );

            // Files of another version in this slot: boot.sh would still start a program it finds.
            remove_stale_slot_files(session, &slot_dir, &rt_paths, logger).await?;

            // 3. Write version, clear unproven mark, activate slot
            session
                .upload_verified(
                    &format!("{slot_dir}/version"),
                    format!("{version}\n").as_bytes(),
                    false,
                )
                .await?;
            let unmark = session
                .exec(&format!("rm -f '{mark_path}'"), Duration::from_secs(15))
                .await?;
            if unmark.exit_code != 0 {
                return Err(format!("Failed to clear unproven marker: {}", unmark.stderr));
            }
            session
                .upload_verified(
                    &format!("{RT_DIR}/slot"),
                    format!("{target_slot}\n").as_bytes(),
                    false,
                )
                .await?;

            // 4. Atomically swap plugin loader directory with backup (plugin.old)
            swap_plugin_folder(session, &plugin_files, logger).await?;

            // Packages from before the slots kept their programs in RT_DIR itself. Upstream's installer
            // removes them once the new loader is in place; settings and logs stay.
            let old_files = pre_slot_files(&slot_dir, &rt_paths)?;
            let _ = session
                .exec(&format!("rm -f {}", old_files.join(" ")), Duration::from_secs(15))
                .await;

            // 5. Tidy flags (ensure vid.dpi exists, clear disabled flag)
            let _ = session
                .exec(
                    &format!(
                        "test -f '{RT_DIR}/vid.dpi' || echo 100 > '{RT_DIR}/vid.dpi'; \
                         rm -f '{RT_DIR}/disabled' '{SLOT_LINK}/{SLOT_MARK}'"
                    ),
                    Duration::from_secs(15),
                )
                .await;

            details.push(format!(
                "Uploaded {uploaded} runtime files ({skipped} unchanged) + {} plugin files.",
                plugin_files.len()
            ));
            Ok(OperationResult {
                success: true,
                message: format!(
                    "NBT package {version} installed into slot {} and verified. Reboot the head unit to activate.",
                    target_slot.to_ascii_uppercase()
                ),
                verified: true,
                requires_reboot: true,
                host_key_fingerprint: Some(host_fp),
                details,
            })
        }
        ValidatedNbtPayload::DirectFiles {
            plugin_files,
            runtime_files,
        } => {
            let total_bytes: u64 = plugin_files
                .iter()
                .chain(runtime_files.iter())
                .map(|(_, d, _)| d.len() as u64)
                .sum();
            check_nbt_free_space(session, total_bytes, logger).await?;

            // Backup existing plugin dir if present
            let staging = format!("{RT_DIR}/plugin.new");
            let backup = format!("{RT_DIR}/plugin.old");
            if !plugin_files.is_empty() {
                let prep = session
                    .exec(
                        &format!("rm -rf '{staging}' '{backup}' && mkdir -p '{staging}'"),
                        Duration::from_secs(15),
                    )
                    .await?;
                if prep.exit_code != 0 {
                    return Err(format!("Failed preparing plugin staging dir: {}", prep.stderr));
                }
                for (name, data, exec) in &plugin_files {
                    let staged = format!("{staging}/{name}");
                    logger.info(LOG_SRC, format!("Uploading plugin file {name} ({} bytes)...", data.len()));
                    session.upload_verified(&staged, data, *exec).await?;
                }
                let swap = session
                    .exec(
                        &format!("(test ! -d '{PLUGIN_DIR}' || mv '{PLUGIN_DIR}' '{backup}') && mv '{staging}' '{PLUGIN_DIR}'"),
                        Duration::from_secs(15),
                    )
                    .await?;
                if swap.exit_code != 0 {
                    return Err(format!("Atomic plugin swap failed: {}", swap.stderr));
                }
            }

            for (name, data, exec) in &runtime_files {
                let target = format!("{RT_DIR}/{name}");
                logger.info(LOG_SRC, format!("Uploading runtime file {name} ({} bytes)...", data.len()));
                session.upload_verified(&target, data, *exec).await?;
            }

            details.push(format!(
                "Uploaded {} plugin files and {} runtime files.",
                plugin_files.len(),
                runtime_files.len()
            ));
            Ok(OperationResult {
                success: true,
                message: format!(
                    "NBT package '{package_id}' installed and verified. Reboot the head unit to activate."
                ),
                verified: true,
                requires_reboot: true,
                host_key_fingerprint: Some(host_fp),
                details,
            })
        }
    }
}

/// Whether something of the NBT packages is on the unit. An error when this board cannot tell.
async fn is_nbt_installed(session: &SshSession) -> Result<bool, String> {
    let out = session
        .exec(
            &format!(
                "uname -s; test -d /opt/hmi/ID5 && echo EVO_SIGN; test -d /net/hu-omap && echo EVO_SIGN; \
                 test -d /var/opt/hmi/data/rw && echo OK_HMI; \
                 test -e '{RT_DIR}' && echo OURS; test -e '{PLUGIN_DIR}' && echo OURS; \
                 test -e '{SRM_GUARD}' && echo OURS; echo IDI_ANSWER_END"
            ),
            Duration::from_secs(15),
        )
        .await?;
    let check = complete_answer(out)?.stdout;
    let has = |k: &str| check.lines().any(|l| l.trim() == k);

    if !has("QNX") {
        return Err("Refused: connected head unit is not QNX.".into());
    }
    if has("EVO_SIGN") {
        return Err("Refused: head unit shows NBT EVO markers; aborting NBT uninstall.".into());
    }
    if !has("OK_HMI") {
        return Err(NO_HMI_DATA.into());
    }
    Ok(has("OURS"))
}

pub async fn uninstall_nbt(
    operation: &Operation,
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<OperationResult, String> {
    logger.info(
        LOG_SRC,
        format!("Connecting via SSH to {}@{}:{} for NBT uninstall...", params.user, params.host, params.port),
    );
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    let host_fp = session.host_key_fingerprint.clone();

    let probe = probe_ssh_unit(&session, UnitFamily::Nbt).await?;
    if !probe.matches_expected {
        return Err(format!(
            "Unit mismatch: expected NBT (iDrive 4), detected {:?} ({}). Uninstall aborted.",
            probe.detected_unit, probe.os_info
        ));
    }

    if !is_nbt_installed(&session).await? {
        logger.info(LOG_SRC, "NBT CarPlay/Android Auto is not installed on this unit.");
        return Ok(OperationResult {
            success: true,
            message: "Not installed: nothing to remove.".into(),
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: Some(host_fp),
            details: vec!["No NbtAndroidAutoRT or NbtAndroidAuto plugin directory found.".into()],
        });
    }

    let by_request = unit_reads_requests(&session).await?;
    let work = Changing::start(operation, &session)?;
    remove_nbt(&session, by_request, logger).await.map_err(|e| work.explain(e))
}

/// The removal from its first change on. `by_request`: the installed package removes itself.
async fn remove_nbt(session: &SshSession, by_request: bool, logger: &Logger) -> Result<OperationResult, String> {
    let host_fp = session.host_key_fingerprint.clone();
    logger.info(LOG_SRC, "Disabling and stopping NBT CarPlay/AA services...");
    if !by_request {
        let _ = session
            .exec(
                &format!("test -d '{RT_DIR}' && touch '{RT_DIR}/disabled'"),
                Duration::from_secs(10),
            )
            .await;
    }
    let _ = session
        .exec(
            "slay -f -Q -s TERM native_service; slay -f -Q -s TERM nbt_cluster; slay -f -Q -s TERM nbt_remote",
            Duration::from_secs(15),
        )
        .await;
    tokio::time::sleep(STOPPING).await;

    if by_request {
        session.upload_verified_mode(&format!("{UPDATE_DIR}/request"), b"uninstall\n", Some("644")).await?;
        let msg = "Removal requested. Reboot the head unit now: it removes NBT CarPlay/Android Auto at its next start.";
        logger.success(LOG_SRC, msg);
        return Ok(OperationResult {
            success: true,
            message: msg.into(),
            verified: true,
            requires_reboot: true,
            host_key_fingerprint: Some(host_fp.clone()),
            details: vec![format!("Host key: {host_fp}")],
        });
    }

    let _ = session
        .exec(
            &format!("rm -f '{SLOT_LINK}' '{SLOT_INFO}'"),
            Duration::from_secs(10),
        )
        .await;

    let mut details = vec![format!("Host key: {host_fp}")];
    for dir in [PLUGIN_DIR, RT_DIR, UPDATE_DIR] {
        let rm = session
            .exec(&format!("rm -rf '{dir}' 2>/dev/null; test ! -e '{dir}'"), Duration::from_secs(20))
            .await?;
        if rm.exit_code != 0 {
            return Err(format!("Could not remove {dir} from head unit."));
        }
        logger.info(LOG_SRC, format!("Removed {dir}"));
        details.push(format!("Removed {dir}"));
    }

    logger.success(LOG_SRC, "NBT CarPlay/Android Auto uninstalled successfully.");
    Ok(OperationResult {
        success: true,
        message: "NBT CarPlay/Android Auto removed. Reboot the head unit now.".into(),
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: Some(host_fp),
        details,
    })
}

/// Prepares a FAT32 USB stick for `valinet/nbt-aacp` (copies & verifies `UPD*.BIN` if present in the
/// archive or passed directly; if the archive requires Python script generation, explains clearly).
pub fn prepare_nbt_valinet_usb(
    archive_path: &Path,
    usb_mount: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    if !archive_path.is_file() {
        return Err(format!(
            "Archive or update file not found: {}",
            archive_path.display()
        ));
    }
    if !usb_mount.is_dir() {
        return Err(format!(
            "USB mount path is not a directory: {}",
            usb_mount.display()
        ));
    }

    let filename = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("payload");

    // Case 1: User directly supplied a pre-built UPD*.BIN file
    if filename.to_ascii_lowercase().ends_with(".bin") {
        let raw_bytes = fs::read(archive_path)
            .map_err(|e| format!("Cannot read {}: {e}", archive_path.display()))?;
        if !looks_like_bmw_update_tar(&raw_bytes) {
            return Err(format!(
                "{filename} is not a valid BMW NBT USB update file (missing tar 'ustar' header or invalid size)."
            ));
        }
        let target_name = if is_upd_bin_name(filename) {
            filename.to_ascii_uppercase()
        } else {
            "UPD12345.BIN".to_string()
        };
        return write_and_verify_usb_file(&raw_bytes, usb_mount, &target_name, logger);
    }

    // Case 2: Archive (.zip / .tar.gz / .tar)
    let entries = extract_archive_from_path(archive_path)?;
    if entries.is_empty() {
        return Err("Archive is empty.".into());
    }

    if let Some(upd_entry) = entries.iter().find(|e| is_upd_bin_name(&e.path)) {
        if !looks_like_bmw_update_tar(&upd_entry.data) {
            return Err(format!(
                "{} inside archive is not a valid BMW NBT USB update file (missing tar 'ustar' header).",
                upd_entry.path
            ));
        }
        let target_name = upd_entry
            .path
            .rsplit('/')
            .next()
            .unwrap_or("UPD12345.BIN")
            .to_ascii_uppercase();
        return write_and_verify_usb_file(&upd_entry.data, usb_mount, &target_name, logger);
    }

    // Case 3: current packages: build the update file here, as upstream's installer does
    let python_script = entries.iter().find(|e| e.path.ends_with(".py")).map(|e| e.path.clone());
    if entries.iter().any(|e| e.path.ends_with("payload/manifest.json")) {
        if let ValidatedNbtPayload::SlotManifest { version, files, staged: true } =
            validate_nbt_entries("nbt_valinet", entries)?
        {
            logger.info(LOG_SRC, format!("Building {USB_UPDATE_NAME} for version {version}..."));
            let update = build_usb_update(&version, &files)?;
            return write_and_verify_usb_file(&update, usb_mount, USB_UPDATE_NAME, logger);
        }
    }

    // Case 4: Archive contains Python generator scripts (valinet/nbt-aacp source/installer bundle)
    if let Some(script) = python_script {
        let python_note = match detect_python3() {
            Some(py) => format!("Python 3 was detected (`{py}`)."),
            None => "Python 3 was not found on PATH; install Python 3 first.".to_string(),
        };
        logger.warn(
            LOG_SRC,
            format!(
                "Archive {} contains Python script '{}' rather than a pre-built UPD*.BIN.",
                filename, script
            ),
        );
        return Err(format!(
            "This valinet/nbt-aacp archive does not contain a pre-built UPD*.BIN; it uses a Python generator script ('{}'). \
             {python_note} Unpack the archive and run its Python installer script to generate the USB update file, then select the resulting UPD*.BIN.",
            script
        ));
    }

    Err(format!(
        "Archive '{filename}' does not contain a BMW USB update file (UPD*.BIN) or a valinet/nbt-aacp Python installer."
    ))
}

fn write_and_verify_usb_file(
    data: &[u8],
    usb_mount: &Path,
    target_name: &str,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let actual_sha = sha256_hex(data);
    let dest = usb_mount.join(target_name);
    write_verified_file(&dest, data)?;

    logger.success(
        LOG_SRC,
        format!(
            "Wrote and verified {} ({} bytes, sha256 {actual_sha}).",
            dest.display(),
            data.len()
        ),
    );
    Ok(OperationResult {
        success: true,
        message: format!(
            "USB update {target_name} written and SHA-256 verified on {}. Eject safely and run iDrive > Settings > Software Update. \
             iDrive then shows an error such as \"Operation currently not available\": this is expected. Take the stick out, \
             lock the car, wait 10 to 30 minutes and switch the ignition on again.",
            usb_mount.display()
        ),
        verified: true,
        requires_reboot: false,
        host_key_fingerprint: None,
        details: vec![
            format!("File: {}", dest.display()),
            format!("Size: {} bytes", data.len()),
            format!("SHA-256: {actual_sha}"),
        ],
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::ssh::fake::{block_on, connect, done, listen, Step};
    use crate::units::own_work::{own_job_may_run, with_own_work, OwnWork, Restarting, UNIT_RESTARTS};
    use std::sync::{Arc, Mutex};
    use std::io::{Cursor, Write};

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            z.start_file(*name, opt).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn make_fake_tar_bin() -> Vec<u8> {
        let mut buf = vec![0u8; 1024];
        buf[257..262].copy_from_slice(b"ustar");
        buf
    }

    #[test]
    fn validates_good_jayjay_slot_manifest_archive() {
        let plugin_so = b"ELF_FAKE_PLUGIN";
        let boot_sh = b"#!/bin/sh\necho hi\n";
        let manifest = serde_json::json!({
            "layout": "slots",
            "version": "1.2.3",
            "files": [
                {
                    "source": "plugin/libNbtAndroidAuto.so",
                    "target": "/var/opt/hmi/data/rw/Plugins/NbtAndroidAuto/libNbtAndroidAuto.so",
                    "mode": "755",
                    "sha256": sha256_hex(plugin_so)
                },
                {
                    "source": "rt/boot.sh",
                    "target": "{slot}/boot.sh",
                    "mode": "755",
                    "sha256": sha256_hex(boot_sh)
                }
            ]
        })
        .to_string();

        let entries = vec![
            ArchiveEntry {
                path: "payload/manifest.json".into(),
                data: manifest.into_bytes(),
            },
            ArchiveEntry {
                path: "payload/plugin/libNbtAndroidAuto.so".into(),
                data: plugin_so.to_vec(),
            },
            ArchiveEntry {
                path: "payload/rt/boot.sh".into(),
                data: boot_sh.to_vec(),
            },
        ];

        let parsed = validate_nbt_entries("nbt_jayjay", entries).unwrap();
        match parsed {
            ValidatedNbtPayload::SlotManifest { version, files, staged } => {
                assert!(!staged);
                assert_eq!(version, "1.2.3");
                assert_eq!(files.len(), 2);
            }
            _ => panic!("expected SlotManifest"),
        }
    }

    /// A package shaped like valinet/nbt-aacp v2026.12.25: a loader that reads requests, plus SRM files.
    fn valinet_entries() -> Vec<ArchiveEntry> {
        slot_entries(b"ELF rw/NbtAndroidAutoUpdate/request")
    }

    fn slot_entries(loader: &[u8]) -> Vec<ArchiveEntry> {
        let files: [(&str, &str, &str, &[u8]); 6] = [
            ("plugin/libNbtAndroidAuto.so", "/var/opt/hmi/data/rw/Plugins/NbtAndroidAuto/libNbtAndroidAuto.so", "755", loader),
            ("plugin/NbtAndroidAuto.manifest", "/var/opt/hmi/data/rw/Plugins/NbtAndroidAuto/NbtAndroidAuto.manifest", "644", b"<m/>"),
            ("rt/wifi-firmware/a.bin", "/var/opt/hmi/data/rw/NbtAndroidAutoRT/wifi-firmware/a.bin", "644", b"fw"),
            ("slot/boot.sh", "{slot}/boot.sh", "755", b"#!/bin/sh\n"),
            ("srm/libnbt_aa_guard.so", "/var/opt/sys/libnbt_aa_guard.so", "755", b"guard"),
            ("srm/srm.cfg", "/var/opt/sys/srm.cfg", "644", b"cfg"),
        ];
        let list: Vec<_> = files
            .iter()
            .map(|(src, target, mode, data)| {
                serde_json::json!({ "source": src, "target": target, "mode": mode, "sha256": sha256_hex(data) })
            })
            .collect();
        let manifest = serde_json::json!({ "layout": "slots", "version": "9.9+CLEAN", "files": list });
        let mut entries = vec![ArchiveEntry {
            path: "pkg/payload/manifest.json".into(),
            data: manifest.to_string().into_bytes(),
        }];
        entries.extend(files.iter().map(|(src, _, _, data)| ArchiveEntry {
            path: format!("pkg/payload/{src}"),
            data: data.to_vec(),
        }));
        entries
    }

    /// The id, file name and content of a small package that passes the check.
    pub(crate) fn small_package() -> (&'static str, &'static str, Vec<u8>) {
        let entries = slot_entries(b"ELF");
        let files: Vec<(&str, &[u8])> = entries.iter().map(|e| (e.path.as_str(), e.data.as_slice())).collect();
        ("nbt_valinet", "package.zip", make_zip(&files))
    }

    #[test]
    fn valinet_package_is_staged_without_the_optional_srm_files() {
        let ValidatedNbtPayload::SlotManifest { version, files, staged } =
            validate_nbt_entries("nbt_valinet", valinet_entries()).unwrap()
        else {
            panic!("expected SlotManifest");
        };
        assert!(staged);
        let staged: Vec<String> = staged_entries(&version, &files).unwrap().into_iter().map(|e| e.0).collect();
        assert_eq!(
            staged,
            ["plugin/libNbtAndroidAuto.so", "plugin/NbtAndroidAuto.manifest", "rt/wifi-firmware/a.bin", "slot/boot.sh", "slot/version"]
        );
    }

    #[test]
    fn usb_update_writes_the_request_last() {
        let base = std::env::temp_dir().join(format!("nbt-valinet-swip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let usb = base.join("usb");
        fs::create_dir_all(&usb).unwrap();
        let logger = Logger::new(base.join("logs"));
        let entries = valinet_entries();
        let files: Vec<(&str, &[u8])> = entries.iter().map(|e| (e.path.as_str(), e.data.as_slice())).collect();
        let zip = base.join("valinet-python.zip");
        fs::write(&zip, make_zip(&files)).unwrap();

        prepare_nbt_valinet_usb(&zip, &usb, &logger).unwrap();
        let update = fs::read(usb.join("UPD12345.BIN")).unwrap();
        assert!(looks_like_bmw_update_tar(&update));
        let mut tar = tar::Archive::new(Cursor::new(update));
        let paths: Vec<String> = tar
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(paths[0], "SWIP_000014AF_002_255_077.xml/423/114");
        assert_eq!(
            paths.last().unwrap(),
            "SWIP_000014AF_002_255_077.xml/423/114/opt/hmi/data/rw/NbtAndroidAutoUpdate/request"
        );
        assert!(!paths.iter().any(|p| p.contains("opt/sys")));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn only_files_of_another_version_are_stale() {
        let slot = "/var/opt/hmi/data/rw/NbtAndroidAutoRT/slot-b";
        let package = vec![format!("{slot}/boot.sh"), format!("{RT_DIR}/carplay.oem-icon.png")];
        assert_eq!(
            stale_names(". .. boot.sh version unproven old_program\n", &package, slot),
            ["old_program"]
        );
    }

    #[test]
    fn only_old_copies_of_slot_files_are_removed_from_the_runtime_folder() {
        let slot = format!("{RT_DIR}/slot-b");
        let old_files = |names: &[&str]| pre_slot_files(&slot, &names.iter().map(|n| format!("{RT_DIR}/{n}")).collect::<Vec<_>>());
        let quoted = |names: &[&str]| Ok(names.iter().map(|n| format!("'{RT_DIR}/{n}'")).collect::<Vec<_>>());
        // Files below a folder of the slot, the slots' own files and settings, and files of this package stay.
        assert_eq!(
            old_files(&[
                "slot-b/boot.sh", "slot-b/lib/native_service", "slot-b/slot", "slot-b/vid.dpi", "slot-b/disabled",
                "slot-b/carplay.oem-icon.png", "carplay.oem-icon.png", "slot-bc/other", "wifi-firmware/a.bin",
            ]),
            quoted(&["VERSION", "boot.sh"])
        );
        assert_eq!(old_files(&["slot-b/VERSION", "slot-b/boot.sh"]), quoted(&["VERSION", "boot.sh"]));
        assert_eq!(old_files(&["slot-b/boot.sh", "VERSION"]), quoted(&["boot.sh"]));
    }

    #[test]
    fn rejects_manifest_with_tampered_sha256_or_escape_path() {
        let plugin_so = b"ELF_FAKE_PLUGIN";
        let boot_sh = b"#!/bin/sh\n";
        let bad_sha_manifest = serde_json::json!({
            "layout": "slots",
            "version": "1.0.0",
            "files": [
                {
                    "source": "plugin/libNbtAndroidAuto.so",
                    "target": "/var/opt/hmi/data/rw/Plugins/NbtAndroidAuto/libNbtAndroidAuto.so",
                    "mode": "755",
                    "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
                },
                {
                    "source": "rt/boot.sh",
                    "target": "{slot}/boot.sh",
                    "mode": "755",
                    "sha256": sha256_hex(boot_sh)
                }
            ]
        })
        .to_string();

        let entries = vec![
            ArchiveEntry {
                path: "manifest.json".into(),
                data: bad_sha_manifest.into_bytes(),
            },
            ArchiveEntry {
                path: "plugin/libNbtAndroidAuto.so".into(),
                data: plugin_so.to_vec(),
            },
            ArchiveEntry {
                path: "rt/boot.sh".into(),
                data: boot_sh.to_vec(),
            },
        ];
        assert!(validate_nbt_entries("nbt_jayjay", entries)
            .unwrap_err()
            .contains("SHA-256 mismatch"));

        let escape_manifest = serde_json::json!({
            "layout": "slots",
            "version": "1.0.0",
            "files": [
                {
                    "source": "evil.sh",
                    "target": "/etc/passwd",
                    "mode": "644",
                    "sha256": sha256_hex(boot_sh)
                }
            ]
        })
        .to_string();
        let escape_entries = vec![
            ArchiveEntry {
                path: "manifest.json".into(),
                data: escape_manifest.into_bytes(),
            },
            ArchiveEntry {
                path: "evil.sh".into(),
                data: boot_sh.to_vec(),
            },
        ];
        assert!(validate_nbt_entries("nbt_jayjay", escape_entries)
            .unwrap_err()
            .contains("escapes allowed NBT directories"));
    }

    /// Runs both checks of the unit against one answer: preflight, then "is it installed?".
    fn check_unit(
        reply: impl Fn(&str) -> Vec<Step> + Send + 'static,
    ) -> (Result<Vec<String>, String>, Result<bool, String>, Vec<String>) {
        let logs = std::env::temp_dir().join(format!("idi-nbt-check-{}", std::process::id()));
        let result = block_on(async {
            let (session, seen) = connect(reply).await;
            let preflight = nbt_preflight(&session, &Logger::new(logs.clone())).await;
            let installed = is_nbt_installed(&session).await;
            let commands = seen.commands.lock().unwrap().clone();
            (preflight, installed, commands)
        });
        let _ = fs::remove_dir_all(&logs);
        result
    }

    const GOOD_UNIT: &str = "QNX\n6.5.0\nOK_HMI\nOK_NME\nOK_CINEMO\nOK_DSI\nOK_DM\n";

    #[test]
    fn a_board_without_the_hmi_data_is_refused_before_any_write() {
        let (preflight, installed, commands) =
            check_unit(|_| done(0, "QNX\n6.5.0\nOK_NME\nOK_CINEMO\nIDI_ANSWER_END\n"));
        assert_eq!(preflight.unwrap_err(), NO_HMI_DATA);
        assert_eq!(installed.unwrap_err(), NO_HMI_DATA);
        assert_eq!(commands.len(), 2);
        assert!(!commands.iter().any(|c| c.contains("mkdir") || c.contains("touch")));
    }

    #[test]
    fn a_cut_check_is_neither_a_good_unit_nor_nothing_installed() {
        for (code, end) in [(143, ""), (0, ""), (143, "IDI_ANSWER_END\n")] {
            let (preflight, installed, commands) =
                check_unit(move |_| done(code, &format!("{GOOD_UNIT}{end}")));
            for error in [preflight.unwrap_err(), installed.unwrap_err()] {
                assert!(error.starts_with("The head unit gave no complete answer"), "{error}");
            }
            assert_eq!(commands.len(), 2);
        }
    }

    #[test]
    fn a_complete_check_accepts_the_unit() {
        for (found, expected) in [("", false), ("OURS\n", true)] {
            let (preflight, installed, _) = check_unit(move |command| {
                done(0, &if command.contains("OK_WRITE") {
                    "OK_WRITE\n".into()
                } else {
                    format!("{GOOD_UNIT}{found}IDI_ANSWER_END\n")
                })
            });
            assert_eq!(preflight, Ok(vec![]));
            assert_eq!(installed, Ok(expected));
        }
    }

    /// Runs the read-only scripts on this computer, where none of their tests is true.
    #[cfg(unix)]
    #[test]
    fn the_check_scripts_end_well_when_nothing_is_found() {
        let (preflight, installed, commands) = check_unit(crate::core::ssh::fake::run_here);
        assert!(preflight.unwrap_err().starts_with("Refused: connected head unit is not QNX"));
        assert!(installed.unwrap_err().starts_with("Refused: connected head unit is not QNX"));
        assert_eq!(commands.len(), 2);
    }

    #[test]
    fn rejects_unexpected_archive_and_unknown_package_id() {
        let entries = vec![ArchiveEntry {
            path: "README.txt".into(),
            data: b"not an nbt package".to_vec(),
        }];
        assert!(validate_nbt_entries("nbt_jayjay", entries.clone()).is_err());
        assert!(validate_nbt_entries("nbt_valinet", entries).is_err());

        let tmp = std::env::temp_dir().join(format!("nbt-test-badid-{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        let dummy = tmp.join("a.zip");
        fs::write(&dummy, make_zip(&[("README.txt", b"hi")])).unwrap();
        assert!(validate_nbt_archive("unknown_pkg", &dummy).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn prepare_valinet_usb_copies_and_verifies_upd_bin_and_explains_python_archives() {
        let base = std::env::temp_dir().join(format!("nbt-valinet-usb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let usb = base.join("usb");
        let logs = base.join("logs");
        fs::create_dir_all(&usb).unwrap();
        let logger = Logger::new(logs);

        let upd = make_fake_tar_bin();
        let zip_path = base.join("valinet-release.zip");
        fs::write(&zip_path, make_zip(&[("UPD12345.BIN", &upd)])).unwrap();

        let res = prepare_nbt_valinet_usb(&zip_path, &usb, &logger).unwrap();
        assert!(res.success && res.verified);
        assert_eq!(fs::read(usb.join("UPD12345.BIN")).unwrap(), upd);

        let py_zip = base.join("valinet-python.zip");
        fs::write(&py_zip, make_zip(&[("installer.py", b"print('hi')\n")])).unwrap();
        let err = prepare_nbt_valinet_usb(&py_zip, &usb, &logger).unwrap_err();
        assert!(err.contains("Python"));

        let _ = fs::remove_dir_all(&base);
    }

    /// Everything this app does on an NBT: the three kinds of packages, and both ways to remove one.
    const OPERATIONS: [&str; 5] = ["staged", "slots", "files", "remove", "request removal"];

    /// Runs it on a unit where all goes well, except where `answer` has another answer to command number `n`.
    /// Returns the commands too.
    fn run_on_unit(
        operation: &'static str,
        answer: impl Fn(usize, &str) -> Option<Vec<Step>> + Send + Sync + 'static,
    ) -> (Result<OperationResult, String>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("idi-nbt-run-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("package.zip");
        let mut entries = if operation == "staged" { valinet_entries() } else { slot_entries(b"ELF") };
        if operation == "files" {
            entries.retain(|e| e.path.contains("/plugin/") || e.path.ends_with("/boot.sh"));
        }
        let files: Vec<(&str, &[u8])> = entries.iter().map(|e| (e.path.as_str(), e.data.as_slice())).collect();
        fs::write(&archive, make_zip(&files)).unwrap();
        let logger = Logger::new(dir.join("logs"));

        let request: &[u8] = if operation == "staged" { b"install auto\n" } else { b"uninstall\n" };
        let sums: HashMap<String, String> = files
            .into_iter()
            .chain([("version", b"9.9+CLEAN\n".as_slice()), ("slot", b"a\n"), ("request", request)])
            .map(|(path, data)| {
                let name = path.rsplit('/').next().unwrap();
                (format!("/{name}.tmp'"), format!("{} {} x", posix_cksum(data), data.len()))
            })
            .collect();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let seen = commands.clone();
        let result = block_on(async {
            let (port, _) = listen(move |command| {
                let mut seen = seen.lock().unwrap();
                seen.push(command.to_string());
                if let Some(steps) = answer(seen.len() - 1, command) {
                    return steps;
                }
                match command {
                    c if c.starts_with("uname -a") => {
                        done(0, "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_INTEL\nHAS_NBT_RW\nIDI_ANSWER_END\n")
                    }
                    c if c.contains("OK_WRITE") => done(0, "OK_WRITE\n"),
                    c if c.starts_with("uname -s") => done(0, &format!("{GOOD_UNIT}OURS\nIDI_ANSWER_END\n")),
                    c if c.starts_with("df ") => done(0, "/dev/x 9000000 0 9000000 0% /var/opt/hmi\n"),
                    c if c.starts_with("ls ") => done(0, "boot.sh\nold_tool\n"),
                    c if c.starts_with("test -f") => done((operation != "request removal") as u32, ""),
                    c if c.starts_with("cksum ") => {
                        done(0, sums.iter().find(|(end, _)| c.ends_with(*end)).map_or("", |(_, sum)| sum))
                    }
                    _ => done(0, ""),
                }
            })
            .await;
            let params = SshConnectionParams {
                host: "127.0.0.1".into(),
                port,
                user: "root".into(),
                password: String::new(),
                expected_host_key: None,
            };
            let own = Operation::start(UnitFamily::Nbt).unwrap();
            if operation.contains("remov") {
                uninstall_nbt(&own, &params, &logger).await
            } else {
                install_nbt(&own, &params, "nbt_valinet", &archive, &logger).await
            }
        });
        let _ = fs::remove_dir_all(&dir);
        let commands = commands.lock().unwrap().clone();
        (result, commands)
    }

    /// The first command that changes the unit.
    fn first_change(commands: &[String]) -> usize {
        commands
            .iter()
            .position(|c| ["touch ", "mkdir ", "rm ", "slay "].iter().any(|change| c.contains(change)))
            .unwrap()
    }

    #[test]
    fn no_restart_while_this_app_changes_the_unit() {
        for operation in OPERATIONS {
            with_own_work(OwnWork::NONE, || {
                let allowed = Arc::new(Mutex::new(Vec::new()));
                let seen = allowed.clone();
                let (result, commands) = run_on_unit(operation, move |_, _| {
                    seen.lock().unwrap().push(Restarting::start().is_ok());
                    None
                });
                assert!(result.unwrap().success, "{operation}");
                let first = first_change(&commands);
                let expected: Vec<bool> = (0..commands.len()).map(|n| n < first).collect();
                assert_eq!(*allowed.lock().unwrap(), expected, "{operation}: {commands:#?}");
                // The restart that activates the package.
                assert!(!own_job_may_run(false) && Restarting::start().is_ok(), "{operation}");
            });
        }
    }

    #[test]
    fn whatever_goes_on_without_the_link_counts_as_lost() {
        for operation in OPERATIONS {
            let (_, commands) = with_own_work(OwnWork::NONE, || run_on_unit(operation, |_, _| None));
            let first = first_change(&commands);
            for (n, command) in commands.iter().enumerate() {
                let run = |answer: fn() -> Vec<Step>| {
                    with_own_work(OwnWork::NONE, || {
                        let (result, _) = run_on_unit(operation, move |at, _| (at == n).then(answer));
                        (own_job_may_run(false), result.err().unwrap_or_default())
                    })
                };
                let (lost, error) = run(|| vec![Step::Disconnect]);
                assert_eq!(lost, n >= first, "{operation}: {command}");
                // The next one has to wait, and only then.
                let waits = error.starts_with("This app lost contact") && error.contains(" for 5 minutes, ");
                assert_eq!(waits, lost && !error.is_empty(), "{operation}: {command}: {error}");
                assert!(!waits || error.contains("SSH "), "{operation}: {command}: {error}");
                // It ended, or never began.
                for (lost, error) in [run(|| done(1, "")), run(|| vec![Step::Refuse])] {
                    assert!(!lost && !error.contains("5 minutes"), "{operation}: {command}: {error}");
                }
            }
        }
    }

    #[test]
    fn nothing_is_changed_while_the_unit_goes_down() {
        for operation in OPERATIONS {
            let (_, all) = with_own_work(OwnWork::NONE, || run_on_unit(operation, |_, _| None));
            with_own_work(OwnWork { restarts: 1, ..OwnWork::NONE }, || {
                let (result, commands) = run_on_unit(operation, |_, _| None);
                assert_eq!(result.unwrap_err(), UNIT_RESTARTS);
                assert_eq!(commands, all[..first_change(&all)]);
                assert!(!own_job_may_run(false));
            });
        }
    }
}
