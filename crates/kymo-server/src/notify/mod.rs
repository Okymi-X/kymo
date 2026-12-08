//! Notices to players and staff: the one producer.
//!
//! Every notice goes through [`notify`]. It resolves the recipients, writes one `notice` row per
//! recipient when the notice persists, and pushes it live to that recipient's open streams
//! (`GET /me/notices/stream`). Nothing else writes the table or builds notice text; the words
//! come from [`texts`], keyed by kind.
//!
//! ```ignore
//! use crate::notify::{self, NoticeSpec, Recipients, Severity};
//! notify::notify(
//!     &state,
//!     Recipients::Scorer(scorer),
//!     NoticeSpec::new("lab_host_warning", Severity::Warning)
//!         .event(event_id)
//!         .data(json!({ "host": name, "percent": 91 }))
//!         .dedupe(format!("lab_host_load:{host_id}")),
//! )
//! .await;
//! ```
//!
//! [`notify`] never fails its caller: an error is logged and the action that caused the notice
//! goes on. Use [`deliver`] where the outcome matters (tests).
//!
//! Ids: a stored notice's id is its row id (positive) and is the SSE `id:` of its message, so a
//! reconnect with `Last-Event-ID` replays what was missed. A notice that is only pushed live is
//! never stored; it gets a negative id from an in-memory counter (-1, -2, ...), which can never
//! collide with a row and is never replayed.
//!
//! Dedupe: a notice with a `dedupe_key` replaces the recipient's unread notice with the same key.
//! The old row is removed and a new one written with `count` in its data bumped (by the new
//! notice's own `count`, default 1, when the kind is the same) and a fresh `created_at`. It gets
//! a new id on purpose, so streams, `?since=` polling and the toast replay guard all see it.

pub mod hooks;
mod texts;

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use kymo_core::{Permission, Role};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{FromRow, SqlitePool};
use tokio::sync::broadcast;

pub use texts::{Lang, Rendered, TEXTS};

use crate::jeopardy_store::Scorer;
use crate::state::AppState;

/// Notices older than this are removed by the maintenance task.
pub const RETENTION_SECS: i64 = 30 * 24 * 3600;
/// Most notices one inbox page returns.
pub const MAX_PAGE: i64 = 100;
/// Most notices replayed to a stream that reconnects.
const MAX_REPLAY: i64 = 200;
/// A player is told about being rate limited at most once in this many seconds.
const RATE_NOTICE_COOLDOWN_SECS: i64 = 30;
const MAX_TRACKED_RATE: usize = 10_000;
/// A player who keeps pressing something their role may not do is told once a minute.
const BLOCKED_NOTICE_COOLDOWN_SECS: i64 = 60;
/// The organizers hear about a lab host missing a tag once every ten minutes.
const HOST_TAG_NOTICE_COOLDOWN_SECS: i64 = 600;
/// A lab host that keeps refusing starts is reported to the organizers once every five minutes.
const HOST_REFUSAL_COOLDOWN_SECS: i64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Success => "success",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Option<Severity> {
        match raw {
            "info" => Some(Severity::Info),
            "success" => Some(Severity::Success),
            "warning" => Some(Severity::Warning),
            "error" => Some(Severity::Error),
            _ => None,
        }
    }
}

/// Who receives a notice. Every variant resolves to a set of user ids; a team always fans out to
/// each of its members.
#[derive(Debug, Clone)]
pub enum Recipients {
    User(i64),
    Users(Vec<i64>),
    /// The scoring participant of an event: the player, or every member of the team.
    Scorer(Scorer),
    /// Every member of a player team.
    Team(i64),
    /// Every registered participant of an event, each team fanned out to its members.
    Event(i64),
    /// Every account whose role holds the permission under the configured matrix.
    Permission(Permission),
    /// Every account that is not banned: a message from the organizers to the whole platform.
    Everyone,
    /// The inner set without one user, for example a team without the member who just joined.
    Except(Box<Recipients>, i64),
}

