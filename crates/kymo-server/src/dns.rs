//! A small DNS server for an event on a local network: it answers the event's domain (and every
//! name under it) with the platform's address, a few extra names the organizer lists, and passes
//! every other question to an upstream resolver.
//!
//! It is not a general resolver. Forwarding is only done for clients on private, loopback or
//! link-local addresses, so a server reachable from the internet cannot be used to amplify
//! traffic toward someone else; other clients get REFUSED for names outside the event.
//! It listens on UDP and TCP on the same address: a client whose UDP answer came back
//! truncated (too big) asks again over TCP, and that question is relayed over TCP too.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

const TYPE_A: u16 = 1;
const TYPE_AAAA: u16 = 28;
const CLASS_IN: u16 = 1;
const RCODE_SERVFAIL: u8 = 2;
const RCODE_NXDOMAIN: u8 = 3;
const RCODE_REFUSED: u8 = 5;
const RCODE_FORMERR: u8 = 1;
/// The longest UDP query read; anything longer is not a plain question.
const MAX_QUERY: usize = 512;
/// Upstream answers can use EDNS and be larger.
const MAX_ANSWER: usize = 4096;
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(3);
/// Questions forwarded at once; more are answered SERVFAIL rather than queued.
const MAX_FORWARDS: usize = 256;
/// Seconds a client may keep our answers.
const TTL: u32 = 60;
/// TCP connections served at once; more wait in the listen queue.
const MAX_TCP: usize = 128;
/// A TCP client that sends nothing for this long is closed.
const TCP_IDLE: Duration = Duration::from_secs(10);
/// The largest answer relayed over TCP.
const MAX_TCP_ANSWER: usize = 65_535;

/// DNS settings from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub addr: String,
    pub zone: Zone,
    /// Where other names are asked; none answers them REFUSED.
    pub upstream: Option<SocketAddr>,
}

/// The names this server answers itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Zone {
    /// The event's domain, lower case, without the final dot.
    pub domain: String,
    /// The domain and every name under it, unless listed in `hosts`.
    pub answer: Vec<IpAddr>,
    /// Exact names, also outside the domain (a lab host, a scoreboard screen).
    pub hosts: HashMap<String, Vec<IpAddr>>,
}

impl Zone {
    /// The addresses for a name, or `None` when the name is not ours.
    fn lookup(&self, name: &str) -> Option<&[IpAddr]> {
        if let Some(ips) = self.hosts.get(name) {
            return Some(ips);
        }
        let ours = name == self.domain
            || name
                .strip_suffix(&self.domain)
                .is_some_and(|rest| rest.ends_with('.'));
        ours.then_some(self.answer.as_slice())
    }
}

/// Reads `KYMO_DNS_ADDR` and its companions. `None` when the server is off (the default).
pub fn config_from(get: impl Fn(&str) -> Option<String>) -> Result<Option<Config>, String> {
    let Some(addr) = get("KYMO_DNS_ADDR").filter(|a| !a.is_empty()) else {
        return Ok(None);
    };
    let domain = get("KYMO_DOMAIN")
        .map(|d| d.trim().trim_end_matches('.').to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .ok_or("KYMO_DNS_ADDR needs KYMO_DOMAIN, such as ctf.lan")?;
    crate::tls::check_domain(&domain)?;
    let answer = ip_list(
        "KYMO_DNS_ANSWER",
        &get("KYMO_DNS_ANSWER")
            .ok_or("KYMO_DNS_ADDR needs KYMO_DNS_ANSWER, this server's LAN address")?,
    )?;
    if answer.is_empty() {
        return Err("KYMO_DNS_ANSWER names no address".into());
    }
    let mut hosts = HashMap::new();
    for entry in get("KYMO_DNS_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        let (name, ips) = entry
            .split_once('=')
            .ok_or_else(|| format!("KYMO_DNS_HOSTS: {entry} is not name=address"))?;
        let name = name.trim().trim_end_matches('.').to_ascii_lowercase();
        crate::tls::check_domain(&name)
            .map_err(|_| format!("KYMO_DNS_HOSTS: {name} is not a host name"))?;
        hosts
            .entry(name)
            .or_insert_with(Vec::new)
            .extend(ip_list("KYMO_DNS_HOSTS", ips)?);
    }
    let upstream = match get("KYMO_DNS_UPSTREAM").as_deref().map(str::trim) {
        None | Some("") | Some("off") => None,
        Some(u) => Some(
            u.parse::<SocketAddr>()
                .or_else(|_| u.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, 53)))
                .map_err(|_| format!("KYMO_DNS_UPSTREAM: {u} is not an address such as 1.1.1.1"))?,
        ),
    };
    Ok(Some(Config {
        addr,
        zone: Zone {
            domain,
            answer,
            hosts,
        },
        upstream,
    }))
}

