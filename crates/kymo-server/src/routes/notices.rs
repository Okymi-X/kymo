//! A signed in account's own notices: the inbox, the live stream, the banners, and the
//! organizer's announcements to an event. Every query is bound to the caller's own user id, so
//! nobody ever reads another account's notices. The legacy organizer password session has no
//! account and gets an empty inbox.

use std::convert::Infallible;
use std::pin::Pin;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, KeepAliveStream, Sse};
use futures_core::Stream;
use kymo_jeopardy::RateRule;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::auth::{MaybeCaller, Require, needs};
use crate::error::ApiError;
use crate::event_store;
use crate::notify::{self, Lang, NoticeOut, NoticeSpec, NotifyError, Page, Recipients, Severity};
use crate::state::AppState;
use crate::tokens;

const MAX_TITLE: usize = 120;
const MAX_BODY: usize = 2000;
/// Announcements per organizer and event: a handful a minute, then a pause.
const ANNOUNCE_RATE: RateRule = RateRule {
    max_attempts: 5,
    window_secs: 60,
    lockout_secs: 60,
};

type NoticeStream = Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>>;

fn failed(e: NotifyError) -> ApiError {
    tracing::warn!("notices: {e}");
    ApiError::Internal
}

/// The caller's account id, or none for a session without an account.
/// Whose inbox a caller reads: their account, or for the server-password organizer (an admin
/// without an account) the built-in organizer account.
async fn account(state: &AppState, caller: MaybeCaller) -> Result<Option<i64>, ApiError> {
    let caller = caller.0.ok_or(ApiError::Unauthorized)?;
    match caller.user_id {
        Some(id) => Ok(Some(id)),
        None if caller.role == kymo_core::Role::Admin => {
            Ok(crate::users::console_id(&state.pool).await?)
        }
        None => Ok(None),
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    unread: Option<bool>,
    limit: Option<i64>,
    before: Option<i64>,
    since: Option<i64>,
    lang: Option<String>,
}

/// The inbox, newest first, with the unread count. `since` is what the client polls with when
/// its stream is down.
pub async fn list(
    caller: MaybeCaller,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let Some(user_id) = account(&state, caller).await? else {
        return Ok(Json(json!({ "notices": [], "unread": 0 })));
    };
    let lang = Lang::parse(q.lang.as_deref());
    let now = state.now();
    let rows = notify::inbox(
        &state.pool,
        user_id,
        Page {
            unread_only: q.unread.unwrap_or(false),
            before: q.before,
            since: q.since,
            limit: q.limit.unwrap_or(50),
        },
        now,
    )
    .await
    .map_err(failed)?;
    let notices: Vec<NoticeOut> = rows.iter().map(|r| r.out(lang)).collect();
    let unread = notify::unread_count(&state.pool, user_id, now)
        .await
        .map_err(failed)?;
    Ok(Json(json!({ "notices": notices, "unread": unread })))
}

pub async fn unread_count(
    caller: MaybeCaller,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let count = match account(&state, caller).await? {
        Some(user_id) => notify::unread_count(&state.pool, user_id, state.now())
            .await
            .map_err(failed)?,
        None => 0,
    };
    Ok(Json(json!({ "count": count })))
}

pub async fn read(
    caller: MaybeCaller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let user_id = account(&state, caller).await?.ok_or(ApiError::NotFound)?;
    if notify::mark_read(&state.pool, user_id, id, state.now())
        .await
        .map_err(failed)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn read_all(
    caller: MaybeCaller,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let marked = match account(&state, caller).await? {
        Some(user_id) => notify::mark_all_read(&state.pool, user_id, state.now())
            .await
            .map_err(failed)?,
        None => 0,
    };
    Ok(Json(json!({ "marked": marked })))
}

pub async fn dismiss(
    caller: MaybeCaller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let user_id = account(&state, caller).await?.ok_or(ApiError::NotFound)?;
    if notify::dismiss(&state.pool, user_id, id, state.now())
        .await
        .map_err(failed)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

#[derive(Deserialize)]
pub struct StreamQuery {
    lang: Option<String>,
    /// The same as the `Last-Event-ID` header, for clients that cannot set it.
    after: Option<i64>,
}

fn sse_event(out: &NoticeOut) -> Event {
    Event::default()
        .id(out.id.to_string())
        .event("notice")
        .data(serde_json::to_string(out).unwrap_or_default())
}

/// Live notices of the caller. Each message is a `notice` event whose `id:` is the notice id.
/// A reconnect that sends `Last-Event-ID` (a positive id) first gets every stored notice after
/// it. Live-only notices carry negative ids and are never replayed. If the server falls behind
/// a slow client, a `resync` event tells it to refetch its inbox.
pub async fn stream(
    caller: MaybeCaller,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<StreamQuery>,
) -> Result<Sse<KeepAliveStream<NoticeStream>>, ApiError> {
    let lang = Lang::parse(q.lang.as_deref());
    let Some(user_id) = account(&state, caller).await? else {
        let idle: NoticeStream = Box::pin(crate::shutdown::until_shutdown(tokio_stream::pending()));
        return Ok(Sse::new(idle).keep_alive(KeepAlive::default()));
    };
    let last = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
        .or(q.after)
        .filter(|id| *id > 0);
    // Subscribe before reading the backlog, so nothing written in between is lost; anything
    // that arrives twice is filtered by id below.
    let rx = state.notices().subscribe();
    let backlog = match last {
        Some(after) => notify::after(&state.pool, user_id, after, state.now())
            .await
            .map_err(failed)?,
        None => Vec::new(),
    };
    let floor = backlog.last().map_or(last.unwrap_or(0), |r| r.id);
    let replay: Vec<Result<Event, Infallible>> = backlog
        .iter()
        .map(|r| Ok(sse_event(&r.out(lang))))
        .collect();
    let live = BroadcastStream::new(rx).filter_map(move |msg| match msg {
        Ok(live) if live.row.user_id == user_id && live.gone => Some(Ok(Event::default()
            .event("gone")
            .data(live.row.id.to_string()))),
        Ok(live) if live.row.user_id == user_id && (live.row.id < 0 || live.row.id > floor) => {
            let mut out = live.row.out(lang);
            out.replaces = live.replaces;
            Some(Ok(sse_event(&out)))
        }
        Ok(_) => None,
        Err(_) => Some(Ok(Event::default().event("resync").data("lagged"))),
    });
    let stream: NoticeStream = Box::pin(crate::shutdown::until_shutdown(
        tokio_stream::iter(replay).chain(live),
    ));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

#[derive(Deserialize)]
pub struct LangQuery {
    lang: Option<String>,
}

type TokenOwner = (Option<i64>, Option<bool>);

/// The caller's blocking states, for a banner on every page. This route resolves its own token
/// and, unlike the rest of the API, accepts the session of a banned account, so a banned player
/// who still holds a session is told why nothing works. The gate lets it through for that.
pub async fn banners(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LangQuery>,
) -> Result<Json<Value>, ApiError> {
    let secret = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(ApiError::Unauthorized)?;
    let owner: Option<TokenOwner> = sqlx::query_as(
        "SELECT t.user_id, u.banned FROM token t LEFT JOIN user u ON u.id = t.user_id WHERE t.hash = ? AND (t.expires_at IS NULL OR t.expires_at > ?)",
    )
    .bind(tokens::hash(secret))
    .bind(tokens::now())
    .fetch_optional(&state.pool)
    .await?;
    let Some((user_id, banned)) = owner else {
        return Err(ApiError::Unauthorized);
    };
    let Some(user_id) = user_id else {
        return Ok(Json(json!({ "banners": [] })));
    };
    let list = notify::banners(
        &state,
        user_id,
        banned.unwrap_or(false),
        Lang::parse(q.lang.as_deref()),
    )
    .await
    .map_err(failed)?;
    Ok(Json(json!({ "banners": list })))
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// Every registered participant.
    Event,
    Team {
        team_id: i64,
    },
    User {
        user_id: i64,
    },
}

#[derive(Deserialize)]
pub struct AnnounceBody {
    title: String,
    body: String,
    /// `info` (the default) or `warning`.
    severity: Option<String>,
    to: Target,
}

fn bad(message: &str) -> ApiError {
    ApiError::BadRequest(message.into())
}

/// An organizer's announcement to everyone in the event, one registered team or one registered
/// player. Rate limited per organizer and event, and audited.
pub async fn announce(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<AnnounceBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (title, text) = checked(&body.title, &body.body)?;
    let severity = match body.severity.as_deref().unwrap_or("info") {
        "info" => Severity::Info,
        "warning" => Severity::Warning,
        _ => return Err(bad("severity is info or warning")),
    };
    let event = event_store::by_id(&state.pool, id).await?;
    let (to, target) = match body.to {
        Target::Event => (Recipients::Event(id), "event".to_owned()),
        Target::Team { team_id } => {
            let registered: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM event_participant WHERE event_id = ? AND team_id = ?",
            )
            .bind(id)
            .bind(team_id)
            .fetch_optional(&state.pool)
            .await?;
            registered.ok_or(ApiError::NotFound)?;
            (Recipients::Team(team_id), format!("team {team_id}"))
        }
        Target::User { user_id } => {
            let registered: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM event_participant WHERE event_id = ?1 AND (user_id = ?2 OR team_id IN (SELECT team_id FROM player_team_member WHERE user_id = ?2))",
            )
            .bind(id)
            .bind(user_id)
            .fetch_optional(&state.pool)
            .await?;
            registered.ok_or(ApiError::NotFound)?;
            (Recipients::User(user_id), format!("user {user_id}"))
        }
    };
    // The flag limiter's keys are positive participant ids; organizers use negative ones.
    let key = -who.0.user_id.unwrap_or(0) - 1;
    state
        .rate_check(id, key, &ANNOUNCE_RATE)
        .map_err(|d| ApiError::RateLimited {
            retry_after: d.retry_after_secs,
        })?;
    let sent = notify::deliver(
        &state,
        to,
        NoticeSpec::new("announcement", severity)
            .event(id)
            .link(notify::event_link(&event.kind, &event.slug))
            .param("title", title)
            .param("body", text),
    )
    .await
    .map_err(failed)?;
    crate::monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "notice_announce",
        "event",
        id,
        &format!("to {target} ({} recipients): {title}", sent.len()),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "sent": sent.len() }))))
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Audience {
    /// Every account on the platform that is not banned.
    Everyone,
    /// Everyone registered in one event.
    Event { event_id: i64 },
}

