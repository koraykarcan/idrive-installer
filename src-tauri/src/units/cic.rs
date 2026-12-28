//! BMW CIC HIGH (iDrive 3, 2009-2013) USB stick preparation and post-install log reader.
//!
//! Supported packages:
//! - `cic_aa`: AAPlugin (`josemalm32/bmw-cic-androidauto`).
//!   CRITICAL LEGAL/SECURITY RULE: The upstream release archive contains a third-party
//!   `AAHU.CRT` and `AAHU.KEY`. Those bundled files are NEVER copied to the USB stick and
//!   are actively refused if supplied by the user. The user must supply their own Android Auto
//!   head-unit certificate and key.
//! - `cic_carplay`: CPPlugin (`wdijahah/bmw-cic-mmi`).
//!   Requires the user's own MFi identity (`MFI/certificate.p7b` + `MFI/identity.pk8`) in
//!   install mode.

use crate::core::archive::{extract_archive_from_path, sanitize_archive_path, ArchiveEntry};
use crate::core::http::sha256_file;
use crate::core::logger::Logger;
use crate::units::OperationResult;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const LOG_SOURCE: &str = "cic";
const MAX_LOG_FILE_BYTES: usize = 64 * 1024;
const MAX_LOG_FILES: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CicStickReport {
    pub has_install_log: bool,
    pub status_summary: String,
    pub log_files: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CicPackageKind {
    AndroidAuto,
    CarPlay,
}

struct CicPluginSpec {
    kind: CicPackageKind,
    display_name: &'static str,
    crt_rel: &'static str,
    key_rel: &'static str,
    required_install_files: &'static [&'static str],
    /// File only the installer has: an archive with it would install the plugin again.
    installer_file: &'static str,
    /// File that marks an archive able to remove the plugin.
    uninstall_marker: &'static str,
}

impl CicPluginSpec {
    fn from_package_id(package_id: &str) -> Result<Self, String> {
        match package_id {
            "cic_aa" => Ok(Self {
                kind: CicPackageKind::AndroidAuto,
                display_name: "CIC Android Auto (AAPlugin)",
                crt_rel: "AAHU.CRT",
                key_rel: "AAHU.KEY",
                required_install_files: &["copie_scr.sh", "AAP/AAPlugin.so"],
                installer_file: "AAP/AAPlugin.so",
                uninstall_marker: "AAPUNINST/dspload",
            }),
            "cic_carplay" => Ok(Self {
                kind: CicPackageKind::CarPlay,
                display_name: "CIC CarPlay (CPPlugin)",
                crt_rel: "MFI/certificate.p7b",
                key_rel: "MFI/identity.pk8",
                required_install_files: &["copie_scr.sh", "CPL/CPPlugin.so"],
                installer_file: "CPL/CPPlugin.so",
                // Since 2026.12.16 the install stick's menu also removes; before, a recovery archive did.
                uninstall_marker: "INSTMENU/uninstall.sh",
            }),
            other => Err(format!(
                "Unsupported CIC package_id '{other}'. Expected 'cic_aa' or 'cic_carplay'."
            )),
        }
    }

    fn is_bundled_cred_path(&self, normalized_path: &str) -> bool {
        if normalized_path.eq_ignore_ascii_case(self.crt_rel)
            || normalized_path.eq_ignore_ascii_case(self.key_rel)
        {
            return true;
        }
        // Also catch any nested AAHU.CRT / AAHU.KEY in AA archives so third-party certs
        // can never slip onto the stick regardless of archive directory layout.
        if self.kind == CicPackageKind::AndroidAuto {
            if let Some(file_name) = normalized_path.rsplit('/').next() {
                if file_name.eq_ignore_ascii_case("AAHU.CRT")
                    || file_name.eq_ignore_ascii_case("AAHU.KEY")
                {
                    return true;
                }
            }
        }
        false
    }
}

/// Strips ASCII whitespace so certificates formatted with different line endings compare equal.
fn strip_ascii_whitespace(data: &[u8]) -> Vec<u8> {
    data.iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect()
}

fn is_der_sequence(data: &[u8]) -> bool {
    data.len() >= 32 && data[0] == 0x30
}

fn is_pem_certificate(data: &[u8]) -> bool {
    let text = String::from_utf8_lossy(data);
    text.contains("-----BEGIN CERTIFICATE-----") && text.contains("-----END CERTIFICATE-----")
}

fn is_pem_private_key(data: &[u8]) -> bool {
    let text = String::from_utf8_lossy(data);
    text.contains("-----BEGIN")
        && text.contains("PRIVATE KEY-----")
        && text.contains("-----END")
}

/// Checks whether a DER PKCS#8 ECDSA P-256 private key belongs to the supplied DER certificate.
/// Returns `None` if the key is not an ECDSA P-256 PKCS#8 key (e.g. RSA), or `Some(bool)` if
/// the public key point could be checked against the certificate bytes.
fn ecdsa_p256_same_pair(cert_der: &[u8], key_der: &[u8]) -> Option<bool> {
    use aws_lc_rs::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, key_der).ok()?;
    let pub_bytes = pair.public_key().as_ref();
    if pub_bytes.is_empty() || cert_der.len() < pub_bytes.len() {
        return Some(false);
    }
    Some(cert_der.windows(pub_bytes.len()).any(|w| w == pub_bytes))
}

fn matches_bundled(candidate: &[u8], bundled: &[Vec<u8>]) -> bool {
    let cand_plain = strip_ascii_whitespace(candidate);
    bundled
        .iter()
        .any(|b| b.as_slice() == candidate || (!cand_plain.is_empty() && strip_ascii_whitespace(b) == cand_plain))
}

