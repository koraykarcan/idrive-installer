//! Opens the official desktop installer of iDriveDeck by inotbarnacle: more menus for an NBT EVO with iDrive 6 and
//! for an EntryNav2.
//!
//! Its parts have different licenses, and the newest allows only to download and run the official builds (NOTICE.md).
//! So nothing of it is in this app, and nothing of it is installed by this app: its own program does that. It serves
//! a page on this computer, opens it in the browser, and ends with the Quit button there, which it refuses while it
//! works on the head unit. Closing the page does not end it, and neither does closing this app.

use crate::core::archive::{extract_archive_from_path, write_entries_to_dir};
use crate::core::http::download_verified_with_client;
use crate::core::logger::Logger;
use crate::releases::{github_releases, GhRelease};
use crate::units::own_work::DeckInstaller;
use crate::units::ssh_unlock::open_tool;
use crate::units::OperationResult;
use std::env::consts::OS;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOG_SRC: &str = "idrivedeck";
const REPO: &str = "inotbarnacle/iDriveDeck";
/// The folder in the tools folder, and the file in it with the address of the installer's page.
const FOLDER: &str = "idrivedeck";
const PAGE: &str = "page.txt";
const TAG_START: &str = "installer-v";
/// Withdrawn by its author: some NBT EVO units restarted again and again. Refused also if it comes back.
const WITHDRAWN: (u64, u64, u64) = (0, 8, 0);
/// The first start can take long, because the system checks a new program.
const START_TIMEOUT: Duration = Duration::from_secs(20);
/// How often an installer that was open before this app is asked whether it still is.
const ASK_EVERY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 2000 });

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
    let mut ask = Command::new("powershell");
    ask.args(["-NoProfile", "-NonInteractive", "-Command", "(Get-CimInstance Win32_Processor).Architecture"]);
    answer_within(ask, Duration::from_secs(10)).is_some_and(|answer| says_arm64(&answer))
}

/// What a program writes, if it ends in time.
fn answer_within(mut command: Command, limit: Duration) -> Option<String> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut output = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut answer = Vec::new();
        let _ = output.read_to_end(&mut answer);
        let _ = send.send(answer);
    });
    let answer = receive.recv_timeout(limit).ok();
    let _ = child.kill();
    let _ = child.wait();
    Some(String::from_utf8_lossy(&answer?).into_owned())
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
    // `parse` takes a sign too.
    let port = port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok();
    let valid = port && !secret.is_empty() && secret.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then_some(address)
}

fn read_address(page: &Path) -> Option<String> {
    page_address(&fs::read_to_string(page).ok()?).map(String::from)
}

