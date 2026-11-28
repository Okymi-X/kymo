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
fn account(caller: MaybeCaller) -> Result<Option<i64>, ApiError> {
    Ok(caller.0.ok_or(ApiError::Unauthorized)?.user_id)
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
    let Some(user_id) = account(caller)? else {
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
    let count = match account(caller)? {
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
    let user_id = account(caller)?.ok_or(ApiError::NotFound)?;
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
    let marked = match account(caller)? {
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
    let user_id = account(caller)?.ok_or(ApiError::NotFound)?;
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
    let Some(user_id) = account(caller)? else {
        let idle: NoticeStream = Box::pin(tokio_stream::pending());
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
        Ok(live) if live.row.user_id == user_id && (live.row.id < 0 || live.row.id > floor) => {
            let mut out = live.row.out(lang);
            out.replaces = live.replaces;
            Some(Ok(sse_event(&out)))
        }
        Ok(_) => None,
        Err(_) => Some(Ok(Event::default().event("resync").data("lagged"))),
    });
    let stream: NoticeStream = Box::pin(tokio_stream::iter(replay).chain(live));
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
    let title = body.title.trim();
    let text = body.body.trim();
    if title.is_empty()
        || title.chars().count() > MAX_TITLE
        || crate::text::screened(title).any(crate::text::is_hidden_char)
    {
        return Err(bad(
            "the title is 1 to 120 characters without control characters",
        ));
    }
    if text.chars().count() > MAX_BODY
        || crate::text::screened(text).any(|c| c != '\n' && crate::text::is_hidden_char(c))
    {
        return Err(bad(
            "the message is at most 2000 characters without control characters",
        ));
    }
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
