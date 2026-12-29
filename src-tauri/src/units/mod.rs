pub mod cic;
pub mod entrynav2;
pub mod entrynav2_job;
pub mod nbt;
pub mod nbtevo;
pub mod own_work;
pub mod reboot;
pub mod ssh_unlock;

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

/// An NBT EVO with iDrive 4 software. The same is seen while the HMI partition is not mounted yet.
pub(crate) const EVO_NEEDS_ID5: &str = "This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). \
     The NBT EVO packages need iDrive 5 or 6. If the head unit was only just switched on, wait 2 minutes and check again. \
     Nothing was written.";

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

/// Only NBT EVO has a `hu-omap` board; its packages need the iDrive 5/6 HMI folder there.
fn is_evo_without_id5(text: &str) -> bool {
    let node = qnx_node(text);
    !node.is_empty() && !text.contains("HAS_ID5") && (node == "hu-omap" || text.contains("HAS_OMAP"))
}

/// NBT and NBT EVO both have a `hu-jacinto` board, so without the second board it can be either.
fn is_still_starting(text: &str) -> bool {
    qnx_node(text) == "hu-jacinto" && !["HAS_ID5", "HAS_OMAP", "HAS_INTEL"].iter().any(|m| text.contains(m))
}

/// Decides the head unit family from the probe output (`uname -a` on the first line, then markers).
fn detect_family(text: &str) -> Option<UnitFamily> {
    let uname = text.lines().next().unwrap_or_default().to_ascii_lowercase();
    let arch = detect_arch(&uname);
    if uname.contains("linux") && arch == "armhf" && text.contains("HAS_EN2") {
        Some(UnitFamily::Entrynav2)
    } else if uname.contains("qnx") && text.contains("HAS_ID5") {
        Some(UnitFamily::Nbtevo)
    } else if is_evo_without_id5(text) || is_still_starting(text) {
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
    if is_evo_without_id5(text) {
        return Some(EVO_NEEDS_ID5.into());
    }
    let want = expected.filter(|want| detected != Some(*want))?;
    let first_line = text.lines().next().unwrap_or("unknown").trim();
    Some(format!(
        "Unit mismatch: expected {want:?}, detected {detected:?} ({first_line}). Installation will be blocked to protect the head unit."
    ))
}

async fn probe_unit(
    session: &SshSession,
    expected: Option<UnitFamily>,
) -> Result<UnitProbeResult, NoTarget> {
    let cmd = "uname -a; echo '---MARKER---'; \
        ([ -d /opt/hmi/ID5 ] || [ -d /net/hu-omap/fs/sda0/opt/hmi/ID5 ] || [ -d /var/opt/hmi/data/ID5 ]) && echo 'HAS_ID5'; \
        [ -d /net/hu-omap ] && echo 'HAS_OMAP'; \
        ls -d /net/hu-intel* >/dev/null 2>&1 && echo 'HAS_INTEL'; \
        [ -d /fs/sda0/opt/hmi ] && echo 'HAS_SDA0_HMI'; \
        [ -d /var/opt/hmi/data/rw ] && echo 'HAS_NBT_RW'; \
        ([ -e /lib/ld-linux-armhf.so.3 ] && [ -d /opt/hmi ]) && echo 'HAS_EN2'; \
        ls -d /var/opt/hmi/data/rw/NbtAndroidAutoRT /opt/hmi/ID5/data/ro/Plugins/NbtAad /var/opt/hmi/data/ID5/Plugins/NbtAad /opt/aa /opt/carplay 2>/dev/null; \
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

    let free_space_mb = text
        .split("---DF---")
        .nth(1)
        .and_then(parse_df_avail_kb)
        .map(|kb| kb / 1024);
    if let Some(mb) = free_space_mb {
        if mb < 40 {
            warnings.push(format!("Low free space on head unit: {mb} MB available."));
        }
    }

    let existing_install = if text.contains("NbtAndroidAutoRT") {
        Some("NBT CarPlay/AA detected".into())
    } else if text.contains("NbtAad") {
        Some("NBT-AAD detected".into())
    } else if text.contains("/opt/carplay") || text.contains("entrynav2") {
        Some("EntryNav2 package files detected".into())
    } else {
        None
    };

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
    fn evo_without_idrive_5_or_6_is_neither_evo_nor_nbt() {
        for id4 in [
            "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_OMAP\nHAS_NBT_RW\n",
            "QNX hu-omap 6.5.0 2014/01/01 OMAP armle\n---MARKER---\nHAS_NBT_RW\n",
            "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_OMAP\nHAS_INTEL\n",
        ] {
            assert_eq!(detect_family(id4), None, "{id4}");
            for expected in [None, Some(UnitFamily::Nbt), Some(UnitFamily::Nbtevo)] {
                assert_eq!(unit_warning(id4, expected, None).as_deref(), Some(EVO_NEEDS_ID5));
            }
        }
    }

    #[test]
    fn a_unit_that_is_still_starting_is_not_taken_for_an_nbt() {
        let booting = "QNX hu-jacinto 6.5.0 2014/01/01 J5 armle\n---MARKER---\nHAS_NBT_RW\n";
        assert_eq!(detect_family(booting), None);
        assert!(is_still_starting(booting));
        assert!(!is_evo_without_id5(booting));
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
