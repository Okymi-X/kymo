//! Puts the flags of a run into a Windows virtual machine over WinRM. Same job and same order
//! as `ssh.rs`: the `before` commands, each flag written to a file or handed to a command, the
//! `after` commands, and last the deletion of every file marked for removal.
//!
//! The lab host talks WinRM over plain HTTP (port 5985) and logs in with NTLM, using the
//! account's password or, as well, its NT hash. NTLM only authenticates; the messages are not
//! encrypted, so the machine must allow unencrypted WinRM (`deploy/lab/windows/enable-winrm.ps1`).
//! That is acceptable here because the machine sits on a private lab network no player can reach
//! before it is ready. A flag travels on the standard input of a PowerShell process, so it never
//! appears in a command line or a process list. Paths, owners and modes were checked when the
//! manifest loaded and only contain safe characters.

use std::time::Duration;

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rand::Rng;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, timeout};

use crate::inject::{FileWrite, GuestPlan};
use crate::ntlm;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(40);
const RETRY_EVERY: Duration = Duration::from_secs(3);
/// How long one command may run in the guest, for example a service restart.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(90);

const NS_SHELL: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell";
const RESOURCE: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/cmd";
const ACTION_CREATE: &str = "http://schemas.xmlsoap.org/ws/2004/09/transfer/Create";
const ACTION_DELETE: &str = "http://schemas.xmlsoap.org/ws/2004/09/transfer/Delete";
const ACTION_COMMAND: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/Command";
const ACTION_SEND: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/Send";
const ACTION_RECEIVE: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/Receive";
const ACTION_SIGNAL: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/Signal";
const SIGNAL_TERMINATE: &str =
    "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/signal/terminate";
const STATE_DONE: &str =
    "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/CommandState/Done";

/// What proves who the lab host is.
#[derive(Clone)]
pub enum Credential {
    Password(String),
    NtHash([u8; 16]),
}

impl Credential {
    fn hash(&self) -> [u8; 16] {
        match self {
            Credential::Password(p) => ntlm::nt_hash(p),
            Credential::NtHash(h) => *h,
        }
    }

    /// Text that must never appear in an error: the password, when there is one.
    fn secret_text(&self) -> String {
        match self {
            Credential::Password(p) => p.clone(),
            Credential::NtHash(_) => String::new(),
        }
    }
}

/// How to reach the guest. The user is `name`, `DOMAIN\name` or `name@domain`.
#[derive(Clone)]
pub struct WinrmTarget {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub credential: Credential,
    /// WinRM over HTTPS: the connection is TLS, with the machine's own certificate accepted.
    pub tls: bool,
}

impl std::fmt::Debug for WinrmTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WinrmTarget")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("credential", &"<hidden>")
            .field("tls", &self.tls)
            .finish()
    }
}

