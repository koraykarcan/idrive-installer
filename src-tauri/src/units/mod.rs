pub mod cic;
pub mod entrynav2;
pub mod nbt;
pub mod nbtevo;
pub mod ssh_unlock;

use crate::core::ssh::SshSession;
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

/// Probes the connected head unit over SSH (read-only) to identify EntryNav2 / NBT / NBT EVO
/// and prevent installing a package onto the wrong head unit family.
pub async fn probe_ssh_unit(
    session: &SshSession,
    expected: UnitFamily,
) -> Result<UnitProbeResult, String> {
    let cmd = "uname -a; echo '---MARKER---'; \
        ([ -d /opt/hmi/ID5 ] || [ -d /net/hu-omap/fs/sda0/opt/hmi/ID5 ] || [ -d /var/opt/hmi/data/ID5 ]) && echo 'HAS_ID5'; \
        [ -d /net/hu-omap ] && echo 'HAS_OMAP'; \
        [ -d /fs/sda0/opt/hmi ] && echo 'HAS_SDA0_HMI'; \
        [ -d /var/opt/hmi/data/rw ] && echo 'HAS_NBT_RW'; \
        ([ -e /lib/ld-linux-armhf.so.3 ] && [ -d /opt/hmi ]) && echo 'HAS_EN2'; \
        ls -d /var/opt/hmi/data/rw/NbtAndroidAutoRT /opt/hmi/ID5/data/ro/Plugins/NbtAad /var/opt/hmi/data/ID5/Plugins/NbtAad /opt/aa /opt/carplay 2>/dev/null; \
        echo '---DF---'; df -k /var/opt /fs/sda0 / 2>/dev/null | tail -n 3";

    let out = session.exec(cmd, Duration::from_secs(20)).await?;
    let text = out.stdout;
    let first_line = text.lines().next().unwrap_or("unknown").trim().to_string();
    let lower = first_line.to_ascii_lowercase();

    let arch = if lower.contains("arm") || lower.contains("aarch") {
        "armhf".to_string()
    } else if lower.contains("x86") || lower.contains("i686") || lower.contains("i386") {
        "x86".to_string()
    } else {
        "unknown".to_string()
    };

    let detected = if lower.contains("linux") && arch == "armhf" && text.contains("HAS_EN2") {
        Some(UnitFamily::Entrynav2)
    } else if lower.contains("qnx") && (text.contains("HAS_ID5") || text.contains("HAS_OMAP")) {
        Some(UnitFamily::Nbtevo)
    } else if lower.contains("qnx") && (text.contains("HAS_NBT_RW") || arch == "x86") {
        Some(UnitFamily::Nbt)
    } else {
        None
    };

    let matches_expected = detected == Some(expected);
    let mut warnings = Vec::new();
    if !matches_expected {
        warnings.push(format!(
            "Unit mismatch: expected {:?}, detected {:?} ({first_line}). Installation will be blocked to protect the head unit.",
            expected, detected
        ));
    }

    let free_space_mb = parse_free_mb(&text);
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

fn parse_free_mb(output: &str) -> Option<u64> {
    let df_part = output.split("---DF---").nth(1)?;
    for line in df_part.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 {
            if let Ok(avail_kb) = cols[3].parse::<u64>() {
                return Some(avail_kb / 1024);
            }
        }
    }
    None
}
