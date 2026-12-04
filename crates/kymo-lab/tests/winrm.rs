//! The WinRM client against a stand-in Windows machine: a TCP server that answers NTLM and the
//! shell requests the way WinRM does, checks the login, and records what it was asked to run.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use kymo_lab::inject::{FileWrite, GuestPlan, Pipe};
use kymo_lab::ntlm;
use kymo_lab::winrm::{Credential, WinrmTarget, deliver};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

const FLAG: &str = "KYMO{9f2c4e1a}";

#[derive(Default)]
struct Seen {
    scripts: Vec<String>,
    stdin: Vec<String>,
    logins: usize,
    refused: usize,
}

struct Machine {
    port: u16,
    seen: Arc<Mutex<Seen>>,
}

async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<(String, String)> {
    let mut buf = Vec::new();
    let split = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let mut chunk = [0u8; 4096];
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    let length = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = buf[split + 4..].to_vec();
    while body.len() < length {
        let mut chunk = [0u8; 4096];
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some((head, String::from_utf8_lossy(&body).into_owned()))
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let at = text.find(open)? + open.len();
    let end = text[at..].find(close)?;
    Some(&text[at..at + end])
}

fn reply(status: &str, extra: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nContent-Type: application/soap+xml\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn chunked(body: &str) -> Vec<u8> {
    let (a, b) = body.split_at(body.len() / 2);
    format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
        a.len(),
        b.len()
    )
    .into_bytes()
}

/// A machine whose Administrator has `hash`; `exit_code` is what every script returns and
/// `said` what it prints. With `tls` it answers WinRM over HTTPS with a self-signed certificate.
async fn machine(hash: [u8; 16], exit_code: i32, said: &'static str, tls: bool) -> Machine {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let record = Arc::clone(&seen);
    let acceptor = tls.then(|| {
        let dir = tempfile::tempdir().unwrap();
        let identity = kymo_lab::tls::load_or_create(dir.path(), &[]).unwrap();
        kymo_lab::tls::acceptor(&identity).unwrap()
    });
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let record = Arc::clone(&record);
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                match acceptor {
                    Some(acceptor) => {
                        let Ok(secure) = acceptor.accept(stream).await else {
                            return;
                        };
                        serve(secure, hash, exit_code, said, record).await;
                    }
                    None => serve(stream, hash, exit_code, said, record).await,
                }
            });
        }
    });
    Machine { port, seen }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    hash: [u8; 16],
    exit_code: i32,
    said: &'static str,
    record: Arc<Mutex<Seen>>,
) {
    // Leg one: the client's Negotiate, answered with a Challenge.
    let Some((head, _)) = read_request(&mut stream).await else {
        return;
    };
    assert!(head.contains("Authorization: Negotiate "), "{head}");
    let mut challenge = vec![0u8; 56];
    challenge[..8].copy_from_slice(b"NTLMSSP\0");
    challenge[8..12].copy_from_slice(&2u32.to_le_bytes());
    challenge[20..24].copy_from_slice(&0xA280_0205u32.to_le_bytes());
    challenge[24..32].copy_from_slice(&[9, 8, 7, 6, 5, 4, 3, 2]);
    challenge[40..42].copy_from_slice(&8u16.to_le_bytes());
    challenge[44..48].copy_from_slice(&48u32.to_le_bytes());
    challenge[48..56].copy_from_slice(&[0u8; 8]);
    let token = B64.encode(&challenge);
    let _ = stream
        .write_all(&reply(
            "401 Unauthorized",
            &format!("WWW-Authenticate: Negotiate {token}\r\n"),
            "",
        ))
        .await;
    // Leg two: the Authenticate, with the request.
    let Some((head, body)) = read_request(&mut stream).await else {
        return;
    };
    let auth = between(&head, "Authorization: Negotiate ", "\r\n").unwrap_or("");
    let message = B64.decode(auth).unwrap_or_default();
    if !ntlm::verify(&message, &hash, &[9, 8, 7, 6, 5, 4, 3, 2]) {
        record.lock().unwrap().refused += 1;
        let _ = stream.write_all(&reply("401 Unauthorized", "", "")).await;
        return;
    }
    record.lock().unwrap().logins += 1;
    let out = if body.contains("transfer/Create") {
        reply(
            "200 OK",
            "",
            "<s:Envelope><s:Body><x:ResourceCreated><w:SelectorSet><w:Selector Name=\"ShellId\">SHELL-1</w:Selector></w:SelectorSet></x:ResourceCreated></s:Body></s:Envelope>",
        )
    } else if body.contains("shell/Command") {
        let args: Vec<&str> = body
            .split("<rsp:Arguments>")
            .skip(1)
            .filter_map(|a| a.split("</rsp:Arguments>").next())
            .collect();
        let encoded = args.last().copied().unwrap_or("");
        let raw = B64.decode(encoded).unwrap();
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        record
            .lock()
            .unwrap()
            .scripts
            .push(String::from_utf16(&units).unwrap());
        reply(
            "200 OK",
            "",
            "<s:Envelope><s:Body><rsp:CommandResponse><rsp:CommandId>CMD-1</rsp:CommandId></rsp:CommandResponse></s:Body></s:Envelope>",
        )
    } else if body.contains("shell/Send") {
        let text = between(&body, "End=\"true\">", "</rsp:Stream>").unwrap_or("");
        record
            .lock()
            .unwrap()
            .stdin
            .push(String::from_utf8(B64.decode(text).unwrap()).unwrap());
        reply("200 OK", "", "<s:Envelope><s:Body/></s:Envelope>")
    } else if body.contains("shell/Receive") {
        let text = B64.encode(said);
        let xml = format!(
            "<s:Envelope><s:Body><rsp:ReceiveResponse><rsp:Stream Name=\"stdout\" CommandId=\"CMD-1\">{text}</rsp:Stream><rsp:CommandState CommandId=\"CMD-1\" State=\"http://schemas.microsoft.com/wbem/wsman/1/windows/shell/CommandState/Done\"><rsp:ExitCode>{exit_code}</rsp:ExitCode></rsp:CommandState></rsp:ReceiveResponse></s:Body></s:Envelope>"
        );
        chunked(&xml)
    } else {
        reply("200 OK", "", "<s:Envelope><s:Body/></s:Envelope>")
    };
    let _ = stream.write_all(&out).await;
}