/// The account name and its domain, from `name`, `DOMAIN\name` or `name@domain`.
fn split_user(user: &str) -> (&str, &str) {
    if let Some((domain, name)) = user.split_once('\\') {
        (name, domain)
    } else if let Some((name, domain)) = user.split_once('@') {
        (name, domain)
    } else {
        (user, "")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WinrmError {
    #[error("{0}")]
    Failed(String),
}

fn failed(message: impl Into<String>) -> WinrmError {
    WinrmError::Failed(message.into())
}

/// Does everything in the plan inside the machine. Reaching the machine is retried while it is
/// still booting, until `patience` runs out; once it answers, every step runs exactly once, in
/// order. Files marked for removal are deleted at the end even when a step failed. The error
/// never carries a flag value or the password.
pub async fn deliver(
    target: &WinrmTarget,
    plan: &GuestPlan,
    patience: Duration,
) -> Result<(), WinrmError> {
    let session = Session { target };
    let give_up = Instant::now() + patience;
    loop {
        let why = match session.probe().await {
            Ok(()) => break,
            // A refused login is retried like the rest: a domain controller answers on its WinRM
            // port well before Active Directory can check a logon, so the first 401s are normal
            // while it boots. A wrong password still ends in the same error once patience runs out.
            Err(WinrmError::Failed(why)) => why,
        };
        if Instant::now() + RETRY_EVERY >= give_up {
            return Err(failed(why));
        }
        sleep(RETRY_EVERY).await;
    }
    let secrets = plan.secrets();
    let result = session.steps(plan, &secrets).await;
    // The flags must not stay on the disk, so removal runs whatever happened above.
    let removal = session.remove_files(plan, &secrets).await;
    result?;
    removal
}

struct Session<'a> {
    target: &'a WinrmTarget,
}

impl Session<'_> {
    async fn steps(&self, plan: &GuestPlan, secrets: &[&str]) -> Result<(), WinrmError> {
        for (n, command) in plan.before.iter().enumerate() {
            self.run(
                &command_script(command),
                None,
                secrets,
                &format!("before command {}", n + 1),
            )
            .await?;
        }
        for file in &plan.files {
            self.run(
                &write_script(file),
                Some(&file.value),
                secrets,
                &format!("write of {}", file.path),
            )
            .await?;
        }
        for (n, pipe) in plan.pipes.iter().enumerate() {
            self.run(
                &command_script(&pipe.command),
                Some(&pipe.value),
                secrets,
                &format!("flag command {}", n + 1),
            )
            .await?;
        }
        for (n, command) in plan.after.iter().enumerate() {
            self.run(
                &command_script(command),
                None,
                secrets,
                &format!("after command {}", n + 1),
            )
            .await?;
        }
        Ok(())
    }

    async fn remove_files(&self, plan: &GuestPlan, secrets: &[&str]) -> Result<(), WinrmError> {
        let mut first_error = None;
        for file in plan.files.iter().filter(|f| f.remove) {
            let script = format!(
                "Remove-Item -LiteralPath '{}' -Force -ErrorAction SilentlyContinue",
                ps_literal(&windows_path(&file.path))
            );
            if let Err(e) = self
                .run(&script, None, secrets, &format!("removing {}", file.path))
                .await
            {
                first_error.get_or_insert(e);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Whether the machine answers with the account's login: opens a shell and closes it.
    async fn probe(&self) -> Result<(), WinrmError> {
        let shell = self.create_shell().await?;
        let _ = self.delete_shell(&shell).await;
        Ok(())
    }

    /// Runs a PowerShell script in its own shell, with `input` on its standard input when given.
    /// A non zero exit is an error that carries what the script said, with any flag scrubbed out.
    async fn run(
        &self,
        script: &str,
        input: Option<&str>,
        secrets: &[&str],
        what: &str,
    ) -> Result<(), WinrmError> {
        let shell = self.create_shell().await?;
        let outcome = timeout(COMMAND_TIMEOUT, self.run_in(&shell, script, input)).await;
        let _ = self.delete_shell(&shell).await;
        let (code, output) = outcome
            .map_err(|_| failed(format!("the {what} took too long")))?
            .map_err(|WinrmError::Failed(why)| failed(format!("the {what}: {why}")))?;
        match code {
            0 => Ok(()),
            code => {
                let said = scrub(&output, secrets, &self.target.credential.secret_text());
                Err(failed(if said.is_empty() {
                    format!("the {what} failed on the guest (exit code {code})")
                } else {
                    format!("the {what} failed on the guest (exit code {code}): {said}")
                }))
            }
        }
    }

    async fn run_in(
        &self,
        shell: &str,
        script: &str,
        input: Option<&str>,
    ) -> Result<(i64, Vec<u8>), WinrmError> {
        let encoded = encode_command(script);
        let command_body = format!(
            "<rsp:CommandLine><rsp:Command>powershell.exe</rsp:Command>\
             <rsp:Arguments>-NoProfile</rsp:Arguments>\
             <rsp:Arguments>-NonInteractive</rsp:Arguments>\
             <rsp:Arguments>-EncodedCommand</rsp:Arguments>\
             <rsp:Arguments>{encoded}</rsp:Arguments></rsp:CommandLine>"
        );
        let answer = self
            .call(
                ACTION_COMMAND,
                Some(shell),
                "<w:OptionSet><w:Option Name=\"WINRS_CONSOLEMODE_STDIN\">TRUE</w:Option>\
                 <w:Option Name=\"WINRS_SKIP_CMD_SHELL\">TRUE</w:Option></w:OptionSet>",
                &command_body,
            )
            .await?;
        let command_id = element_text(&answer, "CommandId")
            .ok_or_else(|| failed("the guest did not start the command"))?;
        // The input always ends, even when empty, so a script that reads it never waits.
        let stdin = B64.encode(input.unwrap_or("").as_bytes());
        let send = format!(
            "<rsp:Send><rsp:Stream Name=\"stdin\" CommandId=\"{command_id}\" End=\"true\">{stdin}</rsp:Stream></rsp:Send>"
        );
        self.call(ACTION_SEND, Some(shell), "", &send).await?;
        let mut output = Vec::new();
        let code = loop {
            let receive = format!(
                "<rsp:Receive><rsp:DesiredStream CommandId=\"{command_id}\">stdout stderr</rsp:DesiredStream></rsp:Receive>"
            );
            let answer = self.call(ACTION_RECEIVE, Some(shell), "", &receive).await?;
            for stream in elements(&answer, "Stream") {
                if let Ok(bytes) = B64.decode(stream.text.trim()) {
                    output.extend_from_slice(&bytes);
                }
            }
            let done = elements(&answer, "CommandState")
                .iter()
                .any(|s| s.attr("State") == Some(STATE_DONE));
            if done {
                break element_text(&answer, "ExitCode")
                    .and_then(|c| c.trim().parse::<i64>().ok())
                    .ok_or_else(|| failed("the guest did not report an exit code"))?;
            }
        };
        let signal = format!(
            "<rsp:Signal CommandId=\"{command_id}\"><rsp:Code>{SIGNAL_TERMINATE}</rsp:Code></rsp:Signal>"
        );
        let _ = self.call(ACTION_SIGNAL, Some(shell), "", &signal).await;
        Ok((code, output))
    }

    async fn create_shell(&self) -> Result<String, WinrmError> {
        let body = "<rsp:Shell><rsp:InputStreams>stdin</rsp:InputStreams>\
             <rsp:OutputStreams>stdout stderr</rsp:OutputStreams></rsp:Shell>";
        let answer = self
            .call(
                ACTION_CREATE,
                None,
                "<w:OptionSet><w:Option Name=\"WINRS_NOPROFILE\">TRUE</w:Option>\
                 <w:Option Name=\"WINRS_CODEPAGE\">65001</w:Option></w:OptionSet>",
                body,
            )
            .await?;
        selector(&answer, "ShellId").ok_or_else(|| failed("the guest did not open a shell"))
    }

    async fn delete_shell(&self, shell: &str) -> Result<(), WinrmError> {
        self.call(ACTION_DELETE, Some(shell), "", "")
            .await
            .map(|_| ())
    }

    /// One SOAP request. A refused login, an HTTP error and a SOAP fault each have a plain
    /// message; none can carry a flag, and the password is never part of any of them.
    async fn call(
        &self,
        action: &str,
        shell: Option<&str>,
        options: &str,
        body: &str,
    ) -> Result<String, WinrmError> {
        let scheme = if self.target.tls { "https" } else { "http" };
        let url = format!("{scheme}://{}:{}/wsman", self.target.host, self.target.port);
        let selector = shell.map_or(String::new(), |id| {
            format!("<w:SelectorSet><w:Selector Name=\"ShellId\">{id}</w:Selector></w:SelectorSet>")
        });
        let message = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <env:Envelope xmlns:env=\"http://www.w3.org/2003/05/soap-envelope\" \
             xmlns:a=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" \
             xmlns:w=\"http://schemas.dmtf.org/wbem/wsman/1/wsman.xsd\" \
             xmlns:p=\"http://schemas.microsoft.com/wbem/wsman/1/wsman.xsd\" \
             xmlns:rsp=\"{NS_SHELL}\"><env:Header>\
             <a:To>{url}</a:To>\
             <a:ReplyTo><a:Address mustUnderstand=\"true\">http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</a:Address></a:ReplyTo>\
             <w:MaxEnvelopeSize mustUnderstand=\"true\">153600</w:MaxEnvelopeSize>\
             <a:MessageID>uuid:{id}</a:MessageID>\
             <w:Locale xml:lang=\"en-US\" mustUnderstand=\"false\"/>\
             <p:DataLocale xml:lang=\"en-US\" mustUnderstand=\"false\"/>\
             <w:OperationTimeout>PT20S</w:OperationTimeout>\
             <w:ResourceURI mustUnderstand=\"true\">{RESOURCE}</w:ResourceURI>\
             <a:Action mustUnderstand=\"true\">{action}</a:Action>\
             {selector}{options}</env:Header><env:Body>{body}</env:Body></env:Envelope>",
            id = message_id(),
        );
        let (status, text) = self.post(&message).await?;
        if status == 401 {
            return Err(failed(
                "the guest refused the login: check the account and its password or hash, and that WinRM allows NTLM over HTTP (enable-winrm.ps1)",
            ));
        }
        if !(200..300).contains(&status) {
            let reason = element_text(&text, "Text").unwrap_or_default();
            return Err(failed(format!(
                "the guest answered HTTP {}{}",
                status,
                if reason.is_empty() {
                    String::new()
                } else {
                    format!(
                        ": {}",
                        scrub(
                            reason.as_bytes(),
                            &[],
                            &self.target.credential.secret_text()
                        )
                    )
                }
            )));
        }
        Ok(text)
    }
}

impl Session<'_> {
    /// One authenticated request on its own TCP connection: NTLM logs in a connection, so the
    /// three steps (Negotiate, Challenge, Authenticate with the request) share one.
    async fn post(&self, body: &str) -> Result<(u16, String), WinrmError> {
        let t = self.target;
        let tcp = timeout(
            CONNECT_TIMEOUT,
            TcpStream::connect((t.host.as_str(), t.port)),
        )
        .await
        .map_err(|_| failed("the guest did not answer on its WinRM port in time"))?
        .map_err(|_| failed("the guest did not answer on its WinRM port"))?;
        let mut stream: Conn = if t.tls {
            Box::new(secure(tcp, &t.host).await?)
        } else {
            Box::new(tcp)
        };
        let host = format!("{}:{}", t.host, t.port);
        let negotiate = format!("Negotiate {}", B64.encode(ntlm::negotiate()));
        send(&mut stream, &host, &negotiate, b"").await?;
        let first = read_response(&mut stream).await?;
        let token = first
            .challenge_token()
            .ok_or_else(|| failed("the guest did not offer NTLM on its WinRM port"))?;
        let challenge = ntlm::parse_challenge(&token)
            .ok_or_else(|| failed("the guest sent an NTLM challenge that could not be read"))?;
        let (name, domain) = split_user(&t.user);
        let client_challenge: [u8; 8] = rand::rng().random();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let answer = ntlm::authenticate(
            &challenge,
            &t.credential.hash(),
            name,
            domain,
            client_challenge,
            ntlm::filetime(now),
        );
        let authorization = format!("Negotiate {}", B64.encode(answer));
        send(&mut stream, &host, &authorization, body.as_bytes()).await?;
        let response = read_response(&mut stream).await?;
        Ok((
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        ))
    }
}

async fn send(
    stream: &mut Conn,
    host: &str,
    authorization: &str,
    body: &[u8],
) -> Result<(), WinrmError> {
    let head = format!(
        "POST /wsman HTTP/1.1\r\nHost: {host}\r\nAuthorization: {authorization}\r\n\
         Content-Type: application/soap+xml;charset=UTF-8\r\nContent-Length: {}\r\n\
         Connection: keep-alive\r\n\r\n",
        body.len()
    );
    let write = async {
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body).await?;
        stream.flush().await
    };
    timeout(REQUEST_TIMEOUT, write)
        .await
        .map_err(|_| failed("the guest stopped answering on its WinRM port"))?
        .map_err(|_| failed("the guest closed the WinRM connection"))
}

