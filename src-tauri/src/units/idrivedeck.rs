//! Opens the official desktop installer of iDriveDeck by inotbarnacle: more menus for an NBT EVO with iDrive 6 and
//! for an EntryNav2.
//!
//! Its license allows to download and run the official builds, not to pass them on or to change them. So nothing of
//! it is in this app, and nothing of it is installed by this app: its own program does that. It serves a page on
//! this computer, opens it in the browser, and ends only with the Quit button there. Closing the page does not end
//! it, so this app can show the page again.

use crate::core::archive::{extract_archive_from_path, write_entries_to_dir};
use crate::core::http::download_verified_with_client;
use crate::core::logger::Logger;
use crate::releases::{github_releases, GhRelease};
use crate::units::own_work::DeckInstaller;
use crate::units::ssh_unlock::open_tool;
use crate::units::OperationResult;
use std::env::consts::OS;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOG_SRC: &str = "idrivedeck";
const REPO: &str = "inotbarnacle/iDriveDeck";
const TAG_START: &str = "installer-v";
/// Withdrawn by its author: some NBT EVO units restarted again and again. Refused also if it comes back.
const WITHDRAWN: (u64, u64, u64) = (0, 8, 0);
/// The first start can take long, because the system checks a new program.
const START_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, PartialEq)]
struct Installer {
    version: semver::Version,
    asset: String,
    url: String,
    sha256: String,
}

fn asset_name(os: &str, version: &semver::Version) -> Option<String> {
    let system = match os {
        "macos" => "macOS",
        "windows" => "Windows",
        _ => return None,
    };
    Some(format!("ID6Apps-Installer-v{version}-{system}.zip"))
}

/// The newest version that is neither a pre-release nor withdrawn and has a file for `os`. If that file cannot be
/// checked, no older version is taken instead.
fn newest_installer(releases: &[GhRelease], os: &str) -> Result<Installer, String> {
    let (version, tag, asset) = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = semver::Version::parse(r.tag_name.strip_prefix(TAG_START)?).ok()?;
            if !version.pre.is_empty() || (version.major, version.minor, version.patch) == WITHDRAWN {
                return None;
            }
            let name = asset_name(os, &version)?;
            Some((version, &r.tag_name, r.assets.iter().find(|a| a.name == name)?))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .ok_or("GitHub has no iDriveDeck installer for this computer. Nothing was downloaded.")?;
    let url = format!("https://github.com/{REPO}/releases/download/{tag}/{}", asset.name);
    if asset.browser_download_url != url {
        return Err(format!(
            "GitHub gave an unexpected address for {}: {}. Nothing was downloaded.",
            asset.name, asset.browser_download_url
        ));
    }
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| {
            format!("GitHub gives no SHA-256 for {}, so the file cannot be checked. Nothing was downloaded.", asset.name)
        })?
        .to_ascii_lowercase();
    Ok(Installer { version, asset: asset.name.clone(), url, sha256 })
}

/// Where the program is in the zip file.
fn program_path(os: &str, arm64: bool) -> &'static str {
    match (os, arm64) {
        ("macos", _) => "ID6Apps Installer.app/Contents/MacOS/ID6AppsInstaller",
        (_, true) => "arm64/ID6AppsInstaller.exe",
        (_, false) => "x64/ID6AppsInstaller.exe",
    }
}

/// Whether the processor of a Windows computer is an ARM64. This app is an x64 program, which such a computer
/// emulates, so it has to ask the system. Without an answer the x64 program is taken: it runs wherever this app does.
fn is_windows_arm64() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let script = "(Get-CimInstance Win32_Processor).Architecture";
    Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .is_ok_and(|out| says_arm64(&String::from_utf8_lossy(&out.stdout)))
}

/// One number for each processor. 12 is ARM64, 9 is x64.
fn says_arm64(answer: &str) -> bool {
    answer.split_whitespace().next() == Some("12")
}

/// Unpacks into a new folder, so that nothing of an older version stays. A file that is already there must never be
/// overwritten: a program that still runs from it would crash, maybe while it writes to the head unit.
fn unpack(zip: &Path, folder: &Path, program: &str) -> Result<PathBuf, String> {
    let entries = extract_archive_from_path(zip)?;
    if !entries.iter().any(|e| e.path == program) {
        return Err(format!("The iDriveDeck file does not contain {program}. Nothing was opened."));
    }
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|e| {
            format!("Cannot replace the iDriveDeck installer ({e}). It may still be open: press Quit on its page, then try again.")
        })?;
    }
    write_entries_to_dir(&entries, folder)?;
    let program = folder.join(program);
    // The app on macOS has no other program and no links.
    #[cfg(unix)]
    crate::units::ssh_unlock::set_unix_executable(&program);
    Ok(program)
}

