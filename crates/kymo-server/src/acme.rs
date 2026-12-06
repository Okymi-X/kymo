//! Certificates for a public name from an ACME authority (Let's Encrypt by default, RFC 8555).
//!
//! The server proves it holds the name with the HTTP-01 challenge, answered on the plain HTTP
//! port (`KYMO_HTTP_REDIRECT_ADDR`, which must be reachable from the internet on port 80). The
//! account key, the certificate and its key live in `KYMO_TLS_DIR`, keys readable by the owner
//! only. A certificate is renewed when a third of its lifetime is left; a failure keeps the one
//! in use and is tried again an hour later.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use serde::Deserialize;
use serde_json::{Value, json};

/// Let's Encrypt's production directory.
pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

const ACCOUNT_KEY: &str = "acme-account.key";
const CERT: &str = "acme.crt";
const KEY: &str = "acme.key";
const POLL_EVERY: Duration = Duration::from_secs(2);
const POLL_TRIES: u32 = 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Answers to pending HTTP-01 challenges, by token, served at
/// `/.well-known/acme-challenge/{token}`.
pub type Challenges = Arc<Mutex<HashMap<String, String>>>;

/// What to ask for and where to keep it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcmeSetup {
    pub dir: PathBuf,
    pub domain: String,
    /// Where the authority may send expiry notices.
    pub email: Option<String>,
    /// The authority's directory URL.
    pub directory: String,
}

/// A certificate chain and its private key, both PEM.
pub struct Issued {
    pub chain_pem: String,
    pub key_pem: String,
}

/// The certificate already issued, if both files are there.
pub fn stored(setup: &AcmeSetup) -> Option<Issued> {
    let chain_pem = std::fs::read_to_string(setup.dir.join(CERT)).ok()?;
    let key_pem = std::fs::read_to_string(setup.dir.join(KEY)).ok()?;
    Some(Issued { chain_pem, key_pem })
}

/// When to renew the first certificate of `chain_pem`: once a third of its lifetime is left.
pub fn renew_at(chain_pem: &str) -> Result<i64, String> {
    let (_, pem) = x509_parser::pem::parse_x509_pem(chain_pem.as_bytes())
        .map_err(|e| format!("certificate: {e}"))?;
    let cert = pem.parse_x509().map_err(|e| format!("certificate: {e}"))?;
    let validity = cert.validity();
    let (from, to) = (
        validity.not_before.timestamp(),
        validity.not_after.timestamp(),
    );
    Ok(to - (to - from) / 3)
}

/// A token as the authority sends it (base64url); anything else is refused, so it cannot reach
/// a path or a log as free text.
fn valid_token(token: &str) -> bool {
    (16..=256).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The key authorization served for `token`, if one is pending.
pub fn challenge_answer(challenges: &Challenges, token: &str) -> Option<String> {
    if !valid_token(token) {
        return None;
    }
    challenges
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(token)
        .cloned()
}

/// Removes the challenge answers it added when dropped, whatever the outcome.
struct Pending<'a> {
    challenges: &'a Challenges,
    tokens: Vec<String>,
}

