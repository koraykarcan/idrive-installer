use crate::core::net::tcp_connect_car;
use russh::client::{self, KeyboardInteractiveAuthResponse};
use russh::keys::{Algorithm, HashAlg, PublicKeyOrCertificate};
use russh::{cipher, kex, mac, ChannelMsg, Preferred};
use std::borrow::Cow;
use std::net::ToSocketAddrs;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const SSH_PROFILES: usize = 3;
const MAX_EXEC_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: usize = 256 * 1024 * 1024;
const UPLOAD_CHUNK_BYTES: usize = 32 * 1024;
const UPLOAD_STREAM_TIMEOUT: Duration = Duration::from_secs(120);

static SSH_CONFIGS: OnceLock<[Arc<client::Config>; 3]> = OnceLock::new();

#[derive(Clone)]
pub struct SshAuth {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub expected_host_key: Option<String>,
}

impl std::fmt::Debug for SshAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshAuth")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("password", &"<redacted>")
            .field("expected_host_key", &self.expected_host_key)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ExecOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// How a remote command ended. The exit status may arrive before or after the end of the output, and
/// it never arrives when the link drops. A missing status must not look like success.
#[derive(Default)]
struct CommandEnd {
    exit_code: Option<i32>,
    eof: bool,
}

impl CommandEnd {
    /// Returns true when nothing more can follow.
    fn note(&mut self, msg: &ChannelMsg) -> bool {
        match msg {
            ChannelMsg::ExitStatus { exit_status } => self.exit_code = Some(*exit_status as i32),
            ChannelMsg::ExitSignal { .. } => {
                self.exit_code.get_or_insert(128);
            }
            ChannelMsg::Eof => self.eof = true,
            ChannelMsg::Close => return true,
            _ => {}
        }
        self.eof && self.exit_code.is_some()
    }

    fn code(&self) -> Result<i32, String> {
        self.exit_code.ok_or_else(|| {
            "SSH connection closed before the head unit reported the result of a command".to_string()
        })
    }
}

struct HostKeyHandler {
    expected: Option<String>,
    seen: Arc<OnceLock<String>>,
    rejection: Arc<OnceLock<String>>,
}

