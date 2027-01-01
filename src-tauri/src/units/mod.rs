pub mod cic;
pub mod entrynav2;
pub mod entrynav2_job;
pub mod idrivedeck;
pub mod nbt;
pub mod nbt_check;
pub mod nbt_ssh;
pub mod nbtevo;
pub mod nbtevo_id4;
pub mod own_work;
pub mod reboot;
pub mod ssh_unlock;
pub mod unit_logs;

use crate::core::ssh::{ExecOutput, SshAuth, SshSession};
use crate::releases::catalog::UnitFamily;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitProbeResult {
    pub detected_unit: Option<UnitFamily>,
    pub matches_expected: bool,
    pub os_info: String,
    pub arch: String,
    pub host_key_fingerprint: String,
    pub free_space_mb: Option<u64>,
    pub existing_install: Option<String>,
    pub warnings: Vec<String>,
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationResult {
    pub success: bool,
    pub message: String,
    pub verified: bool,
    pub requires_reboot: bool,
    pub host_key_fingerprint: Option<String>,
    pub details: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SshConnectionParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub expected_host_key: Option<String>,
}

impl std::fmt::Debug for SshConnectionParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshConnectionParams")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("password", &"<redacted>")
            .field("expected_host_key", &self.expected_host_key)
            .finish()
    }
}

impl From<&SshConnectionParams> for SshAuth {
    fn from(p: &SshConnectionParams) -> Self {
        Self {
            host: p.host.clone(),
            port: p.port,
            user: p.user.clone(),
            password: p.password.clone(),
            expected_host_key: p.expected_host_key.clone(),
        }
    }
}

pub(crate) fn safe_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub(crate) fn parse_df_avail_kb(output: &str) -> Option<u64> {
    for line in output.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if let Some(pct_idx) = cols.iter().position(|c| {
            c.strip_suffix('%')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }) {
            if pct_idx >= 1 {
                if let Ok(kb) = cols[pct_idx - 1].parse::<u64>() {
                    return Some(kb);
                }
            }
        }
    }
    None
}

/// The available space on the file system that is mounted at `mount`, from `df -k`.
pub(crate) fn parse_df_mount_kb(output: &str, mount: &str) -> Option<u64> {
    output.lines().find_map(|line| match line.split_whitespace().collect::<Vec<_>>()[..] {
        [_, _, _, available, percent, at] if percent.ends_with('%') && at.trim_end_matches('/') == mount => {
            available.parse().ok()
        }
        _ => None,
    })
}

/// The unused space on `/` of a Linux unit, from `df -k`: size minus used. ext4 keeps blocks for root that
/// `Available` leaves out: it says 0 on units with more than 200 MB left. None if the numbers make no sense.
pub(crate) fn parse_df_root_kb(output: &str) -> Option<u64> {
    // BusyBox puts a long device name on its own line, but the numbers and the folder stay together.
    let row = output.lines().rfind(|l| l.split_whitespace().last() == Some("/"))?;
    let columns: Vec<&str> = row.split_whitespace().collect();
    let [.., size, used, available, percent, _] = columns[..] else {
        return None;
    };
    let (size, used, available) =
        (size.parse::<u64>().ok()?, used.parse::<u64>().ok()?, available.parse::<u64>().ok()?);
    if available > size || !percent.ends_with('%') {
        return None;
    }
    size.checked_sub(used)
}

/// Where hu-jacinto sees the files of hu-omap, the board of an NBT EVO that runs iDrive.
pub(crate) const OMAP: &str = "/net/hu-omap";

/// Printed last by the scripts that identify a unit.
pub(crate) const ANSWER_END: &str = "IDI_ANSWER_END";

/// A unit that is shutting down can kill such a script. What is missing then says nothing about the unit.
pub(crate) fn complete_answer(out: ExecOutput) -> Result<ExecOutput, String> {
    if out.exit_code == 0 && out.stdout.trim_end().lines().last() == Some(ANSWER_END) {
        return Ok(out);
    }
    Err(format!(
        "The head unit gave no complete answer (exit {}). It may be starting or shutting down: \
         wait 2 minutes and try again. Nothing was written.",
        out.exit_code
    ))
}

/// Why no usable unit was found.
#[derive(Debug)]
pub enum NoTarget {
    /// The unit did not answer, or not completely. It can still be the right one.
    NoAnswer(String),
    /// The answer shows another unit, or one that cannot be identified yet.
    WrongUnit(String),
}

