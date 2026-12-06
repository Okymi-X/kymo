//! Monitoring endpoints: the request log, rate rules, bans and the moderation audit trail.
//! Reading needs the monitor permission; changing rules or bans needs the moderation one.

use std::str::FromStr;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use kymo_core::Permission;
use kymo_monitor::{BanKind, Rule, Scope, expiry, parse_subject};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{ClientIp, Require, needs};
use crate::error::ApiError;
use crate::monitor::reload;
use crate::monitor_store::{self as store, LogFilter, NewBan, RuleFields};
use crate::routes::admin_challenges::{HistoryQuery, submissions_page};
use crate::state::AppState;
use crate::{text, users};

const MAX_PER_PAGE: i64 = 100;
const MAX_BAN_SECS: i64 = 31_536_000;

fn bad(message: &str) -> ApiError {
    ApiError::BadRequest(message.into())
}

#[derive(Deserialize)]
pub struct RequestsQuery {
    ip: Option<String>,
    user_id: Option<i64>,
    route: Option<String>,
    status: Option<i64>,
    min_status: Option<i64>,
    since: Option<i64>,
    until: Option<i64>,
    page: Option<i64>,
    per_page: Option<i64>,
}

pub async fn requests(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Query(q): Query<RequestsQuery>,
) -> Result<Json<store::LogPage>, ApiError> {
    state.monitor().flush().await;
    let filter = LogFilter {
        ip: q.ip.filter(|v| !v.is_empty()),
        user_id: q.user_id,
        route: q.route.filter(|v| !v.is_empty()),
        status: q.status,
        min_status: q.min_status,
        since: q.since,
        until: q.until,
    };
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(50).clamp(1, MAX_PER_PAGE);
    Ok(Json(
        store::requests(&state.pool, &filter, page, per_page).await?,
    ))
}

#[derive(Deserialize)]
pub struct SummaryQuery {
    minutes: Option<i64>,
}

pub async fn summary(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Query(q): Query<SummaryQuery>,
) -> Result<Json<store::Summary>, ApiError> {
    state.monitor().flush().await;
    let minutes = q.minutes.unwrap_or(60).clamp(1, 7 * 24 * 60);
    Ok(Json(
        store::summary(&state.pool, state.now() - minutes * 60).await?,
    ))
}

pub async fn submissions(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Path(event_id): Path<i64>,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<crate::jeopardy_store::SubmissionPage>, ApiError> {
    submissions_page(&state, event_id, q).await
}

// ---------- rules ----------

#[derive(Deserialize)]
pub struct RuleBody {
    endpoint: String,
    max_requests: u32,
    window_secs: i64,
    #[serde(default = "default_scope")]
    scope: String,
    strikes_to_ban: Option<u32>,
    #[serde(default)]
    ban_secs: i64,
    #[serde(default = "yes")]
    enabled: bool,
}

fn default_scope() -> String {
    "ip".into()
}

fn yes() -> bool {
    true
}

impl RuleBody {
    fn fields(&self) -> Result<RuleFields<'_>, ApiError> {
        let scope = Scope::parse(&self.scope).ok_or_else(|| bad("scope is ip or user"))?;
        let rule = Rule {
            id: 0,
            endpoint: self.endpoint.trim().to_owned(),
            max_requests: self.max_requests,
            window_secs: self.window_secs,
            scope,
            strikes_to_ban: self.strikes_to_ban,
            ban_secs: self.ban_secs,
        };
        rule.validate()
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        Ok(RuleFields {
            endpoint: self.endpoint.trim(),
            max_requests: self.max_requests,
            window_secs: self.window_secs,
            scope,
            strikes_to_ban: self.strikes_to_ban,
            ban_secs: self.ban_secs,
            enabled: self.enabled,
        })
    }
}

pub async fn list_rules(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "rules": store::rules(&state.pool).await? })))
}

