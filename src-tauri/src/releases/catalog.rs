use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UnitFamily {
    Entrynav2,
    Nbt,
    /// NBT EVO with iDrive 5 or 6.
    Nbtevo,
    /// NBT EVO with iDrive 4. The packages for iDrive 5 and 6 do not fit it, and its package does not fit them.
    NbtevoId4,
    Cic,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TestingStatus {
    /// EntryNav2: ready for user's in-car testing (beta)
    Beta,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageFeature {
    Carplay,
    AndroidAuto,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageCatalogItem {
    pub id: &'static str,
    pub unit: UnitFamily,
    pub features: &'static [PackageFeature],
    pub name: &'static str,
    pub repo: &'static str,
    pub author: &'static str,
    pub license: &'static str,
    pub transport: &'static str,
    pub testing_status: TestingStatus,
    pub asset_extensions: &'static [&'static str],
    pub asset_include_hints: &'static [&'static str],
    pub asset_exclude_hints: &'static [&'static str],
    /// Name part of a separate removal package in the same release, never offered for installing.
    pub uninstall_asset_hint: Option<&'static str>,
    /// Older releases lack a protection the project added later, so they are never preselected.
    pub first_safe_version: Option<&'static str>,
}

/// CarPlay Advanced Settings in `--hud` mode: "older versions have no bootloop guard in that mode"
/// (upstream README).
pub const CPA_FIRST_GUARDED_HUD: &str = "2.0.0-rc.1";

pub const CATALOG: &[PackageCatalogItem] = &[
    PackageCatalogItem {
        id: "entrynav2_carplay",
        unit: UnitFamily::Entrynav2,
        features: &[PackageFeature::Carplay],
        name: "EntryNav2 Apple CarPlay",
        repo: "oguzkarcan/EntryNav2-CarPlay",
        author: "Oğuz Karcan (oguzkarcan)",
        license: "GPL-3.0-or-later, parts PolyForm Noncommercial 1.0.0",
        transport: "ssh",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".tar.gz", ".tgz", ".tar", ".zip"],
        asset_include_hints: &["entrynav2", "carplay", "armhf"],
        asset_exclude_hints: &["installer", "macos", "windows", "linux", "appimage", ".exe", ".dmg", "sha256", "update.json"],
        uninstall_asset_hint: None,
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "entrynav2_aa",
        unit: UnitFamily::Entrynav2,
        features: &[PackageFeature::AndroidAuto],
        name: "EntryNav2 Android Auto",
        repo: "Jiraiya43/EntryNav2-Android-Auto",
        author: "Jiraiya43",
        license: "PolyForm Noncommercial 1.0.0",
        transport: "ssh",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".tar", ".tar.gz", ".tgz", ".zip"],
        asset_include_hints: &["entrynav2", "android-auto", "armhf"],
        asset_exclude_hints: &["sha256", ".sig", "source"],
        uninstall_asset_hint: None,
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "nbt_valinet",
        unit: UnitFamily::Nbt,
        features: &[PackageFeature::Carplay, PackageFeature::AndroidAuto],
        name: "NBT CarPlay & Android Auto (valinet/nbt-aacp)",
        repo: "valinet/nbt-aacp",
        author: "Valentin Radu (valinet)",
        license: "PolyForm NC 1.0.0 / GPL-3.0",
        transport: "ssh_or_usb",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".zip"],
        asset_include_hints: &["python", "installer"],
        asset_exclude_hints: &["sha256", ".exe", ".dmg"],
        uninstall_asset_hint: None,
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "nbt_jayjay",
        unit: UnitFamily::Nbt,
        features: &[PackageFeature::Carplay, PackageFeature::AndroidAuto],
        name: "NBT CarPlay & Android Auto (JayJay3071)",
        repo: "JayJay3071/nbt-android-auto",
        author: "JayJay3071, Valentin Radu (valinet), nanaisu",
        license: "PolyForm NC 1.0.0 / GPL-3.0",
        transport: "ssh",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".zip", ".tar.gz", ".tar"],
        asset_include_hints: &["python", "nbt-androidauto", "nbt"],
        asset_exclude_hints: &["sha256", ".exe", ".dmg"],
        uninstall_asset_hint: None,
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "nbtevo_carplay_adv",
        unit: UnitFamily::Nbtevo,
        features: &[PackageFeature::Carplay],
        name: "NBT EVO CarPlay Advanced Settings",
        repo: "st1ng/nbtevo-carplay-advanced",
        author: "st1ng",
        license: "PolyForm Noncommercial 1.0.0",
        transport: "ssh",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".zip", ".tar.gz", ".tar"],
        asset_include_hints: &["carplay", "nbtevo", "advanced", "release"],
        asset_exclude_hints: &["sha256", ".sig"],
        uninstall_asset_hint: None,
        first_safe_version: Some(CPA_FIRST_GUARDED_HUD),
    },
    PackageCatalogItem {
        id: "nbtevo_aa",
        unit: UnitFamily::Nbtevo,
        features: &[PackageFeature::AndroidAuto],
        name: "NBT EVO Android Auto (NBT-AAD)",
        repo: "Sq00ky/Supra-iDrive6-Android-Auto",
        author: "nanaisu / Sq00ky",
        license: "PolyForm Noncommercial 1.0.0",
        transport: "ssh",
        testing_status: TestingStatus::Beta,
        // Only the .nbtpkg holds the programs, the plugin and their checksums. Releases.zip in the
        // same release has the plugin files alone and cannot be installed.
        asset_extensions: &[".nbtpkg"],
        asset_include_hints: &["android-auto"],
        asset_exclude_hints: &["sha256", ".apk", ".exe"],
        uninstall_asset_hint: None,
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "nbtevo_id4_aacp",
        unit: UnitFamily::NbtevoId4,
        features: &[PackageFeature::Carplay, PackageFeature::AndroidAuto],
        name: "NBT EVO iDrive 4 CarPlay & Android Auto",
        repo: "cars-done/NBT-EVO-ID4-AACP",
        author: "Kordoff @ Cars Done",
        license: "PolyForm Noncommercial 1.0.0, parts GPL-3.0-only",
        transport: "ssh",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".zip"],
        asset_include_hints: &["id4", "manual"],
        asset_exclude_hints: &["sha256", ".exe", "source"],
        uninstall_asset_hint: None,
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "cic_aa",
        unit: UnitFamily::Cic,
        features: &[PackageFeature::AndroidAuto],
        name: "CIC HIGH Android Auto (AAPlugin)",
        repo: "josemalm32/bmw-cic-androidauto",
        author: "josemalm32",
        license: "PolyForm Noncommercial 1.0.0",
        transport: "usb",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".zip", ".tar.gz", ".tar"],
        asset_include_hints: &["cic", "aa", "plugin", "usb"],
        asset_exclude_hints: &["sha256", ".sig"],
        uninstall_asset_hint: Some("aaplugin-uninstaller"),
        first_safe_version: None,
    },
    PackageCatalogItem {
        id: "cic_carplay",
        unit: UnitFamily::Cic,
        features: &[PackageFeature::Carplay],
        name: "CIC HIGH Apple CarPlay (CPPlugin)",
        repo: "wdijahah/bmw-cic-mmi",
        author: "bmw-cic-mmi contributors",
        license: "No license for the whole project; parts GPL-3.0 and PolyForm Noncommercial 1.0.0",
        transport: "usb",
        testing_status: TestingStatus::Beta,
        asset_extensions: &[".zip", ".tar.gz", ".tar"],
        asset_include_hints: &["cic", "cp", "mmi", "carplay"],
        asset_exclude_hints: &["sha256", ".sig", "cic_cpl-fs0"],
        uninstall_asset_hint: Some("cic_cpl-recovery"),
        first_safe_version: None,
    },
];

