pub mod catalog;

use crate::core::http::{build_http_client, download_verified, sha256_file};
use catalog::{find_package, PackageCatalogItem};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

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
    pub cached_locally: bool,
    pub cached_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
    prerelease: bool,
    draft: bool,
    html_url: String,
    body: Option<String>,
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

pub fn classify_channel(tag: &str, name: &str, prerelease: bool) -> ReleaseChannel {
    let t = tag.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    if t.contains("beta") || n.contains("beta") {
        ReleaseChannel::Beta
    } else if prerelease
        || t.contains("alpha")
        || t.contains("-rc")
        || t.contains(".rc")
        || t.contains("pre")
        || t.contains("dev")
    {
        ReleaseChannel::Prerelease
    } else {
        ReleaseChannel::Stable
    }
}

fn pick_best_asset<'a>(pkg: &PackageCatalogItem, assets: &'a [GhAsset]) -> Option<&'a GhAsset> {
    let mut best: Option<(i32, &GhAsset)> = None;
    for a in assets {
        let lower = a.name.to_ascii_lowercase();
        if pkg.asset_exclude_hints.iter().any(|h| lower.contains(h)) {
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

/// Fetches releases from GitHub API (filtering by channel if requested) and merges offline cached releases.
pub async fn list_releases(
    cache_root: &Path,
    package_id: &str,
    include_stable: bool,
    include_beta: bool,
    include_prerelease: bool,
) -> Result<(Vec<ReleaseInfo>, bool), String> {
    let pkg = find_package(package_id)
        .ok_or_else(|| format!("Unknown package id: {package_id}"))?;

    let url = format!("https://api.github.com/repos/{}/releases?per_page=40", pkg.repo);
    let client = build_http_client()?;
    let online_result = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;

    let mut out = Vec::new();
    let mut offline_mode = false;

    match online_result {
        Ok(resp) if resp.status().is_success() => {
            let gh_releases: Vec<GhRelease> = resp
                .json()
                .await
                .map_err(|e| format!("Invalid GitHub API response for {}: {e}", pkg.repo))?;

            for rel in gh_releases {
                if rel.draft {
                    continue;
                }
                let display_name = rel.name.unwrap_or_else(|| rel.tag_name.clone());
                let channel = classify_channel(&rel.tag_name, &display_name, rel.prerelease);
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
                let sha256 = asset
                    .digest
                    .as_deref()
                    .map(|d| d.trim().trim_start_matches("sha256:").to_ascii_lowercase())
                    .filter(|s| s.len() == 64);

                let local = cache_path_for(cache_root, package_id, &rel.tag_name, &asset.name)?;
                let cached = local.is_file();

                out.push(ReleaseInfo {
                    package_id: package_id.to_string(),
                    repo: pkg.repo.to_string(),
                    tag_name: rel.tag_name,
                    name: display_name,
                    published_at: rel.published_at.unwrap_or_default(),
                    channel,
                    html_url: rel.html_url,
                    notes: rel.body.unwrap_or_default().chars().take(1200).collect(),
                    asset: ReleaseAssetInfo {
                        name: asset.name.clone(),
                        download_url: asset.browser_download_url.clone(),
                        size: asset.size,
                        sha256,
                    },
                    cached_locally: cached,
                    cached_path: cached.then(|| local.to_string_lossy().into_owned()),
                });
            }
        }
        _ => {
            offline_mode = true;
            out = scan_offline_cache(cache_root, pkg);
        }
    }

    Ok((out, offline_mode))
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
            let sha = sha256_file(&p).ok();
            let channel = classify_channel(&tag, &tag, false);
            found.push(ReleaseInfo {
                package_id: pkg.id.to_string(),
                repo: pkg.repo.to_string(),
                tag_name: tag.clone(),
                name: format!("{tag} (Offline Cache)"),
                published_at: String::new(),
                channel,
                html_url: format!("https://github.com/{}/releases/tag/{}", pkg.repo, tag),
                notes: "Cached locally for offline installation in the car.".into(),
                asset: ReleaseAssetInfo {
                    name: fname,
                    download_url: String::new(),
                    size,
                    sha256: sha,
                },
                cached_locally: true,
                cached_path: Some(p.to_string_lossy().into_owned()),
            });
        }
    }
    found
}

/// Ensures a release asset is downloaded and SHA-256 verified in the local cache.
/// Returns `(path, actual_sha256, from_cache, digest_verified)`.
pub async fn ensure_release_cached(
    cache_root: &Path,
    release: &ReleaseInfo,
) -> Result<(PathBuf, String, bool, bool), String> {
    let pkg = find_package(&release.package_id)
        .ok_or_else(|| format!("Unknown package id: {}", release.package_id))?;
    let dest = cache_path_for(cache_root, &release.package_id, &release.tag_name, &release.asset.name)?;
    if release.asset.download_url.is_empty() {
        if dest.is_file() {
            let hash = sha256_file(&dest)?;
            return Ok((dest, hash, true, release.asset.sha256.is_some()));
        }
        return Err("Offline mode: package is not cached locally.".into());
    }
    let allowed_prefix = format!("https://github.com/{}/releases/download/", pkg.repo);
    if !release.asset.download_url.starts_with(&allowed_prefix) {
        return Err(format!(
            "Refused untrusted download URL '{}': must belong to {}",
            release.asset.download_url, allowed_prefix
        ));
    }
    let has_expected_digest = release.asset.sha256.is_some();
    let (path, sha, from_cache) =
        download_verified(&release.asset.download_url, &dest, release.asset.sha256.as_deref()).await?;
    Ok((path, sha, from_cache, has_expected_digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_classification_works() {
        assert_eq!(classify_channel("v1.2.0", "Release 1.2.0", false), ReleaseChannel::Stable);
        assert_eq!(classify_channel("v1.3.0-beta.1", "Beta 1", true), ReleaseChannel::Beta);
        assert_eq!(classify_channel("v1.3.0-rc.1", "RC 1", true), ReleaseChannel::Prerelease);
        assert_eq!(classify_channel("v1.3.0", "Preview", true), ReleaseChannel::Prerelease);
    }
}
