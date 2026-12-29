use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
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

/// A file that a download may write. One caller at a time has it: a download before the installation and the
/// one of the installation itself would write the same `.part` file. Whoever waits here finds the file complete
/// afterwards, and does not download it again.
pub struct Target {
    path: PathBuf,
    _alone: tokio::sync::OwnedMutexGuard<()>,
}

impl Target {
    pub async fn alone(path: &Path) -> Self {
        static TARGETS: Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());
        let lock = TARGETS.lock().unwrap_or_else(PoisonError::into_inner).entry(path.to_path_buf()).or_default().clone();
        Self { path: path.to_path_buf(), _alone: lock.lock_owned().await }
    }
}

/// The unfinished file of a download. It goes away with this value, also when nobody waits for the download any
/// more. After the rename there is none.
struct PartFile(PathBuf);

impl Drop for PartFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Downloads a URL to `dest_path`, when no other download writes there: see `download_to`.
pub async fn download_verified_with_client(
    client: &reqwest::Client,
    url: &str,
    dest_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<(PathBuf, String, bool), String> {
    download_to(client, url, &Target::alone(dest_path).await, expected_sha256).await
}

/// Downloads a URL to `target` using a shared `reqwest::Client`, streaming chunks to a `.part`
/// file while computing SHA-256 incrementally. Retries transient 5xx/429/network errors up to 2 times.
/// If the file already exists and matches `expected_sha256` (or no digest was given), reuses cache.
pub async fn download_to(
    client: &reqwest::Client,
    url: &str,
    target: &Target,
    expected_sha256: Option<&str>,
) -> Result<(PathBuf, String, bool), String> {
    let dest_path = target.path.as_path();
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

    let part = PartFile(part_path_for(dest_path));
    let tmp = &part.0;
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

        let mut file = tokio::fs::File::create(tmp)
            .await
            .map_err(|e| format!("Cannot create {}: {e}", tmp.display()))?;
        let mut hasher = Sha256::new();
        let mut stream_err: Option<String> = None;

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    hasher.update(&chunk);
                    if let Err(e) = file.write_all(&chunk).await {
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
            if attempt < MAX_DOWNLOAD_RETRIES {
                tokio::time::sleep(retry_backoff(attempt)).await;
                attempt += 1;
                continue;
            }
            return Err(err);
        }

        if let Err(e) = file.flush().await {
            return Err(format!("Cannot flush {}: {e}", tmp.display()));
        }
        drop(file);

        let actual_hash = hex::encode(hasher.finalize());
        if let Some(want) = &expected {
            if &actual_hash != want {
                return Err(format!(
                    "SHA-256 mismatch for {url}: expected {want}, got {actual_hash}. Download refused."
                ));
            }
        }

        if let Err(e) = tokio::fs::rename(tmp, dest_path).await {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A server on this computer that sends `body` in small parts, `pause` after each. Returns its address and
    /// how often it was asked.
    fn slow_server(body: Vec<u8>, pause: Duration) -> (String, Arc<AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/package.zip", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for link in listener.incoming() {
                let (mut link, body) = (link.unwrap(), body.clone());
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let _ = link.read(&mut [0; 4096]);
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = link.write_all(head.as_bytes());
                    for part in body.chunks(1 + body.len() / 10) {
                        if link.write_all(part).is_err() {
                            break;
                        }
                        std::thread::sleep(pause);
                    }
                });
            }
        });
        (url, asked)
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("idrive-http-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect()
    }

    fn run<T>(test: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(test)
    }

    /// The download before the installation still runs when the installation asks for the same file.
    #[test]
    fn two_downloads_of_the_same_file_do_not_disturb_each_other() {
        let body: Vec<u8> = (0..300_000).map(|n| (n % 251) as u8).collect();
        let (url, asked) = slow_server(body.clone(), Duration::from_millis(30));
        let dir = folder("twice");
        let dest = dir.join("package.zip");
        let want = sha256_hex(&body);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        run(async {
            let get = |wait: u64| {
                let (client, url, dest, want) = (&client, &url, &dest, &want);
                async move {
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    let got = download_verified_with_client(client, url, dest, Some(want)).await?;
                    // What was called verified is what is there.
                    assert_eq!(&sha256_file(&got.0)?, want);
                    Ok::<_, String>(got.2)
                }
            };
            let (first, second) = tokio::join!(get(0), get(100));
            assert_eq!((first, second), (Ok(false), Ok(true)));
        });
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(names(&dir), ["package.zip"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_that_ends_early_leaves_nothing_behind() {
        let (url, _) = slow_server(vec![7; 100_000], Duration::from_millis(100));
        let dir = folder("early");
        let dest = dir.join("package.zip");
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        run(async {
            // Nobody waits for it any more.
            let download = download_verified_with_client(&client, &url, &dest, None);
            assert!(tokio::time::timeout(Duration::from_millis(400), download).await.is_err());
            assert_eq!(names(&dir), [""; 0]);
            // The wrong file.
            let error = download_verified_with_client(&client, &url, &dest, Some(&"0".repeat(64))).await.unwrap_err();
            assert!(error.starts_with("SHA-256 mismatch"), "{error}");
            assert_eq!(names(&dir), [""; 0]);
            // Both have let go of the file.
            assert!(download_verified_with_client(&client, &url, &dest, None).await.is_ok());
        });
        let _ = fs::remove_dir_all(&dir);
    }
}