pub async fn create_rule(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Json(body): Json<RuleBody>,
) -> Result<(StatusCode, Json<store::RuleRow>), ApiError> {
    let fields = body.fields()?;
    let id = store::insert_rule(&state.pool, &fields, state.now()).await?;
    store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "rule_create",
        "rule",
        id,
        fields.endpoint,
    )
    .await?;
    reload(&state).await?;
    Ok((
        StatusCode::CREATED,
        Json(store::rule_by_id(&state.pool, id).await?),
    ))
}

pub async fn update_rule(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RuleBody>,
) -> Result<Json<store::RuleRow>, ApiError> {
    store::rule_by_id(&state.pool, id).await?;
    let fields = body.fields()?;
    store::update_rule(&state.pool, id, &fields).await?;
    store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "rule_update",
        "rule",
        id,
        fields.endpoint,
    )
    .await?;
    reload(&state).await?;
    Ok(Json(store::rule_by_id(&state.pool, id).await?))
}

pub async fn delete_rule(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let row = store::rule_by_id(&state.pool, id).await?;
    store::delete_rule(&state.pool, id).await?;
    store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "rule_delete",
        "rule",
        id,
        &row.endpoint,
    )
    .await?;
    reload(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- bans ----------

pub async fn list_bans(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let now = state.now();
    // A user ban stores the account id; staff need the name to know who it is.
    let names: std::collections::HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
        "SELECT CAST(u.id AS TEXT), u.username FROM user u \
         WHERE CAST(u.id AS TEXT) IN (SELECT subject FROM ban WHERE kind = 'user')",
    )
    .fetch_all(&state.pool)
    .await?
    .into_iter()
    .collect();
    let bans: Vec<Value> = store::bans(&state.pool)
        .await?
        .into_iter()
        .map(|b| {
            let active = b.lifted_at.is_none() && kymo_monitor::is_active(b.expires_at, now);
            let username = (b.kind == "user")
                .then(|| names.get(&b.subject).cloned())
                .flatten();
            let mut value = serde_json::to_value(&b).unwrap_or(Value::Null);
            value["active"] = json!(active);
            value["username"] = json!(username);
            value
        })
        .collect();
    Ok(Json(json!({ "bans": bans })))
}

#[derive(Deserialize)]
pub struct BanBody {
    kind: String,
    /// An IP address, or a user id. For a user ban, `username` can be sent instead.
    #[serde(default)]
    subject: String,
    /// The account to ban, by its username (any letter case). Used for `kind: "user"`.
    #[serde(default)]
    username: Option<String>,
    reason: String,
    /// Seconds; leave out for a permanent ban.
    duration_secs: Option<i64>,
}

/// Validates and records a ban made by a person: nobody bans themselves, their own address or
/// staff. Returns the id of the ban.
async fn apply_ban(
    state: &AppState,
    who: &crate::auth::Caller,
    own_ip: std::net::IpAddr,
    kind: BanKind,
    subject_raw: &str,
    reason: &str,
    duration_secs: Option<i64>,
) -> Result<i64, ApiError> {
    let subject = parse_subject(kind, subject_raw)
        .ok_or_else(|| bad("subject is an IP address, or a user id"))?;
    let reason = reason.trim();
    if reason.is_empty()
        || reason.chars().count() > 200
        || crate::text::screened(reason).any(text::is_hidden_char)
    {
        return Err(bad("give a reason of at most 200 characters"));
    }
    if duration_secs.is_some_and(|d| !(1..=MAX_BAN_SECS).contains(&d)) {
        return Err(bad(
            "duration_secs is 1 to 31536000, or leave it out for permanent",
        ));
    }
    match kind {
        BanKind::Ip if subject == own_ip.to_string() => {
            return Err(ApiError::Conflict("you cannot ban your own address".into()));
        }
        BanKind::User => {
            let id: i64 = subject.parse().map_err(|_| ApiError::Internal)?;
            if who.user_id == Some(id) {
                return Err(ApiError::Conflict("you cannot ban yourself".into()));
            }
            let target = users::by_id(&state.pool, id).await?;
            let role = kymo_core::Role::from_str(&target.role).map_err(|_| ApiError::Internal)?;
            if state.can(role, Permission::Monitor).await? {
                return Err(ApiError::Denied(
                    "staff accounts cannot be banned here; change their role under Users first"
                        .into(),
                ));
            }
        }
        BanKind::Ip => {}
    }
    let now = state.now();
    let expires_at = expiry(now, duration_secs);
    let id = store::insert_ban(
        &state.pool,
        &NewBan {
            kind,
            subject: &subject,
            reason,
            auto: false,
            created_by: who.user_id,
            now,
            expires_at,
        },
    )
    .await?;
    if kind == BanKind::User {
        let user_id: i64 = subject.parse().map_err(|_| ApiError::Internal)?;
        users::moderate(&state.pool, user_id, None, Some(true)).await?;
    }
    store::audit(
        &state.pool,
        now,
        Some(who),
        "ban_create",
        kind.as_str(),
        &subject,
        reason,
    )
    .await?;
    reload(state).await?;
    if kind == BanKind::User {
        crate::vpn::sync_quiet(state).await;
        if let Ok(user_id) = subject.parse::<i64>() {
            crate::notify::hooks::account_ban(state, user_id, true).await;
        }
    }
    Ok(id)
}

