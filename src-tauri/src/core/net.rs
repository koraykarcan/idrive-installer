use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Read, Result as IoResult, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// What an address does on a port. The later ones say more about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortState {
    NoAnswer,
    /// Something is there, and this port is closed.
    Refused,
    /// The port is open, but no SSH server answers on it.
    NotSsh,
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortReport {
    pub port: u16,
    pub state: PortState,
}

/// How far the way to the head unit works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// This computer has no link-local address, so no ENET cable that works.
    NoAdapter,
    /// There is an address, but nothing answers.
    NoAnswer,
    /// Only the gateway of the car answers.
    GatewayOnly,
    /// A device answers, but not with SSH. Nothing shows which device it is.
    SshClosed,
    /// SSH answers.
    Ready,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Discovery {
    pub state: ConnectionState,
    pub units: Vec<DiscoveredUnit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredUnit {
    pub ip: String,
    pub source: String,
    pub gateway_ip: Option<String>,
    /// The ports on which SSH answers.
    pub ssh_ports_open: Vec<u16>,
    pub ports: Vec<PortReport>,
    pub vin: Option<String>,
    pub svk_swfl: Vec<String>,
}

/// A network interface of this computer with one of its addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Adapter {
    ip: Ipv4Addr,
    name: String,
    index: Option<u32>,
}

fn is_link_local(ip: Ipv4Addr) -> bool {
    ip.octets()[..2] == [169, 254]
}

/// All IPv4 addresses of this computer.
fn local_adapters() -> Vec<Adapter> {
    let mut out: Vec<Adapter> = Vec::new();
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if let IpAddr::V4(ip) = iface.ip() {
            if !out.iter().any(|a| a.ip == ip) {
                out.push(Adapter { ip, name: iface.name, index: iface.index });
            }
        }
    }
    out
}

/// The interfaces that an ENET cable can be on: those with a link-local (169.254.x.x) address.
fn cable_adapters() -> Vec<Adapter> {
    local_adapters().into_iter().filter(|a| is_link_local(a.ip)).collect()
}

/// Makes the socket use this adapter. The address alone does that on Windows. On Linux and macOS the
/// interface has to be named too, because every one with a link-local address leads to the same network
/// 169.254.0.0/16. If the system refuses that, the address still has to do.
fn use_adapter(socket: &socket2::Socket, adapter: &Adapter) -> IoResult<()> {
    #[cfg(target_os = "linux")]
    let _ = socket.bind_device(Some(adapter.name.as_bytes()));
    #[cfg(target_os = "macos")]
    let _ = socket.bind_device_by_index_v4(adapter.index.and_then(std::num::NonZeroU32::new));
    socket.bind(&SocketAddr::new(IpAddr::V4(adapter.ip), 0).into())
}

fn connect_from(adapter: Option<&Adapter>, addr: &SocketAddr, timeout: Duration) -> IoResult<TcpStream> {
    let Some(adapter) = adapter else {
        return TcpStream::connect_timeout(addr, timeout);
    };
    let s = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    use_adapter(&s, adapter)?;
    s.connect_timeout(&(*addr).into(), timeout)?;
    Ok(s.into())
}

/// How long the other adapters may take when one has refused. A head unit on the cable answers at once, and an
/// adapter without one would hold every "SSH is closed" for the whole time of a connection.
const AFTER_A_REFUSAL: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 3000 });
/// How long a server on one of several adapters may take for its greeting. A head unit that is still starting
/// needs a moment, and a proxy on another adapter never greets.
const SLOW_GREETING: Duration = Duration::from_secs(6);
const GREETING_MARGIN: Duration = Duration::from_millis(500);

/// The adapter on which an address proved to be the car: the gateway with its answer, a head unit with its SSH
/// greeting. A refusal or an open port proves nothing, because a router, a VPN or a proxy on another adapter does
/// the same. It only matters for computers with two or more adapters.
#[derive(Default)]
struct Routes(Mutex<Option<HashMap<Ipv4Addr, Adapter>>>);

static ROUTES: Routes = Routes(Mutex::new(None));

impl Routes {
    fn get(&self, ip: Ipv4Addr) -> Option<Adapter> {
        self.0.lock().unwrap().as_ref()?.get(&ip).cloned()
    }

    fn set(&self, ip: Ipv4Addr, adapter: Option<Adapter>) {
        let mut routes = self.0.lock().unwrap();
        let routes = routes.get_or_insert_with(HashMap::new);
        match adapter {
            Some(adapter) => routes.insert(ip, adapter),
            None => routes.remove(&ip),
        };
    }

    /// What the search has seen at an address. Nothing there can replace the adapter on which the gateway gave
    /// its answer. After an answer that is not SSH, the next connection looks on all adapters.
    fn learn(&self, ip: Ipv4Addr, source: &str, adapter: Option<Adapter>, answer: PortState) {
        if source != GATEWAY && answer != PortState::NoAnswer && is_link_local(ip) {
            self.set(ip, adapter.filter(|_| answer == PortState::Ssh));
        }
    }

    /// Runs `connect` with the adapter on which `ip` proved itself. If that is not known, or if `ip` refuses or
    /// does not greet there, all are tried at the same time.
    ///
    /// `greets`: what the server at the other end says first in this time. The first one that introduces itself
    /// counts, and its adapter is remembered. If such a server never speaks first, the first connection counts,
    /// but it proves nothing.
    fn connect<T: Send + 'static>(
        &self,
        ip: Ipv4Addr,
        adapters: Vec<Adapter>,
        connect: impl Fn(Option<&Adapter>) -> IoResult<T> + Send + Sync + 'static,
        greets: impl Fn(&T, Duration) -> Greeting + Send + Sync + 'static,
    ) -> IoResult<T> {
        if adapters.len() < 2 {
            return connect(adapters.first());
        }
        if let Some(known) = self.get(ip).filter(|known| adapters.contains(known)) {
            let result = connect(Some(&known));
            if result.as_ref().is_ok_and(|link| matches!(greets(link, GREETING), Greeting::Ssh | Greeting::NotExpected)) {
                return result;
            }
            // The cable may be on another adapter now. A refusal or a server that is not SSH leaves time to look
            // there at once, and otherwise the next attempt does it.
            self.set(ip, None);
            if result.as_ref().is_err_and(|e| e.kind() != ErrorKind::ConnectionRefused) {
                return result;
            }
        }
        let (answers, first) = mpsc::channel();
        let ask = Arc::new((connect, greets));
        for adapter in adapters {
            let (answers, ask) = (answers.clone(), ask.clone());
            // Nobody waits for the others: a connection that comes too late closes by itself.
            std::thread::spawn(move || {
                let (connect, greets) = &*ask;
                let answer = match connect(Some(&adapter)) {
                    Err(e) => Answer::Failed(e),
                    Ok(link) => {
                        let _ = answers.send(Answer::Accepted);
                        let greeting = greets(&link, SLOW_GREETING);
                        Answer::Link(link, adapter, greeting)
                    }
                };
                let _ = answers.send(answer);
            });
        }
        drop(answers);
        let mut why = Error::from(ErrorKind::TimedOut);
        // A connection without a greeting, and whether it is still open.
        let mut fallback: Option<(T, bool)> = None;
        // When to stop: some time after the first answer that is of no use, but not before everything that has
        // accepted could greet.
        let mut until = None;
        let (mut accepted, mut greeting_until) = (0, Instant::now());
        loop {
            let next = match until {
                None => first.recv().ok(),
                Some(until) => {
                    let until = if accepted > 0 { greeting_until.max(until) } else { until };
                    first.recv_timeout(until.saturating_duration_since(Instant::now())).ok()
                }
            };
            match next {
                Some(Answer::Accepted) => {
                    accepted += 1;
                    greeting_until = Instant::now() + SLOW_GREETING + GREETING_MARGIN;
                }
                Some(Answer::Link(link, adapter, Greeting::Ssh)) => {
                    self.set(ip, Some(adapter));
                    return Ok(link);
                }
                Some(Answer::Link(link, _, Greeting::NotExpected)) => return Ok(link),
                Some(Answer::Link(link, _, greeting)) => {
                    accepted -= 1;
                    until.get_or_insert_with(|| Instant::now() + AFTER_A_REFUSAL);
                    let open = greeting == Greeting::Silent;
                    if fallback.as_ref().is_none_or(|(_, other)| open && !other) {
                        fallback = Some((link, open));
                    }
                }
                // A refusal says more than no answer.
                Some(Answer::Failed(e)) if e.kind() == ErrorKind::ConnectionRefused => {
                    until.get_or_insert_with(|| Instant::now() + AFTER_A_REFUSAL);
                    why = e;
                }
                Some(Answer::Failed(e)) if why.kind() != ErrorKind::ConnectionRefused => why = e,
                Some(Answer::Failed(_)) => {}
                // The caller gives a silent one more time and says what is wrong with it.
                None => return fallback.map(|(link, _)| link).ok_or(why),
            }
        }
    }
}