fn ip_list(var: &str, text: &str) -> Result<Vec<IpAddr>, String> {
    text.split(['+', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse()
                .map_err(|_| format!("{var}: {s} is not an IP address"))
        })
        .collect()
}

/// A parsed question: the name in lower case, its type, and where the question section ends.
#[derive(Debug, PartialEq, Eq)]
struct Question {
    name: String,
    qtype: u16,
    qclass: u16,
    end: usize,
}

/// Reads the header and the single question of a query. `None` for anything that is not a
/// plain standard query, which is then dropped or refused.
fn parse_query(packet: &[u8]) -> Option<Question> {
    if packet.len() < 12 || packet.len() > MAX_QUERY {
        return None;
    }
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    let is_response = flags & 0x8000 != 0;
    let opcode = (flags >> 11) & 0xf;
    let questions = u16::from_be_bytes([packet[4], packet[5]]);
    if is_response || opcode != 0 || questions != 1 {
        return None;
    }
    let mut at = 12;
    let mut labels: Vec<String> = Vec::new();
    loop {
        let len = *packet.get(at)? as usize;
        at += 1;
        if len == 0 {
            break;
        }
        // No compression in a question, and labels are at most 63 bytes.
        if len > 63 {
            return None;
        }
        let label = packet.get(at..at + len)?;
        if !label
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
        at += len;
        if at > 12 + 255 {
            return None;
        }
    }
    let qtype = u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]);
    let qclass = u16::from_be_bytes([*packet.get(at + 2)?, *packet.get(at + 3)?]);
    Some(Question {
        name: labels.join("."),
        qtype,
        qclass,
        end: at + 4,
    })
}

/// An answer to `query` with its question and the given records (all for the question's name).
fn build_answer(
    query: &[u8],
    question: &Question,
    rcode: u8,
    records: &[IpAddr],
    recursion: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(question.end + records.len() * 28);
    out.extend_from_slice(&query[0..2]);
    // QR, AA when ours, RD copied, RA when we forward, the response code.
    let rd = query[2] & 0x01;
    let aa = if rcode == RCODE_REFUSED || rcode == RCODE_FORMERR {
        0
    } else {
        0x04
    };
    out.push(0x80 | aa | rd);
    out.push((if recursion { 0x80 } else { 0 }) | (rcode & 0x0f));
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(records.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&query[12..question.end]);
    for ip in records {
        // A pointer to the name in the question, at offset 12.
        out.extend_from_slice(&[0xc0, 0x0c]);
        let (rtype, data): (u16, Vec<u8>) = match ip {
            IpAddr::V4(v4) => (TYPE_A, v4.octets().to_vec()),
            IpAddr::V6(v6) => (TYPE_AAAA, v6.octets().to_vec()),
        };
        out.extend_from_slice(&rtype.to_be_bytes());
        out.extend_from_slice(&CLASS_IN.to_be_bytes());
        out.extend_from_slice(&TTL.to_be_bytes());
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(&data);
    }
    out
}

/// A bare error answer for a query whose question could not be read.
fn error_answer(query: &[u8], rcode: u8) -> Option<Vec<u8>> {
    if query.len() < 12 || query[2] & 0x80 != 0 {
        return None;
    }
    let mut out = query[0..12].to_vec();
    out[2] = 0x80 | (query[2] & 0x79);
    out[3] = rcode;
    out[4..12].fill(0);
    Some(out)
}