impl Recipients {
    pub fn except(self, user_id: i64) -> Recipients {
        Recipients::Except(Box::new(self), user_id)
    }
}

/// What to say. Build it with [`NoticeSpec::new`] and the chained setters. A notice persists by
/// default; `.persist(false)` makes it a toast that is never stored.
#[derive(Debug, Clone)]
pub struct NoticeSpec {
    pub kind: &'static str,
    pub severity: Severity,
    pub event_id: Option<i64>,
    pub link: Option<String>,
    pub data: Map<String, Value>,
    pub dedupe_key: Option<String>,
    pub persist: bool,
    pub expires_at: Option<i64>,
}

impl NoticeSpec {
    pub fn new(kind: &'static str, severity: Severity) -> Self {
        Self {
            kind,
            severity,
            event_id: None,
            link: None,
            data: Map::new(),
            dedupe_key: None,
            persist: true,
            expires_at: None,
        }
    }

    pub fn event(mut self, event_id: i64) -> Self {
        self.event_id = Some(event_id);
        self
    }

    /// A path on this site (`/e/ctf`), never another origin. Anything else is dropped.
    pub fn link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());
        self
    }

    /// Parameters for the text (`{host}`, `{percent}`, `{count}`), merged into what is there.
    /// A value that is not an object is ignored.
    pub fn data(mut self, data: Value) -> Self {
        if let Value::Object(map) = data {
            self.data.extend(map);
        }
        self
    }

    pub fn param(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.data.insert(key.to_owned(), value.into());
        self
    }

    pub fn dedupe(mut self, key: impl Into<String>) -> Self {
        self.dedupe_key = Some(key.into());
        self
    }

    pub fn persist(mut self, persist: bool) -> Self {
        self.persist = persist;
        self
    }

    pub fn expires_at(mut self, at: i64) -> Self {
        self.expires_at = Some(at);
        self
    }

    /// Shows the notice as a banner on every page while it is unread (`data.banner`).
    pub fn banner(mut self) -> Self {
        self.data.insert("banner".into(), Value::Bool(true));
        self
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("unknown notice kind {0}")]
    UnknownKind(String),
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("data: {0}")]
    Json(#[from] serde_json::Error),
    #[error("could not resolve recipients: {0}")]
    Recipients(String),
}

/// A notice as stored, or as pushed when it is live only.
#[derive(Debug, Clone, FromRow)]
pub struct NoticeRow {
    pub id: i64,
    pub user_id: i64,
    pub event_id: Option<i64>,
    pub kind: String,
    pub severity: String,
    pub link: Option<String>,
    pub data: String,
    pub persist: bool,
    pub created_at: i64,
    pub read_at: Option<i64>,
    pub expires_at: Option<i64>,
}

/// A notice as the API returns it, in the reader's language.
#[derive(Debug, Clone, Serialize)]
pub struct NoticeOut {
    pub id: i64,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub body: String,
    /// Label of the action button; empty when there is no link.
    pub action: String,
    pub link: Option<String>,
    pub event_id: Option<i64>,
    pub data: Value,
    pub persist: bool,
    pub created_at: i64,
    pub read_at: Option<i64>,
    pub expires_at: Option<i64>,
    /// The id of the notice this one replaced through dedupe, on live messages only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<i64>,
}

impl NoticeRow {
    pub fn out(&self, lang: Lang) -> NoticeOut {
        let data: Value = serde_json::from_str(&self.data).unwrap_or(Value::Object(Map::new()));
        let words =
            texts::render(&self.kind, lang, &data, self.link.is_some()).unwrap_or(Rendered {
                title: self.kind.clone(),
                body: String::new(),
                action: String::new(),
            });
        NoticeOut {
            id: self.id,
            kind: self.kind.clone(),
            severity: self.severity.clone(),
            title: words.title,
            body: words.body,
            action: words.action,
            link: self.link.clone(),
            event_id: self.event_id,
            data,
            persist: self.persist,
            created_at: self.created_at,
            read_at: self.read_at,
            expires_at: self.expires_at,
            replaces: None,
        }
    }
}