/// What a server says first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Greeting {
    Ssh,
    /// Nothing so far.
    Silent,
    /// Something else, or it has closed the connection.
    Other,
    /// Such a server never speaks first, so nobody has waited for it.
    NotExpected,
}

/// What one adapter has to say while all are tried.
enum Answer<T> {
    Failed(Error),
    /// There is a connection. What it is worth follows.
    Accepted,
    Link(T, Adapter, Greeting),
}

/// Connects to the SSH server at `addr`. An address on the ENET cable (169.254.x.x) is reached through the adapter
/// on which it greets, so that a laptop with Wi-Fi and other adapters does not look for it on the wrong one.
pub fn tcp_connect_car(addr: &SocketAddr, timeout: Duration) -> IoResult<TcpStream> {
    connect_car(addr, timeout, greeting_of)
}

fn connect_car(
    addr: &SocketAddr,
    timeout: Duration,
    greets: impl Fn(&TcpStream, Duration) -> Greeting + Send + Sync + 'static,
) -> IoResult<TcpStream> {
    let addr = *addr;
    match addr {
        SocketAddr::V4(v4) if is_link_local(*v4.ip()) => {
            ROUTES.connect(*v4.ip(), cable_adapters(), move |adapter| connect_from(adapter, &addr, timeout), greets)
        }
        _ => connect_from(None, &addr, timeout),
    }
}

/// Connects to the gateway. It does not speak first over TCP, so a gateway whose address the user typed is asked
/// over UDP before: that shows its adapter.
fn connect_gateway(gw: IpAddr, timeout: Duration) -> IoResult<TcpStream> {
    if let IpAddr::V4(ip) = gw {
        if is_link_local(ip) && ROUTES.get(ip).is_none() && cable_adapters().len() > 1 {
            discover_gateway_udp();
        }
    }
    connect_car(&SocketAddr::new(gw, 6801), timeout, |_, _| Greeting::NotExpected)
}

pub fn hsfz_frame(ctrl: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(6 + payload.len());
    f.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    f.extend_from_slice(&ctrl.to_be_bytes());
    f.extend_from_slice(payload);
    f
}

/// How long the gateway may take to say that it is there.
const GATEWAY_ANSWER: Duration = Duration::from_millis(1500);
const VEHICLE_IDENTIFICATION: u16 = 0x0011;

/// Whether a UDP message is the answer of a BMW gateway to the vehicle identification: an HSFZ frame with the
/// same control word and a text like "DIAGADR10BMWMAC001122334455BMWVINWBA...". Other devices answer broadcasts
/// too.
fn is_vehicle_identification(message: &[u8]) -> bool {
    let Some((header, text)) = message.split_first_chunk::<6>() else {
        return false;
    };
    let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let control = u16::from_be_bytes([header[4], header[5]]);
    control == VEHICLE_IDENTIFICATION
        && text.get(..length).is_some_and(|text| {
            [&b"BMWMAC"[..], b"BMWVIN"].iter().any(|word| text.windows(word.len()).any(|w| w == *word))
        })
}