impl From<NoTarget> for String {
    fn from(why: NoTarget) -> Self {
        match why {
            NoTarget::NoAnswer(message) | NoTarget::WrongUnit(message) => message,
        }
    }
}

pub(crate) fn detect_python3() -> Option<String> {
    let candidates: &[&str] = if cfg!(windows) {
        &["py", "python", "python3"]
    } else {
        &["python3", "python"]
    };
    for &bin in candidates {
        let ok = std::process::Command::new(bin)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(bin.to_string());
        }
    }
    None
}

/// Probes the connected head unit over SSH (read-only) to identify EntryNav2 / NBT / NBT EVO
/// and prevent installing a package onto the wrong head unit family.
pub async fn probe_ssh_unit(
    session: &SshSession,
    expected: UnitFamily,
) -> Result<UnitProbeResult, NoTarget> {
    probe_unit(session, Some(expected)).await
}

/// Same read-only probe for users who do not know which head unit they have.
/// `matches_expected` is true when the unit is one this app supports.
pub async fn identify_ssh_unit(session: &SshSession) -> Result<UnitProbeResult, NoTarget> {
    probe_unit(session, None).await
}

fn detect_arch(uname: &str) -> &'static str {
    let lower = uname.to_ascii_lowercase();
    if lower.contains("arm") || lower.contains("aarch") {
        "armhf"
    } else if lower.contains("x86") || lower.contains("i686") || lower.contains("i386") {
        "x86"
    } else {
        "unknown"
    }
}

/// The HMI partition is not mounted yet, or a caller that needs iDrive 5 or 6 meets iDrive 4.
pub(crate) const EVO_NEEDS_ID5: &str = "This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). \
     iDrive 4 has a page of its own here: NBT EVO iDrive 4. If the head unit was only just switched on, wait 2 minutes and check again. \
     Nothing was written.";

/// The same unit on the page for iDrive 4.
const EVO_NEEDS_ID4: &str = "The iDrive 4 software of this NBT EVO was not found. If the head unit was only just switched on, \
     wait 2 minutes and check again. Nothing was written.";

pub(crate) fn still_starting(node: &str) -> String {
    format!(
        "Could not tell yet whether this is an NBT or an NBT EVO (node {node}: no hu-intel and no hu-omap board seen). \
         Wait until iDrive has fully started (about 2 minutes after ignition) and try again. Nothing was written."
    )
}

