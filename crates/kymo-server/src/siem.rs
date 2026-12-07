//! Makes the platform's monitor readable by a SIEM (Wazuh, Elastic, or any that reads JSON).
//! Kymo sends nothing anywhere: the SIEM collects, in one of two ways.
//!
//! - A JSON lines file (`KYMO_SIEM_FILE`), one Elastic Common Schema event per line, that a
//!   Wazuh agent (`<localfile>` with `json`) or Elastic Agent / Filebeat reads. It is rotated to
//!   `<file>.1` past `KYMO_SIEM_FILE_MAX_MB`.
//! - `GET /api/v1/siem/events?after=<cursor>`, the same events page by page, for a SIEM that
//!   polls (Elastic Agent's httpjson input). It takes a dedicated read only token that opens
//!   nothing else.
//!
//! Events come from the tables the monitor already writes (`audit`, `ban`, `alert` and,
//! as chosen, `request_log`), read by id, so no producer knows about the SIEM. Three more
//! streams carry what an operator watching from outside needs: the lab host's health samples
//! (`lab`), every flag submission without the submitted value (`submission`), and a heartbeat
//! for every minute (`health`) that says the platform was up and how its traffic went. A
//! heartbeat that stops arriving is how a SIEM notices a dead platform. A fourth, `lablog`,
//! carries what each lab host says it did (create, inject-failed, remove...): the platform copies
//! the host's own log over the API it already uses, so nothing is read from the host's disk. Each event has a
//! stable id (`<platform tag>-<table>-<row id>`), so a SIEM that reads one twice can drop it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};
use tokio::io::AsyncWriteExt;

use crate::error::ApiError;
use crate::state::AppState;
use crate::vpn_store::{set_setting, setting};

const STATUS_KEY: &str = "siem_status";
const TOKEN_KEY: &str = "siem_token_hash";
const TOKEN_AT_KEY: &str = "siem_token_created_at";
/// Rows read from one table at a time.
pub const BATCH: i64 = 500;
/// Batches per table in one pass of the file writer, so a backlog drains in steps.
const MAX_BATCHES: usize = 10;
/// The ECS version the documents follow.
const ECS_VERSION: &str = "8.11.0";
/// An alert keeps at most this many evidence items in its event.
const MAX_EVIDENCE: usize = 20;
pub const FILE_ENV: &str = "KYMO_SIEM_FILE";
/// The route a collector polls: its own successful requests are not part of the record.
const FEED_ROUTE: &str = "/api/v1/siem/events";
pub const REQUESTS_ENV: &str = "KYMO_SIEM_REQUESTS";
pub const FILE_MAX_ENV: &str = "KYMO_SIEM_FILE_MAX_MB";
const DEFAULT_FILE_MAX_MB: u64 = 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestMode {
    /// No request: only audit entries, bans and alerts.
    Off,
    /// Requests answered with a 4xx or 5xx status.
    Errors,
    /// Every request: the default, so an investigation after an event has the whole record. It is
    /// a lot on a busy event (100 to 150 MB an hour at 100 requests a second), hence the
    /// 1000 MB default file size.
    #[default]
    All,
}

impl RequestMode {
    pub fn parse(raw: &str) -> Option<RequestMode> {
        match raw.trim() {
            "off" => Some(RequestMode::Off),
            "errors" => Some(RequestMode::Errors),
            "all" => Some(RequestMode::All),
            _ => None,
        }
    }
}

/// Where and what the file writer writes, from the environment.
#[derive(Debug, Clone)]
pub struct FileSink {
    pub path: PathBuf,
    pub requests: RequestMode,
    pub max_bytes: u64,
}

impl FileSink {
    /// The file sink the operator set, if any. An unknown request mode is refused at start.
    pub fn from_env() -> Result<Option<FileSink>, String> {
        let Some(path) = std::env::var(FILE_ENV)
            .ok()
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
        else {
            return Ok(None);
        };
        let requests = match std::env::var(REQUESTS_ENV) {
            Ok(raw) if !raw.trim().is_empty() => RequestMode::parse(&raw)
                .ok_or_else(|| format!("{REQUESTS_ENV} is off, errors or all"))?,
            _ => RequestMode::default(),
        };
        let max_mb = match std::env::var(FILE_MAX_ENV) {
            Ok(raw) if !raw.trim().is_empty() => raw
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or_else(|| format!("{FILE_MAX_ENV} is a number of megabytes, at least 1"))?,
            _ => DEFAULT_FILE_MAX_MB,
        };
        Ok(Some(FileSink {
            path: PathBuf::from(path),
            requests,
            max_bytes: max_mb * 1024 * 1024,
        }))
    }
}

/// What the file writer last did, for the console.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Status {
    pub last_run_at: Option<i64>,
    pub last_ok_at: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_at: Option<i64>,
    pub written_total: u64,
}

pub async fn status(pool: &SqlitePool) -> Result<Status, ApiError> {
    Ok(setting(pool, STATUS_KEY)
        .await?
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default())
}