#[derive(Deserialize)]
pub struct BroadcastBody {
    title: String,
    #[serde(default)]
    body: String,
    /// `info` (the default), `success`, `warning` or `error`.
    severity: Option<String>,
    to: Audience,
    /// Also show it as a banner on every page until the player reads it.
    #[serde(default)]
    banner: bool,
    /// Minutes after which it disappears on its own; none keeps it.
    expires_in_minutes: Option<i64>,
}

/// Checks a message's title and text, the same rules as an event announcement.
fn checked<'a>(title: &'a str, text: &'a str) -> Result<(&'a str, &'a str), ApiError> {
    let (title, text) = (title.trim(), text.trim());
    if title.is_empty() || title.chars().count() > MAX_TITLE {
        return Err(bad("the title is 1 to 120 characters"));
    }
    if let Some(found) = crate::text::first_hidden(title, &[]) {
        return Err(crate::text::hidden_error("the title", &found));
    }
    if text.chars().count() > MAX_BODY {
        return Err(bad("the message is at most 2000 characters"));
    }
    if let Some(found) = crate::text::first_hidden(text, &['\n']) {
        return Err(crate::text::hidden_error("the message", &found));
    }
    Ok((title, text))
}

/// A message from the organizers to the whole platform or to one event's players: an update,
/// a maintenance window, a reminder. Optionally a banner on every page, optionally for a while.
/// Rate limited per organizer, audited, and kept so it can be counted and withdrawn.
pub async fn broadcast(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Json(body): Json<BroadcastBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (title, text) = checked(&body.title, &body.body)?;
    let severity = match body.severity.as_deref().unwrap_or("info") {
        "info" => Severity::Info,
        "success" => Severity::Success,
        "warning" => Severity::Warning,
        "error" => Severity::Error,
        _ => return Err(bad("severity is info, success, warning or error")),
    };
    if body
        .expires_in_minutes
        .is_some_and(|m| !(1..=60 * 24 * 30).contains(&m))
    {
        return Err(bad("a message lasts between 1 minute and 30 days"));
    }
    let (to, event_id, link, target) = match body.to {
        Audience::Everyone => (Recipients::Everyone, None, None, "everyone".to_owned()),
        Audience::Event { event_id } => {
            let event = event_store::by_id(&state.pool, event_id).await?;
            if event.effective_state(state.now())? == kymo_core::EventState::Archived {
                return Err(ApiError::Conflict(
                    "this event is archived: its players can no longer be messaged through it"
                        .into(),
                ));
            }
            (
                Recipients::Event(event_id),
                Some(event_id),
                Some(notify::event_link(&event.kind, &event.slug)),
                format!("event {event_id}"),
            )
        }
    };
    // The flag limiter's keys are positive participant ids; organizers use negative ones, and
    // event 0 stands for the platform.
    let key = -who.0.user_id.unwrap_or(0) - 1;
    state
        .rate_check(event_id.unwrap_or(0), key, &ANNOUNCE_RATE)
        .map_err(|d| ApiError::TooMany {
            what: "messages",
            retry_after: d.retry_after_secs,
        })?;
    let now = state.now();
    let expires_at = body.expires_in_minutes.map(|m| now + m * 60);
    let sender: String = match who.0.user_id {
        Some(id) => sqlx::query_scalar("SELECT username FROM user WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?
            .unwrap_or_else(|| "organizer".to_owned()),
        None => "organizer".to_owned(),
    };
    let id: i64 = sqlx::query_scalar(
        // recipients -1 until delivery finishes: a server that dies in between leaves a row the
        // list can tell apart (see `broadcasts` and `forget_unsent_broadcasts`).
        "INSERT INTO broadcast (created_at, sender_id, sender_name, event_id, severity, title, body, banner, expires_at, recipients) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, -1) RETURNING id",
    )
    .bind(now)
    .bind(who.0.user_id)
    .bind(&sender)
    .bind(event_id)
    .bind(severity.as_str())
    .bind(title)
    .bind(text)
    .bind(body.banner)
    .bind(expires_at)
    .fetch_one(&state.pool)
    .await?;
    let mut spec = NoticeSpec::new("announcement", severity)
        .param("title", title)
        .param("body", text)
        .param("from", sender.as_str())
        .param("broadcast", id)
        .dedupe(format!("broadcast:{id}"));
    if let Some(event) = event_id {
        spec = spec.event(event);
    }
    if let Some(link) = link {
        spec = spec.link(link);
    }
    if body.banner {
        spec = spec.banner();
    }
    if let Some(at) = expires_at {
        spec = spec.expires_at(at);
    }
    let sent = match notify::deliver(&state, to, spec).await {
        Ok(sent) => sent,
        Err(e) => {
            sqlx::query("DELETE FROM broadcast WHERE id = ?")
                .bind(id)
                .execute(&state.pool)
                .await?;
            return Err(failed(e));
        }
    };
    sqlx::query("UPDATE broadcast SET recipients = ? WHERE id = ?")
        .bind(sent.len() as i64)
        .bind(id)
        .execute(&state.pool)
        .await?;
    crate::monitor_store::audit(
        &state.pool,
        now,
        Some(&who.0),
        "notice_broadcast",
        "broadcast",
        id,
        &format!("to {target} ({} recipients): {title}", sent.len()),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "sent": sent.len() })),
    ))
}