/// Whether the installer answers at its address. Another program can have the port by now and gets the secret with this
/// request, so only an answer that names the installer counts. Asks this computer directly, without the proxy of the
/// user.
fn answers(address: &str) -> io::Result<bool> {
    let Some((host, path)) = address.strip_prefix("http://").and_then(|a| a.split_once('/')) else {
        return Ok(false);
    };
    let host: SocketAddr = host.parse().map_err(io::Error::other)?;
    // Windows needs about 2 seconds to say that nobody listens.
    let mut stream = TcpStream::connect_timeout(&host, Duration::from_secs(3))?;
    let (limit, started) = (Duration::from_secs(2), Instant::now());
    stream.set_read_timeout(Some(limit))?;
    stream.set_write_timeout(Some(limit))?;
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes())?;
    let (mut answer, mut part) = (Vec::new(), [0; 4096]);
    while answer.len() < 64 * 1024 && started.elapsed() < limit {
        let read = stream.read(&mut part)?;
        if read == 0 {
            break;
        }
        answer.extend_from_slice(&part[..read]);
        if answer.len() >= 13 && !answer.starts_with(b"HTTP/1.1 200 ") {
            break;
        }
        let text = String::from_utf8_lossy(&answer);
        if text.contains("ID6Apps") || text.contains("iDriveDeck") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Asks up to three times. One that is busy may miss a question, and taking it for closed would replace its files and
/// start a second one. If nobody listens at all, it is closed.
fn still_answers(mut ask: impl FnMut() -> io::Result<bool>) -> bool {
    for _ in 0..3 {
        match ask() {
            Ok(true) => return true,
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => return false,
            _ => {}
        }
    }
    false
}

/// Keeps an installer that this app did not start itself counted as open until it has stopped answering. Nobody
/// sees then whether it ended with Quit.
fn follow(open: DeckInstaller, address: &str) {
    while still_answers(|| answers(address)) {
        std::thread::sleep(ASK_EVERY);
    }
    open.end(true);
}

/// When this app starts. The file with the address is deleted after an end with Quit, so if it is there, nobody saw
/// such an end: the installer is still open, for example after an update of this app, or what it started may go on.
/// Everything waits from here on, and for longer if the installer answers.
pub fn find_open_installer(tools_dir: &Path, logger: &Logger) {
    let page = tools_dir.join(FOLDER).join(PAGE);
    if !page.exists() {
        return;
    }
    DeckInstaller::found().end(true);
    let logger = logger.clone();
    std::thread::spawn(move || match read_address(&page) {
        Some(address) if still_answers(|| answers(&address)) => {
            logger.warn(LOG_SRC, "The iDriveDeck installer is still open from before.");
            follow(DeckInstaller::found(), &address);
        }
        // Waiting once is enough. If the file stays, the next start of this app waits again, but not this one.
        _ => {
            logger.warn(LOG_SRC, "Nobody saw the iDriveDeck installer end with Quit. Waiting 5 minutes.");
            let _ = fs::remove_file(&page);
        }
    });
}

/// Whether an installer is open, also one that this app does not know yet.
async fn is_open(page: &Path) -> Result<bool, String> {
    let asked = Instant::now();
    loop {
        let Some(address) = read_address(page) else {
            return Ok(DeckInstaller::is_open());
        };
        let answers = tokio::task::spawn_blocking({
            let address = address.clone();
            move || still_answers(|| answers(&address))
        })
        .await
        .map_err(|e| format!("Asking the iDriveDeck installer failed: {e}"))?;
        match (DeckInstaller::is_open(), answers) {
            (true, true) => return Ok(true),
            (false, false) => return Ok(false),
            (false, true) => {
                let open = DeckInstaller::found();
                std::thread::spawn(move || follow(open, &address));
                return Ok(true);
            }
            // It has just ended.
            (true, false) if asked.elapsed() < Duration::from_secs(10) => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            (true, false) => return Ok(true),
        }
    }
}

/// Starts the program and waits until it has its page. Says whether that is there. Its output goes to a file and not
/// to this app: the program must not fail when this app is closed.
async fn start(
    open: DeckInstaller,
    mut program: Command,
    page: &Path,
    timeout: Duration,
) -> Result<bool, String> {
    let output = fs::File::create(page).map_err(|e| format!("Cannot write {}: {e}", page.display()))?;
    program.stdin(Stdio::null()).stdout(output).stderr(Stdio::null());
    let started = Instant::now();
    open_tool(program, "the iDriveDeck installer", {
        let page = page.to_path_buf();
        move |end| {
            let quit = end.is_ok_and(|status| status.success());
            // Without its page nobody could start anything in it. After a long time it may have had one.
            let may_go_on = !quit && (read_address(&page).is_some() || started.elapsed() >= timeout);
            // Otherwise the file stays for `find_open_installer`, if this app is closed before the wait is over.
            if !may_go_on {
                let _ = fs::remove_file(&page);
            }
            open.end(may_go_on);
        }
    })
    .inspect_err(|_| {
        let _ = fs::remove_file(page);
    })?;
    while started.elapsed() < timeout {
        if read_address(page).is_some() {
            return Ok(true);
        }
        if !DeckInstaller::is_open() {
            return Err("The iDriveDeck installer closed right after its start. Nothing was changed on the head unit. Your system or a virus scanner may have stopped it.".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(false)
}

fn show_page_again(page: &Path, open: impl FnOnce(&str) -> Result<(), String>) -> Result<OperationResult, String> {
    read_address(page).ok_or_else(|| "no address".to_string()).and_then(|address| open(&address)).map_err(|e| {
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
/// already, only shows its page again, which works without internet.
pub async fn open_idrivedeck(
    client: &reqwest::Client,
    tools_dir: &Path,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let dir = tools_dir.join(FOLDER);
    let page = dir.join(PAGE);
    if is_open(&page).await? {
        return show_page_again(&page, |url| {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
        });
    }
    // Said again in `DeckInstaller::start`, which counts. Here it saves the download.
    DeckInstaller::may_start()?;

    logger.info(LOG_SRC, format!("Looking for the newest installer of {REPO}..."));
    let installer = newest_installer(&github_releases(client, REPO, "the search for iDriveDeck").await?, OS)?;
    let program = || program_path(OS, is_windows_arm64());
    open_installer(client, &installer, &dir, program, START_TIMEOUT, logger).await
}

/// `program` says where the program is in the zip file. That can take a while, so nothing is kept away during it.
async fn open_installer(
    client: &reqwest::Client,
    installer: &Installer,
    dir: &Path,
    program: impl FnOnce() -> &'static str + Send + 'static,
    timeout: Duration,
    logger: &Logger,
) -> Result<OperationResult, String> {
    let (zip, sha256, _) =
        download_verified_with_client(client, &installer.url, &dir.join("installer.zip"), Some(&installer.sha256))
            .await?;
    logger.info(LOG_SRC, format!("{} is the file from GitHub (sha256 {sha256}).", installer.asset));
    let program =
        tokio::task::spawn_blocking(program).await.map_err(|e| format!("Asking for the processor failed: {e}"))?;

    let open = DeckInstaller::start()?;
    // Nothing answers at the address of an earlier start, see `is_open`.
    let _ = fs::remove_file(dir.join(PAGE));
    let folder = dir.join("app");
    let program = tokio::task::spawn_blocking(move || unpack(&zip, &folder, program))
        .await
        .map_err(|e| format!("Archive extraction task failed: {e}"))??;
    let mut command = Command::new(&program);
    // Not its own folder: that is replaced before the next start, which Windows refuses for a folder in use.
    command.current_dir(dir);
    let has_page = start(open, command, &dir.join(PAGE), timeout).await?;
    logger.success(LOG_SRC, format!("Opened {}.", program.display()));

    let details = vec![format!("Asset: {}", installer.asset), format!("SHA-256: {sha256}")];
    let version = &installer.version;
    if !has_page {
        let message = format!("The iDriveDeck installer {version} was started, but this app does not see its page yet. If no page opens in your browser, end ID6AppsInstaller in Activity Monitor or Task Manager. While it is open, this app does not install, remove or restart.");
        return Ok(OperationResult { verified: false, ..opened(message, details) });
    }
    Ok(opened(
        format!("The iDriveDeck installer {version} is open. Its page is in your browser. Press Quit there when you are done: until then this app does not install, remove or restart."),
        details,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ssh::fake::block_on;
    use crate::units::own_work::{with_own_work, DeckState, OwnWork};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use serde_json::{json, Value};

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
            "", "http://127.0.0.1:50123/0aF9", "http://127.0.0.1:50123//", "http://127.0.0.1:99999/0a/", "http://127.0.0.1:+80/0a/", "http://127.0.0.1:/0a/",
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

    /// A program that stands for the installer: writes `says`, runs until `dir/quit` is there, at most 10 s, and
    /// ends with the code in it.
    #[cfg(unix)]
    fn stand_in(dir: &Path, says: &str) -> Command {
        let wait = "echo \"$1\"; i=0; while [ ! -s \"$0\" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; exit $(cat \"$0\")";
        let mut program = Command::new("sh");
        program.args(["-c", wait]).arg(dir.join("quit")).arg(says);
        program
    }

    fn wait_until(done: impl Fn() -> bool) {
        let asked = Instant::now();
        while !done() {
            assert!(asked.elapsed().as_secs() < 9);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for_the_end() -> DeckState {
        wait_until(|| !DeckInstaller::is_open());
        DeckInstaller::state()
    }

    #[cfg(unix)]
    const LONG: Duration = Duration::from_secs(9);

    #[cfg(unix)]
    #[test]
    fn the_exclusion_lasts_until_the_program_ends() {
        use crate::releases::catalog::UnitFamily;
        use crate::units::own_work::{Operation, Restarting};
        let dir = folder("open");
        let page = dir.join(PAGE);
        let address = "http://127.0.0.1:50123/0a/";
        with_own_work(OwnWork::NONE, || {
            let run = |program, timeout| block_on(start(DeckInstaller::start().unwrap(), program, &page, timeout));
            assert_eq!(run(stand_in(&dir, address), LONG), Ok(true));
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

            // Its Quit button ends it with 0.
            fs::write(dir.join("quit"), "0").unwrap();
            assert_eq!(wait_for_the_end(), DeckState::Closed);
            assert!(Operation::start(UnitFamily::Nbtevo).is_ok() && Restarting::start().is_ok());
            // So the next start of this app has nothing to wait for.
            assert!(!page.exists());

            // One that ends at once is not called open, and nobody has to wait after it.
            fs::write(dir.join("quit"), "1").unwrap();
            let error = run(stand_in(&dir, ""), LONG).unwrap_err();
            assert!(error.contains("closed right after its start"), "{error}");
            assert!(DeckInstaller::state() == DeckState::Closed && !page.exists());
            let error = run(Command::new("/no/such/program"), LONG).unwrap_err();
            assert!(error.starts_with("Failed to launch the iDriveDeck installer"), "{error}");
            assert!(DeckInstaller::state() == DeckState::Closed && !page.exists());
        });
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn after_an_end_without_quit_everything_waits() {
        let tools = folder("killed");
        let logger = Logger::new(tools.join("logs"));
        let dir = tools.join(FOLDER);
        fs::create_dir_all(&dir).unwrap();
        let page = dir.join(PAGE);
        // Ended from outside, or after so long that it may have been used without this app seeing its page.
        for (says, timeout) in [("http://127.0.0.1:50123/0a/", LONG), ("", Duration::from_millis(50))] {
            with_own_work(OwnWork::NONE, || {
                let _ = fs::remove_file(dir.join("quit"));
                let has_page = block_on(start(DeckInstaller::start().unwrap(), stand_in(&dir, says), &page, timeout));
                assert_eq!(has_page, Ok(!says.is_empty()));
                fs::write(dir.join("quit"), "137").unwrap();
                assert_eq!(wait_for_the_end(), DeckState::Lost, "{says:?}");
            });
            // This app is started again before the wait is over, and once more later.
            for state in [DeckState::Lost, DeckState::Closed] {
                with_own_work(OwnWork::NONE, || {
                    find_open_installer(&tools, &logger);
                    assert_eq!(DeckInstaller::state(), state, "{says:?}");
                    wait_until(|| !page.exists());
                });
            }
        }
        let _ = fs::remove_dir_all(&tools);
    }

    /// A server on this computer that answers every request with `answer` until `stop` is set.
    fn serve(answer: Vec<u8>) -> (String, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            for link in listener.incoming() {
                let mut link = link.unwrap();
                // Dropping the listener too: from then on the port refuses.
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let _ = link.read(&mut [0; 4096]);
                let _ = link.write_all(&answer);
            }
        });
        (host, stop)
    }

    fn http(status: &str, body: &[u8]) -> Vec<u8> {
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        [head.as_bytes(), body].concat()
    }

    #[test]
    fn only_the_installer_itself_answers() {
        let title = b"<title>ID6Apps Installer</title>";
        for (answer, installer) in [
            (http("200 OK", title), true),
            (http("200 OK", b"<title>Another program</title>"), false),
            (http("404 Not Found", title), false),
            (http("302 Found\r\nLocation: /iDriveDeck", title), false),
            (vec![], false),
        ] {
            let (host, _) = serve(answer.clone());
            let address = format!("http://{host}/0a/");
            assert_eq!(still_answers(|| answers(&address)), installer, "{}", String::from_utf8_lossy(&answer));
        }
        // One that takes the connection and says nothing.
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let asked = Instant::now();
        assert!(answers(&format!("http://{}/0a/", silent.local_addr().unwrap())).is_err());
        assert!(asked.elapsed() < Duration::from_secs(6));
    }

    #[test]
    fn nobody_is_asked_again_where_nobody_listens() {
        let asked = |answers: &[io::Result<bool>]| {
            let mut answers = answers.iter();
            let open = still_answers(|| match answers.next().unwrap() {
                Ok(answer) => Ok(*answer),
                Err(e) => Err(e.kind().into()),
            });
            (open, answers.len())
        };
        let failed = |kind: io::ErrorKind| Err(io::Error::from(kind));
        // Whether it is open, and how many answers were left.
        assert_eq!(asked(&[failed(io::ErrorKind::ConnectionRefused), Ok(true), Ok(true)]), (false, 2));
        assert_eq!(asked(&[failed(io::ErrorKind::TimedOut), Ok(false), Ok(true)]), (true, 0));
        assert_eq!(asked(&[failed(io::ErrorKind::WouldBlock), Ok(false), Ok(false)]), (false, 0));

        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let error = answers(&format!("http://{closed}/0a/")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
    }

    #[test]
    fn an_installer_from_before_this_app_started_still_counts() {
        use crate::releases::catalog::UnitFamily;
        use crate::units::own_work::Operation;
        let tools = folder("before");
        let logger = Logger::new(tools.join("logs"));
        let page = tools.join(FOLDER).join(PAGE);
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        let (host, stop) = serve(http("200 OK", b"iDriveDeck"));
        let address = format!("http://{host}/0a/");

        with_own_work(OwnWork::NONE, || {
            find_open_installer(&tools, &logger);
            assert_eq!(DeckInstaller::state(), DeckState::Closed, "no page, nothing to ask");

            fs::write(&page, format!("{address}\n")).unwrap();
            find_open_installer(&tools, &logger);
            // At once, before it has answered, only what is known is said.
            let refused = || Operation::start(UnitFamily::Entrynav2).err().unwrap();
            assert!(refused().contains("iDriveDeck installer"));
            wait_until(DeckInstaller::is_open);
            assert!(refused().contains("is still open"));
            assert_eq!(block_on(is_open(&page)), Ok(true));
            assert!(page.exists());
            stop.store(true, Ordering::SeqCst);
            // Nobody saw how it ended.
            assert_eq!(wait_for_the_end(), DeckState::Lost);
        });

        // Opened by another window of this app: seen when the user wants to open one.
        let (host, stop) = serve(http("200 OK", b"iDriveDeck"));
        with_own_work(OwnWork::NONE, || {
            fs::write(&page, format!("http://{host}/0a/")).unwrap();
            assert_eq!(block_on(is_open(&page)), Ok(true));
            assert!(DeckInstaller::is_open());
            stop.store(true, Ordering::SeqCst);
            assert_eq!(wait_for_the_end(), DeckState::Lost);
        });

        // It ended while this app was closed: everything waits once.
        with_own_work(OwnWork::NONE, || {
            assert!(page.exists());
            find_open_installer(&tools, &logger);
            let refused = Operation::start(UnitFamily::Entrynav2).err().unwrap();
            assert!(refused.contains("did not see the iDriveDeck installer end with Quit"), "{refused}");
            wait_until(|| !page.exists());
            assert_eq!(DeckInstaller::state(), DeckState::Lost);
        });
        with_own_work(OwnWork::NONE, || {
            find_open_installer(&tools, &logger);
            assert_eq!(DeckInstaller::state(), DeckState::Closed);
        });

        // Something that cannot be deleted: a wait that ends, and nothing that counts as open.
        fs::create_dir(&page).unwrap();
        with_own_work(OwnWork::NONE, || {
            find_open_installer(&tools, &logger);
            assert_eq!(DeckInstaller::state(), DeckState::Lost);
            std::thread::sleep(Duration::from_millis(300));
            assert!(page.exists() && !DeckInstaller::is_open());
            assert_eq!(block_on(is_open(&page)), Ok(false));
        });
        let _ = fs::remove_dir_all(&tools);
    }

    #[cfg(unix)]
    #[test]
    fn the_question_for_the_processor_has_an_end() {
        let sh = |script: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            command
        };
        assert_eq!(answer_within(sh("echo 12"), LONG).as_deref(), Some("12\n"));
        let asked = Instant::now();
        assert_eq!(answer_within(sh("echo 12; sleep 5; echo"), Duration::from_millis(200)), None);
        // Another program that it started keeps the output open.
        assert_eq!(answer_within(sh("sleep 5 & exit 0"), Duration::from_millis(200)), None);
        assert_eq!(answer_within(Command::new("/no/such/program"), LONG), None);
        assert!(asked.elapsed() < Duration::from_secs(4));
    }

    #[cfg(unix)]
    #[test]
    fn only_the_file_with_the_right_sha_256_is_opened() {
        const PROGRAM: &str = "bin/installer";
        let dir = folder("digest");
        let logger = Logger::new(dir.join("logs"));
        let zip = dir.join("served.zip");
        // Says where it runs, and that it runs at all.
        zip_with(&zip, &[(PROGRAM, "#!/bin/sh\npwd > \"$(dirname \"$0\")/../../started\"\n[ -e silent ] || echo http://127.0.0.1:1/0a/\nsleep 1\n")]);
        let body = fs::read(&zip).unwrap();
        let sha256 = crate::core::http::sha256_hex(&body);
        let (host, _) = serve(http("200 OK", &body));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let open = |sha256: &str, timeout| {
            let installer = Installer {
                version: semver::Version::new(0, 8, 1),
                asset: "a.zip".into(),
                url: format!("http://{host}/a.zip"),
                sha256: sha256.into(),
            };
            let program = || {
                // The question for the processor can take long. Nothing is kept away during it.
                assert!(!DeckInstaller::is_open());
                PROGRAM
            };
            block_on(open_installer(&client, &installer, &dir, program, timeout, &logger))
        };
        with_own_work(OwnWork::NONE, || {
            let error = open(SHA, LONG).unwrap_err();
            assert!(error.starts_with("SHA-256 mismatch for "), "{error}");
            assert!(!dir.join("app").exists() && !dir.join("started").exists() && !DeckInstaller::is_open());

            let message = open(&sha256, LONG).unwrap().message;
            assert!(message.contains("0.8.1 is open. Its page is in your browser."), "{message}");
            // Not in the folder that is replaced before the next start.
            let runs_in = fs::read_to_string(dir.join("started")).unwrap();
            assert_eq!(Path::new(runs_in.trim()), dir.canonicalize().unwrap());
            assert_eq!(wait_for_the_end(), DeckState::Closed);

            fs::write(dir.join("silent"), "").unwrap();
            let result = open(&sha256, Duration::from_millis(300)).unwrap();
            assert!(result.message.contains("does not see its page yet") && !result.verified, "{}", result.message);
            assert_eq!(wait_for_the_end(), DeckState::Closed);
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
