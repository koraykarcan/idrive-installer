use crate::core::net::tcp_connect_car;
use russh::client::{self, KeyboardInteractiveAuthResponse};
use russh::keys::{Algorithm, HashAlg, PublicKeyOrCertificate};
use russh::{cipher, kex, mac, ChannelMsg, ChannelReadHalf, Preferred};
use std::borrow::Cow;
use std::net::ToSocketAddrs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::time::Instant;

const SSH_PROFILES: usize = 3;
const MAX_EXEC_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: usize = 256 * 1024 * 1024;
const UPLOAD_CHUNK_BYTES: usize = 32 * 1024;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);
/// A link that moves less than this per second is no use for a package.
const SLOWEST_TRANSFER_BYTES: usize = 64 * 1024;
/// Enough of the error output of an upload to show the reason.
const MAX_UPLOAD_STDERR_BYTES: usize = 1024;
/// How long the last messages of a command that has ended may take: see `CommandEnd`.
const EXIT_STATUS_GRACE: Duration = Duration::from_secs(5);
/// Closing a channel must not wait for a dead link.
const CHANNEL_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// An answer in a terminal comes in pieces. After its last one nothing follows for this time.
pub const TERMINAL_QUIET: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 300 });
/// How long the programs in a terminal may take to end.
const TERMINAL_EXIT_LIMIT: Duration = Duration::from_secs(3);
const MAX_TERMINAL_ANSWER_BYTES: usize = 64 * 1024;
/// For all ways to log in together. A healthy unit is faster: OpenSSH itself ends a login after this time.
const LOGIN_LIMIT: Duration = Duration::from_secs(2 * 60);
pub(crate) const LOGIN_TIMED_OUT: &str = "SSH login timed out. The head unit is there but does not answer.";
const NO_RESULT: &str = "SSH connection closed before the head unit reported the result of a command";
/// Start of the error when the SSH server answers, but does not run the command.
pub(crate) const COMMAND_REFUSED: &str = "The head unit refused to run a command over SSH";

/// Stands before every command. The SSH server that an unlock stick starts on an NBT can come without the
/// folders of QNX, and then tools such as `head` are not found. They go to the end: what was found before
/// is still found in the same place. Only QNX has `/proc/boot`, so nothing changes on an EntryNav2.
const ADD_QNX_PATH: &str = "[ -d /proc/boot ] && PATH=${PATH:-/usr/bin:/bin:/usr/sbin:/sbin}:/proc/boot:/boot/bin:/opt/sys/bin && export PATH; ";
/// The exit status of a shell that does not find a command.
const NOT_FOUND: i32 = 127;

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
///
/// Without input, the end of the output shows that the command has ended, so its status must follow soon.
/// Some servers never report one, and some keep the channel open. A long command that sends all its output
/// to a file must print something after it.
///
/// With input (`cat > file`), the end of the output shows nothing: it can come at the start, while the
/// unit still has to receive and write everything. Only the status counts then. The output just explains
/// a failure, so success needs nothing more, and after a failure the reason may still follow.
#[derive(Default)]
struct CommandEnd {
    has_input: bool,
    exit_code: Option<i32>,
    eof: bool,
    refused: bool,
    closed: bool,
    /// Nothing is awaited after this time.
    give_up_at: Option<Instant>,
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
            ChannelMsg::Failure => self.refused = true,
            ChannelMsg::Close => self.closed = true,
            _ => {}
        }
        let complete = match self.exit_code {
            Some(code) if self.has_input => code == 0,
            Some(_) => self.eof,
            None => false,
        };
        self.closed || self.refused || complete
    }

    /// The next message of the command, or `None` at its end.
    ///
    /// The time runs from the end on, however much still arrives. That cuts off no output: none may follow
    /// the end of the output, and output after a status that came first is not limited here. With input
    /// only the reason of a failure can follow, which is short.
    async fn next(&mut self, ch: &mut ChannelReadHalf) -> Option<ChannelMsg> {
        let ended = if self.has_input { self.exit_code.is_some() } else { self.eof };
        let msg = if ended {
            let until = *self.give_up_at.get_or_insert_with(|| Instant::now() + EXIT_STATUS_GRACE);
            // `timeout_at` looks for a message first, and with a flood there always is one.
            if Instant::now() >= until {
                return None;
            }
            tokio::time::timeout_at(until, ch.wait()).await.ok()??
        } else {
            ch.wait().await?
        };
        (!self.note(&msg)).then_some(msg)
    }

    fn code(&self) -> Result<i32, String> {
        if self.refused {
            return Err(format!("{COMMAND_REFUSED}."));
        }
        // Without input, a status alone is not enough: output that came after it may be lost.
        self.exit_code.filter(|_| self.has_input || self.eof || self.closed).ok_or_else(|| NO_RESULT.to_string())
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

/// Tries the password, no password and the questions of the server, in this order.
async fn log_in(handle: &mut client::Handle<HostKeyHandler>, auth: &SshAuth) -> Result<bool, String> {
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
    Ok(authed)
}

/// A command or upload on its way, from the moment it was sent.
struct Sent<'a> {
    unseen_ends: &'a AtomicUsize,
    end_seen: bool,
}

