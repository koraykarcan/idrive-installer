pub mod catalog;

use crate::core::http::{build_http_client, download_to, sha256_file, Target};
use catalog::{find_package, PackageCatalogItem};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Long enough for the known problems that projects list below their news.
const MAX_NOTES_CHARS: usize = 8000;

const RELEASE_CACHE_TTL: Duration = Duration::from_secs(300);

/// This app's own repository.
pub const APP_REPO: &str = "koraykarcan/idrive-installer";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseChannel {
    Stable,
    Beta,
    Prerelease,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub package_id: String,
    pub repo: String,
    pub tag_name: String,
    pub name: String,
    pub published_at: String,
    pub channel: ReleaseChannel,
    pub html_url: String,
    pub notes: String,
    pub asset: ReleaseAssetInfo,
    /// Separate removal package of this release, when upstream ships one.
    #[serde(default)]
    pub uninstall_asset: Option<ReleaseAssetInfo>,
    pub cached_locally: bool,
    pub cached_path: Option<String>,
    /// The release most people should install; the app preselects it.
    #[serde(default)]
    pub recommended: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhRelease {
    pub tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
    pub prerelease: bool,
    pub draft: bool,
    html_url: String,
    body: Option<String>,
    pub assets: Vec<GhAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    size: u64,
    pub digest: Option<String>,
}

#[derive(Clone)]
struct CachedRepoReleases {
    etag: Option<String>,
    fetched_at: Instant,
    releases: Vec<GhRelease>,
}

#[derive(Clone, Default)]
pub struct ReleaseCache {
    inner: Arc<RwLock<HashMap<String, CachedRepoReleases>>>,
}

/// The project's own mark on GitHub decides what a pre-release is. A name such as "1.8 beta" without that mark
/// is an ordinary release with a badge. `prerelease`: `None` if the mark is not known, as without internet.
pub fn classify_channel(tag: &str, name: &str, prerelease: Option<bool>) -> ReleaseChannel {
    let t = tag.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    if prerelease == Some(true) {
        ReleaseChannel::Prerelease
    } else if t.contains("beta") || n.contains("beta") {
        ReleaseChannel::Beta
    } else if t.contains("alpha")
        || t.contains("-rc")
        || t.contains(".rc")
        || t.contains("pre")
        || t.contains("dev")
    {
        if prerelease.is_some() { ReleaseChannel::Beta } else { ReleaseChannel::Prerelease }
    } else {
        ReleaseChannel::Stable
    }
}

fn is_uninstall_asset(pkg: &PackageCatalogItem, name: &str) -> bool {
    pkg.uninstall_asset_hint
        .is_some_and(|h| name.to_ascii_lowercase().contains(h))
}

impl From<&GhAsset> for ReleaseAssetInfo {
    fn from(a: &GhAsset) -> Self {
        Self {
            name: a.name.clone(),
            download_url: a.browser_download_url.clone(),
            size: a.size,
            sha256: a
                .digest
                .as_deref()
                .map(|d| d.trim().trim_start_matches("sha256:").to_ascii_lowercase())
                .filter(|s| s.len() == 64),
        }
    }
}

fn pick_best_asset<'a>(pkg: &PackageCatalogItem, assets: &'a [GhAsset]) -> Option<&'a GhAsset> {
    let mut best: Option<(i32, &GhAsset)> = None;
    for a in assets {
        let lower = a.name.to_ascii_lowercase();
        if is_uninstall_asset(pkg, &a.name) || pkg.asset_exclude_hints.iter().any(|h| lower.contains(h)) {
            continue;
        }
        if !pkg.asset_extensions.iter().any(|ext| lower.ends_with(ext)) {
            continue;
        }
        let mut score = 10i32;
        for hint in pkg.asset_include_hints {
            if lower.contains(hint) {
                score += 10;
            }
        }
        if lower.ends_with(".tar") || lower.ends_with(".tar.gz") || lower.ends_with(".zip") {
            score += 2;
        }
        if best.map(|(s, _)| score > s).unwrap_or(true) {
            best = Some((score, a));
        }
    }
    best.map(|(_, a)| a)
}

pub fn cache_path_for(
    cache_root: &Path,
    package_id: &str,
    tag: &str,
    asset_name: &str,
) -> Result<PathBuf, String> {
    let pkg = find_package(package_id)
        .ok_or_else(|| format!("Refused unknown package_id for cache: {package_id}"))?;
    let sanitize_seg = |raw: &str, label: &str| -> Result<String, String> {
        let s: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if s.is_empty() || s == "." || s == ".." || s.contains("..") {
            return Err(format!("Refused unsafe {label} segment: '{raw}'"));
        }
        Ok(s)
    };
    let safe_tag = sanitize_seg(tag, "tag")?;
    let safe_name = sanitize_seg(asset_name, "asset name")?;
    Ok(cache_root.join(pkg.id).join(safe_tag).join(safe_name))
}

