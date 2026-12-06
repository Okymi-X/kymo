//! HTTPS served by Kymo itself, without a reverse proxy.
//!
//! Two sources for the certificate:
//! - `files`: a certificate chain and key the operator provides (bought, or from certbot). They
//!   are read again every hour, so a renewed pair is used without a restart.
//! - `local`: for an event on a network with no public domain (`ctf.lan`). Kymo keeps its own
//!   certificate authority in a directory, issues the server certificate for the domain, and
//!   renews it before it expires. Players install the authority once from `/ca.crt`.
//!
//! A domain on the internet with automatic certificates stays with Caddy
//! (`deploy/Caddyfile.example`).

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use time::OffsetDateTime;

/// A server certificate lives this long. Browsers refuse a leaf valid for more than 398 days.
const LEAF_DAYS: i64 = 397;
/// The local authority lives this long; players install it once.
const CA_DAYS: i64 = 3650;
/// A certificate this close to its end is issued again.
const RENEW_DAYS: i64 = 30;
/// How often the certificate is read or renewed while the server runs.
const RELOAD_EVERY: Duration = Duration::from_secs(3600);
/// A client that has not finished its handshake by then is dropped.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Handshakes in progress at once; more wait for the accept loop.
const MAX_HANDSHAKES: usize = 512;

/// Where the certificate comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Files {
        cert: PathBuf,
        key: PathBuf,
    },
    Local(LocalCa),
    /// A public name, certified by an ACME authority (`crate::acme`).
    Acme(crate::acme::AcmeSetup),
}

/// The local authority's directory and what its server certificate must name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCa {
    pub dir: PathBuf,
    pub domain: String,
    /// Addresses players may type instead of the name.
    pub ips: Vec<IpAddr>,
}

/// HTTPS settings from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub source: Source,
    /// Plain HTTP address that sends browsers to HTTPS (and serves `/ca.crt` in local mode).
    pub redirect_addr: Option<String>,
    /// The name redirects point to; the request's own host when unset.
    pub domain: Option<String>,
    /// Strict-Transport-Security: on by default for operator certificates. Off by default for
    /// a local authority, so a player who has not installed it yet can still reach `/ca.crt`.
    pub hsts: bool,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Reads `KYMO_TLS` and its companions. `None` when HTTPS is left to a proxy (the default).