pub async fn create_ban(
    who: Require<needs::ModerateBans>,
    ClientIp(own_ip): ClientIp,
    State(state): State<AppState>,
    Json(body): Json<BanBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let kind = BanKind::parse(&body.kind).ok_or_else(|| bad("kind is ip or user"))?;
    // A person types a username, not an id: look the account up here, then ban it by id.
    let subject = match (kind, body.username.as_deref().map(str::trim)) {
        (BanKind::User, Some(name)) if !name.is_empty() => {
            let found: Option<i64> =
                sqlx::query_scalar("SELECT id FROM user WHERE username = ? COLLATE NOCASE")
                    .bind(name)
                    .fetch_optional(&state.pool)
                    .await?;
            found
                .ok_or_else(|| ApiError::Conflict("no account has that username".into()))?
                .to_string()
        }
        _ => body.subject.clone(),
    };
    let id = apply_ban(
        &state,
        &who.0,
        own_ip,
        kind,
        &subject,
        &body.reason,
        body.duration_secs,
    )
    .await?;
    let row = store::ban_by_id(&state.pool, id).await?;
    Ok((StatusCode::CREATED, Json(json!(row))))
}

/// How many accounts and browsers used an address in the last day, so a moderator sees that
/// an address is shared (a venue, a campus NAT) before banning everyone behind it.
pub async fn address_use(
    _who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(ip): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let ip: std::net::IpAddr = ip.parse().map_err(|_| bad("not an IP address"))?;
    let since = state.now() - 86_400;
    let used = store::address_use(&state.pool, &ip.to_string(), since).await?;
    Ok(Json(json!({
        "ip": ip.to_string(),
        "since": since,
        "accounts": used.accounts,
        "devices": used.devices,
        "requests": used.requests,
        // More than one person: banning the address blocks all of them.
        "shared": used.accounts > 1 || used.devices > 1,
    })))
}

pub async fn lift_ban(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let ban = store::ban_by_id(&state.pool, id).await?;
    if ban.lifted_at.is_some() {
        return Err(ApiError::Conflict("this ban was already lifted".into()));
    }
    let now = state.now();
    store::lift_ban(&state.pool, id, now, who.0.user_id).await?;
    if ban.kind == "user"
        && let Ok(user_id) = ban.subject.parse::<i64>()
    {
        users::moderate(&state.pool, user_id, None, Some(false)).await?;
    }
    store::audit(
        &state.pool,
        now,
        Some(&who.0),
        "ban_lift",
        &ban.kind,
        &ban.subject,
        "",
    )
    .await?;
    reload(&state).await?;
    if ban.kind == "user" {
        crate::vpn::sync_quiet(&state).await;
        if let Ok(user_id) = ban.subject.parse::<i64>() {
            crate::notify::hooks::account_ban(&state, user_id, false).await;
        }
    }
    Ok(Json(json!(store::ban_by_id(&state.pool, id).await?)))
}

