use std::collections::{HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::clock::{self, Clock};
use crate::error::ApiError;
use crate::labs::LabRegistry;
use crate::monitor::Monitor;
use crate::ops::{BackupConfig, Ops};
use crate::permissions::PermissionCache;
use crate::vpn::VpnSetup;
use kymo_core::{Permission, PermissionMatrix, Role};
use kymo_instances::{InstanceRuntime, Policy, ResourceCaps};
use kymo_jeopardy::{RateDenied, RateRule, RateState};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use sqlx::SqlitePool;
use tokio::sync::broadcast;

const FAILURE_WINDOW: Duration = Duration::from_secs(60);
/// Failed sign ins one browser (or one address that sends no device id) may make a minute.
const MAX_FAILURES: usize = 5;
/// Failed sign ins one address may make a minute across all its browsers: a venue behind one
/// NAT has room for many typos, a script that invents device ids still meets a limit.
const MAX_SHARED_FAILURES: usize = 50;
const MAX_TRACKED_CLIENTS: usize = 10_000;
/// Failed sign ins one account may take, from anywhere, before it is guarded.
const MAX_ACCOUNT_FAILURES: usize = 20;
const ACCOUNT_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Browsers remembered per account as having signed in to it.
const MAX_KNOWN_DEVICES: usize = 16;
const MAX_TRACKED_PARTICIPANTS: usize = 100_000;

type RateKey = (i64, i64);

/// A failed sign in counter: one browser on an address (`Some(device)`), a caller with no
/// device id (`None`), or the whole address (`Shared`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum FailureKey {
    Own(IpAddr, Option<String>),
    Shared(IpAddr),
}

fn failure_keys(client: &crate::auth::LoginClient) -> (FailureKey, FailureKey) {
    (
        FailureKey::Own(client.ip, client.device.clone()),
        FailureKey::Shared(client.ip),
    )
}

/// Failed sign ins on one account and the browsers that have signed in to it. While an account
/// is guarded (too many failures from anywhere), only those browsers may try it: a guesser
/// spreading attempts over many addresses is stopped, and the owner is not locked out.
#[derive(Default)]
struct AccountGuard {
    failures: VecDeque<Instant>,
    known: HashSet<String>,
}

/// The account key: usernames compare without case; the empty name is the organizer password.
fn account_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The container platform and the rules around it. Absent when instances are not enabled.
#[derive(Clone)]
pub struct InstanceSetup {
    pub runtime: Arc<dyn InstanceRuntime>,
    pub policy: Policy,
    pub caps: ResourceCaps,
    /// Host name players are told to connect to.
    pub public_host: String,
    /// Seconds an expired instance may linger before the reaper stops it.
    pub reap_grace_secs: i64,
}

/// Answers kept for anonymous visitors of public views.
pub type PublicCache = Mutex<HashMap<String, (i64, bytes::Bytes, String)>>;

/// Scoreboard snapshots by event slug, shared by the requests that read them (see
/// `Board::cached`), with the generation of `notify` they were built at.
/// When a board was built, the `notify` generation it was built at, and the board.
pub type BoardEntry = (std::time::Instant, u64, Arc<crate::jeopardy_store::Board>);

#[derive(Default)]
pub struct BoardCache {
    pub entries: Mutex<HashMap<String, BoardEntry>>,
    pub generation: std::sync::atomic::AtomicU64,
}

/// What the pages need to know when this server serves HTTPS itself.
#[derive(Debug, Clone, Default)]
pub struct Https {
    /// Send Strict-Transport-Security.
    pub hsts: bool,
    /// The local certificate authority, offered at `/ca.crt`.
    pub ca_pem: Option<String>,
}

/// Per lab host: when it was asked and who was connected.
pub type ConnectedCache = Mutex<HashMap<i64, (i64, Vec<String>)>>;

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub events: broadcast::Sender<String>,
    /// Serializes read-modify-write cycles on a bracket.
    pub write_lock: Arc<tokio::sync::Mutex<()>>,
    admin_hash: Arc<String>,
    clock: Clock,
    failures: Arc<Mutex<HashMap<FailureKey, VecDeque<Instant>>>>,
    accounts: Arc<Mutex<HashMap<String, AccountGuard>>>,
    /// Flag submission limiter per (event, scoring participant). Lost on restart, which only
    /// ever makes it more lenient for a moment.
    rates: Arc<Mutex<HashMap<RateKey, RateState>>>,
    instances: Option<InstanceSetup>,
    monitor: Arc<Monitor>,
    trust_proxy: bool,
    ops: Arc<Ops>,
    backups: Option<BackupConfig>,
    vpn: Option<VpnSetup>,
    labs: Arc<LabRegistry>,
    permissions: Arc<PermissionCache>,
    /// Who was connected to each gateway when it was last asked (host, when, common names), so
    /// many browsers polling cost a lab host one question every few seconds.
    connected: Arc<ConnectedCache>,
    /// The last answer to an anonymous visitor of a public view, by request: when, body, type.
    public_cache: Arc<PublicCache>,
    /// Scoreboards built for read-only views, cleared by `notify`.
    boards: Arc<BoardCache>,
    /// Set when this server speaks HTTPS itself (`crate::tls`).
    https: Option<Arc<Https>>,
    /// Coding runs in progress, one per participant and challenge (see `code::RunGuard`).
    code_runs: crate::code::Runs,
    /// Live delivery of notices (see `crate::notify`).
    notices: Arc<crate::notify::Hub>,
}

