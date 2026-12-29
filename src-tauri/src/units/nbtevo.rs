//! NBT EVO (iDrive 5 / 6, QNX nodes `hu-omap` and `hu-jacinto`) installer module.
//!
//! Supports:
//! - `nbtevo_carplay_adv`: CarPlay Advanced Settings by st1ng (`st1ng/nbtevo-carplay-advanced`)
//! - `nbtevo_aa`: Android Auto / NBT-AAD by nanaisu (`Sq00ky/Supra-iDrive6-Android-Auto`)
//!
//! Preserves upstream NBT EVO safety checks, mutual exclusion (only one of CarPlay Advanced
//! Settings and Android Auto at a time), pre-install backups, POSIX `cksum` verified uploads,
//! and post-install verification.

use crate::core::archive::{extract_archive_from_path, ArchiveEntry};
use crate::core::http::sha256_hex;
use crate::core::logger::Logger;
use crate::core::ssh::{posix_cksum, SshAuth, SshSession};
use crate::releases::catalog::{UnitFamily, CPA_FIRST_GUARDED_HUD};
use crate::releases::parse_version;
use crate::units::own_work::{Changing, Operation};
use crate::units::{
    probe_ssh_unit, safe_segment, still_starting, NoTarget, OperationResult, SshConnectionParams,
    EVO_NEEDS_ID5,
};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOG_SRC: &str = "nbtevo";

// --- CarPlay Advanced Settings (st1ng/nbtevo-carplay-advanced) constants ---
const CPA_DIR: &str = "nbtevo-carplay-advanced";
const CPA_SCRIPT: &str = "carplay-advanced.sh";
const CPA_STAGE: &str = "/fs/sda1/opt/carplay-advanced-upload";
const CPA_PLUGIN: &str = "/var/opt/hmi/data/rw/Plugins/CarPlayMenu";
const CPA_DATA_DIR: &str = "/var/opt/hmi/data/rw/carplaymenu";
const CPA_BACKUP_ORIGINALS: &str = "/var/opt/carplay-advanced-backups/originals";
const CPA_REQUIRED_PLUGIN_FILES: [&str; 3] = [
    "CarPlayMenu.manifest",
    "libcpreboot.so",
    "boot.sh",
];

// --- Head unit paths ---
pub(super) const HMI_VERSION: &str = "/opt/hmi/ID5/data/ro/version.txt";
const HMI_BIN: &str = "/opt/hmi/bin/zipped/HmiMain3D";
const HMI_BIN_PLAIN: &str = "/opt/hmi/bin/HmiMain3D";
const CONN_LIB: &str = "/opt/conn/lib/carplay/devctrl/libconn_carplay.so";
const START_SCREEN: &str = "/bin/start_screen.sh";

/// Files and directories an NBT EVO CarPlay Advanced install may replace or shadow.
const CPA_BACKUP_FILES: [&str; 8] = [
    START_SCREEN,
    "/opt/conn/bin/carplay/mm-ipod",
    "/opt/conn/bin/Connectivity",
    "/opt/conn/data/carplay/carplay.ini",
    "/opt/hmi/data/ro/mini/id5/widget/generated/Spec_State_Merged.pbw",
    "/opt/hmi/ID5/data/ro/mini/id5/widget/generated/Spec_State_Merged.pbw",
    "/opt/hmi/data/ro/common/widget/generated/Spec_State_Merged.pbw",
    "/opt/hmi/ID5/data/ro/common/widget/generated/Spec_State_Merged.pbw",
];
const CPA_BACKUP_DIRS: [&str; 3] = [CPA_PLUGIN, CPA_DATA_DIR, CPA_BACKUP_ORIGINALS];

// --- Android Auto (Sq00ky/Supra-iDrive6-Android-Auto / NBT-AAD) constants ---
const AA_APP: &str = "/opt/aa";
const AA_PLUGIN: &str = "/opt/hmi/ID5/data/ro/Plugins/NbtAad";
const AA_UPLOAD: &str = "/fs/sda1/opt/nbt-aad-upload";
const AA_BINS: [&str; 2] = ["nbt-aad", "kombi-player"];
const AA_PLUGIN_FILES: [&str; 5] = [
    "NbtAad.manifest",
    "NbtAad.xml",
    "NbtAad_ALL_Images.zip",
    "NbtAad_ALL_Texts.zip",
    "libNbtAad.so",
];
/// Written by CarPlay Advanced Settings 2.0 and later.
const CPA_RECORD: &str = "/var/opt/hmi/data/rw/carplaymenu/install_record";
const CPA_CLUSTERHUD_USER: &str = "/var/opt/hmi/data/rw/clusterhud/users/carplay";
const CARPLAY_CFG: &str = "/var/opt/conn/carplay";

/// iDrive 6 signature in `HmiMain3D` (knob tilts handled by iDrive 6 itself).
const ID6_HEAD: [u8; 24] = [
    0x71, 0x1c, 0x09, 0xe3, 0x08, 0x00, 0x90, 0x15,
    0x00, 0x30, 0x90, 0xe5, 0x0c, 0x30, 0x93, 0xe5,
    0x33, 0xff, 0x2f, 0xe1, 0x00, 0x00, 0x50, 0xe3,
];
const ID6_TAILS: [[u8; 4]; 4] = [
    [0x01, 0x50, 0xa0, 0x13],
    [0x01, 0x60, 0xa0, 0x13],
    [0x01, 0xe0, 0xa0, 0x13],
    [0x01, 0xc0, 0xa0, 0x13],
];

/// Represents how to reach `hu-omap` from the current SSH node (`hu-omap` directly or via `hu-jacinto`).
#[derive(Debug, Clone)]
pub(crate) struct OmapTarget {
    /// Empty when directly on `hu-omap`, or `"on -f hu-omap "` when SSH is on `hu-jacinto`.
    on_prefix: String,
    /// Empty when directly on `hu-omap`, or `"/net/hu-omap"` when SSH is on `hu-jacinto`.
    pub(super) fs_prefix: String,
}

impl OmapTarget {
    fn remote_fs_path(&self, omap_path: &str) -> String {
        if self.fs_prefix.is_empty() {
            omap_path.to_string()
        } else {
            format!("{}{}", self.fs_prefix, omap_path)
        }
    }

    pub(crate) fn ksh_cmd(&self, script: &str) -> String {
        format!("{}/bin/ksh -c '{}'", self.on_prefix, script)
    }
}

#[derive(Debug, Clone)]
struct CarPlayAdvRelease {
    script: Vec<u8>,
    plugin: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Clone)]
struct AaRelease {
    bins: Vec<(String, Vec<u8>)>,
    plugin: Vec<(String, Vec<u8>)>,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct AaUnitState {
    aa: bool,
    same: bool,
    files_match: bool,
    cpa: bool,
    carplay_sw: bool,
    carplay_wifi: bool,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_id6(hmi: &[u8]) -> bool {
    hmi.windows(ID6_HEAD.len() + 4).any(|w| {
        w[0] == ID6_HEAD[0]
            && w[..ID6_HEAD.len()] == ID6_HEAD[..]
            && ID6_TAILS.iter().any(|t| w[ID6_HEAD.len()..] == t[..])
    })
}

/// Parses `supported_table()` from `carplay-advanced.sh`: `(software, file, sha256)` rows.
fn supported_table(script: &str) -> Vec<(String, String, String)> {
    let body = script
        .split_once("supported_table() {")
        .and_then(|(_, r)| r.split_once("<<'EOF'"))
        .and_then(|(_, r)| r.split_once("\nEOF"))
        .map_or("", |(t, _)| t);
    body.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| match l.split_whitespace().collect::<Vec<_>>()[..] {
            [] => None,
            [n, f, s] => Some((n.to_string(), f.to_string(), s.to_string())),
            [n, ..] => Some((n.to_string(), "malformed".into(), String::new())),
        })
        .collect()
}

/// Finds the software name whose `HmiMain3D` and `libconn_carplay.so` hashes match the table.
fn supported_as(table: &[(String, String, String)], hmi: &str, conn: &str) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for (n, _, _) in table {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    names
        .into_iter()
        .find(|name| {
            table
                .iter()
                .filter(|(n, _, _)| n == name)
                .all(|(_, f, s)| match f.as_str() {
                    "HmiMain3D" => s == hmi,
                    "libconn_carplay.so" => s == conn,
                    "scan" | "fullscreen" => true,
                    _ => false,
                })
        })
        .filter(|n| safe_segment(n))
        .map(String::from)
}

fn on_unit_cpa_cmd(on_prefix: &str, args: &str) -> String {
    format!(
        "{on_prefix}/bin/ksh -c '/bin/sh {CPA_STAGE}/{CPA_SCRIPT} {args} > {CPA_STAGE}/run.log 2>&1 < /dev/null; R=$?; cat {CPA_STAGE}/run.log; exit $R'"
    )
}

/// Validates and parses a `nbtevo_carplay_adv` (`st1ng/nbtevo-carplay-advanced`) archive.
fn parse_carplay_adv_entries(entries: Vec<ArchiveEntry>) -> Result<CarPlayAdvRelease, String> {
    if entries.is_empty() {
        return Err("Payload damaged: archive is empty.".into());
    }

    // Determine optional top-level folder prefix.
    // Upstream releases unpack under `nbtevo-carplay-advanced/`; also accept root layout or a
    // single consistent wrapper directory containing `carplay-advanced.sh`.
    let has_cpa_dir_script = entries
        .iter()
        .any(|e| e.path == format!("{CPA_DIR}/{CPA_SCRIPT}"));
    let has_root_script = entries.iter().any(|e| e.path == CPA_SCRIPT);

    let prefix: Option<String> = if has_cpa_dir_script {
        Some(format!("{CPA_DIR}/"))
    } else if has_root_script {
        None
    } else {
        // Check if every entry shares a single top-level directory containing carplay-advanced.sh
        let first_root = entries[0].path.split('/').next().unwrap_or("").to_string();
        let all_under_first = !first_root.is_empty()
            && entries
                .iter()
                .all(|e| e.path.starts_with(&format!("{first_root}/")));
        if all_under_first
            && entries
                .iter()
                .any(|e| e.path == format!("{first_root}/{CPA_SCRIPT}"))
        {
            Some(format!("{first_root}/"))
        } else {
            return Err(format!(
                "Payload damaged: missing {CPA_SCRIPT} in CarPlay Advanced Settings archive."
            ));
        }
    };

    let mut script: Option<Vec<u8>> = None;
    let mut plugin: Vec<(String, Vec<u8>)> = Vec::new();

    for entry in entries {
        let rel = match &prefix {
            Some(p) => entry.path.strip_prefix(p).ok_or_else(|| {
                format!(
                    "Refused, nothing sent: {} is outside {}",
                    entry.path,
                    p.trim_end_matches('/')
                )
            })?,
            None => entry.path.as_str(),
        };

        let keep = rel == CPA_SCRIPT
            || rel
                .strip_prefix("plugin/")
                .is_some_and(|name| !name.contains('/'));
        if !keep {
            continue;
        }

        if !rel.split('/').all(safe_segment) {
            return Err(format!(
                "Refused, nothing sent: unsafe file name in package: {}",
                entry.path
            ));
        }

        match rel.strip_prefix("plugin/") {
            Some(name) => plugin.push((name.to_string(), entry.data)),
            None => script = Some(entry.data),
        }
    }

    let script = script.ok_or_else(|| format!("Payload damaged: no {CPA_SCRIPT} found."))?;
    if script.is_empty() {
        return Err(format!("Payload damaged: {CPA_SCRIPT} is empty."));
    }

    for need in CPA_REQUIRED_PLUGIN_FILES {
        match plugin.iter().find(|(n, _)| n == need) {
            None => {
                return Err(format!(
                    "Payload damaged: plugin/{need} missing from CarPlay Advanced Settings archive."
                ));
            }
            Some((_, data)) if data.is_empty() => {
                return Err(format!(
                    "Payload damaged: plugin/{need} is empty in CarPlay Advanced Settings archive."
                ));
            }
            Some(_) => {}
        }
    }

    Ok(CarPlayAdvRelease { script, plugin })
}

/// Validates and parses an `nbtevo_aa` (`Sq00ky/Supra-iDrive6-Android-Auto` / NBT-AAD) archive.
fn parse_aa_entries(entries: Vec<ArchiveEntry>) -> Result<AaRelease, String> {
    let bad = |what: String| {
        format!("Payload damaged: the Android Auto package {what}. Nothing was sent to the car.")
    };
    if entries.is_empty() {
        return Err(bad("is empty".into()));
    }

    // Support standard `.nbtpkg` root layout (`manifest.json`, `payload/...`) or a single wrapper dir.
    let prefix: Option<String> = if entries.iter().any(|e| e.path == "manifest.json") {
        None
    } else {
        let first_root = entries[0].path.split('/').next().unwrap_or("").to_string();
        let all_under_first = !first_root.is_empty()
            && entries
                .iter()
                .all(|e| e.path.starts_with(&format!("{first_root}/")));
        if all_under_first
            && entries
                .iter()
                .any(|e| e.path == format!("{first_root}/manifest.json"))
        {
            Some(format!("{first_root}/"))
        } else {
            return Err(bad("has no manifest.json".into()));
        }
    };

    let mut by_path: HashMap<String, Vec<u8>> = entries
        .into_iter()
        .map(|e| (e.path, e.data))
        .collect();

    let mut take = |rel: &str| -> Option<Vec<u8>> {
        let target = match &prefix {
            Some(p) => format!("{p}{rel}"),
            None => rel.to_string(),
        };
        by_path.remove(&target)
    };

    let manifest_bytes = take("manifest.json").ok_or_else(|| bad("has no manifest.json".into()))?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|_| bad("has an unreadable manifest.json".into()))?;