#[derive(sqlx::FromRow, serde::Serialize)]
pub struct BroadcastOut {
    id: i64,
    created_at: i64,
    sender_name: String,
    event_id: Option<i64>,
    event_name: Option<String>,
    severity: String,
    title: String,
    body: String,
    banner: bool,
    expires_at: Option<i64>,
    recipients: i64,
    read: i64,
    withdrawn_at: Option<i64>,
}

/// The messages sent so far, newest first, with how many recipients have read each.
pub async fn broadcasts(
    _: Require<needs::ManageEvents>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let list: Vec<BroadcastOut> = sqlx::query_as(
        "SELECT b.id, b.created_at, b.sender_name, b.event_id, e.name AS event_name, b.severity, b.title, b.body, b.banner, b.expires_at, CASE WHEN b.recipients >= 0 THEN b.recipients ELSE (SELECT COUNT(*) FROM notice n WHERE n.dedupe_key = 'broadcast:' || b.id) END AS recipients, (SELECT COUNT(*) FROM notice n WHERE n.dedupe_key = 'broadcast:' || b.id AND n.read_at IS NOT NULL AND n.dismissed_at IS NULL) AS read, b.withdrawn_at FROM broadcast b LEFT JOIN event e ON e.id = b.event_id WHERE b.recipients >= 0 OR EXISTS (SELECT 1 FROM notice n WHERE n.dedupe_key = 'broadcast:' || b.id) ORDER BY b.id DESC LIMIT 100",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({ "broadcasts": list })))
}

/// Takes a message back: it leaves every inbox and banner it is still in.
pub async fn withdraw(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let now = state.now();
    let done =
        sqlx::query("UPDATE broadcast SET withdrawn_at = ? WHERE id = ? AND withdrawn_at IS NULL")
            .bind(now)
            .bind(id)
            .execute(&state.pool)
            .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    notify::take_back(&state, &format!("broadcast:{id}"))
        .await
        .map_err(failed)?;
    crate::monitor_store::audit(
        &state.pool,
        now,
        Some(&who.0),
        "notice_withdrawn",
        "broadcast",
        id,
        "",
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