pub fn config_from(get: impl Fn(&str) -> Option<String>) -> Result<Option<Config>, String> {
    let mode = get("KYMO_TLS").unwrap_or_default();
    let domain = get("KYMO_DOMAIN")
        .map(|d| d.trim().trim_end_matches('.').to_ascii_lowercase())
        .filter(|d| !d.is_empty());
    if let Some(d) = &domain {
        check_domain(d)?;
    }
    let redirect_addr = get("KYMO_HTTP_REDIRECT_ADDR").filter(|a| !a.is_empty());
    let hsts_flag = get("KYMO_TLS_HSTS");
    let (source, hsts_default) = match mode.as_str() {
        "" | "off" => {
            if redirect_addr.is_some() {
                return Err("KYMO_HTTP_REDIRECT_ADDR needs KYMO_TLS=files, local or acme".into());
            }
            return Ok(None);
        }
        "files" => {
            let cert = get("KYMO_TLS_CERT").ok_or("KYMO_TLS=files needs KYMO_TLS_CERT")?;
            let key = get("KYMO_TLS_KEY").ok_or("KYMO_TLS=files needs KYMO_TLS_KEY")?;
            (
                Source::Files {
                    cert: cert.into(),
                    key: key.into(),
                },
                true,
            )
        }
        "local" => {
            let domain = domain
                .clone()
                .ok_or("KYMO_TLS=local needs KYMO_DOMAIN, such as ctf.lan")?;
            let ips = get("KYMO_TLS_IPS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.parse::<IpAddr>()
                        .map_err(|_| format!("KYMO_TLS_IPS: {s} is not an IP address"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let dir = get("KYMO_TLS_DIR").unwrap_or_else(|| "tls".into());
            (
                Source::Local(LocalCa {
                    dir: dir.into(),
                    domain,
                    ips,
                }),
                false,
            )
        }
        "acme" => {
            let domain = domain.clone().ok_or(
                "KYMO_TLS=acme needs KYMO_DOMAIN, the public name, such as ctf.example.org",
            )?;
            if redirect_addr.is_none() {
                return Err("KYMO_TLS=acme needs KYMO_HTTP_REDIRECT_ADDR (port 80, reachable from the internet) for the HTTP-01 challenge".into());
            }
            let email = get("KYMO_TLS_ACME_EMAIL")
                .map(|e| e.trim().to_owned())
                .filter(|e| !e.is_empty());
            if let Some(e) = &email
                && !valid_email(e)
            {
                return Err(format!("KYMO_TLS_ACME_EMAIL: {e} is not an email address"));
            }
            let directory = get("KYMO_TLS_ACME_DIRECTORY")
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| crate::acme::LETS_ENCRYPT.into());
            if !directory.starts_with("https://") {
                return Err("KYMO_TLS_ACME_DIRECTORY must be an https:// URL".into());
            }
            let dir = get("KYMO_TLS_DIR").unwrap_or_else(|| "tls".into());
            (
                Source::Acme(crate::acme::AcmeSetup {
                    dir: dir.into(),
                    domain,
                    email,
                    directory,
                }),
                true,
            )
        }
        other => {
            return Err(format!(
                "KYMO_TLS is off, files, local or acme, not {other}"
            ));
        }
    };
    let hsts = match hsts_flag.as_deref() {
        None | Some("") => hsts_default,
        Some("1") => true,
        Some("0") => false,
        Some(other) => return Err(format!("KYMO_TLS_HSTS is 1 or 0, not {other}")),
    };
    Ok(Some(Config {
        source,
        redirect_addr,
        domain,
        hsts,
    }))
}

/// A host name: labels of letters, digits and hyphens, not starting or ending with a hyphen.
pub fn check_domain(domain: &str) -> Result<(), String> {
    let ok = domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    if ok {
        Ok(())
    } else {
        Err(format!(
            "KYMO_DOMAIN: {domain} is not a host name such as ctf.lan"
        ))
    }
}

/// The certificate in use, swapped in place when it is renewed or its files change.
#[derive(Debug)]
pub struct Resolver {
    current: RwLock<Arc<CertifiedKey>>,
}

impl ResolvesServerCert for Resolver {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(
            &self.current.read().unwrap_or_else(|e| e.into_inner()),
        ))
    }
}

impl Resolver {
    fn set(&self, key: Arc<CertifiedKey>) {
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = key;
    }
}

/// A plain address for expiry notices: one `@`, no spaces or control characters.
fn valid_email(email: &str) -> bool {
    email.len() <= 254
        && email.matches('@').count() == 1
        && !email.starts_with('@')
        && !email.ends_with('@')
        && email.chars().all(|c| c.is_ascii_graphic())
}

/// What the server runs with: the TLS acceptor, the resolver it reads from, the local
/// authority's certificate for `/ca.crt` (none for other sources), and the pending ACME
/// challenge answers the plain HTTP side serves.
pub struct Tls {
    pub acceptor: tokio_rustls::TlsAcceptor,
    pub resolver: Arc<Resolver>,
    pub ca_pem: Option<String>,
    pub challenges: crate::acme::Challenges,
}

/// Loads or makes the certificate and builds the acceptor.
pub fn load(config: &Config, now: i64) -> Result<Tls, String> {
    let (key, ca_pem) = certified(&config.source, now)?;
    let resolver = Arc::new(Resolver {
        current: RwLock::new(Arc::new(key)),
    });
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut server = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(err)?
        .with_no_client_auth()
        .with_cert_resolver(Arc::clone(&resolver) as Arc<dyn ResolvesServerCert>);
    server.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Tls {
        acceptor: tokio_rustls::TlsAcceptor::from(Arc::new(server)),
        resolver,
        ca_pem,
        challenges: crate::acme::Challenges::default(),
    })
}

