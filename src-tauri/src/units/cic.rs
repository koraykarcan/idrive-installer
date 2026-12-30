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
//!   install mode. An update stick has neither the identity nor the car's settings on it: the
//!   package's installer keeps the ones on the CIC (`CPL/install.sh`), which is checked in the
//!   release before anything is written.

use crate::core::archive::{extract_archive_from_path, sanitize_archive_path, ArchiveEntry};
use crate::core::http::sha256_file;
use crate::core::logger::Logger;
use crate::units::{safe_segment, OperationResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LOG_SOURCE: &str = "cic";
const MAX_LOG_FILE_BYTES: usize = 64 * 1024;
const MAX_LOG_FILES: usize = 64;
/// A folder with more entries than this is not listed to its end.
const MAX_DIR_ENTRIES: usize = 1024;

/// The reports the summary is made from.
const REPORT_FILES: [&str; 6] = [
    "INSTALL.TXT",
    "INSTMENU.TXT",
    "CPLINSTALL.TXT",
    "CPLRECOVERY.TXT",
    "AAINSTALL.TXT",
    "AAUNINSTALL.TXT",
];

/// Folders the summary has a note for.
const DUMP_DIRS: [&str; 2] = ["CICVER", "AADUMP"];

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

/// What a stick is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CicStickMode {
    Install,
    /// CarPlay is on the CIC already and keeps its identity and settings.
    Update,
    Uninstall,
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

/// The settings a user makes for the car. The release ships its own values for them.
const CARPLAY_SETTINGS: [&str; 3] = ["drive.txt", "name.txt", "buttons.txt"];

/// The settings that the installer of this CarPlay release leaves alone on the CIC when the stick
/// does not have them. An error if the release does not keep the identity or one of its settings:
/// upstream documents this for every release so far, but the next one may work differently.
/// The names lead to files on the stick, so each has to be the name of one file in `CPLSET`.
fn settings_kept_by_update(payload: &[ArchiveEntry]) -> Result<Vec<String>, String> {
    let file = |path: &str| payload.iter().find(|e| e.path.eq_ignore_ascii_case(path));
    let script = file("CPL/install.sh")
        .map(|e| String::from_utf8_lossy(&e.data).into_owned())
        .unwrap_or_default();
    let has = |line: &str| script.lines().any(|l| l.trim() == line);
    // Copies the identity only when both files are on the stick, and otherwise only warns.
    let keeps_identity = has(r#"if [ -f "$MFI/certificate.p7b" ] && [ -f "$MFI/identity.pk8" ]; then"#)
        && has(r#"elif [ ! -f "$CDIR/mfi/identity.pk8" ]; then"#);
    // "only ever set from the stick, never removed"
    let kept: Vec<String> = script
        .lines()
        .find_map(|l| l.strip_prefix("CPL_SET_ONLY=\"")?.split('"').next())
        .unwrap_or_default()
        .split_whitespace()
        // Not a setting of the car: it switches the logs on that this app reads later.
        .filter(|name| *name != "logs.on")
        .map(str::to_string)
        .collect();
    let keeps_settings = CARPLAY_SETTINGS.iter().all(|name| {
        file(&format!("CPLSET/{name}")).is_none() || kept.iter().any(|k| k == name)
    });
    // Windows takes dots off the end of a name, which makes it another one.
    let only_names = kept.iter().all(|name| safe_segment(name) && !name.ends_with('.'));
    if !keeps_identity || !keeps_settings || !only_names {
        return Err(
            "This CarPlay release does not show that it keeps the certificate files and settings on the CIC. \
             Choose another release, or prepare an install stick with your certificate files. Nothing was written."
                .into(),
        );
    }
    Ok(kept)
}

/// Takes a file off the stick that the installer must not find. One that the release brings
/// itself is deleted, the user's own gets another name. Returns that name.
fn set_aside(
    usb_root_canon: &Path,
    rel_path: &str,
    from_release: impl Fn(&[u8]) -> bool,
) -> Result<Option<String>, String> {
    let rel_path = validate_cic_rel_path(rel_path)?;
    let path = usb_root_canon.join(&rel_path);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Ok(None);
    };
    let failed = |e: std::io::Error| {
        format!(
            "Cannot take the old file {} off the stick: {e}. Delete it by hand and try again.",
            path.display()
        )
    };
    let parent = fs::canonicalize(path.parent().unwrap_or(usb_root_canon)).map_err(failed)?;
    if !parent.starts_with(usb_root_canon) {
        return Err(failed(std::io::Error::other("it is outside the USB stick")));
    }
    if meta.is_file() && from_release(&fs::read(&path).map_err(failed)?) {
        fs::remove_file(&path).map_err(failed)?;
        return Ok(None);
    }
    let free = (1..100)
        .map(|n| format!("{rel_path}.old{n}"))
        .find(|name| fs::symlink_metadata(usb_root_canon.join(name)).is_err())
        .ok_or_else(|| failed(std::io::Error::other("too many old copies")))?;
    fs::rename(&path, usb_root_canon.join(&free)).map_err(failed)?;
    Ok(Some(free))
}

/// Prepares a FAT32 USB stick for BMW CIC HIGH installation, update or removal.
///
/// Validates the archive structure and user credentials completely before writing any file
/// to `usb_mount`. Never copies bundled third-party `AAHU.CRT` / `AAHU.KEY` or MFi files.
pub fn prepare_cic_usb(
    package_id: &str,
    archive_path: &Path,
    usb_mount: &Path,
    cert_path: Option<&Path>,
    key_path: Option<&Path>,
    mode: CicStickMode,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let spec = CicPluginSpec::from_package_id(package_id)?;
    let uninstall_mode = mode == CicStickMode::Uninstall;
    let update_mode = mode == CicStickMode::Update;
    if update_mode && spec.kind != CicPackageKind::CarPlay {
        return Err("Only CIC CarPlay can be updated without certificate files. Nothing was written.".into());
    }
    logger.info(
        LOG_SOURCE,
        format!(
            "Preparing {} USB stick (mode={mode:?}) from {}",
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

    let kept_settings = if update_mode {
        settings_kept_by_update(&payload_entries)?
    } else {
        Vec::new()
    };

    // Validate user credentials before touching the USB stick.
    let user_creds = if uninstall_mode || update_mode {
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

    // What the stick has here would replace the identity and the settings on the CIC.
    let mut set_aside_files = Vec::new();
    if update_mode {
        for cred_rel in [spec.crt_rel, spec.key_rel] {
            set_aside_files.extend(set_aside(&usb_root_canon, cred_rel, |_| false)?);
        }
        for name in &kept_settings {
            let rel = format!("CPLSET/{name}");
            let shipped = payload_entries.iter().find(|e| e.path.eq_ignore_ascii_case(&rel));
            set_aside_files.extend(set_aside(&usb_root_canon, &rel, |old| {
                shipped.is_some_and(|e| e.data == old)
            })?);
        }
        payload_entries.retain(|e| {
            !kept_settings.iter().any(|name| e.path.eq_ignore_ascii_case(&format!("CPLSET/{name}")))
        });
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

    if update_mode {
        details.push(format!(
            "Not on the stick, so the CIC keeps its own: {}, {}, CPLSET: {}",
            spec.crt_rel,
            spec.key_rel,
            kept_settings.join(", ")
        ));
        if !set_aside_files.is_empty() {
            details.push(format!(
                "Files of an earlier stick, renamed so that the CIC does not read them: {}",
                set_aside_files.join(", ")
            ));
        }
    }

    let message = if update_mode {
        format!(
            "CIC CarPlay update stick is ready at {}. Safely eject it, wait for CIC to fully boot, plug it into the glovebox USB port{}, and wait for the automatic restart. \
             The CIC keeps its certificate files and your settings. If CarPlay was never installed on this CIC, no iPhone will connect: then prepare an install stick.",
            usb_mount.display(),
            if has_menu { ", choose Update CarPlay with the iDrive knob" } else { "" }
        )
    } else if uninstall_mode && has_menu {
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

/// The plugins write `.log` and `.txt` files, and AAPlugin 1.1.3 renames a big log to `.log.old`.
/// Next to them are video and crash dumps.
fn is_text_log(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".txt")
        || lower.ends_with(".log")
        || lower.rsplit_once(".log.").is_some_and(|(_, end)| {
            end == "old" || (!end.is_empty() && end.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Reads at most 64 KB: the start of a log, or with `keep_end` the end, where a report has its result.
fn read_truncated_utf8(path: &Path, keep_end: bool) -> Result<String, String> {
    let cannot_read = |e| format!("Cannot read {}: {e}", path.display());
    let mut f = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let truncated = f.metadata().map_err(cannot_read)?.len() > MAX_LOG_FILE_BYTES as u64;
    if truncated && keep_end {
        f.seek(SeekFrom::End(-(MAX_LOG_FILE_BYTES as i64)))
            .map_err(cannot_read)?;
    }
    let mut buf = Vec::new();
    f.take(MAX_LOG_FILE_BYTES as u64)
        .read_to_end(&mut buf)
        .map_err(cannot_read)?;

    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated && keep_end {
        // Without the line that was cut: the rest of UNINSTALLED_REBOOTING reads INSTALLED_REBOOTING.
        let rest = text.split_once('\n').map_or("", |(_, rest)| rest);
        text = format!("[truncated to the last 64 KB] ...\n{rest}");
    } else if truncated {
        text.push_str("\n... [truncated at 64 KB]");
    }
    Ok(text)
}

fn has_line(text: &str, prefix: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with(prefix))
}

/// The reports by upper-case name, each with its text and the time it was last written.
struct Reports(BTreeMap<String, (String, Option<SystemTime>)>);

/// Whether the menu found a plugin (`has-cpl`, `has-aa`) on the CIC when it wrote this `INSTALL.TXT`.
fn found_by_menu(menu: &str, plugin: &str) -> Option<bool> {
    menu.lines()
        .find_map(|l| l.trim().strip_prefix("ON_CIC"))
        .map(|found| found.split_whitespace().any(|w| w == plugin))
}

/// The last run of the current CarPlay package's knob menu.
struct Menu<'a> {
    /// `INSTALL.TXT`, written anew at each run. The plugins' own reports stay from earlier runs.
    text: &'a str,
    /// This run's part of `INSTMENU.TXT`, which is appended to.
    screen: &'a str,
}

impl Menu<'_> {
    /// The exit code after `name`, written when that installer has ended.
    fn exit_code(&self, name: &str) -> Option<&str> {
        self.text.lines().find_map(|l| l.trim().strip_prefix(name)?.strip_prefix(' '))
    }

    fn found(&self, plugin: &str) -> bool {
        found_by_menu(self.text, plugin) == Some(true)
    }

    /// What an earlier run's install report still says about a plugin this run did not install.
    fn earlier_install(&self, name: &str, plugin: &str, result: InstallResult) -> String {
        match (result, found_by_menu(self.text, plugin)) {
            (Ok(_), Some(false)) => {
                format!("{name} was not installed on the CIC when the CIC menu last ran.")
            }
            (Ok(_), None) => state_unknown(name),
            (Ok(text) | Err(text), _) => text,
        }
    }
}

impl Reports {
    fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(|(text, _)| text.as_str())
    }

    /// Whether the last run of the menu says something about a plugin: its choice was one of `choices`,
    /// or it found the plugin on the CIC.
    fn menu_tells(&self, choices: &[&str], plugin: &str) -> bool {
        choices.contains(&self.menu_choice())
            || self.text("INSTALL.TXT").and_then(|menu| found_by_menu(menu, plugin)) == Some(true)
    }

    /// Equal times say nothing: a CIC without a set clock writes them.
    fn later(&self, a: &str, b: &str) -> bool {
        let time = |name| self.0.get(name).and_then(|(_, time)| *time);
        matches!((time(a), time(b)), (Some(a), Some(b)) if a > b)
    }

    fn menu_choice(&self) -> &str {
        self.text("INSTALL.TXT")
            .and_then(|menu| menu.lines().find_map(|l| l.trim().strip_prefix("CHOICE ")))
            .unwrap_or("")
    }

    /// `None` also when the plugin was installed without the menu after its last run.
    fn menu(&self, install_report: &str) -> Option<Menu<'_>> {
        let text = self.text("INSTALL.TXT")?;
        if self.later(install_report, "INSTALL.TXT") {
            return None;
        }
        // The launcher starts the program a second time with "restore", to give the knob back.
        let screen = self
            .text("INSTMENU.TXT")
            .filter(|_| has_line(text, "MENU_STARTED") && !self.later(install_report, "INSTMENU.TXT"))
            .and_then(|s| s.rsplit("=== instmenu ").find(|run| !run.starts_with("restore")))
            .unwrap_or("");
        Some(Menu { text, screen })
    }

    /// The result of a removal stick, unless one of the `others` was written after its report.
    fn removal(
        &self,
        name: &str,
        report: &str,
        others: &[&str],
        summary: fn(&str) -> String,
    ) -> Option<String> {
        let text = self.text(report)?;
        let mut last = true;
        for other in others.iter().filter(|o| self.text(o).is_some()) {
            if self.later(other, report) {
                return None;
            }
            last &= self.later(report, other);
        }
        Some(if last { summary(text) } else { state_unknown(name) })
    }
}

/// `Ok` only if the installer wrote its finish line.
type InstallResult = Result<String, String>;

fn state_unknown(name: &str) -> String {
    format!("The reports on this stick do not show whether {name} is installed now. Check it on the CIC.")
}

fn installed_before(name: &str) -> String {
    format!("{name} was installed on the CIC when the CIC menu last ran.")
}

fn removal_unfinished(name: &str) -> String {
    format!("The {name} removal did not finish (ignition off or stick pulled too early?).")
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
    } else if has_line(rec, "NOTHING_TO_REMOVE") || has_line(rec, "NOTHING_CHANGED_NO_REBOOT") {
        "CarPlay was not installed on this CIC: nothing to remove.".to_string()
    } else if has_line(rec, "REMOVED_REBOOTING") {
        "CarPlay removed. The CIC restarted and your coding remains intact.".to_string()
    } else if has_line(rec, "REMOVED_NO_REBOOT_HELPER") {
        "CarPlay removed. Restart the CIC by hand: hold the volume knob for about 25 seconds.".to_string()
    } else {
        removal_unfinished("CarPlay")
    }
}

const CARPLAY_STOPPED: &str = "CarPlay installation stopped partway through. Remake the stick and try again (or try another USB 2.0 stick <= 32 GB).";
const CARPLAY_UNFINISHED: &str =
    "CarPlay installer did not finish (ignition off or stick pulled too early?).";

fn carplay_install_result(cpl: &str, coding_missing: bool) -> InstallResult {
    if has_line(cpl, "DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE") {
        Err("Unsupported CIC software version for this CarPlay release. Nothing was broken.".into())
    } else if has_line(cpl, "CPL_PLUGIN_NO_SPACE") {
        Err("Insufficient free space on the CIC for CPPlugin.".into())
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
        Err(CARPLAY_STOPPED.into())
    } else if !["INSTALLED_REBOOTING", "INSTALLED_REBOOT_DEFERRED", "UP_TO_DATE_NO_REBOOT"]
        .iter()
        .any(|w| has_line(cpl, w))
    {
        Err(CARPLAY_UNFINISHED.into())
    } else if has_line(cpl, "WARNING no MFI") {
        Ok("CarPlay installed without MFi identity files: iPhone will not connect until certificate.p7b and identity.pk8 are installed.".into())
    } else if coding_missing {
        Ok("Installed, but REMOTE_HMI = aktiv coding appears missing on the CIC.".into())
    } else {
        Ok("CarPlay is installed. Connect iPhone to the glovebox USB port and open CD/Multimedia > CarPlay > Connect (requires REMOTE_HMI = aktiv).".into())
    }
}

fn carplay_summary(reports: &Reports) -> Option<String> {
    let choice = reports.menu_choice();
    let others: &[&str] = if reports.menu_tells(&["cpl", "both", "uncpl"], "has-cpl") {
        &["CPLINSTALL.TXT", "INSTALL.TXT"]
    } else {
        &["CPLINSTALL.TXT"]
    };
    let removal = reports.removal("CarPlay", "CPLRECOVERY.TXT", others, carplay_recovery_summary);
    if removal.is_some() {
        return removal;
    }

    let menu = reports.menu("CPLINSTALL.TXT");
    // What the menu reads from the coding: the first text is of 2026.12.16, the second of later releases.
    let coding_missing = menu.as_ref().is_some_and(|m| {
        has_line(m.screen, "support: CIC Unsupported")
            || has_line(m.screen, "support: Coding: REMOTE_HMI not aktiv")
    });
    let result = reports
        .text("CPLINSTALL.TXT")
        .map(|cpl| carplay_install_result(cpl, coding_missing));
    let Some(menu) = menu else {
        return result.map(|r| r.unwrap_or_else(|e| e));
    };
    match (choice, menu.exit_code("CARPLAY_EXIT"), result) {
        ("uncpl", ..) => Some(if has_line(menu.text, "UNINSTALLED cpl") {
            "CarPlay removed via the CIC menu. Your coding remains intact.".into()
        } else if has_line(menu.text, "UNINSTALL_FAILED") {
            "CarPlay was not fully removed via the CIC menu. Use the CarPlay recovery stick.".into()
        } else {
            removal_unfinished("CarPlay")
        }),
        // Only with 0 (success) and 86 (stopped on an error) is the report surely of this run.
        ("cpl" | "both", Some("0"), Some(Ok(text) | Err(text)))
        | ("cpl" | "both", Some("86"), Some(Err(text))) => Some(text),
        ("cpl" | "both", None, _) => Some(CARPLAY_UNFINISHED.into()),
        ("cpl" | "both", Some(code), _) if code != "0" => Some(CARPLAY_STOPPED.into()),
        ("cpl" | "both", Some(_), None) => Some(state_unknown("CarPlay")),
        _ if has_line(menu.screen, "build: CarPlay has no profile")
            || has_line(menu.screen, "build: HmiMain does not load") =>
        {
            Some("Unsupported CIC software version: the CIC menu offered no CarPlay install. Nothing was changed.".into())
        }
        (_, _, Some(result)) => Some(menu.earlier_install("CarPlay", "has-cpl", result)),
        (_, _, None) if menu.found("has-cpl") => Some(installed_before("CarPlay")),
        ("aa" | "unaa", _, None) => None,
        (_, _, None) => Some("CIC install menu ran, but Install CarPlay was not completed. Plug the stick into the glovebox USB port and select Install CarPlay.".into()),
    }
}

const AA_REMOVED_RESTARTED: &str = "Android Auto removed. The CIC restarted.";
const AA_REMOVED_BY_HAND: &str =
    "Android Auto removed. Restart the CIC by hand: hold the volume knob for about 30 seconds.";

fn aa_uninstall_summary(un: &str) -> String {
    if ["PLUGIN_REMOVE_FAILED", "ALT_REMOVE_FAILED", "HDD_REMOVE_FAILED", "REMOUNT_RW_FAIL"]
        .iter()
        .any(|w| has_line(un, w))
    {
        "Android Auto was not fully removed. Plug the removal stick in once more.".to_string()
    } else if has_line(un, "NOTHING_TO_REMOVE") {
        "Android Auto was not installed on this CIC: nothing to remove.".to_string()
    } else if has_line(un, "NO_REBOOT_HELPER") {
        // Follows UNINSTALLED_REBOOTING.
        AA_REMOVED_BY_HAND.to_string()
    } else if has_line(un, "UNINSTALLED_REBOOTING") {
        AA_REMOVED_RESTARTED.to_string()
    } else {
        removal_unfinished("Android Auto")
    }
}

const AA_UNFINISHED: &str =
    "The Android Auto installer did not finish. Plug the stick in once more or see the logs below.";

fn aa_install_result(aa: &str) -> InstallResult {
    // An earlier interrupted run is rolled back first. That says nothing about this run's own changes.
    let this_run = aa
        .split_once("\nINTERRUPTED_INSTALL")
        .and_then(|(_, rest)| rest.split_once("\nROLLBACK_OK"))
        .map_or(aa, |(_, rest)| rest);
    let rollback = this_run
        .lines()
        .rev()
        .find_map(|l| l.trim_start().strip_prefix("ROLLBACK_"))
        .unwrap_or("");
    let rollback_failed = rollback.starts_with("FAILED");
    let failed = |what: &str, retry: &str| {
        Err(if rollback_failed {
            format!("{what} The installer could not undo its changes. Plug the stick in once more so that it tries again.")
        } else if rollback.starts_with("OK") {
            format!("{what} The installer rolled back all changes.{retry}")
        } else {
            format!("{what}{retry}")
        })
    };
    let finished = has_line(aa, "INSTALLED_REBOOTING") || has_line(aa, "UP_TO_DATE_NO_REBOOT");
    // Before 1.1.3, and in the CarPlay package's menu, there is no INSTALL_ERROR line. Some of these
    // also stand for a copy the installer goes on without, so they count only without a finish line.
    let stopped = [
        "NO_HELPER",
        "HELPER_BAD",
        "NO_HDD_DIR",
        "CP_FAIL",
        "VERIFY_FAIL",
        "MV_FAIL",
        "FINAL_FAIL",
        "LEGACY_BACKUP_FAILED_NO_CHANGE",
        "REMOUNT_RW_FAIL_NO_CHANGE",
        "PLUGIN_WRITE_FAILED",
    ];
    if aa.contains("HmiMain distinto") {
        Err("Unsupported CIC software (not C1A / C16A): Android Auto was not installed and nothing was changed.".into())
    } else if has_line(aa, "DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE") {
        failed("Unsupported CIC DSP image for this AAPlugin release.", "")
    } else if has_line(aa, "INSTALLED_REBOOTING")
        && (has_line(aa, "REBOOT_FAILED") || has_line(aa, "INSTALL_ERROR"))
    {
        // The installation is complete before INSTALLED_REBOOTING.
        Ok("Android Auto is installed, but the CIC did not restart. Restart it by hand: hold the volume knob for about 30 seconds.".into())
    } else if has_line(aa, "INSTALL_ERROR")
        || rollback_failed
        || (!finished && stopped.iter().any(|w| has_line(aa, w)))
    {
        failed("Android Auto installation failed.", " Remake the stick and try again.")
    } else if !finished {
        Err(AA_UNFINISHED.into())
    } else if has_line(aa, "REMOTE_HMI=nicht") {
        Ok("Android Auto installed, but REMOTE_HMI = aktiv coding is missing in CIC / HU_CIC.".into())
    } else {
        Ok("Android Auto is installed. Connect your phone via data cable and open Multimedia > Android Auto.".into())
    }
}

fn android_auto_summary(reports: &Reports) -> Option<String> {
    let choice = reports.menu_choice();
    let others: &[&str] = if reports.menu_tells(&["aa", "both", "unaa"], "has-aa") {
        &["AAINSTALL.TXT", "INSTALL.TXT"]
    } else {
        &["AAINSTALL.TXT"]
    };
    let removal = reports.removal("Android Auto", "AAUNINSTALL.TXT", others, aa_uninstall_summary);
    if removal.is_some() {
        return removal;
    }

    let result = reports.text("AAINSTALL.TXT").map(aa_install_result);
    let Some(menu) = reports.menu("AAINSTALL.TXT") else {
        return result.map(|r| r.unwrap_or_else(|e| e));
    };
    if choice == "unaa" {
        return Some(if has_line(menu.text, "UNINSTALLED aa") {
            // UNINSTALLED_REBOOTING comes before the restart, the other two after one that failed.
            let restarted = has_line(menu.text, "UNINSTALLED_REBOOTING")
                && !has_line(menu.text, "REBOOT_FAILED")
                && !has_line(menu.text, "REBOOT_NO_HELPER");
            String::from(if restarted { AA_REMOVED_RESTARTED } else { AA_REMOVED_BY_HAND })
        } else if has_line(menu.text, "UNINSTALL_FAILED") {
            "Android Auto was not fully removed. Plug the removal stick in once more.".into()
        } else {
            removal_unfinished("Android Auto")
        });
    }
    // With "both", an error in CarPlay's part ends the run before Android Auto's.
    if choice == "aa" || (choice == "both" && has_line(menu.text, "CARPLAY_EXIT 0")) {
        return Some(match (menu.exit_code("ANDROID_AUTO_EXIT"), result) {
            // Android Auto's installer restarts the CIC itself, so after a success the exit code can be missing.
            (None, Some(Ok(text) | Err(text))) if !reports.later("INSTALL.TXT", "AAINSTALL.TXT") => text,
            // With 80 the installer could not write its report, so the one on the stick is an earlier run's.
            // 89 (stopped) and 90 (no restart) can also follow a complete installation.
            (Some("0" | "89" | "90"), Some(Ok(text) | Err(text)))
            | (Some("81" | "82" | "83" | "84" | "85" | "86" | "87" | "88"), Some(Err(text))) => text,
            (Some("0"), None) => state_unknown("Android Auto"),
            _ => AA_UNFINISHED.into(),
        });
    }
    match result {
        Some(result) => Some(menu.earlier_install("Android Auto", "has-aa", result)),
        None if choice == "both" => Some(AA_UNFINISHED.into()),
        None => menu.found("has-aa").then(|| installed_before("Android Auto")),
    }
}

/// One line for CarPlay, one for Android Auto, then notes.
fn summarize_cic_reports(
    reports: &Reports,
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

/// The names in the stick's root folder: up to `limit` as listed, and in any case the reports and
/// dump folders that are there.
fn root_names(root: &Path, limit: usize) -> std::io::Result<Vec<OsString>> {
    let mut names: Vec<OsString> = fs::read_dir(root)?
        .take(limit)
        .flatten()
        .map(|e| e.file_name())
        .collect();
    for known in REPORT_FILES.iter().chain(&DUMP_DIRS) {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(known)) {
            // Linux shows the names of some sticks in lower case.
            names.extend(
                [known.to_string(), known.to_ascii_lowercase()]
                    .into_iter()
                    .find(|n| fs::symlink_metadata(root.join(n)).is_ok())
                    .map(OsString::from),
            );
        }
    }
    Ok(names)
}

/// Up to `limit` text files of a log folder. Upstream numbers a folder per run (`CPLOGS/1`, `CPLOGS/2`,
/// ...): of these only the newest is read. `UNINSTALL` has one folder per plugin and nothing else.
fn log_dir_files(dir: &Path, limit: usize) -> Vec<(String, PathBuf)> {
    let list = |dir: &Path| -> Vec<(String, PathBuf, bool)> {
        let mut found: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .take(MAX_DIR_ENTRIES)
            .flatten()
            .filter_map(|e| {
                let kind = e.file_type().ok()?;
                let name = e.file_name().to_string_lossy().into_owned();
                (kind.is_dir() || (kind.is_file() && is_text_log(&name)))
                    .then(|| (name, e.path(), kind.is_dir()))
            })
            .collect();
        found.sort();
        found
    };
    let per_plugin = dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("UNINSTALL"));
    let entries = list(dir);
    let newest = entries
        .iter()
        .filter(|(_, _, is_dir)| *is_dir)
        .filter_map(|(name, _, _)| Some((name.parse::<u32>().ok()?, name.clone())))
        .max()
        .map(|(_, name)| name);
    let mut files = Vec::new();
    for (name, path, is_dir) in entries {
        if files.len() >= limit {
            break;
        }
        let wanted = if per_plugin {
            is_dir && matches!(name.to_ascii_lowercase().as_str(), "cpl" | "aa")
        } else {
            !is_dir || Some(&name) == newest.as_ref()
        };
        if !wanted {
            continue;
        }
        if !is_dir {
            files.push((name, path));
        } else {
            files.extend(
                list(&path)
                    .into_iter()
                    .filter(|(_, _, is_dir)| !is_dir)
                    .map(|(file, path, _)| (format!("{name}/{file}"), path)),
            );
        }
    }
    files.truncate(limit);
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
    let mut reports = Reports(BTreeMap::new());
    let mut has_cicver = false;
    let mut has_aadump = false;

    let mut top_entries: Vec<_> = root_names(&usb_root_canon, MAX_DIR_ENTRIES)
        .map_err(|e| format!("Cannot read directory {}: {e}", usb_mount.display()))?
        .into_iter()
        .filter_map(|name| {
            let path = usb_root_canon.join(&name);
            let meta = fs::symlink_metadata(&path).ok()?;
            (!meta.file_type().is_symlink())
                .then(|| (name.to_string_lossy().into_owned(), path, meta))
        })
        .collect();

    // Reports first: the other files must not use up the file limit before them.
    let is_report = |name: &str| REPORT_FILES.contains(&name.to_ascii_uppercase().as_str());
    top_entries.sort_by_cached_key(|(name, _, meta)| (meta.is_dir(), !is_report(name), name.clone()));

    for (name, path, meta) in top_entries {
        if meta.is_file() && is_root_log_filename(&name) && collected.len() < MAX_LOG_FILES {
            let report = is_report(&name);
            match read_truncated_utf8(&path, report) {
                Ok(content) => {
                    if report {
                        let written = (content.clone(), meta.modified().ok());
                        reports.0.insert(name.to_ascii_uppercase(), written);
                    }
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
            } else if is_cic_log_dir(&name) && collected.len() < MAX_LOG_FILES {
                let left = MAX_LOG_FILES.saturating_sub(collected.len());
                for (sub_name, sub_path) in log_dir_files(&path, left) {
                    let rel = format!("{name}/{sub_name}");
                    match read_truncated_utf8(&sub_path, false) {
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

    let has_install_log = !collected.is_empty();
    let status_summary =
        summarize_cic_reports(&reports, collected.len(), has_cicver, has_aadump);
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
        let err = prepare_cic_usb("cic_aa", &archive, &usb, None, None, CicStickMode::Install, &logger)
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
            CicStickMode::Install,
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
            CicStickMode::Install,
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
        let err = prepare_cic_usb("cic_carplay", &archive, &usb, None, None, CicStickMode::Install, &logger)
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
            CicStickMode::Install,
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
            CicStickMode::Install,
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
            CicStickMode::Install,
            &logger,
        )
        .unwrap();
        assert!(res.success && res.verified);
        assert_eq!(fs::read(usb.join("MFI/certificate.p7b")).unwrap(), cert_a);
        assert_eq!(fs::read(usb.join("MFI/identity.pk8")).unwrap(), key_a);
        assert!(usb.join("CPL/CPPlugin.so").is_file());

        let _ = fs::remove_dir_all(&base);
    }

    /// The lines of upstream's `CPL/install.sh` (2026.12.16) that keep what is on the CIC.
    const KEEPS: &str = r#"CPL_SET_ONLY="logs.on name.txt drive.txt buttons.txt"
    if [ -f "$MFI/certificate.p7b" ] && [ -f "$MFI/identity.pk8" ]; then
    elif [ ! -f "$CDIR/mfi/identity.pk8" ]; then
"#;

    #[test]
    fn update_stick_leaves_identity_and_settings_on_the_cic() {
        let base = temp_dir("update");
        let logger = test_logger(&base);
        let archive = base.join("cic_install.zip");
        let files = |script: &str| {
            make_stored_zip(&[
                ("copie_scr.sh", b"x"),
                ("CPL/CPPlugin.so", b"new"),
                ("CPL/install.sh", script.as_bytes()),
                ("INSTMENU/uninstall.sh", b"x"),
                ("MFI/identity.pk8", b"somebody else's"),
                ("CPLSET/drive.txt", b"0"),
                ("CPLSET/name.txt", b"BMW"),
                ("CPLSET/buttons.txt", b"default"),
                ("CPLSET/logs.on", b""),
                ("CPLSET/maxfps.txt", b"30"),
            ])
        };
        let update = |usb: &Path| {
            prepare_cic_usb("cic_carplay", &archive, usb, None, None, CicStickMode::Update, &logger)
        };

        // A stick that was used for the installation before.
        let usb = base.join("usb");
        for dir in ["MFI", "CPLSET", "CPL"] {
            fs::create_dir_all(usb.join(dir)).unwrap();
        }
        for (name, data) in [
            ("MFI/certificate.p7b", "own certificate"),
            ("MFI/identity.pk8", "own key"),
            ("CPLSET/drive.txt", "1"),
            ("CPLSET/drive.txt.old1", "from the update before"),
            ("CPLSET/name.txt", "BMW"),
            ("CPL/CPPlugin.so", "old"),
        ] {
            fs::write(usb.join(name), data).unwrap();
        }
        fs::write(&archive, files(KEEPS)).unwrap();
        let res = update(&usb).unwrap();
        assert!(res.success && res.message.contains("choose Update CarPlay"), "{}", res.message);
        let read = |name: &str| fs::read_to_string(usb.join(name)).ok();
        for name in ["MFI/certificate.p7b", "MFI/identity.pk8"] {
            assert_eq!(read(name), None, "{name}");
        }
        for name in CARPLAY_SETTINGS {
            assert_eq!(read(&format!("CPLSET/{name}")), None, "{name}");
        }
        // Nothing of the user's is lost, and the value that every release has is not kept twice.
        assert_eq!(read("MFI/identity.pk8.old1").unwrap(), "own key");
        assert_eq!(read("MFI/certificate.p7b.old1").unwrap(), "own certificate");
        assert_eq!(read("CPLSET/drive.txt.old1").unwrap(), "from the update before");
        assert_eq!(read("CPLSET/drive.txt.old2").unwrap(), "1");
        assert_eq!(read("CPLSET/name.txt.old1"), None);
        assert!(res.details.iter().any(|d| d.contains("MFI/identity.pk8.old1")), "{:?}", res.details);
        // The rest is a normal stick, without the identity that the archive brings.
        assert_eq!(read("CPL/CPPlugin.so").unwrap(), "new");
        assert_eq!(read("CPLSET/maxfps.txt").unwrap(), "30");
        assert!(usb.join("CPLSET/logs.on").is_file());
        for file in fs::read_dir(usb.join("MFI")).unwrap() {
            assert!(!fs::read(file.unwrap().path()).unwrap().starts_with(b"somebody"));
        }

        // A release that does not keep them is refused before the stick is changed.
        for script in [
            String::new(),
            KEEPS.replace("elif [ ! -f", "elif [ -f"),
            KEEPS.replace(" drive.txt", ""),
            // A name that leads out of the folder of the settings.
            KEEPS.replace("logs.on", "../photo.jpg"),
            KEEPS.replace("logs.on", ".."),
            KEEPS.replace("logs.on", "..."),
            KEEPS.replace("logs.on", "/photo.jpg"),
            KEEPS.replace("logs.on", "..\\photo.jpg"),
            KEEPS.replace("logs.on", "sub/photo.jpg"),
            KEEPS.replace("logs.on", "C:photo.jpg"),
        ] {
            fs::write(&archive, files(&script)).unwrap();
            let usb = base.join("clean");
            fs::create_dir_all(usb.join("MFI")).unwrap();
            fs::write(usb.join("MFI/identity.pk8"), "own key").unwrap();
            fs::create_dir_all(usb.join("CPLSET/sub")).unwrap();
            for own in ["photo.jpg", "CPLSET/sub/photo.jpg"] {
                fs::write(usb.join(own), "holidays").unwrap();
            }
            assert!(update(&usb).unwrap_err().contains("does not show that it keeps"), "{script}");
            assert!(usb.join("MFI/identity.pk8").is_file() && !usb.join("copie_scr.sh").exists());
            assert!(usb.join("photo.jpg").is_file() && usb.join("CPLSET/sub/photo.jpg").is_file(), "{script}");
        }

        // The step itself refuses such a path too.
        let root = fs::canonicalize(base.join("clean")).unwrap();
        for path in ["CPLSET/../photo.jpg", "../usb/copie_scr.sh", "/photo.jpg", "CPLSET/photo.jpg:x"] {
            assert!(set_aside(&root, path, |_| true).unwrap_err().starts_with("Refused"), "{path}");
        }
        assert!(root.join("photo.jpg").is_file() && usb.join("copie_scr.sh").is_file());

        // Android Auto has no such update, and a first installation still needs the files.
        fs::write(&archive, files(KEEPS)).unwrap();
        let clean = base.join("clean");
        let err = prepare_cic_usb("cic_aa", &archive, &clean, None, None, CicStickMode::Update, &logger)
            .unwrap_err();
        assert!(err.contains("Only CIC CarPlay"), "{err}");
        let err = prepare_cic_usb("cic_carplay", &archive, &clean, None, None, CicStickMode::Install, &logger)
            .unwrap_err();
        assert!(err.contains("requires both files"), "{err}");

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
            let res = prepare_cic_usb(package, &zip, &usb, None, None, CicStickMode::Uninstall, &logger);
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

    /// The status for a clean stick with these reports: name, text and time in seconds.
    fn summary(reports: &[(&str, &str, u64)]) -> String {
        let base = temp_dir("reports");
        let usb = base.join("usb");
        fs::create_dir_all(&usb).unwrap();
        for (name, text, secs) in reports {
            let path = usb.join(name);
            fs::write(&path, text).unwrap();
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(*secs);
            File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        }
        let status = read_cic_usb_logs(&usb, &test_logger(&base)).unwrap().status_summary;
        let _ = fs::remove_dir_all(&base);
        status
    }

    /// `INSTALL.TXT` as the launcher of 2026.12.19 writes it, up to the choice and with `rest` after it.
    fn menu_run(on_cic: &str, rest: &str) -> String {
        format!("Install menu 2026.12.19\nSTICK /mnt/umass0t11\nON_STICK cpl\nON_CIC{on_cic}\nMENU_STARTED pid 4711\nLOGS -> CPLOGS/1\nLOG_SLOG\nLOGS_DONE files 0, errors 0\n{rest}")
    }

    const T1: u64 = 1_700_000_000;
    const T2: u64 = T1 + 1000;
    const T3: u64 = T2 + 1000;

    const CPL_MENU_OK: &str = "CarPlay installer 2026.12.19\nLOGS_SKIPPED (the install menu copied them)\nINSTALLED /mnt/hbdebug/cpl/auxsrc\nCPL_PLUGIN_INSTALLED\nCICINFO_WRITTEN\nINSTALLED_REBOOT_DEFERRED (the install menu reboots)\n";
    const CPL_STOPPED: &str = "CarPlay installer 2026.12.19\nCP_FAIL /mnt/hbdebug/cpl/auxsrc\nCPL_INSTALL_STOPPED (what was installed before the error stays; CarPlay may not work)\nCICINFO_WRITTEN\nFAILED_REBOOT_DEFERRED (changes need the restart; the install menu reboots)\n";
    const CPL_RUN_OK: &str = "CHOICE cpl\nCARPLAY_EXIT 0\nINSTALLED_REBOOTING\n";
    const AA_OK: &str = "AAPlugin installer 1.1.3 (verified rollback v1)\nINSTALLED /mnt/hbdebug/aap/libcicaa.so\nPLUGIN_INSTALLED\nREMOTE_HMI=aktiv\nRESULT OK: Android Auto menu enabled\nINSTALLED_REBOOTING\n";
    const AA_REMOVED: &str = "AAPlugin uninstaller 1.1.3\nPLUGIN_REMOVED /mnt/EFS_RO/Hmi/data/ro/Plugins/AAP\nHDD_REMOVED /mnt/hbdebug/aap\nUNINSTALLED_REBOOTING\n";
    const REC_HEAD: &str = "=== CarPlay recovery / uninstall ===\n";
    const REC_REMOVED: &str = "=== CarPlay recovery / uninstall ===\nREBOOT_HELPER /mnt/hbdebug/cpl/dspload\nREMOVED /mnt/EFS_RO/Hmi/data/ro/Plugins/CPL/CPPlugin.so\nCPL_PLUGIN_REMOVED\nHDD_DIR_REMOVED /mnt/hbdebug/cpl\nREMOVED_REBOOTING\n";
    /// `INSTMENU.TXT`: a run of the menu, then the call that gives the knob back.
    const SCREEN_NOT_CODED: &str = "=== instmenu cpl\nstick: /mnt/umass0t11\nsupport: Coding: REMOTE_HMI not aktiv\nbuild: CarPlay's HmiMain profile B1107\nexit 0\n=== instmenu restore\nstick: /mnt/umass0t11\nrestore: no state file, nothing to give back\n";
    const SCREEN_NO_PROFILE: &str = "=== instmenu cpl\nstick: /mnt/umass0t11\nsupport: CIC Supported\nbuild: CarPlay has no profile for this HmiMain: only Extract FS0 and Close\nchoice: cancel\nexit 0\n=== instmenu restore\n";

    const CP_INSTALLED: &str = "CarPlay is installed";
    const AA_INSTALLED: &str = "Android Auto is installed";

    #[test]
    fn carplay_install_from_the_menu() {
        let ok = menu_run("", CPL_RUN_OK);
        assert!(summary(&[("INSTALL.TXT", &ok, T2), ("CPLINSTALL.TXT", CPL_MENU_OK, T1)]).starts_with(CP_INSTALLED));

        // The coding hint is for a clean installation, and from the menu's last run only.
        let coded = |install: &str, cpl: &str, screen: &str, screen_time: u64| {
            summary(&[("INSTALL.TXT", install, T2), ("CPLINSTALL.TXT", cpl, T2), ("INSTMENU.TXT", screen, screen_time)])
        };
        assert!(coded(&ok, CPL_MENU_OK, SCREEN_NOT_CODED, T2).starts_with("Installed, but REMOTE_HMI"));
        let older = SCREEN_NOT_CODED.replace("Coding: REMOTE_HMI not aktiv", "CIC Unsupported");
        assert!(coded(&ok, CPL_MENU_OK, &older, T2).starts_with("Installed, but REMOTE_HMI"));
        assert!(coded(&ok, CPL_MENU_OK, SCREEN_NOT_CODED, T1).starts_with(CP_INSTALLED));
        let coded_since = format!("{SCREEN_NOT_CODED}=== instmenu cpl\nsupport: CIC Supported\n");
        assert!(coded(&ok, CPL_MENU_OK, &coded_since, T2).starts_with(CP_INSTALLED));
        let failed = menu_run(" has-aa", "CHOICE both\nCARPLAY_EXIT 86\nINSTALLED_REBOOTING\n");
        assert!(coded(&failed, CPL_STOPPED, &older, T2).starts_with("CarPlay installation stopped"));
    }

    #[test]
    fn failed_menu_run_hides_an_earlier_carplay_install() {
        let run = |rest: &str| {
            let menu = menu_run(" has-cpl", rest);
            summary(&[("CPLINSTALL.TXT", CPL_MENU_OK, T1), ("INSTALL.TXT", &menu, T2)])
        };
        // The installer never got to its own report.
        let stopped = run("CHOICE cpl\nNO_CPL (no CPL folder in /mnt/umass0t11: copy the whole stick)\nCARPLAY_EXIT 79\nSTOPPED_ON_AN_ERROR\n");
        assert!(stopped.starts_with("CarPlay installation stopped"), "{stopped}");
        assert!(run("CHOICE cpl\n").starts_with("CarPlay installer did not finish"));
        // An earlier run's error is not this run's either: the installer had no stick folder, could not
        // write its report, or was cut off.
        let unsupported = "CarPlay installer 2026.12.19\nDSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE rc=1\nCPL_INSTALL_STOPPED (what was installed before the error stays; CarPlay may not work)\nCICINFO_WRITTEN\nSTOPPED_ON_AN_ERROR\n";
        for choice in ["cpl", "both"] {
            let status = |rest: &str, cpl: Option<&str>| {
                let menu = menu_run("", &format!("CHOICE {choice}\n{rest}"));
                let mut reports = vec![("INSTALL.TXT", menu.as_str(), T2)];
                reports.extend(cpl.map(|cpl| ("CPLINSTALL.TXT", cpl, T1)));
                summary(&reports)
            };
            for cpl in [None, Some(unsupported)] {
                for exit in ["CARPLAY_EXIT 79\nSTOPPED_ON_AN_ERROR\n", "CARPLAY_EXIT 80\nSTOPPED_ON_AN_ERROR\n"] {
                    let status = status(exit, cpl);
                    assert!(status.starts_with("CarPlay installation stopped"), "{status}");
                }
                let status = status("", cpl);
                assert!(status.starts_with("CarPlay installer did not finish"), "{status}");
            }
            // This run's own error: the installer ended with 86.
            let status = status("CARPLAY_EXIT 86\nSTOPPED_ON_AN_ERROR\n", Some(unsupported));
            assert!(status.starts_with("Unsupported CIC software version for this CarPlay release"), "{status}");
        }
        // The installer ended well, but its report is not on the stick.
        for choice in ["cpl", "both"] {
            let menu = menu_run("", &format!("CHOICE {choice}\nCARPLAY_EXIT 0\nINSTALLED_REBOOTING\n"));
            let status = summary(&[("INSTALL.TXT", &menu, T2)]);
            assert!(status.starts_with("The reports on this stick do not show whether CarPlay"), "{status}");
        }
        // Closed without a choice: what was installed before still is.
        assert!(run("CHOICE cancel\nNOTHING_INSTALLED\n").starts_with(CP_INSTALLED));

        let menu = menu_run("", "CHOICE cancel\nNOTHING_INSTALLED\n");
        let status = summary(&[
            ("CPLINSTALL.TXT", CPL_MENU_OK, T1),
            ("INSTALL.TXT", &menu, T2),
            ("INSTMENU.TXT", SCREEN_NO_PROFILE, T2),
        ]);
        assert!(status.starts_with("Unsupported CIC software version: the CIC menu"), "{status}");
    }

    #[test]
    fn carplay_needs_its_finish_line() {
        let head = "CarPlay installer 2026.12.15\nWARNING no MFI/ on the stick and none installed: CarPlay will not connect\n";
        assert!(summary(&[("CPLINSTALL.TXT", head, T1)]).starts_with("CarPlay installer did not finish"));
        let ended = format!("{head}CPL_PLUGIN_INSTALLED\nCICINFO_WRITTEN\nINSTALLED_REBOOTING\n");
        assert!(summary(&[("CPLINSTALL.TXT", &ended, T1)]).starts_with("CarPlay installed without MFi"));
    }

    #[test]
    fn carplay_recovery_needs_its_finish_line() {
        let recovery = |text: &str| summary(&[("CPLRECOVERY.TXT", text, T1)]);
        assert!(recovery(REC_REMOVED).starts_with("CarPlay removed. The CIC restarted"));
        let by_hand = REC_REMOVED.replace(
            "REMOVED_REBOOTING",
            "REMOVED_NO_REBOOT_HELPER (restart the CIC manually: hold volume knob 25 s)",
        );
        assert!(recovery(&by_hand).starts_with("CarPlay removed. Restart the CIC by hand"));
        let clean = format!("{REC_HEAD}NOTHING_TO_REMOVE\nALREADY_CLEAN_NO_REBOOT\n");
        assert!(recovery(&clean).starts_with("CarPlay was not installed on this CIC"));
        let failed = format!("{REC_HEAD}REMOVE_FAILED x\nCPL_PLUGIN_REMOVE_FAILED (HDD files left in place)\nNOTHING_CHANGED_NO_REBOOT\n");
        assert!(recovery(&failed).starts_with("CarPlay was not fully removed"));

        // Only the last run counts, also behind 64 KB of earlier ones.
        for cut_off in ["", "REBOOT_HELPER /mnt/hbdebug/cpl/dspload\nREMOVED /mnt/x/CPPlugin.so\n"] {
            let status = recovery(&format!("{REC_REMOVED}{REC_HEAD}{cut_off}"));
            assert!(status.starts_with("The CarPlay removal did not finish"), "{status}");
        }
        assert!(recovery("").starts_with("The CarPlay removal did not finish"));
        let long = REC_REMOVED.repeat(400);
        assert!(long.len() > MAX_LOG_FILE_BYTES);
        assert!(recovery(&format!("{long}{failed}")).starts_with("CarPlay was not fully removed"));
    }

    #[test]
    fn cut_line_of_a_long_report_is_not_read() {
        let base = temp_dir("cut-line");
        let path = base.join("INSTALL.TXT");
        let end = "INSTALLED_REBOOTING\n";
        let filler = "x\n".repeat((MAX_LOG_FILE_BYTES - end.len()) / 2);
        fs::write(&path, format!("UN{end}{filler}")).unwrap();
        let text = read_truncated_utf8(&path, true).unwrap();
        assert!(text.starts_with("[truncated") && !has_line(&text, "INSTALLED_REBOOTING"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn removals_from_the_menu() {
        let uncpl = "CHOICE uncpl\nUNINSTALL cpl\nUNINSTALLED cpl\nUNINSTALL_EXIT cpl 0\nUNINSTALLED_REBOOTING\n";
        let unaa = "CHOICE unaa\nUNINSTALL aa\nUNINSTALLED aa\nUNINSTALL_EXIT aa 0\nUNINSTALLED_REBOOTING\n";
        let after = |on_cic: &str, rest: &str, time: u64| {
            let menu = menu_run(on_cic, rest);
            summary(&[("CPLINSTALL.TXT", CPL_MENU_OK, T1), ("AAINSTALL.TXT", AA_OK, T1), ("INSTALL.TXT", &menu, time)])
        };
        // With and without a set clock.
        for time in [T1, T2] {
            // One removed, the other one still there.
            let status = after(" has-cpl has-aa", uncpl, time);
            assert!(status.starts_with("CarPlay removed via") && status.contains(AA_INSTALLED), "{status}");
            let status = after(" has-cpl has-aa", unaa, time);
            assert!(status.starts_with(CP_INSTALLED) && status.contains("Android Auto removed"), "{status}");
            // Then the other one: the menu did not find the first any more.
            let status = after(" has-aa", unaa, time);
            assert!(status.starts_with("CarPlay was not installed on the CIC when"), "{status}");
            assert!(status.contains("Android Auto removed"), "{status}");
            let status = after(" has-cpl", uncpl, time);
            assert!(status.starts_with("CarPlay removed via"), "{status}");
            assert!(status.contains("Android Auto was not installed on the CIC when"), "{status}");
        }

        let failed = "CHOICE uncpl\nUNINSTALL cpl\nREMOVE_FAILED x\nUNINSTALL_FAILED PLUGIN NOT REMOVED\nUNINSTALL_EXIT cpl 86\nFAILED_REBOOTING (changes need the restart)\n";
        assert!(after(" has-cpl", failed, T2).starts_with("CarPlay was not fully removed via"));
        assert!(after(" has-cpl", "CHOICE uncpl\nUNINSTALL cpl\n", T2).starts_with("The CarPlay removal did not finish"));
        // "The CIC restarted" only if the menu got to the restart and wrote no failure after it.
        let no_restart = unaa.replace("UNINSTALLED_REBOOTING\n", "");
        for rest in [
            format!("{unaa}REBOOT_FAILED rc=255\nUP_TO_DATE_NO_REBOOT\n"),
            format!("{unaa}REBOOT_NO_HELPER\nUP_TO_DATE_NO_REBOOT\n"),
            format!("{no_restart}UP_TO_DATE_NO_REBOOT\n"),
            no_restart,
        ] {
            let status = after(" has-cpl has-aa", &rest, T2);
            assert!(status.contains("Android Auto removed. Restart the CIC by hand"), "{status}");
        }
        assert!(after(" has-aa", unaa, T2).contains("Android Auto removed. The CIC restarted."));
        // A run that ended before the menu looked at the CIC says nothing about it.
        let status = summary(&[("CPLINSTALL.TXT", CPL_MENU_OK, T1), ("INSTALL.TXT", "Install menu 2026.12.19\n", T2)]);
        assert!(status.starts_with("The reports on this stick do not show whether CarPlay"), "{status}");
    }

    #[test]
    fn later_report_wins_and_equal_times_prove_nothing() {
        let aa = |install: u64, removal: u64| {
            summary(&[("AAINSTALL.TXT", AA_OK, install), ("AAUNINSTALL.TXT", AA_REMOVED, removal)])
        };
        assert!(aa(T1, T2).starts_with("Android Auto removed"));
        assert!(aa(T2, T1).starts_with(AA_INSTALLED));
        assert!(aa(T1, T1).starts_with("The reports on this stick do not show whether Android Auto"));

        let standalone = "CarPlay installer 2026.12.15\nCPL_PLUGIN_INSTALLED\nINSTALLED_REBOOTING\n";
        let cpl = |install: u64, removal: u64| {
            summary(&[("CPLINSTALL.TXT", standalone, install), ("CPLRECOVERY.TXT", REC_REMOVED, removal)])
        };
        assert!(cpl(T1, T2).starts_with("CarPlay removed"));
        assert!(cpl(T2, T1).starts_with(CP_INSTALLED));
        assert!(cpl(T1, T1).starts_with("The reports on this stick do not show whether CarPlay"));

        // Installed without the menu after a removal with it.
        let menu = menu_run(" has-cpl", "CHOICE uncpl\nUNINSTALL cpl\nUNINSTALLED cpl\nUNINSTALL_EXIT cpl 0\n");
        let status = summary(&[("INSTALL.TXT", &menu, T1), ("CPLINSTALL.TXT", standalone, T2)]);
        assert!(status.starts_with(CP_INSTALLED), "{status}");
    }

    #[test]
    fn plugin_found_by_a_later_menu_run_outdates_a_removal() {
        // The menu was closed, or used for the other plugin.
        for rest in ["CHOICE cancel\nNOTHING_INSTALLED\n", "CHOICE unaa\nUNINSTALL aa\nUNINSTALLED aa\nUNINSTALL_EXIT aa 0\n"] {
            let status = |on_cic: &str, time: u64| {
                let menu = menu_run(on_cic, rest);
                summary(&[("CPLINSTALL.TXT", CPL_MENU_OK, T1), ("CPLRECOVERY.TXT", REC_REMOVED, T2), ("INSTALL.TXT", &menu, time)])
            };
            assert!(status(" has-cpl", T3).starts_with(CP_INSTALLED));
            assert!(status(" has-cpl", T2).starts_with("The reports on this stick do not show whether CarPlay"));
            assert!(status(" has-cpl", T1).starts_with("CarPlay removed. The CIC restarted"));
            assert!(status(" has-aa", T3).starts_with("CarPlay removed. The CIC restarted"));
        }
        let status = |on_cic: &str| {
            let menu = menu_run(on_cic, "CHOICE cancel\nNOTHING_INSTALLED\n");
            summary(&[("AAINSTALL.TXT", AA_OK, T1), ("AAUNINSTALL.TXT", AA_REMOVED, T2), ("INSTALL.TXT", &menu, T3)])
        };
        assert!(status(" has-cpl has-aa").contains(AA_INSTALLED));
        assert!(status(" has-cpl").contains("Android Auto removed"));
    }

    #[test]
    fn plugin_found_by_the_menu_counts_without_an_install_report() {
        const FOUND: &str = "was installed on the CIC when the CIC menu last ran.";
        let removals = [("CPLRECOVERY.TXT", REC_REMOVED, T1), ("AAUNINSTALL.TXT", AA_REMOVED, T1)];
        let status = |on_cic: &str, rest: &str, removals: &[(&str, &str, u64)]| {
            let menu = menu_run(on_cic, rest);
            summary(&[&[("INSTALL.TXT", menu.as_str(), T2)], removals].concat())
        };
        for removals in [&[][..], &removals[..]] {
            let both = status(" has-cpl has-aa", "CHOICE cancel\nNOTHING_INSTALLED\n", removals);
            assert_eq!(both, format!("CarPlay {FOUND}\nAndroid Auto {FOUND}"));
            // The choice was about the other plugin.
            let other = status(" has-cpl has-aa", "CHOICE unaa\nUNINSTALL aa\nUNINSTALLED aa\n", removals);
            assert!(other.starts_with(&format!("CarPlay {FOUND}\nAndroid Auto removed")), "{other}");
            let other = status(" has-cpl has-aa", "CHOICE uncpl\nUNINSTALL cpl\nUNINSTALLED cpl\n", removals);
            assert!(other.starts_with("CarPlay removed via") && other.ends_with(&format!("Android Auto {FOUND}")), "{other}");
        }
        // Not found, and nothing else says that it is there.
        let none = status("", "CHOICE cancel\nNOTHING_INSTALLED\n", &[]);
        assert!(none.starts_with("CIC install menu ran, but Install CarPlay was not completed"), "{none}");
        assert!(!none.contains("Android Auto"), "{none}");
    }

    #[test]
    fn android_auto_from_the_menu() {
        // Its installer restarts the CIC itself: nothing follows in INSTALL.TXT.
        let both = menu_run("", "CHOICE both\nCARPLAY_EXIT 0\n");
        let reports = [("INSTALL.TXT", both.as_str(), T1), ("CPLINSTALL.TXT", CPL_MENU_OK, T1), ("AAINSTALL.TXT", AA_OK, T1)];
        let status = summary(&reports);
        assert!(status.starts_with(CP_INSTALLED) && status.contains(AA_INSTALLED), "{status}");

        // A removal report of the same time: not known which came last.
        let mut with_removal = reports.to_vec();
        with_removal.push(("AAUNINSTALL.TXT", AA_REMOVED, T1));
        let status = summary(&with_removal);
        assert!(status.contains("do not show whether Android Auto"), "{status}");
        assert!(!status.contains("Android Auto removed"), "{status}");
        with_removal[0].2 = T2;
        with_removal[2].2 = T3;
        assert!(summary(&with_removal).contains(AA_INSTALLED));

        // Stopped before Android Auto's installer wrote its report.
        let aa = menu_run("", "CHOICE aa\n");
        assert!(summary(&[("INSTALL.TXT", &aa, T1)]).starts_with("The Android Auto installer did not finish"));
        for old in [("AAINSTALL.TXT", AA_OK, T1), ("AAUNINSTALL.TXT", AA_REMOVED, T1)] {
            let status = summary(&[("INSTALL.TXT", &aa, T2), old]);
            assert!(status.starts_with("The Android Auto installer did not finish"), "{status}");
        }

        // CarPlay's part failed, so Android Auto's turn never came.
        let failed = menu_run("", "CHOICE both\nCARPLAY_EXIT 86\nFAILED_REBOOTING (changes need the restart)\n");
        let status = summary(&[("INSTALL.TXT", &failed, T2), ("CPLINSTALL.TXT", CPL_STOPPED, T2)]);
        assert!(status.starts_with("CarPlay installation stopped"), "{status}");
        assert!(status.contains("The Android Auto installer did not finish"), "{status}");
    }

    #[test]
    fn android_auto_exit_code_tells_whose_report_it_is() {
        let unsupported = "AAPlugin installer 1.1.2\nDSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE\n";
        let no_restart = format!("{AA_OK}REBOOT_FAILED\nINSTALL_ERROR rc=90\n");
        for run in ["CHOICE aa\n", "CHOICE both\nCARPLAY_EXIT 0\n"] {
            let status = |exit: &str, aa: Option<&str>| {
                let menu = menu_run("", &format!("{run}ANDROID_AUTO_EXIT {exit}\n"));
                let mut reports = vec![("INSTALL.TXT", menu.as_str(), T2), ("CPLINSTALL.TXT", CPL_MENU_OK, T1)];
                reports.extend(aa.map(|aa| ("AAINSTALL.TXT", aa, T1)));
                summary(&reports).lines().last().unwrap().to_string()
            };
            // The installer could not write its report, or never started: this one is of an earlier run.
            for exit in ["80", "127"] {
                for aa in [unsupported, AA_OK, &no_restart] {
                    assert_eq!(status(exit, Some(aa)), AA_UNFINISHED, "{exit}");
                }
            }
            assert_eq!(status("83", Some(unsupported)), "Unsupported CIC DSP image for this AAPlugin release.");
            assert_eq!(status("82", Some(AA_OK)), AA_UNFINISHED);
            assert!(status("90", Some(&no_restart)).starts_with("Android Auto is installed, but the CIC did not restart."));
            assert!(status("0", Some(AA_OK)).starts_with(AA_INSTALLED));
            assert!(status("0", None).starts_with("The reports on this stick do not show whether Android Auto"));
        }
    }

    #[test]
    fn android_auto_needs_its_finish_line() {
        let aa = |text: &str| summary(&[("AAINSTALL.TXT", text, T1)]);
        let not_coded = "AAPlugin installer 1.1.3 (verified rollback v1)\nPLUGIN_INSTALLED\nREMOTE_HMI=nicht_aktiv\nRESULT CODE HU_CIC REMOTE_HMI=aktiv (NCS Expert / E-Sys / BimmerCode), then restart the CIC\n";
        assert!(aa(not_coded).starts_with("The Android Auto installer did not finish"));
        assert!(aa(&format!("{not_coded}INSTALLED_REBOOTING\n")).starts_with("Android Auto installed, but REMOTE_HMI"));
        assert!(aa(AA_OK.trim_end_matches("INSTALLED_REBOOTING\n")).starts_with("The Android Auto installer did not finish"));
        let failed = "AAPlugin installer 1.1.3 (verified rollback v1)\nWRITE_FAILED x\nROLLBACK_START\nROLLBACK_OK\nINSTALL_ERROR rc=82\n";
        assert!(aa(failed).contains("rolled back all changes"));
    }

    #[test]
    fn only_the_last_android_auto_rollback_counts() {
        let aa = |text: &str| summary(&[("AAINSTALL.TXT", text, T1)]);
        let earlier = "AAPlugin installer 1.1.3 (verified rollback v1)\nINTERRUPTED_INSTALL\nROLLBACK_START\nROLLBACK_OK\n";
        let this = format!("{earlier}WRITE_FAILED /mnt/hbdebug/aap/libcicaa.so\nROLLBACK_START\n");
        let failed = "Android Auto installation failed. The installer could not undo its changes.";
        for end in ["ROLLBACK_FAILED retry with USB\nINSTALL_ERROR rc=82\n", "ROLLBACK_FAILED retry with USB\n"] {
            let status = aa(&format!("{this}{end}"));
            assert!(status.starts_with(failed), "{status}");
        }
        // The rollback of the earlier run failed: this one stops there.
        let status = aa("AAPlugin installer 1.1.3 (verified rollback v1)\nINTERRUPTED_INSTALL\nROLLBACK_START\nROLLBACK_FAILED\nINSTALL_ERROR rc=88\n");
        assert!(status.starts_with(failed), "{status}");
        let status = aa(&format!("{earlier}DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE\nROLLBACK_START\nROLLBACK_FAILED retry with USB\nINSTALL_ERROR rc=83\n"));
        assert!(status.starts_with("Unsupported CIC DSP image") && status.contains("could not undo"), "{status}");
        // Cut off before this run's rollback had a result.
        let status = aa(&format!("{earlier}DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE\nROLLBACK_START\n"));
        assert_eq!(status, "Unsupported CIC DSP image for this AAPlugin release.");
        assert!(aa(&format!("{this}ROLLBACK_OK\nINSTALL_ERROR rc=82\n")).contains("rolled back all changes"));
        // Cut off before this run's rollback began, or stopped before it had changed anything.
        let status = aa(&format!("{earlier}DSP_PATCH_FAILED_UNKNOWN_DSP_IMAGE\n"));
        assert_eq!(status, "Unsupported CIC DSP image for this AAPlugin release.");
        for end in ["PLUGIN_WRITE_FAILED AAPlugin.so\n", "PAYLOAD_MISSING aadsp\nINSTALL_ERROR rc=81\n"] {
            let status = aa(&format!("{earlier}{end}"));
            assert_eq!(status, "Android Auto installation failed. Remake the stick and try again.", "{end}");
        }
    }

    #[test]
    fn android_auto_with_a_failed_restart_is_installed() {
        let text = format!("{AA_OK}REBOOT_FAILED\nINSTALL_ERROR rc=90\n");
        let status = summary(&[("AAINSTALL.TXT", &text, T1)]);
        assert!(status.starts_with("Android Auto is installed, but the CIC did not restart."), "{status}");
    }

    #[test]
    fn android_auto_errors_without_an_error_line() {
        let aa = |text: &str| summary(&[("AAINSTALL.TXT", &format!("AAPlugin installer 1.1.2\nSPLASH_STARTED\n{text}\n"), T1)]);
        for error in [
            "NO_HELPER",
            "HELPER_BAD",
            "NO_HDD_DIR",
            "CP_FAIL /mnt/hbdebug/aap/libcicaa.so",
            "VERIFY_FAIL /mnt/hbdebug/aap/libcicaa.so",
            "MV_FAIL /mnt/hbdebug/aap/libcicaa.so",
            "FINAL_FAIL /mnt/hbdebug/aap/libcicaa.so",
            "LEGACY_BACKUP_FAILED_NO_CHANGE",
            "REMOUNT_RW_FAIL_NO_CHANGE",
            "PLUGIN_WRITE_FAILED (old files left in place)",
        ] {
            assert_eq!(aa(error), "Android Auto installation failed. Remake the stick and try again.", "{error}");
        }
        // The copy for another HmiMain: the installer goes on without it.
        let status = aa("PLUGIN_INSTALLED\nCP_FAIL /mnt/hbuser/f30/ro/Plugins/AAP/AAPlugin.xml\nINSTALLED_REBOOTING");
        assert!(status.starts_with(AA_INSTALLED), "{status}");
    }

    #[test]
    fn android_auto_removal_without_a_restart() {
        let text = format!("{AA_REMOVED}NO_REBOOT_HELPER - restart the CIC by hand (hold the volume knob ~30 s)\n");
        let status = summary(&[("AAUNINSTALL.TXT", &text, T1)]);
        assert!(status.starts_with("Android Auto removed. Restart the CIC by hand"), "{status}");
        assert!(summary(&[("AAUNINSTALL.TXT", AA_REMOVED, T1)]).starts_with("Android Auto removed. The CIC restarted."));
    }

    #[test]
    fn file_limit_keeps_reports_and_privacy_note() {
        let base = temp_dir("limit");
        let usb = base.join("usb");
        for dir in ["CICVER", "CPLOGS/2/core", "CPLOGS/10/core", "AALOGS"] {
            fs::create_dir_all(usb.join(dir)).unwrap();
        }
        for i in 0..MAX_LOG_FILES + 6 {
            fs::write(usb.join(format!("A{i:03}.TXT")), "x").unwrap();
        }
        fs::write(usb.join("CICVER/fs0.img"), "x").unwrap();
        // Lower-case names, as Linux shows them on some sticks.
        fs::write(usb.join("cplinstall.txt"), CPL_STOPPED).unwrap();
        let logger = test_logger(&base);
        let report = read_cic_usb_logs(&usb, &logger).unwrap();
        assert!(report.status_summary.starts_with("CarPlay installation stopped"), "{}", report.status_summary);
        assert!(report.status_summary.contains("fs0.img"));
        assert_eq!(report.log_files.len(), MAX_LOG_FILES);

        // Logs: the text files, of numbered folders the newest one's.
        for file in ["2/slog.txt", "10/slog.txt", "10/cicaa.log.1", "10/carplay.h264", "10/core/ls.txt"] {
            fs::write(usb.join("CPLOGS").join(file), "x").unwrap();
        }
        let names: Vec<_> = log_dir_files(&usb.join("CPLOGS"), MAX_LOG_FILES).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["10/cicaa.log.1", "10/slog.txt"]);
        assert_eq!(log_dir_files(&usb.join("CPLOGS"), 1).len(), 1);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn root_folder_is_listed_to_a_limit_but_reports_are_always_found() {
        let base = temp_dir("root");
        for i in 0..20 {
            fs::write(base.join(format!("A{i:03}.TXT")), "x").unwrap();
        }
        assert_eq!(root_names(&base, 5).unwrap().len(), 5);
        fs::write(base.join("CPLINSTALL.TXT"), "x").unwrap();
        fs::write(base.join("aainstall.txt"), "x").unwrap();
        fs::create_dir(base.join("cicver")).unwrap();
        fs::create_dir(base.join("AADUMP")).unwrap();
        for limit in [0, 100] {
            let mut found: Vec<_> = root_names(&base, limit)
                .unwrap()
                .into_iter()
                .map(|n| n.to_string_lossy().to_ascii_uppercase())
                .filter(|n| !n.starts_with("A0"))
                .collect();
            found.sort();
            assert_eq!(found, ["AADUMP", "AAINSTALL.TXT", "CICVER", "CPLINSTALL.TXT"]);
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn log_folders_give_only_the_files_of_the_cic() {
        let base = temp_dir("log-dirs");
        let read = |dir: &str, files: &[&str]| -> Vec<String> {
            for file in files {
                let path = base.join(dir).join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "x").unwrap();
            }
            log_dir_files(&base.join(dir), MAX_LOG_FILES).into_iter().map(|(n, _)| n).collect()
        };
        assert_eq!(read("CPLOGS", &["0/slog.txt", "00/slog.txt"]).len(), 1);
        // Someone else's files next to the two folders of the CIC menu.
        let foreign = ["setup.log", "readme.txt", "7/setup.log", "cpl/plugin.log", "aa/cicaa.log", "aa/x/y.log"];
        assert_eq!(read("Uninstall", &foreign), ["aa/cicaa.log", "cpl/plugin.log"]);
        let names = ["VERSIONS.TXT", "aadsp.log", "cicaa.log.1", "cicaa.log.12", "plugin.log.old"];
        let others = ["a.logic", "b.log.gz", "d.log.1.zip", "e.logs.bin", "f.log.old2"];
        assert!(names.iter().all(|n| is_text_log(n)) && !others.iter().any(|n| is_text_log(n)));
        // Not on the disk: Windows drops the dot at the end of a file name.
        assert!(!is_text_log("c.log."));
        assert_eq!(read("AALOGS", &[&names[..], &others[..]].concat()), names);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn lower_case_reports_keep_their_times() {
        let status = summary(&[("aauninstall.txt", AA_REMOVED, T1), ("aainstall.txt", AA_OK, T2)]);
        assert!(status.starts_with(AA_INSTALLED), "{status}");
    }

    #[cfg(unix)]
    #[test]
    fn linked_reports_are_not_read() {
        let base = temp_dir("links");
        let usb = base.join("usb");
        fs::create_dir_all(&usb).unwrap();
        fs::create_dir_all(base.join("elsewhere")).unwrap();
        fs::write(base.join("elsewhere/slog.txt"), "x").unwrap();
        std::os::unix::fs::symlink(base.join("elsewhere"), usb.join("CPLOGS")).unwrap();
        std::os::unix::fs::symlink(base.join("elsewhere/slog.txt"), usb.join("CPLINSTALL.TXT")).unwrap();
        assert!(read_cic_usb_logs(&usb, &test_logger(&base)).unwrap().log_files.is_empty());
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
            AA_OK,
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