async fn save_status(pool: &SqlitePool, s: &Status) -> Result<(), ApiError> {
    let raw = serde_json::to_string(s).map_err(|_| ApiError::Internal)?;
    set_setting(pool, STATUS_KEY, &raw).await
}

// ---------- the SIEM's token ----------

/// Makes a new read token for the SIEM, replacing the old one, and returns its secret: shown
/// once, only its hash is kept.
pub async fn issue_token(pool: &SqlitePool, now: i64) -> Result<String, ApiError> {
    let secret: String = rand::random::<[u8; 32]>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let secret = format!("kymo_siem_{secret}");
    set_setting(pool, TOKEN_KEY, &crate::tokens::hash(&secret)).await?;
    set_setting(pool, TOKEN_AT_KEY, &now.to_string()).await?;
    Ok(secret)
}

pub async fn revoke_token(pool: &SqlitePool) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM setting WHERE key IN (?, ?)")
        .bind(TOKEN_KEY)
        .bind(TOKEN_AT_KEY)
        .execute(pool)
        .await?;
    Ok(())
}

/// When the current token was made, if there is one.
pub async fn token_created_at(pool: &SqlitePool) -> Result<Option<i64>, ApiError> {
    if setting(pool, TOKEN_KEY).await?.is_none() {
        return Ok(None);
    }
    Ok(setting(pool, TOKEN_AT_KEY)
        .await?
        .and_then(|v| v.parse().ok()))
}

/// Whether a presented secret is the SIEM's token.
pub async fn token_matches(pool: &SqlitePool, secret: &str) -> Result<bool, ApiError> {
    let Some(stored) = setting(pool, TOKEN_KEY).await? else {
        return Ok(false);
    };
    let given = crate::tokens::hash(secret);
    // Compare without stopping at the first difference.
    let same = stored.len() == given.len()
        && stored
            .bytes()
            .zip(given.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    Ok(same)
}

// ---------- the record ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Audit,
    Ban,
    Alert,
    Request,
    Lab,
    Submission,
    Health,
    LabLog,
}

/// How many streams there are, so how many numbers a cursor holds.
pub const STREAMS: usize = 8;
/// Cursors made before the lab, submission and health streams existed hold this many numbers.
const LEGACY_STREAMS: usize = 4;
/// Cursors made before the lab log stream existed hold this many numbers.
const BEFORE_LAB_LOG_STREAMS: usize = 7;
/// The oldest heartbeat minutes written when the writer starts or catches up after a stop.
const HEALTH_BACKFILL_MINUTES: i64 = 60;

impl Stream {
    const ALL: [Stream; STREAMS] = [
        Stream::Audit,
        Stream::Ban,
        Stream::Alert,
        Stream::Request,
        Stream::Lab,
        Stream::Submission,
        Stream::Health,
        Stream::LabLog,
    ];

    fn name(self) -> &'static str {
        match self {
            Stream::Audit => "audit",
            Stream::Ban => "ban",
            Stream::Alert => "alert",
            Stream::Request => "request",
            Stream::Lab => "lab",
            Stream::Submission => "submission",
            Stream::Health => "health",
            Stream::LabLog => "lablog",
        }
    }

    fn index(self) -> usize {
        match self {
            Stream::Audit => 0,
            Stream::Ban => 1,
            Stream::Alert => 2,
            Stream::Request => 3,
            Stream::Lab => 4,
            Stream::Submission => 5,
            Stream::Health => 6,
            Stream::LabLog => 7,
        }
    }

    fn cursor_key(self) -> String {
        format!("siem_file_cursor_{}", self.name())
    }
}

/// The newest row id of a stream (for the heartbeat: the last whole minute since 1970).
async fn newest(pool: &SqlitePool, stream: Stream, now: i64) -> Result<i64, ApiError> {
    let sql = match stream {
        Stream::Health => return Ok(now.div_euclid(60) - 1),
        Stream::Lab => "SELECT COALESCE(MAX(rowid), 0) FROM lab_host_sample WHERE step = 0",
        Stream::Submission => "SELECT COALESCE(MAX(id), 0) FROM submission",
        Stream::LabLog => "SELECT COALESCE(MAX(id), 0) FROM lab_host_log",
        Stream::Audit => "SELECT COALESCE(MAX(id), 0) FROM audit",
        Stream::Ban => "SELECT COALESCE(MAX(id), 0) FROM ban",
        Stream::Alert => "SELECT COALESCE(MAX(id), 0) FROM alert",
        Stream::Request => "SELECT COALESCE(MAX(id), 0) FROM request_log",
    };
    Ok(sqlx::query_scalar(sql).fetch_one(pool).await?)
}

async fn cursor(pool: &SqlitePool, stream: Stream) -> Result<Option<i64>, ApiError> {
    Ok(setting(pool, &stream.cursor_key())
        .await?
        .and_then(|v| v.parse().ok()))
}

async fn set_cursor(pool: &SqlitePool, stream: Stream, id: i64) -> Result<(), ApiError> {
    set_setting(pool, &stream.cursor_key(), &id.to_string()).await
}

#[derive(FromRow)]
struct AuditRow {
    id: i64,
    at: i64,
    actor_user_id: Option<i64>,
    actor_role: String,
    action: String,
    target_kind: String,
    target_id: String,
    detail: String,
    ip: Option<String>,
    username: Option<String>,
}