/// A connection to the guest: plain TCP or TLS over it.
trait Wire: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Wire for T {}
type Conn = Box<dyn Wire>;

/// Accepts the machine's certificate whatever it is: the guest was built from a known image on a
/// private network, so, like the first SSH host key, it is taken as it is. The handshake
/// signatures are still verified, so the peer must hold the certificate's key.
#[derive(Debug)]
struct AcceptAny {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

async fn secure(
    tcp: TcpStream,
    host: &str,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, WinrmError> {
    let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = AcceptAny {
        algorithms: provider.signature_verification_algorithms,
    };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| failed("no TLS settings"))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| failed("the guest's address is not valid for TLS"))?;
    timeout(
        CONNECT_TIMEOUT,
        tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp),
    )
    .await
    .map_err(|_| {
        failed(
            "the guest's HTTPS port did not complete a TLS handshake in time (is that port HTTPS?)",
        )
    })?
    .map_err(|_| failed("the guest's HTTPS port did not complete a TLS handshake"))
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    /// The NTLM token of a `WWW-Authenticate: NTLM <base64>` (or `Negotiate`) header.
    fn challenge_token(&self) -> Option<Vec<u8>> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
            .flat_map(|(_, v)| v.split(','))
            .find_map(|part| {
                let part = part.trim();
                let (scheme, token) = part.split_once(' ')?;
                if scheme.eq_ignore_ascii_case("ntlm") || scheme.eq_ignore_ascii_case("negotiate") {
                    B64.decode(token.trim()).ok()
                } else {
                    None
                }
            })
    }
}