/// Returns the first gateway that answers on one of the sockets until `deadline`. Everything else is ignored.
fn wait_for_gateway<'a, T>(
    sockets: &'a [(T, UdpSocket)],
    own: &[Ipv4Addr],
    deadline: Instant,
) -> Option<(Ipv4Addr, &'a T)> {
    let mut buf = [0u8; 512];
    while !sockets.is_empty() && Instant::now() < deadline {
        for (adapter, socket) in sockets {
            // Windows reports a closed port at the other end as an error here. The next message can be good.
            for _ in 0..64 {
                match socket.recv_from(&mut buf) {
                    Ok((n, SocketAddr::V4(from)))
                        if !own.contains(from.ip()) && is_vehicle_identification(&buf[..n]) =>
                    {
                        return Some((*from.ip(), adapter));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    _ => {}
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

/// A socket that has asked for the gateway through `adapter`, or in any way if there is no ENET adapter.
fn ask_for_gateway(adapter: Option<&Adapter>) -> IoResult<UdpSocket> {
    let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    match adapter {
        Some(adapter) => use_adapter(&s, adapter)?,
        None => s.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0).into())?,
    }
    let socket = UdpSocket::from(s);
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    let _ = socket.send_to(&hsfz_frame(VEHICLE_IDENTIFICATION, &[]), (Ipv4Addr::BROADCAST, 6811));
    Ok(socket)
}

/// The gateway, and the ENET adapter on which it answered.
fn find_gateway(adapters: &[Adapter], own: &[Ipv4Addr]) -> Option<(Ipv4Addr, Option<Adapter>)> {
    let ways: Vec<Option<Adapter>> =
        if adapters.is_empty() { vec![None] } else { adapters.iter().cloned().map(Some).collect() };
    let sockets: Vec<(Option<Adapter>, UdpSocket)> =
        ways.into_iter().filter_map(|way| ask_for_gateway(way.as_ref()).ok().map(|s| (way, s))).collect();
    let (gateway, adapter) = wait_for_gateway(&sockets, own, Instant::now() + GATEWAY_ANSWER)?;
    ROUTES.set(gateway, adapter.clone());
    Some((gateway, adapter.clone()))
}

/// Broadcasts HSFZ vehicle identification (UDP 6811) on all link-local interfaces to find the BMW gateway.
pub fn discover_gateway_udp() -> Option<Ipv4Addr> {
    let all = local_adapters();
    let own: Vec<Ipv4Addr> = all.iter().map(|a| a.ip).collect();
    let cable: Vec<Adapter> = all.into_iter().filter(|a| is_link_local(a.ip)).collect();
    find_gateway(&cable, &own).map(|(gateway, _)| gateway)
}

/// Parses 169.254.x.x neighbor IPs from `arp -an` / `arp -a` output.
pub fn parse_arp_link_local(text: &str) -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    for token in text.split(|c: char| !c.is_ascii_digit() && c != '.') {
        if token.starts_with("169.254.") {
            if let Ok(ip) = token.parse::<Ipv4Addr>() {
                // Link-local is a /16: only its first and last address are reserved. EntryNav2
                // itself answers on 169.254.1.0, so a trailing .0 must not be dropped.
                let host = u16::from_be_bytes([ip.octets()[2], ip.octets()[3]]);
                if host != 0 && host != u16::MAX && !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
    }
    ips
}

fn arp_candidates() -> Vec<Ipv4Addr> {
    let args = if cfg!(windows) { ["-a"] } else { ["-an"] };
    let Ok(out) = Command::new("arp").args(args).output() else {
        return Vec::new();
    };
    parse_arp_link_local(&String::from_utf8_lossy(&out.stdout))
}

/// How long the gateway may take for its next message.
const ANSWER: Duration = Duration::from_secs(6);
/// How long a reset may take in all. A busy unit says so with NRC 0x78 and may then take up to 5 seconds for
/// its next message (P2* of ISO 14229-2), as often as it wants. A minute allows for at least ten of them.
const RESET_LIMIT: Duration = Duration::from_secs(60);

/// How long a read may take in all.
const READ_LIMIT: Duration = Duration::from_secs(60);

fn gateway_read_on_sock(sock: &mut TcpStream, ecu: u8, uds: &[u8], end: Instant) -> Result<Vec<u8>, String> {
    let mut payload = Vec::with_capacity(2 + uds.len());
    payload.push(0xF4);
    payload.push(ecu);
    payload.extend_from_slice(uds);
    sock.write_all(&hsfz_frame(0x0001, &payload))
        .map_err(|e| format!("HSFZ write error: {e}"))?;

    let mut deadline = end.min(Instant::now() + ANSWER);
    loop {
        let hdr = read_exact_deadline(sock, 6, deadline)?;
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let ctrl = u16::from_be_bytes([hdr[4], hdr[5]]);
        if len > 65536 {
            return Err(format!("Invalid HSFZ frame length ({len})"));
        }
        let body = read_exact_deadline(sock, len, deadline)?;
        match ctrl {
            0x0012 => {
                let _ = write_all_deadline(sock, &hsfz_frame(0x0013, &[0xF4]), deadline);
            }
            0x0001 if body.len() >= 3 && body[0] == ecu => {
                let r = body[2..].to_vec();
                if r.len() >= 3 && r[0] == 0x7F && r[2] == 0x78 {
                    deadline = end.min(Instant::now() + ANSWER);
                    continue;
                }
                return Ok(r);
            }
            _ => {}
        }
    }
}

/// Sends a read-only UDS request through the HSFZ gateway (TCP 6801, tester 0xF4).
pub fn gateway_read(gw: IpAddr, ecu: u8, uds: &[u8]) -> Result<Vec<u8>, String> {
    let mut sock = connect_gateway(gw, Duration::from_secs(5))
        .map_err(|e| format!("Cannot reach HSFZ gateway {gw}:6801 ({e})"))?;
    gateway_read_on_sock(&mut sock, ecu, uds, Instant::now() + READ_LIMIT)
}

/// Sends UDS ECU Hard Reset (0x11 0x01) to head unit (ECU 0x63) via HSFZ gateway.
pub fn gateway_reboot_hu(gw: IpAddr) -> Result<(), String> {
    let mut sock = connect_gateway(gw, Duration::from_secs(5))
        .map_err(|e| format!("Cannot reach HSFZ gateway {gw}:6801 ({e})"))?;
    gateway_reset_on_sock(&mut sock, RESET_LIMIT)
}

fn gateway_reset_on_sock(sock: &mut TcpStream, limit: Duration) -> Result<(), String> {
    let end = Instant::now() + limit;
    let next_answer = || end.min(Instant::now() + ANSWER);
    let req = hsfz_frame(0x0001, &[0xF4, 0x63, 0x11, 0x01]);
    let mut deadline = next_answer();
    write_all_deadline(sock, &req, deadline)?;

    let mut retries = 0u8;
    loop {
        let hdr = read_exact_deadline(sock, 6, deadline)?;
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let ctrl = u16::from_be_bytes([hdr[4], hdr[5]]);
        if len > 4096 {
            return Err(format!("Invalid HSFZ frame length ({len})"));
        }
        let body = read_exact_deadline(sock, len, deadline)?;
        match ctrl {
            0x0002 => continue,
            0x0012 => {
                let _ = write_all_deadline(sock, &hsfz_frame(0x0013, &[0xF4]), deadline);
                continue;
            }
            0x0001 if body.len() >= 4 => {
                let uds = &body[2..];
                if uds.len() >= 2 && uds[0] == 0x51 && uds[1] == 0x01 {
                    return Ok(());
                }
                if uds.len() >= 3 && uds[0] == 0x7F && uds[1] == 0x11 {
                    match uds[2] {
                        0x78 => deadline = next_answer(),
                        0x21 if retries < 3 => {
                            retries += 1;
                            std::thread::sleep(Duration::from_millis(250));
                            deadline = next_answer();
                            write_all_deadline(sock, &req, deadline)?;
                        }
                        code => return Err(format!("Head unit refused reset (UDS NRC 0x{code:02X})")),
                    }
                }
            }
            _ => {}
        }
    }
}

/// A gateway that sends without reading stops a write.
fn write_all_deadline(sock: &mut TcpStream, data: &[u8], deadline: Instant) -> Result<(), String> {
    let mut done = 0;
    while done < data.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("Timed out waiting for HSFZ gateway response".into());
        }
        sock.set_write_timeout(Some(left)).map_err(|e| e.to_string())?;
        match sock.write(&data[done..]) {
            Ok(0) => return Err("HSFZ write error: the gateway closed the connection".into()),
            Ok(sent) => done += sent,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("HSFZ write error: {e}")),
        }
    }
    Ok(())
}

fn read_exact_deadline(sock: &mut TcpStream, n: usize, deadline: Instant) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    let mut have = 0;
    // Not `read_exact`: it would wait this long for every byte.
    while have < n {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("Timed out waiting for HSFZ gateway response".into());
        }
        sock.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
        match sock.read(&mut buf[have..]) {
            Ok(0) => return Err("HSFZ read failed: the gateway closed the connection".into()),
            Ok(got) => have += got,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("HSFZ read failed: {e}")),
        }
    }
    Ok(buf)
}