/// Where the digest is kept that the project published for a downloaded file: in a folder next to it, so that
/// it goes together with the folder of the release and no list of packages, also of an older version of this
/// app, takes it for a package.
///
/// It finds a file that was damaged on this computer after the download. It does not protect against somebody
/// who can write to the cache: they can change both files. With internet the digest comes from GitHub instead.
fn digest_path(package: &Path) -> Option<PathBuf> {
    Some(package.parent()?.join(".digests").join(package.file_name()?))
}

/// The stored digest. `None` for files from versions of this app that kept none, or if it cannot be read.
fn stored_digest(package: &Path) -> Option<String> {
    let text = fs::read_to_string(digest_path(package)?).ok()?;
    let digest = text.trim().to_ascii_lowercase();
    (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())).then_some(digest)
}

/// Keeps `digest` for the file. Without one, or on an error, none stays: then the file counts as not verified.
fn store_digest(package: &Path, digest: Option<&str>) {
    let Some(path) = digest_path(package) else { return };
    let written = digest.is_some_and(|digest| {
        path.parent().is_some_and(|dir| fs::create_dir_all(dir).is_ok()) && fs::write(&path, digest).is_ok()
    });
    if !written {
        let _ = fs::remove_file(&path);
    }
}

fn filter_gh_releases(
    gh_releases: &[GhRelease],
    pkg: &PackageCatalogItem,
    cache_root: &Path,
    package_id: &str,
    include_stable: bool,
    include_beta: bool,
    include_prerelease: bool,
) -> Result<Vec<ReleaseInfo>, String> {
    let mut out = Vec::new();
    for rel in gh_releases {
        if rel.draft {
            continue;
        }
        let display_name = rel
            .name
            .clone()
            .unwrap_or_else(|| rel.tag_name.clone());
        let channel = classify_channel(&rel.tag_name, &display_name, Some(rel.prerelease));
        let allowed = match channel {
            ReleaseChannel::Stable => include_stable,
            ReleaseChannel::Beta => include_beta,
            ReleaseChannel::Prerelease => include_prerelease,
        };
        if !allowed {
            continue;
        }
        let Some(asset) = pick_best_asset(pkg, &rel.assets) else {
            continue;
        };
        let local = cache_path_for(cache_root, package_id, &rel.tag_name, &asset.name)?;
        let cached = local.is_file();

        out.push(ReleaseInfo {
            package_id: package_id.to_string(),
            repo: pkg.repo.to_string(),
            tag_name: rel.tag_name.clone(),
            name: display_name,
            published_at: rel.published_at.clone().unwrap_or_default(),
            channel,
            html_url: rel.html_url.clone(),
            notes: rel
                .body
                .as_deref()
                .unwrap_or_default()
                .chars()
                .take(MAX_NOTES_CHARS)
                .collect(),
            asset: asset.into(),
            uninstall_asset: rel
                .assets
                .iter()
                .find(|a| is_uninstall_asset(pkg, &a.name))
                .map(Into::into),
            cached_locally: cached,
            cached_path: cached.then(|| local.to_string_lossy().into_owned()),
            recommended: false,
        });
    }
    mark_recommended(pkg, &mut out, true);
    Ok(out)
}

/// Reads "v2.0.0-rc.1" or "2.0.0-rc.1".
pub fn parse_version(text: &str) -> Option<semver::Version> {
    semver::Version::parse(text.trim().trim_start_matches('v')).ok()
}

/// Numbers sort before text, as in SemVer.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SuffixPart {
    Number(u64),
    Text(String),
}

fn tag_number(digits: &str) -> u64 {
    digits.parse().unwrap_or(u64::MAX)
}

/// Splits "rc.10" and "rc10" into "rc" and 10.
fn suffix_parts(suffix: &str) -> Vec<SuffixPart> {
    suffix
        .split(|c: char| !c.is_ascii_alphanumeric())
        .flat_map(|word| word.as_bytes().chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit()))
        .map(|part| {
            let text = String::from_utf8_lossy(part);
            if part[0].is_ascii_digit() {
                SuffixPart::Number(tag_number(&text))
            } else {
                SuffixPart::Text(text.into_owned())
            }
        })
        .collect()
}

/// "2026-12-08": three numbers with hyphens between them. "1.2.3-1" is a version with a suffix.
fn is_hyphen_date(version: &str) -> bool {
    let is_number = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let mut parts = version.splitn(3, '-');
    parts.by_ref().take(2).all(is_number)
        && parts.next().is_some_and(|p| p.starts_with(|c: char| c.is_ascii_digit()))
}