/// Reads the certificate again (renewing a local one when due) every hour. With ACME the
/// first check is at once, and a certificate is ordered when none is stored or it is due. A
/// failure keeps the certificate in use and is logged.
pub fn spawn_reload(
    config: Config,
    resolver: Arc<Resolver>,
    challenges: crate::acme::Challenges,
    now: impl Fn() -> i64 + Send + 'static,
) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(RELOAD_EVERY);
        if !matches!(config.source, Source::Acme(_)) {
            tick.tick().await;
        }
        loop {
            tick.tick().await;
            if let Source::Acme(setup) = &config.source {
                let due = crate::acme::stored(setup)
                    .map_or(Ok(true), |s| {
                        crate::acme::renew_at(&s.chain_pem).map(|at| now() >= at)
                    })
                    .unwrap_or(true);
                if due {
                    match crate::acme::issue(setup, &challenges).await {
                        Ok(_) => tracing::info!(
                            "https certificate for {} issued by the ACME authority",
                            setup.domain
                        ),
                        Err(e) => {
                            tracing::warn!(
                                "https certificate not issued, tried again in an hour: {e}"
                            );
                            continue;
                        }
                    }
                }
            }
            match certified(&config.source, now()) {
                Ok((key, _)) => resolver.set(Arc::new(key)),
                Err(e) => tracing::warn!("https certificate not reloaded, the old one stays: {e}"),
            }
        }
    });
}

fn certified(source: &Source, now: i64) -> Result<(CertifiedKey, Option<String>), String> {
    match source {
        Source::Files { cert, key } => {
            let cert_pem = std::fs::read_to_string(cert)
                .map_err(|e| format!("KYMO_TLS_CERT {}: {e}", cert.display()))?;
            let key_pem = std::fs::read_to_string(key)
                .map_err(|e| format!("KYMO_TLS_KEY {}: {e}", key.display()))?;
            Ok((certified_key(&cert_pem, &key_pem)?, None))
        }
        Source::Local(ca) => {
            let issued = ensure_local(ca, now)?;
            let chain = format!("{}{}", issued.cert_pem, issued.ca_pem);
            Ok((certified_key(&chain, &issued.key_pem)?, Some(issued.ca_pem)))
        }
        Source::Acme(setup) => match crate::acme::stored(setup) {
            Some(issued) => Ok((certified_key(&issued.chain_pem, &issued.key_pem)?, None)),
            // Until the authority answers, a throwaway certificate lets the server start; the
            // reload task replaces it as soon as the real one is issued.
            None => {
                let placeholder =
                    rcgen::generate_simple_self_signed(vec![setup.domain.clone()]).map_err(err)?;
                tracing::warn!(
                    "no ACME certificate for {} yet; serving a temporary one until it is issued",
                    setup.domain
                );
                Ok((
                    certified_key(
                        &placeholder.cert.pem(),
                        &placeholder.signing_key.serialize_pem(),
                    )?,
                    None,
                ))
            }
        },
    }
}

fn certified_key(chain_pem: &str, key_pem: &str) -> Result<CertifiedKey, String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(chain_pem.as_bytes())
        .collect::<Result<_, _>>()
        .map_err(|e| format!("certificate: {e}"))?;
    if chain.is_empty() {
        return Err("the certificate file holds no certificate".into());
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes())
        .map_err(|e| format!("private key: {e}"))?;
    let provider = rustls::crypto::ring::default_provider();
    let signer = provider
        .key_provider
        .load_private_key(key)
        .map_err(|e| format!("private key: {e}"))?;
    let certified = CertifiedKey::new(chain, signer);
    certified
        .keys_match()
        .map_err(|_| "the private key does not belong to the certificate".to_string())?;
    Ok(certified)
}