fn validate_aa_credentials(
    cert_path: Option<&Path>,
    key_path: Option<&Path>,
    bundled: &[Vec<u8>],
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let (crt_p, key_p) = match (cert_path, key_path) {
        (Some(c), Some(k)) => (c, k),
        _ => {
            return Err(
                "Android Auto (cic_aa) requires your own head-unit certificate (AAHU.CRT) and \
                 private key (AAHU.KEY). Bundled third-party files are never copied. Nothing was written."
                    .into(),
            );
        }
    };

    let cert_bytes =
        fs::read(crt_p).map_err(|e| format!("Cannot read certificate {}: {e}", crt_p.display()))?;
    let key_bytes =
        fs::read(key_p).map_err(|e| format!("Cannot read private key {}: {e}", key_p.display()))?;

    if cert_bytes.is_empty() {
        return Err(format!(
            "Certificate file {} is empty. Nothing was written.",
            crt_p.display()
        ));
    }
    if key_bytes.is_empty() {
        return Err(format!(
            "Private key file {} is empty. Nothing was written.",
            key_p.display()
        ));
    }

    if !is_pem_certificate(&cert_bytes) && !is_der_sequence(&cert_bytes) {
        return Err(format!(
            "{} is not a valid PEM or DER certificate (expected -----BEGIN CERTIFICATE----- or DER). Nothing was written.",
            crt_p.display()
        ));
    }
    if !is_pem_private_key(&key_bytes) && !is_der_sequence(&key_bytes) {
        return Err(format!(
            "{} is not a valid PEM or DER private key (expected -----BEGIN ... PRIVATE KEY----- or DER). Nothing was written.",
            key_p.display()
        ));
    }

    if matches_bundled(&cert_bytes, bundled) || matches_bundled(&key_bytes, bundled) {
        return Err(
            "Refused: the supplied certificate or key matches the third-party file bundled inside \
             the upstream release archive. Supply your own Android Auto head-unit certificate and key. Nothing was written."
                .into(),
        );
    }

    Ok((cert_bytes, key_bytes))
}

fn validate_mfi_credentials(
    cert_path: Option<&Path>,
    key_path: Option<&Path>,
    bundled: &[Vec<u8>],
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let (crt_p, key_p) = match (cert_path, key_path) {
        (Some(c), Some(k)) => (c, k),
        _ => {
            return Err(
                "CarPlay (cic_carplay) requires both files of your own MFi identity: \
                 certificate.p7b and identity.pk8. Nothing was written."
                    .into(),
            );
        }
    };

    let cert_bytes = fs::read(crt_p)
        .map_err(|e| format!("Cannot read MFi certificate {}: {e}", crt_p.display()))?;
    let key_bytes =
        fs::read(key_p).map_err(|e| format!("Cannot read MFi key {}: {e}", key_p.display()))?;

    if cert_bytes.is_empty() {
        return Err(format!(
            "MFi certificate {} is empty. Nothing was written.",
            crt_p.display()
        ));
    }
    if key_bytes.is_empty() {
        return Err(format!(
            "MFi key {} is empty. Nothing was written.",
            key_p.display()
        ));
    }

    if !is_der_sequence(&cert_bytes) {
        return Err(format!(
            "{} is not a valid DER PKCS#7 certificate (certificate.p7b). Nothing was written.",
            crt_p.display()
        ));
    }
    if key_bytes.starts_with(b"-----BEGIN") {
        return Err(format!(
            "{} is a PEM text file: CIC CarPlay reads identity.pk8 as unencrypted DER. \
             Convert it with: openssl pkcs8 -topk8 -nocrypt -outform DER -in {} -out identity.pk8. Nothing was written.",
            key_p.display(),
            key_p.display()
        ));
    }
    if !is_der_sequence(&key_bytes) {
        return Err(format!(
            "{} is not a valid unencrypted DER PKCS#8 key (identity.pk8). Nothing was written.",
            key_p.display()
        ));
    }

    if ecdsa_p256_same_pair(&cert_bytes, &key_bytes) == Some(false) {
        return Err(format!(
            "{} and {} do not belong to the same MFi key pair, so an iPhone would never connect. Nothing was written.",
            crt_p.display(),
            key_p.display()
        ));
    }

    if matches_bundled(&cert_bytes, bundled) || matches_bundled(&key_bytes, bundled) {
        return Err(
            "Refused: the supplied MFi file matches a bundled archive file. Use your own MFi identity. Nothing was written."
                .into(),
        );
    }

    Ok((cert_bytes, key_bytes))
}

fn validate_cic_rel_path(raw: &str) -> Result<String, String> {
    let safe = sanitize_archive_path(raw)?;
    if safe.split('/').any(|seg| seg.contains(':')) {
        return Err(format!("Refused unsafe archive path containing ':': {raw}"));
    }
    Ok(safe)
}

/// Safely writes `data` to `usb_root_canon/rel_path`, ensuring no symlink or path escape
/// can write outside `usb_root_canon`, then reads the file back to verify FAT32 integrity.
fn write_verified_under_mount(
    usb_root_canon: &Path,
    rel_path: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let safe = validate_cic_rel_path(rel_path)?;
    let target = usb_root_canon.join(&safe);

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create directory {}: {e}", parent.display()))?;
        let canon_parent = fs::canonicalize(parent)
            .map_err(|e| format!("Cannot verify directory {}: {e}", parent.display()))?;
        if !canon_parent.starts_with(usb_root_canon) {
            return Err(format!(
                "Refused write outside USB mount {}: {}",
                usb_root_canon.display(),
                canon_parent.display()
            ));
        }
    }

    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Refused overwriting symlink on USB stick: {}",
                target.display()
            ));
        }
    }

    fs::write(&target, data).map_err(|e| format!("Cannot write {}: {e}", target.display()))?;
    let read_back =
        fs::read(&target).map_err(|e| format!("Cannot verify {}: {e}", target.display()))?;
    if read_back != data {
        return Err(format!(
            "Verification failed on {}: written bytes did not match read-back bytes. Try another USB stick.",
            target.display()
        ));
    }
    Ok(target)
}