/// Reads one HTTP/1.1 response: the head, then the body by its length or its chunks.
async fn read_response(stream: &mut Conn) -> Result<Response, WinrmError> {
    let lost = || failed("the guest closed the WinRM connection");
    let mut buffer: Vec<u8> = Vec::new();
    let split = loop {
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buffer.len() > 64 * 1024 {
            return Err(failed("the guest sent an oversized HTTP header"));
        }
        read_more(stream, &mut buffer).await.map_err(|()| lost())?;
    };
    let head = String::from_utf8_lossy(&buffer[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| failed("the guest did not answer in HTTP"))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let mut rest = buffer[split + 4..].to_vec();
    let body = if header("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        let mut body = Vec::new();
        loop {
            let line_end = loop {
                if let Some(at) = rest.windows(2).position(|w| w == b"\r\n") {
                    break at;
                }
                read_more(stream, &mut rest).await.map_err(|()| lost())?;
            };
            let size = usize::from_str_radix(
                String::from_utf8_lossy(&rest[..line_end])
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim(),
                16,
            )
            .map_err(|_| failed("the guest sent a broken HTTP chunk"))?;
            rest.drain(..line_end + 2);
            if size == 0 {
                break;
            }
            while rest.len() < size + 2 {
                read_more(stream, &mut rest).await.map_err(|()| lost())?;
            }
            body.extend_from_slice(&rest[..size]);
            rest.drain(..size + 2);
            if body.len() > MAX_BODY {
                return Err(failed("the guest sent an oversized answer"));
            }
        }
        body
    } else {
        let length = header("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        if length > MAX_BODY {
            return Err(failed("the guest sent an oversized answer"));
        }
        while rest.len() < length {
            read_more(stream, &mut rest).await.map_err(|()| lost())?;
        }
        rest.truncate(length);
        rest
    };
    Ok(Response {
        status,
        headers,
        body,
    })
}

const MAX_BODY: usize = 4 * 1024 * 1024;

async fn read_more(stream: &mut Conn, into: &mut Vec<u8>) -> Result<(), ()> {
    let mut chunk = [0u8; 8192];
    let n = timeout(REQUEST_TIMEOUT, stream.read(&mut chunk))
        .await
        .map_err(|_| ())?
        .map_err(|_| ())?;
    if n == 0 {
        return Err(());
    }
    into.extend_from_slice(&chunk[..n]);
    Ok(())
}

fn message_id() -> String {
    let b: [u8; 16] = rand::rng().random();
    let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

// ---------- scripts ----------

/// A PowerShell script as the text `-EncodedCommand` takes: UTF-16 little endian, base64.
fn encode_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    B64.encode(bytes)
}

/// The path with the backslashes Windows tools want. It was checked against a strict character
/// set when the manifest loaded, so it needs no quoting beyond the single quotes around it.
fn windows_path(path: &str) -> String {
    path.replace('/', "\\")
}

/// Text for the inside of a PowerShell single quoted string: a quote is doubled, so a value can
/// never end the string. The manifest's characters are checked when it loads; this keeps the
/// script one statement even if that check is ever loosened.
fn ps_literal(text: &str) -> String {
    text.replace('\'', "''")
}

/// An administrator's command: it stops at the first error and keeps a program's exit code.
fn command_script(command: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; {command}\n\
         if ($LASTEXITCODE -ne $null -and $LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}"
    )
}