/// Sorts tags by age where no date is known: "v0.4.10" after "v0.4.9", "v2.0.0-rc.1" before "v2.0.0",
/// and dates such as "v2026.12.08", "2026-9-30" or "v2026.12.25.154-x", which are not valid SemVer.
/// The parts are the numbers, whether there is no suffix, the suffix, and the tag itself for equal ones.
fn tag_order(tag: &str) -> (Vec<u64>, bool, Vec<SuffixPart>, String) {
    let version = tag.trim_start_matches(|c: char| !c.is_ascii_digit());
    let version = version.split('+').next().unwrap_or_default();
    let version = if is_hyphen_date(version) { version.replace('-', ".") } else { version.to_string() };
    let end = version
        .find(|c: char| !matches!(c, '.' | '_') && !c.is_ascii_digit())
        .unwrap_or(version.len());
    let (numbers, suffix) = version.split_at(end);
    let numbers = numbers.split(['.', '_']).filter(|n| !n.is_empty()).map(tag_number).collect();
    let suffix = suffix_parts(suffix);
    (numbers, suffix.is_empty(), suffix, tag.to_string())
}

/// Marks the newest release that is no pre-release, or the newest one of a project that has only those. For a package with
/// a `first_safe_version` only versions from there on count, and the highest one wins.
///
/// `marks_known`: the projects' own marks are known. Otherwise "beta" in a name may well mean a pre-release.
fn mark_recommended(pkg: &PackageCatalogItem, releases: &mut [ReleaseInfo], marks_known: bool) {
    let settled = |r: &ReleaseInfo| match r.channel {
        ReleaseChannel::Stable => true,
        ReleaseChannel::Beta => marks_known,
        ReleaseChannel::Prerelease => false,
    };
    let pick = match pkg.first_safe_version {
        Some(safe) => releases
            .iter()
            .enumerate()
            .filter_map(|(i, r)| Some((settled(r), parse_version(&r.tag_name)?, i)))
            .filter(|(_, v, _)| parse_version(safe).is_some_and(|safe| *v >= safe))
            .max()
            .map(|(_, _, i)| i),
        None => releases
            .iter()
            .position(settled)
            .or(if releases.is_empty() { None } else { Some(0) }),
    };
    if let Some(i) = pick {
        releases[i].recommended = true;
    }
}

/// Fetches releases from GitHub API using a shared `reqwest::Client` and in-memory ETag/TTL cache,
/// falling back to `scan_offline_cache` (via `spawn_blocking`) when offline.
pub async fn list_releases_cached(
    client: &reqwest::Client,
    cache: &ReleaseCache,
    cache_root: &Path,
    package_id: &str,
    include_stable: bool,
    include_beta: bool,
    include_prerelease: bool,
) -> Result<(Vec<ReleaseInfo>, bool), String> {
    let pkg = find_package(package_id)
        .ok_or_else(|| format!("Unknown package id: {package_id}"))?;

    let (prev_etag, prev_releases) = {
        let guard = cache.inner.read().await;
        if let Some(entry) = guard.get(pkg.repo) {
            if entry.fetched_at.elapsed() < RELEASE_CACHE_TTL {
                let out = filter_gh_releases(
                    &entry.releases,
                    pkg,
                    cache_root,
                    package_id,
                    include_stable,
                    include_beta,
                    include_prerelease,
                )?;
                return Ok((out, false));
            }
            (entry.etag.clone(), Some(entry.releases.clone()))
        } else {
            (None, None)
        }
    };

    let url = format!("https://api.github.com/repos/{}/releases?per_page=100", pkg.repo);
    let mut req = client
        .get(&url)
        .header("Accept", "application/vnd.github+json");
    if let Some(etag) = prev_etag.as_deref() {
        req = req.header("If-None-Match", etag);
    }

    match req.send().await {
        Ok(resp) if resp.status() == reqwest::StatusCode::NOT_MODIFIED => {
            if let Some(releases) = prev_releases {
                let mut guard = cache.inner.write().await;
                if let Some(entry) = guard.get_mut(pkg.repo) {
                    entry.fetched_at = Instant::now();
                }
                drop(guard);
                let out = filter_gh_releases(
                    &releases,
                    pkg,
                    cache_root,
                    package_id,
                    include_stable,
                    include_beta,
                    include_prerelease,
                )?;
                return Ok((out, false));
            }
            // Fallback if cache entry disappeared concurrently
            let cache_root_owned = cache_root.to_path_buf();
            let out = tokio::task::spawn_blocking(move || scan_offline_cache(&cache_root_owned, pkg))
                .await
                .map_err(|e| format!("Offline cache scan failed: {e}"))?;
            Ok((out, true))
        }
        Ok(resp) if resp.status().is_success() => {
            let etag = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let gh_releases: Vec<GhRelease> = resp
                .json()
                .await
                .map_err(|e| format!("Invalid GitHub API response for {}: {e}", pkg.repo))?;

            let out = filter_gh_releases(
                &gh_releases,
                pkg,
                cache_root,
                package_id,
                include_stable,
                include_beta,
                include_prerelease,
            )?;

            let mut guard = cache.inner.write().await;
            guard.insert(
                pkg.repo.to_string(),
                CachedRepoReleases {
                    etag,
                    fetched_at: Instant::now(),
                    releases: gh_releases,
                },
            );
            Ok((out, false))
        }
        Ok(resp)
            if resp.status() == reqwest::StatusCode::FORBIDDEN
                || resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS =>
        {
            let remaining = resp
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if remaining == "0" || resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                Err(format!(
                    "GitHub API rate limit exceeded (HTTP {}) for {}. Wait a few minutes or use previously cached offline packages.",
                    resp.status().as_u16(),
                    pkg.repo
                ))
            } else {
                Err(format!(
                    "GitHub API returned HTTP {} (rate limit or access denied) for {}.",
                    resp.status().as_u16(),
                    pkg.repo
                ))
            }
        }
        _ => {
            let cache_root_owned = cache_root.to_path_buf();
            let out = tokio::task::spawn_blocking(move || scan_offline_cache(&cache_root_owned, pkg))
                .await
                .map_err(|e| format!("Offline cache scan failed: {e}"))?;
            Ok((out, true))
        }
    }
}