fn plan() -> GuestPlan {
    GuestPlan {
        before: vec!["Start-Service W3SVC".into()],
        files: vec![
            FileWrite {
                path: "C:/Users/Public/user.txt".into(),
                owner: Some("ctf".into()),
                mode: "0640".into(),
                value: FLAG.into(),
                remove: false,
            },
            FileWrite {
                path: "C:/Windows/Temp/staged.txt".into(),
                owner: None,
                mode: "0600".into(),
                value: FLAG.into(),
                remove: true,
            },
        ],
        pipes: vec![Pipe {
            command: "$input | Set-Content C:\\root.txt".into(),
            value: FLAG.into(),
        }],
        after: vec!["Restart-Service W3SVC".into()],
    }
}

fn target(port: u16, credential: Credential) -> WinrmTarget {
    WinrmTarget {
        host: "127.0.0.1".into(),
        port,
        user: "Administrator".into(),
        credential,
        tls: false,
    }
}

#[tokio::test]
async fn a_plan_is_carried_out_in_order_and_the_flag_only_travels_as_input() {
    let hash = ntlm::nt_hash("S3cret!");
    let m = machine(hash, 0, "", false).await;
    deliver(
        &target(m.port, Credential::Password("S3cret!".into())),
        &plan(),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen.refused, 0);
    assert!(seen.scripts[0].contains("Start-Service W3SVC"));
    assert!(
        seen.scripts[1].contains("C:\\Users\\Public\\user.txt")
            && seen.scripts[1].contains("'ctf:(R)'")
    );
    assert!(seen.scripts[2].contains("staged.txt"));
    assert!(seen.scripts[3].contains("Set-Content C:\\root.txt"));
    assert!(seen.scripts[4].contains("Restart-Service W3SVC"));
    assert!(
        seen.scripts[5].contains("Remove-Item") && seen.scripts[5].contains("staged.txt"),
        "files marked for removal go last: {:?}",
        seen.scripts
    );
    assert!(
        seen.scripts.iter().all(|s| !s.contains("KYMO")),
        "no script holds the flag"
    );
    // Every shell gets its input; the three flag steps carry the flag.
    assert_eq!(seen.stdin.iter().filter(|s| s.as_str() == FLAG).count(), 3);
}