pub fn find_package(id: &str) -> Option<&'static PackageCatalogItem> {
    CATALOG.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::releases::{pick_best_asset, GhAsset};

    #[test]
    fn nbt_evo_picks_the_installable_package() {
        let asset = |name: &str| GhAsset {
            name: name.into(),
            browser_download_url: String::new(),
            size: 1,
            digest: None,
        };
        let pkg = find_package("nbtevo_aa").unwrap();
        // The assets of Sq00ky/Supra-iDrive6-Android-Auto v1.9.133
        let assets = [
            asset("Releases.zip"),
            asset("com.github.sq00ky.android-auto-1.9.133.nbtpkg"),
            asset("kombi-player"),
            asset("nbt-aad"),
            asset("nbtpkg-record.json"),
        ];
        assert_eq!(
            pick_best_asset(pkg, &assets).map(|a| a.name.as_str()),
            Some("com.github.sq00ky.android-auto-1.9.133.nbtpkg")
        );
        assert!(pick_best_asset(pkg, &assets[..1]).is_none());
        // The assets of cars-done/NBT-EVO-ID4-AACP v1.7.4-beta
        let assets = [
            asset("NBT-Evo-ID4-Installer-1.7.4-beta.exe"),
            asset("NBT-Evo-ID4-1.7.4-beta-manual.zip"),
        ];
        let pkg = find_package("nbtevo_id4_aacp").unwrap();
        assert_eq!(
            pick_best_asset(pkg, &assets).map(|a| a.name.as_str()),
            Some("NBT-Evo-ID4-1.7.4-beta-manual.zip")
        );
        assert!(pick_best_asset(pkg, &assets[..1]).is_none());
    }
}