#[derive(FromRow)]
struct BanRow {
    id: i64,
    kind: String,
    subject: String,
    reason: String,
    auto: bool,
    created_by: Option<i64>,
    created_at: i64,
    expires_at: Option<i64>,
    username: Option<String>,
}

#[derive(FromRow)]
struct AlertRow {
    id: i64,
    kind: String,
    user_id: Option<i64>,
    ip: String,
    count: i64,
    first_at: i64,
    last_at: i64,
    evidence: String,
    status: String,
    username: Option<String>,
}

#[derive(FromRow)]
struct RequestRow {
    id: i64,
    at: i64,
    method: String,
    route: String,
    path: String,
    status: i64,
    ip: String,
    user_id: Option<i64>,
    ms: i64,
    query: String,
    ua: String,
    staff: bool,
    username: Option<String>,
}

#[derive(FromRow)]
struct LabRow {
    rid: i64,
    lab_host_id: i64,
    name: String,
    at: i64,
    reachable: i64,
    mem_used_mb: Option<i64>,
    mem_total_mb: Option<i64>,
    cpu_pct: Option<i64>,
    disk_free_mb: Option<i64>,
    disk_total_mb: Option<i64>,
    running: Option<i64>,
    starting: Option<i64>,
    fullness: Option<i64>,
    guard_active: i64,
}

#[derive(FromRow)]
struct SubmissionRow {
    id: i64,
    at: i64,
    event_slug: Option<String>,
    challenge_id: i64,
    challenge: Option<String>,
    participant_kind: String,
    participant_id: i64,
    user_id: i64,
    username: Option<String>,
    ip: String,
    verdict: String,
    item_id: Option<i64>,
    flag_id: Option<i64>,
}

#[derive(FromRow)]
struct LabLogRow {
    id: i64,
    lab_host_id: i64,
    host: String,
    at: i64,
    action: String,
    name: String,
    detail: String,
}

/// One event ready to send: its stable id and its document.
#[derive(Debug, Clone)]
pub struct Doc {
    pub id: String,
    pub body: Value,
}

/// Reads the next rows of a table after `after`, as documents, with the last id read.
async fn read(
    pool: &SqlitePool,
    tag: &str,
    stream: Stream,
    after: i64,
    limit: i64,
    requests: RequestMode,
    now: i64,
) -> Result<(Vec<Doc>, Option<i64>), ApiError> {
    let mut docs = Vec::new();
    let last = match stream {
        Stream::Audit => {
            let rows: Vec<AuditRow> = sqlx::query_as(
                "SELECT a.id, a.at, a.actor_user_id, a.actor_role, a.action, a.target_kind, a.target_id, a.detail, a.ip, u.username
                 FROM audit a LEFT JOIN user u ON u.id = a.actor_user_id WHERE a.id > ? ORDER BY a.id LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.id);
            docs.extend(rows.into_iter().map(|r| audit_doc(tag, r)));
            last
        }
        Stream::Ban => {
            let rows: Vec<BanRow> = sqlx::query_as(
                "SELECT b.id, b.kind, b.subject, b.reason, b.auto, b.created_by, b.created_at, b.expires_at, u.username
                 FROM ban b LEFT JOIN user u ON b.kind = 'user' AND CAST(u.id AS TEXT) = b.subject
                 WHERE b.id > ? ORDER BY b.id LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.id);
            docs.extend(rows.into_iter().map(|r| ban_doc(tag, r)));
            last
        }
        Stream::Alert => {
            let rows: Vec<AlertRow> = sqlx::query_as(
                "SELECT a.id, a.kind, a.user_id, a.ip, a.count, a.first_at, a.last_at, a.evidence, a.status, u.username
                 FROM alert a LEFT JOIN user u ON u.id = a.user_id WHERE a.id > ? ORDER BY a.id LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.id);
            docs.extend(rows.into_iter().map(|r| alert_doc(tag, r)));
            last
        }
        Stream::Request => {
            let rows: Vec<RequestRow> = sqlx::query_as(
                "SELECT r.id, r.at, r.method, r.route, r.path, r.status, r.ip, r.user_id, r.ms, r.query, r.ua, r.staff, u.username
                 FROM request_log r LEFT JOIN user u ON u.id = r.user_id WHERE r.id > ? ORDER BY r.id LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.id);
            docs.extend(
                rows.into_iter()
                    // With every request shipped, the collector's own successful polls would be
                    // shipped back to it on the next poll, one line per poll, forever.
                    .filter(|r| {
                        r.status >= 400 || (requests == RequestMode::All && r.route != FEED_ROUTE)
                    })
                    .map(|r| request_doc(tag, r)),
            );
            last
        }
        Stream::Lab => {
            let rows: Vec<LabRow> = sqlx::query_as(
                "SELECT s.rowid AS rid, s.lab_host_id, COALESCE(h.name, '') AS name, s.at, s.reachable, s.mem_used_mb, s.mem_total_mb, s.cpu_pct, s.disk_free_mb, s.disk_total_mb, s.running, s.starting, s.fullness, s.guard_active
                 FROM lab_host_sample s LEFT JOIN lab_host h ON h.id = s.lab_host_id
                 WHERE s.step = 0 AND s.rowid > ? ORDER BY s.rowid LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.rid);
            docs.extend(rows.into_iter().map(|r| lab_doc(tag, r)));
            last
        }
        Stream::Submission => {
            // The submitted value is never read: a SIEM sees who tried what and the verdict, not the flag.
            let rows: Vec<SubmissionRow> = sqlx::query_as(
                "SELECT s.id, s.at, e.slug AS event_slug, s.challenge_id, c.title AS challenge, s.participant_kind, s.participant_id, s.user_id, u.username, s.ip, s.verdict, s.item_id, s.flag_id
                 FROM submission s LEFT JOIN event e ON e.id = s.event_id LEFT JOIN challenge c ON c.id = s.challenge_id LEFT JOIN user u ON u.id = s.user_id
                 WHERE s.id > ? ORDER BY s.id LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.id);
            docs.extend(rows.into_iter().map(|r| submission_doc(tag, r)));
            last
        }
        Stream::LabLog => {
            let rows: Vec<LabLogRow> = sqlx::query_as(
                "SELECT l.id, l.lab_host_id, COALESCE(h.name, '') AS host, l.at, l.action, l.name, l.detail
                 FROM lab_host_log l LEFT JOIN lab_host h ON h.id = l.lab_host_id
                 WHERE l.id > ? ORDER BY l.id LIMIT ?",
            )
            .bind(after)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            let last = rows.last().map(|r| r.id);
            docs.extend(rows.into_iter().map(|r| lab_log_doc(tag, r)));
            last
        }
        Stream::Health => {
            let newest_minute = newest(pool, Stream::Health, now).await?;
            let start = (after + 1).max(newest_minute - (HEALTH_BACKFILL_MINUTES - 1));
            let end = newest_minute.min(start + limit - 1);
            for minute in start..=end {
                docs.push(health_doc(pool, tag, minute, minute == newest_minute).await?);
            }
            (end >= start).then_some(end)
        }
    };
    Ok((docs, last))
}