/// Parses SWFL entries (class 0x08) from an SVK response payload (bytes after 0x62 0xF1 0x01).
pub fn parse_svk_swfl(svk: &[u8]) -> Result<Vec<(u8, u8, u8)>, String> {
    if svk.len() < 4 {
        return Err("SVK response too short".into());
    }
    let n = u16::from_be_bytes([svk[2], svk[3]]) as usize;
    let first = svk
        .len()
        .checked_sub(n * 8)
        .filter(|&f| f >= 4)
        .ok_or_else(|| "SVK entry table length mismatch".to_string())?;
    Ok(svk[first..]
        .chunks(8)
        .filter(|e| e[0] == 0x08)
        .map(|e| (e[5], e[6], e[7]))
        .collect())
}

/// Safety gate for Xayanix/nbt-evo-ssh-unlocker: strictly requires all SWFL parts to be 007.xxx.
pub fn verify_evo_007_family(swfl: &[(u8, u8, u8)]) -> Result<(), String> {
    if swfl.is_empty() {
        return Err("Head unit reported no SWFL software versions".into());
    }
    if let Some(bad) = swfl.iter().find(|e| e.0 != 7) {
        return Err(format!(
            "Software {:03}.{:03}.{:03} is NOT in the 007.xxx family required by NBT-Evo SSH Unlocker. Refused to prevent bricking.",
            bad.0, bad.1, bad.2
        ));
    }
    Ok(())
}

/// Windows tries a refused connection two more times and says so only after about 2.1 seconds. With less time
/// a closed port looks like no answer.
const PORT_ANSWER: Duration = Duration::from_secs(3);
/// How long an SSH server may take for its first line.
const GREETING: Duration = Duration::from_secs(3);
/// The search asks the gateway for the car's data while it looks at the ports, and stops both after this time.
const CAR_DATA_LIMIT: Duration = Duration::from_secs(6);
const SSH_PORTS: [u16; 2] = [22, 31];
const GATEWAY: &str = "HSFZ Gateway";

/// Whether the server introduces itself as SSH. It may send other lines before that (RFC 4253, 4.2). Everything it
/// sent is still there for who reads next.
fn greeting_of(link: &TcpStream, limit: Duration) -> Greeting {
    let end = Instant::now() + limit;
    let mut text = [0; 4096];
    let mut seen = 0;
    let greeting = loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break if seen == 0 { Greeting::Silent } else { Greeting::Other };
        }
        if link.set_read_timeout(Some(left)).is_err() {
            break Greeting::Other;
        }
        match link.peek(&mut text) {
            Ok(0) => break Greeting::Other,
            Ok(n) if text[..n].starts_with(b"SSH-") || text[..n].windows(5).any(|w| w == b"\nSSH-") => {
                break Greeting::Ssh;
            }
            Ok(n) if n == text.len() => break Greeting::Other,
            // It returns at once as long as there is something, also if nothing is new.
            Ok(n) => {
                if n == seen {
                    std::thread::sleep(Duration::from_millis(20));
                }
                seen = n;
            }
            // The time is up: see above.
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break Greeting::Other,
        }
    };
    if link.set_read_timeout(None).is_err() { Greeting::Other } else { greeting }
}

fn port_state(connected: IoResult<TcpStream>) -> PortState {
    match connected {
        Ok(link) => match greeting_of(&link, GREETING) {
            Greeting::Ssh => PortState::Ssh,
            _ => PortState::NotSsh,
        },
        Err(e) if e.kind() == ErrorKind::ConnectionRefused => PortState::Refused,
        Err(_) => PortState::NoAnswer,
    }
}

/// Whether an SSH server answers there. `false` also means that nobody knows.
pub fn ssh_answers(host: &str, port: u16) -> bool {
    let addr = (host, port).to_socket_addrs().ok().and_then(|mut found| found.next());
    addr.is_some_and(|addr| port_state(tcp_connect_car(&addr, GREETING)) == PortState::Ssh)
}

/// What one address does on the SSH ports, seen from one adapter.
type Seen = Vec<PortReport>;

fn best(ports: &[PortReport]) -> PortState {
    ports.iter().map(|p| p.state).max().unwrap_or(PortState::NoAnswer)
}

/// Asks every address on both ports through every adapter, all at the same time. Returns for each address what
/// was seen on the adapter where it answered best. Between equal ones the first adapter counts.
fn look_at_ports(
    addresses: &[Ipv4Addr],
    adapters: &[Option<Adapter>],
    look: impl Fn(Option<&Adapter>, SocketAddr) -> PortState + Sync,
) -> Vec<(Option<Adapter>, Seen)> {
    let look = &look;
    std::thread::scope(|s| {
        let asked: Vec<Vec<_>> = addresses
            .iter()
            .map(|&ip| {
                adapters
                    .iter()
                    .map(|adapter| {
                        let ports = SSH_PORTS
                            .map(|port| (port, s.spawn(move || look(adapter.as_ref(), SocketAddr::from((ip, port))))));
                        (adapter, ports)
                    })
                    .collect()
            })
            .collect();
        asked
            .into_iter()
            .map(|ways| {
                let mut found: (Option<Adapter>, Seen) = (None, Vec::new());
                for (adapter, ports) in ways {
                    let seen: Seen = ports
                        .into_iter()
                        .map(|(port, state)| PortReport { port, state: state.join().unwrap_or(PortState::NoAnswer) })
                        .collect();
                    if found.1.is_empty() || best(&seen) > best(&found.1) {
                        found = (adapter.clone(), seen);
                    }
                }
                found
            })
            .collect()
    })
}

/// What the search has shown. `ports` are the best answers of each address with its source.
fn connection_state(has_adapter: bool, ports: &[(&str, PortState)]) -> ConnectionState {
    let ready = ports.iter().any(|(_, state)| *state == PortState::Ssh);
    // Without an ENET adapter, a router or a VPN can be what refuses a link-local address. A gateway that
    // refuses is only itself.
    let device = has_adapter && ports.iter().any(|(source, state)| *source != GATEWAY && *state != PortState::NoAnswer);
    let gateway = ports.iter().any(|(source, _)| *source == GATEWAY);
    match () {
        _ if ready => ConnectionState::Ready,
        _ if device => ConnectionState::SshClosed,
        _ if gateway => ConnectionState::GatewayOnly,
        _ if has_adapter => ConnectionState::NoAnswer,
        _ => ConnectionState::NoAdapter,
    }
}