/// The script for one flag file: read the flag from standard input, make the folder, write the
/// file, then set who may read it. The flag is never part of the script.
///
/// Windows has no Unix modes, so the mode is read as: the owner may read the file when the owner
/// digit has the read bit, and every local user may read it when the last digit has the read bit.
/// Administrators and the system always have full control. Inheritance is removed so nothing
/// else gets in.
fn write_script(file: &FileWrite) -> String {
    let path = ps_literal(&windows_path(&file.path));
    let digits: Vec<u32> = file
        .mode
        .chars()
        .rev()
        .take(3)
        .map(|c| c.to_digit(8).unwrap_or(0))
        .collect();
    // digits are reversed: other, group, owner.
    let other_reads = digits.first().is_some_and(|d| d & 4 != 0);
    let owner_reads = digits.get(2).is_some_and(|d| d & 4 != 0);
    let mut grants = String::from(" 'SYSTEM:(F)' 'BUILTIN\\Administrators:(F)'");
    if let Some(owner) = &file.owner
        && owner_reads
        && !owner.eq_ignore_ascii_case("Administrator")
        && !owner.eq_ignore_ascii_case("Administrators")
    {
        grants.push_str(&format!(" '{}:(R)'", ps_literal(owner)));
    }
    if other_reads {
        grants.push_str(" 'BUILTIN\\Users:(R)'");
    }
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $flag = [Console]::In.ReadToEnd().Trim()\n\
         if ($flag.Length -eq 0) {{ throw 'no flag arrived' }}\n\
         $path = '{path}'\n\
         New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null\n\
         [IO.File]::WriteAllText($path, $flag)\n\
         icacls $path /inheritance:r /grant:r{grants} | Out-Null\n\
         if ($LASTEXITCODE -ne 0) {{ throw 'could not set who may read the file' }}"
    )
}