/// What to do with one query.
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Send(Vec<u8>),
    Forward,
    Drop,
}

fn decide(query: &[u8], zone: &Zone, may_forward: bool) -> Reply {
    let Some(question) = parse_query(query) else {
        return error_answer(query, RCODE_FORMERR).map_or(Reply::Drop, Reply::Send);
    };
    let recursion = may_forward;
    match zone.lookup(&question.name) {
        Some(ips) => {
            let records: Vec<IpAddr> = if question.qclass != CLASS_IN {
                Vec::new()
            } else {
                ips.iter()
                    .copied()
                    .filter(|ip| match question.qtype {
                        TYPE_A => ip.is_ipv4(),
                        TYPE_AAAA => ip.is_ipv6(),
                        _ => false,
                    })
                    .collect()
            };
            // A name of ours with no record of that type is "no data", not "no such name".
            Reply::Send(build_answer(query, &question, 0, &records, recursion))
        }
        None if may_forward => Reply::Forward,
        None if question.name.ends_with(".local") || question.name == "local" => Reply::Send(
            build_answer(query, &question, RCODE_NXDOMAIN, &[], recursion),
        ),
        None => Reply::Send(build_answer(
            query,
            &question,
            RCODE_REFUSED,
            &[],
            recursion,
        )),
    }
}

/// Clients the server forwards for: this machine and private networks.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local() || is_cgnat(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private(IpAddr::V4(v4));
            }
            v6.is_loopback() || is_unique_local(v6) || is_link_local_v6(v6)
        }
    }
}

fn is_cgnat(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    a == 100 && (64..128).contains(&b)
}

fn is_unique_local(v6: Ipv6Addr) -> bool {
    v6.segments()[0] & 0xfe00 == 0xfc00
}

fn is_link_local_v6(v6: Ipv6Addr) -> bool {
    v6.segments()[0] & 0xffc0 == 0xfe80
}

/// Asks the upstream and returns its answer, checked to belong to this query.
async fn forward(upstream: SocketAddr, query: &[u8]) -> Option<Vec<u8>> {
    let bind: SocketAddr = if upstream.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = UdpSocket::bind(bind).await.ok()?;
    socket.connect(upstream).await.ok()?;
    socket.send(query).await.ok()?;
    let mut buf = vec![0u8; MAX_ANSWER];
    let n = tokio::time::timeout(UPSTREAM_TIMEOUT, socket.recv(&mut buf))
        .await
        .ok()?
        .ok()?;
    buf.truncate(n);
    // Same id and a response: a stray or forged packet is not passed on.
    (n >= 12 && buf[0..2] == query[0..2] && buf[2] & 0x80 != 0).then_some(buf)
}

/// The bound UDP socket and TCP listener of one address.
pub struct Sockets {
    udp: UdpSocket,
    tcp: TcpListener,
}

/// Binds the configured address for UDP and TCP, so a taken port stops the start with a clear
/// error.
pub async fn bind(config: &Config) -> Result<Sockets, String> {
    let fail = |e: std::io::Error| format!("bind KYMO_DNS_ADDR {}: {e}", config.addr);
    Ok(Sockets {
        udp: UdpSocket::bind(&config.addr).await.map_err(fail)?,
        tcp: TcpListener::bind(&config.addr).await.map_err(fail)?,
    })
}

/// Serves on the bound sockets until the process ends.
pub async fn serve(sockets: Sockets, config: Config) {
    tracing::info!(
        "dns on {} (udp and tcp) answers {} and names under it{}",
        config.addr,
        config.zone.domain,
        config.upstream.map_or_else(
            || "; other names refused".to_owned(),
            |u| format!("; other names asked of {u}")
        )
    );
    let config = Arc::new(config);
    tokio::spawn(run_tcp(sockets.tcp, Arc::clone(&config)));
    run(Arc::new(sockets.udp), config).await;
}

