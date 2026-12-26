use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbDrive {
    pub id: String,
    pub label: String,
    pub mount_point: String,
    pub filesystem: String,
    pub size_bytes: u64,
    pub is_fat32: bool,
}

/// Safely writes `data` to `dest` via an atomic `<dest>.part` file with symlink checks on both
/// paths, `sync_all()`, atomic rename, and full read-back byte verification.
pub fn write_verified_file(dest: &Path, data: &[u8]) -> Result<(), String> {
    let mut tmp_name = dest.as_os_str().to_os_string();
    tmp_name.push(".part");
    let tmp = PathBuf::from(tmp_name);

    if let Ok(meta) = std::fs::symlink_metadata(&tmp) {
        if meta.file_type().is_symlink() {
            return Err(format!("Refused writing through symlink: {}", tmp.display()));
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(dest) {
        if meta.file_type().is_symlink() {
            return Err(format!("Refused writing through symlink: {}", dest.display()));
        }
    }

    let write_res = (|| -> Result<(), String> {
        let mut f = std::fs::File::create(&tmp)
            .map_err(|e| format!("Cannot create {}: {e}", tmp.display()))?;
        f.write_all(data)
            .map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("Cannot sync {}: {e}", tmp.display()))?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Cannot finalize {}: {e}", dest.display()));
    }

    let readback = std::fs::read(dest)
        .map_err(|e| format!("Cannot read back {} for verification: {e}", dest.display()))?;
    if readback != data {
        return Err(format!(
            "Read-back verification failed for {}: expected {} bytes, got {} bytes",
            dest.display(),
            data.len(),
            readback.len()
        ));
    }

    Ok(())
}

pub fn list_removable_drives() -> Result<Vec<UsbDrive>, String> {
    #[cfg(target_os = "macos")]
    {
        list_macos_drives()
    }
    #[cfg(target_os = "linux")]
    {
        list_linux_drives()
    }
    #[cfg(target_os = "windows")]
    {
        list_windows_drives()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Ok(Vec::new())
    }
}

pub fn eject_drive(mount_or_id: &str) -> Result<String, String> {
    let drives = list_removable_drives()?;
    let matched = drives
        .iter()
        .find(|d| d.id == mount_or_id || d.mount_point == mount_or_id)
        .ok_or_else(|| {
            format!("Refused to eject '{mount_or_id}': not a currently mounted removable USB drive.")
        })?;

    #[cfg(target_os = "macos")]
    {
        if !matched.id.starts_with("/dev/disk") {
            return Err(format!("Refused unexpected macOS device id: {}", matched.id));
        }
        let out = Command::new("diskutil")
            .args(["eject", &matched.id])
            .output()
            .map_err(|e| format!("diskutil eject failed: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
    #[cfg(target_os = "linux")]
    {
        if !matched.id.starts_with("/dev/") {
            return Err(format!("Refused unexpected Linux device id: {}", matched.id));
        }
        let out = Command::new("udisksctl")
            .args(["unmount", "-b", &matched.id])
            .output()
            .map_err(|e| format!("udisksctl unmount failed: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let drive = matched.id.trim_end_matches('\\');
        let bytes = drive.as_bytes();
        if bytes.len() != 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
            return Err(format!("Refused invalid Windows drive letter: {drive}"));
        }
        let script = "(New-Object -ComObject Shell.Application).Namespace(17).ParseName($env:TARGET_DRIVE).InvokeVerb('Eject')";
        let out = Command::new("powershell")
            .env("TARGET_DRIVE", drive)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
            .map_err(|e| format!("PowerShell eject failed: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(format!("Ejected {drive}"))
    }
}

/// Validates that `mount_path` corresponds to a currently mounted removable USB drive.
pub fn validate_removable_mount(mount_path: &Path) -> Result<UsbDrive, String> {
    let canon = std::fs::canonicalize(mount_path)
        .map_err(|e| format!("USB mount path {} is not accessible: {e}", mount_path.display()))?;
    let drives = list_removable_drives()?;
    for d in drives {
        if let Ok(d_canon) = std::fs::canonicalize(&d.mount_point) {
            if d_canon == canon {
                return Ok(d);
            }
        }
    }
    Err(format!(
        "Refused path {}: not a currently mounted removable USB drive.",
        mount_path.display()
    ))
}

#[cfg(target_os = "macos")]
fn query_macos_drive_info(id: String) -> Option<UsbDrive> {
    let info = Command::new("diskutil").args(["info", &id]).output().ok()?;
    let info_txt = String::from_utf8_lossy(&info.stdout);
    let mut mount = String::new();
    let mut label = String::new();
    let mut fs = String::new();
    let mut size_bytes = 0u64;
    for line in info_txt.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            match k {
                "Mount Point" => mount = v.to_string(),
                "Volume Name" => label = v.to_string(),
                "Type (Bundle)" | "File System Personality" if fs.is_empty() => fs = v.to_string(),
                "Disk Size" | "Volume Total Space" => {
                    if let Some(start) = v.find('(') {
                        if let Some(end) = v[start + 1..].find(" Bytes") {
                            if let Ok(n) = v[start + 1..start + 1 + end].trim().parse::<u64>() {
                                size_bytes = n;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if mount.is_empty() || !PathBuf::from(&mount).is_dir() {
        return None;
    }
    let fs_lower = fs.to_ascii_lowercase();
    let is_fat32 = fs_lower.contains("fat32") || fs_lower.contains("msdos");
    Some(UsbDrive {
        id: format!("/dev/{id}"),
        label: if label.is_empty() { id } else { label },
        mount_point: mount,
        filesystem: fs,
        size_bytes,
        is_fat32,
    })
}

#[cfg(target_os = "macos")]
fn list_macos_drives() -> Result<Vec<UsbDrive>, String> {
    let out = Command::new("diskutil")
        .args(["list", "external"])
        .output()
        .map_err(|e| format!("Failed to run diskutil: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut disk_ids = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(last) = trimmed.split_whitespace().last() {
            if last.starts_with("disk") && last.contains('s') {
                disk_ids.push(last.to_string());
            }
        }
    }

    let drives = std::thread::scope(|s| {
        let handles: Vec<_> = disk_ids
            .into_iter()
            .map(|id| s.spawn(move || query_macos_drive_info(id)))
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .collect()
    });
    Ok(drives)
}

#[cfg(target_os = "linux")]
fn list_linux_drives() -> Result<Vec<UsbDrive>, String> {
    let out = Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,RM,FSTYPE,MOUNTPOINT,LABEL,SIZE"])
        .output()
        .map_err(|e| format!("Failed to run lsblk: {e}"))?;
    let val: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("Failed to parse lsblk JSON: {e}"))?;
    let mut drives = Vec::new();
    fn collect(nodes: &[serde_json::Value], parent_rm: bool, out: &mut Vec<UsbDrive>) {
        for n in nodes {
            let rm = n["rm"].as_bool().unwrap_or(false) || n["rm"].as_u64() == Some(1) || parent_rm;
            if let Some(mp) = n["mountpoint"].as_str().filter(|s| !s.is_empty() && *s != "/" && *s != "/boot") {
                if rm {
                    let name = n["name"].as_str().unwrap_or_default();
                    let fs = n["fstype"].as_str().unwrap_or_default().to_string();
                    let label = n["label"].as_str().unwrap_or(name).to_string();
                    let size_bytes = n["size"].as_u64().unwrap_or(0);
                    let is_fat32 = fs.eq_ignore_ascii_case("vfat") || fs.eq_ignore_ascii_case("fat32");
                    out.push(UsbDrive {
                        id: format!("/dev/{name}"),
                        label,
                        mount_point: mp.to_string(),
                        filesystem: fs,
                        size_bytes,
                        is_fat32,
                    });
                }
            }
            if let Some(children) = n["children"].as_array() {
                collect(children, rm, out);
            }
        }
    }
    if let Some(arr) = val["blockdevices"].as_array() {
        collect(arr, false, &mut drives);
    }
    Ok(drives)
}

#[cfg(target_os = "windows")]
fn list_windows_drives() -> Result<Vec<UsbDrive>, String> {
    let script = "Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=2' | Select-Object DeviceID,VolumeName,FileSystem,Size | ConvertTo-Json -Compress";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| format!("Failed to query removable drives: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let val: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("Invalid drive JSON: {e}"))?;
    let items = if let Some(arr) = val.as_array() {
        arr.clone()
    } else {
        vec![val]
    };
    let mut drives = Vec::new();
    for item in items {
        let Some(dev) = item["DeviceID"].as_str() else { continue };
        let fs = item["FileSystem"].as_str().unwrap_or_default().to_string();
        let label = item["VolumeName"].as_str().unwrap_or(dev).to_string();
        let size_bytes = item["Size"].as_u64().unwrap_or(0);
        let is_fat32 = fs.eq_ignore_ascii_case("FAT32");
        drives.push(UsbDrive {
            id: dev.to_string(),
            label,
            mount_point: format!("{dev}\\"),
            filesystem: fs,
            size_bytes,
            is_fat32,
        });
    }
    Ok(drives)
}