#[tokio::test]
async fn the_nt_hash_logs_in_without_the_password() {
    let hash = ntlm::nt_hash("S3cret!");
    let m = machine(hash, 0, "", false).await;
    let credential = Credential::NtHash(hash);
    deliver(&target(m.port, credential), &plan(), Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(m.seen.lock().unwrap().refused, 0);
}

#[tokio::test]
async fn a_wrong_password_is_retried_until_patience_runs_out_then_says_so() {
    let m = machine(ntlm::nt_hash("right"), 0, "", false).await;
    let started = std::time::Instant::now();
    let error = deliver(
        &target(m.port, Credential::Password("wrong".into())),
        &plan(),
        Duration::from_secs(5),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(error.contains("refused the login"), "{error}");
    // A domain controller refuses logons while it boots, so a refusal is retried to the end.
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it must stop once patience is spent"
    );
    assert!(!error.contains("wrong"));
}

#[tokio::test]
async fn a_failing_step_reports_what_it_said_without_the_flag_or_password() {
    let m = machine(
        ntlm::nt_hash("pw-123"),
        1,
        "boom KYMO{9f2c4e1a} pw-123",
        false,
    )
    .await;
    let error = deliver(
        &target(m.port, Credential::Password("pw-123".into())),
        &plan(),
        Duration::from_secs(5),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("failed on the guest (exit code 1)"),
        "{error}"
    );
    assert!(error.contains("boom"));
    assert!(
        !error.contains("KYMO{") && !error.contains("pw-123"),
        "{error}"
    );
}

#[tokio::test]
async fn a_machine_that_is_still_booting_is_retried_until_patience_runs_out() {
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let started = std::time::Instant::now();
    let error = deliver(
        &target(port, Credential::Password("x".into())),
        &plan(),
        Duration::from_secs(4),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(error.contains("did not answer"), "{error}");
    assert!(started.elapsed() >= Duration::from_secs(1));
}

#[tokio::test]
async fn over_https_the_same_plan_is_carried_out_through_tls() {
    let hash = ntlm::nt_hash("S3cret!");
    let m = machine(hash, 0, "", true).await;
    let mut t = target(m.port, Credential::NtHash(hash));
    t.tls = true;
    deliver(&t, &plan(), Duration::from_secs(5)).await.unwrap();
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen.refused, 0);
    assert_eq!(seen.stdin.iter().filter(|s| s.as_str() == FLAG).count(), 3);
}

#[tokio::test]
async fn a_plain_connection_to_an_https_port_fails_with_a_clear_message() {
    let m = machine(ntlm::nt_hash("x"), 0, "", true).await;
    let mut t = target(m.port, Credential::Password("x".into()));
    t.tls = false;
    assert!(deliver(&t, &plan(), Duration::from_secs(3)).await.is_err());
    let mut t = target(m.port, Credential::Password("x".into()));
    t.tls = true;
    let plain = machine(ntlm::nt_hash("x"), 0, "", false).await;
    t.port = plain.port;
    let error = deliver(&t, &plan(), Duration::from_secs(3))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("TLS"), "{error}");
}