/// The local authority's files after `ensure_local`.
#[derive(Debug, Clone)]
pub struct LocalIssued {
    pub ca_pem: String,
    pub cert_pem: String,
    pub key_pem: String,
}

const CA_CERT: &str = "ca.crt";
const CA_KEY: &str = "ca.key";
const SERVER_CERT: &str = "server.crt";
const SERVER_KEY: &str = "server.key";
/// What the server certificate was issued for, and until when: `not_after` then the names.
const SERVER_META: &str = "server.meta";

fn at(unix: i64) -> Result<OffsetDateTime, String> {
    OffsetDateTime::from_unix_timestamp(unix).map_err(err)
}

/// Makes the authority on first use, and a server certificate whenever there is none, it nears
/// its end, or the domain or addresses changed. Keys are written owner-only.
pub fn ensure_local(ca: &LocalCa, now: i64) -> Result<LocalIssued, String> {
    std::fs::create_dir_all(&ca.dir).map_err(|e| format!("{}: {e}", ca.dir.display()))?;
    restrict_dir(&ca.dir);
    let read = |name: &str| std::fs::read_to_string(ca.dir.join(name)).ok();
    let (ca_pem, ca_key) = match (read(CA_CERT), read(CA_KEY)) {
        (Some(c), Some(k)) => (c, k),
        _ => {
            let (c, k) = new_authority(&ca.domain, now)?;
            write_private(&ca.dir.join(CA_KEY), &k)?;
            write_public(&ca.dir.join(CA_CERT), &c)?;
            tracing::info!(
                "made a local certificate authority in {}; players install {} once",
                ca.dir.display(),
                CA_CERT
            );
            (c, k)
        }
    };
    let names = wanted_names(ca);
    let fresh = read(SERVER_META).and_then(|meta| {
        let (not_after, issued_for) = meta.split_once('\n')?;
        let not_after: i64 = not_after.trim().parse().ok()?;
        (issued_for.trim() == names.join(",") && not_after - now > RENEW_DAYS * 86_400)
            .then_some(())
    });
    if let (Some(()), Some(cert_pem), Some(key_pem)) = (fresh, read(SERVER_CERT), read(SERVER_KEY))
    {
        return Ok(LocalIssued {
            ca_pem,
            cert_pem,
            key_pem,
        });
    }
    let (cert_pem, key_pem, not_after) = issue_server(&ca_pem, &ca_key, ca, now)?;
    write_private(&ca.dir.join(SERVER_KEY), &key_pem)?;
    write_public(&ca.dir.join(SERVER_CERT), &cert_pem)?;
    write_public(
        &ca.dir.join(SERVER_META),
        &format!("{not_after}\n{}\n", names.join(",")),
    )?;
    tracing::info!(
        "issued the https certificate for {} until {}",
        names.join(", "),
        not_after
    );
    Ok(LocalIssued {
        ca_pem,
        cert_pem,
        key_pem,
    })
}

/// The domain, every name under it, and the addresses.
fn wanted_names(ca: &LocalCa) -> Vec<String> {
    let mut names = vec![ca.domain.clone(), format!("*.{}", ca.domain)];
    names.extend(ca.ips.iter().map(IpAddr::to_string));
    names
}

fn new_authority(domain: &str, now: i64) -> Result<(String, String), String> {
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(err)?;
    let mut params = CertificateParams::new(Vec::<String>::new()).map_err(err)?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, format!("Kymo local CA ({domain})"));
    params.distinguished_name = dn;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    // The authority may only vouch for the event's own domain, so a leaked key cannot be used
    // to impersonate any other site to the players who installed it.
    params.name_constraints = Some(rcgen::NameConstraints {
        permitted_subtrees: vec![rcgen::GeneralSubtree::DnsName(domain.to_owned())],
        excluded_subtrees: Vec::new(),
    });
    params.not_before = at(now)? - time::Duration::days(1);
    params.not_after = at(now)? + time::Duration::days(CA_DAYS);
    let cert = params.self_signed(&key).map_err(err)?;
    Ok((cert.pem(), key.serialize_pem()))
}