/// One message to the live streams.
#[derive(Debug)]
pub struct Live {
    pub row: NoticeRow,
    pub replaces: Option<i64>,
    /// The notice was taken back (a withdrawn organizer message): open pages drop it.
    pub gone: bool,
}

/// The live side: a broadcast channel every stream subscribes to and filters by user, and the
/// counter of live-only ids. One per `AppState`.
pub struct Hub {
    tx: broadcast::Sender<Arc<Live>>,
    live_seq: AtomicI64,
    rate_told: Mutex<HashMap<i64, i64>>,
    blocked_told: Mutex<HashMap<(i64, &'static str), i64>>,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(256).0,
            live_seq: AtomicI64::new(0),
            rate_told: Mutex::default(),
            blocked_told: Mutex::default(),
        }
    }
}

impl Hub {
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Live>> {
        self.tx.subscribe()
    }

    /// -1, -2, ... : below every row id, so never confused with one.
    fn next_live_id(&self) -> i64 {
        -(self.live_seq.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn push(&self, live: Live) {
        // No receiver means nobody is connected; the stored row is still there.
        let _ = self.tx.send(Arc::new(live));
    }

    /// True when `subject` (a player, or a lab host) may be told about `kind` now, at most once
    /// per `cooldown` seconds, and records it.
    fn may_tell(&self, subject: i64, kind: &'static str, now: i64, cooldown: i64) -> bool {
        let mut told = self.blocked_told.lock().unwrap_or_else(|e| e.into_inner());
        if told
            .get(&(subject, kind))
            .is_some_and(|at| now - at < cooldown)
        {
            return false;
        }
        if told.len() >= MAX_TRACKED_RATE {
            told.clear();
        }
        told.insert((subject, kind), now);
        true
    }

    /// True when the user may be told about a rate limit now, and records it.
    fn may_tell_rate(&self, user_id: i64, now: i64) -> bool {
        let mut told = self.rate_told.lock().unwrap_or_else(|e| e.into_inner());
        if told
            .get(&user_id)
            .is_some_and(|at| now - at < RATE_NOTICE_COOLDOWN_SECS)
        {
            return false;
        }
        if told.len() >= MAX_TRACKED_RATE {
            told.clear();
        }
        told.insert(user_id, now);
        true
    }
}

/// Sends a notice. Never fails the caller: errors are logged.
pub async fn notify(state: &AppState, to: Recipients, spec: NoticeSpec) {
    let kind = spec.kind;
    if let Err(e) = deliver(state, to, spec).await {
        tracing::warn!("notice {kind} not delivered: {e}");
    }
}

/// Sends a notice and returns the ids it got, one per recipient (negative for live only).
pub async fn deliver(
    state: &AppState,
    to: Recipients,
    mut spec: NoticeSpec,
) -> Result<Vec<i64>, NotifyError> {
    if texts::find(spec.kind).is_none() {
        return Err(NotifyError::UnknownKind(spec.kind.to_owned()));
    }
    if spec
        .link
        .as_deref()
        .is_some_and(|l| !l.starts_with('/') || l.starts_with("//") || l.contains('\\'))
    {
        tracing::warn!("notice {} has a link off this site; dropped", spec.kind);
        spec.link = None;
    }
    if spec.dedupe_key.is_some() && !spec.data.contains_key("count") {
        spec.data.insert("count".into(), Value::from(1));
    }
    let users = resolve(state, &to).await?;
    if users.is_empty() {
        return Ok(Vec::new());
    }
    let now = state.now();
    let hub = state.notices();
    if !spec.persist {
        let data = serde_json::to_string(&spec.data)?;
        let mut ids = Vec::with_capacity(users.len());
        for user_id in users {
            let id = hub.next_live_id();
            ids.push(id);
            hub.push(Live {
                row: NoticeRow {
                    id,
                    user_id,
                    event_id: spec.event_id,
                    kind: spec.kind.to_owned(),
                    severity: spec.severity.as_str().to_owned(),
                    link: spec.link.clone(),
                    data: data.clone(),
                    persist: false,
                    created_at: now,
                    read_at: None,
                    expires_at: spec.expires_at,
                },
                replaces: None,
                gone: false,
            });
        }
        return Ok(ids);
    }
    let mut written = Vec::with_capacity(users.len());
    let mut tx = crate::db::begin_write(&state.pool).await?;
    for user_id in users {
        let mut data = spec.data.clone();
        let mut replaces = None;
        if let Some(key) = &spec.dedupe_key {
            let earlier: Option<(i64, String, String)> = sqlx::query_as(
                "SELECT id, kind, data FROM notice WHERE user_id = ? AND dedupe_key = ? AND read_at IS NULL AND dismissed_at IS NULL AND (expires_at IS NULL OR expires_at > ?) ORDER BY id DESC LIMIT 1",
            )
            .bind(user_id)
            .bind(key)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((old_id, old_kind, old_data)) = earlier {
                if old_kind == spec.kind {
                    let before = serde_json::from_str::<Value>(&old_data)
                        .ok()
                        .and_then(|d| d.get("count").and_then(Value::as_i64))
                        .unwrap_or(1);
                    let added = data.get("count").and_then(Value::as_i64).unwrap_or(1);
                    data.insert("count".into(), Value::from(before.saturating_add(added)));
                }
                sqlx::query("DELETE FROM notice WHERE id = ?")
                    .bind(old_id)
                    .execute(&mut *tx)
                    .await?;
                replaces = Some(old_id);
            }
        }
        let data_value = Value::Object(data);
        let words = texts::render(spec.kind, Lang::En, &data_value, spec.link.is_some())
            .ok_or_else(|| NotifyError::UnknownKind(spec.kind.to_owned()))?;
        let data_text = serde_json::to_string(&data_value)?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO notice (user_id, event_id, kind, severity, title, body, link, data, persist, dedupe_key, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?) RETURNING id",
        )
        .bind(user_id)
        .bind(spec.event_id)
        .bind(spec.kind)
        .bind(spec.severity.as_str())
        .bind(&words.title)
        .bind(&words.body)
        .bind(spec.link.as_deref())
        .bind(&data_text)
        .bind(spec.dedupe_key.as_deref())
        .bind(now)
        .bind(spec.expires_at)
        .fetch_one(&mut *tx)
        .await?;
        written.push(Live {
            row: NoticeRow {
                id,
                user_id,
                event_id: spec.event_id,
                kind: spec.kind.to_owned(),
                severity: spec.severity.as_str().to_owned(),
                link: spec.link.clone(),
                data: data_text,
                persist: true,
                created_at: now,
                read_at: None,
                expires_at: spec.expires_at,
            },
            replaces,
            gone: false,
        });
    }
    tx.commit().await?;
    let ids = written.iter().map(|l| l.row.id).collect();
    for live in written {
        hub.push(live);
    }
    Ok(ids)
}

/// Tells a player, live only, that a request was refused for going too fast. At most once in a
/// while per player, so a client hammering the API does not also flood its own screen.
pub async fn rate_limited(state: &AppState, user_id: i64, retry_after: i64) {
    if !state.notices().may_tell_rate(user_id, state.now()) {
        return;
    }
    notify(
        state,
        Recipients::User(user_id),
        NoticeSpec::new("rate_limited", Severity::Warning)
            .param("seconds", retry_after.max(1))
            .persist(false),
    )
    .await;
}

/// Whether a "your role may not do this" notice may go out now for this user and kind.
pub fn may_tell_blocked(state: &AppState, user_id: i64, kind: &'static str) -> bool {
    state
        .notices()
        .may_tell(user_id, kind, state.now(), BLOCKED_NOTICE_COOLDOWN_SECS)
}

/// Whether the organizers may be told why this lab host refused a start: once in a while per host.
pub fn may_tell_host_refusal(state: &AppState, host_id: i64) -> bool {
    state.notices().may_tell(
        host_id,
        "lab_host_refused",
        state.now(),
        HOST_REFUSAL_COOLDOWN_SECS,
    )
}

/// Whether the organizers may be told that this lab host lacks a tag its event needs: once in a
/// while per host, however many players run into it.
pub fn may_tell_host_tag(state: &AppState, host_id: i64) -> bool {
    state.notices().may_tell(
        host_id,
        "lab_host_lacks_tag",
        state.now(),
        HOST_TAG_NOTICE_COOLDOWN_SECS,
    )
}

async fn resolve(state: &AppState, to: &Recipients) -> Result<Vec<i64>, NotifyError> {
    let pool = &state.pool;
    let mut ids: Vec<i64> = match to {
        Recipients::User(id) => existing(pool, &[*id]).await?,
        Recipients::Users(list) => existing(pool, list).await?,
        Recipients::Scorer(Scorer::User(id)) => existing(pool, &[*id]).await?,
        Recipients::Scorer(Scorer::Team(team)) | Recipients::Team(team) => {
            sqlx::query_scalar("SELECT user_id FROM player_team_member WHERE team_id = ?")
                .bind(team)
                .fetch_all(pool)
                .await?
        }
        Recipients::Event(event_id) => {
            sqlx::query_scalar(
                "SELECT user_id FROM event_participant WHERE event_id = ?1 AND user_id IS NOT NULL UNION SELECT m.user_id FROM event_participant p JOIN player_team_member m ON m.team_id = p.team_id WHERE p.event_id = ?1",
            )
            .bind(event_id)
            .fetch_all(pool)
            .await?
        }
        Recipients::Permission(permission) => {
            let matrix = state
                .permission_matrix()
                .await
                .map_err(|e| NotifyError::Recipients(format!("{e:?}")))?;
            let mut out = Vec::new();
            for role in [Role::Player, Role::Referee, Role::Monitor, Role::Admin] {
                if matrix.can(role, *permission) {
                    let found: Vec<i64> =
                        sqlx::query_scalar("SELECT id FROM user WHERE role = ? AND banned = 0")
                            .bind(role.as_str())
                            .fetch_all(pool)
                            .await?;
                    out.extend(found);
                }
            }
            out
        }
        Recipients::Everyone => {
            sqlx::query_scalar("SELECT id FROM user WHERE banned = 0 AND username != 'kymo:organizer'")
                .fetch_all(pool)
                .await?
        }
        Recipients::Except(inner, skip) => {
            let mut inner = Box::pin(resolve(state, inner)).await?;
            inner.retain(|id| id != skip);
            inner
        }
    };
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

async fn existing(pool: &SqlitePool, ids: &[i64]) -> Result<Vec<i64>, NotifyError> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let found: Option<i64> = sqlx::query_scalar("SELECT id FROM user WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
        out.extend(found);
    }
    Ok(out)
}

// ---------- reading, for the routes ----------

const COLUMNS: &str =
    "id, user_id, event_id, kind, severity, link, data, persist, created_at, read_at, expires_at";
/// Notices a user still has: not dismissed and not expired. `?1` is the user, `?2` now.
const VISIBLE: &str =
    "user_id = ?1 AND dismissed_at IS NULL AND (expires_at IS NULL OR expires_at > ?2)";

/// The filters of an inbox page.
#[derive(Debug, Default, Clone, Copy)]
pub struct Page {
    pub unread_only: bool,
    /// Only notices with a smaller id (older), for paging back.
    pub before: Option<i64>,
    /// Only notices with a larger id (newer), for polling.
    pub since: Option<i64>,
    pub limit: i64,
}

/// A user's notices, newest first.
pub async fn inbox(
    pool: &SqlitePool,
    user_id: i64,
    page: Page,
    now: i64,
) -> Result<Vec<NoticeRow>, NotifyError> {
    // Only constants are spliced in; every value is bound.
    let sql = format!(
        "SELECT {COLUMNS} FROM notice WHERE {VISIBLE} AND (?3 = 0 OR read_at IS NULL) AND (?4 IS NULL OR id < ?4) AND (?5 IS NULL OR id > ?5) ORDER BY id DESC LIMIT ?6"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(now)
        .bind(page.unread_only)
        .bind(page.before)
        .bind(page.since)
        .bind(page.limit.clamp(1, MAX_PAGE))
        .fetch_all(pool)
        .await?)
}

pub async fn unread_count(pool: &SqlitePool, user_id: i64, now: i64) -> Result<i64, NotifyError> {
    let sql = format!("SELECT COUNT(*) FROM notice WHERE {VISIBLE} AND read_at IS NULL");
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(now)
        .fetch_one(pool)
        .await?)
}