// ---------- audit ----------

#[derive(Deserialize)]
pub struct AuditQuery {
    action: Option<String>,
    actor: Option<i64>,
    /// Looks in the address, target, detail and actor name.
    q: Option<String>,
    page: Option<i64>,
    per_page: Option<i64>,
}

pub async fn audit(
    _: Require<needs::ViewAudit>,
    State(state): State<AppState>,
    Query(q): Query<AuditQuery>,
) -> Result<Json<store::AuditPage>, ApiError> {
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(50).clamp(1, MAX_PER_PAGE);
    Ok(Json(
        store::audit_page(
            &state.pool,
            q.action.as_deref().filter(|a| !a.is_empty()),
            q.actor,
            q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
            page,
            per_page,
        )
        .await?,
    ))
}

// ---------- alerts and detectors ----------

use crate::monitor_alerts::{self as alerts, AlertFilter};
use kymo_monitor::{DetectorConfig, DetectorKind};

#[derive(Deserialize)]
pub struct AlertsQuery {
    /// `open`, `handled` or `all`. Open when left out.
    status: Option<String>,
    /// `players` to leave out visitors known only by address.
    who: Option<String>,
    page: Option<i64>,
    per_page: Option<i64>,
}

pub async fn list_alerts(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Query(q): Query<AlertsQuery>,
) -> Result<Json<alerts::AlertPage>, ApiError> {
    let filter = AlertFilter {
        status: q.status.unwrap_or_else(|| "open".into()),
        players_only: q.who.as_deref() == Some("players"),
    };
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(25).clamp(1, MAX_PER_PAGE);
    Ok(Json(
        alerts::alerts(&state.pool, &filter, page, per_page).await?,
    ))
}

/// One alert with the requests behind it and the subject's activity around it.
pub async fn alert_details(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    state.monitor().flush().await;
    let alert = alerts::alert_by_id(&state.pool, id).await?;
    let (from, to) = (alert.first_at - 300, alert.last_at + 300);
    let filter = LogFilter {
        ip: alert.user_id.is_none().then(|| alert.ip.clone()),
        user_id: alert.user_id,
        route: None,
        status: None,
        min_status: None,
        since: Some(from),
        until: Some(to),
    };
    let requests = store::requests(&state.pool, &filter, 1, 100).await?;
    let trend = alerts::subject_trend(&state.pool, alert.user_id, &alert.ip, from, to).await?;
    Ok(Json(json!({
        "alert": alert,
        "requests": requests.requests,
        "request_total": requests.total,
        "trend": trend,
    })))
}

#[derive(Deserialize)]
pub struct DismissBody {
    #[serde(default)]
    note: String,
}

pub async fn dismiss_alert(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<DismissBody>,
) -> Result<Json<alerts::AlertOut>, ApiError> {
    let note = body.note.trim();
    if note.chars().count() > 300
        || crate::text::screened(note).any(|c| text::is_hidden_char(c) && c != '\n')
    {
        return Err(bad("the note is at most 300 characters"));
    }
    let alert = alerts::alert_by_id(&state.pool, id).await?;
    if alert.status != "open" {
        return Err(ApiError::Conflict("this alert was already handled".into()));
    }
    let now = state.now();
    alerts::close_alert(&state.pool, id, "dismissed", note, who.0.user_id, None, now).await?;
    store::audit(
        &state.pool,
        now,
        Some(&who.0),
        "alert_dismiss",
        "alert",
        id,
        note,
    )
    .await?;
    Ok(Json(alerts::alert_by_id(&state.pool, id).await?))
}

#[derive(Deserialize)]
pub struct BanAlertBody {
    /// `user` or `ip`. A player's alert may ban either; a visitor's only the address.
    kind: String,
    /// Seconds; leave out for permanent.
    duration_secs: Option<i64>,
    #[serde(default)]
    reason: String,
}