/// A command's output for an error: PowerShell's progress blocks (`#< CLIXML`) dropped, the
/// password hidden, and every flag scrubbed (see `inject::scrub`).
fn scrub(output: &[u8], secrets: &[&str], password: &str) -> String {
    let mut text = String::from_utf8_lossy(output).into_owned();
    if let Some(at) = text.find("#< CLIXML") {
        text.truncate(at);
    }
    if !password.is_empty() {
        text = text.replace(password, "<hidden>");
    }
    crate::inject::scrub(text.as_bytes(), secrets)
}

// ---------- a very small XML reader, enough for the WinRM answers ----------

struct Element {
    attrs: String,
    text: String,
}

impl Element {
    fn attr(&self, name: &str) -> Option<&str> {
        let key = format!("{name}=\"");
        let at = self.attrs.find(&key)? + key.len();
        let end = self.attrs[at..].find('"')?;
        Some(&self.attrs[at..at + end])
    }
}

/// Every element whose name, without its prefix, is `local`.
fn elements(xml: &str, local: &str) -> Vec<Element> {
    let mut found = Vec::new();
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[..close];
        rest = &rest[close + 1..];
        if tag.starts_with('/') || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, attrs) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let bare = name.rsplit(':').next().unwrap_or(name);
        if bare != local {
            continue;
        }
        let text = if self_closing {
            String::new()
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            unescape(&rest[..end])
        };
        found.push(Element {
            attrs: attrs.to_owned(),
            text,
        });
    }
    found
}

fn element_text(xml: &str, local: &str) -> Option<String> {
    elements(xml, local).into_iter().next().map(|e| e.text)
}

