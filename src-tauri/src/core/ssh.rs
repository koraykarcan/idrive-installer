use crate::core::net::tcp_connect_car;
use russh::client::{self, KeyboardInteractiveAuthResponse};
use russh::keys::{Algorithm, HashAlg, PublicKeyOrCertificate};
use russh::{cipher, kex, mac, ChannelMsg, Preferred};
use std::borrow::Cow;
use std::net::ToSocketAddrs;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const SSH_PROFILES: usize = 3;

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
        let fp = server_public_key.public_key().fingerprint(HashAlg::Sha256).to_string();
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

fn ssh_config(profile: usize) -> client::Config {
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

pub struct SshSession {
    handle: client::Handle<HostKeyHandler>,
    pub host_key_fingerprint: String,
}

impl SshSession {
    pub async fn connect(auth: &SshAuth) -> Result<Self, String> {
        let addr = (auth.host.as_str(), auth.port)
            .to_socket_addrs()
            .map_err(|e| format!("Invalid address {}:{}: {e}", auth.host, auth.port))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}:{}", auth.host, auth.port))?;

        let mut last_err = String::new();
        let mut connected = None;
        let mut fingerprint = String::new();

        for profile in 0..SSH_PROFILES {
            let tcp = tcp_connect_car(&addr, Duration::from_secs(15)).map_err(|e| {
                format!(
                    "Cannot connect to {}:{} ({e}). Check ENET cable, IP address, and ignition.",
                    auth.host, auth.port
                )
            })?;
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
                client::connect_stream(Arc::new(ssh_config(profile)), tokio_tcp, handler),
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
        let mut exit_code: Option<i32> = None;

        let res = tokio::time::timeout(timeout, async {
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, .. } => stderr.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status as i32),
                    ChannelMsg::Eof | ChannelMsg::Close => break,
                    _ => {}
                }
            }
        })
        .await;

        if res.is_err() {
            return Err(format!("SSH command timed out after {}s", timeout.as_secs()));
        }

        Ok(ExecOutput {
            exit_code: exit_code.unwrap_or(0),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// Uploads `data` to `remote_path` safely via `.tmp`, verifies with POSIX `cksum`, then atomically renames.
    pub async fn upload_verified(&self, remote_path: &str, data: &[u8], executable: bool) -> Result<(), String> {
        validate_remote_path(remote_path)?;
        let tmp_path = format!("{remote_path}.tmp");
        let parent = remote_path.rsplit_once('/').map(|(p, _)| p).unwrap_or("/");
        let mkdir = self
            .exec(&format!("mkdir -p '{parent}'"), Duration::from_secs(15))
            .await?;
        if mkdir.exit_code != 0 {
            return Err(format!("mkdir -p {parent} failed: {}", mkdir.stderr));
        }

        let mut ch = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| format!("Failed to open upload channel: {e}"))?;
        ch.exec(true, format!("cat > '{tmp_path}'"))
            .await
            .map_err(|e| format!("Failed to start upload to {tmp_path}: {e}"))?;

        for chunk in data.chunks(16384) {
            ch.data(chunk)
                .await
                .map_err(|e| format!("Upload stream error on {remote_path}: {e}"))?;
        }
        ch.eof().await.map_err(|e| format!("Upload EOF error: {e}"))?;

        let mut upload_code = 0i32;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::ExitStatus { exit_status } => upload_code = exit_status as i32,
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        if upload_code != 0 {
            return Err(format!("Remote cat failed (exit {upload_code}) for {remote_path}"));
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

        let chmod_part = if executable {
            format!("chmod 755 '{tmp_path}' && ")
        } else {
            String::new()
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

    pub async fn download_bytes(&self, remote_path: &str, timeout: Duration) -> Result<Vec<u8>, String> {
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
        let mut code = 0i32;
        let res = tokio::time::timeout(timeout, async {
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => buf.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => code = exit_status as i32,
                    ChannelMsg::Eof | ChannelMsg::Close => break,
                    _ => {}
                }
            }
        })
        .await;
        if res.is_err() {
            return Err(format!("Timed out downloading {remote_path}"));
        }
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

/// POSIX `cksum` (CRC-32 with polynomial 0x04C11DB7, MSB-first, length appended in little-endian octets).
pub fn posix_cksum(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    let update = |crc: &mut u32, byte: u8| {
        *crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            if (*crc & 0x8000_0000) != 0 {
                *crc = (*crc << 1) ^ 0x04C1_1DB7;
            } else {
                *crc <<= 1;
            }
        }
    };
    for &b in data {
        update(&mut crc, b);
    }
    let mut n = data.len();
    while n > 0 {
        update(&mut crc, (n & 0xFF) as u8);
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
}
