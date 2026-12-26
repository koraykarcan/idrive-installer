use flate2::read::GzDecoder;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::{Component, Path, PathBuf};

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub path: String,
    pub data: Vec<u8>,
}

/// Validates that a relative path inside an archive cannot escape the extraction directory.
pub fn sanitize_archive_path(raw: &str) -> Result<String, String> {
    let cleaned = raw.replace('\\', "/");
    let trimmed = cleaned.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return Err(format!("Refused unsafe archive path: {raw}"));
    }
    let p = Path::new(trimmed);
    let mut parts = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.contains('\0') || s.contains(':') {
                    return Err(format!("Refused unsafe character in archive path: {raw}"));
                }
                parts.push(s.into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Refused path traversal in archive: {raw}"));
            }
        }
    }
    if parts.is_empty() {
        return Err(format!("Refused empty archive path: {raw}"));
    }
    Ok(parts.join("/"))
}

fn extract_zip_reader<R: Read + Seek>(reader: R) -> Result<Vec<ArchiveEntry>, String> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| format!("Invalid ZIP archive: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!("ZIP archive has too many entries ({})", archive.len()));
    }
    let mut total: u64 = 0;
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("ZIP entry error: {e}"))?;
        if file.is_dir() {
            continue;
        }
        let raw_name = file
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?
            .into_owned();
        if file.is_symlink() {
            return Err(format!("Refused symlink entry in ZIP archive: {raw_name}"));
        }
        let path = sanitize_archive_path(&raw_name)?;
        let mut buf = Vec::new();
        let mut limited = (&mut file).take(MAX_ARCHIVE_BYTES.saturating_sub(total) + 1);
        limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("ZIP read error on {path}: {e}"))?;
        total = total.saturating_add(buf.len() as u64);
        if total > MAX_ARCHIVE_BYTES {
            return Err("Archive exceeds 512 MB safety limit".into());
        }
        out.push(ArchiveEntry { path, data: buf });
    }
    Ok(out)
}

pub fn extract_zip_bytes(bytes: &[u8]) -> Result<Vec<ArchiveEntry>, String> {
    extract_zip_reader(Cursor::new(bytes))
}

pub fn extract_tar_reader<R: Read>(reader: R) -> Result<Vec<ArchiveEntry>, String> {
    let mut archive = tar::Archive::new(reader);
    let mut total: u64 = 0;
    let mut out = Vec::new();
    let entries = archive.entries().map_err(|e| format!("Invalid TAR archive: {e}"))?;
    for item in entries {
        let mut entry = item.map_err(|e| format!("TAR entry error: {e}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        if out.len() >= MAX_ENTRIES {
            return Err("TAR archive exceeds maximum file count".into());
        }
        let raw_path = entry
            .path()
            .map_err(|e| format!("TAR path error: {e}"))?
            .to_string_lossy()
            .into_owned();
        let path = sanitize_archive_path(&raw_path)?;
        let mut buf = Vec::new();
        let mut limited = (&mut entry).take(MAX_ARCHIVE_BYTES.saturating_sub(total) + 1);
        limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("TAR read error on {path}: {e}"))?;
        total = total.saturating_add(buf.len() as u64);
        if total > MAX_ARCHIVE_BYTES {
            return Err("Archive exceeds 512 MB safety limit".into());
        }
        out.push(ArchiveEntry { path, data: buf });
    }
    Ok(out)
}

pub fn extract_archive_by_name(filename: &str, bytes: &[u8]) -> Result<Vec<ArchiveEntry>, String> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".zip") || lower.ends_with(".nbtpkg") {
        extract_zip_bytes(bytes)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let dec = GzDecoder::new(Cursor::new(bytes));
        extract_tar_reader(dec)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        let dec = lzma_rust2::XzReader::new(Cursor::new(bytes), false);
        extract_tar_reader(dec)
    } else if lower.ends_with(".tar") {
        extract_tar_reader(Cursor::new(bytes))
    } else {
        Err(format!("Unsupported archive format: {filename}"))
    }
}

/// Streams an archive directly from disk via `BufReader<File>` without reading the entire
/// compressed archive into memory first.
pub fn extract_archive_from_path(path: &Path) -> Result<Vec<ArchiveEntry>, String> {
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = filename.to_ascii_lowercase();
    let file =
        File::open(path).map_err(|e| format!("Cannot open archive {}: {e}", path.display()))?;
    let reader = BufReader::new(file);

    if lower.ends_with(".zip") || lower.ends_with(".nbtpkg") {
        extract_zip_reader(reader)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let dec = GzDecoder::new(reader);
        extract_tar_reader(dec)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        let dec = lzma_rust2::XzReader::new(reader, false);
        extract_tar_reader(dec)
    } else if lower.ends_with(".tar") {
        extract_tar_reader(reader)
    } else {
        Err(format!("Unsupported archive format: {filename}"))
    }
}

pub fn write_entries_to_dir(entries: &[ArchiveEntry], dest: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("Cannot create {}: {e}", dest.display()))?;
    let dest_canon = std::fs::canonicalize(dest)
        .map_err(|e| format!("Cannot canonicalize {}: {e}", dest.display()))?;
    let mut written = Vec::with_capacity(entries.len());
    for e in entries {
        let safe = sanitize_archive_path(&e.path)?;
        let full = dest_canon.join(&safe);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Cannot create {}: {err}", parent.display()))?;
            let parent_canon = std::fs::canonicalize(parent)
                .map_err(|err| format!("Cannot canonicalize {}: {err}", parent.display()))?;
            if !parent_canon.starts_with(&dest_canon) {
                return Err(format!("Refused path escape outside {}: {}", dest_canon.display(), safe));
            }
        }
        if let Ok(meta) = std::fs::symlink_metadata(&full) {
            if meta.file_type().is_symlink() {
                return Err(format!("Refused writing through symlink: {}", full.display()));
            }
        }
        std::fs::write(&full, &e.data)
            .map_err(|err| format!("Cannot write {}: {err}", full.display()))?;
        written.push(full);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_paths() {
        assert!(sanitize_archive_path("../evil.sh").is_err());
        assert!(sanitize_archive_path("a/../../etc/passwd").is_err());
        assert!(sanitize_archive_path("/etc/passwd").is_err());
        assert!(sanitize_archive_path("\\Windows\\System32\\cmd.exe").is_err());
        assert_eq!(sanitize_archive_path("./folder/file.so").unwrap(), "folder/file.so");
    }
}