/// The addresses to look at, with where they come from. This computer is none of them.
fn candidates(gateway: Option<Ipv4Addr>, neighbours: Vec<Ipv4Addr>, own: &[Ipv4Addr]) -> Vec<(Ipv4Addr, &'static str)> {
    let defaults = [
        Ipv4Addr::new(169, 254, 1, 0), // EntryNav2 (vbr0)
        Ipv4Addr::new(169, 254, 199, 99),
        Ipv4Addr::new(169, 254, 199, 119),
    ];
    let mut out: Vec<(Ipv4Addr, &'static str)> = Vec::new();
    let all = gateway.into_iter().map(|ip| (ip, GATEWAY));
    let all = all.chain(neighbours.into_iter().map(|ip| (ip, "ARP Neighbor")));
    for (ip, source) in all.chain(defaults.map(|ip| (ip, "Default ENET"))) {
        if !own.contains(&ip) && !out.iter().any(|(c, _)| *c == ip) {
            out.push((ip, source));
        }
    }
    out
}

/// The VIN and the software numbers of the head unit, as far as the gateway gives them in time.
fn read_car_data(gateway: Ipv4Addr) -> (Option<String>, Vec<String>) {
    let end = Instant::now() + CAR_DATA_LIMIT;
    let Ok(mut sock) = connect_gateway(IpAddr::V4(gateway), PORT_ANSWER) else {
        return (None, Vec::new());
    };
    let vin = gateway_read_on_sock(&mut sock, 0x63, &[0x22, 0xF1, 0x90], end)
        .ok()
        .filter(|r| r.len() >= 20 && r[..3] == [0x62, 0xF1, 0x90])
        .map(|r| String::from_utf8_lossy(&r[3..20]).trim().to_string());
    let swfl = gateway_read_on_sock(&mut sock, 0x63, &[0x22, 0xF1, 0x01], end)
        .ok()
        .filter(|r| r.len() > 6 && r[..3] == [0x62, 0xF1, 0x01])
        .and_then(|r| parse_svk_swfl(&r[3..]).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|(a, b, c)| format!("{a:03}.{b:03}.{c:03}"))
        .collect();
    (vin, swfl)
}

/// Looks for the head unit on ENET: at the gateway, the ARP neighbours and the known default addresses. Every
/// address where something answers is in the result, also with SSH closed. Takes at most about 8 seconds.
pub fn discover_head_units() -> Discovery {
    let all = local_adapters();
    let own: Vec<Ipv4Addr> = all.iter().map(|a| a.ip).collect();
    let mut cable: Vec<Adapter> = all.into_iter().filter(|a| is_link_local(a.ip)).collect();
    let gateway = find_gateway(&cable, &own);
    if let Some((_, Some(adapter))) = &gateway {
        // The car is on this one, so it counts first.
        cable.sort_by_key(|a| a != adapter);
    }
    let gateway = gateway.map(|(ip, _)| ip);
    let candidates = candidates(gateway, arp_candidates(), &own);
    let addresses: Vec<Ipv4Addr> = candidates.iter().map(|(ip, _)| *ip).collect();
    let ways: Vec<Option<Adapter>> =
        if cable.is_empty() { vec![None] } else { cable.iter().cloned().map(Some).collect() };

    let ((vin, svk_swfl), seen) = std::thread::scope(|s| {
        let car_data = s.spawn(move || gateway.map(read_car_data).unwrap_or_default());
        let seen = look_at_ports(&addresses, &ways, |adapter, addr| {
            // An address outside of 169.254.0.0/16 is not on the cable.
            let adapter = adapter.filter(|_| matches!(addr.ip(), IpAddr::V4(ip) if is_link_local(ip)));
            port_state(connect_from(adapter, &addr, PORT_ANSWER))
        });
        (car_data.join().unwrap_or_default(), seen)
    });

    let answers: Vec<(&str, PortState)> =
        candidates.iter().zip(&seen).map(|((_, source), (_, ports))| (*source, best(ports))).collect();
    let state = connection_state(!cable.is_empty(), &answers);
    let mut units = Vec::new();
    for ((ip, source), (adapter, ports)) in candidates.into_iter().zip(seen) {
        let answer = best(&ports);
        ROUTES.learn(ip, source, adapter, answer);
        let counts = answer == PortState::Ssh || (answer != PortState::NoAnswer && !cable.is_empty());
        if counts || source == GATEWAY {
            units.push(DiscoveredUnit {
                ip: ip.to_string(),
                source: source.to_string(),
                gateway_ip: gateway.map(|g| g.to_string()),
                ssh_ports_open: ports.iter().filter(|p| p.state == PortState::Ssh).map(|p| p.port).collect(),
                ports,
                vin: vin.clone(),
                svk_swfl: svk_swfl.clone(),
            });
        }
    }
    Discovery { state, units }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsfz_reset_frame_format() {
        let f = hsfz_frame(0x0001, &[0xF4, 0x63, 0x11, 0x01]);
        assert_eq!(f, vec![0, 0, 0, 4, 0, 1, 0xF4, 0x63, 0x11, 0x01]);
    }

    /// Then a reset without a limit ends too, and the test fails instead of hanging.
    const CAR_GIVES_UP: Duration = Duration::from_secs(8);

    /// Resets a head unit whose gateway does `car` after it has read the request. The limit is one second.
    /// Returns the socket too.
    fn reset(car: impl FnOnce(TcpStream) + Send + 'static) -> (Result<(), String>, Duration, TcpStream) {
        let gateway = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut sock = TcpStream::connect(gateway.local_addr().unwrap()).unwrap();
        std::thread::spawn(move || {
            let mut link = gateway.accept().unwrap().0;
            link.read_exact(&mut [0; 10]).unwrap();
            let _ = link.set_write_timeout(Some(CAR_GIVES_UP));
            car(link);
        });
        let start = Instant::now();
        let result = gateway_reset_on_sock(&mut sock, Duration::from_secs(1));
        (result, start.elapsed(), sock)
    }

    fn answer(uds: &[u8]) -> Vec<u8> {
        hsfz_frame(0x0001, &[&[0x63, 0xF4], uds].concat())
    }

    #[test]
    fn a_busy_unit_may_take_its_time_for_a_reset() {
        let (result, _, sock) = reset(|mut link| {
            for _ in 0..3 {
                link.write_all(&answer(&[0x7F, 0x11, 0x78])).unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
            link.write_all(&hsfz_frame(0x0012, &[])).unwrap();
            // A socket that closes with unread data resets the link. Windows then drops what the app has not read.
            link.read_exact(&mut [0; 7]).unwrap();
            link.write_all(&answer(&[0x51, 0x01])).unwrap();
        });
        assert_eq!(result, Ok(()));
        // The answer to the alive check had only what was left of the second.
        assert!(sock.write_timeout().unwrap().unwrap() < Duration::from_millis(800));
    }

    #[test]
    fn a_gateway_that_does_not_read_cannot_hold_a_write() {
        let gateway = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut sock = TcpStream::connect(gateway.local_addr().unwrap()).unwrap();
        let link = gateway.accept().unwrap().0;
        // Then a write without a limit ends too, and the test fails instead of hanging.
        std::thread::spawn(move || {
            std::thread::sleep(CAR_GIVES_UP);
            drop(link);
        });
        let start = Instant::now();
        let limit = Duration::from_secs(3);
        // Many writes, to 256 MiB in all: more than all buffers hold. Windows can take one large write whole.
        let data = vec![0; 64 << 10];
        let stopped = (0..4096).any(|_| write_all_deadline(&mut sock, &data, start + limit).is_err());
        assert!(stopped);
        assert!(start.elapsed() < limit * 7 / 4, "{:?}", start.elapsed());
    }

    #[test]
    fn a_gateway_cannot_hold_a_reset_for_ever() {
        let cars: [fn(TcpStream); 3] = [
            // Always busy.
            |mut link| {
                let start = Instant::now();
                while start.elapsed() < CAR_GIVES_UP && link.write_all(&answer(&[0x7F, 0x11, 0x78])).is_ok() {
                    std::thread::sleep(Duration::from_millis(100));
                }
            },
            // One byte at a time.
            |mut link| for byte in hsfz_frame(0x0002, &[0; 200]) {
                if link.write_all(&[byte]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            },
            // Asks without a pause and does not read the answers.
            |mut link| while link.write_all(&hsfz_frame(0x0012, &[])).is_ok() {},
        ];
        for (n, car) in cars.into_iter().enumerate() {
            let (result, time, _) = reset(car);
            let error = result.unwrap_err();
            // The unit may have taken the reset: no error that says otherwise.
            assert!(error.starts_with("Timed out waiting") || error.starts_with("HSFZ read failed"), "{n}: {error}");
            assert!(time < Duration::from_secs(5), "{n}: {time:?}");
        }
    }

    #[test]
    fn a_silent_gateway_cannot_hold_a_read() {
        let gateway = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut sock = TcpStream::connect(gateway.local_addr().unwrap()).unwrap();
        let start = Instant::now();
        let end = start + Duration::from_millis(300);
        assert!(gateway_read_on_sock(&mut sock, 0x63, &[0x22, 0xF1, 0x90], end).is_err());
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    }

    /// Port on this computer where a server says `text`, and then waits.
    fn server(text: &'static [u8]) -> SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut link = listener.accept().unwrap().0;
            let _ = link.write_all(text);
            let _ = link.read(&mut [0]);
        });
        addr
    }

    fn state_of(addr: SocketAddr) -> PortState {
        port_state(connect_from(None, &addr, PORT_ANSWER))
    }

    #[test]
    fn a_port_is_ssh_only_with_an_ssh_greeting() {
        assert_eq!(state_of(server(b"SSH-2.0-OpenSSH_6.6\r\n")), PortState::Ssh);
        assert_eq!(state_of(server(b"Welcome\r\nSSH-2.0-dropbear\r\n")), PortState::Ssh);
        assert_eq!(state_of(server(b"HTTP/1.1 400 no SSH-2.0 here\r\n")), PortState::NotSsh);
        assert_eq!(state_of(server(b"")), PortState::NotSsh);
    }

    /// On Windows this takes about 2 seconds. A shorter limit would call the port silent.
    #[test]
    fn a_closed_port_is_not_the_same_as_no_answer() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(state_of(addr), PortState::Refused);
        assert_eq!(port_state(Err(ErrorKind::TimedOut.into())), PortState::NoAnswer);
        assert_eq!(port_state(Err(ErrorKind::HostUnreachable.into())), PortState::NoAnswer);
    }

    fn identification(text: &[u8]) -> Vec<u8> {
        hsfz_frame(VEHICLE_IDENTIFICATION, text)
    }

    const CAR: &[u8] = b"DIAGADR10BMWMAC001122334455BMWVINWBA00000000000000";

    #[test]
    fn only_a_vehicle_identification_is_a_gateway() {
        let good = identification(CAR);
        assert!(is_vehicle_identification(&good));
        // The app's own question, a part of an answer, another message, another device.
        assert!(!is_vehicle_identification(&identification(&[])));
        assert!(!is_vehicle_identification(&good[..good.len() - 1]));
        assert!(!is_vehicle_identification(&hsfz_frame(0x0001, CAR)));
        assert!(!is_vehicle_identification(&identification(b"PRINTER")));
        assert!(!is_vehicle_identification(b"HTTP/1.1 200 OK BMWVIN"));
        assert!(!is_vehicle_identification(&[0, 0, 0]));
        assert!(!is_vehicle_identification(&[0xFF; 40]));
    }

    fn listening() -> (UdpSocket, SocketAddr) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        let addr = socket.local_addr().unwrap();
        (socket, addr)
    }

    #[test]
    fn the_search_goes_on_after_a_wrong_answer_until_the_gateway_speaks() {
        let (first, first_addr) = listening();
        let (second, second_addr) = listening();
        let sockets = [("wifi", first), ("cable", second)];
        std::thread::spawn(move || {
            let device = UdpSocket::bind("127.0.0.1:0").unwrap();
            device.send_to(b"HTTP/1.1 200 OK", first_addr).unwrap();
            device.send_to(&identification(&[]), second_addr).unwrap();
            std::thread::sleep(Duration::from_millis(200));
            device.send_to(&identification(CAR), second_addr).unwrap();
        });
        let found = wait_for_gateway(&sockets, &[], Instant::now() + Duration::from_secs(5));
        assert_eq!(found, Some((Ipv4Addr::LOCALHOST, &"cable")));
    }

    #[test]
    fn wrong_answers_do_not_make_a_gateway() {
        let (socket, addr) = listening();
        let device = UdpSocket::bind("127.0.0.1:0").unwrap();
        device.send_to(b"HTTP/1.1 200 OK", addr).unwrap();
        // This computer can hear itself.
        device.send_to(&identification(CAR), addr).unwrap();
        let start = Instant::now();
        let limit = Duration::from_millis(300);
        assert_eq!(wait_for_gateway(&[((), socket)], &[Ipv4Addr::LOCALHOST], start + limit), None);
        assert!(start.elapsed() >= limit);
    }

    const UNIT: Ipv4Addr = Ipv4Addr::new(169, 254, 199, 99);

    fn adapter(last: u8) -> Adapter {
        Adapter { ip: Ipv4Addr::new(169, 254, 7, last), name: format!("en{last}"), index: Some(last.into()) }
    }

    /// Every connection is one to an SSH server.
    fn ssh<T>(_: &T, _: Duration) -> Greeting {
        Greeting::Ssh
    }

    /// Only the unit on adapter 2 greets.
    fn second(number: &u8, _: Duration) -> Greeting {
        if *number == 2 { Greeting::Ssh } else { Greeting::Silent }
    }

    #[test]
    fn a_connection_takes_the_adapter_on_which_the_unit_answers() {
        let routes = Routes::default();
        let cable = vec![adapter(1), adapter(2)];
        // Only the second adapter leads to the unit.
        let car = |adapter: Option<&Adapter>| match adapter.unwrap().ip.octets()[3] {
            2 => Ok(2),
            _ => Err(ErrorKind::TimedOut.into()),
        };
        assert_eq!(routes.connect(UNIT, cable.clone(), car, ssh).unwrap(), 2);
        assert_eq!(routes.get(UNIT), Some(adapter(2)));

        // From then on only that one is asked, until it does not answer any more.
        let asked = Arc::new(Mutex::new(Vec::new()));
        for (answers, route) in [(true, Some(adapter(2))), (false, None)] {
            let log = asked.clone();
            let car = move |adapter: Option<&Adapter>| {
                log.lock().unwrap().push(adapter.unwrap().ip.octets()[3]);
                answers.then_some(()).ok_or(ErrorKind::TimedOut.into())
            };
            assert_eq!(routes.connect(UNIT, cable.clone(), car, ssh).is_ok(), answers);
            assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), [2]);
            assert_eq!(routes.get(UNIT), route);
        }
    }

    /// The cable was on adapter 2. Something on that one refuses now, and the unit is on adapter 1.
    #[test]
    fn a_refusal_does_not_hold_the_app_on_the_wrong_adapter() {
        let routes = Routes::default();
        routes.set(UNIT, Some(adapter(2)));
        let car = |adapter: Option<&Adapter>| match adapter.unwrap().ip.octets()[3] {
            1 => Ok(1),
            _ => Err(ErrorKind::ConnectionRefused.into()),
        };
        assert_eq!(routes.connect(UNIT, vec![adapter(1), adapter(2)], car, ssh).unwrap(), 1);
        assert_eq!(routes.get(UNIT), Some(adapter(1)));

        // Nothing else answers. The user learns that soon, and the next attempt looks everywhere again.
        let refuses = |adapter: Option<&Adapter>| -> IoResult<()> {
            if adapter.unwrap().ip.octets()[3] == 2 {
                std::thread::sleep(Duration::from_secs(5));
                return Err(ErrorKind::TimedOut.into());
            }
            Err(ErrorKind::ConnectionRefused.into())
        };
        let start = Instant::now();
        let error = routes.connect(UNIT, vec![adapter(1), adapter(2)], refuses, ssh).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ConnectionRefused);
        assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
        assert_eq!(routes.get(UNIT), None);
    }

    /// A proxy or a VPN on adapter 1 takes every connection at once and says nothing. The unit on adapter 2 is
    /// slower and greets.
    #[test]
    fn a_proxy_that_accepts_everything_does_not_hold_the_app() {
        let adapters = || vec![adapter(1), adapter(2)];
        let connect = |adapter: Option<&Adapter>| {
            let number = adapter.unwrap().ip.octets()[3];
            std::thread::sleep(Duration::from_millis(if number == 1 { 0 } else { 150 }));
            Ok(number)
        };
        for before in [None, Some(adapter(1)), Some(adapter(2))] {
            let routes = Routes::default();
            routes.set(UNIT, before.clone());
            let link = routes.connect(UNIT, adapters(), connect, second);
            assert_eq!((link.unwrap(), routes.get(UNIT)), (2, Some(adapter(2))), "{before:?}");

            // Nobody greets. The connection is still there for a server that is only slow, but proves nothing.
            routes.set(UNIT, before.clone());
            assert_eq!(routes.connect(UNIT, adapters(), connect, |_, _| Greeting::Silent).unwrap(), 1);
            assert_eq!(routes.get(UNIT), None);
        }

        // A gateway does not speak first: the connection counts, but only its answer over UDP sets an adapter.
        let routes = Routes::default();
        assert_eq!(routes.connect(UNIT, adapters(), connect, |_, _| Greeting::NotExpected).unwrap(), 1);
        assert_eq!(routes.get(UNIT), None);
        routes.set(UNIT, Some(adapter(2)));
        assert_eq!(routes.connect(UNIT, adapters(), connect, |_, _| Greeting::NotExpected).unwrap(), 2);
        assert_eq!(routes.get(UNIT), Some(adapter(2)));
    }

    /// The router on adapter 1 refuses, or a proxy there closes at once. The unit on adapter 2 has accepted and
    /// takes longer for its greeting than another adapter gets for its connection.
    #[test]
    fn a_unit_that_greets_late_is_waited_for() {
        for refuses in [true, false] {
            let connect = move |adapter: Option<&Adapter>| match adapter.unwrap().ip.octets()[3] {
                1 if refuses => Err(ErrorKind::ConnectionRefused.into()),
                number => Ok(number),
            };
            let greets = |number: &u8, limit| {
                std::thread::sleep(if *number == 2 { AFTER_A_REFUSAL * 3 } else { Duration::ZERO });
                second(number, limit)
            };
            let routes = Routes::default();
            assert_eq!(routes.connect(UNIT, vec![adapter(1), adapter(2)], connect, greets).unwrap(), 2);
            assert_eq!(routes.get(UNIT), Some(adapter(2)));
        }
    }

    /// When all that have accepted turned out to be silent, nobody waits any more for their greeting. Adapter 3 does
    /// not answer at all.
    #[test]
    fn nobody_waits_for_a_greeting_that_cannot_come() {
        let connect = |adapter: Option<&Adapter>| match adapter.unwrap().ip.octets()[3] {
            1 => Err(ErrorKind::ConnectionRefused.into()),
            3 => {
                std::thread::sleep(Duration::from_secs(4));
                Err(ErrorKind::TimedOut.into())
            }
            number => Ok(number),
        };
        let start = Instant::now();
        let adapters = vec![adapter(1), adapter(2), adapter(3)];
        assert_eq!(Routes::default().connect(UNIT, adapters, connect, |_, _| Greeting::Silent).unwrap(), 2);
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    }

    /// A slow unit can still greet over an open connection, but not over one that is closed or no SSH.
    #[test]
    fn an_open_connection_is_the_better_fallback() {
        let server = |hello: &'static [u8], stays: bool| {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                let mut link = listener.accept().unwrap().0;
                link.write_all(hello).unwrap();
                std::thread::sleep(if stays { Duration::from_secs(5) } else { Duration::ZERO });
            });
            address
        };
        for (hello, stays) in [(&b""[..], false), (b"HTTP/1.1 400 Bad Request\r\n\r\n", false), (b"HTTP/1.1 400\r\n", true)] {
            for silent in [1, 2] {
                let (open, other) = (server(b"", true), server(hello, stays));
                let connect = move |adapter: Option<&Adapter>| {
                    let number = adapter.unwrap().ip.octets()[3];
                    TcpStream::connect(if number == silent { open } else { other })
                };
                let greets = |link: &TcpStream, _| greeting_of(link, Duration::from_millis(200));
                let link = Routes::default().connect(UNIT, vec![adapter(1), adapter(2)], connect, greets).unwrap();
                assert_eq!(link.peer_addr().unwrap(), open, "{silent} {hello:?}");
            }
        }
    }

    /// With real connections: what the server said is still there for the SSH client.
    #[test]
    fn the_greeting_is_left_for_the_ssh_client() {
        let (proxy, unit) = (server(b""), server(b"Welcome\r\nSSH-2.0-dropbear\r\n"));
        let connect = move |adapter: Option<&Adapter>| match adapter.unwrap().ip.octets()[3] {
            1 => TcpStream::connect(proxy),
            _ => TcpStream::connect(unit),
        };
        let routes = Routes::default();
        let greets = |link: &TcpStream, _| greeting_of(link, Duration::from_millis(500));
        let mut link = routes.connect(UNIT, vec![adapter(1), adapter(2)], connect, greets).unwrap();
        assert_eq!(routes.get(UNIT), Some(adapter(2)));
        assert_eq!(link.read_timeout().unwrap(), None);
        let mut text = [0; 27];
        link.read_exact(&mut text).unwrap();
        assert_eq!(&text, b"Welcome\r\nSSH-2.0-dropbear\r\n");
    }

    #[test]
    fn the_search_learns_an_adapter_only_from_a_real_answer() {
        use PortState::*;
        let gateway = Ipv4Addr::new(169, 254, 30, 1);
        let routes = Routes::default();
        // The gateway answered on adapter 2. Its SSH ports are closed or silent there, and something on
        // adapter 1 refuses, or takes every connection.
        routes.set(gateway, Some(adapter(2)));
        for answer in [NoAnswer, Refused, NotSsh, Ssh] {
            routes.learn(gateway, GATEWAY, Some(adapter(1)), answer);
            assert_eq!(routes.get(gateway), Some(adapter(2)), "{answer:?}");
        }
        // Any other address: what was known before, and what is known after the search.
        for before in [None, Some(adapter(2))] {
            for (answer, after) in
                [(NoAnswer, before.clone()), (Refused, None), (NotSsh, None), (Ssh, Some(adapter(1)))]
            {
                routes.set(UNIT, before.clone());
                routes.learn(UNIT, "Default ENET", Some(adapter(1)), answer);
                assert_eq!(routes.get(UNIT), after, "{answer:?}");
            }
        }
        let outside = Ipv4Addr::new(192, 168, 1, 20);
        routes.learn(outside, "ARP Neighbor", Some(adapter(1)), Ssh);
        assert_eq!(routes.get(outside), None);
    }

    #[test]
    fn a_known_adapter_that_is_gone_is_not_used() {
        let routes = Routes::default();
        routes.set(UNIT, Some(adapter(3)));
        let which = |adapter: Option<&Adapter>| Ok(adapter.map(|a| a.ip.octets()[3]));
        assert!(matches!(routes.connect(UNIT, vec![adapter(1), adapter(2)], which, ssh), Ok(Some(1 | 2))));
        assert_eq!(routes.connect(UNIT, vec![adapter(1)], which, ssh).unwrap(), Some(1));
        assert_eq!(routes.connect(UNIT, vec![], which, ssh).unwrap(), None);
    }

    #[test]
    fn a_refusal_counts_more_than_silence_of_another_adapter() {
        for refusing in [1, 2] {
            let connect = move |adapter: Option<&Adapter>| -> IoResult<()> {
                Err(match adapter.unwrap().ip.octets()[3] == refusing {
                    true => ErrorKind::ConnectionRefused.into(),
                    false => ErrorKind::TimedOut.into(),
                })
            };
            let error = Routes::default().connect(UNIT, vec![adapter(1), adapter(2)], connect, ssh).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::ConnectionRefused);
        }
    }

    #[test]
    fn every_port_is_asked_at_the_same_time_and_on_every_adapter() {
        let other = Ipv4Addr::new(169, 254, 1, 0);
        let start = Instant::now();
        let seen = look_at_ports(&[UNIT, other], &[Some(adapter(1)), Some(adapter(2))], |adapter, addr| {
            std::thread::sleep(Duration::from_millis(300));
            match (adapter.unwrap().ip.octets()[3], addr.ip() == UNIT, addr.port()) {
                (2, true, 22) => PortState::Refused,
                (2, true, 31) => PortState::Ssh,
                _ => PortState::NoAnswer,
            }
        });
        // One after the other would be 2.4 seconds.
        assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
        let report = |a, b| vec![PortReport { port: 22, state: a }, PortReport { port: 31, state: b }];
        assert_eq!(seen[0], (Some(adapter(2)), report(PortState::Refused, PortState::Ssh)));
        assert_eq!(seen[1].1, report(PortState::NoAnswer, PortState::NoAnswer));
    }

    #[test]
    fn the_search_tells_where_the_way_to_the_unit_ends() {
        use ConnectionState::*;
        let device = "Default ENET";
        let silent = (device, PortState::NoAnswer);
        assert_eq!(connection_state(false, &[silent]), NoAdapter);
        assert_eq!(connection_state(true, &[silent]), NoAnswer);
        assert_eq!(connection_state(true, &[(GATEWAY, PortState::NoAnswer), silent]), GatewayOnly);
        // The gateway itself has no SSH: it is no unit with SSH closed.
        assert_eq!(connection_state(true, &[(GATEWAY, PortState::Refused), silent]), GatewayOnly);
        assert_eq!(connection_state(true, &[(device, PortState::Refused)]), SshClosed);
        assert_eq!(connection_state(true, &[(GATEWAY, PortState::Refused), (device, PortState::NotSsh)]), SshClosed);
        assert_eq!(connection_state(true, &[(device, PortState::Refused), (device, PortState::Ssh)]), Ready);
        // Without an ENET adapter, a router can refuse for an address that is not there.
        assert_eq!(connection_state(false, &[(device, PortState::Refused)]), NoAdapter);
        assert_eq!(connection_state(false, &[(device, PortState::Ssh)]), Ready);
    }

    #[test]
    fn this_computer_is_no_candidate() {
        let own = Ipv4Addr::new(169, 254, 199, 119);
        let gateway = Ipv4Addr::new(169, 254, 30, 1);
        let found = candidates(Some(gateway), vec![own, UNIT, gateway], &[own]);
        let expected = [
            (gateway, GATEWAY),
            (UNIT, "ARP Neighbor"),
            (Ipv4Addr::new(169, 254, 1, 0), "Default ENET"),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn arp_parser_finds_link_local() {
        let sample = "? (169.254.199.99) at 00:11:22:33:44:55 on en4\n? (192.168.1.1) at aa:bb:cc:dd:ee:ff\n? (169.254.255.255) at ff:ff:ff:ff:ff:ff";
        assert_eq!(parse_arp_link_local(sample), vec![Ipv4Addr::new(169, 254, 199, 99)]);
    }

    #[test]
    fn arp_parser_keeps_entrynav2_default_address() {
        let sample = "? (169.254.1.0) at 00:11:22:33:44:55 on en4\n? (169.254.0.0) at ff:ff:ff:ff:ff:ff";
        assert_eq!(parse_arp_link_local(sample), vec![Ipv4Addr::new(169, 254, 1, 0)]);
    }

    #[test]
    fn evo_007_gate_rejects_001() {
        assert!(verify_evo_007_family(&[(7, 1, 51), (7, 1, 39)]).is_ok());
        assert!(verify_evo_007_family(&[(1, 51, 0)]).is_err());
        assert!(verify_evo_007_family(&[]).is_err());
    }
}