    let want_sha = |path: &str| -> Option<String> {
        manifest["contents"]
            .as_array()
            .and_then(|c| c.iter().find(|e| e["path"] == path))
            .and_then(|e| e["sha256"].as_str())
            .map(|s| s.to_ascii_lowercase())
    };

    let mut bins = Vec::with_capacity(AA_BINS.len());
    for name in AA_BINS {
        let rel = format!("payload/{name}");
        let data = take(&rel).ok_or_else(|| bad(format!("has no {rel}")))?;
        if data.is_empty() || want_sha(&rel).as_deref() != Some(sha256_hex(&data).as_str()) {
            return Err(bad(format!("does not match its manifest checksum ({rel})")));
        }
        bins.push((name.to_string(), data));
    }

    let mut plugin = Vec::with_capacity(AA_PLUGIN_FILES.len());
    for name in AA_PLUGIN_FILES {
        let rel = format!("payload/plugin/{name}");
        let data = take(&rel).ok_or_else(|| bad(format!("has no {rel}")))?;
        if data.is_empty() || want_sha(&rel).as_deref() != Some(sha256_hex(&data).as_str()) {
            return Err(bad(format!("does not match its manifest checksum ({rel})")));
        }
        plugin.push((name.to_string(), data));
    }

    Ok(AaRelease { bins, plugin })
}

fn validate_nbtevo_archive(package_id: &str, archive_path: &Path) -> Result<ValidatedArchive, String> {
    let entries = extract_archive_from_path(archive_path)?;
    match package_id {
        "nbtevo_carplay_adv" => Ok(ValidatedArchive::CarPlayAdv(parse_carplay_adv_entries(entries)?)),
        "nbtevo_aa" => Ok(ValidatedArchive::Aa(parse_aa_entries(entries)?)),
        _ => Err(format!("Unsupported NBT EVO package: {package_id}")),
    }
}

enum ValidatedArchive {
    CarPlayAdv(CarPlayAdvRelease),
    Aa(AaRelease),
}

async fn connect_and_probe_nbtevo(
    params: &SshConnectionParams,
    logger: &Logger,
) -> Result<(SshSession, OmapTarget), String> {
    logger.info(
        LOG_SRC,
        format!("Connecting to NBT EVO at {}:{}...", params.host, params.port),
    );
    let session = SshSession::connect(&SshAuth::from(params)).await?;
    logger.info(
        LOG_SRC,
        format!(
            "SSH connected (host key: {}). Probing head unit...",
            session.host_key_fingerprint
        ),
    );

    let probe = probe_ssh_unit(&session, UnitFamily::Nbtevo).await?;
    if !probe.matches_expected {
        let reason = probe.warnings.into_iter().next().unwrap_or_else(|| {
            format!(
                "Unit mismatch: expected NBT EVO, detected {:?} ({}).",
                probe.detected_unit, probe.os_info
            )
        });
        logger.error(LOG_SRC, &reason);
        return Err(reason);
    }

    let target = detect_omap_target(&session).await?;
    logger.info(
        LOG_SRC,
        format!(
            "NBT EVO confirmed ({}; target: {}).",
            probe.os_info,
            if target.on_prefix.is_empty() {
                "hu-omap direct"
            } else {
                "hu-jacinto -> hu-omap"
            }
        ),
    );

    Ok((session, target))
}

/// Detects whether SSH is on `hu-omap` directly or on `hu-jacinto` bridging to `hu-omap`.
pub(crate) async fn detect_omap_target(session: &SshSession) -> Result<OmapTarget, NoTarget> {
    let out = session
        .exec(
            "echo S=$(uname -s); echo N=$(uname -n); \
             test -d /opt/hmi/ID5 && echo EVO_ID5; \
             test -d /net/hu-omap/fs/sda0/opt/hmi/ID5 && echo EVO_ID5; \
             test -d /net/hu-omap && echo EVO_OMAP; \
             ls -d /net/hu-intel* >/dev/null 2>&1 && echo NBT_INTEL; \
             echo IDI_ANSWER_END",
            Duration::from_secs(20),
        )
        .await
        .and_then(crate::units::complete_answer)
        .map_err(NoTarget::NoAnswer)?;
    omap_target(&out.stdout).map_err(NoTarget::WrongUnit)
}

fn omap_target(out: &str) -> Result<OmapTarget, String> {
    let val = |k: &str| {
        out.lines()
            .find_map(|l| l.trim().strip_prefix(k))
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let has = |k: &str| out.lines().any(|l| l.trim() == k);

    let sys = val("S=");
    let full_node = val("N=");
    let node = full_node.split('.').next().unwrap_or("");
    let id5 = has("EVO_ID5");
    let omap = has("EVO_OMAP");
    let intel = has("NBT_INTEL");

    if sys != "QNX" {
        return Err(format!(
            "Expected QNX on NBT EVO, but detected '{sys}' ({full_node}). Nothing was written."
        ));
    }

    match (node, id5) {
        ("hu-omap", true) => Ok(OmapTarget {
            on_prefix: String::new(),
            fs_prefix: String::new(),
        }),
        ("hu-jacinto", true) => Ok(OmapTarget {
            on_prefix: "on -f hu-omap ".into(),
            fs_prefix: "/net/hu-omap".into(),
        }),
        ("hu-omap", false) => Err(EVO_NEEDS_ID5.into()),
        ("hu-jacinto", false) if omap => Err(EVO_NEEDS_ID5.into()),
        ("hu-jacinto", false) if !intel => Err(still_starting(&full_node)),
        (_, true) => Err(format!(
            "Unexpected NBT EVO board '{full_node}' (HMI folder found). Nothing was written."
        )),
        _ => Err(format!(
            "Could not locate iDrive 5/6 HMI folder on QNX node '{full_node}'. Nothing was written."
        )),
    }
}

async fn is_aa_installed(session: &SshSession, omap: &OmapTarget) -> Result<bool, String> {
    let out = session
        .exec(
            &omap.ksh_cmd(&format!(
                "[ -d {AA_PLUGIN} ] || [ -f {AA_APP}/nbt-aad ] && echo AA_ON; true"
            )),
            Duration::from_secs(15),
        )
        .await?;
    Ok(out.stdout.lines().any(|l| l.trim() == "AA_ON"))
}

async fn is_cpa_installed(session: &SshSession, omap: &OmapTarget) -> Result<bool, String> {
    let out = session
        .exec(
            &omap.ksh_cmd(&format!("[ -d {CPA_PLUGIN} ] && echo CPA_ON; true")),
            Duration::from_secs(15),
        )
        .await?;
    Ok(out.stdout.lines().any(|l| l.trim() == "CPA_ON"))
}

async fn backup_cpa_files_locally(
    session: &SshSession,
    omap: &OmapTarget,
    logger: &Logger,
) -> Result<(PathBuf, usize), String> {
    let list_cmd = omap.ksh_cmd(&format!(
        "walk() {{ for f in \"$1\"/*; do if [ -d \"$f\" ] && [ ! -L \"$f\" ]; then walk \"$f\"; \
         elif [ -f \"$f\" ] && [ ! -L \"$f\" ]; then echo \"$f\"; fi; done; }}; \
         for p in {}; do [ -f $p ] && [ ! -L $p ] && echo $p; done; \
         for d in {}; do [ -d $d ] && [ ! -L $d ] && walk $d; done; true",
        CPA_BACKUP_FILES.join(" "),
        CPA_BACKUP_DIRS.join(" ")
    ));
    let out = session.exec(&list_cmd, Duration::from_secs(30)).await?;
    let paths: Vec<String> = out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|p| p.starts_with('/') && p[1..].split('/').all(safe_segment))
        .map(String::from)
        .collect();

    if !paths.iter().any(|p| p == START_SCREEN) {
        return Err(
            "Could not read the head unit's start script (/bin/start_screen.sh). Nothing was written."
                .into(),
        );
    }

    let mut downloaded: Vec<(String, Vec<u8>)> = Vec::with_capacity(paths.len());
    for p in &paths {
        let data = session
            .download_bytes(&omap.remote_fs_path(p), Duration::from_secs(300))
            .await
            .map_err(|e| {
                format!("Could not back up {p} from the head unit ({e}). Nothing was written.")
            })?;
        downloaded.push((p[1..].to_string(), data));
    }

    let file_count = downloaded.len();
    let backup_path = tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        // A test must not leave files between the backups of the user.
        let backup_dir = dirs::data_local_dir()
            .filter(|_| !cfg!(test))
            .unwrap_or_else(std::env::temp_dir)
            .join("idrive-installer")
            .join("backups");
        std::fs::create_dir_all(&backup_dir)
            .map_err(|e| format!("Cannot create backup directory {}: {e}", backup_dir.display()))?;
        let backup_path = backup_dir.join(format!("nbtevo-backup-{}.zip", now_secs()));

        let file = std::fs::File::create(&backup_path).map_err(|e| {
            format!(
                "Cannot create backup file {}: {e}. Nothing was written.",
                backup_path.display()
            )
        })?;
        let mut zip = zip::ZipWriter::new(file);
        let opt = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        for (rel, data) in downloaded {
            zip.start_file(&rel, opt).map_err(|e| e.to_string())?;
            zip.write_all(&data).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| {
            format!(
                "Cannot finalize backup {}: {e}. Nothing was written.",
                backup_path.display()
            )
        })?;
        Ok(backup_path)
    })
    .await
    .map_err(|e| format!("Backup zip task failed: {e}"))??;

    logger.info(
        LOG_SRC,
        format!(
            "Saved local pre-install backup of {file_count} head unit files to {}",
            backup_path.display()
        ),
    );
    Ok((backup_path, file_count))
}