/// Fetches releases from GitHub API (filtering by channel if requested) and merges offline cached releases.
pub async fn list_releases(
    cache_root: &Path,
    package_id: &str,
    include_stable: bool,
    include_beta: bool,
    include_prerelease: bool,
) -> Result<(Vec<ReleaseInfo>, bool), String> {
    let client = build_http_client()?;
    let cache = ReleaseCache::default();
    list_releases_cached(
        &client,
        &cache,
        cache_root,
        package_id,
        include_stable,
        include_beta,
        include_prerelease,
    )
    .await
}

/// Finds `latest.json` of this app's newest published release.
///
/// GitHub's `/releases/latest/` address skips pre-releases, so it answers 404 for as long as the
/// app only ships betas. The release list includes them, newest first.
pub async fn latest_updater_manifest_url(client: &reqwest::Client) -> Result<Option<String>, String> {
    Ok(newest_manifest(&github_releases(client, APP_REPO, "the update check").await?))
}

/// The newest releases of a repository, drafts and pre-releases included. `purpose` is for the error message.
pub(crate) async fn github_releases(
    client: &reqwest::Client,
    repo: &str,
    purpose: &str,
) -> Result<Vec<GhRelease>, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Cannot reach GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub answered HTTP {} to {purpose}.", resp.status()));
    }
    resp.json()
        .await
        .map_err(|e| format!("Invalid GitHub API response for {repo}: {e}"))
}

fn newest_manifest(releases: &[GhRelease]) -> Option<String> {
    releases
        .iter()
        .filter(|r| !r.draft)
        .find_map(|r| r.assets.iter().find(|a| a.name == "latest.json"))
        .map(|a| a.browser_download_url.clone())
}

fn scan_offline_cache(cache_root: &Path, pkg: &PackageCatalogItem) -> Vec<ReleaseInfo> {
    let mut found = Vec::new();
    let pkg_dir = cache_root.join(pkg.id);
    let Ok(tags) = fs::read_dir(&pkg_dir) else {
        return found;
    };
    for tag_entry in tags.flatten() {
        if !tag_entry.path().is_dir() {
            continue;
        }
        let tag = tag_entry.file_name().to_string_lossy().into_owned();
        let Ok(files) = fs::read_dir(tag_entry.path()) else {
            continue;
        };
        let mut releases = Vec::new();
        let mut uninstall_asset = None;
        for f in files.flatten() {
            let p = f.path();
            if !p.is_file() {
                continue;
            }
            let fname = f.file_name().to_string_lossy().into_owned();
            if fname.ends_with(".part") {
                continue;
            }
            let size = f.metadata().map(|m| m.len()).unwrap_or(0);
            let asset = ReleaseAssetInfo {
                name: fname,
                download_url: String::new(),
                size,
                // Not the digest of the file as it is now: that one would match any damaged file.
                sha256: stored_digest(&p),
            };
            if is_uninstall_asset(pkg, &asset.name) {
                uninstall_asset = Some(asset);
                continue;
            }
            let channel = classify_channel(&tag, &tag, None);
            releases.push(ReleaseInfo {
                package_id: pkg.id.to_string(),
                repo: pkg.repo.to_string(),
                tag_name: tag.clone(),
                name: format!("{tag} (Offline Cache)"),
                published_at: String::new(),
                channel,
                html_url: format!("https://github.com/{}/releases/tag/{}", pkg.repo, tag),
                notes: "Cached locally for offline installation in the car.".into(),
                asset,
                uninstall_asset: None,
                cached_locally: true,
                cached_path: Some(p.to_string_lossy().into_owned()),
                recommended: false,
            });
        }
        for r in &mut releases {
            r.uninstall_asset = uninstall_asset.clone();
        }
        found.append(&mut releases);
    }
    // `read_dir` has no order of its own, and the first stable release is the recommended one.
    found.sort_by_cached_key(|r| (Reverse(tag_order(&r.tag_name)), r.asset.name.clone()));
    mark_recommended(pkg, &mut found, false);
    found
}