/// Stored notices newer than `after`, oldest first, for a stream that reconnects.
pub async fn after(
    pool: &SqlitePool,
    user_id: i64,
    after: i64,
    now: i64,
) -> Result<Vec<NoticeRow>, NotifyError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM notice WHERE {VISIBLE} AND id > ?3 ORDER BY id LIMIT {MAX_REPLAY}"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(now)
        .bind(after)
        .fetch_all(pool)
        .await?)
}

/// Marks one of the user's notices read. False when the user has no such notice.
pub async fn mark_read(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
    now: i64,
) -> Result<bool, NotifyError> {
    let done = sqlx::query(
        "UPDATE notice SET read_at = COALESCE(read_at, ?) WHERE id = ? AND user_id = ? AND dismissed_at IS NULL",
    )
    .bind(now)
    .bind(id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn mark_all_read(pool: &SqlitePool, user_id: i64, now: i64) -> Result<u64, NotifyError> {
    let done = sqlx::query(
        "UPDATE notice SET read_at = ? WHERE user_id = ? AND read_at IS NULL AND dismissed_at IS NULL",
    )
    .bind(now)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

/// Removes a notice from the inbox (and counts it read). False when the user has no such notice.
pub async fn dismiss(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
    now: i64,
) -> Result<bool, NotifyError> {
    let done = sqlx::query(
        "UPDATE notice SET dismissed_at = ?1, read_at = COALESCE(read_at, ?1) WHERE id = ?2 AND user_id = ?3 AND dismissed_at IS NULL",
    )
    .bind(now)
    .bind(id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Deletes notices past their retention or expiry. Run by the maintenance task.
pub async fn prune(state: &AppState) -> Result<u64, NotifyError> {
    let now = state.now();
    let done = sqlx::query(
        "DELETE FROM notice WHERE created_at < ? OR (expires_at IS NOT NULL AND expires_at <= ?)",
    )
    .bind(now - RETENTION_SECS)
    .bind(now)
    .execute(&state.pool)
    .await?;
    Ok(done.rows_affected())
}

// ---------- banners ----------

/// A blocking state the UI shows on every page while it lasts.
#[derive(Debug, Clone, Serialize)]
pub struct Banner {
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub body: String,
    pub action: String,
    pub link: Option<String>,
    pub event_id: Option<i64>,
    /// Set when the banner comes from a stored notice, which reading clears.
    pub notice_id: Option<i64>,
}

/// The page of an event: `/e/{slug}` for Jeopardy, `/t/{slug}` for a tournament.
pub fn event_link(kind: &str, slug: &str) -> String {
    if kind == "tournament" {
        format!("/t/{slug}")
    } else {
        format!("/e/{slug}")
    }
}

fn banner_of(
    kind: &str,
    severity: Severity,
    lang: Lang,
    data: Value,
    link: Option<String>,
    event_id: Option<i64>,
) -> Banner {
    let words = texts::render(kind, lang, &data, link.is_some()).unwrap_or(Rendered {
        title: kind.to_owned(),
        body: String::new(),
        action: String::new(),
    });
    Banner {
        kind: kind.to_owned(),
        severity: severity.as_str().to_owned(),
        title: words.title,
        body: words.body,
        action: words.action,
        link,
        event_id,
        notice_id: None,
    }
}

type StandingRow = (i64, String, String, String, String, Option<i64>);

/// The blocking states of a user: a banned account, being disqualified from an event that is
/// still on, an event of theirs that is paused, and any unread notice marked as a banner.
pub async fn banners(
    state: &AppState,
    user_id: i64,
    banned: bool,
    lang: Lang,
) -> Result<Vec<Banner>, NotifyError> {
    let mut out = Vec::new();
    if banned {
        out.push(banner_of(
            "account_banned",
            Severity::Error,
            lang,
            Value::Object(Map::new()),
            None,
            None,
        ));
    }
    let rows: Vec<StandingRow> = sqlx::query_as(
        "SELECT e.id, e.name, e.slug, e.kind, e.state, p.disqualified_at FROM event_participant p JOIN event e ON e.id = p.event_id WHERE (p.user_id = ?1 OR p.team_id IN (SELECT team_id FROM player_team_member WHERE user_id = ?1)) AND e.state IN ('registration_open', 'live', 'paused') ORDER BY e.id",
    )
    .bind(user_id)
    .fetch_all(&state.pool)
    .await?;
    for (event_id, name, slug, kind, event_state, disqualified_at) in rows {
        let data = serde_json::json!({ "event": name });
        if disqualified_at.is_some() {
            out.push(banner_of(
                "account_disqualified",
                Severity::Error,
                lang,
                data,
                Some(event_link(&kind, &slug)),
                Some(event_id),
            ));
        } else if event_state == "paused" {
            out.push(banner_of(
                "event_paused",
                Severity::Warning,
                lang,
                data,
                Some(event_link(&kind, &slug)),
                Some(event_id),
            ));
        }
    }
    let sql = format!(
        "SELECT {COLUMNS} FROM notice WHERE {VISIBLE} AND read_at IS NULL AND json_extract(data, '$.banner') = 1 ORDER BY id DESC LIMIT 20"
    );
    let flagged: Vec<NoticeRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(state.now())
        .fetch_all(&state.pool)
        .await?;
    for row in flagged {
        let n = row.out(lang);
        // The account state above already says it; one banner per cause.
        if banned && n.kind == "account_banned" {
            continue;
        }
        out.push(Banner {
            kind: n.kind,
            severity: n.severity,
            title: n.title,
            body: n.body,
            action: n.action,
            link: n.link,
            event_id: n.event_id,
            notice_id: Some(n.id),
        });
    }
    Ok(out)
}

/// Removes messages whose sending was cut short before any notice went out (the server stopped
/// mid-send). Run at startup.
pub async fn forget_unsent_broadcasts(pool: &sqlx::SqlitePool) -> Result<u64, sqlx::Error> {
    let gone = sqlx::query(
        "DELETE FROM broadcast WHERE recipients < 0 AND NOT EXISTS (SELECT 1 FROM notice n WHERE n.dedupe_key = 'broadcast:' || broadcast.id)",
    )
    .execute(pool)
    .await?
    .rows_affected();
    if gone > 0 {
        tracing::warn!("removed {gone} organizer message(s) left unsent by an earlier stop");
    }
    Ok(gone)
}

/// Takes back every notice with this dedupe key (a withdrawn organizer message): dismissed in
/// the inbox, and dropped from the pages its recipients have open. Returns how many.
pub async fn take_back(state: &AppState, dedupe_key: &str) -> Result<u64, NotifyError> {
    let now = state.now();
    let rows: Vec<NoticeRow> =
        sqlx::query_as("SELECT * FROM notice WHERE dedupe_key = ? AND dismissed_at IS NULL")
            .bind(dedupe_key)
            .fetch_all(&state.pool)
            .await?;
    sqlx::query(
        "UPDATE notice SET dismissed_at = ?1, read_at = COALESCE(read_at, ?1) WHERE dedupe_key = ?2 AND dismissed_at IS NULL",
    )
    .bind(now)
    .bind(dedupe_key)
    .execute(&state.pool)
    .await?;
    let hub = state.notices();
    let count = rows.len() as u64;
    for row in rows {
        hub.push(Live {
            row,
            replaces: None,
            gone: true,
        });
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kinds the product handbook defines. Producers elsewhere rely on each one existing.
    const KINDS: &[&str] = &[
        "ticket_reply",
        "ticket_resolved",
        "ticket_new",
        "ticket_player_reply",
        "ticket_escalated",
        "flag_sharing_warning",
        "flag_sharing_banned",
        "flag_sharing_disqualified",
        "round_advanced",
        "round_out",
        "instance_stopped_on_solve",
        "instance_expiring",
        "instance_expired",
        "instance_stopped_by_admin",
        "instance_failed",
        "host_assigned",
        "host_switched",
        "host_full_switch",
        "lab_host_down",
        "lab_host_warning",
        "lab_host_critical",
        "lab_host_recovered",
        "all_hosts_full",
        "vpn_profile_changed",
        "vpn_profile_revoked",
        "event_started",
        "event_paused",
        "event_resumed",
        "event_ended",
        "scoreboard_frozen",
        "challenge_released",
        "challenge_updated",
        "challenge_points_changed",
        "challenge_retired",
        "participant_added",
        "participant_removed",
        "points_changed",
        "solve_revoked",
        "rules_changed",
        "team_invited",
        "team_joined",
        "team_left",
        "team_kicked",
        "team_captain_changed",
        "account_role_changed",
        "lab_host_lacks_tag",
        "lab_host_refused",
        "cannot_submit_flag",
        "cannot_start_instance",
        "account_password_changed",
        "account_banned",
        "account_unbanned",
        "account_disqualified",
        "account_reinstated",
        "match_scheduled",
        "match_rescheduled",
        "match_starting_soon",
        "match_result",
        "match_forfeit",
        "team_advanced",
        "announcement",
        "rate_limited",
        "round_started",
        "round_ready",
        "rounds_by_hand",
        "match_needs_decision",
    ];

    #[test]
    fn every_handbook_kind_has_texts() {
        for kind in KINDS {
            assert!(texts::find(kind).is_some(), "{kind} has no text");
        }
        assert_eq!(TEXTS.len(), KINDS.len());
    }

    #[test]
    fn live_ids_are_negative_and_increase_in_magnitude() {
        let hub = Hub::default();
        assert_eq!(hub.next_live_id(), -1);
        assert_eq!(hub.next_live_id(), -2);
    }

    #[test]
    fn rate_notices_wait_for_the_cooldown() {
        let hub = Hub::default();
        assert!(hub.may_tell_rate(1, 100));
        assert!(!hub.may_tell_rate(1, 110));
        assert!(hub.may_tell_rate(2, 110));
        assert!(hub.may_tell_rate(1, 100 + RATE_NOTICE_COOLDOWN_SECS));
    }

    #[test]
    fn a_blocked_action_is_told_once_a_minute_per_kind() {
        let hub = Hub::default();
        assert!(hub.may_tell(1, "cannot_submit_flag", 100, BLOCKED_NOTICE_COOLDOWN_SECS));
        assert!(!hub.may_tell(1, "cannot_submit_flag", 130, BLOCKED_NOTICE_COOLDOWN_SECS));
        // Another kind, or another player, is its own count.
        assert!(hub.may_tell(
            1,
            "cannot_start_instance",
            130,
            BLOCKED_NOTICE_COOLDOWN_SECS
        ));
        assert!(hub.may_tell(2, "cannot_submit_flag", 130, BLOCKED_NOTICE_COOLDOWN_SECS));
        assert!(hub.may_tell(
            1,
            "cannot_submit_flag",
            100 + BLOCKED_NOTICE_COOLDOWN_SECS,
            BLOCKED_NOTICE_COOLDOWN_SECS
        ));
    }

    #[test]
    fn severities_round_trip() {
        for s in [
            Severity::Info,
            Severity::Success,
            Severity::Warning,
            Severity::Error,
        ] {
            assert_eq!(Severity::parse(s.as_str()), Some(s));
        }
        assert_eq!(Severity::parse("loud"), None);
    }
}
