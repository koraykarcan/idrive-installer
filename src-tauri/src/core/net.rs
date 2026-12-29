use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredUnit {
    pub ip: String,
    pub source: String,
    pub gateway_ip: Option<String>,
    pub ssh_ports_open: Vec<u16>,
    pub vin: Option<String>,
    pub svk_swfl: Vec<String>,
}

/// Lists all IPv4 link-local (169.254.x.x) addresses on this host.
pub fn local_link_local_addrs() -> Vec<Ipv4Addr> {
    let Ok(addrs) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for iface in addrs {
        if let IpAddr::V4(v4) = iface.ip() {
            if v4.octets()[0] == 169 && v4.octets()[1] == 254 {
                if !out.contains(&v4) {
                    out.push(v4);
                }
            }
        }
    }
    out
}

fn tcp_connect_car_with_locals(
    addr: &SocketAddr,
    timeout: Duration,
    locals: &[Ipv4Addr],
) -> std::io::Result<TcpStream> {
    if let SocketAddr::V4(v4) = addr {
        if v4.ip().octets()[..2] == [169, 254] && locals.len() == 1 {
            let s = socket2::Socket::new(
                socket2::Domain::IPV4,
                socket2::Type::STREAM,
                Some(socket2::Protocol::TCP),
            )?;
            s.bind(&SocketAddr::new(IpAddr::V4(locals[0]), 0).into())?;
            s.connect_timeout(&(*addr).into(), timeout)?;
            return Ok(s.into());
        }
    }
    TcpStream::connect_timeout(addr, timeout)
}

/// Connects to `addr`, binding to the link-local ENET interface when connecting to 169.254.x.x
/// so multi-adapter laptops (Wi-Fi + ENET) route out the right interface.
pub fn tcp_connect_car(addr: &SocketAddr, timeout: Duration) -> std::io::Result<TcpStream> {
    let locals = local_link_local_addrs();
    tcp_connect_car_with_locals(addr, timeout, &locals)
}

pub fn hsfz_frame(ctrl: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(6 + payload.len());
    f.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    f.extend_from_slice(&ctrl.to_be_bytes());
    f.extend_from_slice(payload);
    f
}

fn discover_gateway_udp_with_locals(locals: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let mut binds = locals.to_vec();
    if binds.is_empty() {
        binds.push(Ipv4Addr::UNSPECIFIED);
    }
    let probe = hsfz_frame(0x0011, &[]);
    for local in binds {
        let Ok(sock) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(local), 0)) else {
            continue;
        };
        let _ = sock.set_broadcast(true);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(800)));
        let _ = sock.send_to(&probe, SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), 6811));
        let mut buf = [0u8; 256];
        if let Ok((_, SocketAddr::V4(src))) = sock.recv_from(&mut buf) {
            return Some(*src.ip());
        }
    }
    None
}