/// The value of a selector in an answer, for example the shell's id.
fn selector(xml: &str, name: &str) -> Option<String> {
    elements(xml, "Selector")
        .into_iter()
        .find(|e| e.attr("Name") == Some(name))
        .map(|e| e.text)
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(owner: Option<&str>, mode: &str) -> FileWrite {
        FileWrite {
            path: "C:/Users/Public/user.txt".into(),
            owner: owner.map(str::to_owned),
            mode: mode.into(),
            value: "KYMO{secret}".into(),
            remove: false,
        }
    }

    #[test]
    fn the_script_reads_the_flag_from_input_and_never_contains_it() {
        let text = write_script(&file(Some("ctf"), "0640"));
        assert!(text.contains("[Console]::In.ReadToEnd()"));
        assert!(text.contains("'C:\\Users\\Public\\user.txt'"));
        assert!(!text.contains("KYMO"));
        assert!(text.contains("'ctf:(R)'"));
        assert!(
            !text.contains("BUILTIN\\Users"),
            "0640 is not world readable"
        );
    }

    #[test]
    fn a_quote_in_a_path_or_owner_cannot_end_the_powershell_string() {
        let mut f = file(Some("o'x"), "0640");
        f.path = "C:/a'; Remove-Item C:/x; '/b.txt".into();
        let text = write_script(&f);
        assert!(
            text.contains("$path = 'C:\\a''; Remove-Item C:\\x; ''\\b.txt'"),
            "{text}"
        );
        assert!(text.contains("'o''x:(R)'"), "{text}");
        assert_eq!(ps_literal("it's"), "it''s");
    }

    #[test]
    fn modes_become_who_may_read() {
        let admin_only = write_script(&file(Some("Administrator"), "0600"));
        assert!(admin_only.contains("'BUILTIN\\Administrators:(F)'"));
        assert!(
            !admin_only.contains(":(R)"),
            "only administrators and the system"
        );
        assert!(write_script(&file(None, "0644")).contains("'BUILTIN\\Users:(R)'"));
        assert!(!write_script(&file(Some("ctf"), "0200")).contains("'ctf:(R)'"));
    }

    #[test]
    fn a_command_is_encoded_as_utf16_base64() {
        let encoded = encode_command("dir");
        assert_eq!(encoded, "ZABpAHIA");
    }

    #[test]
    fn answers_are_read_by_local_name() {
        let xml = r#"<s:Envelope xmlns:s="x"><s:Body><x:ResourceCreated><a:ReferenceParameters><w:SelectorSet><w:Selector Name="ShellId">AB-12</w:Selector></w:SelectorSet></a:ReferenceParameters></x:ResourceCreated>
            <rsp:ReceiveResponse><rsp:Stream Name="stdout" CommandId="C1">aGk=</rsp:Stream><rsp:Stream Name="stdout" CommandId="C1" End="true"/>
            <rsp:CommandState CommandId="C1" State="http://schemas.microsoft.com/wbem/wsman/1/windows/shell/CommandState/Done"><rsp:ExitCode>3</rsp:ExitCode></rsp:CommandState></rsp:ReceiveResponse></s:Body></s:Envelope>"#;
        assert_eq!(selector(xml, "ShellId").as_deref(), Some("AB-12"));
        let streams = elements(xml, "Stream");
        assert_eq!(streams.len(), 2);
        assert_eq!(streams[0].text, "aGk=");
        assert_eq!(streams[0].attr("Name"), Some("stdout"));
        assert_eq!(element_text(xml, "ExitCode").as_deref(), Some("3"));
        assert_eq!(
            elements(xml, "CommandState")[0].attr("State"),
            Some(STATE_DONE)
        );
    }

    #[test]
    fn output_is_scrubbed_of_flags_and_the_password() {
        let said = scrub(
            b"bad KYMO{secret} and hunter2 #< CLIXML <Objs/>",
            &["KYMO{secret}"],
            "hunter2",
        );
        assert_eq!(said, "bad <flag> and <hidden>");
    }

    #[test]
    fn message_ids_look_like_uuids() {
        let id = message_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id.matches('-').count(), 4);
    }
}