impl Drop for Sent<'_> {
    fn drop(&mut self) {
        if !self.end_seen {
            self.unseen_ends.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// How many commands and uploads of a session ended for this app before anybody saw their end. It stays
/// after the session.
#[derive(Clone, Default)]
pub struct UnseenEnds(Arc<AtomicUsize>);

impl UnseenEnds {
    pub fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

pub struct SshSession {
    handle: client::Handle<HostKeyHandler>,
    pub host_key_fingerprint: String,
    unseen_ends: UnseenEnds,
    lost: AtomicBool,
}

/// A terminal on the unit, for a program that takes its lines only from one. No exit status says there whether a
/// line worked, so the caller has to judge every answer.
pub struct Terminal<'a> {
    session: &'a SshSession,
    channel: russh::Channel<client::Msg>,
}

impl Terminal<'_> {
    /// Sends `line` and reads until `complete` accepts what has come and nothing more follows. Returns the text, and
    /// the reason if it did not end like that. The line may still be at work then. `quiet`: how long nothing more
    /// has to follow, at least `TERMINAL_QUIET`.
    pub async fn ask(
        &mut self,
        line: &str,
        limit: Duration,
        quiet: Duration,
        complete: impl Fn(&str) -> bool,
    ) -> (String, Result<(), String>) {
        let mut on_unit = Sent { unseen_ends: &self.session.unseen_ends.0, end_seen: false };
        let mut text = String::new();
        let end = tokio::time::timeout(limit, self.answer(line, &mut text, quiet, complete))
            .await
            .unwrap_or_else(|_| Err(format!("SSH command timed out after {}s", limit.as_secs())));
        on_unit.end_seen = end.is_ok();
        if end.is_err() {
            self.session.lost.store(true, Ordering::Relaxed);
        }
        (text, end)
    }

    async fn answer(&mut self, line: &str, text: &mut String, quiet: Duration, complete: impl Fn(&str) -> bool) -> Result<(), String> {
        self.channel.data(format!("{line}\n").as_bytes()).await.map_err(|_| NO_RESULT)?;
        self.read(text, quiet, complete).await
    }

    async fn read(&mut self, text: &mut String, quiet: Duration, complete: impl Fn(&str) -> bool) -> Result<(), String> {
        let mut bytes = Vec::new();
        loop {
            let done = complete(text);
            let msg = if done {
                match tokio::time::timeout(quiet, self.channel.wait()).await {
                    Ok(msg) => msg,
                    Err(_) => return Ok(()),
                }
            } else {
                self.channel.wait().await
            };
            match msg {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    bytes.extend_from_slice(&data);
                    if bytes.len() > MAX_TERMINAL_ANSWER_BYTES {
                        return Err("The head unit sent too much text".into());
                    }
                    *text = String::from_utf8_lossy(&bytes).replace('\r', "");
                }
                Some(ChannelMsg::Eof | ChannelMsg::Close) | None => {
                    return if done { Ok(()) } else { Err(NO_RESULT.into()) };
                }
                Some(ChannelMsg::Failure) => return Err(format!("{COMMAND_REFUSED}.")),
                Some(_) => {}
            }
        }
    }

    /// Ends the programs in the terminal. They have nothing left to do, so nothing counts as lost here.
    pub async fn leave(mut self) {
        let _ = tokio::time::timeout(TERMINAL_EXIT_LIMIT, async {
            let _ = self.channel.data(&b"exit\nexit\n"[..]).await;
            while !matches!(self.channel.wait().await, Some(ChannelMsg::Close) | None) {}
        })
        .await;
        let _ = tokio::time::timeout(CHANNEL_CLOSE_TIMEOUT, self.channel.close()).await;
    }
}

/// The time grows with the size, so a slow link is not taken for a dead one. In both directions.
fn transfer_timeout(bytes: usize) -> Duration {
    TRANSFER_TIMEOUT + Duration::from_secs((bytes / SLOWEST_TRANSFER_BYTES) as u64)
}

impl SshSession {
    pub async fn connect(auth: &SshAuth) -> Result<Self, String> {
        Self::connect_within(auth, LOGIN_LIMIT).await
    }

    async fn connect_within(auth: &SshAuth, login_limit: Duration) -> Result<Self, String> {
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

        let authed = tokio::time::timeout(login_limit, log_in(&mut handle, auth))
            .await
            .map_err(|_| LOGIN_TIMED_OUT.to_string())??;
        if !authed {
            return Err("SSH authentication failed. Check root password (or leave empty on unlocked NBT EVO).".into());
        }

        Ok(Self {
            handle,
            host_key_fingerprint: fingerprint,
            unseen_ends: UnseenEnds::default(),
            lost: AtomicBool::new(false),
        })
    }

    /// How many commands and uploads ended for this app before anybody saw their end: the link dropped, the
    /// time ran out or nobody waited any more. They may still run on the unit. Never goes down.
    pub fn unseen_ends(&self) -> &UnseenEnds {
        &self.unseen_ends
    }

    /// Whether the unit left a command without an answer, also one that never reached it. Another connection
    /// can still work. A command that failed or was refused is an answer.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Ends the connection, so that nothing on the unit waits for the rest of an upload.
    pub async fn close(&self) {
        let bye = self.handle.disconnect(russh::Disconnect::ByApplication, "", "");
        let _ = tokio::time::timeout(CHANNEL_CLOSE_TIMEOUT, bye).await;
    }

    async fn open_channel(&self) -> Result<russh::Channel<client::Msg>, String> {
        self.handle.channel_open_session().await.map_err(|e| match e {
            russh::Error::ChannelOpenFailure(why) => format!("{COMMAND_REFUSED} ({why:?})."),
            e => format!("Failed to open SSH channel: {e}"),
        })
    }