/// Prepares a FAT32 USB stick for BMW CIC HIGH installation or removal.
///
/// Validates the archive structure and user credentials completely before writing any file
/// to `usb_mount`. Never copies bundled third-party `AAHU.CRT` / `AAHU.KEY` or MFi files.
pub fn prepare_cic_usb(
    package_id: &str,
    archive_path: &Path,
    usb_mount: &Path,
    cert_path: Option<&Path>,
    key_path: Option<&Path>,
    uninstall_mode: bool,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let spec = CicPluginSpec::from_package_id(package_id)?;
    logger.info(
        LOG_SOURCE,
        format!(
            "Preparing {} USB stick (uninstall_mode={uninstall_mode}) from {}",
            spec.display_name,
            archive_path.display()
        ),
    );

    if !archive_path.is_file() {
        return Err(format!(
            "Package archive not found: {}",
            archive_path.display()
        ));
    }
    if !usb_mount.is_dir() {
        return Err(format!(
            "USB mount path does not exist or is not a directory: {}",
            usb_mount.display()
        ));
    }
    let usb_root_canon = fs::canonicalize(usb_mount).map_err(|e| {
        format!(
            "Cannot resolve USB mount directory {}: {e}",
            usb_mount.display()
        )
    })?;

    let archive_size = fs::metadata(archive_path)
        .map(|m| m.len())
        .map_err(|e| format!("Cannot read archive {}: {e}", archive_path.display()))?;
    let archive_sha = sha256_file(archive_path)?;
    let archive_name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive.zip");
    logger.info(
        LOG_SOURCE,
        format!("Archive {archive_name} ({archive_size} bytes, sha256={archive_sha})"),
    );

    let raw_entries = extract_archive_from_path(archive_path)?;
    if raw_entries.is_empty() {
        return Err(format!(
            "Archive {archive_name} contains no files. Nothing was written."
        ));
    }

    let mut payload_entries: Vec<ArchiveEntry> = Vec::with_capacity(raw_entries.len());
    let mut bundled_creds: Vec<Vec<u8>> = Vec::new();
    for entry in raw_entries {
        let safe_path = validate_cic_rel_path(&entry.path)?;
        if spec.is_bundled_cred_path(&safe_path) {
            logger.warn(
                LOG_SOURCE,
                format!("Skipping bundled third-party credential file from archive: {safe_path}"),
            );
            bundled_creds.push(entry.data);
        } else {
            payload_entries.push(ArchiveEntry {
                path: safe_path,
                data: entry.data,
            });
        }
    }

    let has = |path: &str| {
        payload_entries
            .iter()
            .any(|e| e.path.eq_ignore_ascii_case(path))
    };
    let has_menu = spec.kind == CicPackageKind::CarPlay && has(spec.uninstall_marker);
    if uninstall_mode {
        let removes = has(spec.uninstall_marker)
            || (spec.kind == CicPackageKind::CarPlay && !has(spec.installer_file));
        if !removes {
            return Err(format!(
                "{archive_name} can only install {}, not remove it. Select a newer release for removal. Nothing was written.",
                spec.display_name
            ));
        }
        // The removal archives go on an otherwise empty stick (upstream's instruction).
        let install_dir = spec.installer_file.split('/').next().unwrap_or_default();
        if !has_menu && usb_root_canon.join(install_dir).exists() {
            return Err(format!(
                "This USB stick still has the install files ({install_dir}). Use an empty FAT32 stick for removal. Nothing was written."
            ));
        }
    }
    let required: &[&str] = if uninstall_mode {
        &["copie_scr.sh"]
    } else {
        spec.required_install_files
    };
    for req in required {
        if !payload_entries
            .iter()
            .any(|e| e.path.eq_ignore_ascii_case(req))
        {
            return Err(format!(
                "Invalid CIC archive {archive_name}: missing required file '{req}'. Nothing was written."
            ));
        }
    }

    // Validate user credentials before touching the USB stick.
    let user_creds = if uninstall_mode {
        None
    } else {
        let pair = match spec.kind {
            CicPackageKind::AndroidAuto => {
                validate_aa_credentials(cert_path, key_path, &bundled_creds)?
            }
            CicPackageKind::CarPlay => {
                validate_mfi_credentials(cert_path, key_path, &bundled_creds)?
            }
        };
        Some(pair)
    };

    // Remove any pre-existing bundled third-party cert/key already sitting on the stick.
    for cred_rel in [spec.crt_rel, spec.key_rel] {
        let existing = usb_root_canon.join(cred_rel);
        if existing.is_file() {
            if let Ok(existing_bytes) = fs::read(&existing) {
                if matches_bundled(&existing_bytes, &bundled_creds) {
                    fs::remove_file(&existing).map_err(|e| {
                        format!(
                            "Cannot remove bundled credential {} from USB stick: {e}",
                            existing.display()
                        )
                    })?;
                    logger.warn(
                        LOG_SOURCE,
                        format!(
                            "Removed pre-existing bundled third-party file {cred_rel} from USB stick."
                        ),
                    );
                }
            }
        }
    }

    // Write payload files and verify every file by reading it back.
    for entry in &payload_entries {
        write_verified_under_mount(&usb_root_canon, &entry.path, &entry.data)?;
    }

    let mut details = vec![
        format!("Package: {} ({package_id})", spec.display_name),
        format!("Archive SHA-256: {archive_sha}"),
        format!(
            "Copied and verified {} payload files to {}",
            payload_entries.len(),
            usb_mount.display()
        ),
    ];

    if !bundled_creds.is_empty() {
        details.push(format!(
            "Excluded {} bundled third-party credential file(s) from archive.",
            bundled_creds.len()
        ));
    }

    if let Some((cert_bytes, key_bytes)) = user_creds {
        write_verified_under_mount(&usb_root_canon, spec.crt_rel, &cert_bytes)?;
        write_verified_under_mount(&usb_root_canon, spec.key_rel, &key_bytes)?;
        details.push(format!(
            "Copied and verified user credentials: {} and {}",
            spec.crt_rel, spec.key_rel
        ));
        logger.info(
            LOG_SOURCE,
            format!(
                "Wrote user credentials {} and {} to USB stick.",
                spec.crt_rel, spec.key_rel
            ),
        );
    }

    let message = if uninstall_mode && has_menu {
        format!(
            "CIC CarPlay USB stick is ready at {}. Safely eject it, wait for CIC to fully boot, plug it into the glovebox USB port, choose Uninstall CarPlay with the iDrive knob, and wait for the automatic restart.",
            usb_mount.display()
        )
    } else if uninstall_mode {
        format!(
            "CIC uninstall USB stick is ready at {}. Safely eject it, start the car and wait for CIC to fully boot, then plug it into the glovebox USB port until the CIC restarts.",
            usb_mount.display()
        )
    } else if spec.kind == CicPackageKind::CarPlay {
        format!(
            "CIC CarPlay USB stick is ready at {}. Safely eject it, wait for CIC to fully boot, plug it into the glovebox USB port, choose Install CarPlay with the iDrive knob, and wait for the automatic restart.",
            usb_mount.display()
        )
    } else {
        format!(
            "CIC Android Auto USB stick is ready at {}. Safely eject it, wait for CIC to fully boot, plug it into the car's USB port, and wait for the automatic restart.",
            usb_mount.display()
        )
    };

    logger.success(LOG_SOURCE, &message);

    Ok(OperationResult {
        success: true,
        message,
        verified: true,
        requires_reboot: true,
        host_key_fingerprint: None,
        details,
    })
}