// ---------- documents ----------

/// Seconds since 1970 as an RFC 3339 UTC time.
pub fn rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

struct Head<'a> {
    tag: &'a str,
    stream: Stream,
    id: i64,
    at: i64,
    action: &'a str,
    kind: &'a str,
    category: &'a [&'a str],
    kind_type: &'a [&'a str],
    outcome: Option<&'a str>,
    /// 1 (routine) to 10 (act now): the Wazuh rules raise their level with it.
    severity: u8,
    message: String,
}

fn head(h: Head<'_>) -> Doc {
    let id = format!("{}-{}-{}", h.tag, h.stream.name(), h.id);
    let mut event = json!({
        "id": id,
        "kind": h.kind,
        "category": h.category,
        "type": h.kind_type,
        "action": h.action,
        "dataset": format!("kymo.{}", h.stream.name()),
        "module": "kymo",
        "severity": h.severity,
        "created": rfc3339(h.at),
    });
    if let Some(o) = h.outcome {
        event["outcome"] = json!(o);
    }
    Doc {
        id,
        body: json!({
            "@timestamp": rfc3339(h.at),
            "message": h.message,
            "ecs": { "version": ECS_VERSION },
            "event": event,
            "observer": {
                "vendor": "Kymo",
                "product": "kymo",
                "type": "ctf-platform",
                "name": h.tag,
                "version": env!("CARGO_PKG_VERSION"),
            },
        }),
    }
}

fn user(id: Option<i64>, name: Option<&str>, role: Option<&str>) -> Option<Value> {
    let id = id?;
    let mut u = json!({ "id": id.to_string() });
    if let Some(n) = name {
        u["name"] = json!(n);
    }
    if let Some(r) = role {
        u["roles"] = json!([r]);
    }
    Some(u)
}

/// How an audit action is filed: kind, categories, types and severity.
fn audit_class(
    action: &str,
) -> (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    u8,
) {
    if action == "flag_shared" {
        return ("alert", &["intrusion_detection"], &["indicator"], 7);
    }
    if action.ends_with("_failed") {
        return ("event", &["process"], &["error"], 4);
    }
    if action.contains("ban") || action.contains("disqualif") {
        return ("event", &["iam"], &["denied"], 6);
    }
    if action.contains("password")
        || action.contains("role")
        || action.contains("user")
        || action.contains("token")
        || action.contains("permission")
    {
        return ("event", &["iam"], &["change"], 5);
    }
    if action.starts_with("instance") || action.starts_with("vpn") {
        return ("event", &["process"], &["start"], 2);
    }
    ("event", &["configuration"], &["change"], 3)
}