impl AppState {
    pub fn new(
        pool: SqlitePool,
        admin_password: &str,
    ) -> Result<Self, argon2::password_hash::Error> {
        let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>())?;
        let hash = Argon2::default().hash_password(admin_password.as_bytes(), &salt)?;
        Ok(Self {
            pool,
            events: broadcast::channel(64).0,
            write_lock: Arc::default(),
            admin_hash: Arc::new(hash.to_string()),
            clock: clock::system(),
            failures: Arc::default(),
            accounts: Arc::default(),
            code_runs: Arc::default(),
            rates: Arc::default(),
            instances: None,
            monitor: Arc::default(),
            trust_proxy: false,
            ops: Arc::default(),
            backups: None,
            vpn: None,
            labs: Arc::default(),
            permissions: Arc::default(),
            connected: Arc::default(),
            public_cache: Arc::default(),
            boards: Arc::default(),
            https: None,
            notices: Arc::default(),
        })
    }

    /// Replaces the time source, so tests can fix or move the server's notion of now.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn with_instances(mut self, setup: InstanceSetup) -> Self {
        self.instances = Some(setup);
        self
    }

    /// Believe the last `X-Forwarded-For` entry. Only enable behind a reverse proxy that
    /// sets it, otherwise any client could pick its own address.
    pub fn with_trusted_proxy(mut self, trust: bool) -> Self {
        self.trust_proxy = trust;
        self
    }

    pub fn trusts_proxy(&self) -> bool {
        self.trust_proxy
    }

    pub fn with_vpn(mut self, setup: VpnSetup) -> Self {
        self.vpn = Some(setup);
        self
    }

    pub fn public_cache(&self) -> &PublicCache {
        &self.public_cache
    }

    pub fn with_https(mut self, https: Https) -> Self {
        self.https = Some(Arc::new(https));
        self
    }

    pub fn https(&self) -> Option<&Https> {
        self.https.as_deref()
    }

    pub fn board_cache(&self) -> &BoardCache {
        &self.boards
    }

    pub fn connected_cache(&self) -> &ConnectedCache {
        &self.connected
    }

    pub fn vpn_setup(&self) -> Option<&VpnSetup> {
        self.vpn.as_ref()
    }

    pub fn with_backups(mut self, config: BackupConfig) -> Self {
        self.backups = Some(config);
        self
    }

    pub fn backup_config(&self) -> Option<&BackupConfig> {
        self.backups.as_ref()
    }

    pub fn ops(&self) -> &Ops {
        &self.ops
    }

    pub fn monitor(&self) -> &Monitor {
        &self.monitor
    }

    /// Connections to lab hosts, built from their database rows.
    pub fn labs(&self) -> &LabRegistry {
        &self.labs
    }

    pub fn notices(&self) -> &crate::notify::Hub {
        &self.notices
    }

    pub fn code_runs(&self) -> &crate::code::Runs {
        &self.code_runs
    }

    pub fn instance_setup(&self) -> Option<&InstanceSetup> {
        self.instances.as_ref()
    }

    /// Whether the role holds the permission under the organizer's configuration. Every
    /// permission decision goes through here, so no route can bypass the configured matrix.
    pub async fn can(&self, role: Role, permission: Permission) -> Result<bool, ApiError> {
        Ok(self.permission_matrix().await?.can(role, permission))
    }

    pub async fn permission_matrix(&self) -> Result<PermissionMatrix, ApiError> {
        self.permissions.matrix(&self.pool).await
    }

    pub async fn set_permission_matrix(&self, matrix: PermissionMatrix) -> Result<(), ApiError> {
        self.permissions.set(&self.pool, matrix).await
    }

    /// Current unix time in seconds from the configured clock.
    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    /// A valid hash nobody knows the password for, used to spend the same time on unknown
    /// usernames as on wrong passwords.
    pub fn decoy_hash(&self) -> String {
        self.admin_hash.as_str().to_owned()
    }

    /// Argon2 is deliberately slow, so it runs off the async workers.
    pub async fn verify_password(&self, candidate: String) -> bool {
        let hash = Arc::clone(&self.admin_hash);
        tokio::task::spawn_blocking(move || {
            PasswordHash::new(&hash)
                .map(|parsed| {
                    Argon2::default()
                        .verify_password(candidate.as_bytes(), &parsed)
                        .is_ok()
                })
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false)
    }

    /// True while this caller may not try to sign in to `account` (a username, or empty for the
    /// organizer password): too many recent failures from their own browser, from their whole
    /// address, or on the account from anywhere unless this browser signed in to it before.
    pub fn login_blocked(&self, client: &crate::auth::LoginClient, account: &str) -> bool {
        self.client_blocked(client) || self.account_guarded(client, account)
    }

    fn client_blocked(&self, client: &crate::auth::LoginClient) -> bool {
        let mut all = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        let mut recent = |key: &FailureKey| -> usize {
            let Some(failures) = all.get_mut(key) else {
                return 0;
            };
            prune(failures, FAILURE_WINDOW);
            let n = failures.len();
            if n == 0 {
                all.remove(key);
            }
            n
        };
        let (own, shared) = failure_keys(client);
        recent(&own) >= MAX_FAILURES || recent(&shared) >= MAX_SHARED_FAILURES
    }

    fn account_guarded(&self, client: &crate::auth::LoginClient, account: &str) -> bool {
        let mut all = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        let Some(guard) = all.get_mut(&account_key(account)) else {
            return false;
        };
        prune(&mut guard.failures, ACCOUNT_WINDOW);
        guard.failures.len() >= MAX_ACCOUNT_FAILURES
            && !client
                .device
                .as_ref()
                .is_some_and(|d| guard.known.contains(d))
    }

    /// A success clears only the caller's own count and remembers their browser for the
    /// account: the address's and the account's counts stay, so one good sign in cannot reset
    /// the budget of guesses.
    pub fn record_login(&self, client: &crate::auth::LoginClient, account: &str, success: bool) {
        {
            let mut all = self.failures.lock().unwrap_or_else(|e| e.into_inner());
            let (own, shared) = failure_keys(client);
            if success {
                all.remove(&own);
            } else {
                if all.len() >= MAX_TRACKED_CLIENTS && !all.contains_key(&own) {
                    all.clear();
                }
                all.entry(own).or_default().push_back(Instant::now());
                all.entry(shared).or_default().push_back(Instant::now());
            }
        }
        let mut all = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        let key = account_key(account);
        if all.len() >= MAX_TRACKED_CLIENTS && !all.contains_key(&key) {
            // Keep guards that are in force; forget idle ones.
            all.retain(|_, g| {
                prune(&mut g.failures, ACCOUNT_WINDOW);
                !g.failures.is_empty()
            });
            if all.len() >= MAX_TRACKED_CLIENTS {
                return;
            }
        }
        let guard = all.entry(key).or_default();
        if success {
            if let Some(device) = &client.device
                && (guard.known.len() < MAX_KNOWN_DEVICES || guard.known.contains(device))
            {
                guard.known.insert(device.clone());
            }
        } else {
            guard.failures.push_back(Instant::now());
            if guard.failures.len() > MAX_ACCOUNT_FAILURES * 4 {
                guard.failures.pop_front();
            }
        }
    }

    /// Records a counted flag attempt for the participant or says how long to wait.
    pub fn rate_check(
        &self,
        event_id: i64,
        participant_id: i64,
        rule: &RateRule,
    ) -> Result<(), RateDenied> {
        let now = self.now();
        let mut all = self.rates.lock().unwrap_or_else(|e| e.into_inner());
        let key = (event_id, participant_id);
        if all.len() >= MAX_TRACKED_PARTICIPANTS && !all.contains_key(&key) {
            all.clear();
        }
        all.entry(key).or_default().check_and_record(rule, now)
    }

    pub fn notify(&self, slug: &str) {
        // The answers kept for anonymous visitors are older than this change. Without this a
        // stage screen is told to refetch and is handed the same stale body again.
        self.public_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.boards
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.boards
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        let _ = self.events.send(slug.to_owned());
    }
}

/// Drops entries older than `window` from the front.
fn prune(failures: &mut VecDeque<Instant>, window: Duration) {
    while failures.front().is_some_and(|at| at.elapsed() > window) {
        failures.pop_front();
    }
}
