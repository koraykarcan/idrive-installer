pub mod cic;
pub mod entrynav2;
pub mod nbt;
pub mod nbtevo;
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
) -> Result<UnitProbeResult, String> {
    probe_unit(session, Some(expected)).await
}

/// Same read-only probe for users who do not know which head unit they have.
/// `matches_expected` is true when the unit is one this app supports.
pub async fn identify_ssh_unit(session: &SshSession) -> Result<UnitProbeResult, String> {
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

/// Decides the head unit family from the probe output (`uname -a` on the first line, then markers).
fn detect_family(text: &str) -> Option<UnitFamily> {
    let uname = text.lines().next().unwrap_or_default().to_ascii_lowercase();
    let arch = detect_arch(&uname);
    if uname.contains("linux") && arch == "armhf" && text.contains("HAS_EN2") {
        Some(UnitFamily::Entrynav2)
    } else if uname.contains("qnx") && (text.contains("HAS_ID5") || text.contains("HAS_OMAP")) {
        Some(UnitFamily::Nbtevo)
    } else if uname.contains("qnx") && (text.contains("HAS_NBT_RW") || arch == "x86") {
        Some(UnitFamily::Nbt)
    } else {
        None
    }
}

async fn probe_unit(
    session: &SshSession,
    expected: Option<UnitFamily>,
) -> Result<UnitProbeResult, String> {
    let cmd = "uname -a; echo '---MARKER---'; \
        ([ -d /opt/hmi/ID5 ] || [ -d /net/hu-omap/fs/sda0/opt/hmi/ID5 ] || [ -d /var/opt/hmi/data/ID5 ]) && echo 'HAS_ID5'; \
        [ -d /net/hu-omap ] && echo 'HAS_OMAP'; \
        [ -d /fs/sda0/opt/hmi ] && echo 'HAS_SDA0_HMI'; \
        [ -d /var/opt/hmi/data/rw ] && echo 'HAS_NBT_RW'; \
        ([ -e /lib/ld-linux-armhf.so.3 ] && [ -d /opt/hmi ]) && echo 'HAS_EN2'; \
        ls -d /var/opt/hmi/data/rw/NbtAndroidAutoRT /opt/hmi/ID5/data/ro/Plugins/NbtAad /var/opt/hmi/data/ID5/Plugins/NbtAad /opt/aa /opt/carplay 2>/dev/null; \
        echo '---DF---'; df -k /var/opt /fs/sda0 / 2>/dev/null | tail -n 3; echo IDI_ANSWER_END";

    let out = complete_answer(session.exec(cmd, Duration::from_secs(20)).await?)?;
    let text = out.stdout;
    let first_line = text.lines().next().unwrap_or("unknown").trim().to_string();
    let arch = detect_arch(&first_line).to_string();
    let detected = detect_family(&text);

    let matches_expected = match expected {
        Some(want) => detected == Some(want),
        None => detected.is_some(),
    };
    let mut warnings = Vec::new();
    if let (Some(want), false) = (expected, matches_expected) {
        warnings.push(format!(
            "Unit mismatch: expected {:?}, detected {:?} ({first_line}). Installation will be blocked to protect the head unit.",
            want, detected
        ));
    }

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
            probe_ssh_unit(&session, UnitFamily::Nbt).await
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
    fn unknown_systems_are_not_guessed() {
        assert_eq!(detect_family(""), None);
        assert_eq!(detect_family("Linux laptop 6.8.0 x86_64 GNU/Linux\n---MARKER---\n"), None);
        assert_eq!(detect_family("Linux board 5.10 aarch64 GNU/Linux\n---MARKER---\n"), None);
        assert_eq!(detect_family("QNX cic 6.3.2 shle\n---MARKER---\n"), None);
    }
}