fn audit_doc(tag: &str, r: AuditRow) -> Doc {
    let (kind, category, kind_type, severity) = audit_class(&r.action);
    let who = r.username.clone().unwrap_or_else(|| r.actor_role.clone());
    let mut doc = head(Head {
        tag,
        stream: Stream::Audit,
        id: r.id,
        at: r.at,
        action: &r.action,
        kind,
        category,
        kind_type,
        outcome: Some(if r.action.ends_with("_failed") {
            "failure"
        } else {
            "success"
        }),
        severity,
        message: format!("{who} {} {} {}", r.action, r.target_kind, r.target_id),
    });
    // An action without an account (the organizer password, or the platform itself) is named
    // by its role, so a SIEM always has someone to show.
    doc.body["user"] = user(r.actor_user_id, r.username.as_deref(), Some(&r.actor_role))
        .unwrap_or_else(|| json!({ "name": r.actor_role, "roles": [r.actor_role] }));
    if let Some(ip) = r.ip.filter(|ip| !ip.is_empty()) {
        doc.body["source"] = json!({ "ip": ip });
    }
    doc.body["kymo"] = json!({
        "audit": {
            "actor_role": r.actor_role,
            "target_kind": r.target_kind,
            "target_id": r.target_id,
            "detail": r.detail,
        }
    });
    doc
}

fn ban_doc(tag: &str, r: BanRow) -> Doc {
    let ip_ban = r.kind == "ip";
    let mut doc = head(Head {
        tag,
        stream: Stream::Ban,
        id: r.id,
        at: r.created_at,
        action: "ban_created",
        kind: "event",
        category: if ip_ban { &["network"] } else { &["iam"] },
        kind_type: &["denied"],
        outcome: Some("success"),
        severity: if r.auto { 7 } else { 6 },
        message: format!(
            "{} ban on {} {}: {}",
            if r.auto { "automatic" } else { "manual" },
            r.kind,
            r.subject,
            r.reason
        ),
    });
    if ip_ban {
        doc.body["source"] = json!({ "ip": r.subject });
    } else if let Ok(id) = r.subject.parse::<i64>() {
        doc.body["user"] = user(Some(id), r.username.as_deref(), None).unwrap_or(Value::Null);
    }
    doc.body["kymo"] = json!({
        "ban": {
            "kind": r.kind,
            "subject": r.subject,
            "reason": r.reason,
            "auto": r.auto,
            "created_by": r.created_by,
            "expires_at": r.expires_at.map(rfc3339),
            "permanent": r.expires_at.is_none(),
        }
    });
    doc
}

fn alert_doc(tag: &str, r: AlertRow) -> Doc {
    let evidence: Value = serde_json::from_str(&r.evidence).unwrap_or(Value::Null);
    let evidence = match evidence {
        Value::Array(items) => Value::Array(items.into_iter().take(MAX_EVIDENCE).collect()),
        other => other,
    };
    let mut doc = head(Head {
        tag,
        stream: Stream::Alert,
        id: r.id,
        at: r.first_at,
        action: &r.kind,
        kind: "alert",
        category: &["intrusion_detection"],
        kind_type: &["indicator"],
        outcome: None,
        severity: 8,
        message: format!("{} from {} ({} hits)", r.kind, r.ip, r.count),
    });
    doc.body["rule"] = json!({ "name": r.kind, "ruleset": "kymo-monitor" });
    if !r.ip.is_empty() {
        doc.body["source"] = json!({ "ip": r.ip });
    }
    if let Some(u) = user(r.user_id, r.username.as_deref(), None) {
        doc.body["user"] = u;
    }
    doc.body["kymo"] = json!({
        "alert": {
            "kind": r.kind,
            "count": r.count,
            "first_at": rfc3339(r.first_at),
            "last_at": rfc3339(r.last_at),
            "status": r.status,
            "evidence": evidence,
        }
    });
    doc
}

fn request_doc(tag: &str, r: RequestRow) -> Doc {
    let failed = r.status >= 400;
    let mut doc = head(Head {
        tag,
        stream: Stream::Request,
        id: r.id,
        at: r.at,
        action: "http_request",
        kind: "event",
        category: &["web"],
        kind_type: &["access"],
        outcome: Some(if failed { "failure" } else { "success" }),
        severity: match r.status {
            500.. => 5,
            401 | 403 | 429 => 4,
            400.. => 3,
            _ => 1,
        },
        message: format!("{} {} {}", r.method, r.path, r.status),
    });
    doc.body["http"] = json!({
        "request": { "method": r.method },
        "response": { "status_code": r.status },
    });
    let mut url = json!({ "path": r.path });
    if !r.query.is_empty() {
        url["query"] = json!(r.query);
    }
    doc.body["url"] = url;
    doc.body["source"] = json!({ "ip": r.ip });
    if !r.ua.is_empty() {
        doc.body["user_agent"] = json!({ "original": r.ua });
    }
    if let Some(u) = user(r.user_id, r.username.as_deref(), None) {
        doc.body["user"] = u;
    }
    doc.body["event"]["duration"] = json!(r.ms.saturating_mul(1_000_000));
    doc.body["kymo"] = json!({ "request": { "route": r.route, "staff": r.staff } });
    doc
}