    /// Starts `shell` in a terminal and waits until it is `ready` for the first line.
    pub async fn open_terminal(
        &self,
        shell: &str,
        limit: Duration,
        ready: impl Fn(&str) -> bool,
    ) -> Result<Terminal<'_>, String> {
        tokio::time::timeout(limit, async {
            let channel = self.open_channel().await?;
            let refused = |e: russh::Error| format!("SSH exec error: {e}");
            channel.request_pty(false, "dumb", 120, 40, 0, 0, &[]).await.map_err(refused)?;
            channel.exec(true, format!("{ADD_QNX_PATH}{shell}")).await.map_err(refused)?;
            let mut terminal = Terminal { session: self, channel };
            terminal.read(&mut String::new(), TERMINAL_QUIET, ready).await?;
            Ok(terminal)
        })
        .await
        .unwrap_or_else(|_| Err(format!("SSH command timed out after {}s", limit.as_secs())))
    }

    /// Runs `command`, sends it `input`, hands its messages to `on_msg` and returns the exit status.
    /// `None` means that `timeout` ran out.
    async fn run(
        &self,
        command: &str,
        input: Option<&[u8]>,
        timeout: Duration,
        mut on_msg: impl FnMut(ChannelMsg) -> Result<(), String>,
    ) -> Option<Result<i32, String>> {
        let mut channel = None;
        let mut end = CommandEnd { has_input: input.is_some(), ..Default::default() };

        let result = tokio::time::timeout(timeout, async {
            let (read, write) = channel.insert(self.open_channel().await?.split());
            write
                .exec(true, format!("{ADD_QNX_PATH}{command}"))
                .await
                .map_err(|e| format!("SSH exec error: {e}"))?;
            let mut on_unit = Sent { unseen_ends: &self.unseen_ends.0, end_seen: false };
            let send = async {
                for chunk in input.unwrap_or_default().chunks(UPLOAD_CHUNK_BYTES) {
                    write.data(chunk).await?;
                }
                write.eof().await
            };
            tokio::pin!(send);
            let mut sending = input.is_some();
            // Reads while it sends: a command that ends early takes no more input, and the rest of a
            // large input would wait for it until the timeout. After its status nothing more is sent: an
            // error of that would hide the status.
            loop {
                tokio::select! {
                    biased;
                    msg = end.next(read) => match msg {
                        Some(msg) => on_msg(msg)?,
                        None => break,
                    },
                    sent = &mut send, if sending && end.exit_code.is_none() => {
                        sent.map_err(|e| format!("Upload stream error: {e}"))?;
                        sending = false;
                    }
                }
            }
            let code = end.code();
            on_unit.end_seen = code.as_ref().map_or_else(|e| e.starts_with(COMMAND_REFUSED), |_| true);
            code
        })
        .await;

        if let (Some((read, write)), false) = (channel, end.closed) {
            // A full channel that nobody reads would stop the whole connection, the close included.
            drop(read);
            let _ = tokio::time::timeout(CHANNEL_CLOSE_TIMEOUT, write.close()).await;
        }
        let result = result.ok();
        match &result {
            Some(Ok(_)) => {}
            Some(Err(e)) if e.starts_with(COMMAND_REFUSED) => {}
            _ => self.lost.store(true, Ordering::Relaxed),
        }
        result
    }

    pub async fn exec(&self, command: &str, timeout: Duration) -> Result<ExecOutput, String> {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let result = self
            .run(command, None, timeout, |msg| {
                let (name, buf, data) = match msg {
                    ChannelMsg::Data { data } => ("stdout", &mut stdout, data),
                    ChannelMsg::ExtendedData { data, .. } => ("stderr", &mut stderr, data),
                    _ => return Ok(()),
                };
                if buf.len().saturating_add(data.len()) > MAX_EXEC_OUTPUT_BYTES {
                    return Err(format!(
                        "SSH command {name} exceeded {} MB safety limit",
                        MAX_EXEC_OUTPUT_BYTES / (1024 * 1024)
                    ));
                }
                buf.extend_from_slice(&data);
                Ok(())
            })
            .await
            .ok_or_else(|| format!("SSH command timed out after {}s", timeout.as_secs()))?;

        Ok(ExecOutput {
            exit_code: result?,
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// Uploads `data` to `remote_path` safely via `.tmp`, verifies with POSIX `cksum` (or, on a unit without
    /// it, by reading the file back), then atomically renames.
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
        self.upload_in_pieces(remote_path, data, mode, usize::MAX).await
    }

    /// The same, but no command takes more than `piece_bytes`. After a lost link a large file can stop at the
    /// same place again and again when it goes in one piece.
    pub async fn upload_in_pieces(
        &self,
        remote_path: &str,
        data: &[u8],
        mode: Option<&str>,
        piece_bytes: usize,
    ) -> Result<(), String> {
        validate_remote_path(remote_path)?;
        if let Some(m) = mode {
            if m.len() < 3 || m.len() > 4 || !m.bytes().all(|b| matches!(b, b'0'..=b'7')) {
                return Err(format!("Refused invalid octal file mode: {m}"));
            }
        }

        let tmp_path = format!("{remote_path}.tmp");
        self.write_checked(remote_path, &tmp_path, data, piece_bytes).await?;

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

    /// Writes `data` to `path` and compares the copy, without a rename. For a unit whose files are on another
    /// board, where the caller switches several files over together.
    pub async fn write_and_compare(&self, path: &str, data: &[u8]) -> Result<(), String> {
        validate_remote_path(path)?;
        self.write_checked(path, path, data, usize::MAX).await
    }

    /// Writes `data` to `tmp_path` and compares it. `remote_path` is the name for the user.
    async fn write_checked(
        &self,
        remote_path: &str,
        tmp_path: &str,
        data: &[u8],
        piece_bytes: usize,
    ) -> Result<(), String> {
        let parent = remote_path.rsplit_once('/').map(|(p, _)| p).unwrap_or("/");

        let (mut rest, mut write) = (data, ">");
        loop {
            let (piece, after) = rest.split_at(rest.len().min(piece_bytes));
            let timeout = transfer_timeout(piece.len());
            let mut stderr = Vec::new();
            let upload_code = self
                .run(&format!("mkdir -p '{parent}' && cat {write} '{tmp_path}'"), Some(piece), timeout, |msg| {
                    if let ChannelMsg::ExtendedData { data, .. } = msg {
                        let room = MAX_UPLOAD_STDERR_BYTES.saturating_sub(stderr.len());
                        stderr.extend(data.iter().take(room));
                    }
                    Ok(())
                })
                .await
                .ok_or_else(|| format!("Upload to {remote_path} timed out after {}s", timeout.as_secs()))??;

            if upload_code != 0 {
                return Err(format!(
                    "Remote mkdir/cat failed (exit {upload_code}) for {remote_path}: {}",
                    String::from_utf8_lossy(&stderr).trim()
                ));
            }
            if after.is_empty() {
                break;
            }
            (rest, write) = (after, ">>");
        }

        // Verify with POSIX cksum
        let want_crc = posix_cksum(data);
        let want_len = data.len();
        let chk = self
            .exec(&format!("cksum '{tmp_path}'"), Duration::from_secs(20))
            .await?;
        let parts: Vec<&str> = chk.stdout.split_whitespace().collect();
        if chk.exit_code == NOT_FOUND {
            // The unit cannot count, so the whole file comes back for the check.
            let there = self.download_bytes(tmp_path, transfer_timeout(want_len)).await?;
            if there != data {
                return Err(format!(
                    "The copy of {remote_path} on the head unit is not the same as the original ({} of {want_len} bytes).",
                    there.len()
                ));
            }
        } else if chk.exit_code != 0 {
            return Err(format!("cksum failed on {tmp_path}: {}", chk.stderr));
        } else if parts.len() < 2
            || parts[0].parse::<u32>().ok() != Some(want_crc)
            || parts[1].parse::<usize>().ok() != Some(want_len)
        {
            return Err(format!(
                "Checksum mismatch after uploading {remote_path}: expected {want_crc} {want_len}, got {}",
                chk.stdout.trim()
            ));
        }
        Ok(())
    }

    pub async fn download_bytes(
        &self,
        remote_path: &str,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        validate_remote_path(remote_path)?;
        let mut buf = Vec::new();
        let code = self
            .run(&format!("cat '{remote_path}'"), None, timeout, |msg| {
                if let ChannelMsg::Data { data } = msg {
                    if buf.len().saturating_add(data.len()) > MAX_DOWNLOAD_BYTES {
                        return Err(format!(
                            "Download of {remote_path} exceeded {} MB safety limit",
                            MAX_DOWNLOAD_BYTES / (1024 * 1024)
                        ));
                    }
                    buf.extend_from_slice(&data);
                }
                Ok(())
            })
            .await
            .ok_or_else(|| format!("Timed out downloading {remote_path}"))??;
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

/// An SSH server inside the test process, so that no head unit is needed.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use russh::keys::{ssh_key::private::Ed25519Keypair, PrivateKey};
    use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session};
    use russh::{Channel, ChannelId, Pty};
    use std::sync::Mutex;

    pub(crate) enum Step {
        Out(String),
        Err(String),
        Exit(u32),
        Eof,
        Close,
        Refuse,
        Wait(Duration),
        /// The unit goes down.
        Disconnect,
    }

    /// A command that prints `out` and ends with `code`.
    pub(crate) fn done(code: u32, out: &str) -> Vec<Step> {
        vec![Step::Out(out.into()), Step::Exit(code), Step::Eof, Step::Close]
    }

    /// Runs a read-only script in the shell of this computer.
    #[cfg(unix)]
    pub(crate) fn run_here(command: &str) -> Vec<Step> {
        run_here_with(command, b"")
    }

    #[cfg(unix)]
    pub(crate) fn run_here_with(command: &str, input: &[u8]) -> Vec<Step> {
        use std::process::{Command, Stdio};
        let mut shell = Command::new("/bin/sh")
            .args(["-c", command])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A command that does not read it has ended.
        let _ = std::io::Write::write_all(&mut shell.stdin.take().unwrap(), input);
        let out = shell.wait_with_output().unwrap();
        done(out.status.code().unwrap() as u32, &String::from_utf8_lossy(&out.stdout))
    }

    /// What the server has seen.
    #[derive(Clone, Default)]
    pub(crate) struct Seen {
        pub commands: Arc<Mutex<Vec<String>>>,
        pub closed_by_client: Arc<Mutex<usize>>,
        pub uploaded_bytes: Arc<Mutex<usize>>,
        /// What the upload sent that is answered now.
        pub last_input: Arc<Mutex<Vec<u8>>>,
    }

    struct Server<F> {
        reply: F,
        seen: Seen,
        /// Uploads get their reply after their data.
        uploads: Vec<(ChannelId, String, Vec<u8>)>,
        /// Terminals with the line that is on its way. `reply` answers every line.
        terminals: Vec<(ChannelId, String)>,
        /// Uploads get their reply at once instead.
        ends_uploads_early: bool,
    }

    impl<F: Fn(&str) -> Vec<Step> + Send + 'static> Server<F> {
        fn play(&self, id: ChannelId, command: &str, session: &Session) {
            let steps = (self.reply)(command);
            let handle = session.handle();
            tokio::spawn(async move {
                for step in steps {
                    let _ = match step {
                        Step::Out(text) => handle.data(id, text.into_bytes()).await.map_err(|_| ()),
                        Step::Err(text) => {
                            handle.extended_data(id, 1, text.into_bytes()).await.map_err(|_| ())
                        }
                        Step::Exit(code) => handle.exit_status_request(id, code).await,
                        Step::Eof => handle.eof(id).await,
                        Step::Close => handle.close(id).await,
                        Step::Refuse => handle.channel_failure(id).await,
                        Step::Wait(time) => {
                            tokio::time::sleep(time).await;
                            Ok(())
                        }
                        Step::Disconnect => handle
                            .disconnect(russh::Disconnect::ByApplication, String::new(), String::new())
                            .await
                            .map_err(|_| ()),
                    };
                }
            });
        }
    }

    impl<F: Fn(&str) -> Vec<Step> + Send + 'static> server::Handler for Server<F> {
        type Error = russh::Error;

        async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<Msg>,
            reply: ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            id: ChannelId,
            _: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(Pty, u32)],
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            self.terminals.push((id, String::new()));
            Ok(())
        }

        async fn exec_request(&mut self, id: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
            let command = String::from_utf8_lossy(data);
            // Every command gets it, so the replies need not know about it.
            let command = command.strip_prefix(ADD_QNX_PATH).expect("a command without the QNX folders").to_string();
            self.seen.commands.lock().unwrap().push(command.clone());
            if command.contains("cat >") && !self.ends_uploads_early {
                // Some servers end the output here already, because `cat > file` does not use it.
                session.eof(id)?;
                self.uploads.push((id, command, Vec::new()));
            } else {
                self.play(id, &command, session);
            }
            Ok(())
        }

        async fn data(&mut self, id: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
            if let Some((_, typed)) = self.terminals.iter_mut().find(|(terminal, _)| *terminal == id) {
                typed.push_str(&String::from_utf8_lossy(data));
                let whole = typed.rfind('\n').map_or(0, |end| end + 1);
                let lines: String = typed.drain(..whole).collect();
                for line in lines.lines() {
                    self.seen.commands.lock().unwrap().push(line.to_string());
                    // A terminal repeats what it gets.
                    session.data(id, format!("{line}\r\n").into_bytes())?;
                    self.play(id, line, session);
                }
                return Ok(());
            }
            *self.seen.uploaded_bytes.lock().unwrap() += data.len();
            if let Some((_, _, input)) = self.uploads.iter_mut().find(|(upload, ..)| *upload == id) {
                input.extend_from_slice(data);
            }
            Ok(())
        }

        async fn channel_eof(&mut self, id: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
            if let Some(at) = self.uploads.iter().position(|(upload, ..)| *upload == id) {
                let (_, command, input) = self.uploads.remove(at);
                *self.seen.last_input.lock().unwrap() = input;
                self.play(id, &command, session);
            }
            Ok(())
        }

        async fn channel_close(&mut self, _: ChannelId, _: &mut Session) -> Result<(), Self::Error> {
            *self.seen.closed_by_client.lock().unwrap() += 1;
            Ok(())
        }
    }

    /// Connects to a server that answers every command with the steps from `reply`.
    pub(crate) async fn connect(reply: impl Fn(&str) -> Vec<Step> + Send + 'static) -> (SshSession, Seen) {
        start(reply, false, config()).await
    }

    /// Like `connect`, but the commands on this server do not read their input.
    pub(crate) async fn connect_without_input(
        reply: impl Fn(&str) -> Vec<Step> + Send + 'static,
    ) -> (SshSession, Seen) {
        // The server never asks for more than this one byte.
        start(reply, true, server::Config { window_size: 1, ..config() }).await
    }

    /// Like `connect`, but uploads end before their data, which the server still takes.
    pub(crate) async fn connect_with_early_end(
        reply: impl Fn(&str) -> Vec<Step> + Send + 'static,
    ) -> (SshSession, Seen) {
        start(reply, true, config()).await
    }

    /// The same server on a port of this computer, for code that connects by itself. It takes any number of
    /// connections.
    pub(crate) async fn listen(
        reply: impl Fn(&str) -> Vec<Step> + Send + Sync + 'static,
    ) -> (u16, Seen) {
        let seen = Seen::default();
        (listen_as(|_| 7, seen.clone(), reply).await, seen)
    }

    /// Like `listen`, but the host key depends on the number of the connection, and `reply` can look at `seen`.
    pub(crate) async fn listen_as(
        host_key: impl Fn(usize) -> u8 + Send + 'static,
        seen_there: Seen,
        reply: impl Fn(&str) -> Vec<Step> + Send + Sync + 'static,
    ) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let reply = Arc::new(reply);
        tokio::spawn(async move {
            for number in 0.. {
                let Ok((stream, _)) = listener.accept().await else { break };
                let config = Arc::new(server::Config { keys: vec![key(host_key(number))], ..config() });
                let reply = reply.clone();
                let server = Server {
                    reply: move |command: &str| reply(command),
                    seen: seen_there.clone(),
                    uploads: Vec::new(),
                    terminals: Vec::new(),
                    ends_uploads_early: false,
                };
                tokio::spawn(async move {
                    if let Ok(running) = server::run_stream(config, stream, server).await {
                        let _ = running.await;
                    }
                });
            }
        });
        port
    }

    fn key(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    pub(super) fn config() -> server::Config {
        // By default the server takes a second for each refused login, such as the first question without a password.
        server::Config { keys: vec![key(7)], auth_rejection_time: Duration::ZERO, ..Default::default() }
    }

    async fn start(
        reply: impl Fn(&str) -> Vec<Step> + Send + 'static,
        ends_uploads_early: bool,
        config: server::Config,
    ) -> (SshSession, Seen) {
        let seen = Seen::default();
        let server = Server { reply, seen: seen.clone(), uploads: Vec::new(), terminals: Vec::new(), ends_uploads_early };
        let (near, far) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            if let Ok(running) = server::run_stream(Arc::new(config), far, server).await {
                let _ = running.await;
            }
        });
        let handler = HostKeyHandler { expected: None, seen: Default::default(), rejection: Default::default() };
        let mut handle = client::connect_stream(ssh_config(0), near, handler).await.unwrap();
        assert!(handle.authenticate_none("root").await.unwrap().success());
        let host_key_fingerprint = String::new();
        (SshSession { handle, host_key_fingerprint, unseen_ends: Default::default(), lost: Default::default() }, seen)
    }

    pub(crate) fn block_on<T>(test: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(test)
    }

    /// The same, but nobody waits: when all tasks sleep, the clock jumps to the next one. Only for servers
    /// from `connect`, which are in this process: while real data is on its way everything sleeps too.
    pub(crate) fn block_on_with_fast_clock<T>(test: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap().block_on(test)
    }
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
        ended_with(false, messages)
    }

    fn ended_with(has_input: bool, messages: &[ChannelMsg]) -> (usize, Result<i32, String>) {
        let mut end = CommandEnd { has_input, ..Default::default() };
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

    #[test]
    fn a_status_counts_only_when_the_output_is_complete() {
        let status = || ChannelMsg::ExitStatus { exit_status: 0 };
        let data = || ChannelMsg::Data { data: "x".into() };
        let killed = || ChannelMsg::ExitSignal {
            signal_name: russh::Sig::TERM,
            core_dumped: false,
            error_message: String::new(),
            lang_tag: String::new(),
        };
        for cut in [vec![status()], vec![data(), status()], vec![status(), data()], vec![killed()]] {
            assert!(ended(&cut).1.unwrap_err().contains("before the head unit reported"), "{cut:?}");
        }
        assert_eq!(ended(&[status(), data(), ChannelMsg::Eof]), (2, Ok(0)));
        assert_eq!(ended(&[status(), ChannelMsg::Close]).1, Ok(0));
        assert_eq!(ended(&[killed(), ChannelMsg::Eof]).1, Ok(128));
        assert_eq!(ended(&[ChannelMsg::Eof, killed()]).1, Ok(128));
    }

    #[test]
    fn with_input_only_the_status_counts() {
        use ChannelMsg::{Close, Eof, Failure};
        let status = |exit_status| ChannelMsg::ExitStatus { exit_status };
        let reason = || ChannelMsg::ExtendedData { data: "full".into(), ext: 1 };
        let upload = |messages: &[ChannelMsg]| ended_with(true, messages);

        // Success needs nothing more, wherever the output ends.
        assert_eq!(upload(&[status(0)]), (0, Ok(0)));
        assert_eq!(upload(&[Eof, status(0)]), (1, Ok(0)));
        // A failure is read up to the Close, so its reason counts in every order.
        for all in [
            [status(1), reason(), Eof, Close],
            [status(1), Eof, reason(), Close],
            [reason(), status(1), Eof, Close],
            [reason(), Eof, status(1), Close],
            [Eof, status(1), reason(), Close],
            [Eof, reason(), status(1), Close],
        ] {
            assert_eq!(upload(&all), (3, Ok(1)), "{all:?}");
            // The link can drop, or no Close arrives.
            assert_eq!(upload(&all[..3]), (3, Ok(1)), "{all:?}");
        }
        // Without a status nothing is known.
        for cut in [vec![], vec![Eof], vec![reason(), Eof], vec![Close], vec![Eof, Close]] {
            assert!(upload(&cut).1.unwrap_err().contains("before the head unit reported"), "{cut:?}");
        }
        assert!(upload(&[Failure]).1.unwrap_err().starts_with(COMMAND_REFUSED));
    }

    use super::fake::{
        block_on, block_on_with_fast_clock, connect, connect_with_early_end, connect_without_input, done, Step,
    };

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_status_shortly_after_the_end_of_output_counts() {
        block_on_with_fast_clock(async {
            let late = |_: &str| {
                vec![Step::Out("x".into()), Step::Eof, Step::Wait(Duration::from_millis(300)), Step::Exit(3)]
            };
            let (session, _) = connect(late).await;
            let out = session.exec("late", LONG).await.unwrap();
            assert_eq!((out.exit_code, out.stdout.as_str()), (3, "x"));
        });
    }

    #[test]
    fn a_server_without_a_status_does_not_use_up_the_whole_timeout() {
        block_on_with_fast_clock(async {
            let (session, seen) = connect(|_| vec![Step::Eof]).await;
            let start = Instant::now();
            let (exec, download) =
                tokio::join!(session.exec("quiet", LONG), session.download_bytes("/quiet", LONG));
            assert!(start.elapsed() < LONG / 2);
            assert!(exec.unwrap_err().contains("before the head unit reported"));
            assert!(download.unwrap_err().contains("before the head unit reported"));
            // Both channels are free again.
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(*seen.closed_by_client.lock().unwrap(), 2);
        });
    }

    #[test]
    fn a_refused_command_fails_at_once() {
        block_on(async {
            let (session, _) = connect(|_| vec![Step::Refuse]).await;
            let start = Instant::now();
            assert!(session.exec("no", LONG).await.unwrap_err().starts_with(COMMAND_REFUSED));
            assert!(session.download_bytes("/no", LONG).await.unwrap_err().starts_with(COMMAND_REFUSED));
            assert!(start.elapsed() < LONG / 2);
        });
    }

    #[test]
    fn a_timed_out_command_closes_its_channel() {
        block_on_with_fast_clock(async {
            let (session, seen) = connect(|_| vec![]).await;
            let error = session.exec("hang", Duration::from_secs(1)).await.unwrap_err();
            assert_eq!(error, "SSH command timed out after 1s");
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(*seen.closed_by_client.lock().unwrap(), 1);
        });
    }

    #[test]
    fn an_upload_without_a_status_is_an_error() {
        block_on(async {
            let sum = format!("{} 5 x", posix_cksum(b"hello"));
            let (session, _) = connect(move |command| match command {
                c if c.contains("cat > ") => vec![Step::Eof, Step::Close],
                c if c.starts_with("cksum") => done(0, &sum),
                _ => done(0, ""),
            })
            .await;
            let error = session.upload_verified("/tmp/x", b"hello", false).await.unwrap_err();
            assert!(error.contains("before the head unit reported"), "{error}");
        });
    }

    #[test]
    fn a_unit_without_cksum_sends_the_file_back_for_the_check() {
        let upload = |there: &'static str, read_code: u32| {
            block_on(async {
                let (session, seen) = connect(move |command| match command {
                    c if c.starts_with("cksum") => done(127, ""),
                    c if c.starts_with("cat '/tmp/x.tmp'") => done(read_code, there),
                    _ => done(0, ""),
                })
                .await;
                let result = session.upload_verified("/tmp/x", b"hello", false).await;
                let moved = seen.commands.lock().unwrap().iter().any(|c| c.starts_with("mv "));
                (result, moved)
            })
        };
        assert_eq!(upload("hello", 0), (Ok(()), true));
        for (there, read_code) in [("hellp", 0), ("hell", 0), ("", 0), ("hello", 1)] {
            let (result, moved) = upload(there, read_code);
            assert!(result.is_err() && !moved, "{there} {read_code}: {result:?}");
        }
        assert_eq!(
            upload("hell", 0).0.unwrap_err(),
            "The copy of /tmp/x on the head unit is not the same as the original (4 of 5 bytes)."
        );
    }

    /// The unit sends the file back over the same slow link, so that takes as long as the upload.
    #[test]
    fn a_large_file_gets_more_time_on_its_way_back_too() {
        const MB: usize = 1024 * 1024;
        let check = |seconds: u64| {
            block_on_with_fast_clock(async move {
                let (session, _) = connect(move |command| match command {
                    c if c.starts_with("cksum") => done(NOT_FOUND as u32, ""),
                    c if c.starts_with("cat '") => {
                        let mut steps = vec![Step::Wait(Duration::from_secs(seconds))];
                        steps.extend(done(0, &"x".repeat(MB)));
                        steps
                    }
                    _ => done(0, ""),
                })
                .await;
                session.upload_verified("/tmp/x", &vec![b'x'; MB], false).await
            })
        };
        assert_eq!(check(130), Ok(()));
        // It still ends.
        assert_eq!(check(137).unwrap_err(), "Timed out downloading /tmp/x.tmp");
    }

    #[test]
    fn a_failed_cksum_is_no_missing_cksum() {
        block_on(async {
            let (session, seen) =
                connect(|c| if c.starts_with("cksum") { done(1, "") } else { done(0, "hello") }).await;
            let error = session.upload_verified("/tmp/x", b"hello", false).await.unwrap_err();
            assert!(error.starts_with("cksum failed on /tmp/x.tmp"), "{error}");
            assert_eq!(seen.commands.lock().unwrap().len(), 2);
        });
    }

    /// Runs the real start of every command in the shell of this computer, with a folder in place of
    /// `/proc/boot`.
    #[cfg(unix)]
    #[test]
    fn the_folders_of_qnx_come_last_and_only_on_qnx() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("idi-path-{}", std::process::id()));
        let (first, boot) = (dir.join("first"), dir.join("boot"));
        for (folder, tool) in [(&first, "both"), (&boot, "both"), (&boot, "head_of_qnx")] {
            std::fs::create_dir_all(folder).unwrap();
            let file = folder.join(tool);
            std::fs::write(&file, format!("#!/bin/sh\necho {}\n", folder.file_name().unwrap().to_str().unwrap())).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let run = |boot: &std::path::Path, path: Option<&std::path::Path>, command: &str| {
            // Some shells fill in a missing PATH when they start.
            let start = path.map_or("unset PATH; ".to_string(), |p| format!("PATH='{}'; ", p.display()));
            let add = ADD_QNX_PATH.replace("/proc/boot", boot.to_str().unwrap());
            let out = std::process::Command::new("/bin/sh").args(["-c", &format!("{start}{add}{command}")]).output().unwrap();
            (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap().trim().to_string())
        };
        let not_there = dir.join("none");
        assert_eq!(run(&boot, Some(&first), "both; head_of_qnx"), (0, "first\nboot".into()));
        assert_eq!(
            run(&boot, Some(&first), "/bin/sh -c 'echo $PATH'").1,
            format!("{}:{}:/boot/bin:/opt/sys/bin", first.display(), boot.display())
        );
        // Without a PATH the usual folders stay, and never the current one.
        assert_eq!(run(&boot, None, "echo $PATH").1, format!("/usr/bin:/bin:/usr/sbin:/sbin:{}:/boot/bin:/opt/sys/bin", boot.display()));
        // Another system keeps what it had, and the status is that of the command.
        assert_eq!(run(&not_there, Some(&first), "echo $PATH").1, first.display().to_string());
        assert_eq!(run(&not_there, Some(&first), "head_of_qnx").0, NOT_FOUND);
        for boot in [&boot, &not_there] {
            assert_eq!(run(boot, Some(&first), "# A script can start like this.\nexit 3").0, 3);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_that_drops_in_the_output_is_an_error() {
        block_on(async {
            let (session, _) =
                connect(|_| vec![Step::Out("half".into()), Step::Exit(0), Step::Disconnect]).await;
            let error = session.exec("cut", LONG).await.unwrap_err();
            assert!(error.contains("before the head unit reported"), "{error}");
        });
    }

    #[test]
    fn an_upload_that_the_unit_does_not_take_stops_at_once() {
        block_on(async {
            let data = vec![7; 1024 * 1024];
            let start = Instant::now();

            let (session, _) = connect_without_input(|_| vec![Step::Refuse]).await;
            let error = session.upload_verified("/tmp/x", &data, false).await.unwrap_err();
            assert!(error.starts_with(COMMAND_REFUSED), "{error}");

            let full = "cat: write error: No space left on device\n";
            let (session, seen) = connect_without_input(move |_| {
                vec![Step::Err(full.into()), Step::Exit(1), Step::Eof, Step::Close]
            })
            .await;
            let error = session.upload_verified("/tmp/x", &data, false).await.unwrap_err();
            assert_eq!(
                error,
                "Remote mkdir/cat failed (exit 1) for /tmp/x: cat: write error: No space left on device"
            );
            assert_eq!(seen.commands.lock().unwrap().len(), 1);
            assert!(start.elapsed() < LONG / 2);
        });
    }

    #[test]
    fn a_unit_may_write_for_long_after_the_output_and_the_input_have_ended() {
        block_on_with_fast_clock(async {
            let late = EXIT_STATUS_GRACE + Duration::from_secs(1);
            let data = vec![7; 3 * 1024 * 1024];
            let sum = format!("{} {} x", posix_cksum(&data), data.len());
            let (slow, _) = connect(move |command| match command {
                c if c.contains("cat > ") => vec![Step::Wait(late), Step::Exit(0), Step::Close],
                c if c.starts_with("cksum") => done(0, &sum),
                _ => done(0, ""),
            })
            .await;
            // Here the input never ends.
            let (stuck, _) = connect_without_input(move |_| {
                vec![Step::Eof, Step::Wait(late), Step::Exit(1), Step::Close]
            })
            .await;
            let (slow, stuck) = tokio::join!(
                slow.upload_verified("/tmp/x", &data, false),
                stuck.upload_verified("/tmp/x", &data, false)
            );
            slow.unwrap();
            assert!(stuck.unwrap_err().contains("(exit 1)"));
        });
    }

    #[test]
    fn the_reason_of_a_failed_upload_may_follow_its_status() {
        block_on_with_fast_clock(async {
            let failed = |last: fn() -> Step| {
                connect(move |_| {
                    vec![Step::Exit(1), Step::Err("No space left on device\n".into()), last()]
                })
            };
            let (closed, _) = failed(|| Step::Close).await;
            // Not every server closes the channel in time.
            let (open, _) = failed(|| Step::Wait(LONG)).await;
            let start = Instant::now();
            let (closed, open) = tokio::join!(
                closed.upload_verified("/tmp/x", b"hello", false),
                open.upload_verified("/tmp/x", b"hello", false)
            );
            let error = "Remote mkdir/cat failed (exit 1) for /tmp/x: No space left on device";
            assert_eq!((closed.unwrap_err().as_str(), open.unwrap_err().as_str()), (error, error));
            assert!(start.elapsed() < LONG / 2);
        });
    }

    #[test]
    fn an_upload_sends_nothing_more_after_its_failure() {
        block_on_with_fast_clock(async {
            let data = vec![7; 20 * 1024 * 1024];
            let (session, seen) = connect_with_early_end(|_| {
                vec![Step::Exit(1), Step::Err("No space left on device\n".into())]
            })
            .await;
            let error = session.upload_verified("/tmp/x", &data, false).await.unwrap_err();
            assert_eq!(error, "Remote mkdir/cat failed (exit 1) for /tmp/x: No space left on device");
            let sent = *seen.uploaded_bytes.lock().unwrap();
            assert!(sent < data.len() / 2, "{sent}");
        });
    }

    /// The end `end` and then output for `time`.
    fn talkative(end: Step, time: Duration) -> Vec<Step> {
        let pause = Duration::from_millis(500);
        let mut steps = vec![end];
        for _ in 0..time.as_millis() / pause.as_millis() {
            steps.extend([Step::Err("x".into()), Step::Wait(pause)]);
        }
        steps
    }

    #[test]
    fn output_after_the_end_does_not_hold_a_command() {
        block_on_with_fast_clock(async {
            let (command, _) = connect(|_| talkative(Step::Eof, LONG)).await;
            let (upload, _) = connect(|_| talkative(Step::Exit(1), LONG)).await;
            let start = Instant::now();
            let (command, upload) = tokio::join!(
                command.exec("talk", LONG * 2),
                upload.upload_verified("/tmp/x", b"hello", false)
            );
            assert!(start.elapsed() < LONG / 2);
            assert!(command.unwrap_err().contains("before the head unit reported"));
            assert!(upload.unwrap_err().starts_with("Remote mkdir/cat failed (exit 1) for /tmp/x: x"));
        });
    }

    #[test]
    fn a_flood_without_a_pause_does_not_hold_a_command() {
        block_on(async {
            let (session, _) = connect(|_| {
                std::iter::once(Step::Eof).chain((0..20_000).map(|_| Step::Out("x".into()))).collect()
            })
            .await;
            let start = Instant::now();
            // It reads slower than the server sends, so there always is a next message.
            let read = |_| {
                std::thread::sleep(Duration::from_millis(1));
                Ok(())
            };
            let error = session.run("flood", None, LONG * 10, read).await.unwrap().unwrap_err();
            assert!(error.contains("before the head unit reported"), "{error}");
            assert!(start.elapsed() < LONG / 2);
        });
    }

    struct NeverLogsIn;

    impl russh::server::Handler for NeverLogsIn {
        type Error = russh::Error;

        async fn auth_none(&mut self, _: &str) -> Result<russh::server::Auth, Self::Error> {
            std::future::pending().await
        }
    }

    #[test]
    fn a_login_without_an_answer_ends() {
        block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let auth = SshAuth {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                user: "root".into(),
                password: String::new(),
                expected_host_key: None,
            };
            tokio::spawn(async move {
                let stream = listener.accept().await.unwrap().0;
                let running = russh::server::run_stream(Arc::new(super::fake::config()), stream, NeverLogsIn);
                let _ = running.await.unwrap().await;
            });
            let connect = SshSession::connect_within(&auth, Duration::from_millis(500));
            let result = tokio::time::timeout(LONG, connect).await.expect("no limit");
            assert_eq!(result.err().unwrap(), LOGIN_TIMED_OUT);
        });
    }

    #[test]
    fn output_after_the_status_is_read_to_its_end() {
        block_on_with_fast_clock(async {
            let time = EXIT_STATUS_GRACE + Duration::from_secs(2);
            let (session, _) = connect(move |_| {
                let mut steps = talkative(Step::Exit(3), time);
                steps.extend([Step::Out("last".into()), Step::Eof, Step::Close]);
                steps
            })
            .await;
            let out = session.exec("slow", LONG).await.unwrap();
            assert_eq!((out.exit_code, out.stdout.as_str(), out.stderr.len()), (3, "last", 14));
        });
    }

    #[test]
    fn a_command_with_much_unread_output_closes_its_channel() {
        block_on(async {
            const OTHERS: usize = 20;
            let (session, seen) = connect(|command| match command {
                "flood" => (0..1000).map(|_| Step::Out("x".into())).collect(),
                _ => vec![Step::Exit(0), Step::Eof],
            })
            .await;
            let session = Arc::new(session);
            let mut others = tokio::task::JoinSet::new();
            let stopped = session.run("flood", None, LONG, |_| {
                // First the unread output stops the connection, then the other commands fill its queue.
                std::thread::sleep(Duration::from_millis(500));
                for _ in 0..OTHERS {
                    let session = session.clone();
                    others.spawn(async move { session.exec("other", LONG).await.unwrap() });
                }
                std::thread::sleep(Duration::from_millis(500));
                Err("stopped".into())
            });
            assert_eq!(stopped.await, Some(Err("stopped".into())));
            assert_eq!(others.join_all().await.len(), OTHERS);
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(*seen.closed_by_client.lock().unwrap(), OTHERS + 1);
        });
    }

    #[test]
    fn an_upload_in_pieces_arrives_completely() {
        let run = |data: Vec<u8>, piece: usize, fails_at: usize| {
            block_on(async move {
                let there = Arc::new(std::sync::Mutex::new((Vec::new(), 0)));
                let (file, seen) = (there.clone(), fake::Seen::default());
                let input = seen.last_input.clone();
                let port = fake::listen_as(|_| 7, seen.clone(), move |command| {
                    let (file, uploads) = &mut *file.lock().unwrap();
                    let input = std::mem::take(&mut *input.lock().unwrap());
                    if command.starts_with("cksum ") {
                        return done(0, &format!("{} {} /tmp/x.tmp\n", posix_cksum(file), file.len()));
                    }
                    if command.contains("cat >") {
                        if command.ends_with("cat > '/tmp/x.tmp'") {
                            file.clear();
                        } else {
                            assert!(command.ends_with("cat >> '/tmp/x.tmp'"), "{command}");
                        }
                        file.extend(input);
                        *uploads += 1;
                    }
                    done((*uploads == fails_at) as u32, "")
                })
                .await;
                let auth = SshAuth {
                    host: "127.0.0.1".into(),
                    port,
                    user: "root".into(),
                    password: String::new(),
                    expected_host_key: None,
                };
                let session = SshSession::connect(&auth).await.unwrap();
                let result = session.upload_in_pieces("/tmp/x", &data, Some("644"), piece).await;
                let (file, uploads) = there.lock().unwrap().clone();
                let moved = seen.commands.lock().unwrap().iter().any(|c| c.contains("mv -f"));
                assert_eq!(moved, result.is_ok());
                (result, file == data, uploads)
            })
        };
        let data: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        assert_eq!(run(data.clone(), usize::MAX, 0), (Ok(()), true, 1));
        assert_eq!(run(data.clone(), 64 * 1024, 0), (Ok(()), true, 4));
        assert_eq!(run(data[..128 * 1024].to_vec(), 64 * 1024, 0), (Ok(()), true, 2));
        assert_eq!(run(Vec::new(), 64 * 1024, 0), (Ok(()), true, 1));
        let (result, complete, uploads) = run(data, 64 * 1024, 2);
        assert!(result.unwrap_err().starts_with("Remote mkdir/cat failed (exit 1) for /tmp/x"));
        assert!(!complete && uploads == 2);
    }

    #[test]
    fn a_large_file_gets_more_time() {
        assert_eq!(transfer_timeout(0), TRANSFER_TIMEOUT);
        assert_eq!(transfer_timeout(64 * 1024), Duration::from_secs(121));
        // The largest file of the NBT package.
        assert_eq!(transfer_timeout(5_261_550), Duration::from_secs(200));
        assert!(transfer_timeout(usize::MAX) > TRANSFER_TIMEOUT);
    }

    #[test]
    fn only_a_missing_answer_shows_a_lost_link() {
        let lost = |reply: fn() -> Vec<Step>| {
            block_on(async {
                let (session, _) = connect(move |_| reply()).await;
                let _ = session.exec("x", Duration::from_millis(500)).await;
                session.is_lost()
            })
        };
        assert!(!lost(|| done(0, "")));
        assert!(!lost(|| done(1, "")));
        assert!(!lost(|| vec![Step::Refuse]));
        assert!(lost(Vec::new));
        assert!(lost(|| vec![Step::Disconnect]));
        assert!(lost(|| vec![Step::Eof, Step::Close]));
        block_on(async {
            // A command that never reached the unit does not run there, but the link is gone.
            let (session, seen) = connect(|_| done(0, "")).await;
            session.close().await;
            assert!(session.exec("x", LONG).await.is_err());
            assert!(session.is_lost() && session.unseen_ends().count() == 0);
            assert!(seen.commands.lock().unwrap().is_empty());
        });
    }

    #[test]
    fn a_large_upload_arrives_completely() {
        block_on(async {
            let data = vec![7; 5 * 1024 * 1024];
            let sum = format!("{} {} x", posix_cksum(&data), data.len());
            let (session, seen) =
                connect(move |command| done(0, if command.starts_with("cksum") { &sum } else { "" })).await;
            session.upload_verified("/tmp/x", &data, false).await.unwrap();
            assert_eq!(*seen.uploaded_bytes.lock().unwrap(), data.len());
        });
    }

    #[test]
    fn a_complete_upload_does_not_need_a_close() {
        block_on(async {
            let sum = format!("{} 5 x", posix_cksum(b"hello"));
            let (session, _) = connect(move |command| match command {
                c if c.contains("cat > ") => vec![Step::Exit(0), Step::Eof],
                c if c.starts_with("cksum") => done(0, &sum),
                _ => done(0, ""),
            })
            .await;
            let start = Instant::now();
            session.upload_verified("/tmp/x", b"hello", false).await.unwrap();
            assert!(start.elapsed() < EXIT_STATUS_GRACE);
        });
    }
}