async fn hash_of(path: &Path) -> Result<String, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || sha256_file(&path))
        .await
        .map_err(|e| format!("SHA-256 verification task failed: {e}"))?
}

/// Ensures a release asset is in the local cache using a shared client. It is compared with the digest that
/// the project published, now or at the time of the download, if there is one.
/// Returns `(path, actual_sha256, from_cache, digest_verified)`.
pub async fn ensure_release_cached_with_client(
    client: &reqwest::Client,
    cache_root: &Path,
    release: &ReleaseInfo,
) -> Result<(PathBuf, String, bool, bool), String> {
    let pkg = find_package(&release.package_id)
        .ok_or_else(|| format!("Unknown package id: {}", release.package_id))?;
    let dest = cache_path_for(cache_root, &release.package_id, &release.tag_name, &release.asset.name)?;
    // The file and its digest belong together, so nobody else may change one of them until the end.
    let target = Target::alone(&dest).await;
    let is_cached = tokio::fs::metadata(&dest).await.is_ok_and(|m| m.is_file());
    // What the window sends is not used here: only the file says what was known at the time of the download.
    let stored = stored_digest(&dest);
    if release.asset.download_url.is_empty() {
        if !is_cached {
            return Err("Offline mode: package is not cached locally.".into());
        }
        let hash = hash_of(&dest).await?;
        if stored.as_ref().is_some_and(|want| *want != hash) {
            return Err(format!(
                "The downloaded file {} is damaged: its SHA-256 is not the one from the download. It was not used. \
                 Connect to the internet, refresh the releases and download it again.",
                release.asset.name
            ));
        }
        return Ok((dest, hash, true, stored.is_some()));
    }
    let allowed_prefix = format!("https://github.com/{}/releases/download/", pkg.repo);
    if !release.asset.download_url.starts_with(&allowed_prefix) {
        return Err(format!(
            "Refused untrusted download URL '{}': must belong to {}",
            release.asset.download_url, allowed_prefix
        ));
    }
    let published = release.asset.sha256.as_deref();
    if published.is_none() && is_cached {
        if let Some(want) = stored.as_ref() {
            let hash = hash_of(&dest).await?;
            if *want == hash {
                return Ok((dest, hash, true, true));
            }
            tokio::fs::remove_file(&dest)
                .await
                .map_err(|e| format!("Cannot remove the damaged file {}: {e}", dest.display()))?;
        }
    }
    // An old digest must not stay for a new file, also if this ends in the middle.
    if stored.as_deref() != published {
        store_digest(&dest, None);
    }
    let result = download_to(client, &release.asset.download_url, &target, published).await;
    if result.is_err() && !dest.exists() {
        // The file was damaged and there is no new one. Its digest must not wait for another file.
        store_digest(&dest, None);
    }
    let (path, sha, from_cache) = result?;
    if published.is_some() {
        // The file is the published one now.
        store_digest(&path, Some(&sha));
    }
    Ok((path, sha, from_cache, published.is_some()))
}