fn lab_doc(tag: &str, r: LabRow) -> Doc {
    let up = r.reachable != 0;
    let guard = r.guard_active != 0;
    let full = r.fullness.unwrap_or(0);
    let mut doc = head(Head {
        tag,
        stream: Stream::Lab,
        id: r.rid,
        at: r.at,
        action: if up {
            "lab_host_sample"
        } else {
            "lab_host_unreachable"
        },
        kind: "metric",
        category: &["host"],
        kind_type: &["info"],
        outcome: Some(if up { "success" } else { "failure" }),
        severity: if !up {
            7
        } else if guard || full >= 90 {
            5
        } else {
            1
        },
        message: if up {
            format!(
                "lab host {}: {} running, {} starting, cpu {}%, memory {}/{} MB, {}% full{}",
                r.name,
                r.running.unwrap_or(0),
                r.starting.unwrap_or(0),
                r.cpu_pct.unwrap_or(0),
                r.mem_used_mb.unwrap_or(0),
                r.mem_total_mb.unwrap_or(0),
                full,
                if guard { ", guard active" } else { "" }
            )
        } else {
            format!("lab host {} does not answer", r.name)
        },
    });
    doc.body["host"] = json!({ "name": r.name });
    if let Some(cpu) = r.cpu_pct {
        doc.body["host"]["cpu"] =
            json!({ "usage": f64::from(i32::try_from(cpu).unwrap_or(0)) / 100.0 });
    }
    doc.body["kymo"] = json!({
        "lab_host": {
            "id": r.lab_host_id,
            "name": r.name,
            "reachable": up,
            "cpu_pct": r.cpu_pct,
            "mem_used_mb": r.mem_used_mb,
            "mem_total_mb": r.mem_total_mb,
            "disk_free_mb": r.disk_free_mb,
            "disk_total_mb": r.disk_total_mb,
            "running": r.running,
            "starting": r.starting,
            "fullness_pct": r.fullness,
            "guard_active": guard,
        }
    });
    doc
}

/// One line of a lab host's own log: what it did for an instance, as it reported it.
fn lab_log_doc(tag: &str, r: LabLogRow) -> Doc {
    let failed = r.action.contains("failed");
    let mut doc = head(Head {
        tag,
        stream: Stream::LabLog,
        id: r.id,
        at: r.at,
        action: &r.action,
        kind: "event",
        category: &["process"],
        kind_type: &[if failed { "error" } else { "info" }],
        outcome: Some(if failed { "failure" } else { "success" }),
        severity: if failed { 5 } else { 2 },
        message: format!("lab host {}: {} {} {}", r.host, r.action, r.name, r.detail)
            .trim_end()
            .to_owned(),
    });
    doc.body["host"] = json!({ "name": r.host });
    doc.body["kymo"] = json!({
        "lab_log": {
            "lab_host_id": r.lab_host_id,
            "lab_host": r.host,
            "action": r.action,
            "instance": r.name,
            "detail": r.detail,
        }
    });
    doc
}

fn submission_doc(tag: &str, r: SubmissionRow) -> Doc {
    let correct = r.verdict == "correct";
    let title = r
        .challenge
        .clone()
        .unwrap_or_else(|| format!("#{}", r.challenge_id));
    let who = r
        .username
        .clone()
        .unwrap_or_else(|| format!("user #{}", r.user_id));
    let mut doc = head(Head {
        tag,
        stream: Stream::Submission,
        id: r.id,
        at: r.at,
        action: "flag_submission",
        kind: "event",
        category: &["process"],
        kind_type: &["info"],
        outcome: Some(if correct { "success" } else { "failure" }),
        severity: if correct { 1 } else { 2 },
        message: format!("{who}: {} on {title}", r.verdict),
    });
    doc.body["source"] = json!({ "ip": r.ip });
    if let Some(u) = user(Some(r.user_id), r.username.as_deref(), None) {
        doc.body["user"] = u;
    }
    doc.body["kymo"] = json!({
        "submission": {
            "event": r.event_slug,
            "challenge_id": r.challenge_id,
            "challenge": r.challenge,
            "participant_kind": r.participant_kind,
            "participant_id": r.participant_id,
            "verdict": r.verdict,
            "item_id": r.item_id,
            "flag_id": r.flag_id,
        }
    });
    doc
}