/// The address that the program writes first: `http://127.0.0.1:<port>/<secret>/`. Nothing else is opened.
fn page_address(output: &str) -> Option<&str> {
    let address = output.lines().next()?;
    let (port, secret) = address.strip_prefix("http://127.0.0.1:")?.strip_suffix('/')?.split_once('/')?;
    let valid = port.parse::<u16>().is_ok() && !secret.is_empty() && secret.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then_some(address)
}

/// Starts the program and waits until it has its page. Its output goes to a file and not to this app: the program
/// must not fail when this app is closed.
async fn start(open: DeckInstaller, mut program: Command, page: &Path) -> Result<(), String> {
    let output = fs::File::create(page).map_err(|e| format!("Cannot write {}: {e}", page.display()))?;
    program.stdin(Stdio::null()).stdout(output).stderr(Stdio::null());
    open_tool(open, program, "the iDriveDeck installer")?;
    let started = Instant::now();
    while started.elapsed() < START_TIMEOUT {
        if fs::read_to_string(page).is_ok_and(|text| page_address(&text).is_some()) {
            return Ok(());
        }
        if !DeckInstaller::is_open() {
            return Err("The iDriveDeck installer closed right after its start. Nothing was changed on the head unit. Your system or a virus scanner may have stopped it.".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // It runs, but it did not say where its page is.
    Ok(())
}

fn show_page_again(page: &Path, open: impl FnOnce(&str) -> Result<(), String>) -> Result<OperationResult, String> {
    let text = fs::read_to_string(page).unwrap_or_default();
    page_address(&text).ok_or_else(|| "no address".to_string()).and_then(open).map_err(|e| {
        format!("The iDriveDeck installer is still open, but its page cannot be shown again ({e}). If it is not working on the head unit, end ID6AppsInstaller in Activity Monitor or Task Manager.")
    })?;
    Ok(opened("The iDriveDeck installer is still open. Its page was shown again in your browser.".into(), vec![]))
}

fn opened(message: String, details: Vec<String>) -> OperationResult {
    OperationResult {
        success: true,
        message,
        verified: true,
        requires_reboot: false,
        host_key_fingerprint: None,
        details,
    }
}

/// Downloads the newest official installer, compares it with the SHA-256 from GitHub and opens it. If it is open
/// already, only shows its page again.
pub async fn open_idrivedeck(
    client: &reqwest::Client,
    tools_dir: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let dir = tools_dir.join("idrivedeck");
    let page = dir.join("page.txt");
    if DeckInstaller::is_open() {
        return show_page_again(&page, |url| {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
        });
    }
    // Said again in `DeckInstaller::start`, which counts. Here it saves the download.
    DeckInstaller::may_start()?;

    logger.info(LOG_SRC, format!("Looking for the newest installer of {REPO}..."));
    let installer = newest_installer(&github_releases(client, REPO, "the search for iDriveDeck").await?, OS)?;
    let (zip, sha256, _) =
        download_verified_with_client(client, &installer.url, &dir.join("installer.zip"), Some(&installer.sha256))
            .await?;
    logger.info(LOG_SRC, format!("{} is the file from GitHub (sha256 {sha256}).", installer.asset));

    let open = DeckInstaller::start()?;
    // The address of an earlier start leads nowhere.
    let _ = fs::remove_file(&page);
    let folder = dir.join("app");
    let program = tokio::task::spawn_blocking({
        let folder = folder.clone();
        move || unpack(&zip, &folder, program_path(OS, is_windows_arm64()))
    })
    .await
    .map_err(|e| format!("Archive extraction task failed: {e}"))??;
    let mut command = Command::new(&program);
    command.current_dir(&folder);
    start(open, command, &page).await?;
    logger.success(LOG_SRC, format!("Opened {}.", program.display()));

    Ok(opened(
        format!(
            "The iDriveDeck installer {} is open. Its page is in your browser. Press Quit there when you are done: until then this app does not install, remove, check or restart.",
            installer.version
        ),
        vec![format!("Asset: {}", installer.asset), format!("SHA-256: {sha256}")],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ssh::fake::block_on;
    use crate::units::own_work::{with_own_work, OwnWork};
    use serde_json::{json, Value};
    use std::io::Write;

    const SHA: &str = "1c5889ac64bbf62cabbf29c478627c59048c0cd692d4f3af337292eb7afd33d3";

    fn asset(tag: &str, name: &str, digest: Value) -> Value {
        json!({
            "name": name, "size": 1, "digest": digest,
            "browser_download_url": format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
        })
    }

    /// A release as the project makes them, with the files for both systems.
    fn release(version: &str) -> Value {
        let tag = format!("{TAG_START}{version}");
        let file = |system: &str| {
            asset(&tag, &format!("ID6Apps-Installer-v{version}-{system}.zip"), json!(format!("sha256:{SHA}")))
        };
        json!({
            "tag_name": tag, "name": null, "published_at": null, "prerelease": false, "draft": false,
            "html_url": "", "body": null,
            "assets": [asset(&tag, "iDriveDeck-payloads.zip", Value::Null), file("macOS"), file("Windows")],
        })
    }

    fn pick(releases: &[Value], os: &str) -> Result<Installer, String> {
        let releases: Vec<GhRelease> = serde_json::from_value(json!(releases)).unwrap();
        newest_installer(&releases, os)
    }

    fn version(releases: &[Value]) -> String {
        pick(releases, "macos").map_or_else(|e| e, |i| i.version.to_string())
    }

    fn with(mut release: Value, key: &str, value: Value) -> Value {
        release[key] = value;
        release
    }

    #[test]
    fn takes_the_newest_official_installer() {
        let list = [release("0.7.22"), release("0.8.1"), release("0.7.9")];
        for (os, system) in [("macos", "macOS"), ("windows", "Windows")] {
            let asset = format!("ID6Apps-Installer-v0.8.1-{system}.zip");
            let url = format!("https://github.com/inotbarnacle/iDriveDeck/releases/download/installer-v0.8.1/{asset}");
            let version = semver::Version::new(0, 8, 1);
            assert_eq!(pick(&list, os), Ok(Installer { version, asset, url, sha256: SHA.into() }));
        }
        assert!(pick(&list, "linux").unwrap_err().starts_with("GitHub has no iDriveDeck installer"));
        assert_eq!(version(&[release("0.8.9"), release("0.8.10")]), "0.8.10");
    }

    #[test]
    fn never_takes_a_withdrawn_or_unfinished_release() {
        let older = || release("0.7.22");
        for refused in [
            release("0.8.0"),
            release("0.8.0+1"),
            release("0.9.0-rc.1"),
            with(release("0.9.0"), "prerelease", json!(true)),
            with(release("0.9.0"), "draft", json!(true)),
            with(release("0.9.0"), "tag_name", json!("v0.9.0")),
            with(release("0.9.0"), "tag_name", json!("installer-vnext")),
            with(release("0.9.0"), "assets", json!([])),
            // The file of another version.
            with(release("0.9.0"), "assets", release("0.8.0")["assets"].clone()),
        ] {
            assert_eq!(version(&[refused.clone(), older()]), "0.7.22", "{refused}");
            assert!(version(&[refused]).starts_with("GitHub has no iDriveDeck installer"));
        }
    }

    #[test]
    fn a_file_that_cannot_be_checked_is_not_taken() {
        for digest in [Value::Null, json!(""), json!(SHA), json!("sha256:abc"), json!(format!("sha512:{SHA}")), json!(format!("sha256:{}", "g".repeat(64)))] {
            let mut newest = release("0.8.1");
            newest["assets"][1]["digest"] = digest.clone();
            // Nor an older one in its place.
            assert!(version(&[newest, release("0.7.22")]).starts_with("GitHub gives no SHA-256 for ID6Apps-"), "{digest}");
        }
        let mut elsewhere = release("0.8.1");
        elsewhere["assets"][1]["browser_download_url"] = json!("https://github.com/other/iDriveDeck/x.zip");
        assert!(version(&[elsewhere]).starts_with("GitHub gave an unexpected address"));
    }

    #[test]
    fn the_program_fits_the_processor() {
        for (answer, arm64) in [("12\r\n", true), ("12\r\n12\r\n", true), ("9\r\n", false), ("", false), ("x 12", false)] {
            assert_eq!(says_arm64(answer), arm64, "{answer}");
        }
        assert_eq!(program_path("windows", true), "arm64/ID6AppsInstaller.exe");
        assert_eq!(program_path("windows", false), "x64/ID6AppsInstaller.exe");
    }

    #[test]
    fn only_a_page_of_this_computer_is_opened() {
        assert_eq!(page_address("http://127.0.0.1:50123/0aF9/\nmore"), Some("http://127.0.0.1:50123/0aF9/"));
        for other in [
            "", "http://127.0.0.1:50123/0aF9", "http://127.0.0.1:50123//", "http://127.0.0.1:99999/0a/",
            "http://127.0.0.1:1@example.com/0a/", "http://127.0.0.1.example.com/0a/", "https://example.com/0a/",
            "http://127.0.0.1:50123/0a/../x/", "\nhttp://127.0.0.1:50123/0a/",
        ] {
            assert_eq!(page_address(other), None, "{other}");
        }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("idi-deck-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_with(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn unpacks_into_a_new_folder() {
        let dir = folder("unpack");
        let (zip, app, program) = (dir.join("installer.zip"), dir.join("app"), program_path("macos", false));
        zip_with(&zip, &[(program, "new"), ("README.md", "x")]);
        fs::create_dir_all(app.join("old")).unwrap();
        let unpacked = unpack(&zip, &app, program).unwrap();
        assert_eq!(fs::read_to_string(&unpacked).unwrap(), "new");
        assert!(!app.join("old").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&unpacked).unwrap().permissions().mode() & 0o111, 0o111);
        }
        // What is there stays if the new file is wrong.
        for files in [&[("README.md", "x")][..], &[(program, "x"), ("../out", "x")]] {
            zip_with(&zip, files);
            assert!(unpack(&zip, &app, program).is_err());
            assert!(unpacked.exists() && !dir.join("out").exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// A program that stands for the installer: writes `says` and runs until `dir/quit` is there, at most 10 s.
    #[cfg(unix)]
    fn stand_in(dir: &Path, says: &str) -> Command {
        let wait = "echo \"$1\"; i=0; while [ ! -e \"$0\" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done";
        let mut program = Command::new("sh");
        program.args(["-c", wait]).arg(dir.join("quit")).arg(says);
        program
    }

    #[cfg(unix)]
    #[test]
    fn the_exclusion_lasts_until_the_program_ends() {
        use crate::releases::catalog::UnitFamily;
        use crate::units::own_work::{Operation, Restarting};
        let dir = folder("open");
        let page = dir.join("page.txt");
        let address = "http://127.0.0.1:50123/0a/";
        with_own_work(OwnWork::NONE, || {
            block_on(start(DeckInstaller::start().unwrap(), stand_in(&dir, address), &page)).unwrap();
            assert!(Operation::start(UnitFamily::Nbtevo).err().unwrap().contains("iDriveDeck installer"));
            assert!(Restarting::start().err().unwrap().contains("iDriveDeck installer"));

            // Its page was closed. Without an address nothing is opened.
            let mut shown = String::new();
            let again = show_page_again(&page, |url| {
                shown = url.into();
                Ok(())
            });
            assert!(again.unwrap().message.contains("shown again") && shown == address);
            let error = show_page_again(&dir.join("none"), |_| panic!("nothing to open")).unwrap_err();
            assert!(error.contains("cannot be shown again (no address)"), "{error}");

            fs::write(dir.join("quit"), "").unwrap();
            let closed = Instant::now();
            while DeckInstaller::is_open() {
                assert!(closed.elapsed().as_secs() < 9);
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(Operation::start(UnitFamily::Nbtevo).is_ok() && Restarting::start().is_ok());

            // One that ends at once is not called open.
            let error = block_on(start(DeckInstaller::start().unwrap(), stand_in(&dir, ""), &page)).unwrap_err();
            assert!(error.contains("closed right after its start"), "{error}");
            let none = Command::new("/no/such/program");
            let error = block_on(start(DeckInstaller::start().unwrap(), none, &page)).unwrap_err();
            assert!(error.starts_with("Failed to launch the iDriveDeck installer"), "{error}");
            assert!(!DeckInstaller::is_open());
        });
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_downloaded_while_an_operation_runs() {
        use crate::releases::catalog::UnitFamily;
        use crate::units::own_work::Operation;
        let dir = folder("refused");
        let logger = Logger::new(dir.join("logs"));
        // A client that reaches nothing.
        let proxy = reqwest::Proxy::all("http://127.0.0.1:1").unwrap();
        let client = reqwest::Client::builder().proxy(proxy).build().unwrap();
        with_own_work(OwnWork::NONE, || {
            let open = || block_on(open_idrivedeck(&client, &dir, &logger)).unwrap_err();
            let operation = Operation::start(UnitFamily::Nbtevo).unwrap();
            assert!(open().starts_with("Not started: another installation"));
            drop(operation);
            assert!(open().starts_with("Cannot reach GitHub: "));
            assert!(!DeckInstaller::is_open() && !dir.join("idrivedeck").exists());
        });
        let _ = fs::remove_dir_all(&dir);
    }
}