/// TCP: each message is preceded by its length in two bytes. One connection may ask several
/// questions in turn; it is closed when idle, on a malformed message, or after an answer that
/// could not be made.
async fn run_tcp(listener: TcpListener, config: Arc<Config>) {
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_TCP));
    loop {
        let Ok(slot) = Arc::clone(&slots).acquire_owned().await else {
            return;
        };
        let (stream, peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                tracing::debug!("dns accept: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let config = Arc::clone(&config);
        tokio::spawn(async move {
            let _slot = slot;
            serve_tcp(stream, peer, &config).await;
        });
    }
}

async fn serve_tcp(mut stream: TcpStream, peer: SocketAddr, config: &Config) {
    let may_forward = config.upstream.is_some() && is_private(peer.ip());
    loop {
        let Some(query) = read_framed(&mut stream, MAX_QUERY).await else {
            return;
        };
        let answer = match decide(&query, &config.zone, may_forward) {
            Reply::Send(answer) => Some(answer),
            Reply::Drop => None,
            Reply::Forward => match config.upstream {
                Some(upstream) => forward_tcp(upstream, &query)
                    .await
                    .or_else(|| error_answer(&query, RCODE_SERVFAIL)),
                None => None,
            },
        };
        let Some(answer) = answer else { return };
        if write_framed(&mut stream, &answer).await.is_err() {
            return;
        }
    }
}

/// One length-prefixed message, or `None` on end, idle timeout, or a message over `max`.
async fn read_framed(stream: &mut TcpStream, max: usize) -> Option<Vec<u8>> {
    let mut len = [0u8; 2];
    tokio::time::timeout(TCP_IDLE, stream.read_exact(&mut len))
        .await
        .ok()?
        .ok()?;
    let len = usize::from(u16::from_be_bytes(len));
    if len == 0 || len > max {
        return None;
    }
    let mut message = vec![0u8; len];
    tokio::time::timeout(TCP_IDLE, stream.read_exact(&mut message))
        .await
        .ok()?
        .ok()?;
    Some(message)
}

async fn write_framed(stream: &mut TcpStream, message: &[u8]) -> std::io::Result<()> {
    let len = u16::try_from(message.len())
        .map_err(|_| std::io::Error::other("answer too long for DNS over TCP"))?;
    let mut framed = Vec::with_capacity(message.len() + 2);
    framed.extend_from_slice(&len.to_be_bytes());
    framed.extend_from_slice(message);
    stream.write_all(&framed).await
}

/// Asks the upstream over TCP and returns its answer, checked to belong to this query.
async fn forward_tcp(upstream: SocketAddr, query: &[u8]) -> Option<Vec<u8>> {
    let exchange = async {
        let mut stream = TcpStream::connect(upstream).await.ok()?;
        write_framed(&mut stream, query).await.ok()?;
        read_framed(&mut stream, MAX_TCP_ANSWER).await
    };
    let answer = tokio::time::timeout(UPSTREAM_TIMEOUT, exchange)
        .await
        .ok()??;
    (answer.len() >= 12 && answer[0..2] == query[0..2] && answer[2] & 0x80 != 0).then_some(answer)
}

async fn run(socket: Arc<UdpSocket>, config: Arc<Config>) {
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_FORWARDS));
    let mut buf = [0u8; MAX_QUERY + 1];
    loop {
        let (n, peer) = match socket.recv_from(&mut buf).await {
            Ok(pair) => pair,
            Err(e) => {
                tracing::debug!("dns receive: {e}");
                continue;
            }
        };
        let query = &buf[..n];
        let may_forward = config.upstream.is_some() && is_private(peer.ip());
        match decide(query, &config.zone, may_forward) {
            Reply::Send(answer) => {
                let _ = socket.send_to(&answer, peer).await;
            }
            Reply::Drop => {}
            Reply::Forward => {
                let Some(upstream) = config.upstream else {
                    continue;
                };
                let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
                    if let Some(answer) = error_answer(query, RCODE_SERVFAIL) {
                        let _ = socket.send_to(&answer, peer).await;
                    }
                    continue;
                };
                let query = query.to_vec();
                let socket = Arc::clone(&socket);
                tokio::spawn(async move {
                    let _slot = slot;
                    let answer = match forward(upstream, &query).await {
                        Some(answer) => Some(answer),
                        None => error_answer(&query, RCODE_SERVFAIL),
                    };
                    if let Some(answer) = answer {
                        let _ = socket.send_to(&answer, peer).await;
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(name: &str, qtype: u16) -> Vec<u8> {
        let mut q = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.') {
            q.push(label.len() as u8);
            q.extend_from_slice(label.as_bytes());
        }
        q.push(0);
        q.extend_from_slice(&qtype.to_be_bytes());
        q.extend_from_slice(&CLASS_IN.to_be_bytes());
        q
    }

    fn zone() -> Zone {
        Zone {
            domain: "ctf.lan".into(),
            answer: vec!["10.0.0.5".parse().unwrap(), "fd00::5".parse().unwrap()],
            hosts: HashMap::from([(
                "lab1.example".to_string(),
                vec!["10.0.0.9".parse().unwrap()],
            )]),
        }
    }

    fn answers(reply: Reply) -> (u8, Vec<u8>) {
        let Reply::Send(bytes) = reply else {
            panic!("{reply:?}")
        };
        (bytes[3] & 0x0f, bytes)
    }

    #[test]
    fn the_domain_and_names_under_it_get_the_platform_address() {
        let (rcode, a) = answers(decide(&query("ctf.lan", TYPE_A), &zone(), false));
        assert_eq!(rcode, 0);
        assert_eq!(u16::from_be_bytes([a[6], a[7]]), 1, "one A record");
        assert_eq!(&a[a.len() - 4..], &[10, 0, 0, 5]);
        assert_eq!(&a[0..2], &[0x12, 0x34], "same id");
        let (_, sub) = answers(decide(&query("Scores.CTF.lan", TYPE_AAAA), &zone(), false));
        assert_eq!(u16::from_be_bytes([sub[6], sub[7]]), 1);
        // An unrelated name that merely ends the same way is not ours.
        let (rcode, _) = answers(decide(&query("evilctf.lan", TYPE_A), &zone(), false));
        assert_eq!(rcode, RCODE_REFUSED);
        // No MX here: no data, not "no such name".
        let (rcode, mx) = answers(decide(&query("ctf.lan", 15), &zone(), false));
        assert_eq!((rcode, u16::from_be_bytes([mx[6], mx[7]])), (0, 0));
        let (_, extra) = answers(decide(&query("lab1.example", TYPE_A), &zone(), false));
        assert_eq!(&extra[extra.len() - 4..], &[10, 0, 0, 9]);
    }

    #[test]
    fn other_names_are_forwarded_only_for_private_clients() {
        assert_eq!(
            decide(&query("example.org", TYPE_A), &zone(), true),
            Reply::Forward
        );
        let (rcode, _) = answers(decide(&query("example.org", TYPE_A), &zone(), false));
        assert_eq!(rcode, RCODE_REFUSED);
        assert!(is_private("192.168.1.4".parse().unwrap()));
        assert!(is_private("100.64.0.1".parse().unwrap()));
        assert!(is_private("::ffff:10.1.2.3".parse().unwrap()));
        assert!(is_private("fd12::1".parse().unwrap()));
        assert!(!is_private("8.8.8.8".parse().unwrap()));
        assert!(!is_private("2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn malformed_and_response_packets_are_not_answered_as_questions() {
        assert_eq!(decide(&[0; 5], &zone(), true), Reply::Drop);
        let mut response = query("ctf.lan", TYPE_A);
        response[2] |= 0x80;
        assert_eq!(
            decide(&response, &zone(), true),
            Reply::Drop,
            "never answer an answer"
        );
        let mut pointer = query("ctf.lan", TYPE_A);
        pointer[12] = 0xc0;
        let (rcode, _) = answers(decide(&pointer, &zone(), true));
        assert_eq!(rcode, RCODE_FORMERR);
        let mut truncated = query("ctf.lan", TYPE_A);
        truncated.truncate(truncated.len() - 3);
        let (rcode, _) = answers(decide(&truncated, &zone(), true));
        assert_eq!(rcode, RCODE_FORMERR);
    }

    #[test]
    fn configuration_is_checked() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert_eq!(config_from(env(&[])).unwrap(), None);
        assert!(config_from(env(&[("KYMO_DNS_ADDR", "0.0.0.0:53")])).is_err());
        assert!(
            config_from(env(&[
                ("KYMO_DNS_ADDR", "0.0.0.0:53"),
                ("KYMO_DOMAIN", "ctf.lan")
            ]))
            .is_err()
        );
        let c = config_from(env(&[
            ("KYMO_DNS_ADDR", "0.0.0.0:53"),
            ("KYMO_DOMAIN", "ctf.lan"),
            ("KYMO_DNS_ANSWER", "10.0.0.5+fd00::5"),
            (
                "KYMO_DNS_HOSTS",
                "lab1.ctf.lan=10.0.0.9, board.lan=10.0.0.10",
            ),
            ("KYMO_DNS_UPSTREAM", "1.1.1.1"),
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(c.zone.answer.len(), 2);
        assert_eq!(c.zone.hosts.len(), 2);
        assert_eq!(c.upstream, Some("1.1.1.1:53".parse().unwrap()));
        assert!(
            config_from(env(&[
                ("KYMO_DNS_ADDR", "0.0.0.0:53"),
                ("KYMO_DOMAIN", "ctf.lan"),
                ("KYMO_DNS_ANSWER", "10.0.0.5"),
                ("KYMO_DNS_HOSTS", "nope"),
            ]))
            .is_err()
        );
    }

    #[tokio::test]
    async fn answers_over_udp_and_forwards_to_an_upstream() {
        // A fake upstream that answers every question with 192.0.2.1.
        let upstream = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            while let Ok((n, peer)) = upstream.recv_from(&mut buf).await {
                let q = parse_query(&buf[..n]).unwrap();
                let a = build_answer(&buf[..n], &q, 0, &["192.0.2.1".parse().unwrap()], true);
                let _ = upstream.send_to(&a, peer).await;
            }
        });
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let server = socket.local_addr().unwrap();
        tokio::spawn(run(
            socket,
            Arc::new(Config {
                addr: server.to_string(),
                zone: zone(),
                upstream: Some(upstream_addr),
            }),
        ));
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.connect(server).await.unwrap();
        let mut buf = [0u8; 512];
        for (name, last) in [("ctf.lan", [10, 0, 0, 5]), ("example.org", [192, 0, 2, 1])] {
            client.send(&query(name, TYPE_A)).await.unwrap();
            let n = tokio::time::timeout(Duration::from_secs(5), client.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf[n - 4..n], &last, "{name}");
        }
    }

    #[tokio::test]
    async fn answers_over_tcp_and_relays_to_an_upstream_over_tcp() {
        // A fake upstream over TCP that answers every question with 192.0.2.2.
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut conn, _)) = upstream.accept().await {
                if let Some(q) = read_framed(&mut conn, MAX_QUERY).await {
                    let question = parse_query(&q).unwrap();
                    let a = build_answer(&q, &question, 0, &["192.0.2.2".parse().unwrap()], true);
                    let _ = write_framed(&mut conn, &a).await;
                }
            }
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = listener.local_addr().unwrap();
        tokio::spawn(run_tcp(
            listener,
            Arc::new(Config {
                addr: server.to_string(),
                zone: zone(),
                upstream: Some(upstream_addr),
            }),
        ));
        let mut client = TcpStream::connect(server).await.unwrap();
        // Two questions on one connection.
        for (name, last) in [("ctf.lan", [10, 0, 0, 5]), ("example.org", [192, 0, 2, 2])] {
            write_framed(&mut client, &query(name, TYPE_A))
                .await
                .unwrap();
            let answer = read_framed(&mut client, MAX_TCP_ANSWER).await.unwrap();
            assert_eq!(&answer[answer.len() - 4..], &last, "{name}");
        }
        // A message longer than any question closes the connection.
        client.write_all(&[0x10, 0x00]).await.unwrap();
        assert!(read_framed(&mut client, MAX_TCP_ANSWER).await.is_none());
    }
}