fn is_root_log_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".log")
        || lower.ends_with(".txt")
        || lower.starts_with("install")
        || lower.starts_with("aainstall")
        || lower.starts_with("aauninstall")
        || lower.starts_with("cplinstall")
        || lower.starts_with("cplrecovery")
        || lower.starts_with("instmenu")
        || lower.starts_with("aaplugin")
        || lower.starts_with("cpplugin")
}

fn is_cic_log_dir(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(upper.as_str(), "AALOGS" | "CPLOGS" | "CPLRECOVERY" | "UNINSTALL")
}

fn read_truncated_utf8(path: &Path) -> Result<String, String> {
    let f = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    f.take((MAX_LOG_FILE_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;

    let truncated = buf.len() > MAX_LOG_FILE_BYTES;
    if truncated {
        buf.truncate(MAX_LOG_FILE_BYTES);
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated {
        text.push_str("\n... [truncated at 64 KB]");
    }
    Ok(text)
}

fn has_line(text: &str, prefix: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with(prefix))
}

/// The knob menu of the current CarPlay package writes `INSTALL.TXT` anew at each run. It says what
/// was chosen; the plugins' own reports stay on the stick from earlier runs.
fn menu_choice(reports: &BTreeMap<String, String>) -> &str {
    reports
        .get("INSTALL.TXT")
        .and_then(|menu| menu.lines().find_map(|l| l.trim().strip_prefix("CHOICE ")))
        .unwrap_or("")
}

fn carplay_recovery_summary(rec: &str) -> String {
    // This report is appended to, so only its last run counts.
    let rec = rec.rsplit("=== CarPlay recovery").next().unwrap_or(rec);
    if has_line(rec, "REMOVE_FAILED")
        || has_line(rec, "CPL_PLUGIN_REMOVE_FAILED")
        || has_line(rec, "REMOUNT_RW_FAIL")
        || has_line(rec, "HDD_DIR_REMOVE_FAILED")
    {
        "CarPlay was not fully removed. Plug the recovery stick in once more or try another USB stick (USB 2.0, <= 32 GB).".to_string()
    } else if has_line(rec, "NOTHING_TO_REMOVE") || has_line(rec, "ALREADY_CLEAN") {
        "CarPlay was not installed on this CIC: nothing to remove.".to_string()
    } else {
        "CarPlay removed. The CIC restarted and your coding remains intact.".to_string()
    }
}

fn carplay_install_summary(cpl: &str) -> String {
    if has_line(cpl, "DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE") {
        "Unsupported CIC software version for this CarPlay release. Nothing was broken.".to_string()
    } else if has_line(cpl, "CPL_PLUGIN_NO_SPACE") {
        "Insufficient free space on the CIC for CPPlugin.".to_string()
    } else if [
        "NO_HELPER",
        "HELPER_BAD",
        "CPL_REMOUNT_RW_FAIL_NO_CHANGE",
        "CPL_NO_PAYLOAD",
        "CP_FAIL",
        "VERIFY_FAIL",
        "MV_FAIL",
        "FINAL_FAIL",
        "CPL_INSTALL_STOPPED",
        "CPL_PLUGIN_WRITE_FAILED",
        "CPL_NO_HDD_DIR",
    ]
    .iter()
    .any(|w| has_line(cpl, w))
    {
        "CarPlay installation stopped partway through. Remake the stick and try again (or try another USB 2.0 stick <= 32 GB).".to_string()
    } else if has_line(cpl, "WARNING no MFI") {
        "CarPlay installed without MFi identity files: iPhone will not connect until certificate.p7b and identity.pk8 are installed.".to_string()
    } else if has_line(cpl, "INSTALLED_REBOOTING")
        || has_line(cpl, "INSTALLED_REBOOT_DEFERRED")
        || has_line(cpl, "UP_TO_DATE_NO_REBOOT")
    {
        "CarPlay is installed. Connect iPhone to the glovebox USB port and open CD/Multimedia > CarPlay > Connect (requires REMOTE_HMI = aktiv).".to_string()
    } else {
        "CarPlay installer did not finish (ignition off or stick pulled too early?).".to_string()
    }
}

fn carplay_summary(reports: &BTreeMap<String, String>) -> Option<String> {
    if let Some(rec) = reports.get("CPLRECOVERY.TXT") {
        return Some(carplay_recovery_summary(rec));
    }
    let menu = reports.get("INSTALL.TXT").map(String::as_str).unwrap_or("");
    let screen = reports.get("INSTMENU.TXT").map(String::as_str).unwrap_or("");
    let choice = menu_choice(reports);
    if choice == "uncpl" {
        return Some(if has_line(menu, "UNINSTALLED cpl") {
            "CarPlay removed via the CIC menu. Your coding remains intact.".into()
        } else if has_line(menu, "UNINSTALL_FAILED") {
            "CarPlay was not fully removed via the CIC menu. Use the CarPlay recovery stick.".into()
        } else {
            "The CarPlay removal did not finish (ignition off or stick pulled too early?).".into()
        });
    }
    if let Some(cpl) = reports.get("CPLINSTALL.TXT") {
        return Some(
            if matches!(choice, "cpl" | "both")
                && screen.contains("support: CIC Unsupported")
                && has_line(menu, "INSTALLED_REBOOTING")
            {
                "Installed, but REMOTE_HMI = aktiv coding appears missing on the CIC.".into()
            } else {
                carplay_install_summary(cpl)
            },
        );
    }
    if menu.is_empty() || matches!(choice, "aa" | "unaa") {
        None
    } else if screen.contains("CarPlay has no profile") {
        Some("Unsupported CIC software version: the CIC menu offered no CarPlay install. Nothing was changed.".into())
    } else {
        Some("CIC install menu ran, but Install CarPlay was not completed. Plug the stick into the glovebox USB port and select Install CarPlay.".into())
    }
}

fn aa_uninstall_summary(un: &str) -> String {
    if ["PLUGIN_REMOVE_FAILED", "ALT_REMOVE_FAILED", "HDD_REMOVE_FAILED", "REMOUNT_RW_FAIL"]
        .iter()
        .any(|w| has_line(un, w))
    {
        "Android Auto was not fully removed. Plug the removal stick in once more.".to_string()
    } else if has_line(un, "NOTHING_TO_REMOVE") {
        "Android Auto was not installed on this CIC: nothing to remove.".to_string()
    } else if has_line(un, "UNINSTALLED_REBOOTING") {
        "Android Auto removed. The CIC restarted.".to_string()
    } else {
        "The Android Auto removal did not finish (ignition off or stick pulled too early?).".to_string()
    }
}

fn aa_install_summary(aa: &str) -> String {
    let rollback = if has_line(aa, "ROLLBACK_OK") {
        " The installer rolled back all changes."
    } else {
        ""
    };
    if aa.contains("HmiMain distinto") {
        "Unsupported CIC software (not C1A / C16A): Android Auto was not installed and nothing was changed.".to_string()
    } else if has_line(aa, "DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE") {
        format!("Unsupported CIC DSP image for this AAPlugin release.{rollback}")
    } else if has_line(aa, "INSTALL_ERROR") {
        format!("Android Auto installation failed.{rollback} Remake the stick and try again.")
    } else if has_line(aa, "REMOTE_HMI=nicht") {
        "Android Auto installed, but REMOTE_HMI = aktiv coding is missing in CIC / HU_CIC.".to_string()
    } else if has_line(aa, "RESULT OK") {
        "Android Auto is installed. Connect your phone via data cable and open Multimedia > Android Auto.".to_string()
    } else {
        "CIC ran the Android Auto installer. Inspect AAINSTALL.TXT below for details.".to_string()
    }
}

fn android_auto_summary(reports: &BTreeMap<String, String>) -> Option<String> {
    if menu_choice(reports) == "unaa" {
        let menu = reports.get("INSTALL.TXT").map(String::as_str).unwrap_or("");
        return Some(if has_line(menu, "UNINSTALLED aa") {
            "Android Auto removed. The CIC restarted.".into()
        } else if has_line(menu, "UNINSTALL_FAILED") {
            "Android Auto was not fully removed. Plug the removal stick in once more.".into()
        } else {
            "The Android Auto removal did not finish (ignition off or stick pulled too early?).".into()
        });
    }
    reports
        .get("AAUNINSTALL.TXT")
        .map(|un| aa_uninstall_summary(un))
        .or_else(|| reports.get("AAINSTALL.TXT").map(|aa| aa_install_summary(aa)))
}

/// One line for CarPlay, one for Android Auto, then notes.
fn summarize_cic_reports(
    reports: &BTreeMap<String, String>,
    total_logs: usize,
    has_cicver: bool,
    has_aadump: bool,
) -> String {
    let mut lines: Vec<String> = [carplay_summary(reports), android_auto_summary(reports)]
        .into_iter()
        .flatten()
        .collect();
    if lines.is_empty() {
        lines.push(if total_logs > 0 {
            format!("Found {total_logs} log/text file(s) on the USB stick. Inspect the logs below.")
        } else {
            "No CIC install logs found on this USB stick yet. Plug the stick into the car after CIC finishes booting and wait for the automatic restart.".into()
        });
    }
    if has_cicver {
        lines.push(
            "Note: CICVER dump folder detected — never share fs0.img publicly as it contains car-specific data.".into(),
        );
    } else if has_aadump {
        lines.push("Note: AADUMP folder detected (CIC software dump for unsupported version).".into());
    }
    lines.join("\n")
}

/// The files of a log folder. Upstream numbers a folder per run (`CPLOGS/1`, `CPLOGS/2`, ...): of
/// these only the newest is read. `UNINSTALL` has one folder per plugin.
fn log_dir_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let list = |dir: &Path| -> Vec<(String, PathBuf, bool)> {
        let mut found: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let kind = e.file_type().ok()?;
                (kind.is_file() || kind.is_dir())
                    .then(|| (e.file_name().to_string_lossy().into_owned(), e.path(), kind.is_dir()))
            })
            .collect();
        found.sort();
        found
    };
    let entries = list(dir);
    let newest = entries
        .iter()
        .filter(|(_, _, is_dir)| *is_dir)
        .filter_map(|(name, _, _)| name.parse::<u32>().ok())
        .max();
    let mut files = Vec::new();
    for (name, path, is_dir) in entries {
        if !is_dir {
            files.push((name, path));
        } else if name.parse::<u32>().map_or(true, |n| Some(n) == newest) {
            files.extend(
                list(&path)
                    .into_iter()
                    .filter(|(_, _, is_dir)| !is_dir)
                    .map(|(file, path, _)| (format!("{name}/{file}"), path)),
            );
        }
    }
    files
}