impl client::Handler for HostKeyHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fp = server_public_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let _ = self.seen.set(fp.clone());
        if let Some(want) = &self.expected {
            let want = want.trim();
            if !want.is_empty() && want != fp {
                let _ = self.rejection.set(format!(
                    "HOST_KEY_MISMATCH: expected {want}, head unit presented {fp}. Aborted before sending password."
                ));
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn build_ssh_config(profile: usize) -> client::Config {
    let d = Preferred::default();
    fn plus<T: Clone + PartialEq>(base: &[T], old: &[T]) -> Vec<T> {
        let mut v = base.to_vec();
        v.extend(old.iter().filter(|o| !base.contains(o)).cloned());
        v
    }
    let old_kex = [kex::DH_G14_SHA1, kex::DH_G1_SHA1];
    let old_key = [Algorithm::Rsa { hash: None }, Algorithm::Dsa];
    let old_cipher = [
        cipher::AES_128_CTR,
        cipher::AES_192_CTR,
        cipher::AES_256_CTR,
        cipher::AES_128_CBC,
        cipher::AES_192_CBC,
        cipher::AES_256_CBC,
        cipher::TRIPLE_DES_CBC,
    ];
    let old_mac = [mac::HMAC_SHA1, mac::HMAC_SHA256, mac::HMAC_SHA512];

    let preferred = match profile {
        0 => {
            let modern: Vec<_> = d
                .kex
                .iter()
                .filter(|k| **k != kex::DH_GEX_SHA256 && **k != kex::DH_GEX_SHA1)
                .cloned()
                .collect();
            Preferred {
                kex: Cow::Owned(plus(&modern, &old_kex)),
                key: Cow::Owned(plus(&d.key, &old_key)),
                cipher: Cow::Owned(plus(&d.cipher, &old_cipher)),
                mac: Cow::Owned(plus(&d.mac, &old_mac)),
                ..d
            }
        }
        1 => Preferred {
            kex: Cow::Owned(old_kex.to_vec()),
            key: Cow::Owned(old_key.to_vec()),
            cipher: Cow::Owned(old_cipher.to_vec()),
            mac: Cow::Owned(old_mac.to_vec()),
            ..d
        },
        _ => Preferred {
            kex: Cow::Owned(plus(&d.kex, &old_kex)),
            key: Cow::Owned(plus(&d.key, &old_key)),
            cipher: Cow::Owned(plus(&d.cipher, &old_cipher)),
            mac: Cow::Owned(plus(&d.mac, &old_mac)),
            ..d
        },
    };

    client::Config {
        inactivity_timeout: Some(Duration::from_secs(150)),
        keepalive_interval: Some(Duration::from_secs(15)),
        preferred,
        ..Default::default()
    }
}

fn ssh_config(profile: usize) -> Arc<client::Config> {
    let configs = SSH_CONFIGS.get_or_init(|| {
        [
            Arc::new(build_ssh_config(0)),
            Arc::new(build_ssh_config(1)),
            Arc::new(build_ssh_config(2)),
        ]
    });
    configs[profile.min(SSH_PROFILES - 1)].clone()
}

pub struct SshSession {
    handle: client::Handle<HostKeyHandler>,
    pub host_key_fingerprint: String,
}

impl SshSession {
    pub async fn connect(auth: &SshAuth) -> Result<Self, String> {
        let host_owned = auth.host.clone();
        let port = auth.port;
        let addr = tokio::task::spawn_blocking(move || {
            (host_owned.as_str(), port)
                .to_socket_addrs()
                .map_err(|e| format!("Invalid address {host_owned}:{port}: {e}"))?
                .next()
                .ok_or_else(|| format!("Could not resolve {host_owned}:{port}"))
        })
        .await
        .map_err(|e| format!("DNS resolution task failed: {e}"))??;

        let mut last_err = String::new();
        let mut connected = None;
        let mut fingerprint = String::new();

        for profile in 0..SSH_PROFILES {
            let host_err = auth.host.clone();
            let port_err = auth.port;
            let tcp = tokio::task::spawn_blocking(move || {
                tcp_connect_car(&addr, Duration::from_secs(15)).map_err(|e| {
                    format!(
                        "Cannot connect to {host_err}:{port_err} ({e}). Check ENET cable, IP address, and ignition."
                    )
                })
            })
            .await
            .map_err(|e| format!("TCP connect task failed: {e}"))??;
            let _ = tcp.set_nodelay(true);
            tcp.set_nonblocking(true).map_err(|e| e.to_string())?;
            let tokio_tcp = tokio::net::TcpStream::from_std(tcp).map_err(|e| e.to_string())?;

            let seen = Arc::new(OnceLock::new());
            let rejection = Arc::new(OnceLock::new());
            let handler = HostKeyHandler {
                expected: auth.expected_host_key.clone(),
                seen: seen.clone(),
                rejection: rejection.clone(),
            };

            let res = tokio::time::timeout(
                Duration::from_secs(30),
                client::connect_stream(ssh_config(profile), tokio_tcp, handler),
            )
            .await
            .map_err(|_| "SSH handshake timed out".to_string())?;

            if let Some(reason) = rejection.get() {
                return Err(reason.clone());
            }

            match res {
                Ok(h) => {
                    fingerprint = seen.get().cloned().unwrap_or_default();
                    connected = Some(h);
                    break;
                }
                Err(e) => {
                    last_err = format!("SSH handshake failed (profile {}): {e}", profile + 1);
                }
            }
        }

        let mut handle = connected.ok_or(last_err)?;

        let mut authed = false;
        if !auth.password.is_empty() {
            authed = handle
                .authenticate_password(&auth.user, &auth.password)
                .await
                .map_err(|e| format!("SSH password authentication error: {e}"))?
                .success();
        }
        if !authed {
            authed = handle
                .authenticate_none(&auth.user)
                .await
                .map(|r| r.success())
                .unwrap_or(false);
        }
        if !authed && !auth.password.is_empty() {
            if let Ok(mut resp) = handle
                .authenticate_keyboard_interactive_start(&auth.user, None::<String>)
                .await
            {
                for _ in 0..4 {
                    match resp {
                        KeyboardInteractiveAuthResponse::Success => {
                            authed = true;
                            break;
                        }
                        KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                            let answers = vec![auth.password.clone(); prompts.len()];
                            match handle.authenticate_keyboard_interactive_respond(answers).await {
                                Ok(next) => resp = next,
                                Err(_) => break,
                            }
                        }
                        KeyboardInteractiveAuthResponse::Failure { .. } => break,
                    }
                }
            }
        }

        if !authed {
            return Err("SSH authentication failed. Check root password (or leave empty on unlocked NBT EVO).".into());
        }

        Ok(Self {
            handle,
            host_key_fingerprint: fingerprint,
        })
    }

    pub async fn exec(&self, command: &str, timeout: Duration) -> Result<ExecOutput, String> {
        let mut ch = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| format!("Failed to open SSH channel: {e}"))?;
        ch.exec(true, command)
            .await
            .map_err(|e| format!("SSH exec error: {e}"))?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut end = CommandEnd::default();
        let mut overflow_err: Option<String> = None;

        let res = tokio::time::timeout(timeout, async {
            while let Some(msg) = ch.wait().await {
                if end.note(&msg) {
                    break;
                }
                match msg {
                    ChannelMsg::Data { data } => {
                        if stdout.len().saturating_add(data.len()) > MAX_EXEC_OUTPUT_BYTES {
                            overflow_err = Some(format!(
                                "SSH command stdout exceeded {} MB safety limit",
                                MAX_EXEC_OUTPUT_BYTES / (1024 * 1024)
                            ));
                            break;
                        }
                        stdout.extend_from_slice(&data);
                    }
                    ChannelMsg::ExtendedData { data, .. } => {
                        if stderr.len().saturating_add(data.len()) > MAX_EXEC_OUTPUT_BYTES {
                            overflow_err = Some(format!(
                                "SSH command stderr exceeded {} MB safety limit",
                                MAX_EXEC_OUTPUT_BYTES / (1024 * 1024)
                            ));
                            break;
                        }
                        stderr.extend_from_slice(&data);
                    }
                    _ => {}
                }
            }
        })
        .await;

        if res.is_err() {
            return Err(format!("SSH command timed out after {}s", timeout.as_secs()));
        }
        if let Some(err) = overflow_err {
            return Err(err);
        }

        Ok(ExecOutput {
            exit_code: end.code()?,
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// Uploads `data` to `remote_path` safely via `.tmp`, verifies with POSIX `cksum`, then atomically renames.
    pub async fn upload_verified(
        &self,
        remote_path: &str,
        data: &[u8],
        executable: bool,
    ) -> Result<(), String> {
        self.upload_verified_mode(remote_path, data, executable.then_some("755"))
            .await
    }

    /// Uploads `data` to `remote_path` safely via `.tmp`, verifies with POSIX `cksum`, optionally
    /// sets an octal file `mode` (e.g. `"755"` or `"644"`), then atomically renames.
    pub async fn upload_verified_mode(
        &self,
        remote_path: &str,
        data: &[u8],
        mode: Option<&str>,
    ) -> Result<(), String> {
        validate_remote_path(remote_path)?;
        if let Some(m) = mode {
            if m.len() < 3 || m.len() > 4 || !m.bytes().all(|b| matches!(b, b'0'..=b'7')) {
                return Err(format!("Refused invalid octal file mode: {m}"));
            }
        }

        let tmp_path = format!("{remote_path}.tmp");
        let parent = remote_path.rsplit_once('/').map(|(p, _)| p).unwrap_or("/");

        let mut ch = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| format!("Failed to open upload channel: {e}"))?;
        ch.exec(true, format!("mkdir -p '{parent}' && cat > '{tmp_path}'"))
            .await
            .map_err(|e| format!("Failed to start upload to {tmp_path}: {e}"))?;

        let mut upload_code = 0i32;
        let stream_res = tokio::time::timeout(UPLOAD_STREAM_TIMEOUT, async {
            for chunk in data.chunks(UPLOAD_CHUNK_BYTES) {
                ch.data(chunk)
                    .await
                    .map_err(|e| format!("Upload stream error on {remote_path}: {e}"))?;
            }
            ch.eof()
                .await
                .map_err(|e| format!("Upload EOF error: {e}"))?;

            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::ExitStatus { exit_status } => upload_code = exit_status as i32,
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }
            Ok::<(), String>(())
        })
        .await;

        match stream_res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                return Err(format!(
                    "Upload to {remote_path} timed out after {}s",
                    UPLOAD_STREAM_TIMEOUT.as_secs()
                ));
            }
        }

        if upload_code != 0 {
            return Err(format!(
                "Remote mkdir/cat failed (exit {upload_code}) for {remote_path}"
            ));
        }

        // Verify with POSIX cksum
        let want_crc = posix_cksum(data);
        let want_len = data.len();
        let chk = self
            .exec(&format!("cksum '{tmp_path}'"), Duration::from_secs(20))
            .await?;
        if chk.exit_code != 0 {
            return Err(format!("cksum failed on {tmp_path}: {}", chk.stderr));
        }
        let parts: Vec<&str> = chk.stdout.split_whitespace().collect();
        if parts.len() < 2
            || parts[0].parse::<u32>().ok() != Some(want_crc)
            || parts[1].parse::<usize>().ok() != Some(want_len)
        {
            return Err(format!(
                "Checksum mismatch after uploading {remote_path}: expected {want_crc} {want_len}, got {}",
                chk.stdout.trim()
            ));
        }

        let chmod_part = match mode {
            Some(m) => format!("chmod {m} '{tmp_path}' && "),
            None => String::new(),
        };
        let mv = self
            .exec(
                &format!("{chmod_part}mv -f '{tmp_path}' '{remote_path}'"),
                Duration::from_secs(15),
            )
            .await?;
        if mv.exit_code != 0 {
            return Err(format!("Atomic rename failed for {remote_path}: {}", mv.stderr));
        }
        Ok(())
    }

    pub async fn download_bytes(
        &self,
        remote_path: &str,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        validate_remote_path(remote_path)?;
        let mut ch = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| format!("Failed to open download channel: {e}"))?;
        ch.exec(true, format!("cat '{remote_path}'"))
            .await
            .map_err(|e| format!("Download exec failed: {e}"))?;

        let mut buf = Vec::new();
        let mut end = CommandEnd::default();
        let mut overflow_err: Option<String> = None;

        let res = tokio::time::timeout(timeout, async {
            while let Some(msg) = ch.wait().await {
                if end.note(&msg) {
                    break;
                }
                match msg {
                    ChannelMsg::Data { data } => {
                        if buf.len().saturating_add(data.len()) > MAX_DOWNLOAD_BYTES {
                            overflow_err = Some(format!(
                                "Download of {remote_path} exceeded {} MB safety limit",
                                MAX_DOWNLOAD_BYTES / (1024 * 1024)
                            ));
                            break;
                        }
                        buf.extend_from_slice(&data);
                    }
                    _ => {}
                }
            }
        })
        .await;
        if res.is_err() {
            return Err(format!("Timed out downloading {remote_path}"));
        }
        if let Some(err) = overflow_err {
            return Err(err);
        }
        let code = end.code()?;
        if code != 0 {
            return Err(format!("Cannot read {remote_path} (exit {code})"));
        }
        Ok(buf)
    }
}