async fn unstage_dir(session: &SshSession, omap: &OmapTarget, dir: &str) {
    let _ = session
        .exec(&omap.ksh_cmd(&format!("rm -rf {dir}")), Duration::from_secs(20))
        .await;
}

/// Ends work whose script did not run: the staging folder goes. Returns the error for the user.
async fn give_up(session: &SshSession, omap: &OmapTarget, dir: &str, work: &Changing<'_>, error: String) -> String {
    unstage_dir(session, omap, dir).await;
    work.explain(error)
}

/// For a script that never ran, see `Changing::lost`. `what`: the installation or the removal.
fn never_started(what: &str, error: &str) -> String {
    format!("The {what} could not be started: {}. Nothing was changed on the head unit.", error.trim_end_matches('.'))
}

/// The `VERSION=` line of upstream's script.
fn script_version(script: &[u8]) -> Option<semver::Version> {
    String::from_utf8_lossy(script)
        .lines()
        .find_map(|l| l.strip_prefix("VERSION="))
        .and_then(parse_version)
}

fn has_hud_guard(version: Option<&semver::Version>) -> bool {
    is_at_least(version, CPA_FIRST_GUARDED_HUD)
}

/// False when either version cannot be read.
fn is_at_least(version: Option<&semver::Version>, first: &str) -> bool {
    match (version, parse_version(first)) {
        (Some(v), Some(first)) => v.cmp_precedence(&first).is_ge(),
        _ => false,
    }
}

/// What CarPlay Advanced Settings left on the unit.
#[derive(Debug, PartialEq, Eq)]
struct CpaState {
    /// `None` without a record: installed before 2.0, or not at all.
    version: Option<semver::Version>,
    clusterhud: bool,
}

/// The empty `echo` keeps a record without a final line break apart from what follows it.
fn cpa_state_script() -> String {
    format!(
        "if [ -e {CPA_RECORD} ]; then echo RECORD; /bin/cat {CPA_RECORD} || exit 1; echo; fi; echo RECORD_END; \
         [ -e {CPA_CLUSTERHUD_USER} ] && echo CHS_ON; echo STATE_END"
    )
}

/// Reads the output of `cpa_state_script`; anything incomplete is an error, never "nothing there".
fn parse_cpa_state(exit_code: i32, stdout: &str) -> Result<CpaState, String> {
    let lines: Vec<&str> = stdout.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let record_end = lines.iter().rposition(|l| *l == "RECORD_END");
    let (0, Some(record_end), Some(&"STATE_END")) = (exit_code, record_end, lines.last()) else {
        return Err(format!(
            "Could not read from the head unit which CarPlay Advanced Settings is installed (exit {exit_code}). \
             Try again. Nothing was changed."
        ));
    };
    let (record, rest) = lines.split_at(record_end);
    let version = if record.contains(&"RECORD") {
        let version = record.iter().find_map(|l| l.strip_prefix("version=")).and_then(parse_version);
        Some(version.ok_or(
            "The head unit has a record of CarPlay Advanced Settings, but its version cannot be read. \
             It is not clear which release can remove it completely. Nothing was changed.",
        )?)
    } else {
        None
    };
    Ok(CpaState { version, clusterhud: rest.contains(&"CHS_ON") })
}

/// An older uninstaller does not know everything that a newer release put on the unit.
fn uninstaller_too_old(script: &[u8], state: &CpaState) -> bool {
    let knows_clusterhud = String::from_utf8_lossy(script).contains("clusterhud");
    (state.clusterhud && !knows_clusterhud)
        || state
            .version
            .as_ref()
            .is_some_and(|i| script_version(script).is_none_or(|s| s.cmp_precedence(i).is_lt()))
}

async fn install_carplay_adv(
    operation: &Operation,
    session: &SshSession,
    omap: &OmapTarget,
    rel: &CarPlayAdvRelease,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let mut details = Vec::new();

    if is_aa_installed(session, omap).await? {
        return Err(
            "Android Auto (NBT-AAD) is installed on this head unit. CarPlay Advanced Settings \
             and Android Auto both hook the cluster and HUD and must not be installed together. \
             Uninstall Android Auto first. Nothing was installed."
                .into(),
        );
    }

    let carplay_sw = session
        .exec(
            &omap.ksh_cmd(&format!("[ -f {CONN_LIB} ] && echo CARPLAY_SW; true")),
            Duration::from_secs(15),
        )
        .await?
        .stdout
        .contains("CARPLAY_SW");
    if !carplay_sw {
        return Err(
            "This head unit's software does not include CarPlay (libconn_carplay.so missing). \
             CarPlay Advanced Settings enhances existing CarPlay and cannot work here. Nothing was installed."
                .into(),
        );
    }

    let version_out = session
        .exec(
            &omap.ksh_cmd(&format!("/bin/cat {HMI_VERSION} 2>/dev/null; true")),
            Duration::from_secs(15),
        )
        .await?
        .stdout;
    let version: String = version_out
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let version_label = if version.is_empty() {
        "unknown".to_string()
    } else {
        version
    };
    logger.info(LOG_SRC, format!("NBT EVO HMI version: {version_label}"));
    details.push(format!("HMI version: {version_label}"));

    // 1. Identify software by HmiMain3D hash and iDrive 6 signature
    logger.info(
        LOG_SRC,
        "Reading HmiMain3D from head unit to identify iDrive 5/6 build (up to a few minutes)...",
    );
    let zipped = session
        .exec(
            &omap.ksh_cmd(&format!("[ -f {HMI_BIN} ] && echo EVO_ZIPPED; true")),
            Duration::from_secs(15),
        )
        .await?
        .stdout
        .contains("EVO_ZIPPED");
    let hmi_path = if zipped { HMI_BIN } else { HMI_BIN_PLAIN };
    let hmi_bytes = session
        .download_bytes(&omap.remote_fs_path(hmi_path), Duration::from_secs(900))
        .await
        .map_err(|e| {
            format!(
                "Could not read the head unit's HMI program ({hmi_path}: {e}). Nothing was written."
            )
        })?;
    let id6 = is_id6(&hmi_bytes);
    let hmi_sum = sha256_hex(&hmi_bytes);
    drop(hmi_bytes);

    let conn_sum = match session
        .download_bytes(&omap.remote_fs_path(CONN_LIB), Duration::from_secs(180))
        .await
    {
        Ok(d) if !d.is_empty() => sha256_hex(&d),
        Ok(_) => "missing".into(),
        // The file is there (checked above). Without its checksum, a listed build would look unlisted.
        Err(e) => {
            return Err(format!(
                "Could not read the head unit's CarPlay library ({e}). Nothing was written."
            ))
        }
    };

    let script_str = String::from_utf8_lossy(&rel.script);
    let software = if id6 {
        None
    } else {
        supported_as(&supported_table(&script_str), &hmi_sum, &conn_sum)
    };
    let version = script_version(&rel.script);
    let (kind, mode) = match (id6, &software) {
        (true, _) => ("id6", "hud"),
        (false, Some(_)) => ("id5", "full"),
        (false, None) => ("id5", "hud"),
    };

    match (id6, &software) {
        (true, _) => {
            logger.info(
                LOG_SRC,
                "Detected iDrive 6: installing HUD/cluster turn-by-turn mode.",
            );
            details.push("Build: iDrive 6 (mode: hud)".into());
        }
        (false, Some(s)) => {
            logger.info(
                LOG_SRC,
                format!("Detected supported iDrive 5 build {s}: full install mode."),
            );
            details.push(format!("Build: iDrive 5 {s} (mode: full)"));
        }
        (false, None) => {
            logger.warn(
                LOG_SRC,
                format!(
                    "Unlisted iDrive 5 build (HmiMain3D sha256 {hmi_sum}): installing HUD-only mode (no HMI binary patch)."
                ),
            );
            details.push(format!("Build: iDrive 5 unlisted {hmi_sum} (mode: hud)"));
        }
    }

    if mode == "hud" && !has_hud_guard(version.as_ref()) {
        return Err(format!(
            "This release does not protect this head unit against a restart loop. \
             Choose {CPA_FIRST_GUARDED_HUD} or newer. Nothing was installed."
        ));
    }

    // 2. Local pre-install backup of all files that may be modified
    let (backup_path, backup_count) = backup_cpa_files_locally(session, omap, logger).await?;
    details.push(format!(
        "Local backup: {} ({backup_count} files)",
        backup_path.display()
    ));

    // 3. Stage installer script and plugin files using verified uploads
    let work = Changing::start(operation, session)?;
    let prep = session
        .exec(
            &omap.ksh_cmd(&format!("rm -rf {CPA_STAGE}; mkdir -p {CPA_STAGE}/CarPlayMenu")),
            Duration::from_secs(20),
        )
        .await
        .map_err(|e| work.explain(e))?;
    if prep.exit_code != 0 {
        return Err(
            "Could not create upload folder on head unit (storage full or read-only?). Nothing was installed."
                .into(),
        );
    }

    logger.info(
        LOG_SRC,
        format!(
            "Uploading installer script and {} plugin files with checksum verification...",
            rel.plugin.len()
        ),
    );
    let stage_result: Result<(), String> = async {
        session
            .upload_verified(
                &omap.remote_fs_path(&format!("{CPA_STAGE}/{CPA_SCRIPT}")),
                &rel.script,
                true,
            )
            .await?;
        for (name, data) in &rel.plugin {
            let executable = name.ends_with(".sh") || name.ends_with(".so");
            session
                .upload_verified(
                    &omap.remote_fs_path(&format!("{CPA_STAGE}/CarPlayMenu/{name}")),
                    data,
                    executable,
                )
                .await?;
        }
        Ok(())
    }
    .await;

    if let Err(e) = stage_result {
        let error = format!("Upload failed: {e}. Nothing was installed.");
        return Err(give_up(session, omap, CPA_STAGE, &work, error).await);
    }

    // 4. Execute upstream installer script on hu-omap
    logger.info(LOG_SRC, "Running CarPlay Advanced Settings installer on head unit...");
    let hmi_arg = software.map(|s| format!(" --hmi {s}")).unwrap_or_default();
    let args = format!(
        "install --payload {CPA_STAGE}/CarPlayMenu --kind {kind} --mode {mode}{hmi_arg} --yes"
    );
    let run_res = session
        .exec(&on_unit_cpa_cmd(&omap.on_prefix, &args), Duration::from_secs(1800))
        .await;

    let exec_out = match run_res {
        Ok(out) => out,
        // Do not delete staging folder if link dropped mid-install; the unit script may still be running.
        Err(e) if work.lost() => {
            return Err(format!(
                "The link dropped while the installer ran on the head unit ({e}). \
                 It finishes or rolls back by itself: keep the ignition on for 5 minutes, then check the unit."
            ));
        }
        Err(e) => return Err(give_up(session, omap, CPA_STAGE, &work, never_started("installation", &e)).await),
    };

    unstage_dir(session, omap, CPA_STAGE).await;
    // From here on it only reads.
    drop(work);

    for line in exec_out.stdout.lines().filter(|l| !l.trim().is_empty()) {
        logger.info(LOG_SRC, format!("  {line}"));
    }

    if exec_out.exit_code != 0 || !exec_out.stdout.contains("SUCCESS: install completed") {
        let last_err = exec_out
            .stdout
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .or_else(|| exec_out.stdout.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("unknown error")
            .trim();
        return Err(format!(
            "CarPlay Advanced Settings installer failed (exit {}): {last_err}. \
             Changes were rolled back; backups remain on the head unit (/var/opt/carplay-advanced-backups).",
            exec_out.exit_code
        ));
    }

    let verified = is_cpa_installed(session, omap).await.unwrap_or(false);
    let msg = if mode == "full" {
        "CarPlay Advanced Settings installed (full mode). Reboot the head unit, then open Media/Radio > CarPlay Advanced Settings."
    } else {
        "CarPlay Advanced Settings installed (HUD/cluster mode). Reboot the head unit to activate."
    };
    logger.success(LOG_SRC, msg);

    Ok(OperationResult {
        success: true,
        message: msg.into(),
        verified,
        requires_reboot: true,
        host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
        details,
    })
}

/// Shared QNX `ksh` header for NBT-AAD install/uninstall scripts (matches upstream `evoaa.rs`, but for
/// `same_file`). `same_file` returns 0 if both files are the same and 1 if not. It returns 2 if the unit has
/// no tool to tell, and 3 if it has one that cannot read them: upstream takes both for the same.
const AA_SCRIPT_ROOT: &str = r#"trap '' HUP
say() { echo "$*"; }
fail() { say "ERROR: $*"; exit 1; }
same_file() {
  a=$(cksum < $1 2>/dev/null) && b=$(cksum < $2 2>/dev/null) && [ -n "$a" ] && { [ "$a" = "$b" ]; return; }
  cmp -s $1 $2 2>/dev/null; a=$?; [ $a -le 1 ] && return $a
  case $a in 126|127) cksum < /dev/null >/dev/null 2>&1 || return 2;; esac
  return 3
}
read_only() { mount -ur $R/fs/sda0 2>/dev/null || { sleep 3; mount -ur $R/fs/sda0; } || say "WARN_RW"; }
case "$0" in */fs/sda1/opt/nbt-aad-upload/run.sh) R=${0%/fs/sda1/opt/nbt-aad-upload/run.sh};; *) fail "started the wrong way ($0). Nothing was changed.";; esac"#;