fn issue_server(
    ca_pem: &str,
    ca_key: &str,
    ca: &LocalCa,
    now: i64,
) -> Result<(String, String, i64), String> {
    let issuer_key = KeyPair::from_pem(ca_key).map_err(|e| format!("{CA_KEY}: {e}"))?;
    let issuer =
        Issuer::from_ca_cert_pem(ca_pem, issuer_key).map_err(|e| format!("{CA_CERT}: {e}"))?;
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(err)?;
    let mut params =
        CertificateParams::new(vec![ca.domain.clone(), format!("*.{}", ca.domain)]).map_err(err)?;
    params
        .subject_alt_names
        .extend(ca.ips.iter().map(|ip| SanType::IpAddress(*ip)));
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, ca.domain.clone());
    params.distinguished_name = dn;
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let not_after = now + LEAF_DAYS * 86_400;
    params.not_before = at(now)? - time::Duration::days(1);
    params.not_after = at(not_after)?;
    let cert = params.signed_by(&key, &issuer).map_err(err)?;
    Ok((cert.pem(), key.serialize_pem(), not_after))
}

fn write_public(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn write_private(path: &Path, text: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        crate::db::owner_only(path);
        Ok(())
    }
    #[cfg(not(unix))]
    write_public(path, text)
}

fn restrict_dir(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// A TCP listener that hands out connections once their TLS handshake is done. Handshakes run
/// in their own tasks, so a slow or silent client never holds up the others.
pub struct TlsListener {
    local: SocketAddr,
    ready: tokio::sync::mpsc::Receiver<(
        tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
        SocketAddr,
    )>,
}

impl TlsListener {
    pub fn new(
        listener: tokio::net::TcpListener,
        acceptor: tokio_rustls::TlsAcceptor,
    ) -> std::io::Result<Self> {
        let local = listener.local_addr()?;
        let (send, ready) = tokio::sync::mpsc::channel(64);
        let slots = Arc::new(tokio::sync::Semaphore::new(MAX_HANDSHAKES));
        tokio::spawn(async move {
            loop {
                let Ok(slot) = Arc::clone(&slots).acquire_owned().await else {
                    return;
                };
                let (stream, peer) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(e) => {
                        tracing::debug!("accept: {e}");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                if send.is_closed() {
                    return;
                }
                let acceptor = acceptor.clone();
                let send = send.clone();
                tokio::spawn(async move {
                    let _slot = slot;
                    // A failed or stalled handshake is not a client of ours: drop it quietly.
                    if let Ok(Ok(secured)) =
                        tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await
                    {
                        let _ = send.send((secured, peer)).await;
                    }
                });
            }
        });
        Ok(Self { local, ready })
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(pair) => pair,
            // The accept loop only ends when this listener is dropped.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.local)
    }
}

/// The plain HTTP side: `/ca.crt` (local mode), pending ACME challenge answers and `/health`
/// answer here; everything else is a permanent redirect to the same path over HTTPS.
pub fn redirect_router(
    https_port: u16,
    domain: Option<String>,
    ca_pem: Option<String>,
    challenges: crate::acme::Challenges,
) -> axum::Router {
    use axum::http::{HeaderMap, StatusCode, Uri, header};
    use axum::response::{IntoResponse, Response};
    let ca = ca_pem.map(Arc::<str>::from);
    axum::Router::new()
        .route(
            "/ca.crt",
            axum::routing::get(move || {
                let ca = ca.clone();
                async move { ca_response(ca.as_deref()) }
            }),
        )
        .route(
            "/.well-known/acme-challenge/{token}",
            axum::routing::get(
                move |axum::extract::Path(token): axum::extract::Path<String>| {
                    let challenges = challenges.clone();
                    async move {
                        match crate::acme::challenge_answer(&challenges, &token) {
                            Some(answer) => {
                                ([(header::CONTENT_TYPE, "application/octet-stream")], answer)
                                    .into_response()
                            }
                            None => StatusCode::NOT_FOUND.into_response(),
                        }
                    }
                },
            ),
        )
        .route("/health", axum::routing::get(|| async { "ok" }))
        .fallback(move |headers: HeaderMap, uri: Uri| {
            let domain = domain.clone();
            async move {
                let host = domain.or_else(|| {
                    headers
                        .get(header::HOST)
                        .and_then(|h| h.to_str().ok())
                        .map(|h| host_without_port(h).to_owned())
                });
                let Some(host) = host.filter(|h| valid_host(h)) else {
                    return StatusCode::BAD_REQUEST.into_response();
                };
                let port = if https_port == 443 {
                    String::new()
                } else {
                    format!(":{https_port}")
                };
                let path = uri.path_and_query().map_or("/", |p| p.as_str());
                let mut response: Response = StatusCode::PERMANENT_REDIRECT.into_response();
                if let Ok(location) = format!("https://{host}{port}{path}").parse() {
                    response.headers_mut().insert(header::LOCATION, location);
                }
                response
            }
        })
}

/// The local authority's certificate, for players to install; 404 when there is none.
pub fn ca_response(ca_pem: Option<&str>) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    match ca_pem {
        Some(pem) => (
            [
                (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"kymo-ca.crt\"",
                ),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            pem.to_owned(),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn host_without_port(host: &str) -> &str {
    if host.starts_with('[') {
        return host
            .split_once(']')
            .map_or(host, |(h, _)| &host[..=h.len()]);
    }
    host.split(':').next().unwrap_or(host)
}

/// A Host header fit to put in a Location: a name or an address, nothing that could change the
/// URL's meaning.
fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'[' | b']' | b':'))
}

/// The SHA-256 fingerprint of a PEM certificate, for players to compare with what the
/// organizers announce before they trust it.
pub fn fingerprint(pem: &str) -> Option<String> {
    use sha2::Digest as _;
    let der = CertificateDer::from_pem_slice(pem.as_bytes()).ok()?;
    let digest = sha2::Sha256::digest(der.as_ref());
    Some(
        digest
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn off_unless_asked_and_every_mode_says_what_it_misses() {
        assert_eq!(config_from(env(&[])).unwrap(), None);
        assert!(config_from(env(&[("KYMO_HTTP_REDIRECT_ADDR", "0.0.0.0:80")])).is_err());
        assert!(
            config_from(env(&[("KYMO_TLS", "files")]))
                .unwrap_err()
                .contains("KYMO_TLS_CERT")
        );
        assert!(
            config_from(env(&[("KYMO_TLS", "local")]))
                .unwrap_err()
                .contains("KYMO_DOMAIN")
        );
        assert!(config_from(env(&[("KYMO_TLS", "acme")])).is_err());
        assert!(
            config_from(env(&[
                ("KYMO_TLS", "local"),
                ("KYMO_DOMAIN", "bad_name.lan")
            ]))
            .is_err()
        );
        assert!(
            config_from(env(&[
                ("KYMO_TLS", "local"),
                ("KYMO_DOMAIN", "ctf.lan"),
                ("KYMO_TLS_IPS", "nope")
            ]))
            .is_err()
        );
        let local = config_from(env(&[
            ("KYMO_TLS", "local"),
            ("KYMO_DOMAIN", "CTF.lan."),
            ("KYMO_TLS_IPS", "10.0.0.5, fd00::5"),
        ]))
        .unwrap()
        .unwrap();
        assert!(
            !local.hsts,
            "no HSTS before players installed the authority"
        );
        match local.source {
            Source::Local(ca) => {
                assert_eq!(ca.domain, "ctf.lan");
                assert_eq!(ca.ips.len(), 2);
            }
            other => panic!("{other:?}"),
        }
        let files = config_from(env(&[
            ("KYMO_TLS", "files"),
            ("KYMO_TLS_CERT", "a.pem"),
            ("KYMO_TLS_KEY", "b.pem"),
        ]))
        .unwrap()
        .unwrap();
        assert!(files.hsts);
    }

    #[test]
    fn a_local_authority_is_made_once_and_its_certificate_renewed_when_due() {
        let dir = tempfile::tempdir().unwrap();
        let ca = LocalCa {
            dir: dir.path().join("tls"),
            domain: "ctf.lan".into(),
            ips: vec!["10.0.0.5".parse().unwrap()],
        };
        let now = 1_800_000_000;
        let first = ensure_local(&ca, now).unwrap();
        certified_key(
            &format!("{}{}", first.cert_pem, first.ca_pem),
            &first.key_pem,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(ca.dir.join(CA_KEY))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Same names, well within its life: nothing changes.
        let again = ensure_local(&ca, now + 86_400).unwrap();
        assert_eq!(again.cert_pem, first.cert_pem);
        // Near its end: a new certificate from the same authority.
        let late = ensure_local(&ca, now + (LEAF_DAYS - 10) * 86_400).unwrap();
        assert_ne!(late.cert_pem, first.cert_pem);
        assert_eq!(late.ca_pem, first.ca_pem);
        // Another domain: issued again at once.
        let moved = LocalCa {
            domain: "event.lan".into(),
            ..ca.clone()
        };
        let other = ensure_local(&moved, now + (LEAF_DAYS - 10) * 86_400).unwrap();
        assert_ne!(other.cert_pem, late.cert_pem);
        assert!(fingerprint(&first.ca_pem).unwrap().len() == 95);
    }

    #[test]
    fn a_key_that_does_not_match_its_certificate_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mk = |d: &str| {
            ensure_local(
                &LocalCa {
                    dir: dir.path().join(d),
                    domain: "ctf.lan".into(),
                    ips: vec![],
                },
                1_800_000_000,
            )
            .unwrap()
        };
        let (a, b) = (mk("a"), mk("b"));
        assert!(certified_key(&a.cert_pem, &b.key_pem).is_err());
        assert!(certified_key("", &a.key_pem).is_err());
    }

    #[test]
    fn redirect_hosts_are_plain_names() {
        assert!(valid_host("ctf.lan"));
        assert!(valid_host("[fd00::5]"));
        assert!(!valid_host("evil.com/x"));
        assert!(!valid_host("a b"));
        assert_eq!(host_without_port("ctf.lan:80"), "ctf.lan");
        assert_eq!(host_without_port("[fd00::5]:80"), "[fd00::5]");
    }

    #[test]
    fn acme_needs_a_public_name_and_the_plain_http_port() {
        let base = [
            ("KYMO_TLS", "acme"),
            ("KYMO_DOMAIN", "CTF.Example.org"),
            ("KYMO_HTTP_REDIRECT_ADDR", "0.0.0.0:80"),
        ];
        let config = config_from(env(&base)).unwrap().unwrap();
        assert!(config.hsts);
        match config.source {
            Source::Acme(setup) => {
                assert_eq!(setup.domain, "ctf.example.org");
                assert_eq!(setup.directory, crate::acme::LETS_ENCRYPT);
                assert_eq!(setup.email, None);
            }
            other => panic!("{other:?}"),
        }
        assert!(
            config_from(env(&base[..2]))
                .unwrap_err()
                .contains("KYMO_HTTP_REDIRECT_ADDR")
        );
        let with = |k: &'static str, v: &'static str| {
            let mut all = base.to_vec();
            all.push((k, v));
            config_from(env(&all))
        };
        assert!(with("KYMO_TLS_ACME_EMAIL", "ops@example.org").is_ok());
        assert!(with("KYMO_TLS_ACME_EMAIL", "ops@example.org\nx").is_err());
        assert!(with("KYMO_TLS_ACME_DIRECTORY", "http://acme.test/dir").is_err());
    }
}