pub async fn ban_from_alert(
    who: Require<needs::ModerateBans>,
    ClientIp(own_ip): ClientIp,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<BanAlertBody>,
) -> Result<Json<alerts::AlertOut>, ApiError> {
    let alert = alerts::alert_by_id(&state.pool, id).await?;
    if alert.status != "open" {
        return Err(ApiError::Conflict("this alert was already handled".into()));
    }
    let kind = BanKind::parse(&body.kind).ok_or_else(|| bad("kind is ip or user"))?;
    let subject = match (kind, alert.user_id) {
        (BanKind::User, Some(user)) => user.to_string(),
        (BanKind::User, None) => return Err(bad("this alert is about a visitor: ban the address")),
        (BanKind::Ip, _) => alert.ip.clone(),
    };
    let reason = if body.reason.trim().is_empty() {
        format!("{} (alert {id})", alert.label)
    } else {
        body.reason.clone()
    };
    let ban_id = apply_ban(
        &state,
        &who.0,
        own_ip,
        kind,
        &subject,
        &reason,
        body.duration_secs,
    )
    .await?;
    alerts::close_alert(
        &state.pool,
        id,
        "banned",
        &reason,
        who.0.user_id,
        Some(ban_id),
        state.now(),
    )
    .await?;
    Ok(Json(alerts::alert_by_id(&state.pool, id).await?))
}

pub async fn list_detectors(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "detectors": alerts::detector_list(&state.pool).await? }),
    ))
}

pub async fn save_detector(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Json(body): Json<DetectorConfig>,
) -> Result<Json<Value>, ApiError> {
    let kind = DetectorKind::parse(&kind).ok_or(ApiError::NotFound)?;
    body.validate().map_err(bad)?;
    let now = state.now();
    alerts::save_config(&state.pool, kind, &body, now).await?;
    store::audit(
        &state.pool,
        now,
        Some(&who.0),
        "detector_update",
        "detector",
        kind.as_str(),
        &format!(
            "enabled={} alert_at={} ban_at={:?} window={}s ban={:?}s",
            body.enabled, body.alert_at, body.ban_at, body.window_secs, body.ban_secs
        ),
    )
    .await?;
    Ok(Json(
        json!({ "detectors": alerts::detector_list(&state.pool).await? }),
    ))
}

pub async fn reset_detector(
    who: Require<needs::ModerateBans>,
    State(state): State<AppState>,
    Path(kind): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let kind = DetectorKind::parse(&kind).ok_or(ApiError::NotFound)?;
    alerts::reset_config(&state.pool, kind).await?;
    store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "detector_reset",
        "detector",
        kind.as_str(),
        "",
    )
    .await?;
    Ok(Json(
        json!({ "detectors": alerts::detector_list(&state.pool).await? }),
    ))
}

// ---------- graphs ----------

#[derive(Deserialize)]
pub struct SeriesQuery {
    minutes: Option<i64>,
}

pub async fn series(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Query(q): Query<SeriesQuery>,
) -> Result<Json<alerts::Series>, ApiError> {
    state.monitor().flush().await;
    let minutes = q.minutes.unwrap_or(60).clamp(5, 7 * 24 * 60);
    Ok(Json(
        alerts::series(&state.pool, state.now(), minutes).await?,
    ))
}

pub async fn hot(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Query(q): Query<SeriesQuery>,
) -> Result<Json<alerts::HotLists>, ApiError> {
    state.monitor().flush().await;
    let minutes = q.minutes.unwrap_or(5).clamp(1, 60);
    Ok(Json(alerts::hot(&state.pool, state.now(), minutes).await?))
}

pub async fn heatmap(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
) -> Result<Json<alerts::Heat>, ApiError> {
    state.monitor().flush().await;
    Ok(Json(alerts::heatmap(&state.pool, state.now()).await?))
}