impl Pending<'_> {
    fn add(&mut self, token: String, answer: String) {
        self.challenges
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(token.clone(), answer);
        self.tokens.push(token);
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let mut all = self.challenges.lock().unwrap_or_else(|e| e.into_inner());
        for token in &self.tokens {
            all.remove(token);
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Directory {
    new_nonce: String,
    new_account: String,
    new_order: String,
}

#[derive(Deserialize)]
struct Order {
    status: String,
    #[serde(default)]
    authorizations: Vec<String>,
    finalize: String,
    certificate: Option<String>,
}

#[derive(Deserialize)]
struct Authorization {
    status: String,
    #[serde(default)]
    challenges: Vec<Challenge>,
}

#[derive(Deserialize)]
struct Challenge {
    #[serde(rename = "type")]
    kind: String,
    url: String,
    #[serde(default)]
    token: String,
}

/// One conversation with the authority: the account key, its id once known, the last nonce.
struct Client {
    http: reqwest::Client,
    rng: SystemRandom,
    key: EcdsaKeyPair,
    jwk: Value,
    thumbprint: String,
    kid: Option<String>,
    nonce: Option<String>,
    directory: Directory,
}

fn b64(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn net(e: impl std::fmt::Display) -> String {
    format!("acme: {e}")
}

/// The account key, made on first use and kept, so renewals reuse the same account.
fn account_key(setup: &AcmeSetup, rng: &SystemRandom) -> Result<EcdsaKeyPair, String> {
    let path = setup.dir.join(ACCOUNT_KEY);
    let pkcs8 = match std::fs::read_to_string(&path) {
        Ok(text) => URL_SAFE_NO_PAD
            .decode(text.trim())
            .map_err(|_| format!("{} is damaged", path.display()))?,
        Err(_) => {
            let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, rng)
                .map_err(|_| "acme: cannot make an account key".to_owned())?;
            crate::tls::write_private(&path, &b64(doc.as_ref()))?;
            doc.as_ref().to_vec()
        }
    };
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, rng)
        .map_err(|_| format!("{} is not an account key", path.display()))
}

/// The public key as a JWK, and its RFC 7638 thumbprint (members in this exact order).
fn jwk_of(key: &EcdsaKeyPair) -> (Value, String) {
    let point = key.public_key().as_ref();
    let (x, y) = (b64(&point[1..33]), b64(&point[33..65]));
    let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
    let digest = ring::digest::digest(&ring::digest::SHA256, canonical.as_bytes());
    (
        json!({"crv": "P-256", "kty": "EC", "x": x, "y": y}),
        b64(digest.as_ref()),
    )
}

impl Client {
    async fn connect(setup: &AcmeSetup) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .user_agent(concat!("kymo/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(net)?;
        let directory = http
            .get(&setup.directory)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(net)?
            .json::<Directory>()
            .await
            .map_err(net)?;
        let rng = SystemRandom::new();
        let key = account_key(setup, &rng)?;
        let (jwk, thumbprint) = jwk_of(&key);
        Ok(Self {
            http,
            rng,
            key,
            jwk,
            thumbprint,
            kid: None,
            nonce: None,
            directory,
        })
    }

    async fn fresh_nonce(&mut self) -> Result<String, String> {
        if let Some(n) = self.nonce.take() {
            return Ok(n);
        }
        let res = self
            .http
            .head(&self.directory.new_nonce)
            .send()
            .await
            .map_err(net)?;
        nonce_of(&res).ok_or_else(|| "acme: the authority sent no nonce".into())
    }

    /// A signed POST; `None` is POST-as-GET. A stale nonce is retried once.
    async fn post(
        &mut self,
        url: &str,
        payload: Option<&Value>,
    ) -> Result<reqwest::Response, String> {
        for attempt in 0..2 {
            let nonce = self.fresh_nonce().await?;
            let mut protected = json!({"alg": "ES256", "nonce": nonce, "url": url});
            match &self.kid {
                Some(kid) => protected["kid"] = json!(kid),
                None => protected["jwk"] = self.jwk.clone(),
            }
            let protected = b64(protected.to_string());
            let payload = payload.map_or_else(String::new, |p| b64(p.to_string()));
            let signature = self
                .key
                .sign(&self.rng, format!("{protected}.{payload}").as_bytes())
                .map_err(|_| "acme: signing failed".to_owned())?;
            let body = json!({"protected": protected, "payload": payload, "signature": b64(signature.as_ref())});
            let res = self
                .http
                .post(url)
                .header("content-type", "application/jose+json")
                .body(body.to_string())
                .send()
                .await
                .map_err(net)?;
            self.nonce = nonce_of(&res);
            if res.status().is_success() {
                return Ok(res);
            }
            let status = res.status();
            let problem: Value = res.json().await.unwrap_or(Value::Null);
            let kind = problem["type"].as_str().unwrap_or_default();
            if attempt == 0 && kind.ends_with(":badNonce") {
                continue;
            }
            return Err(format!(
                "acme: {url} answered {status}: {}",
                problem["detail"].as_str().unwrap_or(kind)
            ));
        }
        Err("acme: the authority kept refusing the nonce".into())
    }

    async fn post_json<T: for<'de> Deserialize<'de>>(
        &mut self,
        url: &str,
        payload: Option<&Value>,
    ) -> Result<T, String> {
        self.post(url, payload)
            .await?
            .json::<T>()
            .await
            .map_err(net)
    }

    async fn register(&mut self, email: Option<&str>) -> Result<(), String> {
        let mut payload = json!({"termsOfServiceAgreed": true});
        if let Some(email) = email {
            payload["contact"] = json!([format!("mailto:{email}")]);
        }
        let url = self.directory.new_account.clone();
        let res = self.post(&url, Some(&payload)).await?;
        self.kid = Some(location(&res).ok_or("acme: the account has no location")?);
        Ok(())
    }

    /// Polls `url` (POST-as-GET) until `done` says it is settled.
    async fn poll<T: for<'de> Deserialize<'de>>(
        &mut self,
        url: &str,
        status: impl Fn(&T) -> &str,
    ) -> Result<T, String> {
        for _ in 0..POLL_TRIES {
            let item: T = self.post_json(url, None).await?;
            match status(&item) {
                "pending" | "processing" | "ready" => tokio::time::sleep(POLL_EVERY).await,
                _ => return Ok(item),
            }
        }
        Err(format!("acme: {url} did not settle in time"))
    }
}

fn nonce_of(res: &reqwest::Response) -> Option<String> {
    res.headers()
        .get("replay-nonce")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

fn location(res: &reqwest::Response) -> Option<String> {
    res.headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// Orders a certificate for `setup.domain`, answers its HTTP-01 challenge through
/// `challenges`, and stores the result. The certificate in use is not touched on failure.
pub async fn issue(setup: &AcmeSetup, challenges: &Challenges) -> Result<Issued, String> {
    std::fs::create_dir_all(&setup.dir).map_err(|e| format!("{}: {e}", setup.dir.display()))?;
    let mut client = Client::connect(setup).await?;
    client.register(setup.email.as_deref()).await?;
    let new_order = client.directory.new_order.clone();
    let res = client
        .post(
            &new_order,
            Some(&json!({"identifiers": [{"type": "dns", "value": setup.domain}]})),
        )
        .await?;
    let order_url = location(&res).ok_or("acme: the order has no location")?;
    let order: Order = res.json().await.map_err(net)?;

    let mut pending = Pending {
        challenges,
        tokens: Vec::new(),
    };
    for authz_url in &order.authorizations {
        let authz: Authorization = client.post_json(authz_url, None).await?;
        if authz.status == "valid" {
            continue;
        }
        let challenge = authz
            .challenges
            .iter()
            .find(|c| c.kind == "http-01")
            .ok_or("acme: the authority offers no http-01 challenge")?;
        if !valid_token(&challenge.token) {
            return Err("acme: the challenge token is malformed".into());
        }
        pending.add(
            challenge.token.clone(),
            format!("{}.{}", challenge.token, client.thumbprint),
        );
        client.post(&challenge.url, Some(&json!({}))).await?;
        let done: Authorization = client
            .poll(authz_url, |a: &Authorization| &a.status)
            .await?;
        if done.status != "valid" {
            return Err(format!(
                "acme: {} was not validated ({}); is port 80 of this name reaching KYMO_HTTP_REDIRECT_ADDR?",
                setup.domain, done.status
            ));
        }
    }
    drop(pending);

    let key = rcgen::KeyPair::generate().map_err(net)?;
    let csr = rcgen::CertificateParams::new(vec![setup.domain.clone()])
        .and_then(|p| p.serialize_request(&key))
        .map_err(net)?;
    client
        .post(&order.finalize, Some(&json!({"csr": b64(csr.der())})))
        .await?;
    let order: Order = client.poll(&order_url, |o: &Order| &o.status).await?;
    let cert_url = match (order.status.as_str(), order.certificate) {
        ("valid", Some(url)) => url,
        (status, _) => return Err(format!("acme: the order ended {status}")),
    };
    let chain_pem = client
        .post(&cert_url, None)
        .await?
        .text()
        .await
        .map_err(net)?;
    renew_at(&chain_pem)?;
    let issued = Issued {
        chain_pem,
        key_pem: key.serialize_pem(),
    };
    crate::tls::write_private(&setup.dir.join(KEY), &issued.key_pem)?;
    std::fs::write(setup.dir.join(CERT), &issued.chain_pem)
        .map_err(|e| format!("{}: {e}", setup.dir.join(CERT).display()))?;
    Ok(issued)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumbprint_is_over_the_canonical_jwk() {
        let rng = SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, doc.as_ref(), &rng).unwrap();
        let (jwk, thumb) = jwk_of(&key);
        let canonical = format!(
            r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
            jwk["x"].as_str().unwrap(),
            jwk["y"].as_str().unwrap()
        );
        let want = b64(ring::digest::digest(
            &ring::digest::SHA256,
            canonical.as_bytes(),
        ));
        assert_eq!(thumb, want);
        assert_eq!(thumb.len(), 43);
    }

    #[test]
    fn challenge_answers_are_served_only_for_well_formed_pending_tokens() {
        let challenges = Challenges::default();
        {
            let mut pending = Pending {
                challenges: &challenges,
                tokens: Vec::new(),
            };
            pending.add(
                "tok_ABCDEFGHIJKLMNOP".into(),
                "tok_ABCDEFGHIJKLMNOP.thumb".into(),
            );
            assert_eq!(
                challenge_answer(&challenges, "tok_ABCDEFGHIJKLMNOP").as_deref(),
                Some("tok_ABCDEFGHIJKLMNOP.thumb")
            );
            assert_eq!(challenge_answer(&challenges, "../../etc/passwd"), None);
        }
        assert_eq!(
            challenge_answer(&challenges, "tok_ABCDEFGHIJKLMNOP"),
            None,
            "answers go away with the order"
        );
    }

    #[test]
    fn renewal_is_due_with_a_third_of_the_lifetime_left() {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::new(vec!["ctf.example.org".into()]).unwrap();
        params.not_before = time::OffsetDateTime::from_unix_timestamp(0).unwrap();
        params.not_after = time::OffsetDateTime::from_unix_timestamp(90 * 86_400).unwrap();
        let pem = params.self_signed(&key).unwrap().pem();
        assert_eq!(renew_at(&pem).unwrap(), 60 * 86_400);
        assert!(renew_at("not a certificate").is_err());
    }
}