/// The QNX board that answered, e.g. "hu-jacinto"; empty for other systems.
fn qnx_node(text: &str) -> String {
    let uname = text.lines().next().unwrap_or_default().to_ascii_lowercase();
    let mut words = uname.split_whitespace();
    match (words.next(), words.next()) {
        (Some("qnx"), Some(node)) => node.split('.').next().unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

/// Only NBT EVO has a `hu-omap` board. Its packages need the HMI folder of iDrive 5/6 there, or that of iDrive 4.
fn is_evo_without_hmi(text: &str) -> bool {
    let node = qnx_node(text);
    !node.is_empty() && !["HAS_ID5", "HAS_ID4"].iter().any(|m| text.contains(m)) && (node == "hu-omap" || text.contains("HAS_OMAP"))
}

/// NBT and NBT EVO both have a `hu-jacinto` board, so without the second board it can be either.
fn is_still_starting(text: &str) -> bool {
    qnx_node(text) == "hu-jacinto" && !["HAS_ID5", "HAS_ID4", "HAS_OMAP", "HAS_INTEL"].iter().any(|m| text.contains(m))
}

/// Decides the head unit family from the probe output (`uname -a` on the first line, then markers).
fn detect_family(text: &str) -> Option<UnitFamily> {
    let uname = text.lines().next().unwrap_or_default().to_ascii_lowercase();
    let arch = detect_arch(&uname);
    if uname.contains("linux") && arch == "armhf" && text.contains("HAS_EN2") {
        Some(UnitFamily::Entrynav2)
    } else if uname.contains("qnx") && text.contains("HAS_ID5") {
        Some(UnitFamily::Nbtevo)
    } else if uname.contains("qnx") && text.contains("HAS_ID4") {
        Some(UnitFamily::NbtevoId4)
    } else if is_evo_without_hmi(text) || is_still_starting(text) {
        None
    } else if uname.contains("qnx")
        // Only NBT has a `hu-intel` board. The HMI data can be there and not on the board that answers.
        && (text.contains("HAS_NBT_RW") || text.contains("HAS_INTEL") || arch == "x86")
    {
        Some(UnitFamily::Nbt)
    } else {
        None
    }
}

/// Why the unit does not fit, for the user.
fn unit_warning(text: &str, expected: Option<UnitFamily>, detected: Option<UnitFamily>) -> Option<String> {
    if is_evo_without_hmi(text) {
        return Some(if expected == Some(UnitFamily::NbtevoId4) { EVO_NEEDS_ID4 } else { EVO_NEEDS_ID5 }.into());
    }
    let want = expected.filter(|want| detected != Some(*want))?;
    let first_line = text.lines().next().unwrap_or("unknown").trim();
    Some(format!(
        "Unit mismatch: expected {want:?}, detected {detected:?} ({first_line}). Installation will be blocked to protect the head unit."
    ))
}

/// The packages on the unit, from the folders that the probe lists. NBT-AAD on an NBT EVO uses `/opt/aa` too,
/// so that name says something only together with the unit.
fn existing_install(text: &str, detected: Option<UnitFamily>) -> Option<&'static str> {
    let has = |folder: &str| text.lines().any(|l| l.trim() == folder);
    if detected == Some(UnitFamily::Entrynav2) {
        return match (has("/opt/carplay"), has("/opt/aa")) {
            (true, true) => Some("EntryNav2 Apple CarPlay and Android Auto detected"),
            (true, false) => Some("EntryNav2 Apple CarPlay detected"),
            (false, true) => Some("EntryNav2 Android Auto detected"),
            (false, false) => None,
        };
    }
    if detected == Some(UnitFamily::NbtevoId4) {
        let ours = [nbtevo_id4::AA_FOLDER, nbtevo_id4::CARPLAY_FOLDER];
        return ours
            .iter()
            .any(|folder| has(&format!("{OMAP}{}/{folder}/{folder}.manifest", nbtevo_id4::PLUGINS)))
            .then_some("NBT EVO iDrive 4 CarPlay/AA detected");
    }
    if text.contains("NbtAndroidAutoRT") {
        Some("NBT CarPlay/AA detected")
    } else if text.lines().any(|l| l.trim().ends_with("/NbtAad")) || (detected == Some(UnitFamily::Nbtevo) && has("/opt/aa")) {
        Some("NBT-AAD detected")
    } else {
        None
    }
}

async fn probe_unit(
    session: &SshSession,
    expected: Option<UnitFamily>,
) -> Result<UnitProbeResult, NoTarget> {
    // On iDrive 4 the disk for the package is on the other board, so `df` runs there too.
    let cmd = "uname -a; echo '---MARKER---'; ID4=/net/hu-omap/fs/sda0/opt/hmi/ID4; P4=/net/hu-omap/fs/sda1/opt/hmi/data/ID4/Plugins; \
        [ -d $ID4 ] && echo 'HAS_ID4'; ([ -d /opt/hmi/ID5 ] || [ -d /net/hu-omap/fs/sda0/opt/hmi/ID5 ] || [ -d /var/opt/hmi/data/ID5 ]) && echo 'HAS_ID5'; \
        [ -d /net/hu-omap ] && echo 'HAS_OMAP'; \
        ls -d /net/hu-intel* >/dev/null 2>&1 && echo 'HAS_INTEL'; \
        [ -d /fs/sda0/opt/hmi ] && echo 'HAS_SDA0_HMI'; \
        [ -d /var/opt/hmi/data/rw ] && echo 'HAS_NBT_RW'; \
        ([ -e /lib/ld-linux-armhf.so.3 ] && [ -d /opt/hmi ]) && echo 'HAS_EN2'; \
        ls -d /var/opt/hmi/data/rw/NbtAndroidAutoRT /opt/hmi/ID5/data/ro/Plugins/NbtAad /var/opt/hmi/data/ID5/Plugins/NbtAad /opt/aa /opt/carplay $P4/NbtAad4/NbtAad4.manifest $P4/NbtCarPlay4/NbtCarPlay4.manifest 2>/dev/null; \
        echo '---ID4---'; [ -d $ID4 ] && { cat /net/hu-omap/fs/sda0/opt/sys/etc/nbt_version.txt; echo; on -f /net/hu-omap df -k; } 2>/dev/null; \
        echo '---DF---'; df -k /var/opt /fs/sda0 / 2>/dev/null | tail -n 3; echo IDI_ANSWER_END";

    let out = session
        .exec(cmd, Duration::from_secs(20))
        .await
        .and_then(complete_answer)
        .map_err(NoTarget::NoAnswer)?;
    let text = out.stdout;
    if is_still_starting(&text) {
        return Err(NoTarget::WrongUnit(still_starting(&qnx_node(&text))));
    }
    let first_line = text.lines().next().unwrap_or("unknown").trim().to_string();
    let arch = detect_arch(&first_line).to_string();
    let detected = detect_family(&text);

    let matches_expected = match expected {
        Some(want) => detected == Some(want),
        None => detected.is_some(),
    };
    let mut warnings: Vec<String> = unit_warning(&text, expected, detected).into_iter().collect();

    let id4 = text.split("---ID4---").nth(1).and_then(|rest| rest.split("---DF---").next()).unwrap_or_default();
    if detected == Some(UnitFamily::NbtevoId4) {
        warnings.extend(nbtevo_id4::untried_software(nbtevo_id4::software_name(id4)));
    }

    let df = text.split("---DF---").nth(1);
    let free_kb = match detected {
        Some(UnitFamily::Entrynav2) => df.and_then(parse_df_root_kb),
        Some(UnitFamily::NbtevoId4) => parse_df_mount_kb(id4, nbtevo_id4::DISK),
        _ => df.and_then(parse_df_avail_kb),
    };
    let free_space_mb = free_kb.map(|kb| kb / 1024);
    if let Some(mb) = free_space_mb {
        // The package for iDrive 4 is small, and so is the disk it goes to.
        if mb < if detected == Some(UnitFamily::NbtevoId4) { 12 } else { 40 } {
            warnings.push(format!("Low free space on head unit: {mb} MB available."));
        }
    }

    let existing_install = existing_install(&text, detected).map(String::from);

    Ok(UnitProbeResult {
        detected_unit: detected,
        matches_expected,
        os_info: first_line,
        arch,
        host_key_fingerprint: session.host_key_fingerprint.clone(),
        free_space_mb,
        existing_install,
        warnings,
        details: vec![format!("Host key: {}", session.host_key_fingerprint)],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ssh::fake::{block_on, connect, done};

    fn probe_answer(code: u32, answer: &'static str) -> Result<UnitProbeResult, String> {
        block_on(async {
            let (session, _) = connect(move |_| done(code, answer)).await;
            Ok(probe_ssh_unit(&session, UnitFamily::Nbt).await?)
        })
    }

    #[test]
    fn a_cut_probe_is_an_error_and_not_another_unit() {
        for (code, cut) in [
            (143, ""),
            (128, "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW\n"),
            (0, "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW\n"),
            (143, "QNX hu 6.5.0 x86pc x86\n---MARKER---\nIDI_ANSWER_END\n"),
            // The command line itself, and not its answer.
            (0, "uname -a; echo '---MARKER---'; echo IDI_ANSWER_END\n"),
        ] {
            let error = probe_answer(code, cut).unwrap_err();
            assert!(error.starts_with(&format!("The head unit gave no complete answer (exit {code}).")), "{error}");
        }
    }

    #[test]
    fn a_complete_probe_gives_the_unit_and_its_free_space() {
        let with_df = "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW\n---DF---\n\
            /dev/hd0t177 2048000 1024000 1024000 50% /var/opt/\nIDI_ANSWER_END\n";
        let probe = probe_answer(0, with_df).unwrap();
        assert!(probe.matches_expected);
        assert_eq!((probe.free_space_mb, probe.warnings.len()), (Some(1000), 0));

        let without_df = "QNX hu 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW\n---DF---\nIDI_ANSWER_END\n";
        assert_eq!(probe_answer(0, without_df).unwrap().free_space_mb, None);
    }

    #[test]
    fn reads_the_available_space() {
        let df = |row: &str| parse_df_avail_kb(&format!("Filesystem 1K-blocks Used Available Use% Mounted on\n{row}\n"));
        assert_eq!(df("/dev/mmcblk0p2 512000 300000 212000 59% /"), Some(212_000));
        assert_eq!(df("/dev/mapper/very-long-root-device\n 512000 300000 65536 87% /"), Some(65_536));
    }

    /// `df` of real units, from EntryNav2-CarPlay issue 90.
    #[test]
    fn space_reserved_for_root_is_free() {
        const DF: &str = "Filesystem           1K-blocks      Used Available Use% Mounted on\n";
        let free = |row: &str| parse_df_root_kb(&format!("{DF}{row}\n"));
        assert_eq!(free("/dev/root              4932636   4664236         0 100% /"), Some(268_400));
        assert_eq!(free("/dev/root             4932636   4871600         0 100% /"), Some(61_036));
        assert_eq!(free("/dev/mapper/a-long-name\n                        500000    500000         0 100% /"), Some(0));
        assert_eq!(free("/dev/mapper/a-long-name\n                        500000    400000     75000  84% /"), Some(100_000));
        // The last file system is the one that counts, and nothing comes from the others.
        let other = "/dev/sda1 900000 100000 800000 11% /fs/sda0\n";
        assert_eq!(free(&format!("{other}/dev/mapper/a-long-name\n 500000 400000 75000 84% /")), Some(100_000));
        for nonsense in [
            "overlay 267582456 18010569053857272 3632435694 0% /",
            "/dev/x 500000 500001 0 100% /",
            "/dev/x 500000 400000 500001 84% /",
            "/dev/x - - 7000 50% /",
            "/dev/x 500000 400000 - 84% /",
            "/dev/x 400000 75000 84% /",
            "/dev/mapper/a-long-name\n 400000 75000 84% /",
            "/dev/mapper/a-long-name\n /",
            "/dev/x 500000 400000 75000 84%",
            "df: /: can't find mount point",
            "",
        ] {
            assert_eq!(free(nonsense), None, "{nonsense}");
            assert_eq!(free(&format!("{other}{nonsense}")), None, "{nonsense}");
        }
    }

    #[test]
    fn the_probe_counts_the_reserve_only_on_entrynav2() {
        const EN2: &str = "Linux xse-j6-apn-entryevo 3.12.25-FR21.0 #1 SMP PREEMPT armv7l GNU/Linux\n---MARKER---\nHAS_EN2";
        const NBT: &str = "QNX hu-intel 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW";
        const EVO: &str = "QNX hu-omap 6.5.0 OMAP armle\n---MARKER---\nHAS_ID5";
        let probe = |family: UnitFamily, unit: &str, rows: &str| {
            let answer = format!("{unit}\n---DF---\n{rows}\nIDI_ANSWER_END\n");
            block_on(async {
                let (session, _) = connect(move |_| done(0, &answer)).await;
                let probe = probe_ssh_unit(&session, family).await.unwrap();
                assert!(probe.matches_expected);
                (probe.free_space_mb, probe.warnings)
            })
        };
        let low = |mb: u64| (Some(mb), vec![format!("Low free space on head unit: {mb} MB available.")]);
        let en2 = |rows: &str| probe(UnitFamily::Entrynav2, EN2, rows);
        assert_eq!(en2("/dev/root 4932636 4664236 0 100% /"), (Some(262), vec![]));
        assert_eq!(en2("/dev/root 4932636 4871600 0 100% /"), (Some(59), vec![]));
        assert_eq!(en2("/dev/x 900000 100000 800000 11% /var/opt\n/dev/root\n 4932636 4891676 0 100% /"), (Some(40), vec![]));
        assert_eq!(en2("/dev/root 4932636 4891677 0 100% /"), low(39));
        assert_eq!(en2("/dev/root 4932636 4916252 0 100% /"), low(16));
        assert_eq!(en2("/dev/x 900000 100000 800000 11% /var/opt\n/dev/root - - - 100% /"), (None, vec![]));

        for (family, unit) in [(UnitFamily::Nbt, NBT), (UnitFamily::Nbtevo, EVO)] {
            assert_eq!(probe(family, unit, "/dev/hd0t177 2048000 1024000 40960 97% /"), (Some(40), vec![]));
            assert_eq!(probe(family, unit, "/dev/hd0t177 2048000 1024000 0 100% /"), low(0));
        }
    }

    #[test]
    fn the_probe_names_the_packages_of_the_unit_that_answered() {
        const EN2: &str = "Linux xse-entrynav2 3.12.25 armv7l GNU/Linux\n---MARKER---\nHAS_EN2\n";
        const NBT: &str = "QNX hu-intel 6.5.0 x86pc x86\n---MARKER---\nHAS_NBT_RW\n";
        const EVO: &str = "QNX hu-omap 6.5.0 OMAP armle\n---MARKER---\nHAS_ID5\n";
        const NBT_FOLDER: &str = "/var/opt/hmi/data/rw/NbtAndroidAutoRT\n";
        const AAD_FOLDER: &str = "/opt/hmi/ID5/data/ro/Plugins/NbtAad\n";
        for (unit, folders, says) in [
            (EN2, "", None),
            (EN2, "/opt/aa\n", Some("EntryNav2 Android Auto detected")),
            (EN2, "/opt/carplay\n", Some("EntryNav2 Apple CarPlay detected")),
            (EN2, "/opt/aa\n/opt/carplay\n", Some("EntryNav2 Apple CarPlay and Android Auto detected")),
            (NBT, "", None),
            (NBT, NBT_FOLDER, Some("NBT CarPlay/AA detected")),
            (NBT, "/opt/aa\n", None),
            (EVO, "", None),
            (EVO, AAD_FOLDER, Some("NBT-AAD detected")),
            (EVO, "/opt/aa\n", Some("NBT-AAD detected")),
            ("Linux laptop 6.8.0 x86_64 GNU/Linux\n---MARKER---\n", "/opt/aa\n", None),
        ] {
            let answer = format!("{unit}{folders}---DF---\n/dev/aa 9 1 8 1% /opt/aa\nIDI_ANSWER_END\n");
            let probe = block_on(async {
                let (session, _) = connect(move |_| done(0, &answer)).await;
                identify_ssh_unit(&session).await.unwrap()
            });
            assert_eq!(probe.existing_install.as_deref(), says, "{unit}{folders}");
        }
    }

    /// Runs the read-only script on this computer, where none of its tests is true.
    #[cfg(unix)]
    #[test]
    fn the_probe_script_ends_well_when_nothing_is_found() {
        block_on(async {
            let (session, _) = connect(crate::core::ssh::fake::run_here).await;
            let probe = identify_ssh_unit(&session).await.unwrap();
            assert_eq!(probe.detected_unit, None);
            assert!(probe.free_space_mb.is_some());
        });
    }

    #[test]
    fn detects_each_supported_family() {
        let en2 = "Linux entrynav 3.8.13 #1 SMP armv7l GNU/Linux\n---MARKER---\nHAS_EN2\n";
        let evo = "QNX hu-jacinto 6.5.0 2012/06/20 x86pc x86\n---MARKER---\nHAS_ID5\nHAS_NBT_RW\n";
        let nbt = "QNX hu 6.5.0 2012/06/20 x86pc x86\n---MARKER---\nHAS_NBT_RW\n";
        assert_eq!(detect_family(en2), Some(UnitFamily::Entrynav2));
        assert_eq!(detect_family(evo), Some(UnitFamily::Nbtevo));
        assert_eq!(detect_family(nbt), Some(UnitFamily::Nbt));
    }

    #[test]
    fn detects_real_units_on_either_board() {
        for evo in [
            "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_ID5\nHAS_OMAP\nHAS_NBT_RW\n",
            "QNX hu-omap.car 6.5.0 2014/01/01 OMAP armle\n---MARKER---\nHAS_ID5\nHAS_NBT_RW\n",
            "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_ID5\nHAS_INTEL\n",
        ] {
            assert_eq!(detect_family(evo), Some(UnitFamily::Nbtevo), "{evo}");
            assert!(!is_still_starting(evo));
            assert_eq!(unit_warning(evo, None, Some(UnitFamily::Nbtevo)), None);
        }
        for nbt in [
            "QNX hu-jacinto 6.5.0 2012/06/20 J5 armle\n---MARKER---\nHAS_INTEL\nHAS_NBT_RW\n",
            "QNX hu-jacinto 6.5.0 2012/06/20 J5 armle\n---MARKER---\nHAS_INTEL\n",
            "QNX hu-intel 6.5.0 2012/06/20 x86pc x86\n---MARKER---\n",
        ] {
            assert_eq!(detect_family(nbt), Some(UnitFamily::Nbt), "{nbt}");
            assert!(!is_still_starting(nbt));
        }
    }

    #[test]
    fn evo_without_a_known_idrive_is_neither_evo_nor_nbt() {
        for id4 in [
            "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_OMAP\nHAS_NBT_RW\n",
            "QNX hu-omap 6.5.0 2014/01/01 OMAP armle\n---MARKER---\nHAS_NBT_RW\n",
            "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_OMAP\nHAS_INTEL\n",
        ] {
            assert_eq!(detect_family(id4), None, "{id4}");
            for expected in [None, Some(UnitFamily::Nbt), Some(UnitFamily::Nbtevo)] {
                assert_eq!(unit_warning(id4, expected, None).as_deref(), Some(EVO_NEEDS_ID5));
            }
            assert_eq!(unit_warning(id4, Some(UnitFamily::NbtevoId4), None).as_deref(), Some(EVO_NEEDS_ID4));
        }
    }

    #[test]
    fn evo_with_idrive_4_is_a_family_of_its_own() {
        let id4 = "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_ID4\nHAS_OMAP\nHAS_NBT_RW\n";
        let family = detect_family(id4);
        assert_eq!(family, Some(UnitFamily::NbtevoId4));
        assert!(!is_still_starting(id4));
        for other in [UnitFamily::Nbt, UnitFamily::Nbtevo, UnitFamily::Entrynav2] {
            assert!(unit_warning(id4, Some(other), family).unwrap().starts_with("Unit mismatch"));
        }
        assert_eq!(unit_warning(id4, family, family), None);
        // iDrive 5 counts also where a folder of iDrive 4 is left.
        let id5 = id4.replace("HAS_ID4", "HAS_ID4\nHAS_ID5");
        assert_eq!(detect_family(&id5), Some(UnitFamily::Nbtevo));
        assert!(unit_warning(&id5, family, detect_family(&id5)).unwrap().starts_with("Unit mismatch"));
    }

    #[test]
    fn the_probe_of_idrive_4_reads_the_disk_and_software_of_the_other_board() {
        let probe = |software: &str, free: u32, folders: &str| {
            let answer = format!(
                "QNX hu-jacinto 6.5.0 J5 armle\n---MARKER---\nHAS_ID4\nHAS_OMAP\n{folders}---ID4---\n{software}\n\
                 Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                 /dev/hd0t177 900000 800000 100000 89% /fs/sda0/\n/dev/hd0t178 60000 1000 {free} 2% /fs/sda1/\n\
                 ---DF---\n/dev/hd0t177 2048000 1024000 1024000 50% /\nIDI_ANSWER_END\n"
            );
            block_on(async {
                let (session, _) = connect(move |_| done(0, &answer)).await;
                probe_ssh_unit(&session, UnitFamily::NbtevoId4).await.unwrap()
            })
        };
        let known = probe("SW: NBTevo_E16382A", 20480, "");
        assert!(known.matches_expected);
        assert_eq!((known.free_space_mb, known.warnings.len(), known.existing_install), (Some(20), 0, None));
        // iDrive needs this file. A first installation that failed leaves only the folder.
        let folder = format!("{OMAP}{}/{1}/{1}.manifest\n", nbtevo_id4::PLUGINS, nbtevo_id4::CARPLAY_FOLDER);
        let other = probe("NBTevo_Z99999X", 1024, &folder);
        assert_eq!(other.existing_install.as_deref(), Some("NBT EVO iDrive 4 CarPlay/AA detected"));
        assert_eq!(other.warnings.len(), 2);
        assert!(other.warnings[0].contains("NBTevo_Z99999X"), "{:?}", other.warnings);
        assert_eq!(other.warnings[1], "Low free space on head unit: 1 MB available.");
        assert!(probe("", 20480, "").warnings[0].contains("unknown"));
    }

    #[test]
    fn a_unit_that_is_still_starting_is_not_taken_for_an_nbt() {
        let booting = "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_NBT_RW\n";
        assert_eq!(detect_family(booting), None);
        assert!(is_still_starting(booting));
        assert!(!is_evo_without_hmi(booting));
        assert!(!is_still_starting("QNX cic 6.3.2 shle\n---MARKER---\n"));
    }

    #[test]
    fn unknown_systems_are_not_guessed() {
        assert_eq!(detect_family(""), None);
        assert_eq!(detect_family("Linux laptop 6.8.0 x86_64 GNU/Linux\n---MARKER---\n"), None);
        assert_eq!(detect_family("Linux board 5.10 aarch64 GNU/Linux\n---MARKER---\n"), None);
        assert_eq!(detect_family("QNX cic 6.3.2 shle\n---MARKER---\n"), None);
    }
}