fn validate_remote_path(remote_path: &str) -> Result<(), String> {
    if !remote_path.starts_with('/')
        || remote_path.contains('\'')
        || remote_path.contains('\0')
        || remote_path.contains('\n')
        || remote_path.contains('\r')
        || remote_path.split('/').any(|seg| seg == "..")
    {
        return Err(format!("Refused unsafe remote path: {remote_path}"));
    }
    Ok(())
}

const POSIX_CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut b = 0;
        while b < 8 {
            crc = if (crc & 0x8000_0000) != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
            b += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// POSIX `cksum` (CRC-32 with polynomial 0x04C11DB7, MSB-first, length appended in little-endian octets).
pub fn posix_cksum(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &b in data {
        crc = (crc << 8) ^ POSIX_CRC_TABLE[((crc >> 24) as u8 ^ b) as usize];
    }
    let mut n = data.len();
    while n > 0 {
        let b = (n & 0xFF) as u8;
        crc = (crc << 8) ^ POSIX_CRC_TABLE[((crc >> 24) as u8 ^ b) as usize];
        n >>= 8;
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_cksum_matches_standard() {
        assert_eq!(posix_cksum(b""), 4294967295);
        assert_eq!(posix_cksum(b"123456789"), 930766865);
        assert_eq!(posix_cksum(b"hello\n"), 3015617425);
    }

    fn ended(messages: &[ChannelMsg]) -> (usize, Result<i32, String>) {
        let mut end = CommandEnd::default();
        let read = messages.iter().take_while(|m| !end.note(m)).count();
        (read, end.code())
    }

    #[test]
    fn exit_status_counts_before_and_after_the_end_of_output() {
        let failed = || ChannelMsg::ExitStatus { exit_status: 3 };
        assert_eq!(ended(&[failed(), ChannelMsg::Eof, ChannelMsg::Close]).1, Ok(3));
        assert_eq!(ended(&[ChannelMsg::Eof, failed(), ChannelMsg::Close]).1, Ok(3));
        // It does not wait for a Close that some servers send late.
        assert_eq!(ended(&[ChannelMsg::Eof, failed()]).0, 1);
    }

    #[test]
    fn a_missing_exit_status_is_an_error() {
        assert!(ended(&[]).1.is_err());
        assert!(ended(&[ChannelMsg::Eof]).1.is_err());
        assert!(ended(&[ChannelMsg::Eof, ChannelMsg::Close]).1.is_err());
    }
}