/// Broadcasts HSFZ vehicle identification (UDP 6811) on all link-local interfaces to find the BMW gateway.
pub fn discover_gateway_udp() -> Option<Ipv4Addr> {
    let locals = local_link_local_addrs();
    discover_gateway_udp_with_locals(&locals)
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

fn arp_candidates_with_locals(locals: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let args = if cfg!(windows) { ["-a"] } else { ["-an"] };
    let Ok(out) = Command::new("arp").args(args).output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    parse_arp_link_local(&text)
        .into_iter()
        .filter(|ip| !locals.contains(ip))
        .collect()
}

pub fn arp_candidates() -> Vec<Ipv4Addr> {
    let locals = local_link_local_addrs();
    arp_candidates_with_locals(&locals)
}

/// How long the gateway may take for its next message.
const ANSWER: Duration = Duration::from_secs(6);
/// How long a reset may take in all. A busy unit says so with NRC 0x78 and may then take up to 5 seconds for
/// its next message (P2* of ISO 14229-2), as often as it wants. A minute allows for at least ten of them.
const RESET_LIMIT: Duration = Duration::from_secs(60);

fn gateway_read_on_sock(sock: &mut TcpStream, ecu: u8, uds: &[u8]) -> Result<Vec<u8>, String> {
    let mut payload = Vec::with_capacity(2 + uds.len());
    payload.push(0xF4);
    payload.push(ecu);
    payload.extend_from_slice(uds);
    sock.write_all(&hsfz_frame(0x0001, &payload))
        .map_err(|e| format!("HSFZ write error: {e}"))?;

    let mut deadline = Instant::now() + Duration::from_secs(6);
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
                let _ = sock.write_all(&hsfz_frame(0x0013, &[0xF4]));
            }
            0x0001 if body.len() >= 3 && body[0] == ecu => {
                let r = body[2..].to_vec();
                if r.len() >= 3 && r[0] == 0x7F && r[2] == 0x78 {
                    deadline = Instant::now() + Duration::from_secs(6);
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
    let addr = SocketAddr::new(gw, 6801);
    let mut sock = tcp_connect_car(&addr, Duration::from_secs(5))
        .map_err(|e| format!("Cannot reach HSFZ gateway {gw}:6801 ({e})"))?;
    gateway_read_on_sock(&mut sock, ecu, uds)
}

/// Sends UDS ECU Hard Reset (0x11 0x01) to head unit (ECU 0x63) via HSFZ gateway.
pub fn gateway_reboot_hu(gw: IpAddr) -> Result<(), String> {
    let addr = SocketAddr::new(gw, 6801);
    let mut sock = tcp_connect_car(&addr, Duration::from_secs(5))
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

/// Discovers candidate BMW head unit IPs on ENET (HSFZ UDP + ARP + the known default addresses).
pub fn discover_head_units() -> Vec<DiscoveredUnit> {
    let locals = local_link_local_addrs();
    let gw = discover_gateway_udp_with_locals(&locals);
    let mut candidates: Vec<(Ipv4Addr, &'static str)> = Vec::new();
    if let Some(g) = gw {
        candidates.push((g, "HSFZ Gateway"));
    }
    for ip in arp_candidates_with_locals(&locals) {
        if !candidates.iter().any(|(c, _)| *c == ip) {
            candidates.push((ip, "ARP Neighbor"));
        }
    }
    for default_ip in [
        Ipv4Addr::new(169, 254, 1, 0), // EntryNav2 (vbr0)
        Ipv4Addr::new(169, 254, 199, 99),
        Ipv4Addr::new(169, 254, 199, 119),
    ] {
        if !candidates.iter().any(|(c, _)| *c == default_ip) {
            candidates.push((default_ip, "Default ENET"));
        }
    }

    let (vin, svk_swfl) = if let Some(g) = gw {
        let addr = SocketAddr::new(IpAddr::V4(g), 6801);
        if let Ok(mut sock) = tcp_connect_car_with_locals(&addr, Duration::from_secs(5), &locals) {
            let v = gateway_read_on_sock(&mut sock, 0x63, &[0x22, 0xF1, 0x90])
                .ok()
                .filter(|r| r.len() >= 20 && r[..3] == [0x62, 0xF1, 0x90])
                .map(|r| String::from_utf8_lossy(&r[3..20]).trim().to_string());
            let s = gateway_read_on_sock(&mut sock, 0x63, &[0x22, 0xF1, 0x01])
                .ok()
                .filter(|r| r.len() > 6 && r[..3] == [0x62, 0xF1, 0x01])
                .and_then(|r| parse_svk_swfl(&r[3..]).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|(a, b, c)| format!("{a:03}.{b:03}.{c:03}"))
                .collect();
            (v, s)
        } else {
            (None, Vec::new())
        }
    } else {
        (None, Vec::new())
    };

    let probe_results: Vec<Vec<u16>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(candidates.len() * 2);
        for (idx, &(ip, _)) in candidates.iter().enumerate() {
            for port in [22u16, 31u16] {
                let locals_ref = &locals;
                handles.push((
                    idx,
                    port,
                    s.spawn(move || {
                        let sa = SocketAddr::new(IpAddr::V4(ip), port);
                        tcp_connect_car_with_locals(&sa, Duration::from_millis(350), locals_ref)
                            .is_ok()
                    }),
                ));
            }
        }
        let mut per_candidate = vec![Vec::new(); candidates.len()];
        for (idx, port, handle) in handles {
            if handle.join().unwrap_or(false) {
                per_candidate[idx].push(port);
            }
        }
        per_candidate
    });

    let mut units = Vec::new();
    for ((ip, source), ports) in candidates.into_iter().zip(probe_results) {
        if !ports.is_empty() || source == "HSFZ Gateway" {
            units.push(DiscoveredUnit {
                ip: ip.to_string(),
                source: source.to_string(),
                gateway_ip: gw.map(|g| g.to_string()),
                ssh_ports_open: ports,
                vin: vin.clone(),
                svk_swfl: svk_swfl.clone(),
            });
        }
    }
    units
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