/// One whole minute of the platform: how many requests, how many failed, how slow, who was
/// active. The latest minute also says how many instances are live and how many lab hosts
/// answer right now (older minutes, written after a stop, would carry today's numbers, so
/// they leave those out).
async fn health_doc(
    pool: &SqlitePool,
    tag: &str,
    minute: i64,
    latest: bool,
) -> Result<Doc, ApiError> {
    let from = minute * 60;
    let (total, client_errors, server_errors, avg_ms, max_ms, users, ips): (
        i64,
        i64,
        i64,
        f64,
        i64,
        i64,
        i64,
    ) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(status >= 400 AND status < 500), 0), COALESCE(SUM(status >= 500), 0),
                CAST(COALESCE(AVG(ms), 0) AS REAL), COALESCE(MAX(ms), 0), COUNT(DISTINCT user_id), COUNT(DISTINCT ip)
         FROM request_log WHERE at >= ? AND at < ?",
    )
    .bind(from)
    .bind(from + 60)
    .fetch_one(pool)
    .await?;
    let mut platform = json!({
        "requests": total,
        "client_errors": client_errors,
        "server_errors": server_errors,
        "avg_ms": avg_ms.round(),
        "max_ms": max_ms,
        "active_users": users,
        "active_ips": ips,
    });
    if latest {
        let (running, starting): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(state = 'running'), 0), COALESCE(SUM(state = 'starting'), 0) FROM instance WHERE state IN ('running', 'starting')",
        )
        .fetch_one(pool)
        .await?;
        let (hosts, down): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(SUM(last_error IS NOT NULL), 0) FROM lab_host WHERE enabled = 1",
        )
        .fetch_one(pool)
        .await?;
        platform["instances_running"] = json!(running);
        platform["instances_starting"] = json!(starting);
        platform["lab_hosts"] = json!(hosts);
        platform["lab_hosts_down"] = json!(down);
    }
    let severity = if server_errors > 0 {
        5
    } else if avg_ms >= 1_000.0 {
        4
    } else {
        1
    };
    let mut doc = head(Head {
        tag,
        stream: Stream::Health,
        id: minute,
        at: from + 59,
        action: "platform_heartbeat",
        kind: "metric",
        category: &["web"],
        kind_type: &["info"],
        outcome: Some(if server_errors > 0 {
            "failure"
        } else {
            "success"
        }),
        severity,
        message: format!(
            "{total} requests, {server_errors} server errors, {client_errors} client errors, {} ms on average",
            avg_ms.round()
        ),
    });
    doc.body["kymo"] = json!({ "platform": platform });
    Ok(doc)
}

/// A harmless event, to prove the SIEM reads what the platform writes.
pub fn test_doc(tag: &str, now: i64) -> Doc {
    let mut doc = head(Head {
        tag,
        stream: Stream::Audit,
        id: 0,
        at: now,
        action: "siem_test",
        kind: "event",
        category: &["configuration"],
        kind_type: &["info"],
        outcome: Some("success"),
        severity: 1,
        message: "Kymo SIEM export test event".into(),
    });
    doc.id = format!("{tag}-test-{now}");
    doc.body["event"]["id"] = json!(doc.id);
    doc
}

/// Where a reader is in each stream: the last id read from audit, ban, alert, request log, lab
/// samples, submissions, heartbeats (a minute count) and lab host log lines. Written as
/// `audit.ban.alert.request.lab.submission.health.lablog`, for example
/// `120.4.2.9930.77.310.29941000.58`. A cursor from before the newer streams existed (four or
/// seven numbers) is still read; the missing ones start at zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor(pub [i64; STREAMS]);

impl Cursor {
    pub fn parse(raw: &str) -> Option<Cursor> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Some(Cursor::default());
        }
        let parts: Vec<i64> = raw
            .split('.')
            .map(|p| p.parse::<i64>().ok().filter(|n| *n >= 0))
            .collect::<Option<_>>()?;
        if ![LEGACY_STREAMS, BEFORE_LAB_LOG_STREAMS, STREAMS].contains(&parts.len()) {
            return None;
        }
        let mut all = [0i64; STREAMS];
        all[..parts.len()].copy_from_slice(&parts);
        Some(Cursor(all))
    }

    fn get(self, stream: Stream) -> i64 {
        self.0[stream.index()]
    }

    fn set(&mut self, stream: Stream, id: i64) {
        self.0[stream.index()] = id;
    }
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<String> = self.0.iter().map(i64::to_string).collect();
        write!(f, "{}", parts.join("."))
    }
}

/// The next events after `from`, up to `limit` rows from each table, oldest first, and the
/// cursor to ask with next time. A filtered out request still moves the cursor.
pub async fn page(
    pool: &SqlitePool,
    now: i64,
    from: Cursor,
    limit: i64,
    requests: RequestMode,
) -> Result<(Vec<Doc>, Cursor), ApiError> {
    let tag = crate::run_tag::tag(pool).await?;
    let mut next = from;
    let mut docs = Vec::new();
    for stream in Stream::ALL {
        if stream == Stream::Request && requests == RequestMode::Off {
            next.set(
                stream,
                newest(pool, stream, now).await?.max(from.get(stream)),
            );
            continue;
        }
        let (batch, last) =
            read(pool, &tag, stream, from.get(stream), limit, requests, now).await?;
        if let Some(last) = last {
            next.set(stream, last);
        }
        docs.extend(batch);
    }
    docs.sort_by(|a, b| {
        a.body["@timestamp"]
            .as_str()
            .cmp(&b.body["@timestamp"].as_str())
    });
    Ok((docs, next))
}

/// The cursor that reads only the last `n` rows of each table, for a preview.
pub async fn tail(pool: &SqlitePool, now: i64, n: i64) -> Result<Cursor, ApiError> {
    let mut c = Cursor::default();
    for stream in Stream::ALL {
        c.set(stream, (newest(pool, stream, now).await? - n).max(0));
    }
    Ok(c)
}

