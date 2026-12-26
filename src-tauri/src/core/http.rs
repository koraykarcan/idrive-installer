use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

const MAX_DOWNLOAD_RETRIES: u32 = 2;

pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!(
            "idrive-installer/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/koraykarcan/idrive-installer)"
        ))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn retry_backoff(attempt: u32) -> Duration {
    let base_ms = 500u64.saturating_mul(1u64 << attempt.min(4));
    let jitter_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::from(d.subsec_nanos() % 250))
        .unwrap_or(0);
    Duration::from_millis(base_ms + jitter_ms)
}

fn part_path_for(dest_path: &Path) -> PathBuf {
    let mut tmp_name = dest_path.as_os_str().to_os_string();
    tmp_name.push(".part");
    PathBuf::from(tmp_name)
}

/// Downloads a URL to `dest_path` using a shared `reqwest::Client`, streaming chunks to a `.part`
/// file while computing SHA-256 incrementally. Retries transient 5xx/429/network errors up to 2 times.
/// If `dest_path` already exists and matches `expected_sha256` (or no digest was given), reuses cache.
pub async fn download_verified_with_client(
    client: &reqwest::Client,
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

    if tokio::fs::metadata(dest_path)
        .await
        .map(|m| m.is_file())
        .unwrap_or(false)
    {
        let dest_owned = dest_path.to_path_buf();
        let local_hash = tokio::task::spawn_blocking(move || sha256_file(&dest_owned))
            .await
            .map_err(|e| format!("SHA-256 verification task failed: {e}"))??;
        match &expected {
            Some(want) if &local_hash == want => {
                return Ok((dest_path.to_path_buf(), local_hash, true));
            }
            Some(_) => {
                let _ = tokio::fs::remove_file(dest_path).await;
            }
            None => {
                return Ok((dest_path.to_path_buf(), local_hash, true));
            }
        }
    }

    if let Some(parent) = dest_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Cannot create cache dir {}: {e}", parent.display()))?;
    }

    let tmp = part_path_for(dest_path);
    let mut attempt = 0u32;

    loop {
        let send_res = client.get(url).send().await;
        let mut resp = match send_res {
            Ok(r) => {
                let status = r.status();
                if status.is_success() {
                    r
                } else if (status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS)
                    && attempt < MAX_DOWNLOAD_RETRIES
                {
                    tokio::time::sleep(retry_backoff(attempt)).await;
                    attempt += 1;
                    continue;
                } else {
                    return Err(format!("HTTP {} while downloading {url}", status));
                }
            }
            Err(e) => {
                if attempt < MAX_DOWNLOAD_RETRIES {
                    tokio::time::sleep(retry_backoff(attempt)).await;
                    attempt += 1;
                    continue;
                }
                return Err(format!("Download failed for {url}: {e}"));
            }
        };

        let mut file = tokio::fs::File::create(&tmp)
            .await
            .map_err(|e| format!("Cannot create {}: {e}", tmp.display()))?;
        let mut hasher = Sha256::new();
        let mut stream_err: Option<String> = None;

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    hasher.update(&chunk);
                    if let Err(e) = file.write_all(&chunk).await {
                        drop(file);
                        let _ = tokio::fs::remove_file(&tmp).await;
                        return Err(format!("Cannot write {}: {e}", tmp.display()));
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    stream_err = Some(format!("Failed reading response body from {url}: {e}"));
                    break;
                }
            }
        }

        if let Some(err) = stream_err {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            if attempt < MAX_DOWNLOAD_RETRIES {
                tokio::time::sleep(retry_backoff(attempt)).await;
                attempt += 1;
                continue;
            }
            return Err(err);
        }

        if let Err(e) = file.flush().await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(format!("Cannot flush {}: {e}", tmp.display()));
        }
        drop(file);

        let actual_hash = hex::encode(hasher.finalize());
        if let Some(want) = &expected {
            if &actual_hash != want {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(format!(
                    "SHA-256 mismatch for {url}: expected {want}, got {actual_hash}. Download refused."
                ));
            }
        }

        if let Err(e) = tokio::fs::rename(&tmp, dest_path).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(format!("Cannot finalize {}: {e}", dest_path.display()));
        }

        return Ok((dest_path.to_path_buf(), actual_hash, false));
    }
}

/// Downloads a URL to `dest_path` (using an atomic `.part` file), verifying `expected_sha256` if provided.
/// If `dest_path` already exists and matches `expected_sha256` (or no digest was given and offline), reuses cache.
pub async fn download_verified(
    url: &str,
    dest_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<(PathBuf, String, bool), String> {
    let client = build_http_client()?;
    download_verified_with_client(&client, url, dest_path, expected_sha256).await
}
