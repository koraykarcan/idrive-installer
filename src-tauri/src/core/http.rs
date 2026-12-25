use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("idrive-installer/0.1.0 (https://github.com/koraykarcan/idrive-installer)")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    Ok(sha256_hex(&data))
}

/// Downloads a URL to `dest_path` (using an atomic `.part` file), verifying `expected_sha256` if provided.
/// If `dest_path` already exists and matches `expected_sha256` (or no digest was given and offline), reuses cache.
pub async fn download_verified(
    url: &str,
    dest_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<(PathBuf, String, bool), String> {
    let expected = match expected_sha256 {
        Some(raw) => {
            let cleaned = raw.trim().trim_start_matches("sha256:").to_ascii_lowercase();
            if cleaned.len() != 64 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("Malformed expected SHA-256 digest: '{raw}'"));
            }
            Some(cleaned)
        }
        None => None,
    };

    if dest_path.is_file() {
        let local_hash = sha256_file(dest_path)?;
        match &expected {
            Some(want) if &local_hash == want => {
                return Ok((dest_path.to_path_buf(), local_hash, true));
            }
            Some(_) => {
                let _ = fs::remove_file(dest_path);
            }
            None => {
                return Ok((dest_path.to_path_buf(), local_hash, true));
            }
        }
    }

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create cache dir {}: {e}", parent.display()))?;
    }

    let client = build_http_client()?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download failed for {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} while downloading {url}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading response body from {url}: {e}"))?;
    let actual_hash = sha256_hex(&bytes);

    if let Some(want) = &expected {
        if &actual_hash != want {
            return Err(format!(
                "SHA-256 mismatch for {url}: expected {want}, got {actual_hash}. Download refused."
            ));
        }
    }

    let tmp = dest_path.with_extension("part");
    fs::write(&tmp, &bytes).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, dest_path)
        .map_err(|e| format!("Cannot finalize {}: {e}", dest_path.display()))?;

    Ok((dest_path.to_path_buf(), actual_hash, false))
}