/// How many events the file writer still has to write, per table. Requests it would leave out
/// (successes under `errors`, all of them under `off`) are not counted.
pub async fn backlog(
    pool: &SqlitePool,
    now: i64,
    requests: RequestMode,
) -> Result<Value, ApiError> {
    let mut out = serde_json::Map::new();
    for s in Stream::ALL {
        let after = cursor(pool, s).await?.unwrap_or(0);
        let waiting = match (s, requests) {
            (Stream::Request, RequestMode::Off) => 0,
            (Stream::Request, RequestMode::Errors) => {
                sqlx::query_scalar::<_, i64>(
                    "SELECT COUNT(*) FROM request_log WHERE id > ? AND status >= 400",
                )
                .bind(after)
                .fetch_one(pool)
                .await?
            }
            (Stream::Health, _) => {
                (newest(pool, s, now).await? - after).clamp(0, HEALTH_BACKFILL_MINUTES)
            }
            _ => (newest(pool, s, now).await? - after).max(0),
        };
        out.insert(s.name().into(), json!(waiting));
    }
    Ok(Value::Object(out))
}

// ---------- the file ----------

/// Appends events to the file, moving it to `<file>.1` first once it is past its size.
pub async fn append(sink: &FileSink, docs: &[Doc]) -> Result<(), String> {
    let path = &sink.path;
    let shown = path.display();
    if let Ok(meta) = tokio::fs::metadata(path).await
        && meta.len() >= sink.max_bytes
    {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        tokio::fs::rename(path, &old)
            .await
            .map_err(|e| format!("rotating {shown}: {e}"))?;
    }
    let mut options = tokio::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    options.mode(0o640);
    let mut file = options
        .open(path)
        .await
        .map_err(|e| format!("{shown}: {e}"))?;
    let mut all = String::new();
    for d in docs {
        all.push_str(&d.body.to_string());
        all.push('\n');
    }
    file.write_all(all.as_bytes())
        .await
        .map_err(|e| format!("{shown}: {e}"))?;
    file.flush().await.map_err(|e| format!("{shown}: {e}"))
}

/// One pass of the file writer: appends what was recorded since the last pass, and returns how
/// many events it wrote. A cursor moves only once its events are written, so a full disk or a
/// missing folder loses nothing that the database still holds.
pub async fn write_file(state: &AppState, sink: &FileSink) -> Result<u64, ApiError> {
    let pool = &state.pool;
    let tag = crate::run_tag::tag(pool).await?;
    let mut st = status(pool).await?;
    st.last_run_at = Some(state.now());
    let mut written = 0u64;
    let mut failure = None;
    let now = state.now();
    'streams: for stream in Stream::ALL {
        if stream == Stream::Request && sink.requests == RequestMode::Off {
            set_cursor(pool, stream, newest(pool, stream, now).await?).await?;
            continue;
        }
        let mut after = cursor(pool, stream).await?.unwrap_or(0);
        for _ in 0..MAX_BATCHES {
            let (docs, last) = read(pool, &tag, stream, after, BATCH, sink.requests, now).await?;
            let Some(last) = last else { break };
            if !docs.is_empty()
                && let Err(e) = append(sink, &docs).await
            {
                failure = Some(e);
                break 'streams;
            }
            written += docs.len() as u64;
            set_cursor(pool, stream, last).await?;
            after = last;
        }
    }
    st.written_total += written;
    match failure {
        Some(e) => {
            tracing::warn!("SIEM file: {e}");
            st.last_error = Some(e);
            st.last_error_at = st.last_run_at;
        }
        None => {
            st.last_ok_at = st.last_run_at;
            st.last_error = None;
        }
    }
    save_status(pool, &st).await?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_utc_rfc3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_767_225_600), "2026-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_796_234_296), "2026-12-02T17:58:16Z");
    }

    #[test]
    fn a_cursor_reads_back_what_it_wrote_and_refuses_anything_else() {
        let c = Cursor([120, 4, 2, 9930, 77, 310, 29_941_000, 58]);
        assert_eq!(c.to_string(), "120.4.2.9930.77.310.29941000.58");
        assert_eq!(Cursor::parse("120.4.2.9930.77.310.29941000.58"), Some(c));
        // Cursors from before the newer streams still work.
        assert_eq!(
            Cursor::parse("120.4.2.9930"),
            Some(Cursor([120, 4, 2, 9930, 0, 0, 0, 0]))
        );
        assert_eq!(
            Cursor::parse("120.4.2.9930.77.310.29941000"),
            Some(Cursor([120, 4, 2, 9930, 77, 310, 29_941_000, 0]))
        );
        assert_eq!(Cursor::parse(""), Some(Cursor::default()));
        for bad in [
            "1.2.3",
            "1.2.3.4.5",
            "1.2.3.4.5.6",
            "a.b.c.d",
            "1.-2.3.4",
            "1..3.4",
        ] {
            assert_eq!(Cursor::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn request_modes_are_named() {
        assert_eq!(RequestMode::parse("errors"), Some(RequestMode::Errors));
        assert_eq!(RequestMode::parse(" all "), Some(RequestMode::All));
        assert_eq!(RequestMode::parse("some"), None);
        assert_eq!(RequestMode::default(), RequestMode::All);
    }
}