fn aa_install_script() -> String {
    format!(
        r#"{AA_SCRIPT_ROOT}
U=$R{AA_UPLOAD}; A=$R{AA_APP}; P=$R{AA_PLUGIN}; B=$A/backup; N=$A/new
put_back() {{
  rm -rf $P; [ -d $B/NbtAad ] && mv $B/NbtAad $P
  for f in nbt-aad kombi-player; do rm -f $A/$f; [ -f $B/$f ] && mv $B/$f $A/$f; done
}}
aside_failed() {{
  for f in nbt-aad kombi-player; do [ -f $B/$f ] && mv $B/$f $A/$f; done
  [ -d $B/NbtAad ] && [ ! -e $P ] && mv $B/NbtAad $P
  rm -rf $N; fail "the old files could not be moved aside (in use?): they are back as they were. Restart the head unit and try again."
}}
new_file() {{
  why="did not copy (storage full?)"
  if cp $1 $2; then
    same_file $1 $2; case $? in
      0) return;;
      2) why="could not be compared with its copy (the head unit has neither cksum nor cmp)";;
      3) why="could not be compared with its copy (read error)";;
    esac
  fi
  rm -rf $N; fail "${{1##*/}} $why. Nothing was changed."
}}
slay -f nbt-aad >/dev/null 2>&1; slay -f kombi-player >/dev/null 2>&1
mount -uw $R/fs/sda0 || fail "the system partition could not be made writable. Nothing was changed."
trap read_only 0
rm -rf $R/opt/aa.removed
mkdir -p $A ${{P%/*}} || fail "no room for the Android Auto folder. Nothing was changed."
rm -rf $N; mkdir -p $N/NbtAad || fail "no room for the new files. Nothing was changed."
for f in nbt-aad kombi-player; do new_file $U/$f $N/$f; done
for f in $U/plugin/*; do new_file $f $N/NbtAad/${{f##*/}}; done
chmod 755 $N/nbt-aad $N/kombi-player; chmod 644 $N/NbtAad/*; chmod 755 $N/NbtAad/libNbtAad.so
rm -rf $B; mkdir $B || fail "no room for the backup. Nothing was changed."
for f in nbt-aad kombi-player; do [ ! -f $A/$f ] || mv $A/$f $B/$f || aside_failed; done
[ ! -d $P ] || mv $P $B/NbtAad || aside_failed
[ ! -e $P ] || aside_failed
mv $N/NbtAad $P && mv $N/nbt-aad $A/nbt-aad && mv $N/kombi-player $A/kombi-player || {{ put_back; rm -rf $N; fail "the files could not be put in place: the old ones are back."; }}
rm -rf $N
say "Files in place (the previous ones, if any: $B)."
[ -f $A/pf.bak ] || $A/nbt-aad --pf-install
$A/nbt-aad --pf-check; C=$?
case $C in 0) say "FIREWALL_OK";; 9) say "FIREWALL_RESTART";; *) say "FIREWALL_FAILED $C";; esac
say "INSTALL_DONE"
"#
    )
}

fn aa_uninstall_script() -> String {
    format!(
        r#"{AA_SCRIPT_ROOT}
A=$R{AA_APP}; P=$R{AA_PLUGIN}; G=$R/opt/aa.removed
[ -d $P ] || [ -d $A ] || {{ say "NOT_INSTALLED"; exit 0; }}
slay -f nbt-aad >/dev/null 2>&1; slay -f kombi-player >/dev/null 2>&1
mount -uw $R/fs/sda0 || fail "the system partition could not be made writable. Nothing was changed."
trap read_only 0
if [ -f $A/pf.bak ] && [ -f $A/nbt-aad ]; then $A/nbt-aad --pf-uninstall && say "FIREWALL_RESTORED" || fail "the firewall could not be put back as it was. Nothing else was changed."; fi
rm -rf $G; mkdir $G || fail "no room to move the files aside. Nothing else was changed."
[ -d $P ] && {{ mv $P $G/NbtAad || fail "the iDrive plugin could not be removed."; }}
[ -d $A ] && {{ mv $A $G/aa || fail "the Android Auto folder could not be removed."; }}
say "UNINSTALL_DONE"
"#
    )
}

async fn read_aa_state(
    session: &SshSession,
    omap: &OmapTarget,
    expected_files: Option<&[(&str, &[u8])]>,
) -> Result<AaUnitState, String> {
    let cmd = omap.ksh_cmd(&format!(
        "[ -f {AA_APP}/nbt-aad ] && echo AA_BIN; \
         [ -f {AA_APP}/pf.bak ] && echo AA_PF; \
         [ -d {AA_PLUGIN} ] && echo AA_PLUGIN; \
         [ -d {CPA_PLUGIN} ] && echo CPA; \
         [ -f {CONN_LIB} ] && echo CARPLAY_SW; \
         ls {CARPLAY_CFG}/*.cfg >/dev/null 2>&1 && echo CARPLAY_WIFI; \
         cksum {AA_APP}/nbt-aad {AA_APP}/kombi-player {AA_PLUGIN}/* 2>/dev/null; true"
    ));
    let out = session.exec(&cmd, Duration::from_secs(20)).await?.stdout;
    let has = |k: &str| out.lines().any(|l| l.trim() == k);
    let sums: Vec<(u32, usize, String)> = out
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            Some((
                w.next()?.parse().ok()?,
                w.next()?.parse().ok()?,
                w.next()?.rsplit('/').next()?.to_string(),
            ))
        })
        .collect();

    let files_match = expected_files.is_some_and(|files| {
        files.iter().all(|(name, data)| {
            sums.iter()
                .any(|(crc, len, m)| m == *name && *len == data.len() && *crc == posix_cksum(data))
        })
    });
    let same = has("AA_PF") && files_match;

    Ok(AaUnitState {
        aa: has("AA_BIN") || has("AA_PLUGIN"),
        same,
        files_match,
        cpa: has("CPA"),
        carplay_sw: has("CARPLAY_SW"),
        carplay_wifi: has("CARPLAY_WIFI"),
    })
}

fn last_script_error(out: &str) -> String {
    out.lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("ERROR: "))
        .unwrap_or("no reason given")
        .to_string()
}

async fn install_aa(
    operation: &Operation,
    session: &SshSession,
    omap: &OmapTarget,
    rel: &AaRelease,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let mut details = Vec::new();
    let all_files: Vec<(&str, &[u8])> = rel
        .bins
        .iter()
        .chain(rel.plugin.iter())
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();

    let state = read_aa_state(session, omap, Some(&all_files)).await?;
    if state.cpa {
        return Err(
            "CarPlay Advanced Settings is installed on this head unit. CarPlay Advanced Settings \
             and Android Auto both hook the cluster and HUD and must not be installed together. \
             Uninstall CarPlay Advanced Settings first. Nothing was installed."
                .into(),
        );
    }
    if !state.carplay_sw {
        return Err(
            "This head unit's software has no CarPlay part, and Android Auto (NBT-AAD) runs on \
             CarPlay's Wi-Fi: it cannot work here. Nothing was installed."
                .into(),
        );
    }
    if !state.carplay_wifi {
        logger.warn(
            LOG_SRC,
            "CarPlay Wi-Fi settings were not found: CarPlay must work on this car for Android Auto to connect.",
        );
        details.push("Warning: CarPlay Wi-Fi settings not found".into());
    }
    if state.same {
        let msg = "Android Auto (NBT-AAD) is already installed with this exact release. Nothing to change.";
        logger.success(LOG_SRC, msg);
        return Ok(OperationResult {
            success: true,
            message: msg.into(),
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
            details,
        });
    }

    if state.aa {
        logger.info(
            LOG_SRC,
            "Existing Android Auto release detected: previous files will be backed up to /opt/aa/backup.",
        );
        details.push("Upgrade: previous files backed up to /opt/aa/backup".into());
    }

    // Stage script and payload files using verified uploads
    let work = Changing::start(operation, session)?;
    let prep = session
        .exec(
            &omap.ksh_cmd(&format!("rm -rf {AA_UPLOAD}; mkdir -p {AA_UPLOAD}/plugin")),
            Duration::from_secs(20),
        )
        .await
        .map_err(|e| work.explain(e))?;
    if prep.exit_code != 0 {
        return Err(
            "Could not create upload folder on head unit (storage full or read-only?). Nothing was installed."
                .into(),
        );
    }

    logger.info(
        LOG_SRC,
        format!(
            "Uploading NBT-AAD install script and {} payload files with checksum verification...",
            all_files.len()
        ),
    );
    let script_content = aa_install_script();
    let stage_res: Result<(), String> = async {
        session
            .upload_verified(
                &omap.remote_fs_path(&format!("{AA_UPLOAD}/run.sh")),
                script_content.as_bytes(),
                true,
            )
            .await?;
        for (name, data) in &rel.bins {
            session
                .upload_verified(
                    &omap.remote_fs_path(&format!("{AA_UPLOAD}/{name}")),
                    data,
                    true,
                )
                .await?;
        }
        for (name, data) in &rel.plugin {
            let executable = name == "libNbtAad.so";
            session
                .upload_verified(
                    &omap.remote_fs_path(&format!("{AA_UPLOAD}/plugin/{name}")),
                    data,
                    executable,
                )
                .await?;
        }
        Ok(())
    }
    .await;

    if let Err(e) = stage_res {
        let error = format!("Upload failed: {e}. Nothing was installed.");
        return Err(give_up(session, omap, AA_UPLOAD, &work, error).await);
    }

    logger.info(LOG_SRC, "Running NBT-AAD installer on head unit...");
    let run_cmd = omap.ksh_cmd(&format!(
        "/bin/ksh {AA_UPLOAD}/run.sh > {AA_UPLOAD}/run.log 2>&1 < /dev/null; R=$?; cat {AA_UPLOAD}/run.log; exit $R"
    ));
    let exec_out = match session.exec(&run_cmd, Duration::from_secs(600)).await {
        Ok(out) => out,
        // Keep the staging folder: the script may still be running on the unit.
        Err(e) if work.lost() => {
            return Err(format!(
                "The link dropped while the head unit was installing ({e}). \
                 It finishes by itself: keep the ignition on for 5 minutes, then check the unit."
            ));
        }
        Err(e) => return Err(give_up(session, omap, AA_UPLOAD, &work, never_started("installation", &e)).await),
    };

    unstage_dir(session, omap, AA_UPLOAD).await;
    // From here on it only reads.
    drop(work);

    for line in exec_out.stdout.lines().filter(|l| {
        let t = l.trim();
        !t.is_empty() && !t.contains("_DONE") && !t.starts_with("FIREWALL_") && t != "WARN_RW"
    }) {
        logger.info(LOG_SRC, format!("  {line}"));
    }
    if exec_out.stdout.lines().any(|l| l.trim() == "WARN_RW") {
        logger.warn(
            LOG_SRC,
            "System partition remained writable for now; rebooting will return it to read-only.",
        );
    }

    if exec_out.exit_code != 0 || !exec_out.stdout.contains("INSTALL_DONE") {
        return Err(format!(
            "Android Auto install stopped: {}",
            last_script_error(&exec_out.stdout)
        ));
    }

    if exec_out.stdout.contains("FIREWALL_RESTART") {
        details.push("Firewall rules updated (full head unit reboot required)".into());
    } else if exec_out.stdout.contains("FIREWALL_OK") {
        details.push("Firewall rules verified".into());
    } else if exec_out.stdout.contains("FIREWALL_FAILED") {
        logger.warn(
            LOG_SRC,
            "Android Auto firewall rules were not confirmed; NBT-AAD will manage firewall dynamically at runtime.",
        );
        details.push("Warning: firewall rules not confirmed".into());
    }

    let post_state = read_aa_state(session, omap, Some(&all_files)).await?;
    let verified = post_state.aa && post_state.files_match;

    let msg = "Android Auto (NBT-AAD) installed. Reboot the head unit, then open Media/Radio > Android Auto > Start.";
    logger.success(LOG_SRC, msg);

    Ok(OperationResult {
        success: true,
        message: msg.into(),
        verified,
        requires_reboot: true,
        host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
        details,
    })
}

/// Installs an NBT EVO package (`nbtevo_carplay_adv` or `nbtevo_aa`).
pub async fn install_nbtevo(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    archive_path: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    logger.info(
        LOG_SRC,
        format!(
            "Validating NBT EVO package '{package_id}' from {}...",
            archive_path.display()
        ),
    );
    let pkg_owned = package_id.to_string();
    let path_owned = archive_path.to_path_buf();
    let validated = tokio::task::spawn_blocking(move || validate_nbtevo_archive(&pkg_owned, &path_owned))
        .await
        .map_err(|e| format!("Archive validation task failed: {e}"))??;
    logger.info(LOG_SRC, "Archive structure and integrity validated.");

    let (session, omap) = connect_and_probe_nbtevo(params, logger).await?;

    match validated {
        ValidatedArchive::CarPlayAdv(rel) => install_carplay_adv(operation, &session, &omap, &rel, logger).await,
        ValidatedArchive::Aa(rel) => install_aa(operation, &session, &omap, &rel, logger).await,
    }
}

/// Uninstalls an NBT EVO package (`nbtevo_carplay_adv` or `nbtevo_aa`).
///
/// `nbtevo_carplay_adv` needs its release archive: only upstream's own script knows every file, link
/// and boot line it has put on the head unit.
pub async fn uninstall_nbtevo(
    operation: &Operation,
    params: &SshConnectionParams,
    package_id: &str,
    archive_path: Option<&Path>,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let cpa_release = match (package_id, archive_path) {
        ("nbtevo_aa", _) => None,
        ("nbtevo_carplay_adv", Some(path)) => match validate_nbtevo_archive(package_id, path)? {
            ValidatedArchive::CarPlayAdv(rel) => Some(rel),
            ValidatedArchive::Aa(_) => unreachable!(),
        },
        ("nbtevo_carplay_adv", None) => {
            return Err("Select a CarPlay Advanced Settings release first: its own script removes it. Nothing was changed.".into())
        }
        _ => return Err(format!("Unsupported NBT EVO package: {package_id}")),
    };

    let (session, omap) = connect_and_probe_nbtevo(params, logger).await?;

    match cpa_release {
        Some(rel) => uninstall_carplay_adv(operation, &session, &omap, &rel, logger).await,
        None => uninstall_aa(operation, &session, &omap, logger).await,
    }
}

async fn uninstall_aa(
    operation: &Operation,
    session: &SshSession,
    omap: &OmapTarget,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let mut details = Vec::new();
    let work = Changing::start(operation, session)?;
    let prep = session
        .exec(
            &omap.ksh_cmd(&format!("rm -rf {AA_UPLOAD}; mkdir -p {AA_UPLOAD}")),
            Duration::from_secs(20),
        )
        .await
        .map_err(|e| work.explain(e))?;
    if prep.exit_code != 0 {
        return Err("Could not create temporary staging folder on head unit.".into());
    }

    let script = aa_uninstall_script();
    if let Err(e) = session
        .upload_verified(
            &omap.remote_fs_path(&format!("{AA_UPLOAD}/run.sh")),
            script.as_bytes(),
            true,
        )
        .await
    {
        let error = format!("Failed to upload uninstall script: {e}");
        return Err(give_up(session, omap, AA_UPLOAD, &work, error).await);
    }

    logger.info(LOG_SRC, "Running NBT-AAD uninstaller on head unit...");
    let run_cmd = omap.ksh_cmd(&format!(
        "/bin/ksh {AA_UPLOAD}/run.sh > {AA_UPLOAD}/run.log 2>&1 < /dev/null; R=$?; cat {AA_UPLOAD}/run.log; exit $R"
    ));
    let exec_out = match session.exec(&run_cmd, Duration::from_secs(300)).await {
        Ok(out) => out,
        // Keep the staging folder: the script may still be running on the unit.
        Err(e) if work.lost() => {
            return Err(format!(
                "The link dropped while the head unit was removing Android Auto ({e}). \
                 It finishes by itself: keep the ignition on for 5 minutes, then check the unit."
            ));
        }
        Err(e) => return Err(give_up(session, omap, AA_UPLOAD, &work, never_started("removal", &e)).await),
    };

    unstage_dir(session, omap, AA_UPLOAD).await;
    // From here on it only reads.
    drop(work);

    if exec_out.exit_code == 0 && exec_out.stdout.contains("NOT_INSTALLED") {
        let msg = "Android Auto (NBT-AAD) is not installed: nothing to remove.";
        logger.info(LOG_SRC, msg);
        return Ok(OperationResult {
            success: true,
            message: msg.into(),
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
            details,
        });
    }

    if exec_out.exit_code != 0 || !exec_out.stdout.contains("UNINSTALL_DONE") {
        return Err(format!(
            "Could not remove Android Auto: {}",
            last_script_error(&exec_out.stdout)
        ));
    }

    let fw_restored = exec_out.stdout.contains("FIREWALL_RESTORED");
    if fw_restored {
        details.push("Firewall configuration restored from pf.bak".into());
    }

    let still_present = is_aa_installed(session, omap).await.unwrap_or(true);
    let msg = if fw_restored {
        "Android Auto (NBT-AAD) removed and firewall restored. Reboot the head unit."
    } else {
        "Android Auto (NBT-AAD) removed. Reboot the head unit."
    };
    logger.success(LOG_SRC, msg);

    Ok(OperationResult {
        success: true,
        message: msg.into(),
        verified: !still_present,
        requires_reboot: true,
        host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
        details,
    })
}

/// What upstream's `carplay-advanced.sh uninstall` reported.
#[derive(Debug, PartialEq, Eq)]
enum CpaUninstall {
    Removed,
    NotInstalled,
    Failed(String),
}

fn cpa_uninstall_outcome(exit_code: i32, stdout: &str) -> CpaUninstall {
    if exit_code == 0 && stdout.contains("SUCCESS: uninstall completed") {
        CpaUninstall::Removed
    } else if exit_code == 0 && stdout.contains("Already uninstalled") {
        CpaUninstall::NotInstalled
    } else {
        let lines = || stdout.lines().rev().map(str::trim).filter(|l| !l.is_empty());
        let reason = lines()
            .find(|l| l.contains("ERROR"))
            .or_else(|| lines().next())
            .unwrap_or("no reason given");
        CpaUninstall::Failed(reason.to_string())
    }
}

async fn uninstall_carplay_adv(
    operation: &Operation,
    session: &SshSession,
    omap: &OmapTarget,
    rel: &CarPlayAdvRelease,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let out = session
        .exec(&omap.ksh_cmd(&cpa_state_script()), Duration::from_secs(15))
        .await?;
    let state = parse_cpa_state(out.exit_code, &out.stdout)?;
    if uninstaller_too_old(&rel.script, &state) {
        return Err(
            "The chosen release is older than the installed one and would leave files behind. \
             Choose the installed release or a newer one. Nothing was changed."
                .into(),
        );
    }

    let work = Changing::start(operation, session)?;
    let prep = session
        .exec(
            &omap.ksh_cmd(&format!("rm -rf {CPA_STAGE}; mkdir -p {CPA_STAGE}")),
            Duration::from_secs(20),
        )
        .await
        .map_err(|e| work.explain(e))?;
    if prep.exit_code != 0 {
        return Err("Could not create temporary staging folder on head unit.".into());
    }

    if let Err(e) = session
        .upload_verified(
            &omap.remote_fs_path(&format!("{CPA_STAGE}/{CPA_SCRIPT}")),
            &rel.script,
            true,
        )
        .await
    {
        let error = format!("Failed to upload uninstall script: {e}");
        return Err(give_up(session, omap, CPA_STAGE, &work, error).await);
    }

    logger.info(LOG_SRC, "Running CarPlay Advanced Settings' own uninstaller on head unit...");
    let exec_out = match session
        .exec(
            &on_unit_cpa_cmd(&omap.on_prefix, "uninstall --yes"),
            Duration::from_secs(600),
        )
        .await
    {
        Ok(out) => out,
        // Keep the staging folder: the script may still be running on the unit.
        Err(e) if work.lost() => {
            return Err(format!(
                "The link dropped while the uninstaller ran on the head unit ({e}). \
                 It finishes or rolls back by itself: keep the ignition on for 5 minutes, then check the unit."
            ));
        }
        Err(e) => return Err(give_up(session, omap, CPA_STAGE, &work, never_started("removal", &e)).await),
    };
    unstage_dir(session, omap, CPA_STAGE).await;
    // From here on it only reads.
    drop(work);

    let details: Vec<String> = exec_out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    for line in &details {
        logger.info(LOG_SRC, format!("  {line}"));
    }

    let (msg, verified, requires_reboot) =
        match cpa_uninstall_outcome(exec_out.exit_code, &exec_out.stdout) {
            CpaUninstall::Failed(reason) => {
                return Err(format!("Could not remove CarPlay Advanced Settings: {reason}"));
            }
            CpaUninstall::NotInstalled => (
                "CarPlay Advanced Settings is not installed: nothing to remove.",
                true,
                false,
            ),
            CpaUninstall::Removed => (
                "CarPlay Advanced Settings removed. Reboot the head unit.",
                !is_cpa_installed(session, omap).await.unwrap_or(true),
                true,
            ),
        };
    logger.success(LOG_SRC, msg);

    Ok(OperationResult {
        success: true,
        message: msg.into(),
        verified,
        requires_reboot,
        host_key_fingerprint: Some(session.host_key_fingerprint.clone()),
        details,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::archive::{extract_archive_by_name, extract_zip_bytes};
    use crate::core::ssh::fake;
    use crate::units::own_work::{own_job_may_run, with_own_work, OwnWork, Restarting, UNIT_RESTARTS};

    fn extract_entries_from_bytes(filename: &str, bytes: &[u8]) -> Result<Vec<ArchiveEntry>, String> {
        let lower = filename.to_ascii_lowercase();
        if lower.ends_with(".nbtpkg") {
            extract_zip_bytes(bytes)
        } else {
            extract_archive_by_name(filename, bytes)
        }
    }

    fn build_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn build_aa_nbtpkg(files: &[(&str, &[u8])], corrupt_hash_for: Option<&str>) -> Vec<u8> {
        let contents: Vec<serde_json::Value> = files
            .iter()
            .map(|(path, data)| {
                let sum = if Some(*path) == corrupt_hash_for {
                    "0000".to_string()
                } else {
                    sha256_hex(data)
                };
                serde_json::json!({ "path": path, "sha256": sum })
            })
            .collect();
        let manifest = serde_json::json!({ "contents": contents }).to_string();

        let mut all: Vec<(&str, &[u8])> = vec![("manifest.json", manifest.as_bytes())];
        all.extend_from_slice(files);
        build_zip(&all)
    }

    #[test]
    fn validates_carplay_adv_archive() {
        let base = vec![
            (format!("{CPA_DIR}/{CPA_SCRIPT}"), b"#!/bin/sh\necho ok\n".as_slice()),
            (format!("{CPA_DIR}/plugin/CarPlayMenu.manifest"), b"manifest".as_slice()),
            (format!("{CPA_DIR}/plugin/libcpreboot.so"), b"elf".as_slice()),
            (format!("{CPA_DIR}/plugin/boot.sh"), b"#!/bin/sh".as_slice()),
            (format!("{CPA_DIR}/src/main.cpp"), b"// ignored source".as_slice()),
        ];
        let zip_bytes = build_zip(
            &base
                .iter()
                .map(|(n, d)| (n.as_str(), *d))
                .collect::<Vec<_>>(),
        );
        let entries = extract_entries_from_bytes("nbtevo-carplay-advanced.zip", &zip_bytes).unwrap();
        let rel = parse_carplay_adv_entries(entries).unwrap();
        assert_eq!(rel.script, b"#!/bin/sh\necho ok\n");
        assert_eq!(rel.plugin.len(), 3);

        // Missing carplay-advanced.sh
        let missing_script = build_zip(&[
            (&format!("{CPA_DIR}/plugin/CarPlayMenu.manifest"), b"m"),
            (&format!("{CPA_DIR}/plugin/libcpreboot.so"), b"r"),
            (&format!("{CPA_DIR}/plugin/boot.sh"), b"b"),
        ]);
        let entries = extract_entries_from_bytes("nbtevo-carplay-advanced.zip", &missing_script).unwrap();
        assert!(parse_carplay_adv_entries(entries)
            .unwrap_err()
            .contains("carplay-advanced.sh"));

        // Missing required plugin file
        let missing_plugin = build_zip(&[
            (&format!("{CPA_DIR}/{CPA_SCRIPT}"), b"s"),
            (&format!("{CPA_DIR}/plugin/CarPlayMenu.manifest"), b"m"),
            (&format!("{CPA_DIR}/plugin/boot.sh"), b"b"),
        ]);
        let entries = extract_entries_from_bytes("nbtevo-carplay-advanced.zip", &missing_plugin).unwrap();
        assert!(parse_carplay_adv_entries(entries)
            .unwrap_err()
            .contains("libcpreboot.so"));

        // File outside expected root folder
        let mut outside = base.clone();
        outside.push(("other/evil.sh".to_string(), b"bad".as_slice()));
        let outside_zip = build_zip(
            &outside
                .iter()
                .map(|(n, d)| (n.as_str(), *d))
                .collect::<Vec<_>>(),
        );
        let entries = extract_entries_from_bytes("nbtevo-carplay-advanced.zip", &outside_zip).unwrap();
        assert!(parse_carplay_adv_entries(entries)
            .unwrap_err()
            .contains("outside"));

        // Unsafe filename with space
        let mut odd = base;
        odd.push((format!("{CPA_DIR}/plugin/bad name.sh"), b"x".as_slice()));
        let odd_zip = build_zip(
            &odd.iter()
                .map(|(n, d)| (n.as_str(), *d))
                .collect::<Vec<_>>(),
        );
        let entries = extract_entries_from_bytes("nbtevo-carplay-advanced.zip", &odd_zip).unwrap();
        assert!(parse_carplay_adv_entries(entries)
            .unwrap_err()
            .contains("unsafe file name"));

        // Corrupt zip
        assert!(extract_entries_from_bytes("nbtevo-carplay-advanced.zip", b"not a zip").is_err());
    }

    const AA_FILES: [&str; 7] = [
        "payload/nbt-aad",
        "payload/kombi-player",
        "payload/plugin/NbtAad.manifest",
        "payload/plugin/NbtAad.xml",
        "payload/plugin/NbtAad_ALL_Images.zip",
        "payload/plugin/NbtAad_ALL_Texts.zip",
        "payload/plugin/libNbtAad.so",
    ];

    /// The id, file name and content of a small package that passes the check.
    pub(crate) fn small_package() -> (&'static str, &'static str, Vec<u8>) {
        ("nbtevo_aa", "aa.nbtpkg", build_aa_nbtpkg(&AA_FILES.map(|n| (n, n.as_bytes())), None))
    }

    #[test]
    fn validates_nbtevo_aa_archive() {
        let files = AA_FILES.map(|n| (n, n.as_bytes()));

        // Valid .nbtpkg
        let valid_pkg = build_aa_nbtpkg(&files, None);
        let entries =
            extract_entries_from_bytes("com.github.sq00ky.android-auto-1.9.133.nbtpkg", &valid_pkg)
                .unwrap();
        let rel = parse_aa_entries(entries).unwrap();
        assert_eq!(rel.bins.len(), 2);
        assert_eq!(rel.plugin.len(), 5);
        assert_eq!(rel.bins[0].0, "nbt-aad");
        assert_eq!(rel.plugin[4].0, "libNbtAad.so");

        // Manifest checksum mismatch
        let bad_hash_pkg = build_aa_nbtpkg(&files, Some("payload/plugin/libNbtAad.so"));
        let entries = extract_entries_from_bytes("aa.nbtpkg", &bad_hash_pkg).unwrap();
        assert!(parse_aa_entries(entries)
            .unwrap_err()
            .contains("does not match its manifest checksum"));

        // Missing required binary
        let missing_bin_pkg = build_aa_nbtpkg(&files[1..], None);
        let entries = extract_entries_from_bytes("aa.nbtpkg", &missing_bin_pkg).unwrap();
        assert!(parse_aa_entries(entries)
            .unwrap_err()
            .contains("has no payload/nbt-aad"));

        // Missing manifest.json
        let no_manifest_pkg = build_zip(&files);
        let entries = extract_entries_from_bytes("aa.zip", &no_manifest_pkg).unwrap();
        assert!(parse_aa_entries(entries)
            .unwrap_err()
            .contains("has no manifest.json"));

        // Corrupt archive
        assert!(extract_entries_from_bytes("aa.nbtpkg", b"junk").is_err());
    }

    #[test]
    fn supported_table_and_id6_detection() {
        const TABLE: &str = "x\nsupported_table() {\n    cat <<'EOF'\n# software file sha256\n\
            A_1  HmiMain3D  aa\nA_1  libconn_carplay.so  cc\nA_1  scan  none\n\
            B_2  HmiMain3D  bb\nB_2  fullscreen  pbw1607\nEOF\n}\n";
        let t = supported_table(TABLE);
        assert_eq!(supported_as(&t, "aa", "cc").as_deref(), Some("A_1"));
        assert_eq!(supported_as(&t, "aa", "wrong"), None);
        assert_eq!(supported_as(&t, "bb", "missing").as_deref(), Some("B_2"));

        let mut hmi = vec![0u8; 256];
        assert!(!is_id6(&hmi));
        hmi[100..124].copy_from_slice(&ID6_HEAD);
        hmi[124..128].copy_from_slice(&ID6_TAILS[2]);
        assert!(is_id6(&hmi));
    }

    #[test]
    fn cpa_uninstall_trusts_only_the_scripts_own_success_line() {
        assert_eq!(
            cpa_uninstall_outcome(0, "Link removed: /opt/conn/bin/carplay/mm-ipod\nSUCCESS: uninstall completed. Previous files: /b ; system originals: /o\n"),
            CpaUninstall::Removed
        );
        assert_eq!(
            cpa_uninstall_outcome(0, "Already uninstalled. No changes.\n"),
            CpaUninstall::NotInstalled
        );
        assert_eq!(
            cpa_uninstall_outcome(1, "Action: uninstall\nERROR: Cannot remount / writable.\nrolled back\n"),
            CpaUninstall::Failed("ERROR: Cannot remount / writable.".into())
        );
        assert!(matches!(cpa_uninstall_outcome(0, ""), CpaUninstall::Failed(_)));
    }

    #[test]
    fn hud_mode_needs_a_release_with_the_restart_guard() {
        let guarded = |line: &str| has_hud_guard(script_version(line.as_bytes()).as_ref());
        for old in ["VERSION=1.5.3", "VERSION=2.0.0-beta.19", "echo no version", "VERSION=x"] {
            assert!(!guarded(old), "{old}");
        }
        for new in ["#!/bin/sh\nVERSION=2.0.0-rc.1\n", "VERSION=2.0.0-rc.10", "VERSION=2.0.0", "VERSION=2.1.0-beta.1"] {
            assert!(guarded(new), "{new}");
        }
        assert!(!is_at_least(parse_version("2.0.0").as_ref(), "not a version"));
    }

    #[test]
    fn an_older_uninstaller_is_refused() {
        let old = b"VERSION=1.5.3\n";
        let new = b"VERSION=2.0.0-rc.1\nCLUSTERHUD_HOME=/x/clusterhud\n";
        let too_old = |script: &[u8], version: &str, clusterhud: bool| {
            uninstaller_too_old(script, &CpaState { version: parse_version(version), clusterhud })
        };
        assert!(too_old(old, "2.0.0-rc.1", true));
        assert!(too_old(old, "", true));
        assert!(!too_old(new, "2.0.0-rc.1", true));
        assert!(!too_old(new, "2.0.0-beta.19", false));
        assert!(!too_old(new, "2.0.0-rc.1+build.7", false));
        assert!(!too_old(old, "", false));
    }

    #[test]
    fn an_unreadable_state_is_never_taken_for_nothing_installed() {
        let state = |version: &str, clusterhud| Ok(CpaState { version: parse_version(version), clusterhud });
        assert_eq!(parse_cpa_state(0, "RECORD_END\nSTATE_END\n"), state("", false));
        assert_eq!(parse_cpa_state(0, "RECORD_END\nCHS_ON\nSTATE_END\n"), state("", true));
        assert_eq!(
            parse_cpa_state(0, "RECORD\nversion=2.0.0-rc.1\nnote=CHS_ON\nCHS_ON\n\nRECORD_END\nSTATE_END\n"),
            state("2.0.0-rc.1", false)
        );
        for (exit_code, cut) in [(0, ""), (0, "RECORD_END\n"), (0, "RECORD\nversion=2.0.0\n"), (1, "RECORD_END\nSTATE_END\n")] {
            assert!(parse_cpa_state(exit_code, cut).unwrap_err().starts_with("Could not read"), "{cut}");
        }
        for damaged in ["RECORD\n\nRECORD_END\nSTATE_END\n", "RECORD\nversion=?\n\nRECORD_END\nSTATE_END\n"] {
            assert!(parse_cpa_state(0, damaged).unwrap_err().contains("its version cannot be read"), "{damaged}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_state_script_prints_what_the_parser_expects() {
        let dir = std::env::temp_dir().join(format!("cpa-state-{}", std::process::id()));
        let (record, user) = (dir.join("install_record"), dir.join("carplay"));
        std::fs::create_dir_all(&dir).unwrap();
        let script = cpa_state_script()
            .replace(CPA_RECORD, record.to_str().unwrap())
            .replace(CPA_CLUSTERHUD_USER, user.to_str().unwrap());
        assert!(!script.contains('\''), "runs inside single quotes on the unit");
        let run = || {
            let out = std::process::Command::new("/bin/sh").args(["-c", &script]).output().unwrap();
            parse_cpa_state(out.status.code().unwrap(), &String::from_utf8_lossy(&out.stdout))
        };
        assert_eq!(run(), Ok(CpaState { version: None, clusterhud: false }));
        std::fs::write(&user, b"").unwrap();
        std::fs::write(&record, b"mode=hud\nversion=2.0.0").unwrap(); // no final line break
        assert_eq!(run(), Ok(CpaState { version: parse_version("2.0.0"), clusterhud: true }));
        std::fs::remove_file(&record).unwrap();
        std::fs::create_dir(&record).unwrap(); // there, but `cat` fails
        assert!(run().unwrap_err().starts_with("Could not read"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cpa_command_runs_wholly_on_omap() {
        let cmd = on_unit_cpa_cmd("on -f hu-omap ", "install --yes");
        let inside = cmd
            .strip_prefix("on -f hu-omap /bin/ksh -c '")
            .and_then(|r| r.strip_suffix('\''))
            .expect("single-quoted ksh command on hu-omap");
        assert!(inside.contains("> /fs/sda1/opt/carplay-advanced-upload/run.log"));
        assert!(inside.ends_with("exit $R"));
        assert!(!inside.contains('\''));
    }

    #[test]
    fn an_unreadable_carplay_library_is_not_taken_for_an_unlisted_build() {
        let logs = std::env::temp_dir().join(format!("idi-cpa-library-{}", std::process::id()));
        let (result, commands) = with_own_work(OwnWork::NONE, || fake::block_on(async {
            let (session, seen) = fake::connect(|command| match command {
                c if c == format!("cat '{CONN_LIB}'") => vec![fake::Step::Eof, fake::Step::Close],
                c if c.starts_with("cat ") => fake::done(0, "hmi"),
                c if c.contains("echo CARPLAY_SW") => fake::done(0, "CARPLAY_SW\n"),
                _ => fake::done(0, ""),
            })
            .await;
            let omap = OmapTarget { on_prefix: String::new(), fs_prefix: String::new() };
            let rel = CarPlayAdvRelease { script: b"VERSION=1.5.3\n".to_vec(), plugin: Vec::new() };
            let operation = Operation::start(UnitFamily::Nbtevo).unwrap();
            let result = install_carplay_adv(&operation, &session, &omap, &rel, &Logger::new(logs.clone())).await;
            let commands = seen.commands.lock().unwrap().clone();
            (result, commands)
        }));
        let _ = std::fs::remove_dir_all(&logs);
        let error = result.unwrap_err();
        assert!(error.starts_with("Could not read the head unit's CarPlay library"), "{error}");
        assert!(commands.last().unwrap().starts_with("cat "), "{commands:?}");
    }

    /// The real script in a folder of this computer, with only the tools that it gets here.
    #[cfg(unix)]
    #[test]
    fn a_copy_that_nobody_can_check_replaces_nothing() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let base = std::env::temp_dir().join(format!("idi-aa-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let install = |name: &str, checks: &[&str], fakes: &[(&str, &str)]| {
            let (root, tools) = (base.join(name), base.join(name).join("tools"));
            let put = |path: &str, text: &str| {
                let path = root.join(path.trim_start_matches('/'));
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, text).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            };
            for file in ["nbt-aad", "kombi-player", "plugin/libNbtAad.so"] {
                put(&format!("{AA_UPLOAD}/{file}"), "#!/bin/sh\nexit 0 # new\n");
            }
            put(&format!("{AA_UPLOAD}/run.sh"), &aa_install_script());
            for file in ["nbt-aad", "kombi-player"] {
                put(&format!("{AA_APP}/{file}"), "#!/bin/sh\nexit 0 # old\n");
            }
            put(&format!("{AA_PLUGIN}/libNbtAad.so"), "old");
            for tool in ["slay", "mount"] {
                put(&format!("tools/{tool}"), "#!/bin/sh\nexit 0\n");
            }
            for (tool, program) in fakes {
                put(&format!("tools/{tool}"), program);
            }
            for tool in ["rm", "mkdir", "mv", "chmod", "cp"].iter().chain(checks) {
                if tools.join(tool).exists() {
                    continue;
                }
                let place = ["/bin", "/usr/bin"].iter().map(|dir| Path::new(dir).join(tool)).find(|p| p.exists());
                symlink(place.unwrap(), tools.join(tool)).unwrap();
            }
            let out = std::process::Command::new("/bin/sh")
                .arg(root.join(&AA_UPLOAD[1..]).join("run.sh"))
                .env("PATH", &tools)
                .output()
                .unwrap();
            let text = String::from_utf8(out.stdout).unwrap();
            let is_new = |path: String| std::fs::read_to_string(root.join(&path[1..])).unwrap().contains("new");
            let there = [format!("{AA_APP}/nbt-aad"), format!("{AA_APP}/kombi-player"), format!("{AA_PLUGIN}/libNbtAad.so")];
            let new: Vec<bool> = there.into_iter().map(is_new).collect();
            assert!(new.iter().all(|n| *n == new[0]), "{name}: {text}");
            assert_eq!(new[0], out.status.success() && text.contains("INSTALL_DONE"), "{name}: {text}");
            (new[0], last_script_error(&text))
        };

        const NOT_COPIED: &str = "did not copy (storage full?)";
        const NO_TOOL: &str = "could not be compared with its copy (the head unit has neither cksum nor cmp)";
        const NOT_READ: &str = "could not be compared with its copy (read error)";
        let half = ("cp", "#!/bin/sh\nprintf half > \"$2\"\n");
        // The exit codes that these tools have for an error.
        let cp_fails = ("cp", "#!/bin/sh\nexit 2\n");
        let cmp_fails = ("cmp", "#!/bin/sh\nexit 2\n");
        // It works, but not with these files.
        let cksum_fails = ("cksum", "#!/bin/sh\nread line && exit 1\necho 4294967295 0\n");
        for checks in [&["cksum"][..], &["cmp"], &["cksum", "cmp"]] {
            assert!(install(&checks.concat(), checks, &[]).0, "{checks:?}");
        }
        // One of the two is enough.
        assert!(install("cksum-fails-cmp", &["cmp"], &[cksum_fails]).0);
        assert!(install("cksum-cmp-fails", &["cksum"], &[cmp_fails]).0);
        for (name, checks, fakes, why) in [
            ("cksum-half", &["cksum"][..], &[half][..], NOT_COPIED),
            ("cmp-half", &["cmp"], &[half], NOT_COPIED),
            ("cp-fails", &["cksum"], &[cp_fails], NOT_COPIED),
            ("cp-fails-none", &[], &[cp_fails], NOT_COPIED),
            ("none", &[], &[], NO_TOOL),
            ("none-half", &[], &[half], NO_TOOL),
            ("cmp-fails", &[], &[cmp_fails], NOT_READ),
            ("cksum-fails", &[], &[cksum_fails], NOT_READ),
            ("both-fail", &[], &[cksum_fails, cmp_fails], NOT_READ),
        ] {
            let (new, error) = install(name, checks, fakes);
            assert!(!new && error == format!("nbt-aad {why}. Nothing was changed."), "{name}: {error}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_dropped_link_keeps_the_running_aa_uninstaller() {
        let logs = std::env::temp_dir().join(format!("idi-aa-uninstall-{}", std::process::id()));
        let script = aa_uninstall_script();
        let sum = format!("{} {} x", posix_cksum(script.as_bytes()), script.len());
        let (result, commands) = with_own_work(OwnWork::NONE, || fake::block_on(async {
            let (session, seen) = fake::connect(move |command| match command {
                c if c.contains("/run.log") => vec![fake::Step::Eof, fake::Step::Close],
                c if c.starts_with("cksum") => fake::done(0, &sum),
                _ => fake::done(0, ""),
            })
            .await;
            let omap = OmapTarget { on_prefix: String::new(), fs_prefix: String::new() };
            let operation = Operation::start(UnitFamily::Nbtevo).unwrap();
            let result = uninstall_aa(&operation, &session, &omap, &Logger::new(logs.clone())).await;
            let commands = seen.commands.lock().unwrap().clone();
            (result, commands)
        }));
        let _ = std::fs::remove_dir_all(&logs);
        assert!(result.unwrap_err().starts_with("The link dropped while the head unit was removing"));
        assert!(commands.last().unwrap().contains("/run.log"), "{commands:?}");
    }

    /// Installs or removes a package on a unit where all goes well, except where `answer` has another answer
    /// to command number `n`. Returns the commands too.
    fn run_on_unit(
        package: &'static str,
        install: bool,
        answer: impl Fn(usize, &str) -> Option<Vec<fake::Step>> + Send + 'static,
    ) -> (Result<OperationResult, String>, Vec<String>) {
        let logs = std::env::temp_dir().join(format!("idi-evo-run-{}", std::process::id()));
        let logger = Logger::new(logs.clone());
        let files = |names: &[&str]| names.iter().map(|n| (n.to_string(), b"x".to_vec())).collect::<Vec<_>>();
        let cpa = CarPlayAdvRelease { script: b"VERSION=2.0.0\n".to_vec(), plugin: files(&["boot.sh"]) };
        let aa = AaRelease { bins: files(&["nbt-aad"]), plugin: files(&["libNbtAad.so"]) };
        let script = match (package, install) {
            ("aa", true) => aa_install_script().into_bytes(),
            ("aa", false) => aa_uninstall_script().into_bytes(),
            _ => cpa.script.clone(),
        };
        let sum = |data: &[u8]| format!("{} {} x", posix_cksum(data), data.len());
        let (of_script, of_file) = (sum(&script), sum(b"x"));
        let result = fake::block_on(async {
            let n = std::sync::atomic::AtomicUsize::new(0);
            let (session, seen) = fake::connect(move |command| {
                if let Some(steps) = answer(n.fetch_add(1, std::sync::atomic::Ordering::Relaxed), command) {
                    return steps;
                }
                match command {
                    c if c.contains("/run.log") => fake::done(0, SCRIPT_ENDS_WELL),
                    c if c.starts_with("cksum") && c.contains(".sh.tmp") && !c.contains("boot.sh") => {
                        fake::done(0, &of_script)
                    }
                    c if c.starts_with("cksum") => fake::done(0, &of_file),
                    c if c.contains("echo RECORD_END") => fake::done(0, "RECORD_END\nSTATE_END\n"),
                    c if c.contains("walk()") => fake::done(0, &format!("{START_SCREEN}\n")),
                    c if c.contains("echo CARPLAY_SW") => fake::done(0, "CARPLAY_SW\n"),
                    c if c.starts_with("cat '") => fake::done(0, "content"),
                    _ => fake::done(0, ""),
                }
            })
            .await;
            let omap = OmapTarget { on_prefix: String::new(), fs_prefix: String::new() };
            let operation = Operation::start(UnitFamily::Nbtevo).unwrap();
            let result = match (package, install) {
                ("aa", true) => install_aa(&operation, &session, &omap, &aa, &logger).await,
                ("aa", false) => uninstall_aa(&operation, &session, &omap, &logger).await,
                (_, true) => install_carplay_adv(&operation, &session, &omap, &cpa, &logger).await,
                (_, false) => uninstall_carplay_adv(&operation, &session, &omap, &cpa, &logger).await,
            };
            let commands = seen.commands.lock().unwrap().clone();
            (result, commands)
        });
        for entry in logger.snapshot() {
            if let Some((_, zip)) = entry.message.split_once(" head unit files to ") {
                std::fs::remove_file(zip).unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(&logs);
        result
    }

    const OPERATIONS: [(&str, bool); 4] = [("aa", true), ("aa", false), ("cpa", true), ("cpa", false)];
    const SCRIPT_ENDS_WELL: &str =
        "INSTALL_DONE\nUNINSTALL_DONE\nSUCCESS: install completed\nSUCCESS: uninstall completed\n";

    /// The numbers of the first and the last command that change the unit.
    fn changes(commands: &[String]) -> std::ops::RangeInclusive<usize> {
        let is_change = |c: &String| c.contains("rm -rf ");
        commands.iter().position(is_change).unwrap()..=commands.iter().rposition(is_change).unwrap()
    }

    #[test]
    fn no_restart_while_this_app_changes_the_unit() {
        for (package, install) in OPERATIONS {
            with_own_work(OwnWork::NONE, || {
                let allowed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                let seen = allowed.clone();
                let (result, commands) = run_on_unit(package, install, move |_, _| {
                    seen.lock().unwrap().push(Restarting::start().is_ok());
                    None
                });
                result.unwrap();
                assert!(commands.iter().any(|c| c.contains("/run.log")));
                let changes = changes(&commands);
                let expected: Vec<bool> = (0..commands.len()).map(|n| !changes.contains(&n)).collect();
                assert_eq!(*allowed.lock().unwrap(), expected, "{package} {install}: {commands:#?}");
                // The restart that activates the package.
                assert!(!own_job_may_run(false) && Restarting::start().is_ok());
            });
        }
    }

    #[test]
    fn whatever_goes_on_without_the_link_counts_as_lost() {
        for (package, install) in OPERATIONS {
            let (_, commands) = with_own_work(OwnWork::NONE, || run_on_unit(package, install, |_, _| None));
            let changes = changes(&commands);
            for (n, command) in commands.iter().enumerate() {
                let case = format!("{package} {install}: {command}");
                let runs_script = command.contains("/run.log");
                let run = |answer: fn() -> Vec<fake::Step>| {
                    with_own_work(OwnWork::NONE, || {
                        let (result, commands) = run_on_unit(package, install, move |at, _| (at == n).then(answer));
                        (own_job_may_run(false), result.err().unwrap_or_default(), commands)
                    })
                };
                let (lost, error, seen) = run(|| vec![fake::Step::Disconnect]);
                assert_eq!(lost, changes.contains(&n), "{case}");
                // The script ends by itself, and needs its folder until then.
                assert_eq!(error.starts_with("The link dropped while the "), runs_script, "{case}: {error}");
                assert!(!runs_script || seen.last() == Some(command), "{case}: {seen:#?}");
                // The next one has to wait. After the script nothing is left that could.
                assert!(!lost || n == *changes.end() || error.contains("5 minutes"), "{case}: {error}");
                assert!(lost || !error.contains("5 minutes"), "{case}: {error}");

                // It ended, or never began.
                let (lost, error, _) = run(|| fake::done(1, "ERROR: x\n"));
                assert!(!lost && !error.contains("5 minutes"), "{case}: {error}");
                assert!(!runs_script || !error.is_empty(), "{case}");
                let (lost, error, seen) = run(|| vec![fake::Step::Refuse]);
                assert!(!lost && !error.contains("5 minutes"), "{case}: {error}");
                if runs_script {
                    let what = if install { "installation" } else { "removal" };
                    assert_eq!(
                        error,
                        format!("The {what} could not be started: The head unit refused to run a command over SSH. Nothing was changed on the head unit."),
                    );
                    assert!(seen.last().unwrap().contains("rm -rf "), "{case}: {seen:#?}");
                }
            }
        }
    }

    #[test]
    fn nothing_is_changed_while_the_unit_goes_down() {
        for (package, install) in OPERATIONS {
            let (_, all) = with_own_work(OwnWork::NONE, || run_on_unit(package, install, |_, _| None));
            with_own_work(OwnWork { restarts: 1, ..OwnWork::NONE }, || {
                let (result, commands) = run_on_unit(package, install, |_, _| None);
                assert_eq!(result.unwrap_err(), UNIT_RESTARTS);
                assert_eq!(commands, all[..*changes(&all).start()]);
                assert!(!own_job_may_run(false));
            });
        }
    }
}