/// Like `ensure_release_cached_with_client`, with a client of its own.
/// Returns `(path, actual_sha256, from_cache, digest_verified)`.
pub async fn ensure_release_cached(
    cache_root: &Path,
    release: &ReleaseInfo,
) -> Result<(PathBuf, String, bool, bool), String> {
    let client = build_http_client()?;
    ensure_release_cached_with_client(&client, cache_root, release).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_manifest_includes_prereleases_but_not_drafts() {
        let release = |tag: &str, draft: bool, asset: &str| {
            serde_json::from_value::<GhRelease>(serde_json::json!({
                "tag_name": tag, "name": tag, "published_at": null, "prerelease": true,
                "draft": draft, "html_url": "", "body": null,
                "assets": [{ "name": asset, "browser_download_url": format!("https://x/{tag}/{asset}"), "size": 1, "digest": null }]
            }))
            .unwrap()
        };
        let list = [
            release("v0.3.0", true, "latest.json"),
            release("v0.2.0-beta.2", false, "app.dmg"),
            release("v0.2.0-beta.1", false, "latest.json"),
        ];
        assert_eq!(newest_manifest(&list).as_deref(), Some("https://x/v0.2.0-beta.1/latest.json"));
        assert_eq!(newest_manifest(&list[..2]), None);
    }

    #[test]
    fn channel_classification_works() {
        assert_eq!(classify_channel("v1.2.0", "Release 1.2.0", Some(false)), ReleaseChannel::Stable);
        assert_eq!(classify_channel("v1.3.0-beta.1", "Beta 1", Some(true)), ReleaseChannel::Prerelease);
        assert_eq!(classify_channel("v1.8-beta", "1.8 beta", Some(false)), ReleaseChannel::Beta);
        assert_eq!(classify_channel("2026.12.19-pr3dev", "", Some(false)), ReleaseChannel::Beta);
        assert_eq!(classify_channel("v1.3.0-rc.1", "RC 1", Some(true)), ReleaseChannel::Prerelease);
        // Without internet only the name is known.
        assert_eq!(classify_channel("v1.3.0-beta.1", "", None), ReleaseChannel::Beta);
        assert_eq!(classify_channel("v1.3.0-rc.1", "", None), ReleaseChannel::Prerelease);
        assert_eq!(classify_channel("v1.3.0", "Preview", Some(true)), ReleaseChannel::Prerelease);
    }

    #[test]
    fn recommends_stable_then_newest_and_never_an_unsafe_release() {
        let pick = |id: &str, tags: &[(&str, bool)]| {
            let list: Vec<GhRelease> = tags
                .iter()
                .map(|(tag, prerelease)| {
                    serde_json::from_value(serde_json::json!({
                        "tag_name": tag, "name": tag, "published_at": null, "prerelease": prerelease,
                        "draft": false, "html_url": "", "body": null,
                        "assets": [{ "name": "carplay.zip", "browser_download_url": "", "size": 1, "digest": null }]
                    }))
                    .unwrap()
                })
                .collect();
            let out = filter_gh_releases(&list, find_package(id).unwrap(), Path::new("/none"), id, true, true, true).unwrap();
            assert!(out.iter().filter(|r| r.recommended).count() <= 1);
            out.into_iter().find(|r| r.recommended).map(|r| r.tag_name)
        };
        assert_eq!(pick("entrynav2_carplay", &[("v0.4.4-beta.4", true), ("v0.4.3", false), ("v0.4.2", false)]).as_deref(), Some("v0.4.3"));
        // The mark of the project counts, not the word in the name.
        assert_eq!(pick("nbtevo_id4_aacp", &[("v1.9-beta", true), ("v1.8-beta", false), ("v1.7", false)]).as_deref(), Some("v1.8-beta"));
        assert_eq!(pick("cic_carplay", &[("2026.12.20", true), ("2026.12.19-pr3dev", false), ("2026.12.16", false)]).as_deref(), Some("2026.12.19-pr3dev"));
        assert_eq!(pick("nbt_jayjay", &[("v2026.12.14", true), ("v2026.12.08", true)]).as_deref(), Some("v2026.12.14"));
        let cpa = [("v1.5.5", true), ("v2.0.0-rc.1", true), ("v2.0.0-beta.19", true), ("v1.5.3", false)];
        assert_eq!(pick("nbtevo_carplay_adv", &cpa).as_deref(), Some("v2.0.0-rc.1"));
        assert_eq!(pick("nbtevo_carplay_adv", &cpa[2..]), None);
        let later = [("v2.1.0-beta.1", true), ("v2.0.1-rc.1", true), ("v2.0.0", false), ("v2.0.0-rc.1", true), ("v1.5.3", false)];
        assert_eq!(pick("nbtevo_carplay_adv", &later).as_deref(), Some("v2.0.0"));
        assert_eq!(pick("nbtevo_aa", &[]), None);
    }

    #[test]
    fn removal_package_is_never_offered_for_installing() {
        let asset = |name: &str| GhAsset {
            name: name.into(),
            browser_download_url: String::new(),
            size: 1,
            digest: None,
        };
        let pick = |id: &str, names: [&str; 3]| {
            let pkg = find_package(id).unwrap();
            let assets = names.map(asset);
            let install = pick_best_asset(pkg, &assets).map(|a| a.name.clone());
            let remove = assets.iter().find(|a| is_uninstall_asset(pkg, &a.name)).map(|a| a.name.clone());
            (install.unwrap(), remove.unwrap())
        };
        assert_eq!(
            pick("cic_aa", ["AAPlugin-Uninstaller-1.1.3.zip", "AAPlugin-1.1.3.zip", "x.txt"]),
            ("AAPlugin-1.1.3.zip".into(), "AAPlugin-Uninstaller-1.1.3.zip".into())
        );
        assert_eq!(
            pick("cic_carplay", ["cic_cpl-recovery.zip", "cic_cpl-fs0.zip", "cic_cpl-2026.12.15.zip"]),
            ("cic_cpl-2026.12.15.zip".into(), "cic_cpl-recovery.zip".into())
        );
    }

    #[test]
    fn offline_cache_pairs_a_release_with_its_removal_package() {
        let root = std::env::temp_dir().join(format!("idrive-cache-{}", std::process::id()));
        let dir = root.join("cic_aa").join("1.1.3");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("AAPlugin-1.1.3.zip"), b"a").unwrap();
        fs::write(dir.join("AAPlugin-Uninstaller-1.1.3.zip"), b"b").unwrap();
        let found = scan_offline_cache(&root, find_package("cic_aa").unwrap());
        let _ = fs::remove_dir_all(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].asset.name, "AAPlugin-1.1.3.zip");
        assert_eq!(found[0].uninstall_asset.as_ref().unwrap().name, "AAPlugin-Uninstaller-1.1.3.zip");
    }

    /// A client that reaches nothing.
    fn no_internet() -> reqwest::Client {
        reqwest::Client::builder().proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap()).build().unwrap()
    }

    /// A cache folder with one downloaded file, and what the app asks for with and without internet.
    struct Cached {
        root: PathBuf,
        file: PathBuf,
    }

    impl Cached {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("idrive-digest-{name}-{}", std::process::id()));
            let file = cache_path_for(&root, "cic_aa", "1.1.3", "AAPlugin-1.1.3.zip").unwrap();
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"good").unwrap();
            Self { root, file }
        }

        fn listed(&self) -> Vec<ReleaseInfo> {
            scan_offline_cache(&self.root, find_package("cic_aa").unwrap())
        }

        fn use_it(&self, release: &ReleaseInfo) -> Result<(String, bool), String> {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let got = runtime.block_on(ensure_release_cached_with_client(&no_internet(), &self.root, release));
            got.map(|(_, sha, from_cache, verified)| {
                assert!(from_cache);
                (sha, verified)
            })
        }

        fn offline(&self) -> Result<(String, bool), String> {
            self.use_it(&self.listed()[0])
        }

        /// The release as GitHub lists it, with or without a digest.
        fn online(&self, published: Option<&[u8]>) -> Result<(String, bool), String> {
            let mut release = self.listed()[0].clone();
            release.asset.download_url =
                "https://github.com/josemalm32/bmw-cic-androidauto/releases/download/1.1.3/AAPlugin-1.1.3.zip".into();
            release.asset.sha256 = published.map(crate::core::http::sha256_hex);
            self.use_it(&release)
        }
    }

    impl Drop for Cached {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_file_damaged_after_the_download_is_refused_without_internet() {
        let cache = Cached::new("damaged");
        assert!(cache.online(Some(b"good")).unwrap().1);
        assert_eq!(cache.offline(), Ok((crate::core::http::sha256_hex(b"good"), true)));

        fs::write(&cache.file, b"goof").unwrap();
        let error = cache.offline().unwrap_err();
        assert!(error.starts_with("The downloaded file AAPlugin-1.1.3.zip is damaged"), "{error}");
        // With internet it is not used either, but downloaded again.
        let error = cache.online(Some(b"good")).unwrap_err();
        assert!(error.starts_with("Download failed for "), "{error}");
        assert!(cache.listed().is_empty());
        // Nor does its digest stay for a file that comes here later.
        assert!(!digest_path(&cache.file).unwrap().exists());
    }

    #[test]
    fn a_file_without_a_published_digest_is_used_but_never_called_verified() {
        // As from an older version of this app.
        let cache = Cached::new("legacy");
        assert_eq!(cache.listed()[0].asset.sha256, None);
        assert!(!cache.offline().unwrap().1);
        assert!(!cache.online(None).unwrap().1);
        assert!(!cache.offline().unwrap().1);
        // The window cannot make it verified.
        let mut release = cache.listed()[0].clone();
        release.asset.sha256 = Some(crate::core::http::sha256_hex(b"good"));
        assert!(!cache.use_it(&release).unwrap().1);
        // The next look with internet does.
        assert!(cache.online(Some(b"good")).unwrap().1);
        assert!(cache.offline().unwrap().1);
        // A digest that cannot be read says nothing.
        for broken in ["", "abc", "\u{fffd}"] {
            fs::write(digest_path(&cache.file).unwrap(), broken).unwrap();
            assert!(!cache.offline().unwrap().1, "{broken}");
        }
    }

    #[test]
    fn a_stored_digest_is_no_package_and_does_not_stay_for_another_file() {
        let cache = Cached::new("stale");
        let removal = cache.file.with_file_name("AAPlugin-Uninstaller-1.1.3.zip");
        fs::write(&removal, b"remove").unwrap();
        store_digest(&removal, Some(&crate::core::http::sha256_hex(b"remove")));
        cache.online(Some(b"good")).unwrap();
        let listed = cache.listed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].asset.name, "AAPlugin-1.1.3.zip");
        assert_eq!(listed[0].uninstall_asset.as_ref().unwrap().sha256, Some(crate::core::http::sha256_hex(b"remove")));

        // The project no longer publishes a digest: the one from the download still counts.
        assert!(cache.online(None).unwrap().1);
        fs::write(&cache.file, b"goof").unwrap();
        assert!(cache.online(None).is_err());
        assert!(!cache.file.exists() && !digest_path(&cache.file).unwrap().exists());

        // The project replaced the file of this release.
        fs::write(&cache.file, b"new").unwrap();
        store_digest(&cache.file, Some(&crate::core::http::sha256_hex(b"good")));
        assert!(cache.online(Some(b"new")).unwrap().1);
        assert!(cache.offline().unwrap().1);
        store_digest(&cache.file, None);
        assert!(!cache.offline().unwrap().1);
    }

    #[test]
    fn tags_sort_by_their_numbers() {
        // Oldest first.
        for tags in [
            &["2026-9-30", "2026-10-01", "2026-12-8", "2026-12-08-2", "2026-12-08-10", "2026-12-09"][..],
            &["v2026_9_30", "v2026_12_08"],
            &["v1.2.3-2", "v1.2.3-09", "v1.2.3-10", "v1.2.3-rc.1", "v1.2.3", "v1.2.3_2", "v1.2.3_10", "v1.2.4"],
            &["1.1.4-beta9", "1.1.4-beta10", "1.1.4-rc", "1.1.4-rc2", "1.1.4-rc10", "1.1.4"],
            // Tags of the projects in the catalog.
            &["v0.4.2-beta.6", "v0.4.2", "v0.4.3-beta.1", "v0.4.3", "v0.4.4-beta.4"],
            &["v1.2.0-alpha.2", "v1.2.0-rc.9", "v1.2.0-rc.10"],
            &["v1.5.5", "v1.6.0-beta.2", "v2.0.0-beta.2", "v2.0.0-beta.19", "v2.0.0-rc.1"],
            &["v2026.11.10.2", "v2026.11.24", "v2026.11.24.2", "v2026.12.08"],
            &["v2026.12.09.17-4355f6bc", "v2026.12.24.150-31509936", "v2026.12.25.154-0d6c4616", "v2026.12.25.161-f2580048"],
            &["2026.12.16", "2026.12.19-pr2", "2026.12.19-pr3dev"],
            &["v1.9.131", "v1.9.132-6wbhud", "v1.9.132", "v1.9.133", "pr209-2", "pr209", "pr223"],
        ] {
            for (i, older) in tags.iter().enumerate() {
                for newer in &tags[i + 1..] {
                    assert!(tag_order(older) < tag_order(newer), "{older} is older than {newer}");
                }
            }
        }
    }

    #[test]
    fn offline_cache_lists_the_newest_release_first() {
        let root = std::env::temp_dir().join(format!("idrive-cache-order-{}", std::process::id()));
        let scan = |id: &str, tags: &[&str]| {
            for tag in tags {
                let dir = root.join(id).join(tag);
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join("package.zip"), b"a").unwrap();
            }
            let found = scan_offline_cache(&root, find_package(id).unwrap());
            let recommended = found.iter().find(|r| r.recommended).unwrap().tag_name.clone();
            (found.into_iter().map(|r| r.tag_name).collect::<Vec<_>>(), recommended)
        };
        let semver = scan("entrynav2_carplay", &["v0.4.9", "v0.4.10", "v0.4.11-beta.10", "v0.4.3", "v0.4.11-beta.9"]);
        let dates = scan("nbt_valinet", &["v2026.12.14", "v2026.12.08", "v2026.12.25.154-x", "v2026.9.30", "v2026.12.25"]);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(semver.0, ["v0.4.11-beta.10", "v0.4.11-beta.9", "v0.4.10", "v0.4.9", "v0.4.3"]);
        assert_eq!(semver.1, "v0.4.10");
        assert_eq!(dates.0, ["v2026.12.25.154-x", "v2026.12.25", "v2026.12.14", "v2026.12.08", "v2026.9.30"]);
        assert_eq!(dates.1, "v2026.12.25.154-x");
    }
}