/// Reads install reports and log files written back by the CIC head unit onto `usb_mount`.
/// Each file is truncated to 64 KB so the UI remains responsive.
pub fn read_cic_usb_logs(usb_mount: &Path, logger: &Logger) -> Result<CicStickReport, String> {
    if !usb_mount.is_dir() {
        return Err(format!(
            "USB mount path does not exist or is not a directory: {}",
            usb_mount.display()
        ));
    }
    let usb_root_canon = fs::canonicalize(usb_mount).map_err(|e| {
        format!(
            "Cannot resolve USB mount directory {}: {e}",
            usb_mount.display()
        )
    })?;

    logger.info(
        LOG_SOURCE,
        format!("Scanning CIC USB stick logs at {}", usb_mount.display()),
    );

    let mut collected: BTreeMap<String, String> = BTreeMap::new();
    let mut reports_upper: BTreeMap<String, String> = BTreeMap::new();
    let mut has_cicver = false;
    let mut has_aadump = false;

    let top_entries = fs::read_dir(&usb_root_canon)
        .map_err(|e| format!("Cannot read directory {}: {e}", usb_mount.display()))?;

    // Reports first: the logs must not use up the file limit before them.
    let mut top_entries: Vec<_> = top_entries.flatten().collect();
    top_entries.sort_by_key(|e| (e.path().is_dir(), e.file_name()));

    for entry in top_entries {
        if collected.len() >= MAX_LOG_FILES {
            break;
        }
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) if !m.file_type().is_symlink() => m,
            _ => continue,
        };
        let name = entry.file_name().to_string_lossy().into_owned();

        if meta.is_file() && is_root_log_filename(&name) {
            match read_truncated_utf8(&path) {
                Ok(content) => {
                    reports_upper.insert(name.to_ascii_uppercase(), content.clone());
                    collected.insert(name, content);
                }
                Err(e) => logger.warn(LOG_SOURCE, format!("Skipping unreadable log {name}: {e}")),
            }
        } else if meta.is_dir() {
            let upper = name.to_ascii_uppercase();
            if upper == "CICVER" {
                has_cicver = fs::read_dir(&path)
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
            } else if upper == "AADUMP" {
                has_aadump = fs::read_dir(&path)
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
            } else if is_cic_log_dir(&name) {
                for (sub_name, sub_path) in log_dir_files(&path) {
                    if collected.len() >= MAX_LOG_FILES {
                        break;
                    }
                    let rel = format!("{name}/{sub_name}");
                    match read_truncated_utf8(&sub_path) {
                        Ok(content) => {
                            collected.insert(rel, content);
                        }
                        Err(e) => {
                            logger.warn(LOG_SOURCE, format!("Skipping unreadable log {rel}: {e}"))
                        }
                    }
                }
            }
        }
    }

    // A stick can carry reports of several runs. Drop those that a later one makes out of date. Equal
    // times say nothing: a CIC without a set clock writes them.
    let modified = |name: &str| {
        reports_upper.keys().find(|k| *k == name)?;
        fs::metadata(usb_root_canon.join(name))
            .and_then(|m| m.modified())
            .ok()
    };
    let later = |a: &str, b: &str| matches!((modified(a), modified(b)), (Some(a), Some(b)) if a > b);
    let choice = menu_choice(&reports_upper).to_string();
    let mut outdated: Vec<&str> = Vec::new();
    if later("AAINSTALL.TXT", "AAUNINSTALL.TXT") {
        outdated.push("AAUNINSTALL.TXT");
    }
    if later("CPLINSTALL.TXT", "CPLRECOVERY.TXT")
        || (matches!(choice.as_str(), "cpl" | "both" | "uncpl") && later("INSTALL.TXT", "CPLRECOVERY.TXT"))
    {
        outdated.push("CPLRECOVERY.TXT");
    }
    // An installation without the menu after a removal with it.
    if (choice == "uncpl" && later("CPLINSTALL.TXT", "INSTALL.TXT"))
        || (choice == "unaa"
            && (later("AAINSTALL.TXT", "INSTALL.TXT") || later("AAUNINSTALL.TXT", "INSTALL.TXT")))
    {
        outdated.push("INSTALL.TXT");
    }
    for name in outdated {
        reports_upper.remove(name);
    }

    let has_install_log = !collected.is_empty();
    let status_summary =
        summarize_cic_reports(&reports_upper, collected.len(), has_cicver, has_aadump);
    let log_files: Vec<(String, String)> = collected.into_iter().collect();

    logger.info(
        LOG_SOURCE,
        format!(
            "CIC stick scan complete: {} log file(s). Summary: {}",
            log_files.len(),
            status_summary
        ),
    );

    Ok(CicStickReport {
        has_install_log,
        status_summary,
        log_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "idrive-cic-test-{}-{}-{}",
            std::process::id(),
            label,
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_logger(base: &Path) -> Logger {
        Logger::new(base.join("logs"))
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    /// Builds a minimal valid uncompressed (stored) ZIP archive in memory.
    fn make_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let name_bytes = name.as_bytes();
            let offset = out.len() as u32;
            let crc = crc32(data);
            let len = data.len() as u32;

            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // compression = stored
            out.extend_from_slice(&0u16.to_le_bytes()); // mod time
            out.extend_from_slice(&0u16.to_le_bytes()); // mod date
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(data);

            // Central directory header
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes()); // version made by
            central.extend_from_slice(&20u16.to_le_bytes()); // version needed
            central.extend_from_slice(&0u16.to_le_bytes()); // flags
            central.extend_from_slice(&0u16.to_le_bytes()); // compression
            central.extend_from_slice(&0u16.to_le_bytes()); // mod time
            central.extend_from_slice(&0u16.to_le_bytes()); // mod date
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes()); // extra len
            central.extend_from_slice(&0u16.to_le_bytes()); // comment len
            central.extend_from_slice(&0u16.to_le_bytes()); // disk number
            central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }

        let cd_offset = out.len() as u32;
        let cd_size = central.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&central);

        // End of central directory
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn cic_aa_refuses_bundled_creds_and_requires_user_cert_key() {
        let base = temp_dir("aa");
        let usb = base.join("usb");
        fs::create_dir_all(&usb).unwrap();
        let logger = test_logger(&base);

        let bundled_crt = b"-----BEGIN CERTIFICATE-----\nBUNDLED_THIRD_PARTY_CERT\n-----END CERTIFICATE-----\n";
        let bundled_key = b"-----BEGIN PRIVATE KEY-----\nBUNDLED_THIRD_PARTY_KEY\n-----END PRIVATE KEY-----\n";
        let zip_bytes = make_stored_zip(&[
            ("copie_scr.sh", b"#!/bin/sh\necho ok\n"),
            ("AAP/AAPlugin.so", b"\x7fELFdummy"),
            ("AAHU.CRT", bundled_crt),
            ("AAHU.KEY", bundled_key),
        ]);
        let archive = base.join("AAPlugin-1.1.2-usb.zip");
        fs::write(&archive, &zip_bytes).unwrap();

        // 1. Missing user cert/key must fail and write nothing to USB.
        let err = prepare_cic_usb("cic_aa", &archive, &usb, None, None, false, &logger)
            .unwrap_err();
        assert!(err.contains("requires your own"));
        assert!(!usb.join("copie_scr.sh").exists());
        assert!(!usb.join("AAHU.CRT").exists());

        // 2. Supplying the bundled cert/key (even with CRLF formatting) must be refused.
        let stolen_crt_path = base.join("stolen.crt");
        let stolen_key_path = base.join("stolen.key");
        fs::write(
            &stolen_crt_path,
            b"-----BEGIN CERTIFICATE-----\r\nBUNDLED_THIRD_PARTY_CERT\r\n-----END CERTIFICATE-----\r\n",
        )
        .unwrap();
        fs::write(&stolen_key_path, bundled_key).unwrap();
        let err = prepare_cic_usb(
            "cic_aa",
            &archive,
            &usb,
            Some(&stolen_crt_path),
            Some(&stolen_key_path),
            false,
            &logger,
        )
        .unwrap_err();
        assert!(err.contains("third-party"));
        assert!(!usb.join("AAHU.CRT").exists());

        // 3. Valid user cert/key succeeds and writes ONLY the user's files.
        let user_crt = b"-----BEGIN CERTIFICATE-----\nUSER_OWN_CERT_DATA\n-----END CERTIFICATE-----\n";
        let user_key = b"-----BEGIN PRIVATE KEY-----\nUSER_OWN_KEY_DATA\n-----END PRIVATE KEY-----\n";
        let user_crt_path = base.join("user.crt");
        let user_key_path = base.join("user.key");
        fs::write(&user_crt_path, user_crt).unwrap();
        fs::write(&user_key_path, user_key).unwrap();

        let res = prepare_cic_usb(
            "cic_aa",
            &archive,
            &usb,
            Some(&user_crt_path),
            Some(&user_key_path),
            false,
            &logger,
        )
        .unwrap();
        assert!(res.success && res.verified);
        assert_eq!(fs::read(usb.join("AAHU.CRT")).unwrap(), user_crt);
        assert_eq!(fs::read(usb.join("AAHU.KEY")).unwrap(), user_key);
        assert!(usb.join("copie_scr.sh").is_file());
        assert!(usb.join("AAP/AAPlugin.so").is_file());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cic_carplay_requires_valid_matching_mfi_files() {
        use aws_lc_rs::{
            rand::SystemRandom,
            signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING as ALG},
        };

        let base = temp_dir("carplay");
        let usb = base.join("usb");
        fs::create_dir_all(&usb).unwrap();
        let logger = test_logger(&base);

        let zip_bytes = make_stored_zip(&[
            ("copie_scr.sh", b"#!/bin/sh\necho cpl\n"),
            ("CPL/CPPlugin.so", b"\x7fELFcarplay"),
        ]);
        let archive = base.join("cic_install-2026.12.16.zip");
        fs::write(&archive, &zip_bytes).unwrap();

        // 1. Missing MFi files must fail.
        let err = prepare_cic_usb("cic_carplay", &archive, &usb, None, None, false, &logger)
            .unwrap_err();
        assert!(err.contains("MFi"));
        assert!(!usb.join("copie_scr.sh").exists());

        // Generate two distinct ECDSA P-256 identities.
        let make_identity = || {
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ALG, &SystemRandom::new()).unwrap();
            let pair = EcdsaKeyPair::from_pkcs8(&ALG, pkcs8.as_ref()).unwrap();
            let mut cert = vec![0x30u8; 40];
            cert.extend_from_slice(pair.public_key().as_ref());
            (cert, pkcs8.as_ref().to_vec())
        };
        let (cert_a, key_a) = make_identity();
        let (_cert_b, key_b) = make_identity();

        let cert_a_path = base.join("certificate.p7b");
        let key_a_path = base.join("identity.pk8");
        let key_b_path = base.join("other.pk8");
        let pem_key_path = base.join("pem.key");
        fs::write(&cert_a_path, &cert_a).unwrap();
        fs::write(&key_a_path, &key_a).unwrap();
        fs::write(&key_b_path, &key_b).unwrap();
        fs::write(&pem_key_path, b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n").unwrap();

        // 2. PEM private key must fail with openssl conversion guidance.
        let err = prepare_cic_usb(
            "cic_carplay",
            &archive,
            &usb,
            Some(&cert_a_path),
            Some(&pem_key_path),
            false,
            &logger,
        )
        .unwrap_err();
        assert!(err.contains("openssl pkcs8"));

        // 3. Mismatched cert/key pair must fail.
        let err = prepare_cic_usb(
            "cic_carplay",
            &archive,
            &usb,
            Some(&cert_a_path),
            Some(&key_b_path),
            false,
            &logger,
        )
        .unwrap_err();
        assert!(err.contains("do not belong"));

        // 4. Matching MFi pair succeeds.
        let res = prepare_cic_usb(
            "cic_carplay",
            &archive,
            &usb,
            Some(&cert_a_path),
            Some(&key_a_path),
            false,
            &logger,
        )
        .unwrap();
        assert!(res.success && res.verified);
        assert_eq!(fs::read(usb.join("MFI/certificate.p7b")).unwrap(), cert_a);
        assert_eq!(fs::read(usb.join("MFI/identity.pk8")).unwrap(), key_a);
        assert!(usb.join("CPL/CPPlugin.so").is_file());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn removal_stick_never_carries_the_installer() {
        let base = temp_dir("removal");
        let logger = test_logger(&base);
        let case = |label: &str, package: &str, files: &[(&str, &[u8])], leftover: Option<&str>| {
            let usb = base.join(format!("usb-{label}"));
            fs::create_dir_all(&usb).unwrap();
            if let Some(dir) = leftover {
                fs::create_dir_all(usb.join(dir)).unwrap();
            }
            let zip = base.join(format!("{label}.zip"));
            fs::write(&zip, make_stored_zip(files)).unwrap();
            let res = prepare_cic_usb(package, &zip, &usb, None, None, true, &logger);
            assert_eq!(res.is_ok(), usb.join("copie_scr.sh").exists());
            res.map(|r| r.message)
        };
        let scr: (&str, &[u8]) = ("copie_scr.sh", b"x");

        let installer = [scr, ("AAP/AAPlugin.so", b"x")];
        assert!(case("aa-installer", "cic_aa", &installer, None).unwrap_err().contains("can only install"));
        let uninstaller = [scr, ("AAPUNINST/dspload", b"x")];
        assert!(case("aa-uninstaller", "cic_aa", &uninstaller, None).is_ok());
        assert!(case("aa-used-stick", "cic_aa", &uninstaller, Some("AAP")).unwrap_err().contains("empty FAT32"));

        let old_installer = [scr, ("CPL/CPPlugin.so", b"x")];
        assert!(case("cp-installer", "cic_carplay", &old_installer, None).is_err());
        assert!(case("cp-recovery", "cic_carplay", &[scr], None).is_ok());
        let menu = [scr, ("CPL/CPPlugin.so", b"x"), ("INSTMENU/uninstall.sh", b"x")];
        assert!(case("cp-menu", "cic_carplay", &menu, Some("CPL")).unwrap().contains("choose Uninstall CarPlay"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn later_android_auto_report_wins() {
        let base = temp_dir("aa-reports");
        let logger = test_logger(&base);
        let at = |name: &str, text: &str, secs: u64| {
            let path = base.join(name);
            fs::write(&path, text).unwrap();
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
            File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        };
        at("AAINSTALL.TXT", "RESULT OK\n", 1_000_000);
        at("AAUNINSTALL.TXT", "PLUGIN_REMOVED x\nUNINSTALLED_REBOOTING\n", 2_000_000);
        assert!(read_cic_usb_logs(&base, &logger).unwrap().status_summary.contains("removed"));
        at("AAINSTALL.TXT", "RESULT OK\n", 3_000_000);
        assert!(read_cic_usb_logs(&base, &logger).unwrap().status_summary.contains("is installed"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn menu_reports_tell_what_happened_last() {
        let base = temp_dir("menu-reports");
        let logger = test_logger(&base);
        let at = |name: &str, text: &str, secs: u64| {
            let path = base.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
            File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        };
        let summary = || read_cic_usb_logs(&base, &logger).unwrap().status_summary;

        // Both installed in one run: a line for each.
        at("INSTALL.TXT", "CHOICE both\nCARPLAY_EXIT 0\nINSTALLED_REBOOTING\n", 1_000_000);
        at("CPLINSTALL.TXT", "INSTALLED_REBOOT_DEFERRED\n", 1_000_000);
        at("AAINSTALL.TXT", "RESULT OK\n", 1_000_000);
        let both = summary();
        assert!(both.contains("CarPlay is installed") && both.contains("Android Auto is installed"), "{both}");

        // CarPlay removed with the menu; its old install report is still there.
        at("INSTALL.TXT", "CHOICE uncpl\nUNINSTALLED cpl\nUNINSTALLED_REBOOTING\n", 1_000_000);
        let removed = summary();
        assert!(removed.contains("CarPlay removed") && removed.contains("Android Auto is installed"), "{removed}");
        at("INSTALL.TXT", "CHOICE uncpl\nUNINSTALL_FAILED PLUGIN NOT REMOVED\n", 1_000_000);
        assert!(summary().contains("not fully removed"));

        // Android Auto removed with the menu.
        at("INSTALL.TXT", "CHOICE unaa\nUNINSTALLED aa\n", 1_000_000);
        let removed = summary();
        assert!(removed.contains("CarPlay is installed") && removed.contains("Android Auto removed"), "{removed}");

        // The recovery stick, later used for an installation again.
        at("CPLRECOVERY.TXT", "=== CarPlay recovery / uninstall ===\nREMOVE_FAILED x\n=== CarPlay recovery / uninstall ===\n", 2_000_000);
        assert!(summary().contains("CarPlay removed"));
        at("CPLINSTALL.TXT", "INSTALLED_REBOOTING\n", 3_000_000);
        assert!(summary().contains("CarPlay is installed"));

        // Logs in numbered folders: the newest one.
        at("CPLOGS/2/slog.txt", "two", 1);
        at("CPLOGS/10/slog.txt", "ten", 1);
        at("CPLOGS/10/core/dump", "x", 1);
        let names: Vec<_> = read_cic_usb_logs(&base, &logger).unwrap().log_files.into_iter().map(|(n, _)| n).collect();
        assert!(names.contains(&"CPLOGS/10/slog.txt".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("/2/") || n.contains("core")), "{names:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn read_cic_usb_logs_parses_reports_and_truncates_large_files() {
        let base = temp_dir("logs");
        let usb = base.join("usb");
        fs::create_dir_all(usb.join("AALOGS")).unwrap();
        let logger = test_logger(&base);

        // Empty stick initially
        let empty = read_cic_usb_logs(&usb, &logger).unwrap();
        assert!(!empty.has_install_log);
        assert!(empty.log_files.is_empty());

        // Populate CIC install report + oversized log file
        fs::write(
            usb.join("AAINSTALL.TXT"),
            "AAPlugin installer 1.1.3\nREMOTE_HMI=aktiv\nRESULT OK: Android Auto menu enabled\n",
        )
        .unwrap();
        let big_log = "A".repeat(MAX_LOG_FILE_BYTES + 2048);
        fs::write(usb.join("AALOGS/aaplugin.log"), &big_log).unwrap();

        let report = read_cic_usb_logs(&usb, &logger).unwrap();
        assert!(report.has_install_log);
        assert!(report.status_summary.contains("Android Auto is installed"));
        assert_eq!(report.log_files.len(), 2);

        let (_, big_content) = report
            .log_files
            .iter()
            .find(|(name, _)| name == "AALOGS/aaplugin.log")
            .unwrap();
        assert!(big_content.ends_with("[truncated at 64 KB]"));
        assert!(big_content.len() < big_log.len());

        let _ = fs::remove_dir_all(&base);
    }
}
